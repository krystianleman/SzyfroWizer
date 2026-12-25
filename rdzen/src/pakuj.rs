//! Tworzenie archiwum: skanowanie → rozbiór i duplikaty → bloki (kompresja, szyfr) → indeks → naprawa → test.
use crate::format::*;
use crate::silniki::{self, klasa, Klasa, Ustawienia};
use crate::{blad, io, wnetrze, Praca, Wynik, ANULOWANO};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{mpsc, Mutex};
use szyfry::{Klucze, Krypto};

const MB: usize = 1 << 20;
pub(crate) const PARTIA: usize = 64 * MB;
const CDC: (usize, usize, usize) = (16 << 10, 64 << 10, 256 << 10);

pub struct Opcje {
    pub poziom: u8,
    pub duplikaty: bool,
    pub wnetrze: bool,
    pub filtry: bool,
    /// procent danych naprawczych, 0 = brak
    pub naprawa: u8,
    pub krypto: Option<(Krypto, Klucze)>,
    pub ukryj_nazwy: bool,
    /// 0 = wg poziomu / automatycznie
    pub slownik_mb: usize,
    pub watki: usize,
    pub test_po: bool,
    pub czesci_mb: u64,
}
impl Default for Opcje {
    fn default() -> Self {
        Opcje { poziom: 6, duplikaty: true, wnetrze: true, filtry: true, naprawa: 3, krypto: None, ukryj_nazwy: true, slownik_mb: 0, watki: 0, test_po: true, czesci_mb: 0 }
    }
}

#[derive(Default, Debug, serde::Serialize)]
pub struct Podsumowanie {
    pub plik: String,
    pub plikow: u64,
    pub przed: u64,
    pub po: u64,
    pub duplikaty: u64,
    pub naprawa: u64,
    pub sekundy: f64,
    pub test: String,
    pub pominiete: Vec<String>,
}

pub struct Wejscie {
    pub sciezka: PathBuf,
    pub nazwa: String,
    pub rozm: u64,
    pub czas: (i64, u32),
    pub atrybuty: u32,
    pub folder: bool,
}

/// Lista plików do spakowania. Dowiązania są pomijane (i wymienione), żeby nie wyjść poza wskazany folder.
pub fn zbierz(wejscie: &[PathBuf], bez: &[PathBuf]) -> Wynik<(Vec<Wejscie>, Vec<String>)> {
    use std::os::windows::fs::MetadataExt;
    let (mut w, mut pom, mut korzenie) = (vec![], vec![], HashSet::new());
    let bez: HashSet<String> = bez.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
    for p in wejscie {
        let p = std::path::absolute(p).map_err(|e| io("nieprawidłowa ścieżka", p, e))?;
        let baza = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut nazwa = baza.clone();
        let mut i = 2;
        while !nazwa.is_empty() && !korzenie.insert(nazwa.to_lowercase()) {
            nazwa = format!("{baza} ({i})");
            i += 1;
        }
        std::fs::symlink_metadata(&p).map_err(|e| io("nie mogę odczytać", &p, e))?;
        let mut stos = vec![(p, nazwa)];
        while let Some((p, nazwa)) = stos.pop() {
            if bez.contains(&p.to_string_lossy().to_lowercase()) {
                continue;
            }
            let m = match std::fs::symlink_metadata(&p) {
                Ok(m) => m,
                Err(e) => {
                    pom.push(format!("{}: {e}", p.display()));
                    continue;
                }
            };
            if m.file_type().is_symlink() {
                pom.push(format!("{}: dowiązanie", p.display()));
                continue;
            }
            if m.is_dir() {
                match std::fs::read_dir(&p) {
                    Ok(r) => {
                        for e in r.flatten() {
                            let n = e.file_name().to_string_lossy().into_owned();
                            stos.push((e.path(), if nazwa.is_empty() { n } else { format!("{nazwa}/{n}") }));
                        }
                    }
                    Err(e) => pom.push(format!("{}: {e}", p.display())),
                }
                if nazwa.is_empty() {
                    continue;
                }
            }
            let t = m.last_write_time() as i128 * 100 - 11_644_473_600_000_000_000;
            w.push(Wejscie {
                rozm: if m.is_dir() { 0 } else { m.len() },
                folder: m.is_dir(),
                czas: (t.div_euclid(1_000_000_000) as i64, t.rem_euclid(1_000_000_000) as u32),
                atrybuty: m.file_attributes() & 0x27,
                sciezka: p,
                nazwa,
            });
        }
    }
    Ok((w, pom))
}

