//! Tworzenie archiwum: skanowanie → rozbiór i duplikaty → bloki (kompresja, szyfr) → indeks → naprawa → test.
use crate::dysk::Glowica;
use crate::format::*;
use crate::silniki::{self, klasa, Klasa, Ustawienia};
use crate::wznow::{self, Fragment, Odczyt, Znane};
use crate::{blad, io, wnetrze, Praca, Wynik, ANULOWANO};
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{mpsc, Condvar, Mutex};
use std::time::{Duration, Instant};
use szyfry::{Klucze, Krypto};

const MB: usize = 1 << 20;
pub(crate) const PARTIA: usize = 64 * MB;
/// Co tyle gotowe bloki trafiają do dziennika postępu.
const UTRWALAJ: Duration = Duration::from_secs(5);
/// Archiwum złożone po wznowieniu nie przeszło testu: trzeba zacząć od początku.
pub const ZLY_POSTEP: &str = "postęp sprzed przerwania jest uszkodzony";
pub const KOPIOWANIE: &str = "Kopiowanie na dysk docelowy";
/// Początek błędu, po którym wynik jest do wyrzucenia.
const ZLY_TEST: &str = "archiwum nie przeszło testu odczytu";
const CDC: (usize, usize, usize) = (16 << 10, 64 << 10, 256 << 10);

pub struct Opcje {
    pub poziom: u8,
    pub duplikaty: bool,
    pub wnetrze: bool,
    pub filtry: bool,
    /// ekstremalnie szybko: poziom 1 bez szukania powtórek i bez wnętrza plików
    pub turbo: bool,
    /// procent danych naprawczych, 0 = brak
    pub naprawa: u8,
    pub krypto: Option<(Krypto, Klucze)>,
    pub ukryj_nazwy: bool,
    /// 0 = wg poziomu / automatycznie
    pub slownik_mb: usize,
    pub watki: usize,
    pub test_po: bool,
    pub czesci_mb: u64,
    /// dziennik postępu; None = przerwane zadanie zaczyna się od początku
    pub dziennik: Option<wznow::Ustawienie>,
    /// gdzie powstaje archiwum bez dziennika; None = obok celu
    pub tmp: Option<PathBuf>,
    /// co leżało pod nazwą docelową, gdy użytkownik zlecał zadanie; None = nie sprawdzać
    pub cel_byl: Option<StanCelu>,
}
/// Czy plik jest, jego rozmiar i czas zmiany.
pub type StanCelu = (bool, u64, u64);
pub fn stan_celu(p: &Path) -> StanCelu {
    std::fs::metadata(p).map_or((false, 0, 0), |m| (true, m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)))
}
/// Zadanie mogło stać wiele dni. Jeśli pod nazwą docelową pojawiło się w tym czasie coś innego, archiwum dostaje wolną nazwę.
pub fn wolny_cel(cel: &Path, byl: Option<StanCelu>) -> PathBuf {
    let jest = stan_celu(cel);
    if !jest.0 || byl.is_none_or(|b| b == jest) {
        return cel.to_path_buf();
    }
    let r = cel.file_stem().unwrap_or_default().to_string_lossy();
    let e = cel.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2u32..).map(|i| cel.with_file_name(format!("{r} ({i}){e}"))).find(|p| std::fs::symlink_metadata(p).is_err()).unwrap()
}
impl Default for Opcje {
    fn default() -> Self {
        Opcje { poziom: 6, duplikaty: true, wnetrze: true, filtry: true, turbo: false, naprawa: 3, krypto: None, ukryj_nazwy: true, slownik_mb: 0, watki: 0, test_po: true, czesci_mb: 0, dziennik: None, tmp: None, cel_byl: None }
    }
}

