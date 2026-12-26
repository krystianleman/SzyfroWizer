//! Dyski, foldery, wyszukiwanie i otwieranie plików. Tylko odczyt, nic tu nie kasuje ani nie zapisuje.
use serde::Serialize;
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub type Wynik<T> = Result<T, String>;

const UKRYTY: u32 = FILE_ATTRIBUTE_HIDDEN;
const SYSTEMOWY: u32 = FILE_ATTRIBUTE_SYSTEM;

/// Krótkie nazwy pól, bo folder może mieć 100 tys. pozycji. Te same co w odpowiedzi `lista` silnika.
#[derive(Serialize)]
pub struct Wpis {
    pub n: String,
    pub r: u64,
    pub t: Option<i64>,
    pub f: bool,
    /// ukryty
    pub u: bool,
    /// miejsce na liście ułożonej po nazwie
    pub k: u32,
}

fn uloz(mut w: Vec<Wpis>) -> Vec<Wpis> {
    let k = nazwy::kolejnosc(&w.iter().map(|x| x.n.as_str()).collect::<Vec<_>>());
    w.iter_mut().zip(k).for_each(|(w, k)| w.k = k);
    w
}

#[derive(Serialize)]
pub struct Dysk {
    pub sciezka: String,
    pub nazwa: String,
    pub rodzaj: &'static str,
    pub wolne: u64,
    pub calosc: u64,
}

#[derive(Serialize)]
pub struct Informacja {
    pub sciezka: String,
    pub istnieje: bool,
    pub folder: bool,
    pub rozmiar: u64,
}

fn szeroko(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Miejsce na dysku: (wolne, całość) w bajtach; zera, gdy dysk nie odpowiada.
fn miejsce(sz: &[u16]) -> (u64, u64) {
    let (mut wolne, mut calosc) = (0, 0);
    // SAFETY: tekst zakończony zerem, wskaźniki na żywe zmienne
    unsafe { GetDiskFreeSpaceExW(sz.as_ptr(), &mut wolne, &mut calosc, std::ptr::null_mut()) };
    (wolne, calosc)
}

#[derive(Clone, Copy)]
struct Sieciowy {
    miejsce: (u64, u64),
    trwa: bool,
    kiedy: Option<Instant>,
}
static SIECIOWE: Mutex<[Sieciowy; 26]> = Mutex::new([Sieciowy { miejsce: (0, 0), trwa: false, kiedy: None }; 26]);

/// Odłączony dysk sieciowy potrafi czekać kilkadziesiąt sekund, więc pytam go w tle, najwyżej jednym
/// wątkiem na dysk i co 30 s, a zwracam ostatnią znaną odpowiedź.
fn miejsce_w_sieci(i: usize, sz: Vec<u16>) -> (u64, u64) {
    let zamek = || SIECIOWE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = zamek();
    if !s[i].trwa && s[i].kiedy.is_none_or(|k| k.elapsed() > Duration::from_secs(30)) {
        s[i].trwa = true;
        let w = std::thread::Builder::new().spawn(move || {
            // SAFETY: ustawienie dotyczy tylko tego wątku
            unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, std::ptr::null_mut()) };
            let m = miejsce(&sz);
            zamek()[i] = Sieciowy { miejsce: m, trwa: false, kiedy: Some(Instant::now()) };
        });
        s[i].trwa = w.is_ok();
    }
    s[i].miejsce
}

pub fn dyski() -> Vec<Dysk> {
    // SAFETY: wskaźniki na bufory żyjące przez całe wywołanie, rozmiary podane zgodnie z API
    unsafe {
        let mut stary = 0;
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut stary); // pusty czytnik kart bez okienka systemu
        let maska = GetLogicalDrives();
        let mut w = Vec::new();
        for i in 0..26u8 {
            if maska & (1 << i) == 0 {
                continue;
            }
            let sciezka = format!("{}:\\", (b'A' + i) as char);
            let sz = szeroko(&sciezka);
            let rodzaj = match GetDriveTypeW(sz.as_ptr()) {
                2 => "wymienny",
                4 => "sieciowy",
                5 => "optyczny",
                _ => "staly",
            };
            let mut nazwa = String::new();
            let (wolne, calosc) = if rodzaj == "sieciowy" {
                miejsce_w_sieci(i as usize, sz)
            } else {
                let mut buf = [0u16; 261];
                if GetVolumeInformationW(sz.as_ptr(), buf.as_mut_ptr(), 261, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0) != 0 {
                    let k = buf.iter().position(|&z| z == 0).unwrap_or(0);
                    nazwa = String::from_utf16_lossy(&buf[..k]);
                }
                miejsce(&sz)
            };
            w.push(Dysk { sciezka, nazwa, rodzaj, wolne, calosc });
        }
        SetThreadErrorMode(stary, std::ptr::null_mut());
        w
    }
}

