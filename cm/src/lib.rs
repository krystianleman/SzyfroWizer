//! Kompresor ekstremalny: mieszanie modeli (context mixing), bit po bicie.
//! Własna implementacja. Wyłącznie arytmetyka całkowita, więc wynik jest
//! identyczny na każdym komputerze. Rozpakowanie trwa tyle co pakowanie.

/// Wywoływane co 64 KB z liczbą przetworzonych bajtów; `false` przerywa pracę.
pub type Krok<'a> = &'a mut dyn FnMut(usize) -> bool;

const PORCJA: usize = 1 << 16;

/// Parametry poziomu: rzędy kontekstów, log2 liczby gniazd, modele dodatkowe.
struct Parametry {
    rzedy: &'static [usize],
    log_gniazd: u32,
    dodatkowe: bool,
}

fn parametry(poziom: u8) -> Parametry {
    match poziom {
        0..=10 => Parametry { rzedy: &[1, 2, 3, 4, 6], log_gniazd: 22, dodatkowe: false },
        11 => Parametry { rzedy: &[1, 2, 3, 4, 5, 6], log_gniazd: 23, dodatkowe: true },
        _ => Parametry { rzedy: &[1, 2, 3, 4, 5, 6, 8], log_gniazd: 24, dodatkowe: true },
    }
}

/// Pamięć w bajtach potrzebna do spakowania lub rozpakowania `n` bajtów.
pub fn pamiec(poziom: u8, n: usize) -> u64 {
    let g = gniazda(parametry(poziom).log_gniazd, n);
    (g as u64) * 32 + (4 << 22) + 2 * n as u64
}

/// Małe dane nie potrzebują pełnych tablic.
fn gniazda(log_max: u32, n: usize) -> usize {
    let chce = (n.max(1 << 12) * 4).next_power_of_two();
    chce.min(1 << log_max)
}

// ---------- funkcje logistyczne ----------

struct Tablice {
    /// indeks x+2048, wynik 0..65535
    squash: Vec<i32>,
    /// indeks p (12 bitów), wynik -2047..2047
    stretch: Vec<i32>,
    odwrotnosc: [i32; 256],
}

impl Tablice {
    fn nowe() -> Self {
        // e^(-1/256) w zapisie 0.32, potęgowane kolejnymi mnożeniami
        const R: u64 = 4_278_222_805;
        let mut squash = vec![0i32; 4096];
        let mut e: u64 = 1 << 32;
        for x in 0..2048usize {
            let p = ((65536u128 << 32) / ((1u128 << 32) + e as u128)) as i32;
            let p = p.clamp(16, 65520);
            squash[2048 + x] = p;
            if x > 0 {
                squash[2048 - x] = 65536 - p;
            }
            e = (e * R) >> 32;
        }
        squash[0] = squash[1];
        let mut stretch = vec![0i32; 4096];
        let mut x = 0usize;
        for (p, s) in stretch.iter_mut().enumerate() {
            while x < 4095 && squash[x] < ((p as i32) << 4) + 8 {
                x += 1;
            }
            *s = x as i32 - 2048;
        }
        let mut odwrotnosc = [0i32; 256];
        for (i, o) in odwrotnosc.iter_mut().enumerate() {
            *o = 65536 / (i as i32 + 2);
        }
        Tablice { squash, stretch, odwrotnosc }
    }
    #[inline(always)]
    fn sq(&self, x: i32) -> i32 {
        self.squash[(x.clamp(-2047, 2047) + 2048) as usize]
    }
    #[inline(always)]
    fn st(&self, p16: i32) -> i32 {
        self.stretch[((p16 >> 4) & 4095) as usize]
    }
}

// ---------- mapa prawdopodobieństw z licznikiem (22 bity p, 10 bitów n) ----------

struct Mapa {
    t: Vec<u32>,
    limit: u32,
}

