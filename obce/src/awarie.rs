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

/// Pliki tymczasowe, których nie dało się usunąć, bo zniknął dysk.
static ZALEGLE: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

/// Usuwa plik tymczasowy albo zapamiętuje go do `usun_zalegle`.
pub fn skasuj(p: &Path) {
    let w = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    // 2: pliku nie ma; „nie ma ścieżki” zgłasza też odłączony dysk
    if w.is_err_and(|e| e.raw_os_error() != Some(2)) {
        ZALEGLE.lock().unwrap_or_else(|e| e.into_inner()).push(p.to_path_buf());
    }
}
/// Druga próba, gdy dysk już wrócił.
pub fn usun_zalegle() {
    let z = std::mem::take(&mut *ZALEGLE.lock().unwrap_or_else(|e| e.into_inner()));
    z.iter().filter(|p| std::fs::symlink_metadata(p).is_ok()).for_each(|p| skasuj(p));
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
}
