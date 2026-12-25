//! Rozpakowanie i test: każdy blok czytany raz, pliki składane z zakresów, zapis pod nazwą
//! tymczasową i zamiana dopiero po zgodności skrótu.
use crate::format::*;
use crate::{blad, io, silniki, wnetrze, Praca, Wynik, ANULOWANO};
use obce::{Kolizja, Wznowienie};
use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;
use szyfry::{Dostep, Klucze};

#[derive(Default, Debug, serde::Serialize)]
pub struct Podsumowanie {
    pub folder: String,
    pub plikow: u64,
    pub bajtow: u64,
    pub sekundy: f64,
    pub pominiete: Vec<String>,
    pub bledy: Vec<String>,
}

/// Pliki do tej wielkości składa równolegle najwyżej tylu pomocników bloku.
const MALY: u64 = 4 << 20;
const MAX_POMOCNIKOW: usize = 8;

#[derive(Default)]
struct Stan {
    cel: Option<PathBuf>,
    /// wolno zastąpić istniejący plik (tylko „Zastąp”, nigdy własne archiwum ani drugi plik o tej nazwie)
    zastap: bool,
    tmp: Option<(PathBuf, File)>,
    bufor: Vec<u8>,
    zostalo: u64,
    zly: bool,
}

pub fn rozpakuj(p: &Path, cel: &Path, wybrane: Option<&[String]>, d: &Dostep, kolizja: Kolizja, pr: &Praca) -> Wynik<Podsumowanie> {
    rozpakuj_gdzie(p, |_| Ok((cel.to_path_buf(), kolizja)), wybrane, d, "Rozpakowanie", None, pr)
}

/// Jak `rozpakuj`, ale o folderze docelowym rozstrzyga `gdzie`, gdy spis plików jest już znany.
pub fn rozpakuj_gdzie(p: &Path, gdzie: impl FnOnce(&Indeks) -> Wynik<(PathBuf, Kolizja)>, wybrane: Option<&[String]>, d: &Dostep, etap: &str, wznowienie: Option<&Wznowienie>, pr: &Praca) -> Wynik<Podsumowanie> {
    let t = std::time::Instant::now();
    pr.postep.etap("Otwieranie", 0);
    let a = Archiwum::otworz(p)?;
    let kl = a.klucze(d)?;
    let (i, _) = a.indeks(kl.as_ref())?;
    let (cel, kolizja) = gdzie(&i)?;
    let mut w = przebieg(&a, &i, kl.as_ref(), Some(&cel), wybrane, kolizja, etap, wznowienie, pr)?;
    w.folder = cel.display().to_string();
    w.sekundy = t.elapsed().as_secs_f64();
    Ok(w)
}

pub(crate) fn wolne_miejsce(p: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn GetDiskFreeSpaceExW(p: *const u16, wolne: *mut u64, a: *mut u64, b: *mut u64) -> i32;
    }
    let w: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    let mut n = 0;
    // SAFETY: tekst zakończony zerem, wskaźnik na lokalną zmienną, pozostałe wolno pominąć
    (unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut n, std::ptr::null_mut(), std::ptr::null_mut()) } != 0).then_some(n)
}

fn atrybuty(p: &Path, a: u32) {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn SetFileAttributesW(p: *const u16, a: u32) -> i32;
    }
    if a & 7 != 0 {
        let w: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: tekst zakończony zerem; niepowodzenie jest nieszkodliwe
        unsafe { SetFileAttributesW(w.as_ptr(), a & 0x27) };
    }
}

fn czas(c: (i64, u32)) -> Option<std::time::SystemTime> {
    let d = std::time::Duration::from_secs(c.0.unsigned_abs());
    let t = if c.0 >= 0 { std::time::UNIX_EPOCH.checked_add(d)? } else { std::time::UNIX_EPOCH.checked_sub(d)? };
    t.checked_add(std::time::Duration::from_nanos(c.1 as u64))
}

