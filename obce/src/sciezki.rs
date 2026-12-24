//! Ścieżki: bezpieczne nazwy z archiwum, długie ścieżki Windows, pliki tymczasowe.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Miejsce pliku z archiwum wewnątrz `cel`; None, gdy nazwa mogłaby wyjść poza `cel` albo
/// trafić w urządzenie Windows. Znaki niedozwolone w Windows (`<>"|?*`, sterujące) oraz
/// kropki i spacje na końcu członu zamieniamy na `_`.
pub fn bezpieczna_sciezka(cel: &Path, nazwa: &str) -> Option<PathBuf> {
    if nazwa.starts_with(['/', '\\']) || nazwa.contains([':', '\0']) {
        return None;
    }
    let mut wynik = cel.to_path_buf();
    let mut czlonow = 0;
    for czlon in nazwa.split(['/', '\\']) {
        if czlon.is_empty() || czlon == "." {
            continue;
        }
        let rdzen = czlon.trim_end_matches(['.', ' ']);
        if rdzen.is_empty() || zastrzezona(czlon) {
            return None;
        }
        let mut czysty: String = rdzen
            .chars()
            .map(|c| if c.is_control() || "<>\"|?*".contains(c) { '_' } else { c })
            .collect();
        // końcówkę Windows by po cichu obcięła
        czysty.extend(czlon[rdzen.len()..].chars().map(|_| '_'));
        if czysty.encode_utf16().count() > 255 {
            return None;
        }
        wynik.push(czysty);
        czlonow += 1;
    }
    (czlonow > 0).then_some(wynik)
}

/// CON, NUL, COM1 itd., także z rozszerzeniem („nul.txt”).
fn zastrzezona(czlon: &str) -> bool {
    let baza = czlon.split('.').next().unwrap_or("").trim_end().to_uppercase();
    if matches!(baza.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$") {
        return true;
    }
    let mut z = baza.chars();
    let prefiks: String = z.by_ref().take(3).collect();
    let reszta: Vec<char> = z.collect();
    (prefiks == "COM" || prefiks == "LPT") && reszta.len() == 1 && "0123456789¹²³".contains(reszta[0])
}

/// Postać `\\?\`, która nie ma limitu 260 znaków.
pub fn dluga(p: &Path) -> PathBuf {
    let pelna = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let Some(t) = pelna.to_str() else { return pelna };
    if t.starts_with(r"\\?\") || t.starts_with(r"\\.\") {
        pelna
    } else if let Some(sieciowa) = t.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{sieciowa}"))
    } else {
        PathBuf::from(format!(r"\\?\{t}"))
    }
}

/// Ścieżka do pokazania użytkownikowi, bez `\\?\`.
pub fn ladna(p: &Path) -> String {
    let t = p.to_string_lossy();
    if let Some(r) = t.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{r}")
    } else {
        t.strip_prefix(r"\\?\").unwrap_or(&t).to_string()
    }
}

/// Nazwa z archiwum w jednolitej postaci: `/`, bez pustych członów, `.` i końcowego `/`.
/// Początkowy `/` zostaje, żeby `bezpieczna_sciezka` mogła taką nazwę odrzucić.
pub fn ujednolic(nazwa: &str) -> String {
    let czlony: Vec<&str> = nazwa.split(['/', '\\']).filter(|c| !c.is_empty() && *c != ".").collect();
    let t = czlony.join("/");
    if nazwa.starts_with(['/', '\\']) {
        format!("/{t}")
    } else {
        t
    }
}

/// Plik tymczasowy, który znika sam, jeśli go nie zatwierdzimy.
pub struct Tymczasowy {
    plik: Option<File>,
    sciezka: PathBuf,
}

impl Tymczasowy {
    pub fn nowy(folder: &Path) -> io::Result<Self> {
        static NR: AtomicU64 = AtomicU64::new(0);
        loop {
            let nr = NR.fetch_add(1, Ordering::Relaxed);
            let sciezka = folder.join(format!(".szw_{:x}_{nr:x}.tmp", std::process::id()));
            match OpenOptions::new().read(true).write(true).create_new(true).open(&sciezka) {
                Ok(plik) => return Ok(Tymczasowy { plik: Some(plik), sciezka }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }

    pub fn plik(&self) -> &File {
        self.plik.as_ref().expect("plik otwarty do zamknięcia")
    }

    pub fn sciezka(&self) -> &Path {
        &self.sciezka
    }

    pub fn zamknij(&mut self) {
        self.plik = None;
    }

    /// Zapis na dysk i zmiana nazwy na docelową.
    pub fn zatwierdz(mut self, cel: &Path) -> io::Result<()> {
        if let Some(p) = self.plik.take() {
            p.sync_all()?;
        }
        self.przenies(cel)
    }

    /// Zmiana nazwy na docelową tylko wtedy, gdy nic tam jeszcze nie ma (inaczej `AlreadyExists`).
    /// Sprawdzenie i zmiana to jeden krok systemu, więc dwa archiwa rozpakowywane naraz do
    /// jednego folderu nie zastąpią sobie plików.
    pub fn przenies_na_wolne(&mut self, cel: &Path) -> io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
        self.plik = None;
        let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
        // SAFETY: oba napisy kończą się zerem i żyją do końca wywołania
        if unsafe { MoveFileExW(wide(&self.sciezka).as_ptr(), wide(cel).as_ptr(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        self.sciezka = PathBuf::new();
        Ok(())
    }

    /// Zmiana nazwy na docelową; istniejący plik zostaje zastąpiony, także tylko do odczytu.
    pub fn przenies(&mut self, cel: &Path) -> io::Result<()> {
        self.plik = None;
        let wynik = std::fs::rename(&self.sciezka, cel).or_else(|e| {
            let mut prawa = std::fs::metadata(cel)?.permissions();
            if !prawa.readonly() {
                return Err(e);
            }
            #[allow(clippy::permissions_set_readonly_false)] // w Windows to tylko atrybut pliku
            prawa.set_readonly(false);
            std::fs::set_permissions(cel, prawa)?;
            std::fs::rename(&self.sciezka, cel)
        });
        if wynik.is_ok() {
            self.sciezka = PathBuf::new();
        }
        wynik
    }
}

impl Drop for Tymczasowy {
    fn drop(&mut self) {
        self.plik = None;
        if !self.sciezka.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.sciezka);
        }
    }
}