fn opis_bledu(p: &Path, e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => format!("Nie ma takiego miejsca: {}", p.display()),
        std::io::ErrorKind::PermissionDenied => format!("Brak dostępu do: {}", p.display()),
        _ => format!("Nie można otworzyć {}: {e}", p.display()),
    }
}

fn wpis(d: &std::fs::DirEntry) -> Option<(Wpis, u32)> {
    let m = d.metadata().ok()?;
    let a = m.file_attributes();
    let f = a & FILE_ATTRIBUTE_DIRECTORY != 0;
    let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
    Some((Wpis { n: d.file_name().to_string_lossy().into_owned(), r: if f { 0 } else { m.len() }, t, f, u: a & UKRYTY != 0, k: 0 }, a))
}

/// Zawartość folderu bez plików systemowych (ukryte + systemowe naraz).
pub fn folder(p: &Path, tylko_foldery: bool) -> Wynik<Vec<Wpis>> {
    if !p.is_absolute() {
        return Err("Podaj pełną ścieżkę, na przykład D:\\Dokumenty.".into());
    }
    let rd = std::fs::read_dir(p).map_err(|e| opis_bledu(p, e))?;
    Ok(uloz(rd
        .flatten()
        .filter_map(|d| wpis(&d))
        .filter(|(w, a)| a & (UKRYTY | SYSTEMOWY) != (UKRYTY | SYSTEMOWY) && (w.f || !tylko_foldery))
        .map(|(w, _)| w)
        .collect()))
}

static SZUKANIE: AtomicU64 = AtomicU64::new(0);

pub fn przerwij_szukanie() {
    SZUKANIE.fetch_add(1, Ordering::SeqCst);
}

#[derive(Serialize)]
pub struct Znalezione {
    /// `n` to ścieżka względem przeszukiwanego folderu.
    pub wpisy: Vec<Wpis>,
    /// Przerwane limitem liczby albo czasu.
    pub niepelne: bool,
}

/// Szuka po nazwie w podfolderach. Kolejne wywołanie przerywa poprzednie.
pub fn szukaj(korzen: &Path, fraza: &str, limit: usize, czas: Duration) -> Wynik<Znalezione> {
    let nr = SZUKANIE.fetch_add(1, Ordering::SeqCst) + 1;
    let fraza = fraza.to_lowercase();
    let od = Instant::now();
    let mut stos: Vec<PathBuf> = vec![PathBuf::new()];
    let mut wpisy = Vec::new();
    std::fs::read_dir(korzen).map_err(|e| opis_bledu(korzen, e))?;
    while let Some(wzgl) = stos.pop() {
        let Ok(rd) = std::fs::read_dir(korzen.join(&wzgl)) else { continue };
        for d in rd.flatten() {
            if SZUKANIE.load(Ordering::Relaxed) != nr || od.elapsed() > czas || wpisy.len() >= limit {
                return Ok(Znalezione { wpisy: uloz(wpisy), niepelne: true });
            }
            let Some((mut w, a)) = wpis(&d) else { continue };
            let sciezka = wzgl.join(d.file_name());
            let pasuje = w.n.to_lowercase().contains(&fraza);
            // skrót do folderu mógłby zapętlić przeszukiwanie
            if w.f && a & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
                stos.push(sciezka.clone());
            }
            if pasuje {
                w.n = sciezka.to_string_lossy().into_owned();
                wpisy.push(w);
            }
        }
    }
    Ok(Znalezione { wpisy: uloz(wpisy), niepelne: false })
}

pub fn informacje(sciezki: Vec<String>) -> Vec<Informacja> {
    sciezki
        .into_iter()
        .map(|s| match std::fs::metadata(&s) {
            Ok(m) => Informacja { sciezka: s, istnieje: true, folder: m.is_dir(), rozmiar: if m.is_dir() { 0 } else { m.len() } },
            Err(_) => Informacja { sciezka: s, istnieje: false, folder: false, rozmiar: 0 },
        })
        .collect()
}

/// `D:\a.szw` zajęte -> `D:\a (2).szw`. `rozszerzenie` może być złożone (`.tar.gz`).
pub fn wolna_nazwa(folder: &Path, nazwa: &str, rozszerzenie: &str) -> PathBuf {
    let pierwsza = folder.join(format!("{nazwa}{rozszerzenie}"));
    if !pierwsza.exists() {
        return pierwsza;
    }
    (2..10_000).map(|i| folder.join(format!("{nazwa} ({i}){rozszerzenie}"))).find(|p| !p.exists()).unwrap_or(pierwsza)
}

fn istniejaca(s: &str) -> Wynik<PathBuf> {
    let p = PathBuf::from(s);
    if !p.is_absolute() || s.contains('"') || !p.exists() {
        return Err(format!("Nie ma już takiego pliku: {s}"));
    }
    Ok(p)
}

