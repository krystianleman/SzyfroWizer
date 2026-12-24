//! Rozbiór wnętrza plików: strumienie Deflate (ZIP, DOCX, PDF, gzip, PNG) i JPEG
//! zamieniane na postać lepiej ściśliwą, z przepisem odtworzenia co do bajtu.
use crate::format::Kawalek;
use crate::{blad, Wynik};
use lepton_jpeg::{EnabledFeatures, SingleThreadPool};
use preflate_rs::{preflate_whole_deflate_stream, recreate_whole_deflate_stream, PreflateConfig};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

/// Większe pliki idą strumieniem, bez rozbioru.
pub const MAX_PLIK: usize = 64 << 20;
pub const MAX_STRUMIEN: u64 = 512 << 20;
/// krótsze strumienie nie zwracają kosztu poprawek
const MIN_DEFLATE: usize = 128;
/// najdłuższy tekst jednego strumienia
const MAX_TEKST: u64 = 128 << 20;

/// Wspólna pula rozwiniętych bajtów dla wielu wątków. Kto nie zmieści się w niej choć raz, zamyka ją:
/// dalsze strumienie zostają spakowane. Praca liczy się osobno i nie wraca: strumień, który zawiódł,
/// oddaje pamięć, ale czas procesora już zużył.
pub struct Pula {
    wolne: AtomicU64,
    praca: AtomicU64,
    zamknieta: AtomicBool,
}
impl Pula {
    /// `bajty` trzymane naraz i `praca`: wszystkie rozwinięte bajty, także te na nic.
    pub fn nowa(bajty: u64, praca: u64) -> Pula {
        Pula { wolne: AtomicU64::new(bajty), praca: AtomicU64::new(praca), zamknieta: AtomicBool::new(false) }
    }
    pub fn wolne(&self) -> u64 {
        self.wolne.load(SeqCst)
    }
    pub fn zamknieta(&self) -> bool {
        self.zamknieta.load(SeqCst)
    }
}
/// Pula widziana przez rozbiór jednego pliku.
pub struct Limit<'a> {
    pula: &'a Pula,
    zegar: fn() -> u64,
    /// czas samego liczenia rozmiarów według `zegar`: przy pakowaniu go nie ma, więc nie należy do pomiaru
    pub liczenie: Cell<u64>,
    /// zadanie anulowane
    stop: &'a dyn Fn() -> bool,
}
impl<'a> Limit<'a> {
    pub fn nowy(pula: &'a Pula, zegar: fn() -> u64, stop: &'a dyn Fn() -> bool) -> Limit<'a> {
        Limit { pula, zegar, liczenie: Cell::new(0), stop }
    }
    /// Rezerwuje miejsce na tekst strumienia, zanim cokolwiek trafi do pamięci. `None` = nie zmieści się.
    fn zajmij(&self, d: &[u8]) -> Option<u64> {
        if self.pula.zamknieta() || (self.stop)() {
            return None;
        }
        let t = (self.zegar)();
        // zapas, bo przy błędnym strumieniu biblioteki mogą się różnić o ostatnie bajty; nadmiar zaraz wraca
        let tekst = dlugosc_tekstu(d, MAX_TEKST.min(self.pula.wolne()), self.stop);
        let n = (tekst + (64 << 10)).min(MAX_TEKST);
        self.liczenie.set(self.liczenie.get() + (self.zegar)().saturating_sub(t));
        let starczy = self.pula.praca.try_update(SeqCst, SeqCst, |w| w.checked_sub(tekst)).is_ok();
        if !starczy || self.pula.wolne.try_update(SeqCst, SeqCst, |w| w.checked_sub(n)).is_err() {
            self.pula.zamknieta.store(true, SeqCst);
            return None;
        }
        Some(n)
    }
    fn oddaj(&self, n: u64) {
        self.pula.wolne.fetch_add(n, SeqCst);
    }
}
/// Długość tekstu strumienia Deflate bez trzymania go w pamięci; liczy najwyżej trochę ponad `max`.
fn dlugosc_tekstu(d: &[u8], max: u64, stop: &dyn Fn() -> bool) -> u64 {
    let (mut z, mut buf) = (flate2::Decompress::new(false), vec![0u8; 64 << 10]);
    loop {
        let przed = (z.total_in(), z.total_out());
        let w = z.decompress(&d[przed.0 as usize..], &mut buf, flate2::FlushDecompress::None);
        let po = (z.total_in(), z.total_out());
        if !matches!(w, Ok(flate2::Status::Ok)) || po == przed || po.1 > max || stop() {
            return po.1;
        }
    }
}

