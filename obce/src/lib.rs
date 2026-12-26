//! Obce formaty: ZIP, 7z, TAR (także spakowany), pojedyncze GZ/XZ/ZST/BZ2 oraz RAR (tylko odczyt).
//!
//! Rozpakowanie jest strumieniowe: dane idą do pliku tymczasowego obok celu, a nazwa docelowa
//! pojawia się dopiero po sprawdzeniu rozmiaru i sumy kontrolnej. Z archiwum nigdy nie tworzymy
//! dowiązań, a przez istniejące w folderze docelowym nie zapisujemy.

mod awarie;
mod odbior;
mod rary;
mod sciezki;
mod siodme;
mod spis;
mod strumienie;
mod system;
mod tary;
mod zipy;

use odbior::Odbior;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

pub use awarie::{brak_miejsca, dysk_zniknal, kod_windows, przerywa, skasuj, ta_sama_tresc, usun_zalegle, zapomnij, Wznowienie};
pub use sciezki::bezpieczna_sciezka;

pub type Wynik<T> = Result<T, String>;

/// Wywoływane w trakcie pracy: (przetworzone bajty łącznie, bieżący plik); `false` przerywa.
pub type Krok<'a> = &'a mut dyn FnMut(u64, &str) -> bool;

/// Treść błędu po przerwaniu pracy przez `Krok`.
pub const ANULOWANO: &str = "Anulowano.";