impl Mapa {
    fn nowa(n: usize, limit: u32) -> Self {
        Mapa { t: vec![1 << 31; n], limit }
    }
    #[inline(always)]
    fn p(&self, i: usize) -> i32 {
        (self.t[i] >> 16) as i32
    }
    #[inline(always)]
    fn ucz(&mut self, i: usize, bit: u32, tab: &Tablice) {
        let v = self.t[i];
        let n = v & 1023;
        let p = (v >> 10) as i64;
        let cel = if bit == 1 { (1i64 << 22) - 1 } else { 0 };
        let np = p + (((cel - p) * tab.odwrotnosc[n.min(255) as usize] as i64) >> 16);
        let nn = if n < self.limit { n + 1 } else { n };
        self.t[i] = ((np as u32) << 10) | nn;
    }
}

// ---------- mieszacz ----------

const MAX_WE: usize = 24;

struct Mieszacz {
    wagi: Vec<i32>,
    n: usize,
    wybor: usize,
    wynik: i32,
}

impl Mieszacz {
    fn nowy(n: usize, zestawow: usize, start: i32) -> Self {
        Mieszacz { wagi: vec![start; n * zestawow], n, wybor: 0, wynik: 0 }
    }
    #[inline(always)]
    fn mieszaj(&mut self, we: &[i32; MAX_WE], zestaw: usize) -> i32 {
        self.wybor = zestaw * self.n;
        let w = &self.wagi[self.wybor..self.wybor + self.n];
        let mut s = 0i32;
        for (a, b) in we[..self.n].iter().zip(w) {
            s += (a * b) >> 8;
        }
        self.wynik = (s >> 8).clamp(-2047, 2047);
        self.wynik
    }
    #[inline(always)]
    fn ucz(&mut self, we: &[i32; MAX_WE], blad: i32) {
        let w = &mut self.wagi[self.wybor..self.wybor + self.n];
        for (a, b) in we[..self.n].iter().zip(w) {
            *b = (*b + ((a * blad + (1 << 13)) >> 14)).clamp(-(1 << 19), 1 << 19);
        }
    }
}

// ---------- korekta końcowa (APM) z interpolacją ----------

struct Korekta {
    t: Vec<u16>,
    i: usize,
}

impl Korekta {
    fn nowa(kontekstow: usize, tab: &Tablice) -> Self {
        let mut t = Vec::with_capacity(kontekstow * 33);
        for _ in 0..kontekstow {
            for j in 0..33 {
                t.push(tab.sq((j - 16) * 128) as u16);
            }
        }
        Korekta { t, i: 0 }
    }
    #[inline(always)]
    fn p(&mut self, st: i32, ctx: usize) -> i32 {
        let x = st + 2048;
        let (j, w) = ((x >> 7) as usize, x & 127);
        let b = ctx * 33 + j;
        self.i = if w >= 64 { b + 1 } else { b };
        (self.t[b] as i32 * (128 - w) + self.t[b + 1] as i32 * w) >> 7
    }
    #[inline(always)]
    fn ucz(&mut self, bit: u32) {
        let v = self.t[self.i] as i32;
        let cel = if bit == 1 { 65535 } else { 0 };
        self.t[self.i] = (v + ((cel - v) >> 6)) as u16;
    }
}

// ---------- model ----------

/// Gniazdo: suma kontrolna + 15 węzłów półbajtu (13 bitów p, 3 bity licznika).
type Gniazdo = [u16; 16];
const PUSTY: u16 = 4096 << 3;
const KROKI: [i32; 8] = [32768, 21845, 13107, 9362, 6553, 4681, 3276, 2340];
const PEWNOSC: [i32; 8] = [0, 10, 13, 15, 16, 17, 18, 19];