/// Podobne pliki obok siebie: foldery, potem rodzaj danych, rozszerzenie i nazwa.
pub(crate) fn ustaw_kolejnosc(pliki: &mut [Wejscie]) {
    pliki.sort_by_cached_key(|p| {
        let n = p.nazwa.to_lowercase();
        let roz = n.rsplit('/').next().and_then(|x| x.rsplit_once('.')).map(|x| x.1.to_string()).unwrap_or_default();
        (!p.folder, klasa(&p.nazwa), roz, n)
    });
}

/// Nieużywana nazwa obok pliku docelowego.
pub fn tymczasowy(cel: &Path) -> PathBuf {
    // licznik: wątki pytające w tej samej chwili dostają różne nazwy
    static NR: AtomicU64 = AtomicU64::new(0);
    let mut n = cel.file_name().unwrap_or_default().to_os_string();
    let czas = std::time::UNIX_EPOCH.elapsed().map(|d| d.as_nanos() as u64).unwrap_or(0);
    n.push(format!(".{:x}{:x}.tmp", std::process::id() as u64 ^ czas, NR.fetch_add(1, Relaxed)));
    cel.with_file_name(n)
}

struct Zadanie {
    nr: u32,
    klasa: Klasa,
    dane: Vec<u8>,
}

/// Bieżący blok i spis już zapisanych fragmentów.
struct Skladacz<'a> {
    blok: Vec<u8>,
    klasa: Klasa,
    nr: u32,
    u: Ustawienia,
    /// skrót fragmentu -> blok, przesunięcie, długość
    znane: HashMap<[u8; 32], (u32, u64, u64)>,
    duplikaty: u64,
    tx: mpsc::SyncSender<Zadanie>,
    awaria: &'a Mutex<Option<String>>,
}

impl Skladacz<'_> {
    fn wyslij(&mut self) -> Wynik<()> {
        if let Some(e) = self.awaria.lock().unwrap().clone() {
            return Err(e);
        }
        if !self.blok.is_empty() {
            let dane = std::mem::take(&mut self.blok);
            self.tx.send(Zadanie { nr: self.nr, klasa: self.klasa, dane }).map_err(|_| "błąd wątku kompresji")?;
            self.nr += 1;
        }
        Ok(())
    }
    fn klasa(&mut self, k: Klasa) -> Wynik<()> {
        // inny rodzaj danych = nowy blok, chyba że bieżący jest mały
        let rozne = (k == Klasa::Exe) != (self.klasa == Klasa::Exe) || k == Klasa::Niescisliwe || self.klasa == Klasa::Niescisliwe;
        if k != self.klasa && (rozne || self.blok.len() > self.u.blok / 4) {
            self.wyslij()?;
        }
        if self.blok.is_empty() {
            self.klasa = k;
        }
        Ok(())
    }
    fn dodaj(&mut self, d: &[u8], skrot: Option<[u8; 32]>, z: &mut Vec<(u32, u64, u64)>) -> Wynik<()> {
        let mut dopisz = |x: (u32, u64, u64)| match z.last_mut() {
            Some(o) if o.0 == x.0 && o.1 + o.2 == x.1 => o.2 += x.2,
            _ => z.push(x),
        };
        if let Some(&x) = skrot.as_ref().and_then(|s| self.znane.get(s)) {
            self.duplikaty += x.2;
            dopisz(x);
            return Ok(());
        }
        if !self.blok.is_empty() && self.blok.len() + d.len() > self.u.blok {
            self.wyslij()?;
        }
        let x = (self.nr, self.blok.len() as u64, d.len() as u64);
        self.blok.extend_from_slice(d);
        if let Some(s) = skrot {
            self.znane.insert(s, x);
        }
        dopisz(x);
        Ok(())
    }
}

pub(crate) fn fragmenty(d: &[u8], duplikaty: bool) -> Vec<(usize, Option<[u8; 32]>)> {
    if !duplikaty {
        return d.chunks(CDC.2).map(|c| (c.len(), None)).collect();
    }
    fastcdc::v2020::FastCDC::new(d, CDC.0, CDC.1, CDC.2)
        .map(|c| (c.length, Some(*blake3::hash(&d[c.offset..c.offset + c.length]).as_bytes())))
        .collect()
}