/// Nazwa tymczasowa z numerem procesu: po zabiciu programu wznowione zadanie wie, co po nim posprzątać.
fn tymczasowy(cel: &Path) -> PathBuf {
    // `obce` nadaje takie same nazwy od zera
    static NR: AtomicU64 = AtomicU64::new(1 << 40);
    cel.with_file_name(format!(".szw_{:x}_{:x}.tmp", std::process::id(), NR.fetch_add(1, SeqCst)))
}
/// Plik rozpakowany przed przerwaniem: pod swoją nazwą albo „nazwa (2)”, o zgodnym skrócie. Sam rozmiar nie wystarcza,
/// bo po zaniku prądu dysk potrafi zostawić plik wypełniony zerami.
fn wczesniejszy(s: &Path, p: &Plik, kolizja: Kolizja, uzyte: &HashSet<String>, pr: &Praca) -> Wynik<Option<PathBuf>> {
    let r = s.file_stem().unwrap_or_default().to_string_lossy();
    let e = s.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let ile = if kolizja == Kolizja::ZmienNazwe { usize::MAX } else { 1 };
    let nazwy = std::iter::once(s.to_path_buf()).chain((2u64..).map(|i| s.with_file_name(format!("{r} ({i}){e}"))));
    for k in nazwy.take(ile).take_while(|k| zajete(k)) {
        if uzyte.contains(&niski(&k)) || !std::fs::symlink_metadata(&k).is_ok_and(|m| m.is_file() && m.len() == p.rozm) {
            continue;
        }
        let Ok(f) = File::open(&k) else { continue };
        let (mut h, mut b, mut poz) = (blake3::Hasher::new(), vec![0; 4 << 20], 0);
        loop {
            pr.dalej()?;
            match pr.postep.mierz(&pr.postep.czas_dysku, || czytaj_od(&f, &mut b, poz)) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    h.update(&b[..n]);
                    poz += n as u64;
                    pr.postep.dodaj(n as u64);
                }
            }
        }
        if h.finalize().to_hex().as_str() == p.skrot {
            return Ok(Some(k));
        }
    }
    Ok(None)
}

fn niski(s: &Path) -> String {
    s.to_string_lossy().to_lowercase()
}
fn zajete(s: &Path) -> bool {
    std::fs::symlink_metadata(s).is_ok()
}
fn wolna_nazwa(p: &Path, uzyte: &HashSet<String>) -> PathBuf {
    let r = p.file_stem().unwrap_or_default().to_string_lossy();
    let e = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2u64..).map(|i| p.with_file_name(format!("{r} ({i}){e}"))).find(|s| !uzyte.contains(&niski(s)) && !zajete(s)).unwrap()
}
/// Zmiana nazwy, która nie zastępuje istniejącego pliku (`std::fs::rename` w Windows zastępuje).
fn przenies_na_wolne(z: &Path, na: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn MoveFileExW(z: *const u16, na: *const u16, flagi: u32) -> i32;
    }
    let w = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
    // SAFETY: oba teksty zakończone zerem, żyją do końca wywołania
    if unsafe { MoveFileExW(w(z).as_ptr(), w(na).as_ptr(), 0) } == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}
fn zastap(z: &Path, na: &Path) -> std::io::Result<()> {
    std::fs::rename(z, na).or_else(|e| {
        let mut p = std::fs::metadata(na)?.permissions();
        if !p.readonly() {
            return Err(e);
        }
        #[allow(clippy::permissions_set_readonly_false)] // w Windows to tylko atrybut pliku
        p.set_readonly(false);
        std::fs::set_permissions(na, p)?;
        std::fs::rename(z, na)
    })
}

fn wybrany(n: &str, w: &HashSet<&str>) -> bool {
    w.contains(n) || n.match_indices('/').any(|(i, _)| w.contains(&n[..i]))
}