#[derive(Default, Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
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
    /// bajty wejścia wzięte z bloków gotowych przed przerwaniem
    pub wznowione: u64,
    /// źródła zmieniły się od chwili, gdy powstała zawartość archiwum
    pub inne_zrodla: bool,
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
    zbierz_z(wejscie, bez, None)
}
/// `pr`: spis tylko do prognozy. Pokazuje postęp, daje się przerwać i bierze rozmiary ze spisu folderu bez otwierania plików
/// (Windows potrafi je tam odświeżyć z opóźnieniem, więc do pakowania i usuwania źródeł się nie nadają).
pub(crate) fn zbierz_z(wejscie: &[PathBuf], bez: &[PathBuf], pr: Option<&Praca>) -> Wynik<(Vec<Wejscie>, Vec<String>)> {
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
        let mut stos = vec![(p, nazwa, None)];
        while let Some((p, nazwa, znane)) = stos.pop() {
            if let Some(pr) = pr {
                pr.dalej()?;
                pr.postep.dodaj(1);
            }
            if bez.contains(&p.to_string_lossy().to_lowercase()) {
                continue;
            }
            let m = match znane.map_or_else(|| std::fs::symlink_metadata(&p), Ok) {
                Ok(m) => m,
                Err(e) if !crate::dysk::dostepny(&p) => return Err(crate::dysk::oznacz(io("nie mogę odczytać", &p, e), &[p])),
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
                        for e in r {
                            let e = match e {
                                Ok(e) => e,
                                Err(e) if obce::dysk_zniknal(&e.to_string()) => return Err(io("nie mogę odczytać", &p, e)),
                                Err(e) => {
                                    pom.push(format!("{}: {e}", p.display()));
                                    break;
                                }
                            };
                            let n = e.file_name().to_string_lossy().into_owned();
                            let m = pr.and_then(|_| e.metadata().ok());
                            stos.push((e.path(), if nazwa.is_empty() { n } else { format!("{nazwa}/{n}") }, m));
                        }
                    }
                    Err(e) if !crate::dysk::dostepny(&p) => return Err(crate::dysk::oznacz(io("nie mogę odczytać", &p, e), &[p])),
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

/// Gdy archiwum powstaje w innym folderze niż docelowy (na szybszym dysku), gotowe trafia najpierw do tego pliku.
fn kopia_przy_celu(tmp: &Path, cel: &Path) -> Option<PathBuf> {
    (tmp.parent() != cel.parent()).then(|| cel.with_file_name(tmp.file_name().unwrap_or_default()))
}
/// Usuwa pliki robocze zadania, które nie będzie wznawiane.
pub fn usun_robocze(tmp: &Path, cel: &Path) {
    wznow::usun(tmp);
    if let Some(k) = kopia_przy_celu(tmp, cel) {
        obce::skasuj(&k);
    }
}

/// Kopiuje gotowe archiwum na dysk docelowy i pod nazwę tymczasową obok celu; zwraca tę nazwę, a gdy `tmp` już tam leży, jego samego.
/// `dz`: dziennik i ile bajtów utrwalono przed przerwaniem.
pub fn przenies_do_celu(tmp: &Path, cel: &Path, dz: Option<(&wznow::Zapis, u64)>, pr: &Praca) -> Wynik<PathBuf> {
    let Some(k) = kopia_przy_celu(tmp, cel) else { return Ok(tmp.to_path_buf()) };
    let (czyt, pisz) = (|e| io("błąd odczytu", tmp, e), |e| io("błąd zapisu", &k, e));
    let mut z = File::open(tmp).map_err(czyt)?;
    let razem = z.metadata().map_err(czyt)?.len();
    obce::zapomnij(&k);
    let mut c = File::options().create(true).truncate(false).write(true).open(&k).map_err(|e| io("nie mogę utworzyć", &k, e))?;
    let mut poz = dz.map_or(0, |d| d.1).min(c.metadata().map_err(pisz)?.len()).min(razem);
    c.set_len(poz).and_then(|_| c.seek(SeekFrom::End(0))).map_err(pisz)?;
    z.seek(SeekFrom::Start(poz)).map_err(czyt)?;
    pr.postep.etap_od(KOPIOWANIE, razem, poz);
    let mut b = vec![0; 8 * MB];
    let (mut ostatnio, mut odstep) = (Instant::now(), UTRWALAJ);
    while poz < razem {
        pr.dalej()?;
        let n = pr.postep.mierz(&pr.postep.czas_dysku, || z.read(&mut b)).map_err(czyt)?;
        if n == 0 {
            return blad(format!("plik tymczasowy „{}” jest niepełny", tmp.display()));
        }
        pr.postep.mierz(&pr.postep.czas_dysku, || c.write_all(&b[..n])).map_err(pisz)?;
        poz += n as u64;
        pr.postep.dodaj(n as u64);
        if let Some((d, _)) = dz.filter(|_| ostatnio.elapsed() >= odstep) {
            let t = Instant::now();
            c.sync_data().map_err(pisz)?;
            d.kopia(poz)?;
            odstep = UTRWALAJ.max(t.elapsed() * 10);
            ostatnio = Instant::now();
        }
    }
    c.sync_all().map_err(pisz)?;
    Ok(k)
}

struct Zadanie {
    nr: u32,
    klasa: Klasa,
    dane: Vec<u8>,
    fragmenty: Vec<Fragment>,
}

/// Bieżący blok i spis już zapisanych fragmentów.
struct Skladacz<'a> {
    blok: Vec<u8>,
    klasa: Klasa,
    nr: u32,
    u: Ustawienia,
    znane: Znane,
    /// zapamiętywać fragmenty, żeby powtórek nie pakować drugi raz
    powtorki: bool,
    duplikaty: u64,
    /// bajty z bloków gotowych przed przerwaniem; ich numery są mniejsze od `stare`
    wznowione: u64,
    stare: u32,
    /// fragmenty bieżącego bloku i numery, których wolno użyć
    fragmenty: Vec<Fragment>,
    limit: u32,
    dz: Option<&'a wznow::Zapis>,
    tx: mpsc::SyncSender<Zadanie>,
    awaria: &'a Mutex<Option<String>>,
}

impl Skladacz<'_> {
    fn wyslij(&mut self) -> Wynik<()> {
        if let Some(e) = self.awaria.lock().unwrap().clone() {
            return Err(e);
        }
        if !self.blok.is_empty() {
            if let Some(d) = self.dz.filter(|_| self.nr >= self.limit) {
                self.limit = d.rezerwuj(self.nr)?;
            }
            let (dane, fragmenty) = (std::mem::take(&mut self.blok), std::mem::take(&mut self.fragmenty));
            self.tx.send(Zadanie { nr: self.nr, klasa: self.klasa, dane, fragmenty }).map_err(|_| "błąd wątku kompresji")?;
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
            *(if x.0 < self.stare { &mut self.wznowione } else { &mut self.duplikaty }) += x.2;
            dopisz(x);
            return Ok(());
        }
        if !self.blok.is_empty() && self.blok.len() + d.len() > self.u.blok {
            self.wyslij()?;
        }
        let x = (self.nr, self.blok.len() as u64, d.len() as u64);
        self.blok.extend_from_slice(d);
        if let Some(s) = skrot {
            if self.dz.is_some() {
                self.fragmenty.push((s, x.1 as u32, x.2 as u32));
            }
            if self.powtorki {
                self.znane.insert(s, x);
            }
        }
        dopisz(x);
        Ok(())
    }
    /// Bajty, których nie trzeba było pakować.
    fn oszczedzone(&self) -> u64 {
        self.duplikaty + self.wznowione
    }
}