struct Gotowy {
    strumien: Vec<u8>,
    przepis: Vec<Kawalek>,
    skrot: String,
    rozm: u64,
    frag: Vec<(usize, Option<[u8; 32]>)>,
}

/// Rozmiar bloku dopasowany do ilości danych, żeby pracowały wszystkie rdzenie.
pub fn dobierz(poziom: u8, slownik_mb: usize, razem: u64, watki: usize) -> Ustawienia {
    let mut u = silniki::ustawienia(poziom, slownik_mb);
    if slownik_mb == 0 {
        let min = match poziom {
            // poziom 4 w jednym bloku był wolniejszy i słabszy od 5
            4..=8 => 32 * MB,
            10 | 11 => 16 * MB,
            12 => 32 * MB,
            _ => u.blok,
        };
        let na_watek = (razem / watki.max(1) as u64) as usize + MB;
        u.blok = u.blok.min(na_watek.max(min.min(u.blok)));
    }
    let n = (razem as usize).min(u.blok).max(MB);
    let m = silniki::ustawienia(poziom, n.div_ceil(MB));
    Ustawienia { blok: u.blok, ram: m.ram + 2 * n as u64, ram_odczyt: m.ram_odczyt, ..u }
}

pub fn pakuj(wejscie: &[PathBuf], cel: &Path, op: Opcje, pr: &Praca) -> Wynik<Podsumowanie> {
    let t0 = std::time::Instant::now();
    let cel = std::path::absolute(cel).map_err(|e| io("nieprawidłowa ścieżka", cel, e))?;
    if let Some(f) = cel.parent() {
        std::fs::create_dir_all(f).map_err(|e| io("nie mogę utworzyć folderu", f, e))?;
    }
    pr.postep.etap("Skanowanie", 0);
    let tmp = tymczasowy(&cel);
    let (mut pliki, pominiete) = zbierz(wejscie, &[cel.clone(), tmp.clone()])?;
    if pliki.is_empty() {
        return blad("nie ma czego pakować");
    }
    ustaw_kolejnosc(&mut pliki);
    let wynik = zapisz_archiwum(&tmp, &pliki, pominiete, op, pr, &cel);
    if wynik.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    let mut w = wynik?;
    w.sekundy = t0.elapsed().as_secs_f64();
    Ok(w)
}

