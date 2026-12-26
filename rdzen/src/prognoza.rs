//! Prognoza rozmiaru i czasu: próbki z wybranych plików przechodzą przez każdy poziom.
use crate::format::Kawalek;
use crate::dysk::Szybkosc;
use crate::silniki::{self, klasa, Klasa};
use crate::{blad, pakuj, wnetrze, Praca, Wynik};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{atomic::AtomicUsize, atomic::Ordering::SeqCst, Mutex};
use std::time::Instant;

const MB: usize = 1 << 20;
/// Tyle danych czyta prognoza: mniejsze zbiory w całości, z większych równo rozłożone okna.
const KOTWICA: u64 = 48 << 20;
const OKNO: u64 = 2 << 20;
/// Mniejszy plik czytamy w całości: ucięty dokument nie dałby się rozebrać i udawałby nieściśliwy.
const CALY: u64 = 4 << 20;
/// Tyle najwyżej rozwija z Deflate razem ze wszystkich plików. Zwykłe dane (do ok. 10 razy) mieszczą się z zapasem.
const ROZWINIETE: u64 = 512 << 20;
/// Tyle wolno rozwinąć łącznie, razem ze strumieniami, które na nic się nie przydały.
const PRACA: u64 = 1 << 30;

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
    /// środek przedziału czasu, do nauki poprawek; None, gdy o czasie decyduje dysk albo nie wiadomo jaki on jest
    #[serde(skip)]
    pub srodek: Option<f64>,
}
#[derive(Serialize, Clone, Debug, Default)]
pub struct Prognoza {
    pub bajty: u64,
    pub plikow: u64,
    pub poziomy: Vec<Poziom>,
}

/// Numer rachunku: poprawki nauczone na innym modelu prognozy nie pasują do tego.
/// 3: poprawki modelu 2 mieszały wolny dysk i pauzy z szybkością procesora.
const MODEL: u8 = 3;

/// Poprawki czasu z wcześniejszych zadań na tym komputerze: rzeczywistość / prognoza.
/// Rozmiaru nie uczymy: jego błąd zależy od danych, a nie od komputera (na zbiorach próbnych psuło to trafność).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Korekta {
    #[serde(default)]
    model: u8,
    pub czas: Vec<f64>,
    pub prob: Vec<u32>,
}
impl Default for Korekta {
    fn default() -> Self {
        Korekta { model: MODEL, czas: vec![1.0; 13], prob: vec![0; 13] }
    }
}
impl Korekta {
    pub fn poprawna(&self) -> bool {
        self.model == MODEL && self.prob.len() == 13 && self.czas.len() == 13 && self.czas.iter().all(|x| x.is_finite() && (0.05..=20.0).contains(x))
    }
    /// `czas`: iloraz wyniku do środka prognozy, w której ta korekta była już uwzględniona.
    pub fn ucz(&mut self, poziom: u8, czas: f64) {
        let p = poziom.min(12) as usize;
        let waga = 1.0 / (self.prob[p] as f64 + 2.0).min(5.0);
        if czas.is_finite() && czas > 0.0 {
            self.czas[p] = (self.czas[p] * czas.clamp(0.2, 5.0).powf(waga)).clamp(0.05, 20.0);
        }
        self.prob[p] += 1;
    }
}

pub struct Opcje {
    pub naprawa: u8,
    pub warstwy: Vec<szyfry::Warstwa>,
    /// zamiana hasła na klucz przy otwieraniu archiwum
    pub kdf: Option<szyfry::Kdf>,
    pub wnetrze: bool,
    pub test_po: bool,
    pub slownik_mb: usize,
    /// poziom 1 liczony w trybie ekstremalnie szybkim
    pub turbo: bool,
}

/// Wynik jednego poziomu na próbce (czasy: sekundy procesora na bajt, bez współbieżności).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
pub struct Probka {
    pub n: usize,
    pub stosunek: f64,
    pub pak: f64,
    pub odczyt: f64,
    /// stosunek wzorca (poziom 3) na tej samej próbce; 0 = próbka to całe dane
    pub wzorzec: f64,
    /// poziom 5 na tej samej próbce: stosunek, pakowanie, odczyt (0 = nie mierzono)
    pub p5: (f64, f64, f64),
}
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Rodzaj {
    /// długość strumienia (po rozbiorze i bez powtórzeń) na bajt pliku
    pub rozrost: f64,
    /// rozbiór i składanie wnętrza: sekundy na bajt pliku
    pub rozbior: f64,
    pub skladanie: f64,
    pub n: usize,
    /// rozmiar bloku -> stosunek wzorca (poziom 3) na wszystkich przeczytanych danych
    pub wzorce: BTreeMap<usize, f64>,
    pub poziomy: Vec<Probka>,
}
/// Wszystko, co zmierzono; reszta prognozy to rachunek.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Pomiary {
    pub rodzaje: BTreeMap<u8, Rodzaj>,
    /// otwarcie i odczyt jednego pliku: sekundy wątku, gdy pracują wszystkie
    pub otwarcie: f64,
    pub szyfr: f64,
    pub kdf: f64,
    pub sekundy: f64,
    /// pliki przeczytane w całości: (numer, strumień, sekundy rozbioru, sekundy składania)
    pub koszty: Vec<(usize, u64, f64, f64)>,
    /// względny błąd stosunku z rozrzutu między oknami; 0, gdy przeczytano wszystko
    pub blad_okien: f64,
    /// poziom 5 na prawdziwych blokach: (rodzaj, początek, długość, stosunek, pakowanie, odczyt)
    pub bloki5: Vec<(u8, usize, usize, f64, f64, f64)>,
    /// stosunek wzorca (poziom 3) na tych samych blokach
    #[serde(default)]
    pub wzorce5: Vec<f64>,
    /// długość strumienia zebranego przez prognozę
    pub strumien: usize,
}

/// Cykle procesora bieżącego wątku: postoje w `bramka` i wywłaszczenia się nie liczą.
fn cykle() -> u64 {
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn QueryThreadCycleTime(w: isize, c: *mut u64) -> i32;
    }
    let mut c = 0;
    // SAFETY: uchwyt bieżącego wątku jest zawsze ważny, wskaźnik na lokalną zmienną
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
    c
}

