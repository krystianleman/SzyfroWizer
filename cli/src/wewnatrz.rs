//! Rozpakowanie, także archiwum w archiwum: gdy w środku jest tylko jedno archiwum (ewentualnie z plikiem .txt),
//! od razu rozpakowuje i je. Zewnętrzne trafia wtedy do folderu tymczasowego w folderze docelowym, a plik wewnętrznego
//! archiwum znika dopiero po udanym rozpakowaniu. Przy każdym kłopocie zostaje w folderze docelowym.
use crate::hasla::{self, Proba};
use crate::polecenia::{czesc_archiwum, to_szw, Polecenie};
use obce::Kolizja;
use rdzen::format::Archiwum;
use rdzen::{blad, rozpakuj as szw, Praca, Wynik, ANULOWANO};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::SystemTime;

/// Archiwum potrafi zawierać samo siebie, więc zagłębianie ma granicę.
const NAJGLEBIEJ: usize = 5;
/// Części archiwum bywa sporo; przy dłuższym spisie i tak nie jest to jedno archiwum.
const NAJWIECEJ_WPISOW: usize = 1000;

#[derive(Default)]
pub struct Wypakowane {
    pub plikow: u64,
    pub bajtow: u64,
    pub pominiete: Vec<String>,
    pub bledy: Vec<String>,
    /// nazwy archiwów z wnętrza, które też rozpakowano
    pub wewnetrzne: Vec<String>,
    /// dlaczego archiwum z wnętrza zostało nierozpakowane
    pub problem: Option<String>,
}

pub fn rozpakuj(p: &Polecenie, cel: &Path, kol: Kolizja, pr: &Praca) -> Wynik<Wypakowane> {
    poziom(p, cel, kol, &[], 0, pr)
}

fn rozdziel(n: &str) -> (&str, &str) {
    n.rsplit_once('/').unwrap_or(("", n))
}
fn nazwa_archiwum(n: &str) -> bool {
    let bez = n.strip_suffix(".001").unwrap_or(n);
    bez.ends_with(".szw") || obce::po_rozszerzeniu(Path::new(bez)).is_some()
}
/// Jedyne archiwum w spisie (z częściami, w jednym folderze), obok którego jest najwyżej jeden plik .txt.
/// Wpis: nazwa z `/`, czy folder.
fn samo_archiwum(wpisy: &[(String, bool)]) -> Option<String> {
    let mut pliki: Vec<(String, &str)> = wpisy.iter().filter(|w| !w.1).map(|w| (w.0.to_lowercase(), w.0.as_str())).collect();
    pliki.sort();
    // pusty folder to też zawartość
    if wpisy.iter().filter(|w| w.1).any(|w| { let f = w.0.trim_end_matches('/').to_lowercase() + "/"; !pliki.iter().any(|p| p.0.starts_with(&f)) }) {
        return None;
    }
    let (teksty, reszta): (Vec<_>, Vec<_>) = pliki.into_iter().partition(|p| p.0.ends_with(".txt"));
    // po sortowaniu pierwsza część stoi przed następnymi
    let (glowny, oryginal) = reszta.iter().find(|p| nazwa_archiwum(&p.0))?;
    let (folder, nazwa) = rozdziel(glowny);
    let czesc = czesc_archiwum(nazwa);
    let ile = reszta.iter().filter(|p| p.0 == *glowny).count();
    let razem = reszta.iter().all(|p| p.0 == *glowny || (rozdziel(&p.0).0 == folder && czesc(rozdziel(&p.0).1)));
    (teksty.len() <= 1 && ile == 1 && razem).then(|| oryginal.to_string())
}