pub(crate) const BRAK_HASLA: &str = "HASLO: archiwum jest zaszyfrowane, podaj hasło.";
pub(crate) const ZLE_HASLO: &str = "HASLO: błędne hasło (albo uszkodzone zaszyfrowane dane).";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Zip,
    SiedemZ,
    Tar,
    TarGz,
    TarXz,
    TarZst,
    TarBz2,
    Gz,
    Xz,
    Zst,
    Bz2,
    Rar,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wpis {
    /// Nazwa ze znakiem `/`; folder bez końcowego `/`.
    pub nazwa: String,
    /// Rozmiar po rozpakowaniu; dla bardzo dużych GZ/ZST/BZ2 (ponad 256 MB) 0 = nieznany.
    pub rozmiar: u64,
    pub spakowany: Option<u64>,
    /// Sekundy unix.
    pub czas: Option<i64>,
    pub folder: bool,
    pub zaszyfrowany: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kolizja {
    Nadpisz,
    Pomin,
    ZmienNazwe,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Podsumowanie {
    pub plikow: u64,
    pub bajtow: u64,
    /// Każda pozycja: „nazwa (powód)”.
    pub pominiete: Vec<String>,
}

/// Rozpoznaje format po sygnaturze, a gdy się nie da, po rozszerzeniu.
pub fn rozpoznaj(plik: &Path) -> Option<Format> {
    po_sygnaturze(plik).or_else(|| po_rozszerzeniu(plik))
}

fn po_sygnaturze(plik: &Path) -> Option<Format> {
    let mut bufor = [0u8; 512];
    let mut f = File::open(sciezki::dluga(plik)).ok()?;
    let mut n = 0;
    while n < bufor.len() {
        match f.read(&mut bufor[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(_) => return None,
        }
    }
    let b = &bufor[..n];
    let w_srodku_tar = |pojedynczy: Format| strumienie::zaczyna_sie_tarem(plik, pojedynczy);
    let wybierz = |pojedynczy, tar| Some(if w_srodku_tar(pojedynczy) { tar } else { pojedynczy });
    if b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06") || b.starts_with(b"PK\x07\x08") {
        Some(Format::Zip)
    } else if b.starts_with(b"7z\xBC\xAF\x27\x1C") {
        Some(Format::SiedemZ)
    } else if b.starts_with(b"Rar!\x1A\x07") {
        Some(Format::Rar)
    } else if b.starts_with(&[0x1F, 0x8B, 0x08]) {
        wybierz(Format::Gz, Format::TarGz)
    } else if b.starts_with(b"\xFD7zXZ\x00") {
        wybierz(Format::Xz, Format::TarXz)
    } else if b.starts_with(&[0x28, 0xB5, 0x2F, 0xFD])
        || (n >= 4 && b[0] & 0xF0 == 0x50 && b[1..4] == [0x2A, 0x4D, 0x18])
    {
        wybierz(Format::Zst, Format::TarZst)
    } else if n >= 10
        && b.starts_with(b"BZh")
        && b[3].is_ascii_digit()
        && (b[4..10] == *b"1AY&SY" || b[4..10] == [0x17, 0x72, 0x45, 0x38, 0x50, 0x90])
    {
        wybierz(Format::Bz2, Format::TarBz2)
    } else if n == 512 && strumienie::naglowek_tar(&bufor) {
        Some(Format::Tar)
    } else {
        None
    }
}

/// Format wynikający z samej nazwy. Dokument będący w środku ZIP-em (.docx, .jar) nie jest tu archiwum.
pub fn po_rozszerzeniu(plik: &Path) -> Option<Format> {
    let nazwa = plik.file_name()?.to_string_lossy().to_lowercase();
    // kolejność ma znaczenie: „.tar.gz” przed „.gz”
    const KONCOWKI: &[(&str, Format)] = &[
        (".tar.gz", Format::TarGz),
        (".tgz", Format::TarGz),
        (".tar.xz", Format::TarXz),
        (".txz", Format::TarXz),
        (".tar.zst", Format::TarZst),
        (".tzst", Format::TarZst),
        (".tar.bz2", Format::TarBz2),
        (".tbz2", Format::TarBz2),
        (".tbz", Format::TarBz2),
        (".tar", Format::Tar),
        (".zip", Format::Zip),
        (".7z", Format::SiedemZ),
        (".rar", Format::Rar),
        (".gz", Format::Gz),
        (".xz", Format::Xz),
        (".zst", Format::Zst),
        (".bz2", Format::Bz2),
    ];
    KONCOWKI.iter().find(|(k, _)| nazwa.ends_with(k)).map(|&(_, f)| f)
}

fn format_pliku(plik: &Path) -> Wynik<Format> {
    if !sciezki::dluga(plik).is_file() {
        return Err(format!("Nie ma pliku {}.", plik.display()));
    }
    rozpoznaj(plik).ok_or_else(|| format!("Nieznany format archiwum: {}.", plik.display()))
}

/// Puste hasło znaczy to samo co jego brak.
fn niepuste(haslo: Option<&str>) -> Option<&str> {
    haslo.filter(|h| !h.is_empty())
}

/// Biblioteki dekodujące mogą się wywrócić na spreparowanym pliku. Zamieniamy to na zwykły
/// błąd, żeby jedno złe archiwum nie zabrało ze sobą pozostałych, rozpakowywanych równolegle.
fn bez_paniki<T>(praca: impl FnOnce() -> Wynik<T>) -> Wynik<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(praca))
        .unwrap_or_else(|_| Err("Uszkodzone archiwum: dekoder nie potrafi go odczytać.".into()))
}

pub fn lista(plik: &Path, haslo: Option<&str>) -> Wynik<Vec<Wpis>> {
    let haslo = niepuste(haslo);
    let format = format_pliku(plik)?;
    bez_paniki(|| match format {
        Format::Zip => zipy::lista(plik),
        Format::SiedemZ => siodme::lista(plik, haslo),
        Format::Rar => rary::lista(plik, haslo),
        f @ (Format::Gz | Format::Xz | Format::Zst | Format::Bz2) => strumienie::lista(plik, f),
        f => tary::lista(plik, f),
    })
}

