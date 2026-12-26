//! Dziennik błędów: jeden plik tekstowy dla silnika, wiersza poleceń i okna.
//! Są w nim nazwy plików i treść błędów, nie ma haseł ani kluczy. Kłopot z samym dziennikiem nigdy nie przerywa pracy programu.
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const NAJWIEKSZY: u64 = 1 << 20;
const NAJDLUZSZY_WPIS: usize = 48 << 10;
const NAJWIECEJ_HASEL: usize = 2000;

struct Kto {
    program: &'static str,
    wersja: String,
}
static KTO: OnceLock<Kto> = OnceLock::new();
static NAGLOWEK: OnceLock<()> = OnceLock::new();
static HASLA: Mutex<Vec<String>> = Mutex::new(vec![]);

/// Folder danych użytkownika; `SZW_DANE` podstawia inny w testach.
pub fn folder() -> Option<PathBuf> {
    std::env::var_os("SZW_DANE").map(PathBuf::from).or_else(|| std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("SzyfroWizer")))
}
pub fn plik() -> Option<PathBuf> {
    Some(folder()?.join("dziennik.log"))
}

/// Od tej chwili także awarie (`panic!`) trafiają do dziennika. `pomin`: awarie, które program sam łapie i nie są błędem.
pub fn start(program: &'static str, wersja: &str, pomin: fn(&str) -> bool) {
    if KTO.set(Kto { program, wersja: wersja.into() }).is_err() {
        return;
    }
    std::panic::set_hook(Box::new(move |i| {
        let gdzie = i.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        if pomin(&gdzie) {
            return;
        }
        let co = i.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| i.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        // po grawisie Rust wypisuje dane, na których się potknął, a mogą to być fragmenty hasła
        let co: String = co.split('`').next().unwrap_or("").chars().take(500).collect();
        wpis("AWARIA", &format!("{co}\nmiejsce: {gdzie}, wątek: {}", std::thread::current().name().unwrap_or("bez nazwy")));
        // zwykły opis Rusta niesie pełną treść, a okno zapisuje i pokazuje to, co silnik wypisze na stderr
        let _ = writeln!(std::io::stderr(), "awaria: {}, miejsce: {gdzie}", bez_hasel(&co));
    }));
}

/// Zapamiętuje hasło, żeby nigdy nie pojawiło się w dzienniku.
pub fn tajne(h: &str) {
    let h = h.trim();
    if h.is_empty() {
        return;
    }
    let mut m = HASLA.lock().unwrap_or_else(|e| e.into_inner());
    if m.len() < NAJWIECEJ_HASEL && !m.iter().any(|x| x == h) {
        m.push(h.into());
        // najpierw najdłuższe: krótsze hasło bywa częścią dłuższego
        m.sort_by_key(|x| std::cmp::Reverse(x.len()));
    }
}

/// Zamienia znane hasła na gwiazdki. Bardzo krótkie tylko jako osobne słowa, bo „a” zamazałoby cały tekst.
pub fn bez_hasel(t: &str) -> String {
    // panika w trakcie zmiany listy nie może zawiesić dziennika
    let Ok(m) = HASLA.try_lock().or_else(|_| { std::thread::sleep(std::time::Duration::from_millis(50)); HASLA.try_lock() }) else {
        return "(treść pominięta)".into();
    };
    zamaz(t, &m)
}
fn zamaz(t: &str, hasla: &[String]) -> String {
    let mut w = t.to_string();
    for h in hasla {
        if h.chars().count() >= 4 {
            w = w.replace(h.as_str(), "***");
            continue;
        }
        let (mut nowy, mut reszta) = (String::new(), w.as_str());
        let mut przed = None;
        while let Some(i) = reszta.find(h.as_str()) {
            let po = &reszta[i + h.len()..];
            let lewy = reszta[..i].chars().next_back().or(przed);
            let slowo = !lewy.is_some_and(char::is_alphanumeric) && !po.chars().next().is_some_and(char::is_alphanumeric);
            nowy += &reszta[..i];
            nowy += if slowo { "***" } else { h };
            przed = h.chars().next_back();
            reszta = po;
        }
        w = nowy + reszta;
    }
    w
}

fn czas() -> String {
    // SAFETY: zwraca strukturę przez wartość
    let t = unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}
