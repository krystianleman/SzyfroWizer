//! TAR, także spakowany GZ/XZ/ZST/BZ2.

use crate::odbior::Odbior;
use crate::spis::{Czytacz, Postep, Spis};
use crate::strumienie::{dekoder, opis_odczytu, Koder};
use crate::{sciezki, system, Format, Wpis, Wynik};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::rc::Rc;
use std::time::SystemTime;
use tar::{Archive, Builder, Entry, EntryType, Header};

/// Ile bajtów wolno przeczytać na nagłówki jednego wpisu. Długie nazwy trafiają do pamięci,
/// więc bez limitu spreparowany plik mógłby zająć ją całą.
const LIMIT_NAGLOWKOW: u64 = 16 << 20;

/// Czytnik z licznikiem: odcina nagłówki większe niż limit.
struct Straznik<R> {
    r: R,
    zostalo: Rc<Cell<u64>>,
}

impl<R: Read> Read for Straznik<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.zostalo.get() == 0 && !b.is_empty() {
            return Err(io::Error::other("nagłówek TAR jest zbyt duży"));
        }
        let n = self.r.read(b)?;
        self.zostalo.set(self.zostalo.get().saturating_sub(n as u64));
        Ok(n)
    }
}

impl<R: Seek> Seek for Straznik<R> {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.r.seek(p)
    }
}

struct Dane {
    nazwa: String,
    folder: bool,
    czas: Option<SystemTime>,
    rodzaj: EntryType,
    dowiazanie_do: String,
    /// Plik rzadki w odmianie, której nie umiemy złożyć.
    rzadki_pax: bool,
}

fn dane<R: Read>(e: &mut Entry<R>) -> Dane {
    let surowa = system::dekoduj(&e.path_bytes());
    let rodzaj = e.header().entry_type();
    let mut czas = e.header().mtime().ok().and_then(|s| system::z_unix(s as i64, 0));
    let mut rzadki_pax = false;
    if let Ok(Some(pax)) = e.pax_extensions() {
        for p in pax.flatten() {
            match p.key() {
                Ok("mtime") => czas = p.value().ok().and_then(czas_pax).or(czas),
                Ok(k) if k.starts_with("GNU.sparse.") => rzadki_pax = true,
                _ => {}
            }
        }
    }
    Dane {
        // stare archiwa oznaczają folder samym ukośnikiem na końcu nazwy
        folder: rodzaj.is_dir() || (rodzaj.is_file() && surowa.ends_with('/')),
        nazwa: sciezki::ujednolic(&surowa),
        czas,
        rodzaj,
        dowiazanie_do: e.link_name_bytes().map(|b| sciezki::ujednolic(&system::dekoduj(&b))).unwrap_or_default(),
        rzadki_pax,
    }
}

/// „1700000000.123456789”, także ujemne.
fn czas_pax(t: &str) -> Option<SystemTime> {
    let (s, u) = t.split_once('.').unwrap_or((t, ""));
    let sek: i64 = s.parse().ok()?;
    let nano: u32 = format!("{:0<9.9}", u).parse().ok()?;
    if t.starts_with('-') && nano > 0 {
        system::z_unix(sek - 1, 1_000_000_000 - nano)
    } else {
        system::z_unix(sek, nano)
    }
}

/// Wpisy opisujące archiwum, a nie plik.
fn techniczny(r: EntryType) -> bool {
    r.is_pax_global_extensions() || r.is_pax_local_extensions() || matches!(r.as_byte(), b'V' | b'M')
}

fn dopisz<R: Read>(wynik: &mut Vec<Wpis>, e: &mut Entry<R>) {
    let d = dane(e);
    if !techniczny(d.rodzaj) && !d.nazwa.is_empty() {
        wynik.push(Wpis {
            nazwa: d.nazwa,
            rozmiar: if d.folder { 0 } else { e.size() },
            spakowany: None,
            czas: d.czas.map(system::do_unix),
            folder: d.folder,
            zaszyfrowany: false,
        });
    }
}

pub fn lista(plik: &Path, format: Format) -> Wynik<Vec<Wpis>> {
    let zostalo = Rc::new(Cell::new(LIMIT_NAGLOWKOW));
    let mut wynik = Vec::new();
    if format == Format::Tar {
        // przeskakujemy dane, zamiast je czytać
        let f = File::open(sciezki::dluga(plik)).map_err(|e| format!("Nie można otworzyć {}: {e}", plik.display()))?;
        let dlugosc = f.metadata().map_err(|e| e.to_string())?.len();
        let mut a = Archive::new(Straznik { r: BufReader::new(f), zostalo: zostalo.clone() });
        let mut koniec = 0;
        for e in a.entries_with_seek().map_err(opis_odczytu)? {
            let mut e = e.map_err(opis_odczytu)?;
            if !e.header().entry_type().is_gnu_sparse() {
                koniec = e.raw_file_position().saturating_add(e.size());
            }
            dopisz(&mut wynik, &mut e);
            zostalo.set(LIMIT_NAGLOWKOW);
        }
        if koniec > dlugosc {
            return Err("Uszkodzone archiwum TAR: plik jest ucięty.".into());
        }
    } else {
        let mut a = Archive::new(Straznik { r: dekoder(plik, format)?, zostalo: zostalo.clone() });
        for e in a.entries().map_err(opis_odczytu)? {
            let mut e = e.map_err(opis_odczytu)?;
            dopisz(&mut wynik, &mut e);
            zostalo.set(u64::MAX);
            io::copy(&mut e, &mut io::sink()).map_err(opis_odczytu)?;
            zostalo.set(LIMIT_NAGLOWKOW);
        }
    }
    Ok(wynik)
}