/// `cel` = None: tylko test odczytu.
#[allow(clippy::too_many_arguments)]
pub(crate) fn przebieg(a: &Archiwum, idx: &Indeks, kl: Option<&Klucze>, cel: Option<&Path>, wybrane: Option<&[String]>, kolizja: Kolizja, etap: &str, wznowienie: Option<&Wznowienie>, pr: &Praca) -> Wynik<Podsumowanie> {
    let mut pod = Podsumowanie::default();
    let zbior: Option<HashSet<&str>> = wybrane.map(|w| w.iter().map(|s| s.trim_end_matches('/')).collect());
    let mut uzyte: HashSet<String> = HashSet::new();
    let wlasne = a.zr.pelne_nazwy();
    let mut stany: Vec<Mutex<Stan>> = Vec::with_capacity(idx.pliki.len());
    let mut w_bloku: Vec<Vec<(usize, u64, u64, u64)>> = vec![vec![]; idx.bloki.len()];
    let mut foldery = vec![];
    let mut puste = vec![];
    let mut posprzatane = HashSet::new();
    if let Some(c) = cel {
        std::fs::create_dir_all(c).map_err(|e| io("nie mogę utworzyć folderu", c, e))?;
        if let Some(w) = wznowienie {
            pr.postep.etap("Szukanie gotowych plików", idx.pliki.iter().map(|p| p.rozm).sum());
            w.sprzatnij(c);
        }
        let trzeba: u64 = idx.pliki.iter().filter(|p| zbior.as_ref().is_none_or(|z| wybrany(&p.nazwa, z))).map(|p| p.rozm).sum();
        if let Some(w) = wolne_miejsce(c).filter(|w| *w < trzeba && wznowienie.is_none()) {
            return blad(format!("za mało miejsca: potrzeba {} MB, wolne {} MB", trzeba >> 20, w >> 20));
        }
    }
    for (nr, p) in idx.pliki.iter().enumerate() {
        let mut st = Stan { zostalo: p.strumien(), ..Default::default() };
        if zbior.as_ref().is_some_and(|z| !wybrany(&p.nazwa, z)) {
            stany.push(Mutex::new(st));
            continue;
        }
        if let Some(c) = cel {
            let Some(mut s) = obce::bezpieczna_sciezka(c, &p.nazwa) else {
                pod.pominiete.push(format!("{}: niedozwolona nazwa", p.nazwa));
                stany.push(Mutex::new(st));
                continue;
            };
            if p.folder {
                std::fs::create_dir_all(&s).map_err(|e| io("nie mogę utworzyć folderu", &s, e))?;
                foldery.push((s, nr));
                stany.push(Mutex::new(st));
                continue;
            }
            if let Some(w) = wznowienie {
                if let Some(f) = s.parent().filter(|f| posprzatane.insert(f.to_path_buf())) {
                    w.sprzatnij(f);
                }
                if let Some(k) = wczesniejszy(&s, p, kolizja, &uzyte, pr)? {
                    atrybuty(&k, p.atrybuty);
                    uzyte.insert(niski(&k));
                    pod.plikow += 1;
                    pod.bajtow += p.rozm;
                    stany.push(Mutex::new(st));
                    continue;
                }
            }
            let powtorka = uzyte.contains(&niski(&s));
            st.zastap = matches!(kolizja, Kolizja::Nadpisz) && !powtorka && !std::fs::canonicalize(&s).is_ok_and(|s| wlasne.contains(&s));
            if zajete(&s) || powtorka {
                match kolizja {
                    Kolizja::Pomin if !powtorka => {
                        pod.pominiete.push(format!("{}: plik już istnieje", p.nazwa));
                        stany.push(Mutex::new(st));
                        continue;
                    }
                    _ if st.zastap => {}
                    _ => s = wolna_nazwa(&s, &uzyte),
                }
            }
            uzyte.insert(niski(&s));
            if let Some(f) = s.parent() {
                std::fs::create_dir_all(f).map_err(|e| io("nie mogę utworzyć folderu", f, e))?;
            }
            st.cel = Some(s);
        } else if p.folder {
            stany.push(Mutex::new(st));
            continue;
        }
        pod.plikow += 1;
        pod.bajtow += p.rozm;
        if p.zakresy.is_empty() {
            puste.push(nr);
        }
        let mut w_pliku = 0;
        for &(b, od, dl) in &p.zakresy {
            w_bloku[b as usize].push((nr, w_pliku, od, dl));
            w_pliku += dl;
        }
        stany.push(Mutex::new(st));
    }

    if let (Some(c), Some(_)) = (cel, wznowienie) {
        let trzeba: u64 = stany.iter().zip(&idx.pliki).filter(|x| x.0.lock().is_ok_and(|s| s.cel.is_some())).map(|x| x.1.rozm).sum();
        if let Some(w) = wolne_miejsce(c).filter(|w| *w < trzeba) {
            return blad(format!("za mało miejsca: potrzeba {} MB, wolne {} MB", trzeba >> 20, w >> 20));
        }
    }
    let mut kolejka: Vec<usize> = (0..idx.bloki.len()).filter(|i| !w_bloku[*i].is_empty()).collect();
    kolejka.sort_by_key(|i| idx.bloki[*i].poz);
    pr.postep.etap(etap, kolejka.iter().map(|i| idx.bloki[*i].rozm).sum());
    let ram = kolejka.iter().map(|i| silniki::ram_odczyt(&idx.bloki[*i])).max().unwrap_or(0) + (8 << 20) + MAX_POMOCNIKOW as u64 * MALY;
    let _rez = pr.reg.rezerwuj(ram, &pr.st).ok_or(ANULOWANO)?;
    let st_rez = pr.st.podrzedne();
    let nast = AtomicUsize::new(0);
    // dodatkowe wątki do małych plików, wspólne dla wszystkich bloków
    let pomocnicy = AtomicUsize::new(pr.reg.watki());
    let bledy = Mutex::new(vec![]);
    let przerwij = Mutex::new(None);
    let uzyte = Mutex::new(uzyte);
    // pliki, których miejsce zajął ktoś inny już w trakcie rozpakowywania
    let spoznione: Mutex<Vec<usize>> = Mutex::new(vec![]);

    // nazwę mogło w międzyczasie zająć drugie archiwum albo inny program: wtedy wybór jeszcze raz, nigdy ciche zastąpienie
    let umiesc = |nr: usize, tmp: &Path, c: &Path, zastap_stary: bool| -> std::io::Result<Option<PathBuf>> {
        if zastap_stary {
            return zastap(tmp, c).map(|_| Some(c.into()));
        }
        let mut dokad = c.to_path_buf();
        loop {
            match przenies_na_wolne(tmp, &dokad) {
                Ok(()) => return Ok(Some(dokad)),
                Err(_) if zajete(&dokad) => {
                    let mut u = uzyte.lock().unwrap();
                    if matches!(kolizja, Kolizja::Pomin) {
                        spoznione.lock().unwrap().push(nr);
                        return Ok(None);
                    }
                    dokad = wolna_nazwa(c, &u);
                    u.insert(niski(&dokad));
                }
                Err(e) => return Err(e),
            }
        }
    };

    let skoncz = |nr: usize, st: &mut Stan, cale: Option<&[u8]>| -> Wynik<()> {
        let p = &idx.pliki[nr];
        let zlozone;
        let dane = match cale {
            Some(d) if !p.przepis.is_empty() => {
                zlozone = pr.postep.mierz(&pr.postep.czas_cpu, || wnetrze::zloz(d, &p.przepis, p.rozm as usize)).map_err(|e| format!("{}: {e}", p.nazwa))?;
                Some(&zlozone[..])
            }
            d => d,
        };
        if let Some(d) = dane {
            if skrot(d) != p.skrot {
                return blad(format!("{}: skrót pliku się nie zgadza", p.nazwa));
            }
            if let Some(c) = &st.cel {
                let tmp = tymczasowy(c);
                let f = File::create_new(&tmp).map_err(|e| io("nie mogę utworzyć", &tmp, e))?;
                st.tmp = Some((tmp.clone(), f));
                pr.postep.mierz(&pr.postep.czas_dysku, || pisz_od(&st.tmp.as_ref().unwrap().1, d, 0)).map_err(|e| io("błąd zapisu", c, e))?;
            }
        } else if let Some((tmp, f)) = &st.tmp {
            // plik z wielu bloków: skrót liczony z tego, co naprawdę jest na dysku
            let mut h = blake3::Hasher::new();
            let (mut b, mut poz) = (vec![0; 4 << 20], 0);
            loop {
                pr.dalej()?;
                let n = czytaj_od(f, &mut b, poz).map_err(|e| io("błąd odczytu", tmp, e))?;
                if n == 0 {
                    break;
                }
                h.update(&b[..n]);
                poz += n as u64;
            }
            if h.finalize().to_hex().as_str() != p.skrot {
                return blad(format!("{}: skrót pliku się nie zgadza", p.nazwa));
            }
        }
        if let (Some(c), Some((tmp, f))) = (&st.cel, st.tmp.take()) {
            if let Some(t) = czas(p.czas) {
                let _ = f.set_times(std::fs::FileTimes::new().set_modified(t));
            }
            drop(f);
            match umiesc(nr, &tmp, c, st.zastap) {
                Ok(Some(c)) => atrybuty(&c, p.atrybuty),
                w => {
                    obce::skasuj(&tmp);
                    w.map_err(|e| io("nie mogę zapisać", c, e))?;
                }
            }
        }
        Ok(())
    };
    let miejsca: Vec<PathBuf> = cel.map(Path::to_path_buf).into_iter().chain([a.zr.sciezka.clone()]).collect();
    let popsuty = |nr: usize, st: &mut Stan, e: String| {
        if !st.zly {
            st.zly = true;
            st.bufor = vec![];
            if let Some((t, f)) = st.tmp.take() {
                drop(f);
                obce::skasuj(&t);
            }
            let e = crate::dysk::oznacz(e, &miejsca);
            if obce::przerywa(&e) || e == ANULOWANO {
                // bez dysku albo miejsca następne pliki skończą się tak samo; plik urwany przerwą nie może uchodzić za gotowy
                przerwij.lock().unwrap().get_or_insert(e);
            } else {
                let n = &idx.pliki[nr].nazwa;
                bledy.lock().unwrap().push(if e.starts_with(n.as_str()) { e } else { format!("{n}: {e}") });
            }
        }
    };

    for nr in puste {
        let mut st = stany[nr].lock().unwrap();
        if let Err(e) = skoncz(nr, &mut st, Some(&[])) {
            popsuty(nr, &mut st, e);
        }
    }

    let blok = |i: usize| -> Wynik<()> {
        let b = &idx.bloki[i];
        pr.postep.plik(&idx.pliki[w_bloku[i][0].0].nazwa);
        let d = (|| {
            let mut d = pr.postep.mierz(&pr.postep.czas_dysku, || a.zr.wez(a.start + b.poz, b.spak))?;
            if let Some(k) = kl {
                d = pr.postep.mierz(&pr.postep.czas_cpu, || k.odszyfruj(i as u64, d))?;
            }
            let d = pr.postep.mierz(&pr.postep.czas_cpu, || {
                silniki::rozpakuj(d, b.silnik, b.poziom, b.filtr, b.rozm as usize, &mut |n| {
                    pr.postep.dodaj(n);
                    pr.reg.bramka(&pr.st)
                })
            })?;
            if d.len() as u64 != b.rozm || skrot(&d) != b.skrot {
                return blad("uszkodzony blok danych");
            }
            Ok(d)
        })();
        pr.dalej()?;
        let zapisz = |&(nr, w_pliku, od, dl): &(usize, u64, u64, u64)| {
            let p = &idx.pliki[nr];
            let mut st = stany[nr].lock().unwrap();
            if st.zly {
                return;
            }
            let w = match &d {
                Err(e) => Err(e.clone()),
                Ok(d) => (|| {
                    let c = &d[od as usize..(od + dl) as usize];
                    if p.zakresy.len() == 1 {
                        return skoncz(nr, &mut st, Some(c));
                    }
                    st.zostalo -= dl;
                    let ostatni = st.zostalo == 0;
                    if !p.przepis.is_empty() {
                        if st.bufor.is_empty() {
                            st.bufor = vec![0; p.strumien() as usize];
                        }
                        st.bufor[w_pliku as usize..(w_pliku + dl) as usize].copy_from_slice(c);
                        if ostatni {
                            let b = std::mem::take(&mut st.bufor);
                            return skoncz(nr, &mut st, Some(&b));
                        }
                        return Ok(());
                    }
                    if let Some(cel) = st.cel.clone() {
                        if st.tmp.is_none() {
                            let t = tymczasowy(&cel);
                            let f = File::options().read(true).write(true).create_new(true).open(&t).map_err(|e| io("nie mogę utworzyć", &t, e))?;
                            f.set_len(p.rozm).map_err(|e| io("za mało miejsca na", &t, e))?;
                            st.tmp = Some((t, f));
                        }
                        let f = &st.tmp.as_ref().unwrap().1;
                        pr.postep.mierz(&pr.postep.czas_dysku, || pisz_od(f, c, w_pliku)).map_err(|e| io("błąd zapisu", &cel, e))?;
                    }
                    if ostatni { skoncz(nr, &mut st, None) } else { Ok(()) }
                })(),
            };
            if let Err(e) = w {
                popsuty(nr, &mut st, e);
            }
        };
        // składanie wnętrza (DOCX, PDF, PNG) liczy kilka wątków; zwykłe pliki po kolei, bo równoległe
        // tworzenie wielu plików wstrzymuje ochrona Windows (pomiar: 2 razy wolniej)
        let (male, duze): (Vec<_>, Vec<_>) = w_bloku[i].iter().partition(|z| { let p = &idx.pliki[z.0]; !p.przepis.is_empty() && p.rozm <= MALY && p.strumien() <= 8 * MALY });
        let chce = male.len().saturating_sub(1).min(MAX_POMOCNIKOW);
        let mut pomoc = 0;
        let _ = pomocnicy.try_update(SeqCst, SeqCst, |w| {
            pomoc = chce.min(w);
            Some(w - pomoc)
        });
        let kolejny = AtomicUsize::new(0);
        let petla = || {
            while let Some(z) = male.get(kolejny.fetch_add(1, SeqCst)) {
                if !pr.reg.bramka(&pr.st) {
                    break;
                }
                zapisz(z);
            }
        };
        std::thread::scope(|s| {
            for _ in 0..pomoc {
                s.spawn(petla);
            }
            petla();
        });
        pomocnicy.fetch_add(pomoc, SeqCst);
        pr.dalej()?;
        duze.iter().for_each(zapisz);
        Ok(())
    };
    let robotnik = |nr: usize| loop {
        let _r = if nr > 0 {
            match pr.reg.rezerwuj(ram, &st_rez) {
                Some(r) => Some(r),
                None => return,
            }
        } else {
            None
        };
        let k = nast.fetch_add(1, SeqCst);
        if k >= kolejka.len() || przerwij.lock().unwrap().is_some() {
            st_rez.anuluj();
            return;
        }
        let w = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| blok(kolejka[k])));
        if let Err(e) = w.unwrap_or_else(|_| blad("wewnętrzny błąd rozpakowania")) {
            przerwij.lock().unwrap().get_or_insert(e);
        }
    };
    std::thread::scope(|s| {
        for i in 0..pr.reg.watki().min(kolejka.len()) {
            let r = &robotnik;
            s.spawn(move || r(i));
        }
    });
    let powod = przerwij.lock().unwrap().take();
    if let Some(e) = powod {
        for (nr, s) in stany.iter().enumerate() {
            let mut st = s.lock().unwrap_or_else(|e| e.into_inner());
            popsuty(nr, &mut st, ANULOWANO.into());
        }
        return Err(e);
    }
    // czasy folderów na końcu, bo zapis plików je zmienia
    for (s, nr) in foldery.iter().rev() {
        use std::os::windows::fs::OpenOptionsExt;
        if let (Some(t), Ok(f)) = (czas(idx.pliki[*nr].czas), File::options().write(true).custom_flags(0x0200_0000).open(s)) {
            let _ = f.set_times(std::fs::FileTimes::new().set_modified(t));
        }
        atrybuty(s, idx.pliki[*nr].atrybuty);
    }
    pod.bledy = bledy.into_inner().unwrap();
    for nr in spoznione.into_inner().unwrap() {
        pod.plikow -= 1;
        pod.bajtow -= idx.pliki[nr].rozm;
        pod.pominiete.push(format!("{}: plik już istnieje", idx.pliki[nr].nazwa));
    }
    pod.plikow -= pod.bledy.len().min(pod.plikow as usize) as u64;
    Ok(pod)
}