/// Cykle na sekundę. Najlepsza z krótkich prób: na zajętym komputerze pozostałe przerywa inny program.
fn cykle_na_sekunde() -> f64 {
    (0..20).map(|_| {
        let (t, c) = (Instant::now(), cykle());
        while t.elapsed().as_micros() < 300 {
            std::hint::spin_loop();
        }
        (cykle() - c) as f64 / t.elapsed().as_secs_f64()
    }).fold(1.0, f64::max)
}

/// Pamięć na jeden wątek prognozy: blok 16 MB poziomu 5 albo pełna próbka na poziomie 3.
const NA_WATEK: u64 = 142 << 20;
/// Przybliżony koszt bajtu na poziomie: pakowanie i odczyt. Służy tylko paskowi postępu.
const KOSZT: [(u64, u64); 13] = [(0, 0), (3, 1), (3, 1), (5, 1), (150, 1), (45, 5), (110, 5), (200, 5), (200, 5), (400, 5), (130, 130), (240, 240), (460, 460)];

/// Postęp jednego pomiaru: kolejne przebiegi (bajty, koszt bajtu).
struct Miara<'a> {
    pr: &'a Praca,
    fazy: std::collections::VecDeque<(u64, u64)>,
}
impl Miara<'_> {
    fn krok(&mut self, mut n: u64) -> bool {
        while let Some(f) = self.fazy.front_mut().filter(|_| n > 0) {
            let ile = n.min(f.0);
            self.pr.postep.dodaj(ile * f.1);
            (f.0, n) = (f.0 - ile, n - ile);
            if f.0 == 0 {
                self.fazy.pop_front();
            }
        }
        self.pr.reg.bramka(&self.pr.st)
    }
    fn koniec(self) {
        self.pr.postep.dodaj(self.fazy.iter().map(|f| f.0 * f.1).sum());
    }
}

struct Czesc {
    nr: usize,
    okno: usize,
    caly: bool,
    klasa: Klasa,
    przed: u64,
    strumien: Vec<u8>,
    rozbior: u64,
    skladanie: u64,
}

/// Czyta całość albo okna rozłożone równo po wszystkich bajtach, w kolejności pakowania.
fn czytaj(pliki: &[pakuj::Wejscie], razem: u64, wn: bool, watki: usize, pr: &Praca) -> Vec<Czesc> {
    let okien = KOTWICA / OKNO;
    let mut co: Vec<(usize, u64, u64, usize)> = vec![];
    let mut poz = 0u64;
    for (nr, p) in pliki.iter().enumerate().filter(|p| p.1.rozm > 0) {
        if razem <= KOTWICA {
            co.push((nr, 0, p.rozm, 0));
        } else {
            let (od, kon) = (poz, poz + p.rozm);
            let pierwsze = (od * okien / razem).saturating_sub(1);
            for i in pierwsze..okien {
                let start = (razem - OKNO) / (okien - 1) * i;
                let (a, b) = (od.max(start), kon.min(start + OKNO));
                if start >= kon {
                    break;
                }
                if a < b {
                    // plik do rozbioru trzeba czytać od początku
                    let od_poczatku = wn && p.rozm <= wnetrze::MAX_PLIK as u64;
                    let a = if od_poczatku { od } else { a };
                    let ile = if p.rozm <= CALY { p.rozm } else { b - a.min(b) }.min(2 * CALY);
                    co.push((nr, a - od, ile, i as usize));
                    // z dużego pliku potrzebne są też następne okna, nawet gdy pierwsze trafiło w jego początek
                    if od_poczatku || p.rozm <= CALY {
                        break;
                    }
                }
            }
        }
        poz += p.rozm;
    }
    pr.postep.etap("Czytam próbki", co.iter().map(|c| c.2).sum());
    let pula = wnetrze::Pula::nowa(ROZWINIETE, PRACA);
    let nast = AtomicUsize::new(0);
    let wy: Vec<Mutex<Option<Czesc>>> = co.iter().map(|_| Mutex::new(None)).collect();
    let stop = || pr.st.anulowane();
    std::thread::scope(|s| {
        for _ in 0..watki.min(co.len()) {
            s.spawn(|| { regulator::watek_pilny(); loop {
                let k = nast.fetch_add(1, SeqCst);
                let Some(&(nr, od, ile, okno)) = co.get(k) else { break };
                if !pr.reg.bramka(&pr.st) {
                    break;
                }
                let mut d = vec![];
                let Ok(mut f) = std::fs::File::open(&pliki[nr].sciezka) else { continue };
                if f.seek(SeekFrom::Start(od)).and_then(|_| f.take(ile).read_to_end(&mut d)).is_err() {
                    continue;
                }
                let mut c = Czesc { nr, okno, caly: od == 0 && d.len() as u64 == pliki[nr].rozm, klasa: klasa(&pliki[nr].nazwa), przed: d.len() as u64, strumien: vec![], rozbior: 0, skladanie: 0 };
                if wn && od == 0 {
                    let limit = wnetrze::Limit::nowy(&pula, cykle, &stop);
                    let t = cykle();
                    let w: Option<(Vec<u8>, Vec<Kawalek>)> = wnetrze::rozbierz_z(&d, Some(&limit));
                    let t2 = cykle();
                    c.rozbior = (t2 - t).saturating_sub(limit.liczenie.get());
                    if let Some((s, przepis)) = w {
                        let _ = wnetrze::zloz(&s, &przepis, d.len());
                        c.skladanie = cykle() - t2;
                        d = s;
                    }
                }
                c.strumien = d;
                *wy[k].lock().unwrap() = Some(c);
                pr.postep.dodaj(ile);
            } });
        }
    });
    wy.into_iter().filter_map(|x| x.into_inner().unwrap()).collect()
}

/// Podział na bloki jak w `pakuj::Skladacz`: (rodzaj, bajty, zakończone pliki).
fn podziel(odcinki: impl Iterator<Item = (Klasa, f64)>, blok: f64) -> Vec<(Klasa, f64, u32)> {
    let mut wy = vec![];
    let (mut klasa, mut dl, mut plikow) = (Klasa::Tekst, 0.0, 0);
    for (k, mut n) in odcinki {
        let rozne = (k == Klasa::Exe) != (klasa == Klasa::Exe) || k == Klasa::Niescisliwe || klasa == Klasa::Niescisliwe;
        if dl > 0.0 && k != klasa && (rozne || dl > blok / 4.0) {
            wy.push((klasa, std::mem::take(&mut dl), std::mem::take(&mut plikow)));
        }
        if dl == 0.0 {
            klasa = k;
        }
        while dl + n > blok {
            wy.push((klasa, blok, std::mem::take(&mut plikow)));
            n -= blok - dl;
            (dl, klasa) = (0.0, k);
        }
        dl += n;
        plikow += 1;
    }
    if dl > 0.0 || plikow > 0 {
        wy.push((klasa, dl, plikow));
    }
    wy
}