/// Bez szukania powtórek skróty służą tylko dziennikowi postępu.
fn fragmenty_ze_skrotem(d: &[u8], duplikaty: bool, dziennik: bool) -> Vec<(usize, Option<[u8; 32]>)> {
    if duplikaty || !dziennik {
        return fragmenty(d, duplikaty);
    }
    d.chunks(CDC.2).map(|c| (c.len(), Some(*blake3::hash(c).as_bytes()))).collect()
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

pub fn pakuj(wejscie: &[PathBuf], cel: &Path, mut op: Opcje, pr: &Praca) -> Wynik<Podsumowanie> {
    let t0 = Instant::now();
    let cel = std::path::absolute(cel).map_err(|e| io("nieprawidłowa ścieżka", cel, e))?;
    if op.turbo {
        (op.poziom, op.duplikaty, op.wnetrze) = (1, false, false);
    }
    let dz = op.dziennik.take();
    let wznawialne = dz.is_some();
    let tmp = dz.as_ref().map_or_else(|| op.tmp.take().unwrap_or_else(|| tymczasowy(&cel)), |d| d.tmp.clone());
    let wynik = pakuj_do(wejscie, &cel, &tmp, op, dz, pr);
    let mut w = wynik.map_err(|e| {
        let e = crate::dysk::oznacz(e, &wejscie.iter().chain([&cel, &tmp]).cloned().collect::<Vec<_>>());
        // z dziennikiem postęp zostaje do wznowienia; anulowanie i zły wynik kasują wszystko
        let anulowane = pr.st.anulowane() && !pr.st.zawieszone();
        if !wznawialne || anulowane || e.starts_with(ZLY_POSTEP) || e.starts_with(ZLY_TEST) || !wznow::sciezka(&tmp).exists() && !obce::przerywa(&e) {
            if wznawialne {
                usun_czesci(&tmp, &cel, false);
            }
            usun_robocze(&tmp, &cel);
        }
        e
    })?;
    w.sekundy = t0.elapsed().as_secs_f64();
    Ok(w)
}

/// Gotowe archiwum zapisane tuż przed przerwaniem: gdzie leży, a gdy go nie ma, None.
fn juz_gotowe(o: &Odczyt, p: &Podsumowanie, cel: &Path, tmp: &Path, byl: Option<StanCelu>) -> Wynik<Option<String>> {
    let zapisany = Path::new(&p.plik);
    let to_ono = |c: &Path| Archiwum::otworz(c).is_ok_and(|a| a.nag.id == o.id);
    if zapisany == nazwa_czesci(cel, 1) {
        return Ok(to_ono(zapisany).then(|| p.plik.clone()));
    }
    let kopia = kopia_przy_celu(tmp, cel);
    let gotowy = kopia.as_deref().unwrap_or(tmp);
    if gotowy.is_file() {
        let c = wolny_cel(cel, byl);
        std::fs::rename(gotowy, &c).map_err(|e| io("nie mogę zapisać", &c, e))?;
        return Ok(Some(c.display().to_string()));
    }
    Ok(to_ono(zapisany).then(|| p.plik.clone()))
}

fn pakuj_do(wejscie: &[PathBuf], cel: &Path, tmp: &Path, mut op: Opcje, dz: Option<wznow::Ustawienie>, pr: &Praca) -> Wynik<Podsumowanie> {
    if let Some(f) = cel.parent() {
        std::fs::create_dir_all(f).map_err(|e| io("nie mogę utworzyć folderu", f, e))?;
    }
    pr.postep.etap("Skanowanie", 0);
    let bez = [cel.to_path_buf(), tmp.to_path_buf(), wznow::sciezka(tmp), kopia_przy_celu(tmp, cel).unwrap_or_default()];
    let (chron, mut stary) = dz.map_or((None, None), |d| (Some(d.chron), d.stary));
    if let Some((o, p)) = stary.as_ref().and_then(|o| Some((o, o.koniec.as_ref()?))) {
        if let Some(plik) = juz_gotowe(o, p, cel, tmp, op.cel_byl)? {
            let _ = std::fs::remove_file(tmp);
            let inne_zrodla = !zbierz(wejscie, &bez).is_ok_and(|w| o.zgodne(&w.0));
            return Ok(Podsumowanie { plik, inne_zrodla, wznowione: p.przed, ..p.clone() });
        }
        return blad(ZLY_POSTEP);
    }
    if let Some((nag, mut pod, z)) = stary.as_mut().and_then(|o| o.domkniecie.take()) {
        let o = stary.as_mut().unwrap();
        // zawartość archiwum jest już ustalona; źródła mogły się od tamtej pory zmienić albo zniknąć
        pod.inne_zrodla = !zbierz(wejscie, &bez).is_ok_and(|w| o.zgodne(&w.0));
        pod.wznowione = pod.przed;
        let klucze = o.krypto.take().map(|k| k.1);
        let zap = wznow::Zapis::dalej(tmp, chron.unwrap(), o)?;
        op.test_po = true;
        return domknij(tmp, cel, &nag, o.start, &z, pod, &op, klucze.as_ref(), Some((&zap, Some((o.podzial, o.kopia)))), pr);
    }
    let (mut pliki, pominiete) = zbierz(wejscie, &bez)?;
    if pliki.is_empty() {
        return blad("nie ma czego pakować");
    }
    ustaw_kolejnosc(&mut pliki);
    if stary.is_none() && chron.is_some() {
        // zadanie zabite, zanim powstał dziennik. Plik, którego nie da się teraz usunąć, zatrzymuje zadanie: odłożone na później
        // usunięcie trafiłoby w nowe archiwum
        for p in [tmp.to_path_buf(), wznow::sciezka(tmp)] {
            match std::fs::remove_file(&p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io("nie mogę usunąć", &p, e)),
                _ => {}
            }
        }
    }
    zapisz_archiwum(tmp, &pliki, pominiete, op, chron, stary.map(|o| *o), pr, cel)
}