fn konczy_sie_zerami(plik: &Path) -> bool {
    let mut b = [1u8; 512];
    File::open(sciezki::dluga(plik))
        .and_then(|mut f| f.seek(SeekFrom::End(-512)).and_then(|_| f.read_exact(&mut b)))
        .is_ok()
        && b == [0; 512]
}

pub fn przejdz(plik: &Path, format: Format, odb: &mut Odbior) -> Wynik<()> {
    if format == Format::Tar && !konczy_sie_zerami(plik) {
        // TAR nie ma sumy całości; bez znacznika końca mogło zniknąć kilka ostatnich plików
        odb.uwaga("(archiwum nie ma znacznika końca, może być ucięte)".into());
    }
    odb.powtorki_zwykle();
    if format != Format::Tar {
        odb.odkladaj(); // suma kontrolna jest dopiero na końcu strumienia
    }
    let zostalo = Rc::new(Cell::new(LIMIT_NAGLOWKOW));
    let mut a = Archive::new(Straznik { r: dekoder(plik, format)?, zostalo: zostalo.clone() });
    for e in a.entries().map_err(opis_odczytu)? {
        let mut e = e.map_err(opis_odczytu)?;
        let d = dane(&mut e);
        zostalo.set(u64::MAX);
        if techniczny(d.rodzaj) || !odb.chce(&d.nazwa) {
            // dane przeczytamy poniżej
        } else if d.folder {
            odb.folder(&d.nazwa, d.czas)?;
        } else if d.rzadki_pax {
            odb.pomin(&d.nazwa, "plik rzadki w nieobsługiwanej odmianie");
        } else if d.rodzaj.is_file() || d.rodzaj.is_contiguous() || d.rodzaj.is_gnu_sparse() {
            let rozmiar = e.size();
            odb.plik(&d.nazwa, d.czas, Some(rozmiar), &mut e, &opis_odczytu)?;
        } else if d.rodzaj.is_hard_link() {
            odb.kopia(&d.nazwa, &d.dowiazanie_do, d.czas)?;
        } else if d.rodzaj.is_symlink() {
            odb.dowiazanie(&d.nazwa);
        } else {
            odb.pomin(&d.nazwa, "wpis specjalny systemu Unix");
        }
        // resztę danych przelatujemy sami: licznik nagłówków ma liczyć tylko nagłówki
        odb.przelec(&d.nazwa, &mut e, &opis_odczytu)?;
        zostalo.set(LIMIT_NAGLOWKOW);
    }
    // do końca strumienia, żeby dekoder sprawdził swoją sumę
    let mut r = Dopelnienie { r: a.into_inner(), same_zera: true };
    zostalo.set(u64::MAX);
    odb.przelec("", &mut r, &opis_odczytu)?;
    if !r.same_zera {
        // np. kilka archiwów TAR sklejonych w jeden plik: dalsze byłyby po cichu zgubione
        odb.uwaga("(za końcem archiwum są jeszcze dane, których nie rozpakowano)".into());
    }
    Ok(())
}

/// Sprawdza, czy za znacznikiem końca jest tylko zwykłe dopełnienie zerami.
struct Dopelnienie<R> {
    r: R,
    same_zera: bool,
}

impl<R: Read> Read for Dopelnienie<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.r.read(b)?;
        self.same_zera &= b[..n].iter().all(|&x| x == 0);
        Ok(n)
    }
}

pub fn spakuj<W: Write>(w: W, format: Format, spis: &mut Spis, poziom: u8, postep: &RefCell<Postep>) -> Wynik<()> {
    let mut b = Builder::new(Koder::nowy(w, format, poziom, None)?);
    for p in &spis.pozycje {
        let blad = |e: io::Error| format!("Błąd pakowania {}: {e}", p.nazwa);
        let mut h = Header::new_gnu();
        h.set_mtime(p.czas.map(system::do_unix).unwrap_or(0).max(0) as u64);
        if p.folder {
            h.set_entry_type(EntryType::Directory);
            h.set_mode(0o755);
            h.set_size(0);
            b.append_data(&mut h, format!("{}/", p.nazwa), io::empty()).map_err(blad)?;
            continue;
        }
        let Some(r) = Czytacz::otworz(p, &mut spis.pominiete, postep) else { continue };
        h.set_entry_type(EntryType::Regular);
        h.set_mode(0o644);
        h.set_size(p.rozmiar);
        // rozmiar jest zapisany przed danymi, więc musi się zgadzać co do bajtu
        b.append_data(&mut h, &p.nazwa, Dokladnie { r, zostalo: p.rozmiar }).map_err(blad)?;
    }
    b.into_inner().map_err(|e| format!("Błąd zapisu archiwum: {e}"))?.zakoncz()
}

/// Czytnik, który oddaje dokładnie zapowiedzianą liczbę bajtów albo błąd.
struct Dokladnie<R> {
    r: R,
    zostalo: u64,
}

impl<R: Read> Read for Dokladnie<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let zmiana = || io::Error::other("plik zmienił się w trakcie pakowania");
        let n = self.r.read(b)?;
        self.zostalo = self.zostalo.checked_sub(n as u64).ok_or_else(zmiana)?;
        if n == 0 && self.zostalo > 0 && !b.is_empty() {
            return Err(zmiana());
        }
        Ok(n)
    }
}