/// `ile` bajtów w najwyżej czterech ciągłych kawałkach z całego `d`.
fn wytnij(d: &[u8], ile: usize) -> Vec<u8> {
    if d.len() <= ile + ile / 2 {
        return d.to_vec();
    }
    let k = (ile / (256 << 10)).clamp(1, 4);
    let dl = ile / k;
    (0..k).flat_map(|i| { let od = (d.len() - dl) * (2 * i + 1) / (2 * k); &d[od..od + dl] }).copied().collect()
}

enum Praca1 {
    /// poziom na próbce, z wzorcem
    Poziom(u8, Klasa),
    /// szybki poziom na bloku wszystkich danych: (numer pomiaru, poziom, rodzaj, od, do)
    Blok(usize, u8, Klasa, usize, usize),
    Okno(usize),
    /// poziom 5 na całym bloku: rodzaj, od, do
    Piec(Klasa, usize, usize),
    Szyfr,
    Kdf,
}

/// Poziom 5: (stosunek, sekundy pakowania na bajt, sekundy odczytu na bajt).
fn zmierz5(d: Vec<u8>, k: Klasa, takt: f64, krok: silniki::Krok) -> Wynik<(f64, f64, f64)> {
    let n = d.len();
    let c = cykle();
    let (si, fi, w) = silniki::pakuj(d, &silniki::ustawienia(5, n.div_ceil(MB)), k, krok)?;
    let (m, c2) = (w.len(), cykle());
    silniki::rozpakuj(w, si, 5, fi, n, krok)?;
    let na_b = |c: u64| c as f64 / takt / n as f64;
    Ok((m as f64 / n as f64, na_b(c2 - c), na_b(cykle() - c2)))
}

