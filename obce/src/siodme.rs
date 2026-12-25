//! 7z: odczyt i zapis, AES-256 z szyfrowaniem nazw.

use crate::odbior::Odbior;
use crate::spis::{Czytacz, Postep, Spis};
use crate::{sciezki, system, Proba, Wpis, Wynik, BRAK_HASLA, ZLE_HASLO};
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{
    Archive, ArchiveEntry, ArchiveWriter, BlockDecoder, EncoderConfiguration, EncoderMethod, Error, NtTime, Password,
    SourceReader,
};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::Path;
use std::time::SystemTime;

fn opis(e: Error) -> String {
    match e {
        Error::MaxMemLimited { .. } => system::komunikat_pamieci(),
        Error::PasswordRequired => BRAK_HASLA.into(),
        Error::UnsupportedCompressionMethod(m) => format!("Nieobsługiwana metoda kompresji 7z: {m}."),
        Error::Unsupported(t) => format!("Nieobsługiwane archiwum 7z: {t}"),
        Error::ChecksumVerificationFailed | Error::NextHeaderCrcMismatch => {
            "Uszkodzone archiwum 7z: niezgodna suma kontrolna.".into()
        }
        Error::Io(e, _) | Error::MaybeBadPassword(e) => format!("Uszkodzone archiwum 7z: {e}"),
        Error::Other(t) => format!("Uszkodzone archiwum 7z: {t}"),
        e => format!("Uszkodzone archiwum 7z: {e}"),
    }
}

fn limit_kb() -> usize {
    (system::limit_odczytu() / 1024) as usize
}

struct Otwarte {
    archiwum: Archive,
    zrodlo: BufReader<File>,
    haslo: Option<Password>,
    /// Nagłówek dał się odszyfrować, więc hasło jest dobre.
    pewne: bool,
}

fn otworz(plik: &Path, haslo: Option<&str>) -> Wynik<Otwarte> {
    let f = File::open(sciezki::dluga(plik)).map_err(|e| format!("Nie można otworzyć {}: {e}", plik.display()))?;
    let mut zrodlo = BufReader::with_capacity(1 << 17, f);
    let haslo = haslo.map(Password::new);
    // najpierw bez hasła: tak odróżniamy zaszyfrowany spis od uszkodzonego
    match Archive::read_with_memory_limit(&mut zrodlo, &Password::empty(), limit_kb()) {
        Ok(archiwum) => Ok(Otwarte { archiwum, zrodlo, haslo, pewne: false }),
        Err(Error::PasswordRequired) => {
            let h = haslo.ok_or(BRAK_HASLA)?;
            match Archive::read_with_memory_limit(&mut zrodlo, &h, limit_kb()) {
                Ok(archiwum) => Ok(Otwarte { archiwum, zrodlo, haslo: Some(h), pewne: true }),
                Err(e @ Error::MaxMemLimited { .. }) => Err(opis(e)),
                Err(_) => Err(ZLE_HASLO.into()),
            }
        }
        Err(e) => Err(opis(e)),
    }
}

fn czas(e: &ArchiveEntry) -> Option<SystemTime> {
    e.has_last_modified_date.then(|| system::z_filetime(e.last_modified_date.into())).flatten()
}

/// Dowiązanie Windows (punkt ponownej analizy) albo uniksowe z bitów trybu.
fn dowiazanie(e: &ArchiveEntry) -> bool {
    let a = e.windows_attributes;
    e.has_windows_attributes && (a & 0x400 != 0 || (a & 0x8000 != 0 && (a >> 16) & 0o170000 == 0o120000))
}

pub fn lista(plik: &Path, haslo: Option<&str>) -> Wynik<Vec<Wpis>> {
    let o = otworz(plik, haslo)?;
    Ok(o.archiwum
        .files
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_anti_item)
        .map(|(i, e)| Wpis {
            nazwa: sciezki::ujednolic(&e.name),
            rozmiar: e.size,
            spakowany: (e.compressed_size > 0).then_some(e.compressed_size),
            czas: czas(e).map(system::do_unix),
            folder: e.is_directory,
            zaszyfrowany: e.has_stream && o.archiwum.is_file_encrypted(i),
        })
        .collect())
}