fn zapisz_archiwum(tmp: &Path, pliki: &[Wejscie], mut pominiete: Vec<String>, op: Opcje, pr: &Praca, cel: &Path) -> Wynik<Podsumowanie> {
    let razem: u64 = pliki.iter().map(|p| p.rozm).sum();
    let watki = if op.watki > 0 { op.watki.min(64) } else { pr.reg.watki() };
    let u = dobierz(op.poziom, op.slownik_mb, razem, watki);
    let (krypto, klucze) = op.krypto.map(|(k, l)| (Some(k), Some(l))).unwrap_or_default();
    let mut los = [0u8; 16];
    getrandom::fill(&mut los).map_err(|e| e.to_string())?;
    let mut nag = Naglowek {
        id: blake3::hash(&los).to_hex()[..32].to_string(),
        // najdłuższe możliwe liczby: długość nagłówka jest ustalana przed zapisem danych
        dane: u64::MAX,
        indeks: (u64::MAX, u64::MAX, u64::MAX),
        indeks_skrot: "0".repeat(64),
        nazwy_ukryte: krypto.is_some() && op.ukryj_nazwy,
        pieczec: vec![255; if krypto.is_some() { 200 } else { 0 }],
        naprawa: crate::naprawa::parametry(op.naprawa),
        krypto,
    };
    let start = nag.zapisz(0)?.len();
    let plik = File::options().read(true).write(true).create_new(true).open(tmp).map_err(|e| io("nie mogę utworzyć", tmp, e))?;

    pr.postep.etap(if op.poziom == 0 { "Zapis" } else { "Kompresja" }, razem);
    let n_blok = razem.min(u.blok as u64);
    let baza = u.ram + 2 * n_blok + (3 * razem).min(4 * PARTIA as u64);
    let _ram = pr.reg.rezerwuj(baza, &pr.st).ok_or(ANULOWANO)?;
    let awaria: Mutex<Option<String>> = Mutex::new(None);
    let bloki: Mutex<Vec<Blok>> = Mutex::new(vec![]);
    let koniec = AtomicU64::new(0);
    let (tx, rx) = mpsc::sync_channel::<Zadanie>(1);
    let rx = Mutex::new(rx);
    // osobne sterowanie: wątki czekające na RAM kończą razem z kolejką
    let st_rez = pr.st.podrzedne();

    let robotnik = |nr: usize| loop {
        let _rez = if nr > 0 {
            match pr.reg.rezerwuj(u.ram + n_blok, &st_rez) {
                Some(r) => Some(r),
                None => return,
            }
        } else {
            None
        };
        let Ok(z) = rx.lock().unwrap().recv() else { return };
        if awaria.lock().unwrap().is_some() {
            continue; // opróżnia kolejkę, żeby czytnik się nie zatrzymał
        }
        let w = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Wynik<()> {
            let (rozm, skrot) = (z.dane.len() as u64, skrot(&z.dane));
            let k = if op.filtry || z.klasa == Klasa::Niescisliwe { z.klasa } else { Klasa::Inne };
            let (silnik, filtr, mut d) = pr.postep.mierz(&pr.postep.czas_cpu, || {
                silniki::pakuj(z.dane, &u, k, &mut |n| {
                    pr.postep.dodaj(n);
                    pr.reg.bramka(&pr.st)
                })
            })?;
            if let Some(k) = &klucze {
                pr.dalej()?;
                d = pr.postep.mierz(&pr.postep.czas_cpu, || k.szyfruj(z.nr as u64, d))?;
            }
            let poz = koniec.fetch_add(d.len() as u64, SeqCst);
            pr.postep.mierz(&pr.postep.czas_dysku, || pisz_od(&plik, &d, start as u64 + poz)).map_err(|e| io("błąd zapisu", tmp, e))?;
            pr.postep.wynik.fetch_add(d.len() as u64, Relaxed);
            pr.postep.zapisane.fetch_add(rozm, Relaxed);
            let mut b = bloki.lock().unwrap();
            if b.len() <= z.nr as usize {
                b.resize(z.nr as usize + 1, Blok::default());
            }
            b[z.nr as usize] = Blok { poz, spak: d.len() as u64, rozm, silnik, poziom: u.poziom, filtr, skrot };
            Ok(())
        }));
        if let Err(e) = w.unwrap_or_else(|_| blad("wewnętrzny błąd kompresji")) {
            awaria.lock().unwrap().get_or_insert(e);
        }
    };

    let mut spis: Vec<Plik> = Vec::with_capacity(pliki.len());
    let (wyn, duplikaty) = std::thread::scope(|s| {
        for i in 0..watki {
            let r = &robotnik;
            s.spawn(move || r(i));
        }
        let mut sk = Skladacz { blok: vec![], klasa: Klasa::Tekst, nr: 0, u, znane: HashMap::new(), duplikaty: 0, tx, awaria: &awaria };
        let w = czytaj_pliki(pliki, &mut sk, &mut spis, &mut pominiete, op.duplikaty, op.wnetrze && op.poziom > 0, watki, pr).and_then(|_| sk.wyslij());
        let dup = sk.duplikaty;
        drop(sk); // zamyka kolejkę
        // wątek 0 opróżni kolejkę sam; czekającym na RAM nic już nie przypadnie
        st_rez.anuluj();
        (w, dup)
    });
    if let Some(e) = awaria.into_inner().unwrap() {
        return Err(e);
    }
    wyn?;
    pr.dalej()?;

    let indeks = Indeks { id: nag.id.clone(), bloki: bloki.into_inner().unwrap(), pliki: spis };
    let j = serde_json::to_vec(&indeks).map_err(|e| e.to_string())?;
    let mut z = zstd::bulk::compress(&j, if j.len() < 16 * MB { 19 } else { 9 }).map_err(|e| e.to_string())?;
    nag.pieczec.clear();
    if let Some(k) = &klucze {
        if nag.nazwy_ukryte {
            z = k.szyfruj(ID_INDEKS, z)?;
        } else {
            nag.pieczec = k.szyfruj(ID_PIECZEC, blake3::hash(&z).as_bytes().to_vec())?;
        }
    }
    let poz = koniec.load(SeqCst);
    pisz_od(&plik, &z, start as u64 + poz).map_err(|e| io("błąd zapisu", tmp, e))?;
    nag.indeks = (poz, z.len() as u64, j.len() as u64);
    nag.indeks_skrot = skrot(&z);
    nag.dane = poz + z.len() as u64;
    drop(plik);
    drop(j);
    dokoncz(tmp, &nag, start, Some(&z), pr)?;
    drop(_ram);

    let mut pod = Podsumowanie {
        plik: cel.display().to_string(),
        plikow: indeks.pliki.iter().filter(|p| !p.folder).count() as u64,
        przed: indeks.pliki.iter().map(|p| p.rozm).sum(),
        duplikaty,
        naprawa: crate::naprawa::rozmiar_sekcji(nag.dane, nag.naprawa),
        test: "NOT_RUN".into(),
        pominiete,
        ..Default::default()
    };
    if op.test_po {
        let a = Archiwum::otworz(tmp)?;
        let (i, _) = a.indeks(klucze.as_ref())?;
        let t = crate::rozpakuj::przebieg(&a, &i, klucze.as_ref(), None, None, obce::Kolizja::Pomin, "Test", pr)?;
        if !t.bledy.is_empty() {
            return blad(format!("archiwum nie przeszło testu odczytu, usunięto je: {}", t.bledy[0]));
        }
        pod.test = "PASS".into();
    }
    pod.po = std::fs::metadata(tmp).map_err(|e| io("nie mogę odczytać", tmp, e))?.len();
    if op.czesci_mb > 0 && pod.po > op.czesci_mb * MB as u64 {
        podziel(tmp, cel, op.czesci_mb * MB as u64, pr)?;
        pod.plik += ".001";
        let _ = std::fs::remove_file(tmp);
    } else {
        std::fs::rename(tmp, cel).map_err(|e| io("nie mogę zapisać", cel, e))?;
    }
    Ok(pod)
}