struct Model {
    tab: Tablice,
    rzedy: &'static [usize],
    modeli: usize,
    dodatkowe: bool,
    gn: Vec<Gniazdo>,
    maska: usize,
    skroty: [u32; 12],
    akt: [usize; 12],
    we: [i32; MAX_WE],
    // ostatnie bajty i bieżący bajt
    c0: usize,
    bitow: u32,
    c8: u64,
    slowo: u32,
    rzad0: Mapa,
    rzad1: Mapa,
    // dopasowania
    pozycje: Vec<u32>,
    wsk: usize,
    dl: usize,
    oczekiwany: u32,
    mapa_dop: Mapa,
    i_dop: usize,
    m1: Mieszacz,
    m2: Mieszacz,
    m3: Mieszacz,
    fin: Mieszacz,
    we_fin: [i32; MAX_WE],
    pr: [i32; 3],
    k1: Korekta,
    k2: Korekta,
    p_fin: i32,
    p: i32,
}

#[inline(always)]
fn miesz(h: u32, x: u32) -> u32 {
    let v = (h ^ x).wrapping_mul(0x9E37_79B1);
    v ^ (v >> 15)
}

impl Model {
    fn nowy(poziom: u8, n: usize) -> Self {
        let par = parametry(poziom);
        let tab = Tablice::nowe();
        let ile = gniazda(par.log_gniazd, n);
        let modeli = par.rzedy.len() + if par.dodatkowe { 3 } else { 1 };
        let mut pusty = [PUSTY; 16];
        pusty[0] = 0;
        let n_we = modeli * 2 + 4;
        let start = (1 << 16) * 3 / (modeli as i32 + 2);
        let mut m = Model {
            rzedy: par.rzedy,
            modeli,
            dodatkowe: par.dodatkowe,
            gn: vec![pusty; ile],
            maska: ile - 1,
            skroty: [0; 12],
            akt: [0; 12],
            we: [0; MAX_WE],
            c0: 1,
            bitow: 0,
            c8: 0,
            slowo: 0,
            rzad0: Mapa::nowa(256, 1000),
            rzad1: Mapa::nowa(65536, 250),
            pozycje: vec![0; 1 << 22],
            wsk: 0,
            dl: 0,
            oczekiwany: 0,
            mapa_dop: Mapa::nowa(64 * 2, 1000),
            i_dop: 0,
            m1: Mieszacz::nowy(n_we, 256, start),
            m2: Mieszacz::nowy(n_we, 256 * 8, start),
            m3: Mieszacz::nowy(n_we, 16 * 8, start),
            fin: Mieszacz::nowy(3, 256, (1 << 16) / 3),
            we_fin: [0; MAX_WE],
            pr: [32768; 3],
            k1: Korekta::nowa(65536, &tab),
            k2: Korekta::nowa(65536, &tab),
            p_fin: 32768,
            p: 32768,
            tab,
        };
        m.granica_bajtu(&[]);
        m.przewiduj();
        m
    }

    /// Znajduje gniazdo dla skrótu; przy braku miejsca wyrzuca najsłabsze.
    #[inline(always)]
    fn znajdz(&mut self, h: u32) -> usize {
        let suma = ((h >> 16) as u16) | 1;
        let baza = (h.wrapping_mul(0x2545_F491) as usize ^ (h as usize >> 7)) & self.maska;
        let mut slaby = baza;
        let mut ile_slaby = 8;
        for k in 0..4 {
            let i = baza ^ k;
            let g = &self.gn[i];
            if g[0] == suma {
                return i;
            }
            let ile = if g[0] == 0 { 0 } else { 1 + (g[1] & 7) };
            if ile < ile_slaby {
                ile_slaby = ile;
                slaby = i;
            }
        }
        // pozostałe w grupie starzeją się, żeby dało się je kiedyś wymienić
        for k in 0..4 {
            let i = baza ^ k;
            if i != slaby && self.gn[i][1] & 7 > 1 && h & 7 == k as u32 {
                self.gn[i][1] -= 1;
            }
        }
        self.gn[slaby] = [PUSTY; 16];
        self.gn[slaby][0] = suma;
        slaby
    }

