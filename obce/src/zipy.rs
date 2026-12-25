//! ZIP: odczyt (AES, stary ZipCrypto, także stare metody kompresji), zapis z AES-256.

use crate::odbior::Odbior;
use crate::spis::{Czytacz, Postep, Spis};
use crate::{sciezki, system, Proba, Wpis, Wynik, BRAK_HASLA, ZLE_HASLO};
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::Path;
use std::time::SystemTime;
use zip::extra_fields::ExtraField;
use zip::result::ZipError;
use zip::write::FileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

type Archiwum = ZipArchive<BufReader<File>>;

fn opis(e: ZipError) -> String {
    match e {
        ZipError::Io(e) => format!("Uszkodzone archiwum ZIP: {e}"),
        ZipError::InvalidPassword => ZLE_HASLO.into(),
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => BRAK_HASLA.into(),
        ZipError::UnsupportedArchive(t) => format!("Nieobsługiwane archiwum ZIP: {t}"),
        ZipError::CompressionMethodNotSupported(m) => format!("Nieobsługiwana metoda kompresji ZIP (nr {m})."),
        e => format!("Uszkodzone archiwum ZIP: {e}"),
    }
}

fn otworz(plik: &Path) -> Wynik<Archiwum> {
    let f = File::open(sciezki::dluga(plik)).map_err(|e| format!("Nie można otworzyć {}: {e}", plik.display()))?;
    ZipArchive::new(BufReader::with_capacity(1 << 17, f)).map_err(opis)
}

struct Dane {
    nazwa: String,
    folder: bool,
    dowiazanie: bool,
    zaszyfrowany: bool,
    aes: bool,
    rozmiar: u64,
    spakowany: u64,
    czas: Option<SystemTime>,
    metoda: CompressionMethod,
    crc: u32,
}

fn bez_zer(n: &[u8]) -> &[u8] {
    &n[..n.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1)]
}

fn dane(a: &mut Archiwum, i: usize) -> Wynik<Dane> {
    let f = a.by_index_raw(i).map_err(opis)?;
    // część programów dopisuje do nazwy końcowe zera (Windows i WinRAR je pomijają); zero w środku nadal odrzuca `bezpieczna_sciezka`
    let surowa = system::dekoduj(bez_zer(f.name_raw()));
    let mut czas = None;
    let mut aes = false;
    for pole in f.extra_data_fields() {
        match pole {
            // czas NTFS jest dokładniejszy, więc wygrywa
            ExtraField::Ntfs(n) => czas = system::z_filetime(n.mtime()).or(czas),
            ExtraField::ExtendedTimestamp(t) if czas.is_none() => {
                czas = t.mod_time().and_then(|s| system::z_unix(s as i32 as i64, 0))
            }
            ExtraField::AeXEncryption(_) => aes = true,
            _ => {}
        }
    }
    if czas.is_none() {
        czas = f.last_modified().and_then(|d| {
            system::z_lokalnego(d.year(), d.month() as u16, d.day() as u16, d.hour() as u16, d.minute() as u16, d.second() as u16)
        });
    }
    Ok(Dane {
        folder: surowa.ends_with(['/', '\\']),
        nazwa: sciezki::ujednolic(&surowa),
        dowiazanie: f.is_symlink(),
        zaszyfrowany: f.encrypted(),
        aes,
        rozmiar: f.size(),
        spakowany: f.compressed_size(),
        czas,
        metoda: f.compression(),
        crc: f.crc32(),
    })
}

pub fn lista(plik: &Path) -> Wynik<Vec<Wpis>> {
    let mut a = otworz(plik)?;
    (0..a.len())
        .map(|i| {
            dane(&mut a, i).map(|d| Wpis {
                nazwa: d.nazwa,
                rozmiar: d.rozmiar,
                spakowany: Some(d.spakowany),
                czas: d.czas.map(system::do_unix),
                folder: d.folder,
                zaszyfrowany: d.zaszyfrowany,
            })
        })
        .collect()
}

/// Najmniejszy zaszyfrowany plik.
pub fn do_proby(plik: &Path) -> Wynik<Option<Proba>> {
    let mut a = otworz(plik)?;
    let mut naj: Option<Dane> = None;
    for i in 0..a.len() {
        let d = dane(&mut a, i)?;
        if d.zaszyfrowany && !d.folder && !d.dowiazanie && d.rozmiar > 0 && naj.as_ref().is_none_or(|n| d.spakowany < n.spakowany) {
            naj = Some(d);
        }
    }
    Ok(naj.map(|d| Proba { wczesnie: d.aes || d.metoda != CompressionMethod::Stored, nazwa: d.nazwa }))
}

