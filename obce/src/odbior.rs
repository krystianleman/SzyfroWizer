//! Wspólna strona odbiorcza wszystkich formatów: wybór plików, kolizje, bezpieczny zapis,
//! czasy modyfikacji, postęp i przerwanie. Bez folderu docelowego tylko sprawdza dane.

use crate::awarie::{self, Wznowienie};
use crate::sciezki::{self, Tymczasowy};
use crate::{Kolizja, Krok, Podsumowanie, Wynik, ANULOWANO};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Co ile bajtów pytamy `Krok`.
const PORCJA: u64 = 1 << 16;

pub struct Odbior<'a> {
    cel: Option<PathBuf>,
    /// nazwa -> czy znaleziona w archiwum
    wybrane: Option<HashMap<String, bool>>,
    kolizja: Kolizja,
    krok: Krok<'a>,
    od_kroku: u64,
    wynik: Podsumowanie,
    /// nazwa z archiwum -> gdzie jest rozpakowany plik
    gdzie: HashMap<String, Miejsce>,
    /// ścieżka docelowa małymi literami -> nazwa z archiwum, która ją zajęła
    zajete: HashMap<String, String>,
    foldery: Vec<(PathBuf, SystemTime)>,
    znane: HashSet<PathBuf>,
    /// Gdy suma kontrolna obejmuje cały strumień (TAR.GZ itp.), pliki czekają tu pod nazwami
    /// tymczasowymi aż do sprawdzenia końca.
    odlozone: Option<Vec<Gotowy>>,
    /// Rozpakowywane archiwum (ścieżka pełna) i czy to RAR, który może mieć więcej części.
    archiwum: Option<(PathBuf, bool)>,
    /// Powtórzona nazwa to zwykła nowsza wersja pliku (dopisywany TAR), nie trzeba ostrzegać.
    powtorki_zwykle: bool,
    /// Dokańczanie przerwanego rozpakowania.
    wznowienie: Option<Wznowienie>,
    bufor: Vec<u8>,
}

struct Miejsce {
    cel: PathBuf,
    odlozony: Option<usize>,
}

struct Gotowy {
    tmp: Tymczasowy,
    cel: Docelowe,
    nazwa: String,
}

/// Wynik rozstrzygania kolizji.
struct Docelowe {
    sciezka: PathBuf,
    /// Ścieżka z archiwum, przed ewentualną zmianą nazwy.
    baza: PathBuf,
    sposob: Sposob,
}

#[derive(Clone, Copy, PartialEq)]
enum Sposob {
    /// Wolno zastąpić to, co jest pod nazwą docelową.
    Zastap,
    /// Gdy ktoś w międzyczasie zajął nazwę: następna wolna.
    NowaNazwa,
    /// Gdy ktoś w międzyczasie zajął nazwę: plik pominięty.
    Pomin,
}

/// Plik w trakcie zapisu (albo samego sprawdzania, gdy `dokad` puste).
pub struct Pisarz {
    nazwa: String,
    dokad: Option<(Tymczasowy, Docelowe)>,
    czas: Option<SystemTime>,
    bajtow: u64,
}

impl Pisarz {
    pub fn bajtow(&self) -> u64 {
        self.bajtow
    }
}

impl<'a> Odbior<'a> {
    pub fn nowy(cel: Option<PathBuf>, wybrane: Option<&[String]>, kolizja: Kolizja, krok: Krok<'a>) -> Self {
        Odbior {
            cel,
            wybrane: wybrane.map(|w| w.iter().map(|n| (sciezki::ujednolic(n), false)).collect()),
            kolizja,
            krok,
            od_kroku: 0,
            wynik: Podsumowanie::default(),
            gdzie: HashMap::new(),
            zajete: HashMap::new(),
            foldery: Vec::new(),
            znane: HashSet::new(),
            odlozone: None,
            archiwum: None,
            powtorki_zwykle: false,
            wznowienie: None,
            bufor: vec![0; 1 << 17],
        }
    }