    fn granica_bajtu(&mut self, dane: &[u8]) {
        let c8 = self.c8;
        let mut n = 0;
        for &r in self.rzedy {
            let czesc = if r >= 8 { c8 } else { c8 & ((1u64 << (8 * r)) - 1) };
            self.skroty[n] = miesz(miesz((r as u32).wrapping_mul(0x3D4D_51CB), czesc as u32), (czesc >> 32) as u32 ^ 0x5bd1);
            n += 1;
        }
        self.skroty[n] = miesz(miesz(0x7711_0001, self.slowo), c8 as u32 & 0xff);
        n += 1;
        if self.dodatkowe {
            // konteksty rzadkie: dane z polami o stałej szerokości
            self.skroty[n] = miesz(0x1357_0002, (c8 as u32) & 0x00ff_ff00);
            self.skroty[n + 1] = miesz(0x2468_0003, (c8 as u32) & 0xff00_ff00);
        }
        // dopasowanie
        let i = dane.len();
        if self.dl > 0 && self.wsk < i {
            // długość została już sprawdzona bit po bicie
        } else {
            self.dl = 0;
        }
        if i >= 6 {
            let h = ((c8 & 0xffff_ffff_ffff).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 42) as usize;
            if self.dl == 0 {
                let k = self.pozycje[h] as usize;
                if k > 0 {
                    let mut d = 0;
                    while d < 400 && d < k && dane[k - 1 - d] == dane[i - 1 - d] {
                        d += 1;
                    }
                    if d >= 6 {
                        self.dl = d;
                        self.wsk = k;
                    }
                }
            }
            self.pozycje[h] = i as u32;
        }
        self.oczekiwany = if self.dl > 0 { dane[self.wsk] as u32 | 256 } else { 0 };
        self.polbajt();
    }

    #[inline(always)]
    fn polbajt(&mut self) {
        let sol = if self.bitow == 0 { 0 } else { self.c0 as u32 };
        for m in 0..self.modeli {
            let h = miesz(self.skroty[m], sol.wrapping_mul(0x0101_4B5D).wrapping_add(m as u32));
            self.akt[m] = self.znajdz(h);
        }
    }

    #[inline(always)]
    fn wezel(&self) -> usize {
        if self.bitow < 4 {
            self.c0
        } else {
            (self.c0 & ((1 << (self.bitow - 4)) - 1)) | (1 << (self.bitow - 4))
        }
    }

    fn przewiduj(&mut self) {
        let w = self.wezel();
        let mut trafien = 0usize;
        for m in 0..self.modeli {
            let v = self.gn[self.akt[m]][w] as i32;
            let ile = (v & 7) as usize;
            let p16 = (v >> 3) << 3;
            if ile > 0 {
                trafien += 1;
                self.we[2 * m] = (self.tab.st(p16) * PEWNOSC[ile]) >> 4;
                self.we[2 * m + 1] = ((p16 - 32768) * ile as i32) >> 7;
            } else {
                self.we[2 * m] = 0;
                self.we[2 * m + 1] = 0;
            }
        }
        let b = self.modeli * 2;
        let c1 = (self.c8 & 0xff) as usize;
        self.we[b] = self.tab.st(self.rzad0.p(self.c0));
        self.we[b + 1] = self.tab.st(self.rzad1.p(c1 << 8 | self.c0));
        let mut klasa_dl = 0usize;
        if self.dl > 0 && (self.oczekiwany >> (8 - self.bitow)) as usize == self.c0 {
            let bit = (self.oczekiwany >> (7 - self.bitow)) & 1;
            let k = if self.dl < 32 { self.dl } else { (32 + (self.dl - 32) / 12).min(63) };
            self.i_dop = k * 2 + bit as usize;
            let s = self.tab.st(self.mapa_dop.p(self.i_dop));
            self.we[b + 2] = s;
            klasa_dl = match self.dl {
                0..=11 => 1,
                12..=19 => 2,
                20..=31 => 3,
                32..=63 => 4,
                64..=399 => 5,
                _ => 6,
            };
        } else {
            self.dl = 0;
            self.i_dop = usize::MAX;
            self.we[b + 2] = 0;
        }
        self.we[b + 3] = 256;

        let s1 = self.m1.mieszaj(&self.we, self.c0);
        let s2 = self.m2.mieszaj(&self.we, c1 * 8 + self.bitow as usize);
        let s3 = self.m3.mieszaj(&self.we, trafien.min(15) * 8 + klasa_dl);
        self.we_fin[..3].copy_from_slice(&[s1, s2, s3]);
        self.pr = [self.tab.sq(s1), self.tab.sq(s2), self.tab.sq(s3)];
        let s = self.fin.mieszaj(&self.we_fin, self.c0);
        self.p_fin = self.tab.sq(s);
        let c2 = (self.c8 >> 8 & 0xff) as u32;
        let k1 = self.k1.p(s, c1 << 8 | self.c0);
        let k2 = self.k2.p(s, (miesz(c2 << 8 | c1 as u32, self.c0 as u32) >> 16) as usize);
        self.p = ((2 * self.p_fin + k1 + k2) >> 2).clamp(32, 65504);
    }