#[allow(clippy::too_many_arguments)]
fn czytaj_pliki(pliki: &[Wejscie], sk: &mut Skladacz, spis: &mut Vec<Plik>, pom: &mut Vec<String>, dup: bool, wn: bool, watki: usize, pr: &Praca) -> Wynik<()> {
    let mut i = 0;
    while i < pliki.len() {
        // partia małych plików, rozbierana równolegle
        let (od, mut suma) = (i, 0);
        while i < pliki.len() && i - od < 1024 && pliki[i].rozm <= PARTIA as u64 && (i == od || suma + pliki[i].rozm <= PARTIA as u64) {
            suma += pliki[i].rozm;
            i += 1;
        }
        if i == od {
            duzy(&pliki[i], sk, spis, pom, dup, pr)?;
            i += 1;
            continue;
        }
        let partia = &pliki[od..i];
        let nast = AtomicU64::new(0);
        let gotowe: Vec<Mutex<Option<Wynik<Gotowy>>>> = partia.iter().map(|_| Mutex::new(None)).collect();
        std::thread::scope(|s| {
            for _ in 0..watki.min(partia.len()).min(1 + suma as usize / (256 << 10)) {
                s.spawn(|| loop {
                    let k = nast.fetch_add(1, SeqCst) as usize;
                    let Some(p) = partia.get(k) else { break };
                    if p.folder {
                        continue;
                    }
                    if !pr.reg.bramka(&pr.st) {
                        break;
                    }
                    *gotowe[k].lock().unwrap() = Some(przygotuj(p, dup, wn, pr));
                });
            }
        });
        pr.dalej()?;
        for (p, g) in partia.iter().zip(gotowe) {
            let mut wpis = Plik { nazwa: p.nazwa.clone(), folder: p.folder, czas: p.czas, atrybuty: p.atrybuty, ..Default::default() };
            if !p.folder {
                match g.into_inner().unwrap() {
                    Some(Ok(g)) => {
                        pr.postep.plik(&p.nazwa);
                        sk.klasa(klasa(&p.nazwa))?;
                        let mut poz = 0;
                        let byly = sk.duplikaty;
                        for (n, s) in g.frag {
                            sk.dodaj(&g.strumien[poz..poz + n], s, &mut wpis.zakresy)?;
                            poz += n;
                        }
                        // duplikaty nie trafią do kompresora, a rozbiór zmienia długość; postęp liczymy w bajtach wejścia
                        pr.postep.dodaj(sk.duplikaty - byly);
                        pr.postep.zapisane.fetch_add(sk.duplikaty - byly, Relaxed);
                        pr.postep.wszystko.fetch_add((g.strumien.len() as u64).saturating_sub(g.rozm), Relaxed);
                        (wpis.rozm, wpis.skrot, wpis.przepis) = (g.rozm, g.skrot, g.przepis);
                    }
                    Some(Err(e)) => {
                        pom.push(e);
                        continue;
                    }
                    None => return blad(ANULOWANO),
                }
            }
            spis.push(wpis);
        }
    }
    Ok(())
}

