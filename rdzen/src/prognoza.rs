//! Prognoza rozmiaru i czasu: próbki z wybranych plików przechodzą przez każdy poziom.
use crate::silniki::{self, klasa, Klasa, Ustawienia};
use crate::{blad, pakuj, wnetrze, Praca, Wynik, ANULOWANO};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{atomic::AtomicUsize, atomic::Ordering::SeqCst, Mutex};
use std::time::Instant;

const PROBKA: usize = 1 << 20;
const KAWALEK: usize = 256 << 10;

#[derive(Serialize, Clone, Debug, Default)]
pub struct Poziom {
    pub poziom: u8,
    pub rozmiar_min: u64,
    pub rozmiar_max: u64,
    pub czas_min: f64,
    pub czas_max: f64,
    pub odczyt_min: f64,
    pub odczyt_max: f64,
    pub ram: u64,
    pub ram_odczyt: u64,
}
#[derive(Serialize, Clone, Debug, Default)]
pub struct Prognoza {
    pub bajty: u64,
    pub plikow: u64,
    pub poziomy: Vec<Poziom>,
}

/// Poprawki z wcześniejszych zadań na tym komputerze: rzeczywistość / prognoza.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Korekta {
    pub czas: Vec<f64>,
    pub rozmiar: Vec<f64>,
    pub prob: Vec<u32>,
}
impl Default for Korekta {
    fn default() -> Self {
        Korekta { czas: vec![1.0; 13], rozmiar: vec![1.0; 13], prob: vec![0; 13] }
    }
}
impl Korekta {
    pub fn poprawna(&self) -> bool {
        let ok = |v: &Vec<f64>| v.len() == 13 && v.iter().all(|x| x.is_finite() && (0.05..=20.0).contains(x));
        ok(&self.czas) && ok(&self.rozmiar) && self.prob.len() == 13
    }
    /// `czas`, `rozmiar`: iloraz wyniku do środka prognozy, w której ta korekta była już uwzględniona.
    pub fn ucz(&mut self, poziom: u8, czas: f64, rozmiar: f64) {
        let p = poziom.min(12) as usize;
        let waga = 1.0 / (self.prob[p] as f64 + 2.0).min(5.0);
        for (v, x) in [(&mut self.czas[p], czas), (&mut self.rozmiar[p], rozmiar)] {
            if x.is_finite() && x > 0.0 {
                *v = (*v * x.clamp(0.2, 5.0).powf(waga)).clamp(0.05, 20.0);
            }
        }
        self.prob[p] += 1;
    }
}

pub struct Opcje {
    pub naprawa: u8,
    pub warstwy: Vec<szyfry::Warstwa>,
    pub wnetrze: bool,
    pub test_po: bool,
    pub slownik_mb: usize,
}

#[derive(Default)]
struct Grupa {
    bajty: u64,
    probka: Vec<u8>,
    /// ile razy strumień po rozbiorze jest większy od pliku
    rozrost: f64,
}

fn probki(pliki: &[pakuj::Wejscie], wn: bool) -> BTreeMap<Klasa, Grupa> {
    let mut g: BTreeMap<Klasa, (u64, Vec<&pakuj::Wejscie>)> = BTreeMap::new();
    for p in pliki.iter().filter(|p| p.rozm > 0) {
        let e = g.entry(klasa(&p.nazwa)).or_default();
        e.0 += p.rozm;
        e.1.push(p);
    }
    g.into_iter()
        .map(|(k, (bajty, pl))| {
            let mut gr = Grupa { bajty, rozrost: 1.0, ..Default::default() };
            let n = (PROBKA / KAWALEK) as u64;
            let (mut przed, mut po) = (0u64, 0u64);
            // miejsca rozłożone równo po wszystkich bajtach grupy
            let mut cele = (0..n).map(|i| (bajty * (2 * i + 1) / (2 * n)).min(bajty - 1)).peekable();
            let mut poz = 0u64;
            for p in pl {
                let mut byl = false;
                while let Some(&c) = cele.peek().filter(|c| **c < poz + p.rozm) {
                    cele.next();
                    let ile = KAWALEK as u64;
                    if wn && p.rozm <= 8 << 20 {
                        if std::mem::replace(&mut byl, true) {
                            continue;
                        }
                        let Ok(d) = std::fs::read(&p.sciezka) else { continue };
                        przed += d.len() as u64;
                        let s = wnetrze::rozbierz(&d).map(|x| x.0).unwrap_or(d);
                        po += s.len() as u64;
                        gr.probka.extend_from_slice(&s[..s.len().min(4 * KAWALEK).min(2 * PROBKA - gr.probka.len().min(2 * PROBKA))]);
                    } else if let Ok(mut f) = std::fs::File::open(&p.sciezka) {
                        let od = (c - poz).min(p.rozm.saturating_sub(ile));
                        let _ = f.seek(SeekFrom::Start(od)).and_then(|_| f.take(ile).read_to_end(&mut gr.probka));
                    }
                }
                poz += p.rozm;
            }
            if przed > 0 {
                gr.rozrost = po as f64 / przed as f64;
            }
            (k, gr)
        })
        .collect()
}