    /// Uczy model prawdziwego bitu. `dane` to wszystkie pełne bajty przed bieżącym.
    #[inline(always)]
    fn ucz(&mut self, bit: u32) {
        let w = self.wezel();
        for m in 0..self.modeli {
            let v = &mut self.gn[self.akt[m]][w];
            let ile = (*v & 7) as usize;
            let p = (*v >> 3) as i32;
            let cel = if bit == 1 { 8191 } else { 0 };
            let np = p + (((cel - p) * KROKI[ile] + 32768) >> 16);
            let nn = if ile < 7 { ile + 1 } else { 7 };
            *v = ((np as u16) << 3) | nn as u16;
        }
        let c1 = (self.c8 & 0xff) as usize;
        self.rzad0.ucz(self.c0, bit, &self.tab);
        self.rzad1.ucz(c1 << 8 | self.c0, bit, &self.tab);
        if self.i_dop != usize::MAX {
            self.mapa_dop.ucz(self.i_dop, bit, &self.tab);
        }
        let cel = (bit << 16) as i32;
        let blad = |p: i32, tempo: i32| ((cel - p) * tempo) >> 7;
        self.m1.ucz(&self.we, blad(self.pr[0], 6));
        self.m2.ucz(&self.we, blad(self.pr[1], 6));
        self.m3.ucz(&self.we, blad(self.pr[2], 6));
        self.fin.ucz(&self.we_fin, blad(self.p_fin, 2));
        self.k1.ucz(bit);
        self.k2.ucz(bit);
        self.c0 = self.c0 << 1 | bit as usize;
        self.bitow += 1;
    }

    /// Po ósmym bicie: `dane` zawiera już właśnie zakończony bajt.
    fn koniec_bajtu(&mut self, dane: &[u8]) {
        let c = *dane.last().unwrap();
        self.c8 = self.c8 << 8 | c as u64;
        self.slowo = if c.is_ascii_alphanumeric() || c >= 128 {
            miesz(self.slowo.wrapping_add(1), c.to_ascii_lowercase() as u32)
        } else {
            0
        };
        if self.dl > 0 {
            if dane[self.wsk] == c {
                self.dl = (self.dl + 1).min(65535);
                self.wsk += 1;
            } else {
                self.dl = 0;
            }
        }
        self.c0 = 1;
        self.bitow = 0;
        self.granica_bajtu(dane);
    }
}

