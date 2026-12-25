//! Spis plików do spakowania i odczyt ich zawartości z postępem.

use crate::sciezki;
use crate::{Krok, Wynik};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct Pozycja {
    pub dysk: PathBuf,
    pub nazwa: String,
    pub folder: bool,
    pub rozmiar: u64,
    pub czas: Option<SystemTime>,
}

pub struct Spis {
    pub pozycje: Vec<Pozycja>,
    pub pominiete: Vec<String>,
}

/// Zbiera pliki i foldery (z zawartością). `cel` to powstające archiwum: samego siebie nie pakujemy.
pub fn zbierz(wejscie: &[(PathBuf, String)], cel: &Path) -> Wynik<Spis> {
    if wejscie.is_empty() {
        return Err("Nie wybrano plików do spakowania.".into());
    }
    let cel_klucz = cel.to_string_lossy().to_lowercase();
    let mut spis = Spis { pozycje: Vec::new(), pominiete: Vec::new() };
    // nazwa małymi literami -> numer pozycji
    let mut znane: HashMap<String, usize> = HashMap::new();
    let mut stos: Vec<(PathBuf, String, bool)> = Vec::new();
    for (dysk, nazwa) in wejscie.iter().rev() {
        let n = sciezki::ujednolic(nazwa);
        if n.is_empty() || n.starts_with('/') || n.contains(':') || n.split('/').any(|c| c == "..") {
            return Err(format!("Nieprawidłowa nazwa w archiwum: „{nazwa}”."));
        }
        stos.push((sciezki::dluga(dysk), n, true));
    }
    while let Some((dysk, nazwa, wskazany)) = stos.pop() {
        if dysk.to_string_lossy().to_lowercase() == cel_klucz {
            // znalezione w folderze to poprzednia wersja archiwum, ale wskazane wprost ma być spakowane
            if wskazany && dysk.is_file() {
                return Err(format!("Nowe archiwum zastąpiłoby pakowany plik {}. Wybierz inną nazwę.", sciezki::ladna(&dysk)));
            }
            continue;
        }
        // dowiązanie wskazane wprost przez użytkownika śledzimy, znalezione w folderze nie (pętle)
        let meta = if wskazany { std::fs::metadata(&dysk) } else { std::fs::symlink_metadata(&dysk) };
        let meta = match meta {
            Ok(m) => m,
            Err(e) if wskazany => return Err(format!("Nie można odczytać {}: {e}", sciezki::ladna(&dysk))),
            Err(e) if !dostepny(&dysk) => return Err(format!("Dysk ze źródłami jest niedostępny: {e}")),
            Err(e) => {
                spis.pominiete.push(format!("{nazwa} (nie można odczytać: {e})"));
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            spis.pominiete.push(format!("{nazwa} (dowiązanie)"));
            continue;
        }
        if let Some(&i) = znane.get(&nazwa.to_lowercase()) {
            let jest = &spis.pozycje[i];
            let ten_sam = jest.dysk.to_string_lossy().to_lowercase() == dysk.to_string_lossy().to_lowercase();
            if ten_sam || !(jest.folder && meta.is_dir()) {
                if ten_sam {
                    continue;
                }
                return Err(format!("Dwa pliki mają w archiwum tę samą nazwę „{nazwa}”."));
            }
            // dwa różne foldery o tej samej nazwie: łączymy zawartość
        } else {
            znane.insert(nazwa.to_lowercase(), spis.pozycje.len());
            spis.pozycje.push(Pozycja {
                dysk: dysk.clone(),
                nazwa: nazwa.clone(),
                folder: meta.is_dir(),
                rozmiar: if meta.is_dir() { 0 } else { meta.len() },
                czas: meta.modified().ok(),
            });
        }
        if meta.is_dir() {
            let wpisy: io::Result<Vec<_>> = std::fs::read_dir(&dysk).and_then(|d| d.collect());
            let mut wpisy = match wpisy {
                Ok(w) => w,
                Err(e) if !dostepny(&dysk) => return Err(format!("Dysk ze źródłami jest niedostępny: {e}")),
                Err(e) => {
                    spis.pominiete.push(format!("{nazwa} (nie można odczytać folderu: {e})"));
                    continue;
                }
            };
            wpisy.sort_by_key(|w| std::cmp::Reverse(w.file_name()));
            for w in wpisy {
                match w.file_name().to_str() {
                    Some(n) => stos.push((w.path(), format!("{nazwa}/{n}"), false)),
                    None => spis.pominiete.push(format!("{nazwa}/{} (nieprawidłowe znaki)", w.file_name().to_string_lossy())),
                }
            }
        }
    }
    if spis.pozycje.is_empty() {
        return Err("Nie ma nic do spakowania.".into());
    }
    Ok(spis)
}

/// Wspólny licznik pakowania.
pub struct Postep<'a> {
    krok: Krok<'a>,
    pub bajtow: u64,
    pub plikow: u64,
    pub anulowano: bool,
    /// zniknął dysk ze źródłami: archiwum byłoby niepełne
    pub awaria: Option<String>,
}