/// Folder na zewnętrzne archiwum; znika razem z zawartością.
struct Tymczasowy(PathBuf);
impl Tymczasowy {
    fn nowy(cel: &Path) -> Wynik<Self> {
        static NR: AtomicU32 = AtomicU32::new(0);
        let zle = |e: std::io::Error| format!("nie można utworzyć folderu w „{}”: {e}", cel.display());
        std::fs::create_dir_all(cel).map_err(zle)?;
        loop {
            let f = cel.join(format!(".szw_{:x}_{:x}.tmp", std::process::id(), NR.fetch_add(1, Relaxed)));
            match std::fs::create_dir(&f) {
                Ok(()) => return Ok(Tymczasowy(f)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(zle(e)),
            }
        }
    }
    /// Zawartość jako wpisy: nazwa z `/`, czy folder.
    fn spis(&self) -> Wynik<Vec<(String, bool)>> {
        let (mut w, mut stos) = (vec![], vec![String::new()]);
        while let Some(f) = stos.pop() {
            for e in std::fs::read_dir(self.0.join(&f)).map_err(|e| e.to_string())? {
                let e = e.map_err(|e| e.to_string())?;
                let n = format!("{f}{}", e.file_name().to_string_lossy());
                let folder = e.file_type().map_err(|e| e.to_string())?.is_dir();
                if folder {
                    stos.push(format!("{n}/"));
                }
                w.push((n, folder));
            }
        }
        w.sort();
        Ok(w)
    }
}
impl Drop for Tymczasowy {
    fn drop(&mut self) {
        obce::skasuj(&self.0);
    }
}

type Stan = Option<(u64, Option<SystemTime>)>;
fn stan(p: &Path) -> Stan {
    std::fs::symlink_metadata(p).ok().map(|m| (m.len(), m.modified().ok()))
}
/// Zapis przez dowiązanie mógłby trafić poza folder docelowy.
fn przez_dowiazanie(cel: &Path, folder: &str) -> bool {
    let mut p = cel.to_path_buf();
    folder.split('/').filter(|x| !x.is_empty()).any(|x| { p.push(x); std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) })
}
/// Zastąpienie rozpakowywanego archiwum plikiem z jego wnętrza zniszczyłoby resztę zawartości.
fn bez_zastapienia(kol: Kolizja, zderzenie: bool) -> Kolizja {
    if zderzenie && kol == Kolizja::Nadpisz { Kolizja::ZmienNazwe } else { kol }
}
fn chroniony(nazwa: &str, chronione: &[String]) -> bool {
    let n = rozdziel(nazwa).1.to_lowercase();
    chronione.iter().any(|c| *c == n)
}

/// Przenosi plik z folderu tymczasowego do docelowego; Some = powód pominięcia.
/// `dalszy`: zadanie wznowione, więc taki sam plik w folderze docelowym jest nasz.
fn przenies(tmp: &Path, nazwa: &str, cel: &Path, kol: Kolizja, dalszy: bool) -> Wynik<Option<String>> {
    let pomin = |p: &str| Ok(Some(format!("{nazwa} ({p})")));
    if przez_dowiazanie(cel, rozdziel(nazwa).0) {
        return pomin("na ścieżce jest dowiązanie");
    }
    let baza = cel.join(nazwa);
    if dalszy && obce::ta_sama_tresc(&tmp.join(nazwa), &baza) {
        return Ok(None);
    }
    let zle = |e: std::io::Error| format!("nie można zapisać „{}”: {e}", baza.display());
    std::fs::create_dir_all(baza.parent().unwrap_or(cel)).map_err(zle)?;
    let mut dokad = baza.clone();
    if kol == Kolizja::Nadpisz {
        if baza.is_dir() {
            return pomin("istnieje folder o tej nazwie");
        }
    } else {
        // pusty plik zajmuje nazwę, żeby równoległe zadanie nie wzięło tej samej
        let (rdzen, rozsz) = (baza.file_stem().unwrap_or_default().to_string_lossy(), baza.extension().map(|r| format!(".{}", r.to_string_lossy())).unwrap_or_default());
        let mut i = 2;
        while let Err(e) = std::fs::File::create_new(&dokad) {
            // zajęta nazwa folderu daje „odmowę dostępu”, a nie „już istnieje”
            if std::fs::symlink_metadata(&dokad).is_err() {
                return Err(zle(e));
            }
            if kol == Kolizja::Pomin {
                return pomin("plik już istnieje");
            }
            dokad = baza.with_file_name(format!("{rdzen} ({i}){rozsz}"));
            i += 1;
        }
    }
    std::fs::rename(tmp.join(nazwa), &dokad).map(|_| None).map_err(zle)
}