/// Pakuje dane. `None`, gdy `krok` zwrócił `false`.
pub fn pakuj(dane: &[u8], poziom: u8, krok: Krok) -> Option<Vec<u8>> {
    let mut m = Model::nowy(poziom, dane.len());
    let mut wy = Vec::with_capacity(dane.len() / 3 + 16);
    let (mut a, mut b) = (0u32, u32::MAX);
    for (i, &c) in dane.iter().enumerate() {
        if i % PORCJA == 0 && !krok(i) {
            return None;
        }
        for j in (0..8).rev() {
            let bit = (c >> j & 1) as u32;
            let s = a + (((b - a) as u64 * m.p as u64) >> 16) as u32;
            if bit == 1 {
                b = s
            } else {
                a = s + 1
            }
            while (a ^ b) >> 24 == 0 {
                wy.push((b >> 24) as u8);
                a <<= 8;
                b = b << 8 | 255;
            }
            m.ucz(bit);
            if j == 4 {
                m.polbajt();
            }
            if j == 0 {
                m.koniec_bajtu(&dane[..=i]);
            }
            m.przewiduj();
        }
    }
    wy.extend_from_slice(&a.to_be_bytes());
    Some(wy)
}

/// Rozpakowuje `n` bajtów. `None`, gdy `krok` zwrócił `false`.
/// Uszkodzone wejście daje złe dane, nigdy panikę; poprawność sprawdza skrót bloku.
pub fn rozpakuj(we: &[u8], n: usize, poziom: u8, krok: Krok) -> Option<Vec<u8>> {
    let mut m = Model::nowy(poziom, n);
    let mut wy: Vec<u8> = Vec::with_capacity(n);
    let mut zr = we.iter().copied();
    let (mut a, mut b, mut x) = (0u32, u32::MAX, 0u32);
    for _ in 0..4 {
        x = x << 8 | zr.next().unwrap_or(0) as u32;
    }
    for i in 0..n {
        if i % PORCJA == 0 && !krok(i) {
            return None;
        }
        for j in (0..8).rev() {
            let s = a + (((b - a) as u64 * m.p as u64) >> 16) as u32;
            let bit = (x <= s) as u32;
            if bit == 1 {
                b = s
            } else {
                a = s + 1
            }
            while (a ^ b) >> 24 == 0 {
                a <<= 8;
                b = b << 8 | 255;
                x = x << 8 | zr.next().unwrap_or(0) as u32;
            }
            m.ucz(bit);
            if j == 4 {
                m.polbajt();
            }
            if j == 0 {
                wy.push((m.c0 & 255) as u8);
                m.koniec_bajtu(&wy);
            }
            m.przewiduj();
        }
    }
    Some(wy)
}

#[cfg(test)]
mod testy {
    use super::*;

    fn obieg(d: &[u8], poziom: u8) -> usize {
        let p = pakuj(d, poziom, &mut |_| true).unwrap();
        assert!(rozpakuj(&p, d.len(), poziom, &mut |_| true).unwrap() == d, "poziom {poziom}, {} B", d.len());
        p.len()
    }

    #[test]
    fn obiegi() {
        let mut los = 12345u32;
        let losowe: Vec<u8> = (0..200_000)
            .map(|_| {
                los = los.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (los >> 24) as u8
            })
            .collect();
        let tekst = include_str!("lib.rs").repeat(4);
        for poziom in 10..=12 {
            for d in [&b""[..], b"a", b"abcabcabc", &[0u8; 100_000], &[255u8; 5000], &losowe] {
                obieg(d, poziom);
            }
            let n = obieg(tekst.as_bytes(), poziom);
            println!("poziom {poziom}: kod zrodlowy x4 {} -> {n}", tekst.len());
            assert!(n * 10 < tekst.len());
        }
    }

    #[test]
    fn uszkodzone_nie_panikuje() {
        let d = include_bytes!("lib.rs");
        let mut p = pakuj(d, 10, &mut |_| true).unwrap();
        for i in (0..p.len()).step_by(97) {
            p[i] ^= 0x55;
        }
        assert_eq!(rozpakuj(&p, d.len(), 10, &mut |_| true).unwrap().len(), d.len());
        assert_eq!(rozpakuj(&[], 1000, 10, &mut |_| true).unwrap().len(), 1000);
    }
}