pub fn licz(wejscie: &[PathBuf], op: &Opcje, kor: &Korekta, pr: &Praca) -> Wynik<Prognoza> {
    pr.postep.etap("Prognoza", 0);
    let (pliki, _) = pakuj::zbierz(wejscie, &[])?;
    let bajty: u64 = pliki.iter().map(|p| p.rozm).sum();
    let plikow = pliki.iter().filter(|p| !p.folder).count() as u64;
    if plikow == 0 {
        return blad("nie ma czego pakować");
    }
    let gr = probki(&pliki, op.wnetrze);
    let razem_str: f64 = gr.values().map(|g| g.bajty as f64 * g.rozrost).sum();
    let watki = pr.reg.watki();

    // szybkość szyfru na jednym wątku (B/s)
    let szyfr = if op.warstwy.is_empty() {
        f64::INFINITY
    } else {
        let mut d = szyfry::Dostep::default();
        d.haslo = "pomiar".into();
        let kdf = szyfry::Kdf::Argon2id { mib: 8, przebiegi: 1, watki: 1 };
        let (_, k) = szyfry::Krypto::nowe(op.warstwy.clone(), &[szyfry::NowyZamek::Haslo { kdf, dostep: &d }])?;
        let b = vec![7u8; 4 << 20];
        let t = Instant::now();
        k.szyfruj(0, b)?;
        (4 << 20) as f64 / t.elapsed().as_secs_f64().max(1e-6)
    };

    // (poziom, klasa) -> (stosunek, s/B pakowania, s/B odczytu); wolne poziomy zaczynają pierwsze
    let zad: Vec<(u8, Klasa)> = (0..=12u8).rev().flat_map(|p| gr.keys().map(move |k| (p, *k))).collect();
    let nast = AtomicUsize::new(0);
    let wyn: Mutex<BTreeMap<(u8, Klasa), (f64, f64, f64)>> = Mutex::new(BTreeMap::new());
    let _ram = pr.reg.rezerwuj(700 << 20, &pr.st).ok_or(ANULOWANO)?;
    std::thread::scope(|s| {
        for _ in 0..watki {
            s.spawn(|| loop {
                let Some(&(p, k)) = zad.get(nast.fetch_add(1, SeqCst)) else { break };
                let mut d = gr[&k].probka.clone();
                if p >= 10 {
                    d.truncate(PROBKA);
                }
                let n = d.len();
                if n == 0 {
                    continue;
                }
                let u = silniki::ustawienia(p, n.div_ceil(1 << 20));
                let mut dalej = |_| pr.reg.bramka(&pr.st);
                let t = Instant::now();
                let Ok((si, fi, w)) = silniki::pakuj(d, &u, k, &mut dalej) else { continue };
                let tp = t.elapsed().as_secs_f64();
                let (m, t) = (w.len(), Instant::now());
                if silniki::rozpakuj(w, si, p, fi, n, &mut dalej).is_err() {
                    continue;
                }
                let to = t.elapsed().as_secs_f64();
                wyn.lock().unwrap().insert((p, k), (m as f64 / n as f64, tp / n as f64, to / n as f64));
            });
        }
    });
    pr.dalej()?;
    let wyn = wyn.into_inner().unwrap();
    let budzet = pr.reg.stan().ram_budzet;
    let poziomy = (0..=12u8)
        .map(|p| {
            let u: Ustawienia = pakuj::dobierz(p, op.slownik_mb, razem_str as u64, watki);
            let blokow = (razem_str / u.blok as f64).ceil().max(1.0);
            let rownolegle = |ram: u64| (1.0 + (budzet.saturating_sub(ram) / ram.max(1)) as f64).min(watki as f64).min(blokow).max(1.0);
            let blok = (u.blok as u64).min(razem_str as u64);
            let (wp, wo) = (rownolegle(u.ram + 2 * blok), rownolegle(u.ram_odczyt + 2 * blok));
            let (mut roz, mut tp, mut to) = (0.0, 0.0, 0.0);
            for (k, g) in &gr {
                let (r, a, b) = wyn.get(&(p, *k)).copied().unwrap_or((1.0, 1e-9, 1e-9));
                let n = g.bajty as f64 * g.rozrost;
                // rozbiór wnętrza kosztuje ok. 60 ns/B w każdą stronę
                let rozb = if g.rozrost > 1.05 && p > 0 { g.bajty as f64 * 60e-9 } else { 0.0 };
                roz += if p == 0 { g.bajty as f64 } else { n * r };
                tp += n * a + rozb * 2.0;
                to += n * b + rozb;
            }
            let (roz, k) = (roz * kor.rozmiar[p as usize], kor.czas[p as usize]);
            let dysk = bajty as f64 / 1.5e9 + roz / 1.0e9 + plikow as f64 * 60e-6;
            let mut odczyt = to / wo + roz / szyfr / wo + dysk;
            let napr = if op.naprawa > 0 { roz / 1.2e9 + 0.02 } else { 0.0 };
            let mut czas = tp / wp + roz / szyfr / wp + dysk + napr + if op.test_po { odczyt } else { 0.0 };
            czas = czas * k + 0.05;
            odczyt = odczyt * k.sqrt() + 0.03;
            let caly = roz * (1.0 + op.naprawa as f64 / 100.0 + if op.naprawa > 0 { 0.004 } else { 0.0 }) + 2048.0 + plikow as f64 * 60.0;
            // im więcej wcześniejszych pomiarów, tym węższy przedział
            let sz = 1.0 + 0.45 / (1.0 + kor.prob[p as usize].min(8) as f64 * 0.12);
            let dol = if p == 0 { 1.0 } else { 0.80 };
            Poziom {
                poziom: p,
                rozmiar_min: (caly * dol) as u64,
                rozmiar_max: (caly * if p == 0 { 1.01 } else { 1.06 }) as u64,
                czas_min: czas / sz,
                czas_max: czas * sz + 0.3,
                odczyt_min: odczyt / sz,
                odczyt_max: odczyt * sz + 0.3,
                ram: (u.ram + 2 * blok) * wp as u64,
                ram_odczyt: u.ram_odczyt + 2 * blok,
            }
        })
        .collect();
    Ok(Prognoza { bajty, plikow, poziomy })
}