/// Pierwszy plik bloku, bo do dalszych trzeba rozpakować wszystko przed nimi.
pub fn do_proby(plik: &Path, haslo: &str) -> Wynik<Option<Proba>> {
    let a = otworz(plik, Some(haslo))?;
    // odszyfrowany spis potwierdza hasło
    if a.pewne {
        return Ok(None);
    }
    let a = a.archiwum;
    let pierwsze = a.stream_map.block_first_file_index.iter().zip(&a.blocks);
    let naj = pierwsze.filter(|(i, _)| a.is_file_encrypted(**i)).filter_map(|(i, b)| a.files.get(*i).filter(|e| !dowiazanie(e)).map(|e| (e, b))).min_by_key(|(e, _)| e.size);
    let kopia = |b: &sevenz_rust2::Block| b.coders.iter().all(|c| [EncoderMethod::ID_COPY, EncoderMethod::ID_AES256_SHA256].contains(&c.encoder_method_id()));
    Ok(naj.map(|(e, b)| Proba { nazwa: sciezki::ujednolic(&e.name), wczesnie: !kopia(b) }))
}

pub fn przejdz(plik: &Path, haslo: Option<&str>, odb: &mut Odbior) -> Wynik<()> {
    let Otwarte { archiwum, mut zrodlo, haslo, pewne } = otworz(plik, haslo)?;
    let watki = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let chciane: Vec<bool> = archiwum.files.iter().map(|e| odb.chce(&sciezki::ujednolic(&e.name))).collect();
    let bez_hasla = Password::empty();
    let pewne = Cell::new(pewne);

    // foldery i puste pliki, które nie należą do żadnego bloku
    let bez_bloku = |i: usize| archiwum.stream_map.file_block_index.get(i).copied().flatten().is_none();
    for (i, e) in archiwum.files.iter().enumerate() {
        if chciane[i] && bez_bloku(i) {
            wpis(odb, e, &mut io::empty(), false, &pewne)?;
        }
    }
    for nr in 0..archiwum.blocks.len() {
        let pierwszy = archiwum.stream_map.block_first_file_index[nr];
        let h = haslo.as_ref().unwrap_or(&bez_hasla);
        let blok = BlockDecoder::new_with_memory_limit(watki, limit_kb(), nr, &archiwum, h, &mut zrodlo);
        let ile = blok.entry_count();
        let Some(ostatni) = (pierwszy..pierwszy + ile).rev().find(|&i| chciane[i]) else { continue };
        let zaszyfrowany = archiwum.is_file_encrypted(ostatni);
        if zaszyfrowany && haslo.is_none() {
            return Err(BRAK_HASLA.into());
        }
        let mut i = pierwszy;
        let mut moj_blad = None;
        let wynik = blok.for_each_entries(&mut |e, r| {
            let ten = i;
            i += 1;
            let w = if chciane[ten] {
                wpis(odb, e, r, zaszyfrowany, &pewne)
            } else {
                odb.przelec(&e.name, r, &|e| opis_odczytu(e, zaszyfrowany && !pewne.get()))
            };
            match w {
                // dalej w bloku nie ma już nic wybranego
                Ok(()) => Ok(ten < ostatni || ostatni + 1 == pierwszy + ile),
                Err(t) => {
                    moj_blad = Some(t);
                    Err(Error::Other("".into()))
                }
            }
        });
        if let Some(t) = moj_blad {
            return Err(t);
        }
        match wynik {
            Ok(_) => {}
            Err(e @ (Error::MaxMemLimited { .. } | Error::UnsupportedCompressionMethod(_))) => return Err(opis(e)),
            Err(_) if zaszyfrowany && !pewne.get() => return Err(ZLE_HASLO.into()),
            Err(e) => return Err(opis(e)),
        }
    }
    Ok(())
}

fn opis_odczytu(e: io::Error, moze_haslo: bool) -> String {
    match e.downcast::<Error>() {
        Ok(e @ (Error::MaxMemLimited { .. } | Error::Unsupported(_))) => opis(e),
        _ if moze_haslo => ZLE_HASLO.into(),
        Ok(e) => opis(e),
        Err(e) => format!("Uszkodzone archiwum 7z: {e}"),
    }
}