/// Rozpakowuje jedno archiwum. `gdzie` dostaje spis (nazwa, czy folder) i wskazuje folder docelowy.
fn jedno(p: &Polecenie, gdzie: &mut dyn FnMut(&mut dyn Iterator<Item = (&str, bool)>) -> Wynik<(PathBuf, Kolizja)>, etap: &str, pr: &Praca) -> Wynik<Wypakowane> {
    let we = Path::new(&p.archiwum);
    if to_szw(we) {
        let w = szw::rozpakuj_gdzie(we, |i| gdzie(&mut i.pliki.iter().map(|f| (f.nazwa.as_str(), f.folder))), p.wybrane.as_deref(), &p.dostep()?, etap, p.wznowienie().as_ref(), pr)?;
        return Ok(Wypakowane { plikow: w.plikow, bajtow: w.bajtow, pominiete: w.pominiete, bledy: w.bledy, ..Default::default() });
    }
    let l = obce::lista(we, p.haslo())?;
    let (cel, kol) = gdzie(&mut l.iter().map(|w| (w.nazwa.as_str(), w.folder)))?;
    let wybrany = |n: &str| p.wybrane.as_ref().is_none_or(|w| w.iter().any(|x| { let x = x.trim_end_matches('/'); n == x || n.strip_prefix(x).is_some_and(|r| r.starts_with('/')) }));
    pr.postep.etap(etap, l.iter().filter(|x| wybrany(&x.nazwa)).map(|x| x.rozmiar).sum());
    let _ram = pr.reg.rezerwuj(128 << 20, &pr.st).ok_or(ANULOWANO)?;
    let mut krok = |n: u64, plik: &str| {
        pr.postep.zrobione.store(n, Relaxed);
        pr.postep.plik(plik);
        pr.reg.bramka(&pr.st)
    };
    let w = obce::wznow(we, &cel, p.wybrane.as_deref(), p.haslo(), kol, p.wznowienie().as_ref(), &mut krok)?;
    Ok(Wypakowane { plikow: w.plikow, bajtow: w.bajtow, pominiete: w.pominiete, ..Default::default() })
}

/// `chronione`: nazwy plików archiwów zewnętrznych, małymi literami.
fn poziom(p: &Polecenie, cel: &Path, kol: Kolizja, chronione: &[String], nr: usize, pr: &Praca) -> Wynik<Wypakowane> {
    let mut tmp: Option<Tymczasowy> = None;
    if let Some(w) = p.wznowienie() {
        w.sprzatnij(cel);
    }
    let mut gdzie = |spis: &mut dyn Iterator<Item = (&str, bool)>| {
        let (mut wpisy, mut zderzenie) = (vec![], false);
        for (n, f) in spis {
            if wpisy.len() <= NAJWIECEJ_WPISOW {
                wpisy.push((n.to_string(), f));
            }
            zderzenie |= chroniony(n, chronione);
        }
        if p.wewnetrzne && p.wybrane.is_none() && nr < NAJGLEBIEJ && wpisy.len() <= NAJWIECEJ_WPISOW && samo_archiwum(&wpisy).is_some() {
            return Ok((tmp.insert(Tymczasowy::nowy(cel)?).0.clone(), Kolizja::ZmienNazwe));
        }
        Ok((cel.to_path_buf(), bez_zastapienia(kol, zderzenie)))
    };
    let etap = match nr { 0 => "Rozpakowanie".to_string(), 1 => "Rozpakowanie wnętrza".into(), n => format!("Rozpakowanie wnętrza ({n})") };
    let w = jedno(p, &mut gdzie, &etap, pr);
    let Some(tmp) = tmp else { return w };
    let zewnetrzne = Path::new(&p.archiwum).file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let chronione: Vec<String> = chronione.iter().cloned().chain([zewnetrzne]).collect();
    // bez rozpakowania wnętrza: wszystko trafia tam, gdzie trafiłoby od razu
    let zwykle = |w: &mut Wypakowane, pliki: &[(String, bool)]| -> Wynik<()> {
        for (n, _) in pliki.iter().filter(|x| !x.1) {
            w.pominiete.extend(przenies(&tmp.0, n, cel, bez_zastapienia(kol, chroniony(n, &chronione)), p.wznowione)?);
        }
        Ok(())
    };
    let pliki = tmp.spis()?;
    let mut w = match w {
        Ok(w) => w,
        // to, co zdążyło się rozpakować przed błędem, zostaje jak zwykle
        Err(e) => {
            if !pr.st.anulowane() {
                zwykle(&mut Wypakowane::default(), &pliki)?;
            }
            return Err(e);
        }
    };
    let glowny = samo_archiwum(&pliki).filter(|_| w.bledy.is_empty() && w.pominiete.is_empty());
    let Some(glowny) = glowny else {
        zwykle(&mut w, &pliki)?;
        return Ok(w);
    };
    let (folder, nazwa) = rozdziel(&glowny);
    let tekst = pliki.iter().find(|x| !x.1 && x.0.to_lowercase().ends_with(".txt")).map(|x| (x.0.as_str(), stan(&cel.join(&x.0))));
    let wnetrze = Polecenie { archiwum: tmp.0.join(&glowny).to_string_lossy().into_owned(), ..p.clone() };
    let g = if przez_dowiazanie(cel, folder) { blad("na ścieżce jest dowiązanie") } else { wewnetrzne(&wnetrze, &cel.join(folder), kol, &chronione, nr + 1, pr) };
    if pr.st.anulowane() {
        return blad(ANULOWANO);
    }
    let powod = match g {
        Ok(g) if g.bledy.is_empty() => {
            // plik wewnętrznego archiwum nie zostaje, więc nie liczy się do wyniku
            for (n, _) in pliki.iter().filter(|x| !x.1 && Some(x.0.as_str()) != tekst.map(|t| t.0)) {
                w.plikow = w.plikow.saturating_sub(1);
                w.bajtow = w.bajtow.saturating_sub(std::fs::metadata(tmp.0.join(n)).map_or(0, |m| m.len()));
            }
            (w.plikow, w.bajtow) = (w.plikow + g.plikow, w.bajtow + g.bajtow);
            w.pominiete.extend(g.pominiete);
            w.wewnetrzne.push(nazwa.to_string());
            w.wewnetrzne.extend(g.wewnetrzne);
            w.problem = g.problem;
            if let Some((n, przed)) = tekst {
                // plik .txt z wnętrza o tej samej nazwie też zostaje
                let kol = if stan(&cel.join(n)) != przed { Kolizja::ZmienNazwe } else { bez_zastapienia(kol, chroniony(n, &chronione)) };
                w.pominiete.extend(przenies(&tmp.0, n, cel, kol, p.wznowione)?);
            }
            return Ok(w);
        }
        Ok(g) => format!("uszkodzone pliki: {}", g.bledy.len()),
        Err(e) if e.starts_with("HASLO:") => "potrzebne jest inne hasło lub klucz".into(),
        Err(e) => e.trim_end_matches('.').to_string(),
    };
    w.problem = Some(format!("archiwum z wnętrza „{nazwa}” zostało nierozpakowane ({powod})"));
    zwykle(&mut w, &pliki)?;
    Ok(w)
}

