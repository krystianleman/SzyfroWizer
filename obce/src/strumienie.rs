//! Strumienie GZ, XZ, ZST, BZ2: wspólne kodery i dekodery oraz pojedyncze pliki bez TAR.

use crate::odbior::Odbior;
use crate::spis::{Czytacz, Postep, Spis};
use crate::{sciezki, siodme, system, Format, Wpis, Wynik};
use lzma_rust2::{XzOptions, XzReader, XzWriterMt};
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::num::NonZeroU64;
use std::path::Path;
use std::time::SystemTime;

/// Powyżej tej wielkości pliku nie liczymy rozmiaru po rozpakowaniu na potrzeby listy.
const LICZ_DO: u64 = 256 << 20;

// ---------- odczyt ----------

/// Dekoder strumienia; dla `Tar` sam plik.
pub fn dekoder(plik: &Path, format: Format) -> Wynik<Box<dyn Read>> {
    let f = File::open(sciezki::dluga(plik)).map_err(|e| format!("Nie można otworzyć {}: {e}", plik.display()))?;
    let r = BufReader::with_capacity(1 << 17, f);
    let limit = system::limit_odczytu();
    Ok(match format {
        Format::Gz | Format::TarGz => Box::new(flate2::bufread::MultiGzDecoder::new(r)),
        Format::Xz | Format::TarXz => Box::new(XzReader::new_mem_limit(r, true, (limit / 1024) as u32)),
        Format::Zst | Format::TarZst => {
            let mut d = zstd::stream::read::Decoder::with_buffer(r).map_err(|e| e.to_string())?;
            // okno to potęga dwójki, największe dozwolone w Zstd ma 2 GB
            d.window_log_max(limit.ilog2().min(31)).map_err(|e| e.to_string())?;
            Box::new(d)
        }
        Format::Bz2 | Format::TarBz2 => Box::new(bzip2::bufread::MultiBzDecoder::new(r)),
        _ => Box::new(r),
    })
}

pub fn opis_odczytu(e: io::Error) -> String {
    let t = e.to_string();
    if t.contains("mem_limit") || t.contains("too much memory") {
        system::komunikat_pamieci()
    } else {
        format!("Uszkodzone archiwum: {t}")
    }
}

/// Czy blok 512 bajtów jest nagłówkiem TAR (zgodna suma kontrolna).
pub fn naglowek_tar(b: &[u8; 512]) -> bool {
    let pole = std::str::from_utf8(&b[148..156]).unwrap_or("").trim_matches([' ', '\0']);
    let Ok(suma) = u32::from_str_radix(pole, 8) else { return false };
    let licz = |z: fn(u8) -> i64| -> i64 {
        b.iter().enumerate().map(|(i, &x)| if (148..156).contains(&i) { 32 } else { z(x) }).sum()
    };
    b[0] != 0 && (licz(|x| x as i64) == suma as i64 || licz(|x| x as i8 as i64) == suma as i64)
}

pub fn zaczyna_sie_tarem(plik: &Path, format: Format) -> bool {
    let Ok(mut r) = dekoder(plik, format) else { return false };
    let mut b = [0u8; 512];
    r.read_exact(&mut b).is_ok() && naglowek_tar(&b)
}

/// Nazwa pliku w środku: nazwa archiwum bez ostatniego rozszerzenia.
fn nazwa_w_srodku(plik: &Path) -> String {
    let n = plik.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match n.rsplit_once('.') {
        Some((r, k)) if !r.is_empty() && ["gz", "xz", "zst", "bz2"].contains(&k.to_lowercase().as_str()) => r.to_string(),
        _ => format!("{n}.rozpakowany"),
    }
}

/// Czas z nagłówka GZ, a gdy go nie ma, czas samego archiwum.
fn czas(plik: &Path, format: Format) -> Option<SystemTime> {
    let dluga = sciezki::dluga(plik);
    if format == Format::Gz {
        let mut b = [0u8; 8];
        if File::open(&dluga).and_then(|mut f| f.read_exact(&mut b)).is_ok() {
            let s = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            if s != 0 {
                return system::z_unix(s as i64, 0);
            }
        }
    }
    std::fs::metadata(&dluga).ok()?.modified().ok()
}

pub fn lista(plik: &Path, format: Format) -> Wynik<Vec<Wpis>> {
    let dluga = sciezki::dluga(plik);
    let spakowany = std::fs::metadata(&dluga).map_err(|e| e.to_string())?.len();
    let rozmiar = if format == Format::Xz {
        let f = File::open(&dluga).map_err(|e| e.to_string())?;
        lzma_rust2::xz_uncompressed_size(BufReader::new(f)).map_err(opis_odczytu)?
    } else if spakowany <= LICZ_DO {
        io::copy(&mut dekoder(plik, format)?, &mut io::sink()).map_err(opis_odczytu)?
    } else {
        0
    };
    Ok(vec![Wpis {
        nazwa: nazwa_w_srodku(plik),
        rozmiar,
        spakowany: Some(spakowany),
        czas: czas(plik, format).map(system::do_unix),
        folder: false,
        zaszyfrowany: false,
    }])
}