fn zmierz(czesci: Vec<Czesc>, op: &Opcje, bloki: &[usize], watki: usize, pr: &Praca) -> Wynik<Pomiary> {
    let t0 = Instant::now();
    let mut dane: Vec<u8> = vec![];
    let mut odcinki: Vec<(Klasa, f64)> = vec![];
    let mut znane: HashSet<[u8; 32]> = HashSet::new();
    let mut sumy: BTreeMap<Klasa, (u64, u64, u64, u64)> = BTreeMap::new();
    let mut koszty = vec![];
    let mut okna: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for c in czesci {
        if c.caly {
            koszty.push((c.nr, c.strumien.len() as u64, c.rozbior as f64, c.skladanie as f64));
        }
        let (mut poz, przed) = (0, dane.len());
        for (n, s) in pakuj::fragmenty(&c.strumien, !op.turbo) {
            if s.is_none_or(|s| znane.insert(s)) {
                dane.extend_from_slice(&c.strumien[poz..poz + n]);
            }
            poz += n;
        }
        let nowe = (dane.len() - przed) as u64;
        okna.entry(c.okno).or_default().push((przed, dane.len()));
        odcinki.push((c.klasa, nowe as f64));
        let s = sumy.entry(c.klasa).or_default();
        *s = (s.0 + c.przed, s.1 + c.rozbior, s.2 + c.skladanie, s.3 + nowe);
    }
    let takt = cykle_na_sekunde();
    if dane.is_empty() {
        return blad("nie mogę odczytać plików");
    }
    let zakresy = |blok: usize| -> Vec<(Klasa, usize, usize)> {
        let mut od = 0;
        podziel(odcinki.iter().copied(), blok as f64).into_iter().map(|(k, n, _)| { od += n as usize; (k, od - n as usize, od) }).filter(|x| x.2 > x.1).collect()
    };
    let u3 = |n: usize| silniki::ustawienia(3, n.div_ceil(MB));
    let wzor = |d: Vec<u8>, k: Klasa, krok: silniki::Krok| silniki::pakuj(d, &u3(MB), k, krok).map_or(0, |w| w.2.len());

    // próbki wyższych poziomów: z bloków tego poziomu, dzielone między rodzaje danych
    let mut probki: BTreeMap<(u8, Klasa), Vec<u8>> = BTreeMap::new();
    let mut ile_rodzaju: BTreeMap<(u8, Klasa), usize> = BTreeMap::new();
    for p in 4..13u8 {
        let mut rodz: BTreeMap<Klasa, Vec<(usize, usize)>> = BTreeMap::new();
        for (k, a, b) in zakresy(bloki[p as usize]) {
            rodz.entry(k).or_default().push((a, b));
        }
        for (k, z) in rodz {
            let n: usize = z.iter().map(|x| x.1 - x.0).sum();
            let ile = ([3, 2, 2, 2, 2, 2, 1, 1, 1][p as usize - 4] * MB) as f64 * n as f64 / dane.len() as f64;
            let cale: Vec<u8> = if z.len() == 1 { vec![] } else { z.iter().flat_map(|x| &dane[x.0..x.1]).copied().collect() };
            let zr = if z.len() == 1 { &dane[z[0].0..z[0].1] } else { &cale[..] };
            probki.insert((p, k), wytnij(zr, ile as usize + (128 << 10)));
            ile_rodzaju.insert((p, k), n);
        }
    }
    // najwyżej cztery pełne bloki poziomu 5, równo rozłożone; najdłuższe zadania, więc idą pierwsze
    let b5 = zakresy(bloki[5]);
    let ile5 = b5.len().min(4);
    let mut zad: Vec<Praca1> = (0..ile5).map(|i| b5[(2 * i + 1) * b5.len() / (2 * ile5)]).map(|(k, a, b)| Praca1::Piec(k, a, b)).collect();
    for p in [12u8, 11, 9, 8, 10, 7, 6, 5, 4] {
        zad.extend(probki.keys().filter(|x| x.0 == p).map(|x| Praca1::Poziom(p, x.1)));
    }
    if op.kdf.is_some() {
        zad.insert(ile5 + 1, Praca1::Kdf);
    }
    // numery 0-2: poziomy 1-3 naprawdę; dalej poziom 3 przy innych rozmiarach bloku
    let mut wzorce: Vec<usize> = bloki[4..].iter().map(|b| (*b).min(dane.len())).collect();
    wzorce.sort();
    wzorce.dedup();
    let b3 = bloki[3].min(dane.len());
    let zestawy: Vec<(u8, usize)> = (1..4u8).map(|p| (p, bloki[p as usize])).chain(wzorce.iter().filter(|b| **b != b3).map(|b| (3, *b))).collect();
    let mut cz: Vec<Praca1> = zestawy.iter().enumerate().flat_map(|(nr, (p, b))| zakresy(*b).into_iter().map(move |(k, a, b)| Praca1::Blok(nr, *p, k, a, b))).collect();
    cz.sort_by_key(|z| if let Praca1::Blok(_, p, _, a, b) = z { std::cmp::Reverse((b - a) * *p as usize) } else { std::cmp::Reverse(0) });
    zad.extend(cz);
    if okna.len() > 1 {
        zad.extend(okna.keys().map(|o| Praca1::Okno(*o)));
    }
    if !op.warstwy.is_empty() {
        zad.push(Praca1::Szyfr);
    }

    let mut w = Pomiary { strumien: dane.len(), koszty: koszty.into_iter().map(|(nr, s, r, z)| (nr, s, r / takt, z / takt)).collect(), ..Default::default() };
    for (k, s) in &sumy {
        let przed = s.0.max(1) as f64;
        w.rodzaje.insert(*k as u8, Rodzaj { rozrost: s.3 as f64 / przed, rozbior: s.1 as f64 / takt / przed, skladanie: s.2 as f64 / takt / przed, n: s.3 as usize, poziomy: vec![Probka { stosunek: 1.0, ..Default::default() }; 13], ..Default::default() });
    }
    // (numer zestawu, rodzaj) -> bajty przed, po, cykle pakowania i odczytu
    let sumy_blokow: Mutex<BTreeMap<(usize, Klasa), [u64; 4]>> = Mutex::default();
    let wyn = Mutex::new(w);
    let stosunki: Mutex<Vec<(f64, f64)>> = Mutex::default();
    let maly = |p: u8, k: Klasa| probki[&(p, k)].len() != ile_rodzaju[&(p, k)];
    let fazy = |z: &Praca1| -> std::collections::VecDeque<(u64, u64)> {
        let para = |n: usize, p: u8| [(n as u64, KOSZT[p as usize].0), (n as u64, KOSZT[p as usize].1)];
        match z {
            Praca1::Szyfr | Praca1::Kdf => Default::default(),
            Praca1::Okno(o) => [para(okna[o].iter().map(|z| z.1 - z.0).sum(), 1)[0]].into(),
            Praca1::Piec(_, a, b) => [para(b - a, 5)[0], para(b - a, 5)[1], para(b - a, 3)[0]].into(),
            Praca1::Blok(nr, p, _, a, b) => para(b - a, *p)[..if *nr < 3 { 2 } else { 1 }].iter().copied().collect(),
            Praca1::Poziom(p, k) => {
                let (n, m) = (probki[&(*p, *k)].len(), maly(*p, *k));
                para(n, 3)[..m as usize].iter().chain(&para(n, 5)[..if m && *p > 5 { 2 } else { 0 }]).chain(&para(n, *p)).copied().collect()
            }
        }
    };
    pr.postep.etap("Sprawdzam poziomy", zad.iter().flat_map(&fazy).map(|f| f.0 * f.1).sum::<u64>().max(1));
    let licz = |z: &Praca1| -> Wynik<()> {
        let mut miara = Miara { pr, fazy: fazy(z) };
        let mut krok = |n: u64| miara.krok(n);
        match z {
            Praca1::Szyfr => {
                let mut d = szyfry::Dostep::default();
                d.haslo = "proba".into();
                let kdf = szyfry::Kdf::Argon2id { mib: 8, przebiegi: 1, watki: 1 };
                let (_, k) = szyfry::Krypto::nowe(op.warstwy.clone(), &[szyfry::NowyZamek::Haslo { kdf, dostep: &d }])?;
                let c = cykle();
                k.szyfruj(0, vec![7u8; MB])?;
                wyn.lock().unwrap().szyfr = (cykle() - c) as f64 / takt / MB as f64;
            }
            Praca1::Piec(k, a, b) => {
                let (s, p, o) = zmierz5(dane[*a..*b].to_vec(), *k, takt, &mut krok)?;
                let wz = wzor(dane[*a..*b].to_vec(), *k, &mut krok) as f64 / (b - a) as f64;
                let mut w = wyn.lock().unwrap();
                w.bloki5.push((*k as u8, *a, b - a, s, p, o));
                w.wzorce5.push(wz);
            }
            Praca1::Okno(o) => {
                let d: Vec<u8> = okna[o].iter().flat_map(|z| &dane[z.0..z.1]).copied().collect();
                let n = d.len();
                let u = silniki::ustawienia(1, n.div_ceil(MB));
                let m = silniki::pakuj(d, &u, Klasa::Inne, &mut krok)?.2.len();
                stosunki.lock().unwrap().push((n as f64, m as f64));
            }
            Praca1::Kdf => {
                let mut d = szyfry::Dostep::default();
                d.haslo = "proba".into();
                let t = Instant::now();
                szyfry::Krypto::nowe(op.warstwy.clone(), &[szyfry::NowyZamek::Haslo { kdf: op.kdf.ok_or("")?, dostep: &d }])?;
                wyn.lock().unwrap().kdf = t.elapsed().as_secs_f64();
            }
            Praca1::Poziom(p, k) => {
                let d = probki[&(*p, *k)].clone();
                let n = d.len();
                let wzorzec = if maly(*p, *k) { wzor(d.clone(), *k, &mut krok) as f64 / n as f64 } else { 0.0 };
                let p5 = if *p > 5 && wzorzec > 0.0 { zmierz5(d.clone(), *k, takt, &mut krok)? } else { (0.0, 0.0, 0.0) };
                let u = silniki::ustawienia(*p, n.div_ceil(MB));
                let c = cykle();
                let (si, fi, w) = silniki::pakuj(d, &u, *k, &mut krok)?;
                let c2 = cykle();
                let m = w.len();
                silniki::rozpakuj(w, si, *p, fi, n, &mut krok)?;
                let c3 = cykle();
                let na_b = |c: u64| c as f64 / takt / n as f64;
                if let Some(r) = wyn.lock().unwrap().rodzaje.get_mut(&(*k as u8)) {
                    r.poziomy[*p as usize] = Probka { n, stosunek: m as f64 / n as f64, pak: na_b(c2 - c), odczyt: na_b(c3 - c2), wzorzec, p5 };
                }
            }
            Praca1::Blok(nr, p, k, a, b) => {
                let d = dane[*a..*b].to_vec();
                let n = d.len();
                let c = cykle();
                let (m, c2, c3) = if *nr < 3 {
                    let (si, fi, w) = silniki::pakuj(d, &silniki::ustawienia(*p, n.div_ceil(MB)).turbo(op.turbo), *k, &mut krok)?;
                    let (m, c2) = (w.len(), cykle());
                    silniki::rozpakuj(w, si, *p, fi, n, &mut krok)?;
                    (m, c2, cykle())
                } else {
                    (wzor(d, *k, &mut krok), c, c)
                };
                let mut s = sumy_blokow.lock().unwrap();
                let s = s.entry((*nr, *k)).or_default();
                for (x, y) in s.iter_mut().zip([n as u64, m as u64, c2 - c, c3 - c2]) {
                    *x += y;
                }
            }
        }
        miara.koniec();
        Ok(())
    };
    let nast = AtomicUsize::new(0);
    let awaria = Mutex::new(None);
    std::thread::scope(|s| {
        for _ in 0..watki {
            s.spawn(|| { regulator::watek_pilny(); loop {
                let Some(z) = zad.get(nast.fetch_add(1, SeqCst)) else { break };
                if let Err(e) = licz(z) {
                    awaria.lock().unwrap().get_or_insert(e);
                    break;
                }
            } });
        }
    });
    pr.dalej()?;
    if let Some(e) = awaria.into_inner().unwrap() {
        return Err(e);
    }
    let mut w = wyn.into_inner().unwrap();
    for ((nr, k), [n, m, a, b]) in sumy_blokow.into_inner().unwrap() {
        let (p, blok) = zestawy[nr];
        let Some(r) = w.rodzaje.get_mut(&(k as u8)) else { continue };
        let na_b = |c: u64| c as f64 / takt / n as f64;
        if nr < 3 {
            r.poziomy[p as usize] = Probka { n: n as usize, stosunek: m as f64 / n as f64, pak: na_b(a), odczyt: na_b(b), ..Default::default() };
        }
        if p == 3 {
            r.wzorce.insert(blok.min(dane.len()), m as f64 / n as f64);
        }
    }
    w.blad_okien = blad_okien(&stosunki.into_inner().unwrap());
    w.sekundy = t0.elapsed().as_secs_f64();
    Ok(w)
}