fn windows() -> String {
    // SAFETY: struktura z podanym rozmiarem, funkcja nie zawodzi
    let v = unsafe {
        let mut v: windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW = std::mem::zeroed();
        v.dwOSVersionInfoSize = std::mem::size_of_val(&v) as u32;
        windows_sys::Wdk::System::SystemServices::RtlGetVersion(&mut v);
        v
    };
    format!("Windows {}.{}.{}", v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber)
}

/// Dopisuje zdarzenie. `rodzaj`: BŁĄD, UWAGA, AWARIA, INFO.
pub fn wpis(rodzaj: &str, tekst: &str) {
    if let Some(p) = plik() {
        let (program, wersja) = KTO.get().map_or(("?", "?"), |k| (k.program, k.wersja.as_str()));
        let nr = std::process::id();
        let mut t = String::new();
        // wersja raz na uruchomienie, i tylko gdy jest co zapisać
        if NAGLOWEK.set(()).is_ok() {
            t = format!("{} [{program} {nr}] INFO SzyfroWizer {wersja}, {}\r\n", czas(), windows());
        }
        t += &ulozony(&format!("{} [{program} {nr}] {rodzaj} ", czas()), &bez_hasel(tekst));
        let _ = dopisz(&p, &t);
    }
}
/// Dalsze wiersze zdarzenia są wcięte, żeby nie udawały osobnych wpisów.
fn ulozony(przed: &str, tekst: &str) -> String {
    let mut ile = tekst.len().min(NAJDLUZSZY_WPIS);
    while !tekst.is_char_boundary(ile) {
        ile -= 1;
    }
    let czysty: String = tekst[..ile].trim_end().chars().filter(|z| !z.is_control() || *z == '\n' || *z == '\t').collect();
    format!("{przed}{}{}\r\n", czysty.replace('\n', "\r\n    "), if ile < tekst.len() { "\r\n    (dalszy ciąg pominięty)" } else { "" })
}
fn dopisz(p: &Path, t: &str) -> std::io::Result<()> {
    if let Some(f) = p.parent() {
        std::fs::create_dir_all(f)?;
    }
    if std::fs::metadata(p).is_ok_and(|m| m.len() > NAJWIEKSZY) {
        // okno i silnik piszą do tego samego pliku: zamienia go tylko jeden z nich
        let b = File::create(p.with_extension("lock"))?;
        if b.try_lock().is_ok() && std::fs::metadata(p).is_ok_and(|m| m.len() > NAJWIEKSZY) {
            let _ = std::fs::rename(p, p.with_extension("poprzedni.log"));
        }
    }
    // jeden zapis na końcu pliku: wpisy dwóch programów się nie przeplatają
    File::options().create(true).append(true).open(p)?.write_all(t.as_bytes())
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn hasla_znikaja() {
        let h: Vec<String> = ["TajneHaslo", "Tajne", "ab", "ż"].map(String::from).into();
        assert_eq!(zamaz("otwieram „TajneHaslo” i Tajne2", &h), "otwieram „***” i ***2");
        assert_eq!(zamaz("ab, abak, tab, ab", &h), "***, abak, tab, ***");
        assert_eq!(zamaz("abab ż że", &h), "abab *** że");
        assert_eq!(zamaz("", &h), "");
    }

    #[test]
    fn wiele_wierszy_i_dlugi_wpis() {
        assert_eq!(ulozony("P ", "a\nb\r\nc\x07"), "P a\r\n    b\r\n    c\r\n");
        let d = ulozony("", &"ż".repeat(NAJDLUZSZY_WPIS));
        assert!(d.len() < NAJDLUZSZY_WPIS + 100 && d.contains("pominięty"));
    }

    #[test]
    fn plik_nie_rosnie_bez_konca() {
        let f = std::env::temp_dir().join(format!("szw_dziennik_{}", std::process::id()));
        let p = f.join("dziennik.log");
        for i in 0..60 {
            dopisz(&p, &format!("{i} {}\r\n", "x".repeat(40_000))).unwrap();
        }
        let (a, b) = (std::fs::metadata(&p).unwrap().len(), std::fs::metadata(p.with_extension("poprzedni.log")).unwrap().len());
        assert!(a < NAJWIEKSZY + 50_000 && b > NAJWIEKSZY && b < NAJWIEKSZY + 50_000);
        assert!(std::fs::read_to_string(&p).unwrap().contains("59 x"));
        for x in ["dziennik.log", "dziennik.poprzedni.log", "dziennik.lock"] {
            std::fs::remove_file(f.join(x)).unwrap();
        }
        std::fs::remove_dir(f).unwrap();
    }
}
