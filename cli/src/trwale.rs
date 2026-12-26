//! Zadania zapisane na dysku: po wyłączeniu komputera, zaniku prądu albo zabiciu programu następny silnik je podejmuje.
//! Każdy silnik ma własny plik `zadania_*.dat` i trzyma blokadę na `zadania_*.lock`; wolna blokada znaczy, że właściciel
//! już nie działa. Są tu hasła do archiwów, więc całość szyfruje Windows (DPAPI), jak hasła domyślne.
use crate::komputer::{plik_danych, podmien};
use crate::polecenia::Polecenie;
use rdzen::Wynik;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

/// Po tylu awariach z rzędu zadanie czeka na decyzję użytkownika, zamiast wywracać program od nowa.
pub const NAJWIECEJ_PROB: u32 = 3;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Powod {
    /// zniknął dysk: ruszy sam, gdy dysk wróci
    Dysk,
    Miejsce,
    Blad,
    Awarie,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Stoi {
    pub powod: Powod,
    pub blad: String,
}
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Trwale {
    pub uid: String,
    pub p: Polecenie,
    /// liczyło się w chwili zapisu
    pub trwa: bool,
    /// ile razy z rzędu program zniknął w trakcie tego zadania
    pub proby: u32,
    /// ile razy z rzędu przerwał je zanik dysku
    pub proby_dysku: u32,
    /// ścieżki i dyski, na których leżały na początku
    pub dyski: Vec<(PathBuf, String)>,
    pub pauza: bool,
    pub stoi: Option<Stoi>,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Zapisane {
    pub zadania: Vec<Trwale>,
    /// planowana przerwa trwa do tej chwili (sekundy unix); 0 = nie ma przerwy
    pub wznow_o: i64,
    /// anulowane, gdy ich dysk był odłączony: pliki robocze do usunięcia, kiedy wróci
    pub sprzatanie: Vec<Trwale>,
}

/// Te zadania da się podjąć po przerwaniu (nie wszystkie od miejsca, w którym stanęły).
pub fn zapisywalne(cmd: &str) -> bool {
    matches!(cmd, "spakuj" | "zaszyfruj" | "rozpakuj" | "odszyfruj" | "sprawdz" | "napraw")
}
/// Czy po przerwaniu zostaje to, co już zrobiono.
pub fn od_miejsca(p: &Polecenie) -> bool {
    match p.cmd.as_str() {
        "zaszyfruj" => true,
        "spakuj" => p.format == "szw",
        c => matches!(c, "rozpakuj" | "odszyfruj"),
    }
}

pub fn nowy_uid() -> String {
    static NR: AtomicU32 = AtomicU32::new(0);
    let czas = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos() as u64);
    format!("{:x}{:x}", czas ^ ((std::process::id() as u64) << 40), NR.fetch_add(1, Relaxed))
}

/// Po tylu dniach lista, której Windows nie umie odszyfrować, przestaje być próbowana przy każdym starcie.
const NIECZYTELNA_DNI: u64 = 30;

/// Znak dla innych silników, że ten proces pracuje, choć nie ma listy zadań (archiwizacja z harmonogramu).
pub struct Pracuje(Option<(PathBuf, File)>);
pub fn pracuje() -> Pracuje {
    let f = || {
        let p = plik_danych(&format!("pracuje_{}.lock", std::process::id())).ok()?;
        std::fs::create_dir_all(p.parent()?).ok()?;
        let z = File::create(&p).ok()?;
        z.try_lock().ok()?;
        Some((p, z))
    };
    Pracuje(f())
}
impl Drop for Pracuje {
    fn drop(&mut self) {
        if let Some((p, z)) = self.0.take() {
            drop(z);
            let _ = std::fs::remove_file(p);
        }
    }
}
/// Czy na tym koncie liczy coś inny silnik: dokańcza zadania w tle albo robi kopię z harmonogramu. `moj`: własna lista zadań.
/// Silnik bez zapisanych zadań (samo otwarte okno) nie ma pliku `.dat`, więc się nie liczy.
pub fn inne_pracuja(moj: Option<&Magazyn>) -> bool {
    let Ok(f) = plik_danych("") else { return false };
    std::fs::read_dir(f).into_iter().flatten().flatten().map(|e| e.path()).any(|p| {
        let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let liczy = n.ends_with(".lock") && (n.starts_with("pracuje_") || n.starts_with("zadania_") && p.with_extension("dat").exists());
        liczy && !moj.is_some_and(|m| p == m.plik.with_extension("lock")) && File::options().write(true).open(&p).is_ok_and(|z| matches!(z.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
    })
}

/// Pliki list z tego konta; `zywe`: tylko tych silników, które jeszcze działają, inaczej tylko porzucone.
fn listy(zywe: bool) -> Vec<PathBuf> {
    let Ok(f) = plik_danych("") else { return vec![] };
    let mut l: Vec<PathBuf> = std::fs::read_dir(f).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| {
        let nasza = p.extension().is_some_and(|e| e == "dat") && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("zadania_"));
        nasza && File::options().write(true).open(p.with_extension("lock")).is_ok_and(|z| z.try_lock().is_err()) == zywe
    }).collect();
    l.sort();
    l
}
fn odczytaj(p: &Path) -> Option<Zapisane> {
    let b = harmonogram::dpapi(&std::fs::read(p).ok()?, false).map(zeroize::Zeroizing::new)?;
    serde_json::from_slice(&b).ok()
}
/// Zapisane zadania, bez przejmowania ich.
pub fn na_dysku(zywe: bool) -> Vec<Trwale> {
    listy(zywe).iter().filter_map(|p| odczytaj(p)).flat_map(|z| z.zadania).collect()
}
/// Lista po zamkniętym silniku, której nie da się odczytać.
pub fn nieczytelne() -> Option<PathBuf> {
    listy(false).into_iter().find(|p| odczytaj(p).is_none())
}

pub struct Magazyn {
    plik: PathBuf,
    zamek: Option<File>,
    /// listy, których Windows nie umiał teraz odszyfrować: czekają na dysku na następny start
    nieczytelne: Mutex<Vec<PathBuf>>,
}
impl Magazyn {
    pub fn nowy() -> Wynik<Magazyn> {
        let zle = |e: std::io::Error| format!("nie mogę zapisać listy zadań: {e}");
        let f = plik_danych("")?;
        std::fs::create_dir_all(&f).map_err(zle)?;
        let mut ostatni = None;
        for _ in 0..10 {
            let plik = f.join(format!("zadania_{}.dat", nowy_uid()));
            match File::create(plik.with_extension("lock")) {
                // inny silnik mógł właśnie uznać świeżą blokadę za porzuconą
                Ok(z) if z.try_lock().is_ok() => return Ok(Magazyn { plik, zamek: Some(z), nieczytelne: Mutex::default() }),
                Ok(_) => {}
                Err(e) => ostatni = Some(e),
            }
        }
        Err(ostatni.map_or("nie mogę zapisać listy zadań".into(), zle))
    }

    /// Czy inny silnik też ma zapisane zadania.
    pub fn sa_cudze(&self) -> bool {
        let zle = self.nieczytelne.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::read_dir(self.plik.parent().unwrap_or(Path::new(""))).into_iter().flatten().flatten().map(|e| e.path()).any(|p| {
            p != self.plik && !zle.contains(&p) && p.extension().is_some_and(|e| e == "dat") && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("zadania_"))
        })
    }

    /// Pusta lista usuwa plik.
    pub fn zapisz(&self, z: &Zapisane) -> Wynik<()> {
        let zle = |e: std::io::Error| format!("nie mogę zapisać listy zadań: {e}");
        if z.zadania.is_empty() && z.sprzatanie.is_empty() && z.wznow_o == 0 {
            return match std::fs::remove_file(&self.plik) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(zle(e)),
                _ => Ok(()),
            };
        }
        let j = zeroize::Zeroizing::new(serde_json::to_vec(z).map_err(|e| e.to_string())?);
        let b = harmonogram::dpapi(&j, true).ok_or("Windows nie zdołał zabezpieczyć listy zadań")?;
        podmien(&self.plik, &b).map_err(zle)
    }

    /// Zadania po silnikach, które już nie działają. `przejmij` zapisuje je u siebie, a dopiero potem znikają stare pliki.
    /// Drugi wynik: pliki, których nie dało się odczytać.
    pub fn porzucone(&self, przejmij: impl FnOnce(Zapisane) -> Wynik<()>) -> Wynik<Vec<PathBuf>> {
        let (mut razem, mut pliki, mut zle) = (Zapisane::default(), vec![], vec![]);
        let wszystkie = std::fs::read_dir(self.plik.parent().unwrap_or(Path::new(""))).map_err(|e| e.to_string())?;
        for p in wszystkie.flatten().map(|e| e.path()) {
            let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let nasz = p.with_extension("") == self.plik.with_extension("");
            if nasz || !n.starts_with("zadania_") || !(n.ends_with(".lock") || n.ends_with(".dat")) {
                continue;
            }
            let zamek = p.with_extension("lock");
            if pliki.iter().any(|(z, _): &(PathBuf, File)| *z == zamek) {
                continue;
            }
            let Ok(z) = File::options().create(true).truncate(false).write(true).open(&zamek) else { continue };
            if z.try_lock().is_err() {
                continue;
            }
            let dat = p.with_extension("dat");
            if zle.contains(&dat) {
                continue;
            }
            match std::fs::read(&dat) {
                Ok(b) => match harmonogram::dpapi(&b, false).map(zeroize::Zeroizing::new).map(|b| serde_json::from_slice::<Zapisane>(&b).ok()) {
                    // chwilowa odmowa Windows (klucze konta jeszcze niedostępne) nie może zabrać zadań na zawsze
                    None if !std::fs::metadata(&dat).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|w| w.as_secs() > NIECZYTELNA_DNI * 86400)) => {
                        zle.push(dat);
                        continue;
                    }
                    Some(Some(s)) => {
                        razem.wznow_o = razem.wznow_o.max(s.wznow_o);
                        razem.sprzatanie.extend(s.sprzatanie);
                        for t in s.zadania {
                            // zabity w trakcie przejmowania silnik mógł zostawić to samo zadanie w dwóch plikach
                            if !razem.zadania.iter().any(|x| x.uid == t.uid) {
                                razem.zadania.push(t);
                            }
                        }
                    }
                    _ => {
                        // drugi raz nie ma po co próbować, ale kasować cudzych danych też nie
                        let _ = std::fs::rename(p.with_extension("dat"), p.with_extension("zle"));
                        zle.push(p.with_extension("zle"));
                    }
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => continue,
            }
            pliki.push((zamek, z));
        }
        self.nieczytelne.lock().unwrap_or_else(|e| e.into_inner()).clone_from(&zle);
        przejmij(razem)?;
        for (p, z) in pliki {
            let _ = std::fs::remove_file(p.with_extension("dat"));
            let _ = std::fs::remove_file(p.with_extension("nowy"));
            drop(z);
            let _ = std::fs::remove_file(p);
        }
        Ok(zle)
    }
}
impl Drop for Magazyn {
    fn drop(&mut self) {
        drop(self.zamek.take());
        // z zapisanymi zadaniami oba pliki czekają na następny silnik
        if !self.plik.exists() {
            let _ = std::fs::remove_file(self.plik.with_extension("lock"));
        }
    }
}