/// Błąd standardowy łącznego stosunku z okien (bajty przed, po), względny.
fn blad_okien(o: &[(f64, f64)]) -> f64 {
    let (n, m) = o.iter().fold((0.0, 0.0), |s, x| (s.0 + x.0, s.1 + x.1));
    if o.len() < 2 || m == 0.0 {
        return 0.0;
    }
    let (k, r) = (o.len() as f64, m / n);
    let war = o.iter().map(|x| (x.1 - r * x.0).powi(2)).sum::<f64>() * k / (k - 1.0);
    war.sqrt() / m
}

/// Koszt otwarcia pliku. Pliki są już raz przeczytane, tak jak będą przy pakowaniu po prognozie.
fn otwarcie(pliki: &[pakuj::Wejscie], watki: usize) -> f64 {
    let male: Vec<_> = pliki.iter().filter(|p| p.rozm > 0 && p.rozm <= MB as u64).collect();
    let ile = male.len().min(256);
    if ile == 0 {
        return 0.0;
    }
    let nast = AtomicUsize::new(0);
    let suma = Mutex::new(0.0);
    std::thread::scope(|s| {
        for _ in 0..watki.min(ile) {
            s.spawn(|| {
                regulator::watek_pilny();
                let t = Instant::now();
                loop {
                    let k = nast.fetch_add(1, SeqCst);
                    if k >= ile {
                        break;
                    }
                    let _ = std::fs::read(&male[k * male.len() / ile].sciezka);
                }
                *suma.lock().unwrap() += t.elapsed().as_secs_f64();
            });
        }
    });
    suma.into_inner().unwrap() / ile as f64
}

/// Pomiary dla podanych plików (bez rachunku).
pub fn pomiary(wejscie: &[PathBuf], op: &Opcje, pr: &Praca) -> Wynik<(Vec<pakuj::Wejscie>, Pomiary)> {
    let pilna = pr.reg.pilna_praca(NA_WATEK, &pr.st);
    let watki = pilna.watki;
    pr.postep.etap("Szukam plików", 0);
    let (mut pliki, _) = pakuj::zbierz_z(wejscie, &[], Some(pr))?;
    pakuj::ustaw_kolejnosc(&mut pliki);
    let razem: u64 = pliki.iter().map(|p| p.rozm).sum();
    if pliki.iter().all(|p| p.folder) {
        return blad("nie ma czego pakować");
    }
    let czesci = czytaj(&pliki, razem, op.wnetrze, watki, pr);
    pr.dalej()?;
    let bloki: Vec<usize> = (0..13).map(|p| pakuj::dobierz(p, op.slownik_mb, razem, pr.reg.watki()).blok).collect();
    let otw = otwarcie(&pliki, watki);
    let p = if razem == 0 { Pomiary::default() } else { Pomiary { otwarcie: otw, ..zmierz(czesci, op, &bloki, watki, pr)? } };
    Ok((pliki, p))
}