fn przygotuj(p: &Wejscie, dup: bool, wn: bool, pr: &Praca) -> Wynik<Gotowy> {
    let d = pr.postep.mierz(&pr.postep.czas_dysku, || std::fs::read(&p.sciezka)).map_err(|e| format!("{}: {e}", p.sciezka.display()))?;
    let (rozm, skrot) = (d.len() as u64, skrot(&d));
    let (strumien, przepis) = pr.postep.mierz(&pr.postep.czas_cpu, || if wn { wnetrze::rozbierz(&d) } else { None }).unwrap_or((d, vec![]));
    let frag = fragmenty(&strumien, dup);
    Ok(Gotowy { strumien, przepis, skrot, rozm, frag })
}

fn duzy(p: &Wejscie, sk: &mut Skladacz, spis: &mut Vec<Plik>, pom: &mut Vec<String>, dup: bool, pr: &Praca) -> Wynik<()> {
    let mut f = match File::open(&p.sciezka) {
        Ok(f) => f,
        Err(e) => {
            pom.push(format!("{}: {e}", p.sciezka.display()));
            return Ok(());
        }
    };
    pr.postep.plik(&p.nazwa);
    sk.klasa(klasa(&p.nazwa))?;
    let mut wpis = Plik { nazwa: p.nazwa.clone(), czas: p.czas, atrybuty: p.atrybuty, ..Default::default() };
    let mut h = blake3::Hasher::new();
    let (mut b, mut pelne) = (vec![0u8; 16 * MB], 0);
    loop {
        pr.dalej()?;
        let n = pr.postep.mierz(&pr.postep.czas_dysku, || f.read(&mut b[pelne..])).map_err(|e| io("błąd odczytu", &p.sciezka, e))?;
        h.update(&b[pelne..pelne + n]);
        wpis.rozm += n as u64;
        pelne += n;
        if n > 0 && pelne < b.len() {
            continue;
        }
        let mut poz = 0;
        for (dl, s) in fragmenty(&b[..pelne], dup) {
            // ostatni fragment mógł zostać ucięty końcem bufora: wraca do następnej porcji
            if n > 0 && poz + dl == pelne {
                break;
            }
            let byly = sk.duplikaty;
            sk.dodaj(&b[poz..poz + dl], s, &mut wpis.zakresy)?;
            pr.postep.dodaj(sk.duplikaty - byly);
            pr.postep.zapisane.fetch_add(sk.duplikaty - byly, Relaxed);
            poz += dl;
        }
        b.copy_within(poz..pelne, 0);
        pelne -= poz;
        if n == 0 {
            break;
        }
    }
    wpis.skrot = h.finalize().to_hex().to_string();
    spis.push(wpis);
    Ok(())
}

/// Dopisuje za danymi: sekcję naprawczą, 2. kopię indeksu, 2 kopie nagłówka; na początku nagłówek.
pub(crate) fn dokoncz(tmp: &Path, nag: &Naglowek, start: usize, indeks: Option<&[u8]>, pr: &Praca) -> Wynik<()> {
    let zr = Zrodlo::otworz(tmp)?;
    let mut f = File::options().write(true).open(tmp).map_err(|e| io("nie mogę otworzyć", tmp, e))?;
    let zap = |e: std::io::Error| io("błąd zapisu", tmp, e);
    f.set_len(start as u64 + nag.dane).map_err(zap)?;
    f.seek(SeekFrom::End(0)).map_err(zap)?;
    let mut w = BufWriter::with_capacity(4 * MB, f);
    if let Some(r) = &nag.naprawa {
        pr.postep.etap("Dane naprawcze", nag.dane);
        crate::naprawa::zapisz(&zr, start as u64, nag.dane, r, &mut w, pr)?;
    }
    let idx = match indeks {
        Some(i) => i.to_vec(),
        None => zr.wez(start as u64 + nag.indeks.0, nag.indeks.1)?,
    };
    let n = nag.zapisz(start)?;
    w.write_all(&idx).and_then(|_| w.write_all(&n)).and_then(|_| w.write_all(&n)).map_err(zap)?;
    let f = w.into_inner().map_err(|e| zap(e.into_error()))?;
    pisz_od(&f, &n, 0).map_err(zap)?;
    f.sync_all().map_err(zap)
}