struct Rozbior<'a> {
    we: &'a [u8],
    wy: Vec<u8>,
    przepis: Vec<Kawalek>,
    /// dokąd wejście jest już opisane
    do_tad: usize,
    /// kontrola każdego strumienia osobno, a nie tylko całości na końcu
    scisle: bool,
    limit: Option<&'a Limit<'a>>,
    /// ile z puli trzymają dotychczasowe strumienie
    zajete: u64,
}

impl Rozbior<'_> {
    fn surowe(&mut self, koniec: usize) {
        if koniec > self.do_tad {
            self.wy.extend_from_slice(&self.we[self.do_tad..koniec]);
            self.przepis.push(Kawalek::Surowe((koniec - self.do_tad) as u64));
            self.do_tad = koniec;
        }
    }
    fn rozloz(&mut self, d: &[u8]) -> Option<(usize, Vec<u8>, Vec<u8>)> {
        let Some(l) = self.limit else { return rozloz(d, self.scisle, MAX_TEKST) };
        let n = l.zajmij(d)?;
        let w = rozloz(d, self.scisle, n);
        let tekst = w.as_ref().map_or(0, |w| w.1.len() as u64).min(n);
        l.oddaj(n - tekst);
        self.zajete += tekst;
        w
    }
    fn deflate(&mut self, od: usize) -> bool {
        if self.wy.len() as u64 > MAX_STRUMIEN / 2 {
            return false;
        }
        let we = self.we;
        let Some((n, tekst, popr)) = self.rozloz(&we[od..]) else { return false };
        self.surowe(od);
        self.wy.extend_from_slice(&tekst);
        self.wy.extend_from_slice(&popr);
        self.przepis.push(Kawalek::Deflate(tekst.len() as u64, popr.len() as u64));
        self.do_tad = od + n;
        true
    }
    fn jpeg(&mut self, od: usize, koniec: usize) -> bool {
        let Some(v) = jpeg_spakuj(&self.we[od..koniec], self.scisle) else { return false };
        self.surowe(od);
        self.przepis.push(Kawalek::Jpeg(v.len() as u64));
        self.wy.extend_from_slice(&v);
        self.do_tad = koniec;
        true
    }
    fn png(&mut self, od: usize) -> bool {
        let Some((koniec, dane, dl)) = idat(&self.we[od..]) else { return false };
        let Some((n, tekst, popr)) = dane.get(2..).and_then(|d| self.rozloz(d)) else { return false };
        let ogon = &dane[2 + n..];
        self.surowe(od);
        self.wy.extend_from_slice(&dane[..2]);
        self.wy.extend_from_slice(&tekst);
        self.wy.extend_from_slice(&popr);
        self.wy.extend_from_slice(ogon);
        self.przepis.push(Kawalek::Png(tekst.len() as u64, popr.len() as u64, ogon.len() as u64, dl));
        self.do_tad = od + koniec;
        true
    }
}

/// Zwraca (długość strumienia, tekst, poprawki), gdy rozbiór jest opłacalny, a przy `scisle` także sprawdzony.
fn rozloz(d: &[u8], scisle: bool, max: u64) -> Option<(usize, Vec<u8>, Vec<u8>)> {
    let konf = PreflateConfig { verify_compression: false, plain_text_limit: max as usize, ..Default::default() };
    catch_unwind(AssertUnwindSafe(|| {
        let (r, t) = preflate_whole_deflate_stream(d, &konf).ok()?;
        let (n, t) = (r.compressed_size, t.text().to_vec());
        if n < MIN_DEFLATE || n > d.len() || r.corrections.len() > n / 4 + 64 {
            return None;
        }
        let dobrze = !scisle || recreate_whole_deflate_stream(&t, &r.corrections).ok()? == d[..n];
        dobrze.then_some((n, t, r.corrections))
    }))
    .ok()
    .flatten()
}

fn cechy() -> EnabledFeatures {
    EnabledFeatures { max_processor_threads: 1, max_partitions: 1, ..EnabledFeatures::compat_lepton_vector_write() }
}
fn jpeg_spakuj(d: &[u8], scisle: bool) -> Option<Vec<u8>> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut v = std::io::Cursor::new(Vec::new());
        lepton_jpeg::encode_lepton(&mut std::io::Cursor::new(d), &mut v, &cechy(), &SingleThreadPool {}).ok()?;
        let v = v.into_inner();
        (v.len() < d.len() && (!scisle || jpeg_rozpakuj(&v).ok()? == d)).then_some(v)
    }))
    .ok()
    .flatten()
}
fn jpeg_rozpakuj(v: &[u8]) -> Wynik<Vec<u8>> {
    let mut wy = Vec::new();
    catch_unwind(AssertUnwindSafe(|| lepton_jpeg::decode_lepton(&mut std::io::Cursor::new(v), &mut wy, &cechy(), &SingleThreadPool {})))
        .map_err(|_| "uszkodzony obraz JPEG w archiwum".to_string())?
        .map_err(|e| e.to_string())?;
    Ok(wy)
}