/// Stałe dobrane na zbiorze uczącym (12 wątków): `t*` ile wolniej liczy wątek przy pełnym obciążeniu,
/// `g*` wzrost kosztu z rozmiarem bloku, `b*` wykładnik poprawki rozmiaru.
mod st {
    pub const T: f64 = 2.1584842675725513;
    pub const T5: f64 = 1.7461282744658118;
    pub const T10: f64 = 1.4782338354944704;
    pub const G4: f64 = 0.13851008389051342;
    pub const G5: f64 = 0.16549324296552637;
    pub const G10: f64 = -1.6503700517489232e-23;
    pub const GO: f64 = -0.026018067624022673;
    pub const B4: f64 = 1.2659724827572576;
    pub const B5: f64 = 1.3311502881560433;
    pub const B10: f64 = 1.3284910949206645;
    pub const PLIK: f64 = 0.0007463040208132746;
    pub const OTW: f64 = 4.0;
    pub const KDF: f64 = 0.604939715410903;
    pub const ROZB: f64 = 1.4149450248346278;
    pub const ZLOZ: f64 = 3.0;
    pub const ST: f64 = 0.004848576943533198;
    pub const ZAP: f64 = 2.0876180391986463e-09;
    pub const IDX: f64 = 97.46905712102391;
    /// zapas na zamki w nagłówku i jego kopii
    pub const NAGLOWEK: f64 = 23100.0;
    /// (mnożnik, dodatek) przedziału dla poziomów 0, 1-3, 4-9, 10-12
    pub const ROZMIAR: [(f64, f64); 4] = [(1.0018844514658647, 0.0), (1.0096556390448674, 0.0), (1.014389506986369, 0.75), (1.0764980083435851, 0.15000000000000002)];
    pub const CZAS: [(f64, f64); 4] = [(1.9977101247299367, 0.0), (1.7402451613012968, 0.0), (1.249635856673927, 0.05), (1.4359279690372149, 0.0)];
    pub const ODCZYT: [(f64, f64); 4] = [(1.001, 0.15000000000000002), (1.6067100475214313, 0.1), (1.9167817268339746, 0.0), (1.5405712119978328, 0.0)];
}

/// Środki prognozy jednego poziomu.
#[derive(Clone, Copy, Debug, Default)]
pub struct Srodek {
    pub rozmiar: f64,
    pub czas: f64,
    /// ile z `czas` zajmuje test odczytu
    pub test: f64,
    pub odczyt: f64,
    /// jak daleko od próbki do całości (średni logarytm przeliczenia)
    pub niep: f64,
    pub okna: f64,
    /// rozmiar, gdyby każdy blok ścisnął się tylko tak jak wzorcem (poziom 3); 0 = brak
    pub sufit: f64,
}
impl Srodek {
    /// Przedziały: rozmiar, czas, odczyt.
    pub fn przedzialy(&self, p: usize) -> [(f64, f64); 3] {
        let g = match p { 0 => 0, 1..=3 => 1, 4..=9 => 2, _ => 3 };
        let (q, a) = st::ROZMIAR[g];
        let l = q.ln() + if p > 3 { a * self.niep } else { 0.0 };
        let q = l.hypot(1.645 * self.okna).exp();
        let z = |x: f64, (q, a): (f64, f64)| ((x / q - a).max(0.0), x * q + a);
        let mut roz = z(self.rozmiar, (q, 0.0));
        if self.sufit > 0.0 {
            // niepewność przeliczenia małej próbki nie może obiecywać gorszego wyniku niż zmierzony szybki poziom
            let (qs, _) = st::ROZMIAR[1];
            roz.1 = roz.1.min(self.sufit * qs.ln().hypot(1.645 * self.okna).exp()).max(self.rozmiar);
        }
        [roz, z(self.czas, st::CZAS[g]), z(self.odczyt, st::ODCZYT[g])]
    }
    /// Czas na zmierzonym dysku: (gdy archiwum po zapisie zostaje w pamięci Windows, gdy trzeba je czytać z dysku).
    /// Etapy idą kolejno, a w każdym dysk i procesor pracują naraz, więc liczy się wolniejszy z nich.
    /// Dysk z rachunku (`ZAP`) jest już w `czas`, dlatego szybki dysk niczego tu nie zmienia.
    pub fn na_dysku(&self, d: &Szybkosc, naprawa: bool, test_po: bool) -> (f64, f64) {
        let pakowanie = (self.czas - self.test).max(self.rozmiar / d.zapis);
        let z_dysku = self.rozmiar / d.odczyt;
        let naprawcze = if naprawa { (z_dysku - self.rozmiar * st::ZAP).max(0.0) } else { 0.0 };
        (pakowanie + self.test, pakowanie + naprawcze + if test_po { self.test.max(z_dysku) } else { 0.0 })
    }
}

/// Ustawienia rachunku jednego poziomu.
pub struct Zakres {
    pub poziom: usize,
    pub blok: usize,
    /// wątki komputera i tyle, na ile wystarcza pamięci przy pakowaniu i odczycie
    pub watki: usize,
    pub watki_pak: usize,
    pub watki_odczyt: usize,
    pub szyfr: bool,
    pub naprawa: u8,
    pub test_po: bool,
}

/// Czas zadań wykonywanych po kolei przez `w` wątków; `s(n)` = spowolnienie przy n czynnych.
fn praca(zad: impl Iterator<Item = f64>, w: usize, s: impl Fn(usize) -> f64) -> f64 {
    let mut zad = zad.fuse();
    let (mut akt, mut t): (Vec<f64>, f64) = (vec![], 0.0);
    loop {
        akt.extend(zad.by_ref().take(w.max(1) - akt.len()));
        if akt.is_empty() {
            return t;
        }
        let m = akt.iter().copied().fold(f64::INFINITY, f64::min);
        t += m * s(akt.len());
        akt.iter_mut().for_each(|a| *a -= m);
        akt.retain(|a| *a > 1e-9);
    }
}

/// Stosunek wzorca na wszystkich danych rodzaju, dla najbliższego zmierzonego rozmiaru bloku.
fn wzorzec(r: &Rodzaj, blok: f64) -> Option<f64> {
    let cel = blok.min(r.n as f64);
    let odl = |x: &usize| (*x as f64 / cel).ln().abs();
    r.wzorce.iter().min_by(|x, y| odl(x.0).total_cmp(&odl(y.0))).map(|x| *x.1)
}