#[allow(clippy::too_many_arguments)]
fn zapisz_archiwum(tmp: &Path, pliki: &[Wejscie], mut pominiete: Vec<String>, mut op: Opcje, chron: Option<wznow::Ochrona>, mut stary: Option<Odczyt>, pr: &Praca, cel: &Path) -> Wynik<Podsumowanie> {
    let razem: u64 = pliki.iter().map(|p| p.rozm).sum();
    // pliki, których wszystkie bloki powstały przed przerwaniem, nie są nawet czytane
    let mut spis: Vec<Plik> = Vec::with_capacity(pliki.len());
    let mut reszta: Vec<&Wejscie> = Vec::with_capacity(pliki.len());
    for p in pliki {
        match stary.as_ref().filter(|_| !p.folder).and_then(|o| o.gotowy(p)) {
            Some(g) => spis.push(g),
            None => reszta.push(p),
        }
    }
    let gotowe: u64 = spis.iter().map(|p| p.rozm).sum();
    let watki = if op.watki > 0 { op.watki.min(64) } else { pr.reg.watki() };
    let u = dobierz(op.poziom, op.slownik_mb, razem - gotowe, watki).turbo(op.turbo);
    if let Some(o) = &mut stary {
        // archiwum zaczęte z tymi kluczami musi się nimi skończyć
        op.krypto = o.krypto.take();
        op.test_po = true;
    }
    let (krypto, klucze) = op.krypto.take().map(|(k, l)| (Some(k), Some(l))).unwrap_or_default();
    let mut los = [0u8; 16];
    getrandom::fill(&mut los).map_err(|e| e.to_string())?;
    let mut nag = Naglowek {
        id: stary.as_ref().map_or_else(|| blake3::hash(&los).to_hex()[..32].to_string(), |o| o.id.clone()),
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
    if stary.as_ref().is_some_and(|o| o.start != start) {
        return blad(ZLY_POSTEP);
    }
    obce::zapomnij(tmp);
    let plik = File::options().read(true).write(true).create_new(stary.is_none()).open(tmp).map_err(|e| io("nie mogę utworzyć", tmp, e))?;
    let mut limit = 0;
    let zap = match (&stary, chron) {
        (Some(o), Some(c)) => {
            limit = o.numery;
            Some(wznow::Zapis::dalej(tmp, c, o)?)
        }
        (None, Some(c)) if razem >= wznow::OPLACA_SIE => {
            let z = wznow::Zapis::nowy(tmp, c, &nag.id, start, nag.krypto.as_ref().zip(klucze.as_ref()))?;
            limit = z.rezerwuj(0)?;
            Some(z)
        }
        _ => None,
    };
    let dz = zap.as_ref();
    let wznowione = stary.is_some();
    // numery zarezerwowane przed przerwaniem mogły być użyte, więc zaczynamy za nimi
    let stare = if wznowione { limit } else { 0 };
    let (mut znane, mut gotowe_bloki, mut koniec_danych) = (Znane::new(), vec![], 0);
    if let Some(o) = stary {
        koniec_danych = o.koniec_danych();
        gotowe_bloki.resize(o.bloki.keys().max().map_or(0, |n| *n as usize + 1), Blok::default());
        for (nr, b) in o.bloki {
            gotowe_bloki[nr as usize] = b;
        }
        znane = o.znane;
    }

    pr.postep.zapisane.store(gotowe, Relaxed);
    pr.postep.wynik.store(koniec_danych, Relaxed);
    pr.postep.etap_od(if op.poziom == 0 { "Zapis" } else { "Kompresja" }, razem, gotowe);
    let n_blok = (razem - gotowe).min(u.blok as u64);
    let baza = u.ram + 2 * n_blok + (3 * (razem - gotowe)).min(4 * PARTIA as u64);
    let _ram = pr.reg.rezerwuj(baza, &pr.st).ok_or(ANULOWANO)?;
    let ten_sam = |p: &&Wejscie| crate::dysk::litera(tmp).is_some_and(|d| crate::dysk::litera(&p.sciezka) == Some(d));
    let glowica = (reszta.iter().any(ten_sam) && crate::dysk::talerzowy(tmp)).then(Glowica::default);
    let glowica = glowica.as_ref();
    let awaria: Mutex<Option<String>> = Mutex::new(None);
    let bloki: Mutex<Vec<Blok>> = Mutex::new(gotowe_bloki);
    let koniec = AtomicU64::new(koniec_danych);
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
            {
                let _g = glowica.map(Glowica::zajmij);
                // bez opróżnienia pamięci Windows zapis i tak wszedłby w sam środek następnego odczytu
                pr.postep.mierz(&pr.postep.czas_dysku, || pisz_od(&plik, &d, start as u64 + poz).and_then(|_| if glowica.is_some() { plik.sync_data() } else { Ok(()) })).map_err(|e| io("błąd zapisu", tmp, e))?;
            }
            pr.postep.wynik.fetch_add(d.len() as u64, Relaxed);
            pr.postep.zapisane.fetch_add(rozm, Relaxed);
            let mut b = bloki.lock().unwrap();
            if b.len() <= z.nr as usize {
                b.resize(z.nr as usize + 1, Blok::default());
            }
            let nowy = Blok { poz, spak: d.len() as u64, rozm, silnik, poziom: u.poziom, filtr, skrot };
            if let Some(x) = dz {
                x.blok(z.nr, nowy.clone(), z.fragmenty);
            }
            b[z.nr as usize] = nowy;
            Ok(())
        }));
        if let Err(e) = w.unwrap_or_else(|_| blad("wewnętrzny błąd kompresji")) {
            awaria.lock().unwrap().get_or_insert(e);
        }
    };

    // dziennik postępu pisze osobny wątek, żeby opróżnianie pamięci dysku nie wstrzymywało kompresji
    let koniec_pracy = (Mutex::new(false), Condvar::new());
    let utrwalaj = |z: &wznow::Zapis| {
        let mut odstep = UTRWALAJ;
        loop {
            let (k, _) = koniec_pracy.1.wait_timeout_while(koniec_pracy.0.lock().unwrap(), odstep, |k| !*k).unwrap();
            let ostatni = *k;
            drop(k);
            let t = Instant::now();
            if let Err(e) = z.utrwal(&plik, tmp) {
                awaria.lock().unwrap().get_or_insert(e);
                return;
            }
            if ostatni {
                return;
            }
            // na wolnym dysku najwyżej ok. 1/10 czasu
            odstep = UTRWALAJ.max(t.elapsed() * 10);
        }
    };
    let praca = |tx| std::thread::scope(|s| {
        for i in 0..watki {
            let r = &robotnik;
            s.spawn(move || r(i));
        }
        let mut sk = Skladacz {
            blok: vec![], klasa: Klasa::Tekst, nr: stare, u, znane, powtorki: op.duplikaty, duplikaty: 0, wznowione: gotowe, stare, fragmenty: vec![], limit, dz, tx, awaria: &awaria,
        };
        let w = czytaj_pliki(&reszta, &mut sk, &mut spis, &mut pominiete, op.duplikaty, op.wnetrze && op.poziom > 0, watki, glowica, pr).and_then(|_| sk.wyslij());
        let dup = (sk.duplikaty, sk.wznowione);
        drop(sk); // zamyka kolejkę
        // wątek 0 opróżni kolejkę sam; czekającym na RAM nic już nie przypadnie
        st_rez.anuluj();
        (w, dup)
    });
    let (wyn, (mut duplikaty, z_poprzedniego)) = std::thread::scope(|s| {
        if let Some(z) = dz {
            let u = &utrwalaj;
            s.spawn(move || u(z));
        }
        // także panika nie może zostawić wątku dziennika czekającego bez końca
        let w = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| praca(tx)));
        *koniec_pracy.0.lock().unwrap() = true;
        koniec_pracy.1.notify_all();
        w.unwrap_or_else(|p| std::panic::resume_unwind(p))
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
    nag.indeks = (poz, z.len() as u64, j.len() as u64);
    nag.indeks_skrot = skrot(&z);
    nag.dane = poz + z.len() as u64;
    drop(plik);
    drop(j);
    drop(_ram);
    if wznowione {
        // powtórki policzone przed przerwaniem i po nim: wszystko, co wskazują pliki, bez jednej kopii każdego użytego bloku
        let uzyte: HashSet<u32> = indeks.pliki.iter().flat_map(|p| p.zakresy.iter().map(|z| z.0)).collect();
        let kopie: u64 = uzyte.iter().map(|n| indeks.bloki[*n as usize].rozm).sum();
        duplikaty = indeks.pliki.iter().map(Plik::strumien).sum::<u64>().saturating_sub(kopie);
    }
    let pod = Podsumowanie {
        plik: cel.display().to_string(),
        plikow: indeks.pliki.iter().filter(|p| !p.folder).count() as u64,
        przed: indeks.pliki.iter().map(|p| p.rozm).sum(),
        duplikaty,
        naprawa: crate::naprawa::rozmiar_sekcji(nag.dane, nag.naprawa),
        test: "NOT_RUN".into(),
        pominiete,
        wznowione: z_poprzedniego,
        ..Default::default()
    };
    if let Some(d) = dz {
        d.domkniecie(&nag, &pod, &z)?;
    }
    domknij(tmp, cel, &nag, start, &z, pod, &op, klucze.as_ref(), dz.map(|d| (d, wznowione.then_some((false, 0)))), pr)
}

