//! Rozpoznawanie awarii dysku po treści błędu i dokańczanie przerwanego rozpakowania.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Kod Windows z treści błędu: std zawsze dopisuje „(os error N)”.
pub fn kod_windows(blad: &str) -> Option<i32> {
    let r = &blad[blad.rfind("(os error ")? + 10..];
    r[..r.find(')')?].parse().ok()
}

/// Dysk odłączony, uśpiony na dobre albo zerwana sieć: to nie jest wina pliku.
pub fn dysk_zniknal(blad: &str) -> bool {
    // 21 nie gotowy, 55 brak zasobu sieci, 433 i 1167 urządzenia nie ma, 1006 wolumin zniknął.
    // Nie ma tu 1117 (błąd we/wy): daje go też zły sektor, a wtedy przepada jeden plik, a nie całe zadanie
    matches!(kod_windows(blad), Some(21 | 53 | 55 | 59 | 64 | 67 | 433 | 1006 | 1167 | 1231))
}

pub fn brak_miejsca(blad: &str) -> bool {
    matches!(kod_windows(blad), Some(39 | 112))
}

/// Dalsza praca nad innymi plikami nie ma sensu: każdy skończy się tak samo.
pub fn przerywa(blad: &str) -> bool {
    dysk_zniknal(blad) || brak_miejsca(blad)
}

/// Rozpakowanie zaczęte wcześniej i przerwane: pliki, które już są na miejscu, zostają.
#[derive(Clone, Default, Debug)]
pub struct Wznowienie {
    /// procesy, które robiły to zadanie i już nie działają; ich pliki tymczasowe są do usunięcia
    pub pidy: Vec<u32>,
}

impl Wznowienie {
    /// Usuwa z folderu pliki tymczasowe `.szw_PID_NR.tmp` pozostawione przez zabity proces.
    pub fn sprzatnij(&self, folder: &Path) {
        if self.pidy.is_empty() {
            return;
        }
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let pid = n.strip_prefix(".szw_").and_then(|r| r.strip_suffix(".tmp")).and_then(|r| r.split_once('_')).filter(|r| u64::from_str_radix(r.1, 16).is_ok()).and_then(|r| u32::from_str_radix(r.0, 16).ok());
            if !pid.is_some_and(|p| p != std::process::id() && self.pidy.contains(&p)) {
                continue;
            }
            // dowiązanie nie jest nasze, a usuwanie jego zawartości wyszłoby poza folder
            let _ = match e.file_type() {
                Ok(t) if t.is_symlink() => Ok(()),
                Ok(t) if t.is_dir() => std::fs::remove_dir_all(e.path()),
                _ => std::fs::remove_file(e.path()),
            };
        }
    }
}

impl Wznowienie {
    /// To samo we wszystkich podfolderach: rozpakowanie trzyma plik tymczasowy obok docelowego.
    pub fn sprzatnij_glebiej(&self, folder: &Path) {
        if !self.pidy.iter().any(|p| *p != std::process::id()) {
            return;
        }
        let mut stos = vec![folder.to_path_buf()];
        while let Some(f) = stos.pop() {
            self.sprzatnij(&f);
            // dowiązania i punkty montowania nie są tu folderami, więc nie wyjdziemy poza `folder`
            stos.extend(std::fs::read_dir(&f).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()));
        }
    }
}

/// Pliki tymczasowe, których nie dało się usunąć, bo zniknął dysk.
static ZALEGLE: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

/// Usuwa plik tymczasowy albo zapamiętuje go do `usun_zalegle`.
pub fn skasuj(p: &Path) {
    let udane = usuniety(p);
    let mut z = zalegle();
    z.retain(|x| x != p);
    if !udane {
        z.push(p.to_path_buf());
    }
}
fn zalegle() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    ZALEGLE.lock().unwrap_or_else(|e| e.into_inner())
}
fn usuniety(p: &Path) -> bool {
    let w = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    // 2: pliku nie ma; „nie ma ścieżki” zgłasza też odłączony dysk
    w.is_ok() || std::fs::symlink_metadata(p).is_err_and(|e| nie_istnieje(p, &e))
}
/// Pliku na pewno nie ma: jego dysk odpowiada.
fn nie_istnieje(p: &Path, e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(2) || e.raw_os_error() == Some(3) && p.ancestors().last().is_some_and(|k| std::fs::metadata(k).is_ok())
}
/// Pod tą nazwą powstaje właśnie nowy plik: dawne polecenie usunięcia już go nie dotyczy.
pub fn zapomnij(p: &Path) {
    zalegle().retain(|x| x != p);
}
/// Kolejna próba, gdy dysk już wrócił. Pliki z dysku, którego nadal nie ma, zostają na liście.
pub fn usun_zalegle() {
    let lista = zalegle().clone();
    for p in lista {
        // pytanie do martwego dysku potrafi trwać, więc bez blokady
        match std::fs::symlink_metadata(&p) {
            Ok(_) => {
                // usunięcie pod blokadą: `zapomnij` nie może wypaść między sprawdzeniem listy a skasowaniem nowego pliku
                let mut z = zalegle();
                if z.contains(&p) && usuniety(&p) {
                    z.retain(|x| *x != p);
                }
            }
            Err(e) if nie_istnieje(&p, &e) => zapomnij(&p),
            Err(_) => {}
        }
    }
}