/// Poziom 5 z pełnych bloków na odcinku strumienia: (stosunek, pakowanie, odczyt).
/// Bloków jest najwyżej kilka. Gdy to tylko część danych, ich stosunek poprawia wzorzec zmierzony na wszystkich:
/// inaczej kilka gorzej ściśliwych bloków zrobiłoby z cięższego poziomu gorszy od lekkiego.
fn piec(p: &Pomiary, k: u8, od: f64, kon: f64) -> Option<(f64, f64, f64)> {
    let nr: Vec<usize> = (0..p.bloki5.len()).filter(|i| p.bloki5[*i].0 == k).collect();
    let b: Vec<_> = nr.iter().map(|i| &p.bloki5[*i]).collect();
    let mut w: Vec<f64> = b.iter().map(|x| (kon.min((x.1 + x.2) as f64) - od.max(x.1 as f64)).max(0.0)).collect();
    if w.iter().sum::<f64>() < 0.25 * (kon - od) {
        w = b.iter().map(|x| x.2 as f64).collect();
    }
    let s: f64 = w.iter().sum();
    let sr = |f: fn(&(u8, usize, usize, f64, f64, f64)) -> f64| b.iter().zip(&w).map(|(x, w)| w * f(x)).sum::<f64>() / s;
    let r = p.rodzaje.get(&k)?;
    let zmierzone: usize = b.iter().map(|x| x.2).sum();
    let wz: f64 = nr.iter().zip(&w).map(|(i, w)| w * p.wzorce5.get(*i).copied().unwrap_or(0.0)).sum::<f64>() / s;
    let popr = if wz > 0.0 && (zmierzone as f64) < 0.9 * r.n as f64 { wzorzec(r, zmierzone as f64 / b.len() as f64).map_or(1.0, |c| c / wz) } else { 1.0 };
    (s > 0.0).then(|| (sr(|x| x.3) * popr, sr(|x| x.4), sr(|x| x.5)))
}

/// Rachunek z pomiarów. `pliki`: rodzaj i rozmiar w kolejności pakowania, bez folderów;
/// `koszty`: (strumień, rozbiór, składanie) plików przeczytanych w całości.
pub fn rachunek(pliki: &[(Klasa, u64)], koszty: &HashMap<usize, (f64, f64, f64)>, pm: &Pomiary, z: &Zakres) -> Srodek {
    let p = z.poziom;
    let (t_gr, g, b) = match p { 0..=3 => (st::T, 0.0, 0.0), 4 => (st::T, st::G4, st::B4), 5..=9 => (st::T5, st::G5, st::B5), _ => (st::T10, st::G10, st::B10) };
    // jeden wątek nie ma z kim dzielić procesora
    let (t0, t) = if z.watki > 1 { (st::T, t_gr) } else { (1.0, 1.0) };
    let w1 = z.watki.max(2) as f64 - 1.0;
    let s = |n: usize| 1.0 + (t - 1.0) * (n as f64 - 1.0) / w1;
    let koszt = |i: usize| koszty.get(&i).copied().unwrap_or_else(|| {
        let r = pliki[i].1 as f64;
        pm.rodzaje.get(&(pliki[i].0 as u8)).map_or((r, 0.0, 0.0), |q| (r * q.rozrost, r * q.rozbior, r * q.skladanie))
    });
    let strumien = |(k, r): &(Klasa, u64)| (*k, *r as f64 * if p > 0 { pm.rodzaje.get(&(*k as u8)).map_or(1.0, |q| q.rozrost) } else { 1.0 });
    let bloki = podziel(pliki.iter().map(strumien), z.blok as f64);
    // gdy prognoza czytała tylko okna, położenie w strumieniu jest przeliczone
    let skala = pm.strumien as f64 / bloki.iter().map(|x| x.1).sum::<f64>().max(1.0);
    let (mut roz, mut sufit, mut niep, mut poz, mut plik) = (0.0, 0.0, 0.0, 0.0, 0);
    let mut zad: Vec<(f64, f64, f64)> = vec![]; // pakowanie, odczyt, plików
    for (k, n, il) in bloki {
        let (k, moje) = (k as u8, plik..plik + il as usize);
        plik = moje.end;
        let piatka = if p >= 5 && n > 0.0 { piec(pm, k, poz * skala, (poz + n) * skala) } else { None };
        poz += n;
        let Some(r) = pm.rodzaje.get(&k).filter(|_| n > 0.0) else {
            zad.push((0.0, il as f64 * st::PLIK, il as f64));
            continue;
        };
        // wnętrze małych plików składa do 9 wątków naraz, dużych jeden
        let (mut duze, mut male, mut naj) = (0.0, 0.0, 0.0f64);
        for i in moje.filter(|_| p > 0) {
            let (str, _, x) = koszt(i);
            if x > 1e-4 && pliki[i].1 <= 4 * MB as u64 && str <= 32.0 * MB as f64 {
                male += x;
                naj = naj.max(x);
            } else {
                duze += x;
            }
        }
        let skl = duze + naj.max(male / 9.0);
        let q = &r.poziomy[p];
        let (mut sto, mut a, mut o) = if p == 0 { (1.0, 0.0, 0.0) } else { (q.stosunek, q.pak, q.odczyt) };
        let z5 = piatka.filter(|_| p == 5 || q.p5.0 > 0.0);
        if let Some(f) = z5 {
            // poziom 5 policzony na prawdziwych blokach przelicza próbkę na całość
            if p == 5 {
                (sto, a, o) = f;
            } else {
                let u: f64 = f.0 / q.p5.0;
                niep += n * sto * u.ln().abs();
                // wykładnik > 1 oddaje zysk z dłuższego bloku; przy danych gorszych od próbki tylko powiększałby błąd
                sto *= u.powf(if u < 1.0 { b } else { 1.0 });
                if p < 10 {
                    a *= f.1 / q.p5.1;
                    o *= f.2 / q.p5.2;
                }
            }
        } else if q.wzorzec > 0.0 {
            if let Some(wz) = wzorzec(r, n) {
                let u: f64 = wz / q.wzorzec;
                niep += n * sto * u.ln().abs();
                sto *= u.powf(if u < 1.0 { b } else { 1.0 });
            }
        }
        // LZMA2, CM i mocny Zstandard na tym samym bloku nie wypadają gorzej od wzorca
        let gora = wzorzec(r, n).filter(|_| p > 3).unwrap_or(1.0).min(1.0);
        sto = sto.min(gora);
        sufit += n * gora;
        if p > 3 && q.n > 0 {
            let dl = (n / if z5.is_some() && p < 10 { 16.0 * MB as f64 } else { q.n as f64 }).max(1.0);
            a *= dl.powf(g);
            o *= dl.powf(st::GO);
        }
        let m = n * sto.min(1.0);
        roz += m;
        let wsp = m * pm.szyfr / t + n / 3e9 * 2.0;
        zad.push((n * a / t + wsp, n * o / t + wsp + skl / t0 * st::ZLOZ, il as f64));
    }
    let otw = pm.otwarcie * st::OTW;
    let rozb = if p > 0 {
        // wiele plików na wszystkich wątkach, ale nie krócej niż największy plik
        let (suma, naj) = (0..pliki.len()).map(|i| koszt(i).1 * st::ROZB + otw).fold((0.0, 0.0f64), |s, x| (s.0 + x, s.1.max(x)));
        (suma / z.watki as f64).max(naj / t0)
    } else {
        pliki.len() as f64 * otw / z.watki as f64
    };
    let bajty: u64 = pliki.iter().map(|x| x.1).sum();
    let archiwum = |dane: f64| {
        let caly = dane + pliki.len() as f64 * st::IDX + 4096.0;
        let n4 = (caly / 4096.0).ceil();
        let zapas = if z.naprawa > 0 { (2.0 * (n4 / 8192.0).ceil().max(1.0)).max((n4 * z.naprawa as f64 / 100.0).ceil()) } else { 0.0 };
        caly + zapas * 4096.0 + 16.0 * (n4 + zapas) + if z.szyfr { st::NAGLOWEK } else { 0.0 }
    };
    let rozmiar = archiwum(roz);
    let test = if z.test_po { praca(zad.iter().map(|x| x.1), z.watki_odczyt, s) } else { 0.0 };
    Srodek {
        rozmiar,
        czas: praca(zad.iter().map(|x| x.0), z.watki_pak, s) + rozb + rozmiar * st::ZAP * 2.0 + st::ST + test,
        odczyt: praca(zad.iter().map(|x| x.1 + x.2 * st::PLIK), z.watki_odczyt, s) + bajty as f64 * st::ZAP + pm.kdf * st::KDF + st::ST,
        test,
        niep: niep / roz.max(1.0),
        okna: if p > 0 { pm.blad_okien } else { 0.0 },
        sufit: if p > 3 { archiwum(sufit) } else { 0.0 },
    }
}

