//! Szybkość dysku docelowego: krótki zapis i odczyt z pominięciem pamięci podręcznej Windows.
use crate::rozpakuj::wolne_miejsce;
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

const MB: usize = 1 << 20;
const BLOK: usize = 4 * MB;
/// Najwyżej tyle danych i tyle sekund zapisu; szybki dysk kończy po ułamku sekundy.
const NAJWIECEJ: usize = 96 * MB;
const ZAPIS_S: f64 = 0.8;
const ODCZYT_S: f64 = 0.5;
/// Uśpiony dysk albo zerwana sieć nie może wstrzymać programu.
const CIERPLIWOSC: Duration = Duration::from_secs(6);

/// Bajty na sekundę przy pracy ciągłej.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Szybkosc {
    pub zapis: f64,
    pub odczyt: f64,
}

/// Najbliższy istniejący folder nad plikiem `cel` (folder archiwum może dopiero powstać).
fn folder(cel: &Path) -> Option<PathBuf> {
    let p = std::path::absolute(cel).ok()?;
    p.ancestors().skip(1).find(|f| f.is_dir()).map(Path::to_path_buf)
}

/// Rozpoznaje dysk, na którym leży `cel`: ta sama litera może oznaczać różne dyski USB.
pub fn wolumin(cel: &Path) -> Option<String> {
    extern "system" {
        fn GetVolumePathNameW(p: *const u16, wy: *mut u16, n: u32) -> i32;
        fn GetVolumeInformationW(p: *const u16, n: *mut u16, nn: u32, nr: *mut u32, dl: *mut u32, fl: *mut u32, s: *mut u16, sn: u32) -> i32;
    }
    let w: Vec<u16> = folder(cel)?.as_os_str().encode_wide().chain([0]).collect();
    let mut b = vec![0u16; 1024.max(w.len() + 1)];
    let (mut nr, z) = (0u32, std::ptr::null_mut::<u32>());
    // SAFETY: teksty zakończone zerem, bufor o podanej długości, pozostałe wskaźniki wolno pominąć
    let ok = unsafe {
        GetVolumePathNameW(w.as_ptr(), b.as_mut_ptr(), b.len() as u32) != 0 && GetVolumeInformationW(b.as_ptr(), std::ptr::null_mut(), 0, &mut nr, z, z, std::ptr::null_mut(), 0) != 0
    };
    let dl = b.iter().position(|x| *x == 0)?;
    ok.then(|| format!("{}{nr:08x}", String::from_utf16_lossy(&b[..dl]).to_lowercase()))
}

/// Dopisuje do błędu kod „urządzenia nie ma”, gdy któraś ze ścieżek leży na niedostępnym dysku: po odłączeniu
/// Windows potrafi zgłosić zwykłe „nie można odnaleźć ścieżki”.
pub fn oznacz(blad: String, sciezki: &[PathBuf]) -> String {
    if obce::kod_windows(&blad).is_none() || obce::przerywa(&blad) {
        return blad;
    }
    match sciezki.iter().find(|p| !dostepny(p)) {
        Some(p) => format!("{blad}; dysk z „{}” jest niedostępny (os error 1167)", p.display()),
        None => blad,
    }
}
pub fn wolne(p: &Path) -> Option<u64> {
    wolne_miejsce(&folder(p)?)
}
/// Czy odpowiada katalog główny dysku albo udziału sieciowego.
pub fn dostepny(p: &Path) -> bool {
    std::path::absolute(p).ok().and_then(|p| p.ancestors().last().map(|k| std::fs::metadata(k).is_ok())).unwrap_or(false)
}

/// Litera dysku, z którego pochodzi ścieżka; None dla udziału sieciowego.
pub fn litera(p: &Path) -> Option<char> {
    use std::path::{Component, Prefix::*};
    match std::path::absolute(p).ok()?.components().next()? {
        Component::Prefix(x) => match x.kind() {
            Disk(d) | VerbatimDisk(d) => Some((d as char).to_ascii_uppercase()),
            _ => None,
        },
        _ => None,
    }
}

/// Kolejka do dysku talerzowego, z którego czytamy i na którym zapisujemy: odczyt i zapis idą na zmianę, dużymi porcjami.
/// Bez niej głowica skacze między źródłami i archiwum (pomiar na dysku USB: 4 MB/s zamiast kilkudziesięciu).
#[derive(Default)]
pub(crate) struct Glowica {
    zajeta: Mutex<bool>,
    wolna: Condvar,
}
/// Zwalnia dysk przy zniszczeniu, także w innym wątku niż ten, który go zajął.
pub(crate) struct Zajeta<'a>(&'a Glowica);
impl Glowica {
    pub fn zajmij(&self) -> Zajeta<'_> {
        let z = self.zajeta.lock().unwrap_or_else(|e| e.into_inner());
        *self.wolna.wait_while(z, |z| *z).unwrap_or_else(|e| e.into_inner()) = true;
        Zajeta(self)
    }
}
impl Drop for Zajeta<'_> {
    fn drop(&mut self) {
        *self.0.zajeta.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.0.wolna.notify_one();
    }
}