impl<'a> Postep<'a> {
    pub fn nowy(krok: Krok<'a>) -> Self {
        Postep { krok, bajtow: 0, plikow: 0, anulowano: false, awaria: None }
    }

    fn dodaj(&mut self, n: u64, nazwa: &str) -> io::Result<()> {
        self.bajtow += n;
        if !self.anulowano && !(self.krok)(self.bajtow, nazwa) {
            self.anulowano = true;
        }
        if self.anulowano {
            return Err(io::Error::other(crate::ANULOWANO));
        }
        Ok(())
    }
}

/// Po odłączeniu dysku pliki dają „nie można odnaleźć ścieżki”, więc rozstrzyga jego katalog główny.
fn dostepny(p: &Path) -> bool {
    p.ancestors().last().is_none_or(|k| std::fs::metadata(k).is_ok())
}

/// Plik czytany do archiwum. Czyta dużymi porcjami, bo biblioteki proszą po 4 KB.
pub struct Czytacz<'p, 'a> {
    plik: File,
    nazwa: String,
    bufor: Vec<u8>,
    poz: usize,
    postep: &'p RefCell<Postep<'a>>,
    koniec: bool,
}

impl<'p, 'a> Czytacz<'p, 'a> {
    /// None = pliku nie da się otworzyć; trafia do pominiętych.
    pub fn otworz(p: &Pozycja, pominiete: &mut Vec<String>, postep: &'p RefCell<Postep<'a>>) -> Option<Self> {
        match File::open(&p.dysk) {
            Ok(plik) => Some(Czytacz { plik, nazwa: p.nazwa.clone(), bufor: Vec::new(), poz: 0, postep, koniec: false }),
            Err(e) => {
                let t = format!("{} (nie można otworzyć: {e})", p.nazwa);
                if crate::dysk_zniknal(&t) || !dostepny(&p.dysk) {
                    postep.borrow_mut().awaria.get_or_insert(t.clone());
                }
                pominiete.push(t);
                None
            }
        }
    }
}

impl Read for Czytacz<'_, '_> {
    fn read(&mut self, cel: &mut [u8]) -> io::Result<usize> {
        if self.poz == self.bufor.len() && !self.koniec {
            self.poz = 0;
            self.bufor.resize(1 << 17, 0);
            let n = self.plik.read(&mut self.bufor).inspect_err(|_| self.bufor.clear())?;
            self.bufor.truncate(n);
            let mut p = self.postep.borrow_mut();
            if n == 0 {
                self.koniec = true;
                self.bufor = Vec::new();
                p.plikow += 1;
            }
            p.dodaj(n as u64, &self.nazwa)?;
        }
        let n = cel.len().min(self.bufor.len() - self.poz);
        cel[..n].copy_from_slice(&self.bufor[self.poz..self.poz + n]);
        self.poz += n;
        Ok(n)
    }
}