/// Czy oba pliki mają tę samą treść. Kłopot z odczytem znaczy „nie”.
pub fn ta_sama_tresc(a: &Path, b: &Path) -> bool {
    let (Ok(mut a), Ok(mut b)) = (File::open(a), File::open(b)) else { return false };
    if !matches!((a.metadata(), b.metadata()), (Ok(x), Ok(y)) if x.is_file() && y.is_file() && x.len() == y.len()) {
        return false;
    }
    let (mut x, mut y) = (vec![0u8; 1 << 18], vec![0u8; 1 << 18]);
    loop {
        let Ok(n) = a.read(&mut x) else { return false };
        if n == 0 {
            return true;
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// Suma CRC-32 pliku na dysku.
pub(crate) fn crc(p: &Path) -> Option<u32> {
    let mut f = File::open(p).ok()?;
    let mut b = vec![0u8; 1 << 18];
    let mut c = flate2::Crc::new();
    loop {
        match f.read(&mut b).ok()? {
            0 => return Some(c.sum()),
            n => c.update(&b[..n]),
        }
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn kody() {
        let e = |k| format!("błąd zapisu „V:\\x (1).tmp”: {}", std::io::Error::from_raw_os_error(k));
        assert_eq!(kod_windows(&e(21)), Some(21));
        assert!(dysk_zniknal(&e(21)) && dysk_zniknal(&e(1167)) && !dysk_zniknal(&e(5)) && !dysk_zniknal(&e(1117)));
        assert!(brak_miejsca(&e(112)) && przerywa(&e(112)) && !przerywa(&e(2)));
        assert_eq!(kod_windows("bez kodu"), None);
    }

    #[test]
    fn zalegle_pliki() {
        let f = std::env::temp_dir().join(format!("szw_zalegle_{}", std::process::id()));
        std::fs::create_dir_all(&f).unwrap();
        let (a, b) = (f.join("a"), f.join("b"));
        // otwarty bez zgody na usuwanie: nie da się go skasować
        let otworz = |p: &Path| std::os::windows::fs::OpenOptionsExt::share_mode(File::options().create(true).truncate(true).write(true), 0).open(p).unwrap();
        let (x, y) = (otworz(&a), otworz(&b));
        skasuj(&a);
        skasuj(&b);
        usun_zalegle();
        assert!(a.exists() && b.exists());
        drop((x, y));
        // „b” to już nowy plik innego zadania
        zapomnij(&b);
        usun_zalegle();
        assert!(!a.exists() && b.exists());
        // nieistniejący dysk zostaje na liście, a brakujący folder na istniejącym nie
        let brak = ('D'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))).find(|p| std::fs::metadata(p).is_err()).unwrap().join("x.tmp");
        skasuj(&brak);
        skasuj(&f.join("nie ma/x.tmp"));
        usun_zalegle();
        assert_eq!(*zalegle(), [brak.clone()]);
        zapomnij(&brak);
        std::fs::remove_dir_all(&f).unwrap();
    }

    #[test]
    fn sprzatanie_w_podfolderach() {
        let f = std::env::temp_dir().join(format!("szw_glebiej_{}", std::process::id()));
        std::fs::create_dir_all(f.join("a/b")).unwrap();
        let obcy = std::process::id() ^ 1;
        let (nasz, cudzy) = (f.join(format!("a/b/.szw_{obcy:x}_1.tmp")), f.join("a/b/.szw_1_1.tmp"));
        std::fs::write(&nasz, "x").unwrap();
        std::fs::write(&cudzy, "x").unwrap();
        Wznowienie { pidy: vec![obcy, std::process::id()] }.sprzatnij_glebiej(&f);
        assert!(!nasz.exists() && cudzy.exists());
        std::fs::remove_dir_all(&f).unwrap();
    }
}
