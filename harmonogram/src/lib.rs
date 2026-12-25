//! Automatyczna archiwizacja: własny spis (`harmonogram.json`) i zadania w Harmonogramie Windows.
//! Pakowania tu nie ma: wykonuje je funkcja podana przez wywołującego.
mod kalendarz;
mod okna;

pub use kalendarz::{dni_miesiaca, Chwila, Kiedy};
pub use okna::dpapi;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::fs::File;
use std::path::{Path, PathBuf};

pub type Wynik<T> = Result<T, String>;
const HISTORIA: usize = 30;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Przebieg {
    /// sekundy unix
    pub kiedy: i64,
    /// ok | niepelne | blad | anulowane
    pub stan: String,
    pub rozmiar: u64,
    pub sekundy: f64,
    pub plik: String,
    pub opis: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Wpis {
    pub id: String,
    pub nazwa: String,
    pub wejscie: Vec<String>,
    /// folder docelowy
    pub cel: String,
    /// nazwa archiwum z rozszerzeniem
    pub plik: String,
    /// pola jak w poleceniu `spakuj`, bez haseł
    pub ustawienia: Map<String, Value>,
    pub kiedy: Kiedy,
    /// 0 = nadpisuj poprzednie; N = trzymaj N ostatnich, każde z datą w nazwie
    pub zostaw: u32,
    pub wlaczone: bool,
    /// hasła zaszyfrowane przez Windows (DPAPI) dla tego konta
    pub sekret: String,
    pub historia: Vec<Przebieg>,
    /// archiwa z datą, które sami utworzyliśmy (tylko takie wolno potem usunąć)
    pub archiwa: Vec<String>,
}
impl Default for Wpis {
    fn default() -> Self {
        let s = String::new;
        Wpis {
            id: s(), nazwa: s(), wejscie: vec![], cel: s(), plik: s(), ustawienia: Map::new(), kiedy: Kiedy::default(), zostaw: 0,
            wlaczone: true, sekret: s(), historia: vec![], archiwa: vec![],
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Spis {
    folder_zadan: String,
    wpisy: Vec<Wpis>,
}
impl Default for Spis {
    fn default() -> Self {
        Spis { folder_zadan: "SzyfroWizer".into(), wpisy: vec![] }
    }
}

pub struct Harmonogram {
    plik: PathBuf,
    /// program uruchamiany przez Windows i argumenty przed identyfikatorem
    program: PathBuf,
    argumenty: String,
}

fn unix() -> i64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64)
}
fn xml(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn wewnatrz(f: &Path, w: &Path) -> bool {
    let n = |p: &Path| std::fs::canonicalize(p).or_else(|_| std::path::absolute(p)).unwrap_or(p.into()).to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
    Path::new(&n(f)).starts_with(n(w))
}
/// „dane.szw” → „dane{co}.szw”; „a.tar.gz” zachowuje oba człony.
fn z_dopiskiem(nazwa: &str, co: &str) -> String {
    let m = nazwa.to_lowercase();
    let e = [".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2"].iter().find(|e| m.ends_with(**e)).map(|e| e.len()).or_else(|| nazwa.rfind('.').map(|i| nazwa.len() - i)).unwrap_or(0);
    let (a, b) = nazwa.split_at(nazwa.len() - e);
    format!("{a}{co}{b}")
}

impl Harmonogram {
    pub fn nowy(plik: PathBuf, program: PathBuf, argumenty: &str) -> Harmonogram {
        Harmonogram { plik, program, argumenty: argumenty.into() }
    }

    fn czytaj(&self) -> Wynik<Spis> {
        match std::fs::read(&self.plik) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("uszkodzony plik „{}”: {e}", self.plik.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Spis::default()),
            Err(e) => Err(format!("nie mogę odczytać „{}”: {e}", self.plik.display())),
        }
    }
    /// Odczyt, zmiana i zapis pod blokadą: okno i zadanie z Windows mogą pisać w tej samej chwili.
    fn zmien<T>(&self, f: impl FnOnce(&mut Spis) -> Wynik<T>) -> Wynik<T> {
        let blad = |e: std::io::Error| format!("nie mogę zapisać harmonogramu: {e}");
        let bl = File::options().create(true).truncate(false).write(true).open(self.plik.with_extension("lock")).map_err(blad)?;
        bl.lock().map_err(blad)?;
        let mut s = self.czytaj()?;
        let w = f(&mut s)?;
        let tmp = self.plik.with_extension("tmp");
        let b = serde_json::to_vec_pretty(&s).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, &self.plik)).map_err(blad)?;
        Ok(w)
    }

    fn sprawdz(w: &Wpis) -> Wynik<()> {
        let bl = |s: &str| Err(s.to_string());
        if w.nazwa.trim().is_empty() {
            return bl("podaj nazwę zadania");
        }
        if w.wejscie.is_empty() || w.wejscie.iter().any(|p| !Path::new(p).is_absolute()) {
            return bl("wskaż plik lub folder do archiwizacji");
        }
        if !Path::new(&w.cel).is_absolute() {
            return bl("wskaż folder docelowy");
        }
        let zly = w.plik.trim().is_empty() || w.plik.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) || w.plik.starts_with('.') || w.plik.ends_with(['.', ' ']);
        if zly {
            return bl("nieprawidłowa nazwa archiwum");
        }
        if let Some(p) = w.wejscie.iter().find(|p| wewnatrz(Path::new(&w.cel), Path::new(p))) {
            return Err(format!("folder docelowy leży wewnątrz archiwizowanego „{p}”; wybierz inny, bo archiwum pakowałoby samo siebie"));
        }
        if w.zostaw == 1 || w.zostaw > 365 {
            return bl("liczba zostawianych archiwów: od 2 do 365 albo nadpisywanie");
        }
        if w.ustawienia.get("czesci_mb").and_then(Value::as_u64).unwrap_or(0) > 0 {
            return bl("automatyczna archiwizacja nie dzieli archiwum na części");
        }
        w.kiedy.sprawdz()
    }

    fn zadanie(s: &Spis, id: &str) -> String {
        format!("\\{}\\{id}", s.folder_zadan)
    }

    /// Tworzy zadanie Windows albo podmienia istniejące.
    fn zarejestruj(&self, s: &Spis, w: &Wpis) -> Wynik<()> {
        let uz = [std::env::var("USERDOMAIN"), std::env::var("USERNAME")].map(|x| x.unwrap_or_default()).join("\\");
        let x = format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Author>SzyfroWizer</Author><Description>SzyfroWizer, automatyczna archiwizacja: {}</Description></RegistrationInfo>
<Triggers>{}</Triggers>
<Principals><Principal id="Author"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><StartWhenAvailable>true</StartWhenAvailable><Enabled>{}</Enabled><ExecutionTimeLimit>PT0S</ExecutionTimeLimit></Settings>
<Actions Context="Author"><Exec><Command>{}</Command><Arguments>{} {}</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec></Actions>
</Task>"#,
            xml(&w.nazwa), w.kiedy.xml(Chwila::teraz())?, xml(&uz), w.wlaczone, xml(&self.program.to_string_lossy()), xml(&self.argumenty), w.id,
            xml(&self.program.parent().unwrap_or(Path::new("")).to_string_lossy())
        );
        let tmp = self.plik.with_file_name(format!("harmonogram_{}.xml", w.id));
        let b: Vec<u8> = std::iter::once(0xFEFFu16).chain(x.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        std::fs::write(&tmp, b).map_err(|e| format!("nie mogę zapisać „{}”: {e}", tmp.display()))?;
        let r = okna::schtasks(&["/Create", "/TN", &Self::zadanie(s, &w.id), "/XML", &tmp.to_string_lossy(), "/F"]);
        let _ = std::fs::remove_file(&tmp);
        r
    }
    fn jest_zadanie(s: &Spis, id: &str) -> bool {
        okna::schtasks(&["/Query", "/TN", &Self::zadanie(s, id)]).is_ok()
    }

    /// Spis do pokazania: bez sekretu, z najbliższym terminem i informacją, czy zadanie w Windows istnieje.
    pub fn lista(&self) -> Wynik<Value> {
        let s = self.czytaj()?;
        let teraz = Chwila::teraz();
        let w: Vec<Value> = std::thread::scope(|sc| {
            let h: Vec<_> = s.wpisy.iter().map(|w| { let s = &s; sc.spawn(move || Self::jest_zadanie(s, &w.id)) }).collect();
            s.wpisy.iter().zip(h).map(|(w, h)| Self::pokaz(w, teraz, h.join().unwrap_or(false))).collect()
        });
        Ok(json!({ "wpisy": w }))
    }
    fn pokaz(w: &Wpis, teraz: Chwila, jest: bool) -> Value {
        let mut v = serde_json::to_value(w).unwrap_or_default();
        if let Some(m) = v.as_object_mut() {
            m.remove("sekret");
            m.remove("archiwa");
        }
        v["ma_haslo"] = (!w.sekret.is_empty()).into();
        v["w_systemie"] = jest.into();
        v["nastepny"] = if w.wlaczone && jest { w.kiedy.nastepny(teraz).map(|c| c.iso()).into_iter().next().into() } else { Value::Null };
        v
    }

    /// Dodaje wpis (puste `id`) albo zmienia istniejący. `sekrety`: hasła podane teraz; None = zostają dotychczasowe.
    pub fn zapisz(&self, mut w: Wpis, sekrety: Option<Map<String, Value>>) -> Wynik<Value> {
        for k in ["haslo", "haslo_klucza", "cmd", "id", "wejscie", "cel"] {
            w.ustawienia.remove(k);
        }
        Self::sprawdz(&w)?;
        if !self.program.is_file() {
            return Err(format!("brak programu „{}”", self.program.display()));
        }
        w.sekret = match &sekrety {
            Some(m) if m.values().any(|v| v.as_str().is_some_and(|s| !s.is_empty())) => okna::zamknij(&Value::Object(m.clone()).to_string())?,
            _ => String::new(),
        };
        self.zmien(|s| {
            let ten_sam = |a: &Wpis, b: &Wpis| a.id != b.id && wewnatrz(Path::new(&a.cel), Path::new(&b.cel)) && wewnatrz(Path::new(&b.cel), Path::new(&a.cel)) && a.plik.to_lowercase() == b.plik.to_lowercase();
            if let Some(x) = s.wpisy.iter().find(|x| ten_sam(x, &w)) {
                return Err(format!("zadanie „{}” już zapisuje do tego samego archiwum", x.nazwa));
            }
            let nr = s.wpisy.iter().position(|x| x.id == w.id);
            match nr {
                Some(i) => {
                    let stary = &s.wpisy[i];
                    (w.historia, w.archiwa) = (stary.historia.clone(), stary.archiwa.clone());
                    if sekrety.is_none() {
                        w.sekret = stary.sekret.clone();
                    }
                }
                None if w.id.is_empty() => {
                    let mut b = [0u8; 6];
                    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
                    w.id = b.iter().map(|b| format!("{b:02x}")).collect();
                    (w.historia, w.archiwa) = (vec![], vec![]);
                }
                None => return Err("tego zadania już nie ma w harmonogramie".into()),
            }
            // najpierw Windows: gdy odmówi, spis zostaje bez zmian
            self.zarejestruj(s, &w)?;
            match nr {
                Some(i) => s.wpisy[i] = w.clone(),
                None => s.wpisy.push(w.clone()),
            }
            Ok(Self::pokaz(&w, Chwila::teraz(), true))
        })
    }

    pub fn wlacz(&self, id: &str, wlacz: bool) -> Wynik<Value> {
        self.zmien(|s| {
            let i = s.wpisy.iter().position(|w| w.id == id).ok_or("nie ma takiego zadania")?;
            let mut w = s.wpisy[i].clone();
            w.wlaczone = wlacz;
            self.zarejestruj(s, &w)?;
            s.wpisy[i] = w.clone();
            Ok(Self::pokaz(&w, Chwila::teraz(), true))
        })
    }

    /// Usuwa zadanie z Windows i ze spisu. Gotowe archiwa zostają.
    pub fn usun(&self, id: &str) -> Wynik<()> {
        self.zmien(|s| {
            let i = s.wpisy.iter().position(|w| w.id == id).ok_or("nie ma takiego zadania")?;
            if let Err(e) = okna::schtasks(&["/Delete", "/TN", &Self::zadanie(s, id), "/F"]) {
                if Self::jest_zadanie(s, id) {
                    return Err(e);
                }
            }
            s.wpisy.remove(i);
            Ok(())
        })
    }

    /// Przed odinstalowaniem: usuwa wszystkie zadania z Windows, bo wskazywałyby nieistniejący program.
    pub fn usun_wszystkie(&self) -> Wynik<usize> {
        let ids: Vec<String> = self.czytaj()?.wpisy.into_iter().map(|w| w.id).collect();
        ids.iter().try_for_each(|id| self.usun(id))?;
        Ok(ids.len())
    }

    /// Wykonuje wpis: `pakuj` dostaje pola polecenia `spakuj` i zwraca jego wynik.
    /// Nowe archiwum powstaje obok i zastępuje poprzednie dopiero, gdy jest całe i sprawdzone.
    pub fn uruchom(&self, id: &str, pakuj: impl FnOnce(Map<String, Value>) -> Wynik<Value>) -> Wynik<Value> {
        let w = self.czytaj()?.wpisy.into_iter().find(|w| w.id == id).ok_or("nie ma takiego zadania w harmonogramie")?;
        // to samo zadanie z okna i z Windows w tej samej chwili
        let zamek = self.plik.with_file_name(format!("harmonogram_{}.lock", w.id));
        let bl = File::create(&zamek).map_err(|e| format!("nie mogę zapisać „{}”: {e}", zamek.display()))?;
        if bl.try_lock().is_err() {
            return Err("to zadanie właśnie trwa".into());
        }
        let t = std::time::Instant::now();
        let (mut p, mut dodane) = (Przebieg { kiedy: unix(), stan: "ok".into(), ..Default::default() }, None);
        let r = self.wykonaj(&w, pakuj, &mut p, &mut dodane);
        p.sekundy = t.elapsed().as_secs_f64();
        if let Err(e) = &r {
            p.stan = if e.contains("ANULOWANO") { "anulowane" } else { "blad" }.into();
            p.opis = e.trim_start_matches("HASLO:").trim().into();
        }
        let zapis = self.zmien(|s| {
            // wpis mógł zostać w międzyczasie usunięty
            let Some(w) = s.wpisy.iter_mut().find(|x| x.id == w.id) else { return Ok(()) };
            w.historia.push(p.clone());
            let za_duzo = w.historia.len().saturating_sub(HISTORIA);
            w.historia.drain(..za_duzo);
            if let Some(n) = dodane {
                w.archiwa.push(n);
                while w.zostaw > 0 && w.archiwa.len() > w.zostaw as usize {
                    match std::fs::remove_file(&w.archiwa[0]) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => break,
                        _ => drop(w.archiwa.remove(0)),
                    }
                }
            }
            Ok(())
        });
        drop(bl);
        let _ = std::fs::remove_file(&zamek);
        r?;
        zapis?;
        serde_json::to_value(p).map_err(|e| e.to_string())
    }

    fn wykonaj(&self, w: &Wpis, pakuj: impl FnOnce(Map<String, Value>) -> Wynik<Value>, p: &mut Przebieg, dodane: &mut Option<String>) -> Wynik<()> {
        Self::sprawdz(w)?;
        let cel = Path::new(&w.cel);
        let c = Chwila::teraz();
        let nazwa = if w.zostaw > 0 { z_dopiskiem(&w.plik, &format!(" {}", c.iso()[..16].replace('T', " ").replace(':', "-"))) } else { w.plik.clone() };
        let (gotowe, nowe) = (cel.join(&nazwa), cel.join(z_dopiskiem(&nazwa, ".nowe")));
        let mut m = w.ustawienia.clone();
        if !w.sekret.is_empty() {
            let s: Map<String, Value> = serde_json::from_str(&okna::otworz(&w.sekret)?).map_err(|e| e.to_string())?;
            m.extend(s);
        }
        m.insert("cmd".into(), "spakuj".into());
        m.insert("wejscie".into(), w.wejscie.clone().into());
        m.insert("cel".into(), nowe.to_string_lossy().into_owned().into());
        // bez testu odczytu nie wolno zastąpić dobrego archiwum
        m.insert("test_po".into(), true.into());
        // następny termin nie miałby czego archiwizować
        m.remove("po_sukcesie");
        // pozostałość po wyłączeniu komputera w trakcie
        let _ = std::fs::remove_file(&nowe);
        let r = pakuj(m)?;
        let po_bledzie = |e: String| { let _ = std::fs::remove_file(&nowe); e };
        if r["test"] != "PASS" {
            return Err(po_bledzie("archiwum nie przeszło testu odczytu".into()));
        }
        // dowiązania pomijamy zawsze; plik nieodczytany (np. otwarty w innym programie) to niepełna kopia
        let brak: Vec<&str> = r["pominiete"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|s| !s.ends_with(": dowiązanie")).collect();
        let mut dokad = gotowe;
        if !brak.is_empty() {
            p.stan = "niepelne".into();
            p.opis = format!("nie udało się odczytać plików: {} (pierwszy: {})", brak.len(), brak[0]);
            if w.zostaw == 0 && dokad.exists() {
                // pełne archiwum jest cenniejsze: niepełne kładziemy obok
                dokad = cel.join(z_dopiskiem(&nazwa, " (niepełne)"));
                p.opis += "; poprzednie pełne archiwum zostało, nowe zapisano obok";
            }
        }
        std::fs::rename(&nowe, &dokad).map_err(|e| po_bledzie(format!("nie mogę zapisać „{}”: {e}", dokad.display())))?;
        p.rozmiar = r["po"].as_u64().unwrap_or(0);
        p.plik = dokad.to_string_lossy().into_owned();
        if w.zostaw > 0 {
            *dodane = Some(p.plik.clone());
        }
        Ok(())
    }
}

#[cfg(test)]
mod testy;