/// Ciąg fragmentów IDAT od `d[0]`: (długość w pliku, złączone dane, długości). Tylko gdy sumy CRC są poprawne.
fn idat(d: &[u8]) -> Option<(usize, Vec<u8>, Vec<u32>)> {
    let (mut i, mut dane, mut dl) = (0, vec![], vec![]);
    while let Some(g) = d.get(i..i + 8) {
        let n = u32::from_be_bytes(g[..4].try_into().ok()?) as usize;
        if &g[4..] != b"IDAT" {
            break;
        }
        let tresc = d.get(i + 8..i + 8 + n)?;
        if crc(&d[i + 4..i + 8 + n]).to_be_bytes() != *d.get(i + 8 + n..i + 12 + n)? {
            return None;
        }
        dane.extend_from_slice(tresc);
        dl.push(n as u32);
        i += 12 + n;
    }
    (!dl.is_empty()).then_some((i, dane, dl))
}

fn crc(d: &[u8]) -> u32 {
    const T: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let (mut c, mut k) = (i as u32, 0);
            while k < 8 {
                c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    !d.iter().fold(!0u32, |c, &b| T[((c ^ b as u32) & 255) as usize] ^ (c >> 8))
}

/// `None` = nic do zyskania, zapisz plik bez zmian.
/// Wynik zawsze przechodzi kontrolę całości. Gdy ta zawiedzie, drugie podejście sprawdza każdy strumień i pomija wadliwe.
pub fn rozbierz(we: &[u8]) -> Option<(Vec<u8>, Vec<Kawalek>)> {
    rozbierz_z(we, None)
}
/// Jak `rozbierz`, ale tekst strumieni liczy się do wspólnej puli; te, które się nie mieszczą, zostają bez zmian.
pub fn rozbierz_z(we: &[u8], limit: Option<&Limit>) -> Option<(Vec<u8>, Vec<Kawalek>)> {
    if we.len() < 200 || we.len() > MAX_PLIK {
        return None;
    }
    [false, true].into_iter().find_map(|scisle| proba(we, scisle, limit).transpose()).and_then(Result::ok)
}

/// `Ok(None)` = kontrola całości nie wyszła, `Err` = nie ma czego rozbierać.
fn proba<'a>(we: &'a [u8], scisle: bool, limit: Option<&'a Limit<'a>>) -> Result<Option<(Vec<u8>, Vec<Kawalek>)>, ()> {
    let mut r = Rozbior { we, wy: Vec::with_capacity(we.len()), przepis: vec![], do_tad: 0, scisle, limit, zajete: 0 };
    if we.starts_with(&[0xFF, 0xD8, 0xFF]) {
        r.jpeg(0, we.len());
    }
    let mut i = r.do_tad;
    let pdf = we.starts_with(b"%PDF");
    while i + 30 < we.len() {
        let g = &we[i..];
        let mut trafione = false;
        match g[0] {
            b'P' if g.starts_with(b"PK\x03\x04") => {
                let u16le = |k: usize| u16::from_le_bytes([g[k], g[k + 1]]) as usize;
                let u32le = |k: usize| u32::from_le_bytes([g[k], g[k + 1], g[k + 2], g[k + 3]]) as usize;
                let od = i + 30 + u16le(26) + u16le(28);
                let zaszyfrowany = u16le(6) & 1 == 1;
                if od < we.len() && !zaszyfrowany {
                    match u16le(8) {
                        8 => trafione = r.deflate(od),
                        0 if we[od..].starts_with(&[0xFF, 0xD8, 0xFF]) => {
                            let koniec = od.saturating_add(u32le(18));
                            trafione = koniec <= we.len() && koniec > od && r.jpeg(od, koniec);
                        }
                        _ => {}
                    }
                }
            }
            0x1F if g.starts_with(&[0x1F, 0x8B, 8]) => {
                if let Some(od) = gzip(g) {
                    trafione = r.deflate(i + od);
                }
            }
            b's' if pdf && g.starts_with(b"stream") => {
                let od = i + 6 + if g[6] == 13 && g[7] == 10 { 2 } else { 1 };
                let t = &we[od..];
                if t.len() > 200 {
                    if t[0] & 15 == 8 && (t[0] as u32 * 256 + t[1] as u32) % 31 == 0 {
                        trafione = r.deflate(od + 2);
                    } else if t.starts_with(&[0xFF, 0xD8, 0xFF]) {
                        if let Some(k) = znajdz(t, b"endstream") {
                            let k = if t[..k].ends_with(b"\r\n") { k - 2 } else if t[..k].ends_with(b"\n") { k - 1 } else { k };
                            trafione = r.jpeg(od, od + k);
                        }
                    }
                }
            }
            0x89 if g.starts_with(b"\x89PNG\r\n\x1a\n") => {
                // do pierwszego IDAT przez kolejne fragmenty
                let mut k = 8;
                while let Some(h) = g.get(k..k + 8) {
                    if &h[4..] == b"IDAT" {
                        trafione = r.png(i + k);
                        break;
                    }
                    k += 12 + u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
                }
            }
            _ => {}
        }
        i = if trafione { r.do_tad } else { i + 1 };
    }
    if r.przepis.is_empty() {
        return Err(());
    }
    r.surowe(we.len());
    // ostatnia kontrola całości; po niej przepis jest pewny
    let dobrze = r.wy.len() as u64 <= MAX_STRUMIEN && zloz(&r.wy, &r.przepis, we.len()).is_ok_and(|w| w == we);
    if let (false, Some(l)) = (dobrze, limit) {
        l.oddaj(r.zajete);
    }
    Ok(dobrze.then_some((r.wy, r.przepis)))
}