    /// Plik o tej samej nazwie co samo archiwum nie może go zastąpić.
    pub fn chron(&mut self, archiwum: &Path, rar: bool) {
        self.archiwum = std::fs::canonicalize(sciezki::dluga(archiwum)).ok().map(|p| (p, rar));
    }

    pub fn wznow(&mut self, w: &Wznowienie) {
        if let Some(c) = &self.cel {
            w.sprzatnij(c);
        }
        self.wznowienie = Some(w.clone());
    }

    /// Istniejące pliki, które mogły powstać z tej nazwy przed przerwaniem: „a.txt”, „a (2).txt”…
    fn wczesniejsze<'p>(&'p self, p: &'p Path) -> impl Iterator<Item = PathBuf> + use<'p, 'a> {
        let rdzen = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let rozsz = p.extension().map(|r| format!(".{}", r.to_string_lossy())).unwrap_or_default();
        std::iter::once(p.to_path_buf())
            .chain((2u32..).map(move |i| p.with_file_name(format!("{rdzen} ({i}){rozsz}"))))
            // przy „Zastąp” i „Pomiń” plik mógł trafić tylko pod własną nazwę
            .take(if self.kolizja == Kolizja::ZmienNazwe { usize::MAX } else { 1 })
            .take_while(|k| std::fs::symlink_metadata(k).is_ok())
            .filter(|k| !self.zajete.contains_key(&klucz(k)))
    }

    /// Przy wznowieniu: plik rozpakowany przed przerwaniem (ten sam rozmiar i suma) liczy się jako gotowy.
    pub fn juz_jest(&mut self, nazwa: &str, rozmiar: u64, crc: u32) -> bool {
        let Some(cel) = self.cel.as_ref().filter(|_| self.wznowienie.is_some() && !self.gdzie.contains_key(nazwa)) else { return false };
        let Some(p) = sciezki::bezpieczna_sciezka(cel, nazwa) else { return false };
        // ścieżkę przez dowiązanie odrzuci zwykły zapis
        if p.parent().is_none_or(|f| self.utworz_folder(f).is_err()) {
            return false;
        }
        let jest = self.wczesniejsze(&p).find(|k| std::fs::symlink_metadata(k).is_ok_and(|m| m.is_file() && m.len() == rozmiar) && awarie::crc(k) == Some(crc));
        let Some(k) = jest else { return false };
        self.zajete.insert(klucz(&k), nazwa.to_string());
        self.gdzie.insert(nazwa.to_string(), Miejsce { cel: k, odlozony: None });
        self.wynik.plikow += 1;
        self.wynik.bajtow += rozmiar;
        true
    }

    fn to_archiwum(&self, p: &Path) -> bool {
        let Some((a, rar)) = &self.archiwum else { return false };
        let Ok(p) = std::fs::canonicalize(p) else { return false };
        p == *a || (*rar && p.parent() == a.parent() && zestaw_rar(&p).is_some_and(|z| Some(z) == zestaw_rar(a)))
    }

    pub fn powtorki_zwykle(&mut self) {
        self.powtorki_zwykle = true;
    }

    /// Zmiana nazw dopiero w `zakoncz`, po sprawdzeniu całego strumienia.
    pub fn odkladaj(&mut self) {
        self.odlozone.get_or_insert_with(Vec::new);
    }

    /// Czy plik jest wybrany (sam albo przez folder nadrzędny).
    pub fn chce(&mut self, nazwa: &str) -> bool {
        let Some(w) = &mut self.wybrane else { return true };
        let mut n = nazwa;
        loop {
            if let Some(trafiona) = w.get_mut(n) {
                *trafiona = true;
                return true;
            }
            match n.rfind('/') {
                Some(i) => n = &n[..i],
                None => return false,
            }
        }
    }

    pub fn pomin(&mut self, nazwa: &str, powod: &str) {
        self.wynik.pominiete.push(format!("{nazwa} ({powod})"));
    }

    pub fn uwaga(&mut self, tekst: String) {
        self.wynik.pominiete.push(tekst);
    }

    /// Postęp i pytanie, czy przerwać.
    pub fn krok(&mut self, nazwa: &str) -> Wynik<()> {
        self.od_kroku = 0;
        if (self.krok)(self.wynik.bajtow, nazwa) {
            Ok(())
        } else {
            Err(ANULOWANO.into())
        }
    }

    fn miejsce(&mut self, nazwa: &str) -> Option<PathBuf> {
        let s = sciezki::bezpieczna_sciezka(self.cel.as_ref()?, nazwa);
        if s.is_none() {
            self.pomin(nazwa, "niebezpieczna albo niedozwolona nazwa");
        }
        s
    }

    /// Tworzy brakujące foldery. Err = powód pominięcia pliku.
    fn utworz_folder(&mut self, folder: &Path) -> Result<(), String> {
        let Some(cel) = &self.cel else { return Ok(()) };
        if folder == cel.as_path() || self.znane.contains(folder) {
            return Ok(());
        }
        let wznowienie = self.wznowienie.clone().unwrap_or_default();
        let wzgledna = folder.strip_prefix(cel).map_err(|_| "ścieżka poza folderem docelowym")?.to_path_buf();
        let mut p = cel.clone();
        for czlon in wzgledna.components() {
            p.push(czlon);
            if self.znane.contains(&p) {
                continue;
            }
            match std::fs::symlink_metadata(&p) {
                // zapis przez dowiązanie mógłby trafić poza folder docelowy
                Ok(m) if m.file_type().is_symlink() => return Err("na ścieżce jest dowiązanie".into()),
                Ok(m) if m.is_dir() => wznowienie.sprzatnij(&p),
                Ok(_) => return Err("w miejscu folderu jest już plik".into()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => match std::fs::create_dir(&p) {
                    Ok(()) => {}
                    // drugie archiwum rozpakowywane do tego folderu mogło nas właśnie wyprzedzić
                    Err(_) if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) => {}
                    Err(e) => return Err(format!("nie można utworzyć folderu: {e}")),
                },
                Err(e) => return Err(e.to_string()),
            }
            self.znane.insert(p.clone());
        }
        Ok(())
    }

    pub fn folder(&mut self, nazwa: &str, czas: Option<SystemTime>) -> Wynik<()> {
        // wpis „./” to sam folder docelowy
        if self.cel.is_none() || nazwa.is_empty() {
            return Ok(());
        }
        let Some(p) = self.miejsce(nazwa) else { return Ok(()) };
        match self.utworz_folder(&p) {
            Ok(()) => self.foldery.extend(czas.map(|c| (p, c))),
            Err(powod) => self.pomin(nazwa, &powod),
        }
        Ok(())
    }

    /// Ścieżka docelowa po rozstrzygnięciu kolizji; None = plik pominięty.
    fn ustal_cel(&mut self, nazwa: &str, p: PathBuf) -> Option<Docelowe> {
        // ta sama nazwa drugi raz w archiwum: obowiązuje późniejsza wersja
        if let Some(m) = self.gdzie.get(nazwa) {
            let sciezka = m.cel.clone();
            if !self.powtorki_zwykle {
                self.uwaga(format!("{nazwa} (nazwa powtarza się w archiwum; wzięto ostatnią wersję)"));
            }
            return Some(Docelowe { sciezka, baza: p, sposob: Sposob::Zastap });
        }
        let zajal_inny = self.zajete.contains_key(&klucz(&p));
        let zmien = if zajal_inny {
            // np. „A.txt” i „a.txt” z Linuksa: bez zmiany nazwy jeden by przepadł
            true
        } else {
            match std::fs::symlink_metadata(&p) {
                Err(_) => false,
                Ok(m) => match self.kolizja {
                    // plik sprzed przerwania rozpozna `umiesc`
                    Kolizja::Pomin if self.wznowienie.is_some() => false,
                    Kolizja::Pomin => {
                        self.pomin(nazwa, "plik już istnieje");
                        return None;
                    }
                    Kolizja::Nadpisz if m.is_dir() => {
                        self.pomin(nazwa, "istnieje folder o tej nazwie");
                        return None;
                    }
                    // zastąpione archiwum przepadłoby razem z resztą zawartości
                    Kolizja::Nadpisz => self.to_archiwum(&p),
                    Kolizja::ZmienNazwe => true,
                },
            }
        };
        if zmien {
            let sciezka = self.wolna_nazwa(&p)?;
            return Some(Docelowe { sciezka, baza: p, sposob: Sposob::NowaNazwa });
        }
        let sposob = match self.kolizja {
            Kolizja::Nadpisz => Sposob::Zastap,
            Kolizja::Pomin => Sposob::Pomin,
            Kolizja::ZmienNazwe => Sposob::NowaNazwa,
        };
        Some(Docelowe { sciezka: p.clone(), baza: p, sposob })
    }

    fn wolna_nazwa(&self, p: &Path) -> Option<PathBuf> {
        let rdzen = p.file_stem()?.to_string_lossy().into_owned();
        let rozsz = p.extension().map(|r| format!(".{}", r.to_string_lossy())).unwrap_or_default();
        (2u32..)
            .map(|i| p.with_file_name(format!("{rdzen} ({i}){rozsz}")))
            .find(|k| !self.zajete.contains_key(&klucz(k)) && std::fs::symlink_metadata(k).is_err())
    }

    /// Nadaje nazwę docelową. Zwraca miejsce, w którym plik naprawdę jest; None = pominięty.
    fn umiesc(&mut self, nazwa: &str, tmp: &mut Tymczasowy, cel: Docelowe) -> Wynik<Option<PathBuf>> {
        if self.wznowienie.is_some() && cel.sposob != Sposob::Zastap {
            // `Tymczasowy` usunie się sam
            if let Some(k) = self.wczesniejsze(&cel.baza).find(|k| awarie::ta_sama_tresc(tmp.sciezka(), k)) {
                return Ok(Some(k));
            }
        }
        let mut sciezka = cel.sciezka;
        loop {
            let wynik = match cel.sposob {
                Sposob::Zastap => tmp.przenies(&sciezka),
                _ => tmp.przenies_na_wolne(&sciezka),
            };
            match wynik {
                Ok(()) => return Ok(Some(sciezka)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && cel.sposob == Sposob::Pomin => {
                    self.pomin(nazwa, "plik już istnieje");
                    return Ok(None);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && cel.sposob == Sposob::NowaNazwa => {
                    let Some(s) = self.wolna_nazwa(&cel.baza) else { return Ok(None) };
                    sciezka = s;
                }
                Err(e) if awarie::przerywa(&e.to_string()) => return Err(format!("Błąd zapisu {}: {e}", sciezki::ladna(&sciezka))),
                Err(e) => {
                    self.pomin(nazwa, &format!("nie można zapisać: {e}"));
                    return Ok(None);
                }
            }
        }
    }

    /// Zaczyna plik; None = pominięty (powód już zapisany), dane trzeba zignorować.
    pub fn zacznij(&mut self, nazwa: &str, czas: Option<SystemTime>) -> Wynik<Option<Pisarz>> {
        self.krok(nazwa)?;
        let mut pisarz = Pisarz { nazwa: nazwa.to_string(), dokad: None, czas, bajtow: 0 };
        if self.cel.is_none() {
            return Ok(Some(pisarz));
        }
        let Some(p) = self.miejsce(nazwa) else { return Ok(None) };
        let folder = p.parent().map(Path::to_path_buf).unwrap_or_default();
        if let Err(powod) = self.utworz_folder(&folder) {
            self.pomin(nazwa, &powod);
            return Ok(None);
        }
        let Some(p) = self.ustal_cel(nazwa, p) else { return Ok(None) };
        let tmp = Tymczasowy::nowy(&folder)
            .map_err(|e| format!("Nie można zapisać w folderze {}: {e}", sciezki::ladna(&folder)))?;
        pisarz.dokad = Some((tmp, p));
        Ok(Some(pisarz))
    }

    pub fn pisz(&mut self, p: &mut Pisarz, dane: &[u8]) -> Wynik<()> {
        if let Some((tmp, cel)) = &p.dokad {
            tmp.plik().write_all(dane).map_err(|e| format!("Błąd zapisu {}: {e}", sciezki::ladna(&cel.sciezka)))?;
        }
        p.bajtow += dane.len() as u64;
        self.wynik.bajtow += dane.len() as u64;
        self.od_kroku += dane.len() as u64;
        if self.od_kroku >= PORCJA {
            self.krok(&p.nazwa)?;
        }
        Ok(())
    }

    /// Dane kompletne i sprawdzone: ustawia czas i nazwę docelową.
    pub fn zakoncz_plik(&mut self, p: Pisarz) -> Wynik<()> {
        if let Some((mut tmp, cel)) = p.dokad {
            if let Some(c) = p.czas {
                let _ = tmp.plik().set_modified(c); // czas spoza zakresu Windows: zostaje bieżący
            }
            tmp.zamknij();
            let mut odlozony = None;
            let gdzie = if let Some(o) = &mut self.odlozone {
                let sciezka = cel.sciezka.clone();
                odlozony = Some(o.len());
                o.push(Gotowy { tmp, cel, nazwa: p.nazwa.clone() });
                sciezka
            } else {
                match self.umiesc(&p.nazwa, &mut tmp, cel)? {
                    Some(s) => s,
                    None => return Ok(()),
                }
            };
            self.zajete.insert(klucz(&gdzie), p.nazwa.clone());
            self.gdzie.insert(p.nazwa, Miejsce { cel: gdzie, odlozony });
        }
        self.wynik.plikow += 1;
        Ok(())
    }

    /// Cały plik z czytnika. `rozmiar`: zapowiedziany w archiwum, musi się zgadzać.
    /// `blad` zamienia błąd odczytu na komunikat.
    pub fn plik(
        &mut self,
        nazwa: &str,
        czas: Option<SystemTime>,
        rozmiar: Option<u64>,
        r: &mut dyn Read,
        blad: &dyn Fn(io::Error) -> String,
    ) -> Wynik<()> {
        let Some(mut p) = self.zacznij(nazwa, czas)? else {
            return self.przelec(nazwa, r, blad);
        };
        let mut bufor = std::mem::take(&mut self.bufor);
        let wynik = loop {
            let n = match r.read(&mut bufor) {
                Ok(0) => break Ok(()),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(blad(e)),
            };
            if rozmiar.is_some_and(|m| p.bajtow + n as u64 > m) {
                break Err(format!("Uszkodzony plik {nazwa}: danych jest więcej, niż zapowiada archiwum."));
            }
            if let Err(e) = self.pisz(&mut p, &bufor[..n]) {
                break Err(e);
            }
        };
        self.bufor = bufor;
        wynik?;
        if rozmiar.is_some_and(|m| m != p.bajtow) {
            return Err(format!("Uszkodzony plik {nazwa}: brakuje danych."));
        }
        self.zakoncz_plik(p)
    }

    /// Czyta i porzuca dane niewybranego pliku (konieczne w archiwach ciągłych).
    pub fn przelec(&mut self, nazwa: &str, r: &mut dyn Read, blad: &dyn Fn(io::Error) -> String) -> Wynik<()> {
        let mut bufor = std::mem::take(&mut self.bufor);
        let wynik = loop {
            match r.read(&mut bufor) {
                Ok(0) => break Ok(()),
                Ok(n) => self.od_kroku += n as u64,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(blad(e)),
            }
            if self.od_kroku >= PORCJA {
                if let Err(e) = self.krok(nazwa) {
                    break Err(e);
                }
            }
        };
        self.bufor = bufor;
        wynik
    }

    pub fn dowiazanie(&mut self, nazwa: &str) {
        self.pomin(nazwa, "dowiązanie, ze względów bezpieczeństwa nie tworzymy");
    }

    /// Dowiązanie twarde lub odwołanie do pliku z tego samego archiwum: robimy zwykłą kopię.
    pub fn kopia(&mut self, nazwa: &str, zrodlo: &str, czas: Option<SystemTime>) -> Wynik<()> {
        if self.cel.is_none() {
            return Ok(());
        }
        let skad = match self.gdzie.get(zrodlo) {
            None => {
                self.pomin(nazwa, "odwołanie do pliku, którego nie rozpakowano");
                return Ok(());
            }
            Some(m) => match (m.odlozony, &self.odlozone) {
                (Some(i), Some(o)) => o[i].tmp.sciezka().to_path_buf(),
                _ => m.cel.clone(),
            },
        };
        let mut f = std::fs::File::open(&skad).map_err(|e| format!("Błąd odczytu {}: {e}", sciezki::ladna(&skad)))?;
        self.plik(nazwa, czas, None, &mut f, &|e| format!("Błąd odczytu {zrodlo}: {e}"))
    }

    pub fn zakoncz(mut self) -> Wynik<Podsumowanie> {
        // nazwa z archiwum -> gdzie trafiła jej wcześniejsza wersja (None = została pominięta)
        let mut umieszczone: HashMap<String, Option<PathBuf>> = HashMap::new();
        for mut g in self.odlozone.take().unwrap_or_default() {
            let gdzie = match umieszczone.get(&g.nazwa) {
                Some(None) => None,
                Some(Some(s)) => {
                    let cel = Docelowe { sciezka: s.clone(), baza: g.cel.baza, sposob: Sposob::Zastap };
                    self.umiesc(&g.nazwa, &mut g.tmp, cel)?
                }
                None => self.umiesc(&g.nazwa, &mut g.tmp, g.cel)?,
            };
            if gdzie.is_none() {
                self.wynik.plikow -= 1;
            }
            umieszczone.insert(g.nazwa, gdzie);
        }
        // czasy folderów na końcu, bo zapis plików je zmienia; najpierw najgłębsze
        for (p, czas) in self.foldery.iter().rev() {
            let _ = ustaw_czas_folderu(p, *czas);
        }
        if let Some(w) = self.wybrane.take() {
            let mut brak: Vec<String> = w.into_iter().filter(|(_, t)| !t).map(|(n, _)| n).collect();
            brak.sort();
            for n in brak {
                self.pomin(&n, "nie ma w archiwum");
            }
        }
        let bajtow = self.wynik.bajtow;
        (self.krok)(bajtow, "");
        Ok(self.wynik)
    }
}

fn klucz(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// Wspólna nazwa części RAR: „a.part2.rar”, „a.rar”, „a.r00” -> „a”. None = to nie część RAR.
fn zestaw_rar(p: &Path) -> Option<String> {
    let n = p.file_name()?.to_string_lossy().to_lowercase();
    let (rdzen, r) = n.rsplit_once('.')?;
    let cyfry = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if r != "rar" && !(r.len() == 3 && r.is_ascii() && r.as_bytes()[0] >= b'r' && cyfry(&r[1..])) {
        return None;
    }
    Some(match rdzen.rsplit_once(".part") {
        Some((a, nr)) if cyfry(nr) => a.to_string(),
        _ => rdzen.to_string(),
    })
}

fn ustaw_czas_folderu(p: &Path, czas: SystemTime) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};
    std::fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(p)?
        .set_modified(czas)
}