pub fn przejdz(plik: &Path, format: Format, odb: &mut Odbior) -> Wynik<()> {
    let nazwa = nazwa_w_srodku(plik);
    if odb.chce(&nazwa) {
        let mut r = dekoder(plik, format)?;
        odb.plik(&nazwa, czas(plik, format), None, &mut r, &opis_odczytu)?;
    }
    Ok(())
}

// ---------- zapis ----------

/// Koder strumienia; `zakoncz` dopisuje stopkę z sumą kontrolną.
pub enum Koder<W: Write> {
    Goly(W),
    Gz(flate2::write::GzEncoder<W>),
    Xz(Box<XzWriterMt<W>>),
    Zst(zstd::stream::write::Encoder<'static, W>),
    Bz2(bzip2::write::BzEncoder<W>),
}

impl<W: Write> Koder<W> {
    pub fn nowy(w: W, format: Format, poziom: u8, czas: Option<SystemTime>) -> Wynik<Self> {
        let blad = |e: io::Error| format!("Nie można rozpocząć kompresji: {e}");
        let p = poziom.min(9) as u32;
        Ok(match format {
            Format::Gz | Format::TarGz => {
                let s = czas.map(system::do_unix).and_then(|s| u32::try_from(s).ok()).unwrap_or(0);
                Koder::Gz(flate2::GzBuilder::new().mtime(s).write(w, flate2::Compression::new(p)))
            }
            Format::Xz | Format::TarXz => {
                let (slownik, porcja) = siodme::slownik_i_porcja(poziom);
                let mut o = XzOptions::with_preset(p);
                o.set_block_size(NonZeroU64::new(porcja));
                Koder::Xz(Box::new(XzWriterMt::new(w, o, system::watki(slownik * 12 + porcja * 2)).map_err(blad)?))
            }
            Format::Zst | Format::TarZst => {
                let z = [1, 1, 3, 5, 7, 9, 12, 15, 18, 19][p as usize];
                let mut e = zstd::stream::write::Encoder::new(w, z).map_err(blad)?;
                e.include_checksum(true).map_err(blad)?;
                e.multithread(system::watki(if z >= 15 { 200 << 20 } else { 40 << 20 })).map_err(blad)?;
                if z >= 15 {
                    // okno 128 MB: tyle inne programy przyjmują bez dodatkowych opcji
                    e.long_distance_matching(true).map_err(blad)?;
                    e.window_log(27).map_err(blad)?;
                }
                Koder::Zst(e)
            }
            Format::Bz2 | Format::TarBz2 => {
                Koder::Bz2(bzip2::write::BzEncoder::new(w, bzip2::Compression::new(p.max(1))))
            }
            _ => Koder::Goly(w),
        })
    }

    pub fn zakoncz(self) -> Wynik<()> {
        let w = match self {
            Koder::Goly(w) => Ok(w),
            Koder::Gz(e) => e.finish(),
            Koder::Xz(e) => e.finish(),
            Koder::Zst(e) => e.finish(),
            Koder::Bz2(e) => e.finish(),
        };
        crate::domknij(w.map_err(|e| format!("Błąd zapisu archiwum: {e}"))?)
    }
}

impl<W: Write> Write for Koder<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Koder::Goly(w) => w.write(b),
            Koder::Gz(w) => w.write(b),
            Koder::Xz(w) => w.write(b),
            Koder::Zst(w) => w.write(b),
            Koder::Bz2(w) => w.write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        // opróżnianie w środku strumienia tylko psułoby kompresję; robi to `zakoncz`
        Ok(())
    }
}

pub fn spakuj<W: Write>(w: W, format: Format, spis: &mut Spis, poziom: u8, postep: &RefCell<Postep>) -> Wynik<()> {
    let [p] = spis.pozycje.as_slice() else {
        return Err("Ten format mieści tylko jeden plik. Do wielu plików wybierz np. TAR.GZ albo ZIP.".into());
    };
    if p.folder {
        return Err("Ten format mieści tylko jeden plik, a nie folder. Wybierz np. TAR.GZ albo ZIP.".into());
    }
    let mut k = Koder::nowy(w, format, poziom, p.czas)?;
    if let Some(mut r) = Czytacz::otworz(p, &mut spis.pominiete, postep) {
        io::copy(&mut r, &mut k).map_err(|e| format!("Błąd pakowania {}: {e}", p.nazwa))?;
    }
    k.zakoncz()
}