/// Pełny test: fragmenty naprawcze (bez hasła) i, gdy jest dostęp, każdy blok i plik.
pub fn sprawdz(p: &Path, d: &Dostep, pr: &Praca) -> Wynik<serde_json::Value> {
    let a = Archiwum::otworz(p)?;
    let napr = a.nag.naprawa.map(|r| {
        let _ram = pr.reg.rezerwuj(crate::naprawa::pamiec(a.nag.dane, &r), &pr.st).ok_or(ANULOWANO)?;
        crate::naprawa::sprawdz(&a, pr)
    });
    let napr = napr.transpose()?;
    let mut szcz: Vec<String> = vec![];
    if a.nag_zapasowy {
        szcz.push("uszkodzony nagłówek, użyto kopii".into());
    }
    if let Some(n) = napr.as_ref().filter(|n| n.uszkodzone > 0) {
        szcz.push(format!("uszkodzone fragmenty: {} z {}", n.uszkodzone, n.fragmentow));
    }
    let mut zle = false;
    let mut pelny = false;
    if a.nag.krypto.as_ref().is_none_or(|k| k.jest_czym_otworzyc(d)) {
        let kl = a.klucze(d)?;
        match a.indeks(kl.as_ref()) {
            Ok((i, zapasowy)) => {
                if zapasowy {
                    szcz.push("uszkodzony spis plików, użyto kopii".into());
                }
                let w = przebieg(&a, &i, kl.as_ref(), None, None, Kolizja::Pomin, "Test", None, pr)?;
                pelny = true;
                zle = zapasowy || !w.bledy.is_empty();
                szcz.extend(w.bledy);
            }
            Err(e) => {
                zle = true;
                szcz.push(e);
            }
        }
    } else {
        szcz.push("sprawdzono bez hasła: tylko całość zapisu, bez zawartości plików".into());
    }
    let u = napr.as_ref().map_or(0, |n| n.uszkodzone);
    let do_naprawy = napr.as_ref().is_some_and(|n| n.stracone_pasy == 0);
    let stan = match (zle || u > 0 || a.nag_zapasowy, do_naprawy) {
        (false, _) => "dobre",
        (true, true) => "do_naprawy",
        _ => "uszkodzone",
    };
    Ok(serde_json::json!({"stan": stan, "uszkodzone_fragmenty": u, "pelny": pelny, "szczegoly": szcz}))
}