/// `dysk`: zmierzona szybkość dysku docelowego; None = cel jeszcze nieznany, liczą się stałe z `st`.
pub fn licz(wejscie: &[PathBuf], op: &Opcje, kor: &Korekta, dysk: Option<Szybkosc>, pr: &Praca) -> Wynik<Prognoza> {
    let (wej, pm) = pomiary(wejscie, op, pr)?;
    let folderow = wej.iter().filter(|p| p.folder).count();
    let pliki: Vec<(Klasa, u64)> = wej[folderow..].iter().map(|p| (klasa(&p.nazwa), p.rozm)).collect();
    let koszty = pm.koszty.iter().map(|x| (x.0 - folderow, (x.1 as f64, x.2, x.3))).collect();
    let bajty: u64 = pliki.iter().map(|p| p.1).sum();
    let (watki, stan) = (pr.reg.watki(), pr.reg.stan());
    let budzet = stan.ram_budzet;
    let poziomy = (0..=12u8)
        .map(|p| {
            let u = pakuj::dobierz(p, op.slownik_mb, bajty, watki);
            // pamięć jak w `zapisz_archiwum` i `rozpakuj`: pierwszy wątek pracuje zawsze
            let blok = bajty.min(u.blok as u64);
            let (baza, nast) = (u.ram + 2 * blok + (3 * bajty).min(4 * pakuj::PARTIA as u64), u.ram + blok);
            let ram_odczyt = u.ram_odczyt + 2 * blok;
            let ile = |baza: u64, nast: u64| watki.min(1 + (budzet.saturating_sub(baza) / nast.max(1)) as usize);
            let (wp, wo) = (ile(baza, nast), ile(ram_odczyt, ram_odczyt));
            let z = Zakres { poziom: p as usize, blok: u.blok, watki, watki_pak: wp, watki_odczyt: wo, szyfr: !op.warstwy.is_empty(), naprawa: op.naprawa, test_po: op.test_po };
            let mut s = rachunek(&pliki, &koszty, &pm, &z);
            let c = kor.czas[p as usize];
            s = Srodek { czas: s.czas * c, test: s.test * c, odczyt: s.odczyt * c.sqrt(), ..s };
            let [r, mut c, mut o] = s.przedzialy(p as usize);
            if let Some(d) = &dysk {
                let (szybko, wolno) = s.na_dysku(d, op.naprawa > 0, op.test_po);
                // archiwum większe niż wolna pamięć na pewno trzeba czytać z dysku
                let szybko = if s.rozmiar > stan.ram_wolny as f64 { wolno } else { szybko };
                let q = |x: f64, k: usize| Srodek { czas: x, odczyt: s.odczyt.max(s.rozmiar / d.odczyt), ..s }.przedzialy(p as usize)[k];
                (c, o) = ((q(szybko, 1).0, q(wolno, 1).1), q(szybko, 2));
                // zapis szybszy od pomiaru to rzadkość, a przedział procesora schodzi dużo niżej
                c.0 = c.0.max(s.rozmiar / d.zapis * 0.8);
                o.0 = o.0.max(s.rozmiar / d.odczyt * 0.8);
            }
            // przy wolnym dysku iloraz czasów mówi o dysku, a ten i tak jest mierzony za każdym razem
            let srodek = dysk.filter(|d| s.na_dysku(d, op.naprawa > 0, op.test_po).1 < s.czas * 1.1).map(|_| s.czas);
            let naraz = (wp as u64).min(bajty.div_ceil(u.blok as u64)).max(1);
            Poziom {
                poziom: p,
                rozmiar_min: r.0 as u64,
                rozmiar_max: r.1.ceil() as u64,
                czas_min: c.0,
                czas_max: c.1,
                odczyt_min: o.0,
                odczyt_max: o.1,
                ram: baza + (naraz - 1) * nast,
                ram_odczyt,
                srodek,
            }
        })
        .collect();
    Ok(Prognoza { bajty, plikow: pliki.len() as u64, poziomy })
}