fn znajdz(d: &[u8], co: &[u8]) -> Option<usize> {
    d.windows(co.len()).position(|w| w == co)
}

fn gzip(g: &[u8]) -> Option<usize> {
    let f = *g.get(3)?;
    if f & 0xE0 != 0 {
        return None;
    }
    let mut p = 10;
    if f & 4 != 0 {
        p += 2 + u16::from_le_bytes([*g.get(p)?, *g.get(p + 1)?]) as usize;
    }
    for bit in [8, 16] {
        if f & bit != 0 {
            p += g.get(p..)?.iter().take(4096).position(|&b| b == 0)? + 1;
        }
    }
    p += if f & 2 != 0 { 2 } else { 0 };
    (p < g.len()).then_some(p)
}

/// Odtwarza oryginał. `rozm` ogranicza wynik, więc spreparowany przepis nie zajmie całej pamięci.
pub fn zloz(str: &[u8], przepis: &[Kawalek], rozm: usize) -> Wynik<Vec<u8>> {
    let mut wy: Vec<u8> = Vec::with_capacity(rozm.min(MAX_PLIK));
    let mut i = 0usize;
    let mut wez = |n: u64| -> Wynik<&[u8]> {
        let k = i.checked_add(n as usize).filter(|k| *k <= str.len()).ok_or("nieprawidłowy przepis pliku")?;
        let s = &str[i..k];
        i = k;
        Ok(s)
    };
    let deflate = |t: &[u8], p: &[u8]| -> Wynik<Vec<u8>> {
        catch_unwind(AssertUnwindSafe(|| recreate_whole_deflate_stream(t, p)))
            .map_err(|_| "nieprawidłowy przepis pliku".to_string())?
            .map_err(|e| e.to_string())
    };
    for k in przepis {
        match k {
            Kawalek::Surowe(n) => wy.extend_from_slice(wez(*n)?),
            Kawalek::Jpeg(n) => wy.extend(jpeg_rozpakuj(wez(*n)?)?),
            Kawalek::Deflate(t, p) => {
                let (t, p) = (wez(*t)?, wez(*p)?);
                wy.extend(deflate(t, p)?);
            }
            Kawalek::Png(t, p, o, dl) => {
                let mut z = wez(2)?.to_vec();
                let (t, p) = (wez(*t)?, wez(*p)?);
                z.extend(deflate(t, p)?);
                z.extend_from_slice(wez(*o)?);
                let mut z = &z[..];
                for &n in dl {
                    if n as usize > z.len() {
                        return blad("nieprawidłowy przepis pliku");
                    }
                    let od = wy.len();
                    wy.extend_from_slice(&n.to_be_bytes());
                    wy.extend_from_slice(b"IDAT");
                    wy.extend_from_slice(&z[..n as usize]);
                    let c = crc(&wy[od + 4..]);
                    wy.extend_from_slice(&c.to_be_bytes());
                    z = &z[n as usize..];
                }
            }
        }
        if wy.len() > rozm {
            return blad("nieprawidłowy przepis pliku");
        }
    }
    if wy.len() != rozm {
        return blad("nieprawidłowy przepis pliku");
    }
    Ok(wy)
}