/// Wewnętrzne archiwum próbuje podanego hasła, a potem domyślnych. Sprawdzenie przed rozpakowaniem, żeby nie zostawiać śladów.
fn wewnetrzne(p: &Polecenie, cel: &Path, kol: Kolizja, chronione: &[String], nr: usize, pr: &Praca) -> Wynik<Wypakowane> {
    let bez = Polecenie { haslo: String::new(), klucz: String::new(), plik_klucz: String::new(), ..p.clone() };
    for q in [p.clone(), bez] {
        let q = match hasla::dobierz(&q, pr)? {
            Proba::Trafione { haslo, .. } => Polecenie { haslo, ..q },
            Proba::Zadne => continue,
            Proba::Zbedna if pasuje(&q, pr) => q,
            Proba::Zbedna => continue,
        };
        return poziom(&q, cel, kol, chronione, nr, pr);
    }
    blad("HASLO: żadne hasło nie pasuje")
}
/// Inny kłopot niż hasło zgłosi samo rozpakowanie.
fn pasuje(p: &Polecenie, pr: &Praca) -> bool {
    let we = Path::new(&p.archiwum);
    if to_szw(we) {
        let Ok(a) = Archiwum::otworz(we) else { return true };
        return a.nag.krypto.is_none() || p.dostep().is_ok_and(|d| a.klucze(&d).is_ok());
    }
    obce::haslo_pasuje(we, &p.haslo, &mut || pr.reg.bramka(&pr.st)).unwrap_or(true)
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn rozpoznaje_samo_archiwum() {
        let s = |n: &[&str]| samo_archiwum(&n.iter().map(|x| (x.trim_end_matches('/').to_string(), x.ends_with('/'))).collect::<Vec<_>>());
        for (n, w) in [
            (&["A.ZIP"][..], Some("A.ZIP")),
            (&["a.7z", "Czytaj.TXT"], Some("a.7z")),
            (&["f/", "f/a.tar.gz", "czytaj.txt"], Some("f/a.tar.gz")),
            (&["a.szw.002", "a.szw.001"], Some("a.szw.001")),
            (&["a.part2.rar", "a.part1.rar", "a.part3.rar"], Some("a.part1.rar")),
            (&["a.r00", "a.rar"], Some("a.rar")),
            (&[], None),
            (&["a.txt"], None),
            (&["a.zip", "b.zip"], None),
            (&["a.zip", "a.txt", "b.txt"], None),
            (&["a.zip", "a.pdf"], None),
            (&["a.zip", "pusty/"], None),
            (&["a.zip", "a.zip"], None),
            (&["x/a.szw.001", "y/a.szw.002"], None),
            (&["umowa.docx"], None),
            (&["program.jar", "a.txt"], None),
        ] {
            assert_eq!(s(n).as_deref(), w, "{n:?}");
        }
    }
}