/// Od gotowego spisu plików do archiwum pod nazwą docelową. `dz`: dziennik i, gdy zadanie jest wznowione,
/// czy przerwał je podział na części i ile bajtów było już skopiowanych na dysk docelowy.
#[allow(clippy::too_many_arguments)]
fn domknij(tmp: &Path, cel: &Path, nag: &Naglowek, start: usize, z: &[u8], mut pod: Podsumowanie, op: &Opcje, klucze: Option<&Klucze>, dz: Option<(&wznow::Zapis, Option<(bool, u64)>)>, pr: &Praca) -> Wynik<Podsumowanie> {
    let plik = File::options().write(true).open(tmp).map_err(|e| io("nie mogę otworzyć", tmp, e))?;
    pisz_od(&plik, z, start as u64 + nag.indeks.0).map_err(|e| io("błąd zapisu", tmp, e))?;
    drop(plik);
    let ram = nag.naprawa.map_or(0, |r| crate::naprawa::pamiec(nag.dane, &r)) + z.len() as u64;
    let _ram = pr.reg.rezerwuj(ram, &pr.st).ok_or(ANULOWANO)?;
    dokoncz(tmp, nag, start, Some(z), pr)?;
    drop(_ram);
    pod.po = std::fs::metadata(tmp).map_err(|e| io("nie mogę odczytać", tmp, e))?.len();
    let dzielone = op.czesci_mb > 0 && pod.po > op.czesci_mb * MB as u64;
    // test odczytu dotyczy pliku, który zostaje użytkownikowi, czyli już kopii na dysku docelowym
    let gotowy = if dzielone { tmp.to_path_buf() } else { przenies_do_celu(tmp, cel, dz.map(|d| (d.0, d.1.map_or(0, |x| x.1))), pr)? };
    if op.test_po {
        let a = Archiwum::otworz(&gotowy)?;
        let zle = |e: String| {
            // błąd dysku albo przerwanie nie znaczy, że archiwum jest złe
            if pr.st.anulowane() || obce::kod_windows(&e).is_some() { e } else if matches!(dz, Some((_, Some(_)))) { format!("{ZLY_POSTEP}: {e}") } else { format!("{ZLY_TEST}, usunięto je: {e}") }
        };
        let (i, _) = a.indeks(klucze).map_err(zle)?;
        let t = crate::rozpakuj::przebieg(&a, &i, klucze, None, None, obce::Kolizja::Pomin, "Test", None, pr)?;
        if let Some(e) = t.bledy.first() {
            return blad(zle(e.clone()));
        }
        pod.test = "PASS".into();
    }
    if dzielone {
        podziel(tmp, cel, op.czesci_mb * MB as u64, dz.map(|d| (d.0, d.1.map(|x| x.0))), pr)?;
        pod.plik += ".001";
        if let Some((d, _)) = dz {
            d.koniec(&pod)?;
        }
        let _ = std::fs::remove_file(tmp);
    } else {
        let dokad = wolny_cel(cel, op.cel_byl);
        if dokad != cel {
            pod.plik = dokad.display().to_string();
        }
        if let Some((d, _)) = dz {
            d.koniec(&pod)?;
        }
        std::fs::rename(&gotowy, &dokad).map_err(|e| io("nie mogę zapisać", &dokad, e))?;
        if gotowy != tmp {
            obce::skasuj(tmp);
        }
    }
    Ok(pod)
}

