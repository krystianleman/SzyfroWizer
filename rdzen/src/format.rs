//! Układ pliku .szw:
//! nagłówek | bloki | indeks | fragmenty naprawcze | 2× tabela skrótów | 2. kopia indeksu | 2× nagłówek.
//! Nagłówek: magic 8 B, wersja u16, wypełnienie u16, długość całości u32, długość JSON u32, JSON, zera, BLAKE3 32 B.
use crate::{blad, io, Wynik};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};
use szyfry::{Klucze, Krypto};

pub const MAGIC: &[u8; 8] = b"SZWizer\x1a";
pub const WERSJA: u16 = 1;
pub const MAX_BLOK: u64 = 1 << 30;
const STALE: usize = 20;
const MAX_NAGLOWEK: usize = 1 << 20;
const MAX_INDEKS: u64 = 4 << 30;
/// numery „bloków” innych niż dane (do nonce)
pub const ID_INDEKS: u64 = u64::MAX;
pub const ID_PIECZEC: u64 = u64::MAX - 1;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Naprawa {
    pub procent: u8,
    pub fragment: u32,
    /// fragmentów danych w pasie i pasów w segmencie (przeplot)
    pub w_pasie: u32,
    pub segment: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Naglowek {
    /// losowy znacznik archiwum, powtórzony w indeksie
    pub id: String,
    /// długość danych (bloki + indeks), liczona od końca nagłówka
    pub dane: u64,
    /// indeks: położenie w danych, długość na dysku, długość po rozpakowaniu
    pub indeks: (u64, u64, u64),
    pub indeks_skrot: String,
    pub nazwy_ukryte: bool,
    /// dowód znajomości klucza dla jawnego indeksu
    pub pieczec: Vec<u8>,
    pub naprawa: Option<Naprawa>,
    pub krypto: Option<Krypto>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Blok {
    pub poz: u64,
    pub spak: u64,
    pub rozm: u64,
    /// 0 bez kompresji, 1 Zstd, 2 LZMA2, 3 context mixing
    pub silnik: u8,
    pub poziom: u8,
    /// 1 = filtr x86
    pub filtr: u8,
    pub skrot: String,
}

/// Kawałek przepisu na odtworzenie oryginału ze strumienia zapisanego w archiwum.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Kawalek {
    Surowe(u64),
    /// tekst, poprawki
    Deflate(u64, u64),
    /// PNG: 2 bajty zlib, tekst, poprawki, ogon, długości fragmentów IDAT
    Png(u64, u64, u64, Vec<u32>),
    Jpeg(u64),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Plik {
    pub nazwa: String,
    pub folder: bool,
    pub rozm: u64,
    /// sekundy unix i nanosekundy
    pub czas: (i64, u32),
    pub atrybuty: u32,
    pub skrot: String,
    /// blok, przesunięcie, długość
    pub zakresy: Vec<(u32, u64, u64)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub przepis: Vec<Kawalek>,
}

impl Plik {
    /// Długość strumienia w archiwum (z przepisem inna niż rozmiar pliku).
    pub fn strumien(&self) -> u64 {
        self.zakresy.iter().map(|z| z.2).sum()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Indeks {
    pub id: String,
    pub bloki: Vec<Blok>,
    pub pliki: Vec<Plik>,
}

pub fn skrot(d: &[u8]) -> String {
    blake3::hash(d).to_hex().to_string()
}

impl Naglowek {
    /// `dlugosc` = 0: dobierz; szyfrowane mają zapas na dodatkowe zamki.
    pub fn zapisz(&self, dlugosc: usize) -> Wynik<Vec<u8>> {
        let j = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let trzeba = STALE + j.len() + 32;
        let dl = if dlugosc > 0 {
            dlugosc
        } else if self.krypto.is_some() {
            (trzeba + 6000).next_multiple_of(4096)
        } else {
            trzeba.next_multiple_of(512)
        };
        if trzeba > dl || dl > MAX_NAGLOWEK {
            return blad("nagłówek się nie mieści");
        }
        let mut v = Vec::with_capacity(dl);
        v.extend_from_slice(MAGIC);
        v.extend_from_slice(&WERSJA.to_le_bytes());
        v.extend_from_slice(&[0, 0]);
        v.extend_from_slice(&(dl as u32).to_le_bytes());
        v.extend_from_slice(&(j.len() as u32).to_le_bytes());
        v.extend_from_slice(&j);
        v.resize(dl - 32, 0);
        let s = blake3::hash(&v);
        v.extend_from_slice(s.as_bytes());
        Ok(v)
    }

    /// Zwraca nagłówek i jego długość w pliku.
    fn czytaj(b: &[u8]) -> Wynik<(Naglowek, usize)> {
        if b.len() < STALE + 32 || &b[..8] != MAGIC {
            return blad("to nie jest archiwum .szw");
        }
        let u32le = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        let (dl, j) = (u32le(12), u32le(16));
        if dl > MAX_NAGLOWEK || dl > b.len() || dl < STALE + 32 || j > dl - STALE - 32 {
            return blad("uszkodzony nagłówek");
        }
        if blake3::hash(&b[..dl - 32]).as_bytes()[..] != b[dl - 32..dl] {
            return blad("uszkodzony nagłówek");
        }
        let wersja = u16::from_le_bytes([b[8], b[9]]);
        if wersja > WERSJA {
            return blad(format!("archiwum utworzono nowszą wersją programu (format {wersja})"));
        }
        let n: Naglowek = serde_json::from_slice(&b[STALE..STALE + j]).map_err(|_| "uszkodzony nagłówek".to_string())?;
        let ok = n.indeks.0.checked_add(n.indeks.1).is_some_and(|k| k <= n.dane) && n.indeks.2 <= MAX_INDEKS && n.dane < 1 << 60;
        let ok = ok
            && n.naprawa.is_none_or(|r| {
                (64..=1 << 20).contains(&r.fragment) && r.fragment % 64 == 0 && (1..=32768).contains(&r.w_pasie)
                    && (r.fragment as u64..=1 << 30).contains(&r.segment) && r.segment % r.fragment as u64 == 0 && (1..=100).contains(&r.procent)
            });
        if ok { Ok((n, dl)) } else { blad("uszkodzony nagłówek") }
    }
}

/// Plik archiwum lub jego części (.001, .002…) widziane jako jeden ciąg.
pub struct Zrodlo {
    czesci: Vec<(File, u64, u64)>,
    pub dlugosc: u64,
    pub sciezka: PathBuf,
    nazwy: Vec<PathBuf>,
}

pub(crate) fn czytaj_od(f: &File, mut b: &mut [u8], mut poz: u64) -> std::io::Result<usize> {
    use std::os::windows::fs::FileExt;
    let mut n = 0;
    while !b.is_empty() {
        let k = f.seek_read(b, poz)?;
        if k == 0 {
            break;
        }
        n += k;
        poz += k as u64;
        b = &mut b[k..];
    }
    Ok(n)
}
pub(crate) fn pisz_od(f: &File, mut b: &[u8], mut poz: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !b.is_empty() {
        let k = f.seek_write(b, poz)?;
        if k == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        poz += k as u64;
        b = &b[k..];
    }
    Ok(())
}

impl Zrodlo {
    pub fn otworz(p: &Path) -> Wynik<Zrodlo> {
        let mut nazwy = vec![p.to_path_buf()];
        if p.extension().is_some_and(|e| e == "001") {
            for i in 2..=9999 {
                let n = p.with_extension(format!("{i:03}"));
                if !n.exists() {
                    break;
                }
                nazwy.push(n);
            }
        }
        let (mut czesci, mut poz) = (vec![], 0);
        for n in &nazwy {
            let f = File::open(n).map_err(|e| io("nie mogę otworzyć", n, e))?;
            let dl = f.metadata().map_err(|e| io("nie mogę odczytać", n, e))?.len();
            czesci.push((f, poz, dl));
            poz += dl;
        }
        Ok(Zrodlo { czesci, dlugosc: poz, sciezka: p.into(), nazwy })
    }
    /// Pełne ścieżki plików archiwum (wszystkie części), do porównywania.
    pub(crate) fn pelne_nazwy(&self) -> Vec<PathBuf> {
        self.nazwy.iter().filter_map(|n| std::fs::canonicalize(n).ok()).collect()
    }

    /// Czyta tyle, ile jest; zwraca liczbę bajtów.
    pub fn czytaj(&self, b: &mut [u8], poz: u64) -> Wynik<usize> {
        let mut n = 0;
        for (f, od, dl) in &self.czesci {
            let p = poz + n as u64;
            if p < *od || p >= od + dl || n == b.len() {
                continue;
            }
            let ile = ((od + dl - p) as usize).min(b.len() - n);
            n += czytaj_od(f, &mut b[n..n + ile], p - od).map_err(|e| io("błąd odczytu", &self.sciezka, e))?;
        }
        Ok(n)
    }
    pub fn wez(&self, poz: u64, ile: u64) -> Wynik<Vec<u8>> {
        if poz.checked_add(ile).is_none_or(|k| k > self.dlugosc) {
            return blad("archiwum jest ucięte");
        }
        let mut v = vec![0; ile as usize];
        if self.czytaj(&mut v, poz)? as u64 != ile {
            return blad("archiwum jest ucięte");
        }
        Ok(v)
    }
}

pub struct Archiwum {
    pub zr: Zrodlo,
    pub nag: Naglowek,
    /// długość nagłówka = początek danych
    pub start: u64,
    /// ile z 3 kopii nagłówka było dobrych przed trafieniem na sprawną
    pub nag_zapasowy: bool,
}

impl Archiwum {
    pub fn otworz(p: &Path) -> Wynik<Archiwum> {
        let zr = Zrodlo::otworz(p)?;
        let mut b = vec![0; MAX_NAGLOWEK.min(zr.dlugosc as usize)];
        zr.czytaj(&mut b, 0)?;
        let pierwszy = match Naglowek::czytaj(&b) {
            Ok((nag, dl)) => return Ok(Archiwum { zr, nag, start: dl as u64, nag_zapasowy: false }),
            Err(e) => e,
        };
        // kopie na końcu pliku
        let ogon = (2 * MAX_NAGLOWEK as u64).min(zr.dlugosc);
        let b = zr.wez(zr.dlugosc - ogon, ogon)?;
        for i in (0..b.len().saturating_sub(STALE + 32)).rev() {
            if b[i] == MAGIC[0] && b[i..].starts_with(MAGIC) {
                if let Ok((nag, dl)) = Naglowek::czytaj(&b[i..]) {
                    return Ok(Archiwum { zr, nag, start: dl as u64, nag_zapasowy: true });
                }
            }
        }
        blad(pierwszy)
    }

    pub fn klucze(&self, d: &szyfry::Dostep) -> Wynik<Option<Klucze>> {
        self.nag.krypto.as_ref().map(|k| k.otworz(d)).transpose()
    }

    /// Położenie drugiej kopii indeksu (za danymi naprawczymi i tabelami skrótów).
    pub fn poz_indeksu2(&self) -> u64 {
        self.start + self.nag.dane + crate::naprawa::rozmiar_sekcji(self.nag.dane, self.nag.naprawa)
    }

    /// Drugi wynik: czy trzeba było sięgnąć po kopię.
    pub fn indeks(&self, kl: Option<&Klucze>) -> Wynik<(Indeks, bool)> {
        let n = &self.nag;
        let proba = |poz: u64| -> Wynik<Indeks> {
            let d = self.zr.wez(poz, n.indeks.1)?;
            if skrot(&d) != n.indeks_skrot {
                return blad("uszkodzony spis plików");
            }
            let d = match (n.krypto.is_some(), n.nazwy_ukryte, kl) {
                (true, true, Some(k)) => k.odszyfruj(ID_INDEKS, d)?,
                (true, true, None) => return blad("HASLO: spis plików jest zaszyfrowany"),
                (true, false, Some(k)) => {
                    let w = k.odszyfruj(ID_PIECZEC, n.pieczec.clone()).map_err(|_| "spis plików został podmieniony".to_string())?;
                    if w != blake3::hash(&d).as_bytes() {
                        return blad("spis plików został podmieniony");
                    }
                    d
                }
                _ => d,
            };
            let mut j = Vec::new();
            use std::io::Read;
            zstd::Decoder::new(&d[..])
                .and_then(|mut r| {
                    r.window_log_max(31)?;
                    r.take(n.indeks.2 + 1).read_to_end(&mut j)
                })
                .map_err(|_| "uszkodzony spis plików".to_string())?;
            let i: Indeks = serde_json::from_slice(&j).map_err(|_| "uszkodzony spis plików".to_string())?;
            i.sprawdz(n)?;
            Ok(i)
        };
        match proba(self.start + n.indeks.0) {
            Ok(i) => Ok((i, false)),
            Err(e) if e.starts_with("HASLO:") => Err(e),
            Err(e) => proba(self.poz_indeksu2()).map(|i| (i, true)).map_err(|_| e),
        }
    }
}

impl Indeks {
    /// Spis może pochodzić z cudzego pliku: każda liczba jest sprawdzana przed użyciem.
    fn sprawdz(&self, n: &Naglowek) -> Wynik<()> {
        let zly = || blad("nieprawidłowy spis plików");
        if self.id != n.id {
            return zly();
        }
        for b in &self.bloki {
            if b.rozm > MAX_BLOK || b.spak > MAX_BLOK + (1 << 20) || b.poz.checked_add(b.spak).is_none_or(|k| k > n.dane) || b.silnik > 3 {
                return zly();
            }
        }
        for p in &self.pliki {
            let mut suma = 0u64;
            for &(b, od, dl) in &p.zakresy {
                let Some(b) = self.bloki.get(b as usize) else { return zly() };
                if dl == 0 || od.checked_add(dl).is_none_or(|k| k > b.rozm) {
                    return zly();
                }
                suma = suma.saturating_add(dl);
            }
            if p.przepis.is_empty() {
                if suma != p.rozm {
                    return zly();
                }
            } else {
                let mut s = 0u64;
                for k in &p.przepis {
                    let x = match k {
                        Kawalek::Surowe(a) | Kawalek::Jpeg(a) => *a,
                        Kawalek::Deflate(a, b) => a.saturating_add(*b),
                        Kawalek::Png(a, b, c, _) => a.saturating_add(*b).saturating_add(*c).saturating_add(2),
                    };
                    s = s.saturating_add(x);
                }
                if s != suma || p.rozm > crate::wnetrze::MAX_PLIK as u64 || suma > crate::wnetrze::MAX_STRUMIEN {
                    return zly();
                }
            }
        }
        Ok(())
    }
}