pub fn pokaz_w_folderze(s: &str) -> Wynik<()> {
    let p = istniejaca(s)?;
    let tekst = p.to_string_lossy().replace('/', "\\");
    let mut c = std::process::Command::new("explorer.exe");
    if p.is_dir() {
        c.raw_arg(format!("\"{tekst}\""));
    } else {
        c.raw_arg(format!("/select,\"{tekst}\""));
    }
    c.spawn().map(|_| ()).map_err(|e| format!("Nie udało się otworzyć Eksploratora: {e}"))
}

/// Otwiera plik w jego programie, jak podwójne kliknięcie w Eksploratorze.
pub fn otworz(s: &str) -> Wynik<()> {
    let p = istniejaca(s)?;
    let plik = szeroko(&p.to_string_lossy());
    let folder = szeroko(&p.parent().unwrap_or(Path::new("")).to_string_lossy());
    // SAFETY: napisy zakończone zerem, żyją do końca wywołania
    let w = unsafe { ShellExecuteW(std::ptr::null_mut(), std::ptr::null(), plik.as_ptr(), std::ptr::null(), folder.as_ptr(), SW_SHOWNORMAL) };
    if w as isize > 32 {
        Ok(())
    } else {
        Err(format!("Windows nie otworzył pliku {} (kod {}).", p.display(), w as isize))
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    fn roboczy(n: &str) -> PathBuf {
        let p = std::env::temp_dir().join(r"szw_testy\okno").join(n);
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn listuje_folder_i_podfoldery() {
        let p = roboczy("lista");
        std::fs::create_dir(p.join("żółty folder")).unwrap();
        std::fs::write(p.join("<img src=x>.txt".replace(['<', '>'], "_")), b"abc").unwrap();
        let w = folder(&p, false).unwrap();
        assert_eq!(w.len(), 2);
        assert!(w.iter().any(|x| x.f && x.n == "żółty folder" && x.r == 0));
        assert!(w.iter().any(|x| !x.f && x.r == 3 && x.t.is_some()));
        assert_eq!(folder(&p, true).unwrap().len(), 1);
        assert!(folder(&p.join("nie ma"), false).is_err());
        assert!(folder(Path::new("wzgledna"), false).is_err());
    }

    #[test]
    fn szuka_w_podfolderach_z_limitem() {
        let p = roboczy("szukaj");
        std::fs::create_dir_all(p.join("a/b")).unwrap();
        for i in 0..20 {
            std::fs::write(p.join(format!("a/b/Zdjęcie {i}.jpg")), b"").unwrap();
        }
        let z = szukaj(&p, "ZDJĘCIE", 1000, Duration::from_secs(5)).unwrap();
        assert_eq!(z.wpisy.len(), 20);
        assert!(!z.niepelne && z.wpisy[0].n.starts_with(r"a\b\"));
        let z = szukaj(&p, "zdjęcie", 5, Duration::from_secs(5)).unwrap();
        assert!(z.niepelne && z.wpisy.len() == 5);
    }

    #[test]
    fn wolna_nazwa_nie_nadpisuje() {
        let p = roboczy("nazwa");
        assert_eq!(wolna_nazwa(&p, "a", ".tar.gz"), p.join("a.tar.gz"));
        std::fs::write(p.join("a.tar.gz"), b"").unwrap();
        assert_eq!(wolna_nazwa(&p, "a", ".tar.gz"), p.join("a (2).tar.gz"));
    }

    #[test]
    fn otwieranie_odrzuca_nieistniejace_i_cudzyslow() {
        assert!(otworz(r"F:\nie\ma\tego.txt").is_err());
        assert!(pokaz_w_folderze("F:\\\" & calc").is_err());
    }

    #[test]
    fn dyski_maja_pojemnosc() {
        let d = dyski();
        assert!(d.iter().any(|d| d.sciezka == "F:\\" && d.calosc > 0));
        assert!(d.iter().all(|d| d.wolne <= d.calosc));
    }

    #[test]
    fn dysk_sieciowy_nie_blokuje() {
        // nieistniejący udział: pierwsza odpowiedź jest od razu, prawdziwa przychodzi w tle
        let sz = szeroko(r"\\127.0.0.1\nie_ma_takiego_udzialu\");
        let t = Instant::now();
        assert_eq!(miejsce_w_sieci(25, sz.clone()), (0, 0));
        assert_eq!(miejsce_w_sieci(25, sz), (0, 0));
        assert!(t.elapsed() < Duration::from_millis(200));
        // zwykły folder udaje udział, który odpowiada
        miejsce_w_sieci(24, szeroko("F:\\"));
        let koniec = Instant::now() + Duration::from_secs(5);
        while miejsce_w_sieci(24, vec![0]).1 == 0 {
            assert!(Instant::now() < koniec, "brak odpowiedzi z wątku");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