/// Dysk pod każdą ścieżką zadania; pusty, gdy już na początku go nie było.
pub fn dyski(p: &Polecenie) -> Vec<(PathBuf, String)> {
    // zaczęte archiwum ma już klucze w dzienniku postępu, więc nośnik z kluczem może leżeć w szufladzie
    let klucze = if p.archiwum.is_empty() { [&p.cel; 2] } else { [&p.klucz, &p.plik_klucz] };
    let s = p.wejscie.iter().chain([&p.archiwum, &p.cel, &p.tmp]).chain(klucze).filter(|s| !s.is_empty());
    let mut w: Vec<(PathBuf, String)> = vec![];
    for s in s.map(PathBuf::from) {
        // jedna ścieżka z każdego dysku wystarczy; dysk zamontowany w folderze rozpozna numer woluminu
        let d = wolumin(&s).unwrap_or_default();
        if d.is_empty() || !w.iter().any(|x| x.1 == d) {
            w.push((s, d));
        }
        if w.len() >= 26 {
            break;
        }
    }
    w
}
/// Także dla samego dysku („E:\\”), który nie ma folderu nad sobą.
fn wolumin(p: &Path) -> Option<String> {
    rdzen::dysk::wolumin(&p.join("x"))
}
pub fn dyski_wrocily(d: &[(PathBuf, String)]) -> bool {
    // część dysków sieciowych i podstawionych liter nie podaje numeru: wtedy wystarczy, że dysk odpowiada
    d.iter().all(|(p, w)| if w.is_empty() { rdzen::dysk::dostepny(p) } else { wolumin(p).is_some_and(|x| x == *w) })
}