fn podziel(tmp: &Path, cel: &Path, ile: u64, pr: &Praca) -> Wynik<()> {
    let mut f = File::open(tmp).map_err(|e| io("nie mogę otworzyć", tmp, e))?;
    let razem = f.metadata().map_err(|e| e.to_string())?.len();
    if razem.div_ceil(ile) > 9999 {
        return blad("za dużo części, wybierz większy rozmiar");
    }
    pr.postep.etap("Podział na części", razem);
    let nazwa = |i: u64| {
        let mut n = cel.as_os_str().to_os_string();
        n.push(format!(".{i:03}"));
        PathBuf::from(n)
    };
    let ile_czesci = razem.div_ceil(ile);
    // starsza, dłuższa seria o tej samej nazwie dokleiłaby się przy odczycie
    if let Some(i) = (1..=ile_czesci + 1).find(|i| nazwa(*i).exists()) {
        return blad(format!("plik „{}” już istnieje", nazwa(i).display()));
    }
    for i in 1..=ile_czesci {
        let w = (|| {
            let mut c = File::create(nazwa(i)).map_err(|e| io("nie mogę utworzyć", &nazwa(i), e))?;
            let mut r = (&mut f).take(ile);
            let mut b = vec![0; 4 * MB];
            loop {
                pr.dalej()?;
                let n = r.read(&mut b).map_err(|e| e.to_string())?;
                if n == 0 {
                    return c.sync_all().map_err(|e| e.to_string());
                }
                c.write_all(&b[..n]).map_err(|e| io("błąd zapisu", &nazwa(i), e))?;
                pr.postep.dodaj(n as u64);
            }
        })();
        if let Err(e) = w {
            (1..=i).for_each(|k| drop(std::fs::remove_file(nazwa(k))));
            return Err(e);
        }
    }
    Ok(())
}

/// Zmiana zamków: nowy nagłówek, dane bez zmian. Pisze kopię i podmienia plik dopiero po kontroli.
pub fn zmien_krypto(p: &Path, zmiana: impl FnOnce(&Krypto) -> Wynik<Krypto>, pr: &Praca) -> Wynik<()> {
    let a = Archiwum::otworz(p)?;
    if p.extension().is_some_and(|e| e == "001") {
        return blad("najpierw połącz archiwum w jeden plik");
    }
    let stare = a.nag.krypto.as_ref().ok_or("to archiwum nie jest zaszyfrowane")?;
    let nag = Naglowek { krypto: Some(zmiana(stare)?), ..a.nag.clone() };
    let n = nag.zapisz(0)?;
    // środek pliku (dane, naprawa, indeks) jest niezależny od nagłówka
    let dl = a.poz_indeksu2() + nag.indeks.1 - a.start;
    pr.postep.etap("Zmiana dostępu", dl);
    let tmp = tymczasowy(p);
    let w = (|| {
        let mut f = File::create_new(&tmp).map_err(|e| io("nie mogę utworzyć", &tmp, e))?;
        let zap = |e: std::io::Error| io("błąd zapisu", &tmp, e);
        f.write_all(&n).map_err(zap)?;
        let mut poz = 0;
        while poz < dl {
            pr.dalej()?;
            let ile = (8 * MB as u64).min(dl - poz);
            f.write_all(&a.zr.wez(a.start + poz, ile)?).map_err(zap)?;
            pr.postep.dodaj(ile);
            poz += ile;
        }
        f.write_all(&n).and_then(|_| f.write_all(&n)).and_then(|_| f.sync_all()).map_err(zap)
    })();
    drop(a);
    let w = w.and_then(|_| std::fs::rename(&tmp, p).map_err(|e| io("nie mogę podmienić", p, e)));
    if w.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    w
}