/// Hasło w bajtach takie, jakiego użył program pakujący. Dla polskich liter próbujemy kolejno
/// UTF-8, strony DOS i strony Windows.
fn dobierz_haslo(a: &mut Archiwum, haslo: &str, zaszyfrowane: &[usize]) -> Wynik<Vec<u8>> {
    let mut proby = vec![haslo.as_bytes().to_vec()];
    if !haslo.is_ascii() {
        for strona in [system::strona_dos(), 1250] {
            if let Some(b) = system::do_strony(haslo, strona) {
                if !proby.contains(&b) {
                    proby.push(b);
                }
            }
        }
    }
    // ZipCrypto ma tylko bajt kontrolny (1 na 256 złych haseł przechodzi), więc pytamy kilka plików
    for p in proby {
        let mut pasuje = true;
        for &i in zaszyfrowane.iter().take(8) {
            match a.by_index_decrypt(i, &p) {
                Ok(_) => {}
                Err(ZipError::InvalidPassword) => {
                    pasuje = false;
                    break;
                }
                Err(e) => return Err(opis(e)),
            }
        }
        if pasuje {
            return Ok(p);
        }
    }
    Err(ZLE_HASLO.into())
}

/// Słownik LZMA/XZ podany w pliku nie może przekroczyć limitu pamięci.
fn sprawdz_slownik(a: &mut Archiwum, i: usize, d: &Dane) -> Wynik<()> {
    if d.zaszyfrowany || !matches!(d.metoda, CompressionMethod::Lzma | CompressionMethod::Xz) {
        return Ok(());
    }
    let mut b = Vec::new();
    a.by_index_raw(i).map_err(opis)?.take(64).read_to_end(&mut b).map_err(|e| opis(e.into()))?;
    let slownik = if d.metoda == CompressionMethod::Lzma {
        b.get(5..9).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as u64)
    } else {
        slownik_xz(&b)
    };
    if slownik.is_some_and(|s| s > system::limit_odczytu()) {
        return Err(system::komunikat_pamieci());
    }
    Ok(())
}

/// Rozmiar słownika z nagłówka pierwszego bloku XZ.
fn slownik_xz(b: &[u8]) -> Option<u64> {
    let flagi = *b.get(13)?;
    let mut poz = 14;
    let liczba = |poz: &mut usize| -> Option<u64> {
        let mut w = 0u64;
        for i in 0..9 {
            let x = *b.get(*poz)?;
            *poz += 1;
            w |= ((x & 0x7F) as u64) << (7 * i);
            if x & 0x80 == 0 {
                return Some(w);
            }
        }
        None
    };
    for bit in [0x40, 0x80] {
        if flagi & bit != 0 {
            liczba(&mut poz)?;
        }
    }
    for _ in 0..=(flagi & 3) {
        let id = liczba(&mut poz)?;
        let ile = liczba(&mut poz)?;
        if id == 0x21 {
            let k = *b.get(poz)? as u32;
            return Some(if k >= 40 { u32::MAX as u64 } else { (2 | (k as u64 & 1)) << (k / 2 + 11) });
        }
        poz += usize::try_from(ile).ok()?;
    }
    None
}