#[allow(clippy::too_many_arguments)]
fn czytaj_pliki(pliki: &[&Wejscie], sk: &mut Skladacz, spis: &mut Vec<Plik>, pom: &mut Vec<String>, dup: bool, wn: bool, watki: usize, glowica: Option<&Glowica>, pr: &Praca) -> Wynik<()> {
    let mut i = 0;
    let mut talerze = std::collections::HashMap::new();
    while i < pliki.len() {
        // partia małych plików, rozbierana równolegle
        let (od, mut suma) = (i, 0);
        while i < pliki.len() && i - od < 1024 && pliki[i].rozm <= PARTIA as u64 && (i == od || suma + pliki[i].rozm <= PARTIA as u64) {
            suma += pliki[i].rozm;
            i += 1;
        }
        if i == od {
            duzy(pliki[i], sk, spis, pom, dup, glowica, pr)?;
            i += 1;
            continue;
        }
        let partia = &pliki[od..i];
        let dziennik = sk.dz.is_some();
        // z dysku talerzowego czyta jeden wątek naraz, pliki po kolei; pozostałe w tym czasie rozbierają i liczą skróty
        let kolejno = partia.iter().any(|p| crate::dysk::litera(&p.sciezka).is_some_and(|d| *talerze.entry(d).or_insert_with(|| crate::dysk::talerzowy(&p.sciezka))));
        let kolej = Mutex::new(());
        // na wspólnym dysku cała partia czyta się bez przerwy na zapis; dysk zwalnia ostatni odczyt
        let dysk = Mutex::new(glowica.filter(|_| kolejno).map(|g| { pr.reg.bramka(&pr.st); g.zajmij() }));
        let zajety = kolejno && glowica.is_some();
        let nast = AtomicU64::new(0);
        let gotowe: Vec<Mutex<Option<Wynik<Gotowy>>>> = partia.iter().map(|_| Mutex::new(None)).collect();
        std::thread::scope(|s| {
            for _ in 0..watki.min(partia.len()).min(1 + suma as usize / (256 << 10)) {
                s.spawn(|| loop {
                    // z zajętym dyskiem nie wolno czekać w bramce: na dysk mogą czekać wątki, które mają w niej miejsce
                    if if zajety { pr.st.anulowane() } else { !pr.reg.bramka(&pr.st) } {
                        break;
                    }
                    let g = kolejno.then(|| kolej.lock().unwrap_or_else(|e| e.into_inner()));
                    let k = nast.fetch_add(1, SeqCst) as usize;
                    let zwolnij = || drop(dysk.lock().unwrap_or_else(|e| e.into_inner()).take());
                    let Some(p) = partia.get(k) else { zwolnij(); break };
                    if p.folder {
                        continue;
                    }
                    *gotowe[k].lock().unwrap() = Some(przygotuj(p, dup, dziennik, wn, || { drop(g); if k + 1 == partia.len() { zwolnij() } }, pr));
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
                        let byly = sk.oszczedzone();
                        for (n, s) in g.frag {
                            sk.dodaj(&g.strumien[poz..poz + n], s, &mut wpis.zakresy)?;
                            poz += n;
                        }
                        // duplikaty nie trafią do kompresora, a rozbiór zmienia długość; postęp liczymy w bajtach wejścia
                        pr.postep.dodaj(sk.oszczedzone() - byly);
                        pr.postep.zapisane.fetch_add(sk.oszczedzone() - byly, Relaxed);
                        pr.postep.wszystko.fetch_add((g.strumien.len() as u64).saturating_sub(g.rozm), Relaxed);
                        (wpis.rozm, wpis.skrot, wpis.przepis) = (g.rozm, g.skrot, g.przepis);
                        if let Some(d) = sk.dz {
                            d.plik(p, &wpis);
                        }
                    }
                    // bez dysku ze źródłami archiwum byłoby po cichu niepełne
                    Some(Err(e)) if zrodlo_zniknelo(&e, &p.sciezka) => return Err(crate::dysk::oznacz(e, &[p.sciezka.clone()])),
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

fn zrodlo_zniknelo(e: &str, p: &Path) -> bool {
    obce::dysk_zniknal(e) || !crate::dysk::dostepny(p)
}

fn przygotuj(p: &Wejscie, dup: bool, dziennik: bool, wn: bool, po_odczycie: impl FnOnce(), pr: &Praca) -> Wynik<Gotowy> {
    let d = pr.postep.mierz(&pr.postep.czas_dysku, || std::fs::read(&p.sciezka));
    po_odczycie();
    let d = d.map_err(|e| format!("{}: {e}", p.sciezka.display()))?;
    let (rozm, skrot) = (d.len() as u64, skrot(&d));
    let (strumien, przepis) = pr.postep.mierz(&pr.postep.czas_cpu, || if wn { wnetrze::rozbierz(&d) } else { None }).unwrap_or((d, vec![]));
    let frag = fragmenty_ze_skrotem(&strumien, dup, dziennik);
    Ok(Gotowy { strumien, przepis, skrot, rozm, frag })
}

fn duzy(p: &Wejscie, sk: &mut Skladacz, spis: &mut Vec<Plik>, pom: &mut Vec<String>, dup: bool, glowica: Option<&Glowica>, pr: &Praca) -> Wynik<()> {
    let mut f = match File::open(&p.sciezka) {
        Ok(f) => f,
        Err(e) if zrodlo_zniknelo(&e.to_string(), &p.sciezka) => return Err(crate::dysk::oznacz(io("nie mogę odczytać", &p.sciezka, e), &[p.sciezka.clone()])),
        Err(e) => {
            pom.push(format!("{}: {e}", p.sciezka.display()));
            return Ok(());
        }
    };
    pr.postep.plik(&p.nazwa);
    sk.klasa(klasa(&p.nazwa))?;
    let mut wpis = Plik { nazwa: p.nazwa.clone(), czas: p.czas, atrybuty: p.atrybuty, ..Default::default() };
    // osobny wątek czyta z wyprzedzeniem i liczy skrót pliku; zostawia z przodu miejsce na resztę poprzedniej porcji
    const PRZOD: usize = CDC.2;
    let (tx, rx) = mpsc::sync_channel::<Wynik<(Vec<u8>, usize)>>(1);
    let (wolne_tx, wolne) = mpsc::channel::<Vec<u8>>();
    wpis.skrot = std::thread::scope(|s| {
        let czytnik = s.spawn(move || {
            let mut h = blake3::Hasher::new();
            let mut buforow = 0;
            loop {
                let nowy = if buforow < 3 { None } else { wolne.recv().ok() };
                buforow += 1;
                let mut b = nowy.unwrap_or_else(|| vec![0u8; PRZOD + 16 * MB]);
                let mut n = 0;
                while PRZOD + n < b.len() && !pr.st.anulowane() {
                    let _g = glowica.map(Glowica::zajmij);
                    match pr.postep.mierz(&pr.postep.czas_dysku, || f.read(&mut b[PRZOD + n..])) {
                        Ok(0) => break,
                        Ok(k) => n += k,
                        Err(e) => {
                            let _ = tx.send(Err(io("błąd odczytu", &p.sciezka, e)));
                            return String::new();
                        }
                    }
                }
                h.update(&b[PRZOD..PRZOD + n]);
                // niepełna porcja = koniec pliku; po błędzie albo anulowaniu nikt już nie odbiera
                let ostatnia = PRZOD + n < b.len();
                if tx.send(Ok((b, n))).is_err() || ostatnia {
                    return h.finalize().to_hex().to_string();
                }
            }
        });
        let odbior = rx; // znika przy każdym wyjściu, a to kończy czytnik
        let wolne_tx = wolne_tx;
        let mut reszta: Vec<u8> = vec![];
        loop {
            pr.dalej()?;
            let Ok(porcja) = odbior.recv() else { return blad("wewnętrzny błąd odczytu") };
            let (mut b, n) = porcja?;
            let ostatnia = PRZOD + n < b.len();
            if ostatnia {
                pr.dalej()?; // anulowany odczyt też jest niepełny
            }
            wpis.rozm += n as u64;
            let od = PRZOD - reszta.len();
            b[od..PRZOD].copy_from_slice(&reszta);
            let d = &b[od..PRZOD + n];
            let mut poz = 0;
            for (dl, s) in fragmenty_ze_skrotem(d, dup, sk.dz.is_some()) {
                // ostatni fragment mógł zostać ucięty końcem porcji: wraca do następnej
                if !ostatnia && poz + dl == d.len() {
                    break;
                }
                let byly = sk.oszczedzone();
                sk.dodaj(&d[poz..poz + dl], s, &mut wpis.zakresy)?;
                pr.postep.dodaj(sk.oszczedzone() - byly);
                pr.postep.zapisane.fetch_add(sk.oszczedzone() - byly, Relaxed);
                poz += dl;
            }
            reszta.clear();
            reszta.extend_from_slice(&d[poz..]);
            if ostatnia {
                break;
            }
            let _ = wolne_tx.send(b);
        }
        Ok(czytnik.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
    })?;
    if let Some(d) = sk.dz {
        d.plik(p, &wpis);
    }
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

fn nazwa_czesci(cel: &Path, i: u64) -> PathBuf {
    let mut n = cel.as_os_str().to_os_string();
    n.push(format!(".{i:03}"));
    n.into()
}

/// Usuwa wszystko, co zostawiło przerwane zadanie, którego nikt nie będzie kończył.
pub fn porzuc(tmp: &Path, cel: &Path, chron: wznow::Ochrona) {
    // części powstałe przed przerwaniem; po ostatnim wpisie archiwum jest gotowe i zostaje
    if Odczyt::wczytaj(tmp, chron).is_ok_and(|o| o.is_some_and(|o| o.podzial && o.koniec.is_none())) {
        usun_czesci(tmp, cel, true);
    }
    usun_robocze(tmp, cel);
}

/// Usuwa części, ale tylko te, które zapisało to zadanie: pierwsza zaczyna się tak samo jak jego plik roboczy, razem
/// z losowym numerem archiwum. Pod tą samą nazwą może już leżeć inne, gotowe archiwum. `pusta`: czy uznać też pustą.
fn usun_czesci(tmp: &Path, cel: &Path, pusta: bool) {
    let poczatek = |p: &Path| -> std::io::Result<Vec<u8>> {
        let mut b = vec![];
        File::open(p)?.take(64 << 10).read_to_end(&mut b)?;
        Ok(b)
    };
    let (Ok(a), Ok(b)) = (poczatek(tmp), poczatek(&nazwa_czesci(cel, 1))) else { return };
    if if b.is_empty() { pusta } else { b.len() > 256.min(a.len() / 2) && a.starts_with(&b) } {
        for i in 1.. {
            if std::fs::remove_file(nazwa_czesci(cel, i)).is_err() {
                break;
            }
        }
    }
}

fn podziel(tmp: &Path, cel: &Path, ile: u64, dz: Option<(&wznow::Zapis, Option<bool>)>, pr: &Praca) -> Wynik<()> {
    let mut f = File::open(tmp).map_err(|e| io("nie mogę otworzyć", tmp, e))?;
    let razem = f.metadata().map_err(|e| e.to_string())?.len();
    if razem.div_ceil(ile) > 9999 {
        return blad("za dużo części, wybierz większy rozmiar");
    }
    pr.postep.etap("Podział na części", razem);
    let nazwa = |i| nazwa_czesci(cel, i);
    let ile_czesci = razem.div_ceil(ile);
    if let Some((_, Some(true))) = dz {
        // zaczął je ten sam podział, przerwany w połowie
        usun_czesci(tmp, cel, true);
    }
    // starsza, dłuższa seria o tej samej nazwie dokleiłaby się przy odczycie
    if let Some(i) = (1..=ile_czesci + 1).find(|i| nazwa(*i).exists()) {
        return blad(format!("plik „{}” już istnieje", nazwa(i).display()));
    }
    if let Some((d, _)) = dz {
        d.podzial()?;
    }
    for i in 1..=ile_czesci {
        let w = (|| {
            let mut c = File::create_new(nazwa(i)).map_err(|e| io("nie mogę utworzyć", &nazwa(i), e))?;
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
            // część, której nie udało się utworzyć, bo nazwa jest zajęta, nie jest nasza
            let moje = if e.contains("nie mogę utworzyć") { i - 1 } else { i };
            (1..=moje).for_each(|k| drop(std::fs::remove_file(nazwa(k))));
            if let (Some((d, _)), true) = (dz, (1..=moje).all(|k| std::fs::symlink_metadata(nazwa(k)).is_err_and(|e| e.raw_os_error() == Some(2)))) {
                let _ = d.podzial_cofniety();
            }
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

#[cfg(test)]
mod testy {
    use super::*;

    /// Przerwana kopia idzie dalej od utrwalonego miejsca, a to, czego nie utrwalono, powstaje od nowa.
    /// Pod nazwami części może leżeć już inne archiwum: wolno usunąć tylko własne.
    #[test]
    fn tylko_wlasne_czesci() {
        let f = std::env::temp_dir().join(format!("szw_czesci_{}", std::process::id()));
        std::fs::create_dir_all(&f).unwrap();
        let (tmp, cel) = (f.join("a.tmp"), f.join("a.szw"));
        let dane: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(&tmp, &dane).unwrap();
        let inne: Vec<u8> = dane.iter().map(|b| b ^ 1).collect();
        for (d, zostaje) in [(&inne, true), (&dane, false)] {
            for (i, c) in d.chunks(100_000).enumerate() {
                std::fs::write(nazwa_czesci(&cel, i as u64 + 1), c).unwrap();
            }
            usun_czesci(&tmp, &cel, true);
            assert!((1..=3).all(|i| nazwa_czesci(&cel, i).exists() == zostaje));
        }
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_dir(&f);
    }

    #[test]
    fn kopia_od_miejsca() {
        let f = std::env::temp_dir().join(format!("szw_kopia_{}", std::process::id()));
        for x in ["a", "b"] {
            std::fs::create_dir_all(f.join(x)).unwrap();
        }
        let (tmp, cel) = (f.join("a/x.tmp"), f.join("b/x.szw"));
        let dane: Vec<u8> = (0..20 * MB).map(|i| (i / 7) as u8).collect();
        std::fs::write(&tmp, &dane).unwrap();
        // znacznik w utrwalonej części dowodzi, że nie skopiowano jej drugi raz
        let mut czesc = vec![0xEE; 10 * MB];
        czesc.extend([0x11; 3 * MB]);
        std::fs::write(f.join("b/x.tmp"), &czesc).unwrap();
        let pr = Praca::nowa(regulator::Regulator::start(None));
        let z = wznow::Zapis::nowy(&tmp, |b, _| Some(b.to_vec()), "id", 0, None).unwrap();
        let k = przenies_do_celu(&tmp, &cel, Some((&z, 10 << 20)), &pr).unwrap();
        let w = std::fs::read(&k).unwrap();
        assert!(w.len() == dane.len() && w[..10 * MB] == czesc[..10 * MB] && w[10 * MB..] == dane[10 * MB..]);
        // bez dziennika: cały od początku
        let k = przenies_do_celu(&tmp, &cel, None, &pr).unwrap();
        assert!(std::fs::read(&k).unwrap() == dane);
        // ten sam folder: nie ma czego kopiować
        assert_eq!(przenies_do_celu(&tmp, &f.join("a/x.szw"), None, &pr).unwrap(), tmp);
        std::fs::remove_dir_all(&f).unwrap();
    }
}