fn wpis(odb: &mut Odbior, e: &ArchiveEntry, r: &mut dyn Read, zaszyfrowany: bool, pewne: &Cell<bool>) -> Wynik<()> {
    let nazwa = sciezki::ujednolic(&e.name);
    let blad = |e: io::Error| opis_odczytu(e, zaszyfrowany && !pewne.get());
    if e.is_anti_item {
        return Ok(());
    }
    if dowiazanie(e) {
        odb.dowiazanie(&nazwa);
        return odb.przelec(&nazwa, r, &blad);
    }
    if e.is_directory {
        return odb.folder(&nazwa, czas(e));
    }
    odb.plik(&nazwa, czas(e), Some(e.size), r, &blad)?;
    if zaszyfrowany && e.size > 0 && e.has_crc {
        pewne.set(true); // suma się zgadza, więc hasło jest dobre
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
    let blad = |e: Error| match e {
        Error::Io(e, _) => format!("Błąd pakowania: {e}"),
        e => format!("Błąd pakowania: {e}"),
    };
    let mut z = ArchiveWriter::new(zapis).map_err(blad)?;
    let mut metody: Vec<EncoderConfiguration> = Vec::new();
    if let Some(h) = haslo {
        metody.push(AesEncoderOptions::new(Password::new(h)).into());
    }
    metody.push(if poziom == 0 {
        EncoderConfiguration::new(EncoderMethod::COPY)
    } else {
        let (slownik, porcja) = slownik_i_porcja(poziom);
        Lzma2Options::from_level_mt(poziom as u32, system::watki(slownik * 12 + porcja * 2), porcja).into()
    });
    z.set_content_methods(metody);
    z.set_encrypt_header(true);

    let nowy_wpis = |p: &crate::spis::Pozycja| {
        let mut e = if p.folder { ArchiveEntry::new_directory(&p.nazwa) } else { ArchiveEntry::new_file(&p.nazwa) };
        if let Some(ft) = p.czas.and_then(system::do_filetime) {
            e.has_last_modified_date = true;
            e.last_modified_date = NtTime::new(ft);
        }
        e
    };
    let mut pliki = Vec::new();
    for p in &spis.pozycje {
        if p.folder {
            z.push_archive_entry(nowy_wpis(p), None::<&[u8]>).map_err(blad)?;
        } else {
            pliki.push(p);
        }
    }
    // podobne pliki obok siebie: rozszerzenie, potem nazwa
    pliki.sort_by_cached_key(|p| {
        let n = p.nazwa.rsplit('/').next().unwrap_or("").to_lowercase();
        (n.rsplit_once('.').map(|(_, r)| r.to_string()).unwrap_or_default(), n)
    });

    // bloki ciągłe z ograniczeniem, żeby wyjęcie jednego pliku nie wymagało czytania całości
    let limit_bloku: u64 = if poziom >= 7 { 1 << 30 } else { 256 << 20 };
    let mut wpisy = Vec::new();
    let mut czytacze = Vec::new();
    let mut w_bloku = 0;
    for p in pliki {
        let Some(mut r) = Czytacz::otworz(p, &mut spis.pominiete, postep) else { continue };
        if p.rozmiar == 0 {
            // pusty plik nie ma strumienia; gdyby w międzyczasie urósł, trafi do bloku
            let mut b = [0u8; 1];
            let n = r.read(&mut b).map_err(|e| format!("Błąd odczytu {}: {e}", p.nazwa))?;
            if n == 0 {
                z.push_archive_entry(nowy_wpis(p), None::<&[u8]>).map_err(blad)?;
                continue;
            }
            return Err(format!("Plik {} zmienił się w trakcie pakowania.", p.nazwa));
        }
        if !wpisy.is_empty() && (w_bloku + p.rozmiar > limit_bloku || wpisy.len() >= 1000) {
            z.push_archive_entries(std::mem::take(&mut wpisy), std::mem::take(&mut czytacze)).map_err(blad)?;
            w_bloku = 0;
        }
        w_bloku += p.rozmiar;
        wpisy.push(nowy_wpis(p));
        czytacze.push(SourceReader::new(r));
    }
    if !wpisy.is_empty() {
        z.push_archive_entries(wpisy, czytacze).map_err(blad)?;
    }
    crate::domknij(z.finish().map_err(|e| format!("Błąd zapisu archiwum: {e}"))?)
}

/// Słownik poziomu (jak w bibliotece) i wielkość niezależnej porcji dla jednego wątku.
pub fn slownik_i_porcja(poziom: u8) -> (u64, u64) {
    const MB: u64 = 1 << 20;
    let slownik = [MB / 4, MB, 2 * MB, 4 * MB, 4 * MB, 8 * MB, 8 * MB, 16 * MB, 32 * MB, 64 * MB][poziom.min(9) as usize];
    (slownik, (slownik * 4).max(4 * MB))
}