pub fn przejdz(plik: &Path, haslo: Option<&str>, odb: &mut Odbior) -> Wynik<()> {
    let mut a = otworz(plik)?;
    // wiele wpisów na te same dane to typowa bomba; uczciwe programy tak nie robią
    if a.has_overlapping_files().map_err(opis)? {
        return Err("Spreparowane archiwum ZIP: pliki nachodzą na siebie.".into());
    }
    if a.has_duplicate_names() {
        odb.uwaga("(w archiwum powtarzają się nazwy; wzięto ostatnie wersje plików)".into());
    }
    let mut wybrane = Vec::new();
    for i in 0..a.len() {
        let d = dane(&mut a, i)?;
        if odb.chce(&d.nazwa) {
            wybrane.push((i, d));
        }
    }
    let zaszyfrowane: Vec<usize> = wybrane.iter().filter(|(_, d)| d.zaszyfrowany && !d.folder).map(|&(i, _)| i).collect();
    let klucz = match haslo {
        _ if zaszyfrowane.is_empty() => None,
        None => return Err(BRAK_HASLA.into()),
        Some(h) => Some(dobierz_haslo(&mut a, h, &zaszyfrowane)?),
    };
    // pliki w ZIP są niezależne: jeden uszkodzony nie przekreśla pozostałych
    let mut uszkodzone: Vec<String> = Vec::new();
    let mut udane_z_haslem = false;
    for (i, d) in wybrane {
        if d.folder {
            odb.folder(&d.nazwa, d.czas)?;
            continue;
        }
        if d.dowiazanie {
            odb.dowiazanie(&d.nazwa);
            continue;
        }
        // AES w odmianie AE-2 nie podaje sumy: taki plik rozpakuje się jeszcze raz i zostanie porównany
        if (!d.aes || d.crc != 0) && odb.juz_jest(&d.nazwa, d.rozmiar, d.crc) {
            odb.krok(&d.nazwa)?;
            continue;
        }
        sprawdz_slownik(&mut a, i, &d)?;
        let otwarty = match (&klucz, d.zaszyfrowany) {
            (Some(k), true) => a.by_index_decrypt(i, k),
            _ => a.by_index(i),
        };
        let mut f = match otwarty {
            Ok(f) => f,
            Err(ZipError::Io(e)) if crate::dysk_zniknal(&e.to_string()) => return Err(format!("Błąd odczytu archiwum: {e}")),
            Err(ZipError::Io(e)) => {
                uszkodzone.push(format!("{} ({e})", d.nazwa));
                continue;
            }
            Err(e) => return Err(opis(e)),
        };
        // ZipCrypto przepuszcza część złych haseł; wtedy psuje się już pierwszy plik
        let moze_haslo = d.zaszyfrowany && !d.aes && !udane_z_haslem;
        let zly = RefCell::new(None);
        let blad = |e: io::Error| {
            *zly.borrow_mut() = Some(e.to_string());
            String::new()
        };
        let wynik = odb.plik(&d.nazwa, d.czas, Some(d.rozmiar), &mut f, &blad);
        drop(f);
        match (wynik, zly.into_inner()) {
            (Ok(()), _) => udane_z_haslem |= d.zaszyfrowany,
            (Err(_), Some(powod)) if crate::dysk_zniknal(&powod) => return Err(format!("Błąd odczytu archiwum: {powod}")),
            (Err(_), Some(_)) if moze_haslo => return Err(ZLE_HASLO.into()),
            (Err(_), Some(powod)) => uszkodzone.push(format!("{} ({powod})", d.nazwa)),
            (Err(e), None) if e.starts_with("Uszkodzony plik") => uszkodzone.push(d.nazwa),
            (Err(e), None) => return Err(e),
        }
    }
    if !uszkodzone.is_empty() {
        let ile = uszkodzone.len();
        uszkodzone.truncate(20);
        return Err(format!("Uszkodzone pliki w archiwum ({ile}): {}. Pozostałe są dobre.", uszkodzone.join("; ")));
    }
    Ok(())
}

pub fn spakuj<W: Write + Seek>(
    zapis: W,
    spis: &mut Spis,
    poziom: u8,
    haslo: Option<&str>,
    postep: &RefCell<Postep>,
) -> Wynik<()> {
    let mut z = ZipWriter::new(zapis);
    let blad = |nazwa: &str, e: ZipError| format!("Błąd pakowania {nazwa}: {e}");
    for p in &spis.pozycje {
        let mut o: FileOptions<'_, '_, ()> = FileOptions::default();
        o = if poziom == 0 {
            o.compression_method(CompressionMethod::Stored)
        } else {
            o.compression_method(CompressionMethod::Deflated).compression_level(Some(poziom as i64))
        };
        // rozmiary liczone 32-bitowo wystarczają poniżej 4 GB; zapas na dane, które rosną
        o = o.large_file(p.rozmiar >= 0xF000_0000);
        if let Some(h) = haslo {
            o = o.with_aes_encryption(AesMode::Aes256, h);
        }
        let data = p.czas.and_then(system::do_lokalnego).and_then(|[r, m, d, g, min, s]| {
            zip::DateTime::from_date_and_time(r, m as u8, d as u8, g as u8, min as u8, s as u8).ok()
        });
        if let Some(d) = data {
            o = o.last_modified_time(d);
        }
        let ft = p.czas.and_then(system::do_filetime).unwrap_or(0);
        let o = if ft > 0 { o.with_ntfs_times(ft, ft, ft).map_err(|e| blad(&p.nazwa, e))? } else { o.into_full_options() };
        if p.folder {
            z.add_directory(p.nazwa.as_str(), o).map_err(|e| blad(&p.nazwa, e))?;
            continue;
        }
        let Some(mut r) = Czytacz::otworz(p, &mut spis.pominiete, postep) else { continue };
        z.start_file(p.nazwa.as_str(), o).map_err(|e| blad(&p.nazwa, e))?;
        // `io::copy` przekazuje porcje po 8 KB, tu bierzemy większe
        let mut b = vec![0u8; 1 << 17];
        loop {
            let n = r.read(&mut b).map_err(|e| format!("Błąd odczytu {}: {e}", p.nazwa))?;
            if n == 0 {
                break;
            }
            z.write_all(&b[..n]).map_err(|e| format!("Błąd pakowania {}: {e}", p.nazwa))?;
        }
    }
    crate::domknij(z.finish().map_err(|e| format!("Błąd zapisu archiwum: {e}"))?)
}
