//! Poziomy 0-12 i kompresja pojedynczego bloku.
use crate::{blad, Wynik, ANULOWANO};
use lzma_rust2::{EncodeMode, Lzma2Options, Lzma2Reader, Lzma2Writer, LzmaOptions, MfType};
use std::io::{Read, Write};

/// Dostaje liczbę bajtów przetworzonych od poprzedniego wywołania; `false` przerywa.
pub type Krok<'a> = &'a mut dyn FnMut(u64) -> bool;
const PORCJA: usize = 1 << 16;
const MB: usize = 1 << 20;

/// Rodzaj danych: decyduje o kolejności, filtrze i ustawieniach.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum Klasa {
    Tekst,
    Exe,
    Obraz,
    Inne,
    Niescisliwe,
}

pub fn klasa(nazwa: &str) -> Klasa {
    let e = nazwa.rsplit(['.', '/']).next().unwrap_or("").to_ascii_lowercase();
    match e.as_str() {
        "txt" | "md" | "log" | "csv" | "tsv" | "json" | "xml" | "html" | "htm" | "css" | "js" | "ts" | "tsx" | "jsx" | "py" | "rs" | "c" | "h"
        | "cpp" | "hpp" | "cs" | "java" | "kt" | "go" | "php" | "rb" | "sql" | "ini" | "cfg" | "toml" | "yaml" | "yml" | "bat" | "ps1" | "sh"
        | "pas" | "dfm" | "tex" | "srt" | "svg" | "rtf" | "eml" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "epub" => Klasa::Tekst,
        "exe" | "dll" | "sys" | "ocx" | "scr" | "node" | "pyd" | "cpl" | "drv" => Klasa::Exe,
        "png" | "bmp" | "tif" | "tiff" | "ico" | "wav" | "psd" => Klasa::Obraz,
        "jpg" | "jpeg" | "mp4" | "mkv" | "avi" | "mov" | "webm" | "mp3" | "m4a" | "aac" | "ogg" | "opus" | "flac" | "webp" | "heic" | "avif"
        | "7z" | "rar" | "xz" | "zst" | "bz2" | "szw" | "br" => Klasa::Niescisliwe,
        _ => Klasa::Inne,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ustawienia {
    pub silnik: u8,
    pub poziom: u8,
    pub blok: usize,
    /// pamięć jednego wątku pakującego (bez samego bloku)
    pub ram: u64,
    /// pamięć jednego wątku rozpakowującego (bez samego bloku)
    pub ram_odczyt: u64,
    /// ekstremalnie szybko (tylko Zstandard, poziom 1); odczyt jest ten sam
    pub turbo: bool,
}
impl Ustawienia {
    pub fn turbo(self, tak: bool) -> Self {
        Ustawienia { turbo: tak && self.poziom == 1, ..self }
    }
}
/// Ujemny poziom Zstandard: szybszy od pierwszego, słabiej ściska.
const TURBO: i32 = -5;

pub fn ustawienia(poziom: u8, slownik_mb: usize) -> Ustawienia {
    let p = poziom.min(12);
    let blok = MB
        * match (p, slownik_mb) {
            (0, _) => 16,
            (_, s) if s > 0 => s.clamp(1, if p >= 10 { 256 } else { 768 }),
            (1..=4, _) => [16, 32, 64, 128][p as usize - 1],
            (5..=9, _) => [16, 64, 96, 128, 256][p as usize - 5],
            _ => [32, 64, 128][p as usize - 10],
        };
    let (silnik, ram, ram_odczyt) = match p {
        0 => (0, 0, 0),
        1..=4 => (1, blok as u64 * [2, 2, 3, 9][p as usize - 1], blok as u64),
        5..=9 => (2, lzma(p, blok, Klasa::Inne).get_memory_usage() as u64 * 1024, blok as u64),
        _ => (3, cm::pamiec(p, blok), cm::pamiec(p, blok)),
    };
    Ustawienia { silnik, poziom: p, blok, ram: ram + 2 * MB as u64, ram_odczyt: ram_odczyt + 2 * MB as u64, turbo: false }
}

fn lzma(p: u8, blok: usize, k: Klasa) -> LzmaOptions {
    // dokumentacja LZMA: tekst lepiej znosi lc=4, pb=0; surowe obrazy lc=0
    let (lc, lp, pb) = match k {
        Klasa::Tekst => (4, 0, 0),
        Klasa::Obraz => (1, 0, 0),
        _ => (3, 0, 2),
    };
    let slownik = blok.next_power_of_two().max(1 << 16) as u32;
    let (nice, glebia) = match p {
        0..=5 => (32, 0),
        6 => (64, 0),
        7 => (128, 0),
        8 => (273, 0),
        _ => (273, 512),
    };
    LzmaOptions::new(slownik, lc, lp, pb, EncodeMode::Normal, nice, MfType::Bt4, glebia)
}

/// Pisze porcjami, żeby regulator mógł zwolnić, wstrzymać lub przerwać.
fn karm<W: Write>(w: &mut W, d: &[u8], krok: Krok) -> Wynik<()> {
    for c in d.chunks(PORCJA) {
        if !krok(c.len() as u64) {
            return blad(ANULOWANO);
        }
        w.write_all(c).map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn czytaj_porcjami<R: Read>(mut r: R, n: usize, krok: Krok) -> Wynik<Vec<u8>> {
    let mut wy = vec![0; n];
    for c in wy.chunks_mut(PORCJA) {
        if !krok(c.len() as u64) {
            return blad(ANULOWANO);
        }
        r.read_exact(c).map_err(|_| "uszkodzony blok".to_string())?;
    }
    Ok(wy)
}

/// Zwraca (silnik, filtr, dane). Gdy kompresja nic nie daje, oddaje dane bez zmian (silnik 0).
pub fn pakuj(d: Vec<u8>, u: &Ustawienia, k: Klasa, krok: Krok) -> Wynik<(u8, u8, Vec<u8>)> {
    if u.silnik == 0 || d.is_empty() || (k == Klasa::Niescisliwe && !scisliwe(&d)) {
        krok(d.len() as u64);
        return Ok((0, 0, d));
    }
    let filtr = (k == Klasa::Exe && u.silnik >= 2) as u8;
    let mut przefiltrowane = None;
    if filtr == 1 {
        let mut w = lzma_rust2::filter::bcj::BcjWriter::new_x86(Vec::with_capacity(d.len()), 0);
        w.write_all(&d).map_err(|e| e.to_string())?;
        przefiltrowane = Some(w.finish().map_err(|e| e.to_string())?);
    }
    let we = przefiltrowane.as_deref().unwrap_or(&d);
    let wy = match u.silnik {
        1 => {
            let mut w = zstd::Encoder::new(Vec::with_capacity(we.len() / 3), if u.turbo { TURBO } else { [1, 3, 9, 19][u.poziom as usize - 1] }).map_err(|e| e.to_string())?;
            if !u.turbo {
                let _ = w.window_log((usize::BITS - (we.len().max(1 << 17) - 1).leading_zeros()).min(30));
                let _ = w.long_distance_matching(we.len() > 8 * MB);
            }
            let _ = w.set_pledged_src_size(Some(we.len() as u64));
            karm(&mut w, we, krok)?;
            w.finish().map_err(|e| e.to_string())?
        }
        2 => {
            let mut o = Lzma2Options::with_preset(6);
            o.lzma_options = lzma(u.poziom, we.len(), k);
            let mut w = Lzma2Writer::new(Vec::with_capacity(we.len() / 3), o);
            karm(&mut w, we, krok)?;
            let mut v = w.finish().map_err(|e| e.to_string())?;
            // rozmiar słownika potrzebny przy odczycie
            v.extend_from_slice(&lzma(u.poziom, we.len(), k).dict_size.to_le_bytes());
            v
        }
        _ => {
            let mut bylo = 0;
            cm::pakuj(we, u.poziom, &mut |i| {
                let ile = i - bylo;
                bylo = i;
                krok(ile as u64)
            })
            .ok_or(ANULOWANO)?
        }
    };
    if wy.len() >= d.len() { Ok((0, 0, d)) } else { Ok((u.silnik, filtr, wy)) }
}

/// Szybka próba: czy w ogóle warto uruchamiać kompresor.
pub fn scisliwe(d: &[u8]) -> bool {
    let probka = (256 * 1024).min(d.len());
    let miejsca = [0, (d.len() - probka) / 2, d.len() - probka];
    miejsca.iter().any(|&m| zstd::bulk::compress(&d[m..m + probka], 1).is_ok_and(|v| v.len() * 100 < probka * 98))
}

pub fn rozpakuj(d: Vec<u8>, silnik: u8, poziom: u8, filtr: u8, rozm: usize, krok: Krok) -> Wynik<Vec<u8>> {
    let wy = match silnik {
        0 => {
            krok(d.len() as u64);
            if d.len() != rozm {
                return blad("uszkodzony blok");
            }
            d
        }
        1 => {
            let mut r = zstd::Decoder::new(&d[..]).map_err(|e| e.to_string())?;
            r.window_log_max(30).map_err(|e| e.to_string())?;
            czytaj_porcjami(r, rozm, krok)?
        }
        2 => {
            let Some(m) = d.len().checked_sub(4) else { return blad("uszkodzony blok") };
            let slownik = u32::from_le_bytes([d[m], d[m + 1], d[m + 2], d[m + 3]]);
            if slownik as u64 > crate::format::MAX_BLOK {
                return blad("uszkodzony blok");
            }
            czytaj_porcjami(Lzma2Reader::new(&d[..m], slownik, None), rozm, krok)?
        }
        3 if (10..=12).contains(&poziom) => {
            let mut bylo = 0;
            cm::rozpakuj(&d, rozm, poziom, &mut |i| {
                let ile = i - bylo;
                bylo = i;
                krok(ile as u64)
            })
            .ok_or(ANULOWANO)?
        }
        _ => return blad("nieznany sposób kompresji"),
    };
    if filtr == 1 {
        let mut v = Vec::with_capacity(wy.len());
        lzma_rust2::filter::bcj::BcjReader::new_x86(&wy[..], 0).read_to_end(&mut v).map_err(|e| e.to_string())?;
        return Ok(v);
    }
    Ok(wy)
}

/// Pamięć potrzebna do rozpakowania bloku (razem z blokiem).
pub fn ram_odczyt(b: &crate::format::Blok) -> u64 {
    let r = b.rozm;
    b.spak + r + match b.silnik {
        1 => r,
        2 => r.next_power_of_two(),
        3 => cm::pamiec(b.poziom, r as usize),
        _ => 0,
    } + if b.filtr > 0 { r } else { 0 }
}