/// Rozpakowuje do folderu `cel`. `wybrane`: nazwy jak w `lista`; folder obejmuje całą zawartość.
pub fn rozpakuj(
    plik: &Path,
    cel: &Path,
    wybrane: Option<&[String]>,
    haslo: Option<&str>,
    kolizja: Kolizja,
    krok: Krok,
) -> Wynik<Podsumowanie> {
    wznow(plik, cel, wybrane, haslo, kolizja, None, krok)
}

/// Jak `rozpakuj`, ale przy wznowieniu pliki, które już są na miejscu i mają tę samą treść, zostają.
pub fn wznow(
    plik: &Path,
    cel: &Path,
    wybrane: Option<&[String]>,
    haslo: Option<&str>,
    kolizja: Kolizja,
    wznowienie: Option<&Wznowienie>,
    krok: Krok,
) -> Wynik<Podsumowanie> {
    let format = format_pliku(plik)?;
    let cel = sciezki::dluga(cel);
    std::fs::create_dir_all(&cel)
        .map_err(|e| format!("Nie można utworzyć folderu {}: {e}", sciezki::ladna(&cel)))?;
    let mut odb = Odbior::nowy(Some(cel), wybrane, kolizja, krok);
    odb.chron(plik, format == Format::Rar);
    if let Some(w) = wznowienie {
        odb.wznow(w);
    }
    przejdz(plik, format, haslo, odb)
}

/// Czyta całe archiwum i sprawdza sumy kontrolne, niczego nie zapisując.
pub fn sprawdz(plik: &Path, haslo: Option<&str>, krok: Krok) -> Wynik<Podsumowanie> {
    let format = format_pliku(plik)?;
    przejdz(plik, format, haslo, Odbior::nowy(None, None, Kolizja::Nadpisz, krok))
}