/// Dysk talerzowy traci dużo czasu na skakanie między plikami.
pub fn talerzowy(p: &Path) -> bool {
    extern "system" {
        fn CreateFileW(n: *const u16, d: u32, s: u32, b: *const u8, c: u32, f: u32, t: *mut u8) -> isize;
        fn DeviceIoControl(h: isize, k: u32, we: *const u8, n: u32, wy: *mut u8, m: u32, ile: *mut u32, o: *mut u8) -> i32;
        fn CloseHandle(h: isize) -> i32;
    }
    let Some(d) = litera(p) else { return true };
    let n: Vec<u16> = format!("\\\\.\\{d}:").encode_utf16().chain([0]).collect();
    // SAFETY: uchwyt bez praw dostępu, bufory o podanych długościach, uchwyt zawsze zamykany
    unsafe {
        let h = CreateFileW(n.as_ptr(), 0, 3, std::ptr::null(), 3, 0, std::ptr::null_mut());
        if h == -1 {
            return false;
        }
        // STORAGE_PROPERTY_QUERY { właściwość, PropertyStandardQuery = 0 }; odpowiedź: wersja, rozmiar, wartość 0/1
        let pytaj = |co: u32| {
            let (we, mut wy, mut n) = ([co, 0, 0], [0u32; 3], 0);
            let ok = DeviceIoControl(h, 0x2D1400, we.as_ptr().cast(), 12, wy.as_mut_ptr().cast(), 12, &mut n, std::ptr::null_mut());
            (ok != 0 && n >= 9).then_some(wy[2] & 0xFF != 0)
        };
        // 7 = kara za skok głowicy. Dyski na USB zwykle nie odpowiadają: wtedy o SSD świadczy TRIM (8)
        let w = pytaj(7).unwrap_or_else(|| pytaj(8) != Some(true));
        CloseHandle(h);
        w
    }
}

/// None: nie wiadomo (brak miejsca lub prawa zapisu, dysk nie odpowiada). To nigdy nie jest błąd zadania.
pub fn zmierz(cel: &Path) -> Option<Szybkosc> {
    let f = folder(cel)?;
    // pomiar nie może zabrać ostatniego miejsca
    if wolne_miejsce(&f)? < 4 * NAJWIECEJ as u64 {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // nikt już nie czeka: wynik przepada
        let _ = tx.send(proba(&f).ok());
    });
    rx.recv_timeout(CIERPLIWOSC).ok().flatten()
}

fn proba(f: &Path) -> std::io::Result<Szybkosc> {
    // NO_BUFFERING | WRITE_THROUGH | DELETE_ON_CLOSE: Windows usuwa plik także po zabiciu programu
    let p: File = File::options().read(true).write(true).create_new(true).share_mode(4).custom_flags(0x2000_0000 | 0x8000_0000 | 0x0400_0000).open(crate::pakuj::tymczasowy(&f.join("szw pomiar")))?;
    // bez pamięci podręcznej bufor musi leżeć na granicy sektora
    let mut b = vec![0u8; BLOK + 4096];
    let od = b.as_ptr().align_offset(4096);
    // dane nieściśliwe: część dysków kompresuje w locie
    blake3::Hasher::new().finalize_xof().fill(&mut b);
    let b = &mut b[od..od + BLOK];
    let caly = |n: usize| if n == BLOK { Ok(()) } else { Err(std::io::Error::from(std::io::ErrorKind::WriteZero)) };
    // pierwszy blok budzi dysk i się nie liczy
    caly(p.seek_write(b, 0)?)?;
    p.sync_all()?;
    let (t, mut n) = (Instant::now(), 0);
    while n + BLOK < NAJWIECEJ && t.elapsed().as_secs_f64() < ZAPIS_S {
        n += BLOK;
        caly(p.seek_write(b, n as u64)?)?;
    }
    // z opróżnieniem pamięci samego dysku
    p.sync_all()?;
    let zapis = n as f64 / t.elapsed().as_secs_f64().max(1e-6);
    let (t, mut m) = (Instant::now(), 0);
    while m < n && t.elapsed().as_secs_f64() < ODCZYT_S {
        m += BLOK;
        caly(p.seek_read(b, m as u64)?)?;
    }
    Ok(Szybkosc { zapis, odczyt: m as f64 / t.elapsed().as_secs_f64().max(1e-6) })
}