/// Czy hasło otwiera archiwum. Niczego nie zapisuje i czyta jak najmniej: jeden zaszyfrowany plik.
/// `dalej`: `false` przerywa błędem `ANULOWANO`.
pub fn haslo_pasuje(plik: &Path, haslo: &str, dalej: &mut dyn FnMut() -> bool) -> Wynik<bool> {
    /// Złe klucze dają przypadkowe bajty, a dekompresor odrzuca je na długo przed tą granicą.
    const DOSC: u64 = 64 << 20;
    let format = format_pliku(plik)?;
    let proba = bez_paniki(|| match format {
        Format::Zip => zipy::do_proby(plik),
        Format::SiedemZ => siodme::do_proby(plik, haslo),
        Format::Rar => rary::do_proby(plik, haslo),
        _ => Ok(None),
    });
    let zle = |e: &String| e.starts_with("HASLO:");
    let proba = match proba {
        Err(e) if zle(&e) => return Ok(false),
        p => p?,
    };
    // nic zaszyfrowanego poza spisem, a spis już się otworzył
    let Some(proba) = proba else { return Ok(true) };
    let mut dosc = false;
    let mut krok = |n: u64, _: &str| {
        dosc = proba.wczesnie && n > DOSC;
        !dosc && dalej()
    };
    let w = przejdz(plik, format, Some(haslo), Odbior::nowy(None, Some(&[proba.nazwa]), Kolizja::Nadpisz, &mut krok));
    match w {
        Ok(_) => Ok(true),
        Err(_) if dosc => Ok(true),
        Err(e) if zle(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Ile wejścia leży naraz w pamięci pakującego: wczytane, ale jeszcze nieskompresowane.
pub fn na_zapas(format: Format, poziom: u8) -> u64 {
    match format {
        Format::SiedemZ | Format::Xz | Format::TarXz if poziom > 0 => {
            let (slownik, porcja) = siodme::slownik_i_porcja(poziom);
            // porcja na wątek i dwie w kolejce
            (system::watki(slownik * 12 + porcja * 2) as u64 + 2) * porcja
        }
        _ => 0,
    }
}

/// Plik, na którym najtaniej sprawdzić hasło.
pub(crate) struct Proba {
    pub nazwa: String,
    /// Złe hasło wychodzi na jaw od razu, więc nie trzeba czytać pliku do końca.
    pub wczesnie: bool,
}

fn przejdz(plik: &Path, format: Format, haslo: Option<&str>, mut odb: Odbior) -> Wynik<Podsumowanie> {
    let haslo = niepuste(haslo);
    bez_paniki(|| match format {
        Format::Zip => zipy::przejdz(plik, haslo, &mut odb),
        Format::SiedemZ => siodme::przejdz(plik, haslo, &mut odb),
        Format::Rar => rary::przejdz(plik, haslo, &mut odb),
        Format::Gz | Format::Xz | Format::Zst | Format::Bz2 => strumienie::przejdz(plik, format, &mut odb),
        _ => tary::przejdz(plik, format, &mut odb),
    })?;
    odb.zakoncz()
}

/// Pakuje do pliku `cel` (istniejący zostanie zastąpiony dopiero po udanym zapisie całości).
/// Foldery z `wejscie` są dołączane z całą zawartością; pozycje podane dodatkowo osobno
/// (ta sama ścieżka i nazwa) nie są powielane.
pub fn spakuj(
    cel: &Path,
    format: Format,
    wejscie: &[(PathBuf, String)],
    poziom: u8,
    haslo: Option<&str>,
    krok: Krok,
) -> Wynik<Podsumowanie> {
    let haslo = niepuste(haslo);
    if format == Format::Rar {
        return Err("Archiwów RAR nie tworzymy, można je tylko rozpakować.".into());
    }
    if haslo.is_some() && !matches!(format, Format::Zip | Format::SiedemZ) {
        return Err("Ten format nie obsługuje hasła. Wybierz SZW, 7z albo ZIP.".into());
    }
    let poziom = poziom.min(9);
    let cel = sciezki::dluga(cel);
    let mut spis = spis::zbierz(wejscie, &cel)?;
    let rodzic = cel.parent().ok_or("Nieprawidłowa ścieżka archiwum.")?.to_path_buf();
    std::fs::create_dir_all(&rodzic)
        .map_err(|e| format!("Nie można utworzyć folderu {}: {e}", sciezki::ladna(&rodzic)))?;

    let tmp = sciezki::Tymczasowy::nowy(&rodzic)
        .map_err(|e| format!("Nie można zapisać w folderze {}: {e}", sciezki::ladna(&rodzic)))?;
    let postep = std::cell::RefCell::new(spis::Postep::nowy(krok));
    let zapis = BufWriter::with_capacity(1 << 18, tmp.plik());
    let wynik = match format {
        Format::Zip => zipy::spakuj(zapis, &mut spis, poziom, haslo, &postep),
        Format::SiedemZ => siodme::spakuj(zapis, &mut spis, poziom, haslo, &postep),
        Format::Gz | Format::Xz | Format::Zst | Format::Bz2 => {
            strumienie::spakuj(zapis, format, &mut spis, poziom, &postep)
        }
        _ => tary::spakuj(zapis, format, &mut spis, poziom, &postep),
    };
    let postep = postep.into_inner();
    if postep.anulowano {
        return Err(ANULOWANO.into());
    }
    if let Some(e) = postep.awaria {
        return Err(e);
    }
    wynik?;
    if postep.plikow == 0 && !spis.pominiete.is_empty() {
        return Err(format!("Nic nie spakowano: {}", spis.pominiete.join("; ")));
    }
    tmp.zatwierdz(&cel).map_err(|e| format!("Nie można zapisać {}: {e}", sciezki::ladna(&cel)))?;
    Ok(Podsumowanie { plikow: postep.plikow, bajtow: postep.bajtow, pominiete: spis.pominiete })
}

/// Opróżnia bufor i zwraca błąd zapisu po polsku.
pub(crate) fn domknij<W: Write>(mut w: W) -> Wynik<()> {
    w.flush().map_err(|e| format!("Błąd zapisu archiwum: {e}"))
}
