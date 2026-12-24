//! Miejsca pracy: ile wątków działa naraz i czyja jest kolej.
//! Wątek zajmuje miejsce od wejścia do bramki; oddaje je, gdy zaśnie w bramce,
//! czeka na pamięć, skończy się albo przestanie się zgłaszać.
use crate::{zablokuj, Sterowanie};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const POZA: u8 = 0;
const PRACUJE: u8 = 1;
const CZEKA: u8 = 2;
const PAUZA: u8 = 3;

/// Najdłuższe spanie bez sprawdzenia pauzy i anulowania.
pub(crate) const DRZEMKA: Duration = Duration::from_millis(50);
/// Co tyle taktów (1 s) czekające wątki zmieniają pracujące.
const ZMIANA: u64 = 5;
/// Dłuższy odstęp i tak nie wydłuża progu nieobecności (50 taktów), a długo by się zapominał.
const ODSTEP_MAX: u64 = 17;

pub(crate) struct Miejsce {
    stan: AtomicU8,
    wolno: AtomicBool,
    koniec: AtomicBool,
    /// takt ostatniego zgłoszenia i typowy odstęp między zgłoszeniami
    ostatni: AtomicU64,
    odstep: AtomicU64,
    /// sam oddał miejsce (czekał na pamięć): ta przerwa nie mówi nic o jego tempie
    odszedl: AtomicBool,
    /// przepracowane takty, do sprawiedliwego podziału
    praca: AtomicU64,
}

impl Miejsce {
    fn zglos(&self, takt: u64) {
        if self.odszedl.load(Relaxed) {
            self.odszedl.store(false, Relaxed);
            self.ostatni.store(takt, Relaxed);
            return;
        }
        let stary = self.ostatni.load(Relaxed);
        if stary != takt {
            let odstep = self.odstep.load(Relaxed).saturating_sub(1).max(takt.saturating_sub(stary)).min(ODSTEP_MAX);
            self.odstep.store(odstep, Relaxed);
            self.ostatni.store(takt, Relaxed);
        }
    }

    /// Powolny kompresor zgłasza się rzadko, dlatego próg zależy od jego tempa.
    fn swieze(&self, takt: u64) -> bool {
        let prog = (3 * self.odstep.load(Relaxed)).clamp(3, 50);
        takt.saturating_sub(self.ostatni.load(Relaxed)) <= prog
    }

    fn jest(&self, stan: u8) -> bool {
        self.stan.load(Relaxed) == stan && !self.koniec.load(Relaxed)
    }
}

struct Wpis {
    regulator: u64,
    miejsce: Arc<Miejsce>,
    /// kiedy wątek ostatnio wyszedł z bramki (mierzone tylko przy przerwach)
    wyjscie: Option<Instant>,
    dlug: Duration,
}

/// Miejsca bieżącego wątku; koniec wątku od razu je zwalnia.
struct Moje(Vec<Wpis>);

impl Drop for Moje {
    fn drop(&mut self) {
        for w in &self.0 {
            w.miejsce.koniec.store(true, Relaxed);
        }
    }
}

thread_local!(static MOJE: RefCell<Moje> = const { RefCell::new(Moje(Vec::new())) });

pub(crate) struct Miejsca {
    id: u64,
    lista: Mutex<Vec<Arc<Miejsce>>>,
    zmiana: Condvar,
    pub takt: AtomicU64,
    pub ruch: AtomicU64,
    pub limit: AtomicU32,
    pub promil: AtomicU32,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Obsada {
    pub pracuje: u32,
    pub czeka: u32,
    pub pauza: u32,
}

impl Miejsca {
    pub fn nowe(limit: u32) -> Miejsca {
        static NUMER: AtomicU64 = AtomicU64::new(0);
        Miejsca {
            id: NUMER.fetch_add(1, Relaxed),
            lista: Mutex::default(),
            zmiana: Condvar::new(),
            takt: AtomicU64::new(1),
            ruch: AtomicU64::new(1),
            limit: AtomicU32::new(limit),
            promil: AtomicU32::new(1000),
        }
    }

    pub fn odnotuj_ruch(&self) {
        let takt = self.takt.load(Relaxed);
        if self.ruch.load(Relaxed) != takt {
            self.ruch.store(takt, Relaxed);
        }
    }

    pub fn bramka(&self, st: &Sterowanie) -> bool {
        if st.anulowane() {
            self.oddaj();
            return false;
        }
        self.odnotuj_ruch();
        let m = self.moje();
        m.zglos(self.takt.load(Relaxed));
        if self.promil.load(Relaxed) < 1000 {
            self.przerwa(&m, st);
        }
        let ok = !st.anulowane() && ((m.wolno.load(Acquire) && !st.wstrzymane()) || self.czekaj(&m, st));
        if !ok {
            self.oddaj();
        }
        let mierz = self.promil.load(Relaxed) < 1000;
        self.wpis(|w| {
            w.wyjscie = mierz.then(Instant::now);
            if !mierz {
                w.dlug = Duration::ZERO;
            }
        });
        ok
    }

    /// Wątek przestaje pracować (czeka na pamięć albo zadanie anulowano).
    pub fn oddaj(&self) {
        let mam = MOJE.with_borrow(|m| m.0.iter().find(|w| w.regulator == self.id).map(|w| w.miejsce.clone()));
        if let Some(m) = mam.filter(|m| !m.jest(POZA)) {
            let l = zablokuj(&self.lista);
            m.wolno.store(false, Release);
            m.stan.store(POZA, Relaxed);
            m.odszedl.store(true, Relaxed);
            self.przydziel(&l);
        }
        self.wpis(|w| w.wyjscie = None);
    }

    fn wpis(&self, f: impl FnOnce(&mut Wpis)) {
        MOJE.with_borrow_mut(|m| {
            if let Some(w) = m.0.iter_mut().find(|w| w.regulator == self.id) {
                f(w)
            }
        })
    }

    fn moje(&self) -> Arc<Miejsce> {
        MOJE.with_borrow_mut(|m| {
            if let Some(w) = m.0.iter().find(|w| w.regulator == self.id) {
                return w.miejsce.clone();
            }
            // jedyna referencja = regulator już nie istnieje
            m.0.retain(|w| Arc::strong_count(&w.miejsce) > 1);
            let miejsce = Arc::new(Miejsce {
                stan: AtomicU8::new(POZA),
                wolno: AtomicBool::new(false),
                koniec: AtomicBool::new(false),
                ostatni: AtomicU64::new(self.takt.load(Relaxed)),
                odstep: AtomicU64::new(4),
                odszedl: AtomicBool::new(false),
                praca: AtomicU64::new(0),
            });
            zablokuj(&self.lista).push(miejsce.clone());
            m.0.push(Wpis { regulator: self.id, miejsce: miejsce.clone(), wyjscie: None, dlug: Duration::ZERO });
            miejsce
        })
    }

    /// Poniżej jednego wątku: po każdej porcji pracy proporcjonalna przerwa.
    fn przerwa(&self, m: &Miejsce, st: &Sterowanie) {
        let teraz = Instant::now();
        let mut dlug = Duration::ZERO;
        self.wpis(|w| {
            if let Some(start) = w.wyjscie.take() {
                let p = self.promil.load(Relaxed).max(1) as f64;
                let praca = teraz.duration_since(start).min(Duration::from_secs(1));
                w.dlug = (w.dlug + praca.mul_f64((1000.0 - p).max(0.0) / p)).min(Duration::from_secs(2));
            }
            dlug = w.dlug;
        });
        // drobne długi się zbierają, bo bardzo krótkie spanie jest niedokładne
        if dlug < Duration::from_millis(10) {
            return;
        }
        while !dlug.is_zero() && !st.anulowane() && !st.wstrzymane() && self.promil.load(Relaxed) < 1000 {
            let t = Instant::now();
            std::thread::sleep(dlug.min(DRZEMKA));
            dlug = dlug.saturating_sub(t.elapsed());
            m.zglos(self.takt.load(Relaxed));
        }
        self.wpis(|w| w.dlug = dlug);
    }

    /// Sen do przydzielenia miejsca. `false` = anulowano.
    fn czekaj(&self, m: &Miejsce, st: &Sterowanie) -> bool {
        let mut l = zablokuj(&self.lista);
        m.wolno.store(false, Release);
        // wątek pracujący, któremu cofnięto zgodę, właśnie zwalnia miejsce
        let mut stan = m.stan.load(Relaxed);
        loop {
            if st.anulowane() {
                return false; // miejsce oddaje bramka
            }
            if st.wstrzymane() {
                m.wolno.store(false, Release);
                m.stan.store(PAUZA, Relaxed);
            } else if m.wolno.load(Relaxed) {
                return true;
            } else {
                if stan == POZA || stan == PAUZA {
                    // po długiej nieobecności nie nadrabia zaległości kosztem innych
                    let min = l.iter().filter(|x| x.jest(PRACUJE) || x.jest(CZEKA)).map(|x| x.praca.load(Relaxed)).min();
                    m.praca.fetch_max(min.unwrap_or(0), Relaxed);
                }
                m.stan.store(CZEKA, Relaxed);
            }
            stan = m.stan.load(Relaxed);
            self.przydziel(&l);
            if m.wolno.load(Relaxed) {
                return true;
            }
            l = self.zmiana.wait_timeout(l, DRZEMKA).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Oddaje wolne miejsca tym, którzy dotąd pracowali najmniej.
    fn przydziel(&self, l: &MutexGuard<Vec<Arc<Miejsce>>>) {
        let takt = self.takt.load(Relaxed);
        let limit = self.limit.load(Relaxed) as usize;
        let mut zajete = l.iter().filter(|m| m.jest(PRACUJE) && m.swieze(takt)).count();
        let mut nowi = false;
        while zajete < limit {
            let Some(m) = l.iter().filter(|m| m.jest(CZEKA)).min_by_key(|m| m.praca.load(Relaxed)) else { break };
            m.ostatni.store(takt, Relaxed);
            m.stan.store(PRACUJE, Relaxed);
            m.wolno.store(true, Release);
            zajete += 1;
            nowi = true;
        }
        if nowi {
            self.zmiana.notify_all();
        }
    }

    /// Porządki co takt: nieobecni, nadmiar po zwolnieniu, sprawiedliwa zmiana.
    /// `None`, gdy blokada jest chwilowo zajęta (pomiar nie może na nią czekać).
    pub fn takt(&self) -> Option<Obsada> {
        let takt = self.takt.load(Relaxed);
        let mut l = crate::sprobuj(&self.lista)?;
        l.retain(|m| !m.koniec.load(Relaxed));
        for m in l.iter().filter(|m| m.jest(PRACUJE)) {
            if m.swieze(takt) {
                m.praca.fetch_add(1, Relaxed);
            } else {
                m.wolno.store(false, Release);
                m.stan.store(POZA, Relaxed);
            }
        }
        let praca = |m: &&Arc<Miejsce>| m.praca.load(Relaxed);
        let mut czynni: Vec<_> = l.iter().filter(|m| m.jest(PRACUJE) && m.wolno.load(Relaxed)).collect();
        czynni.sort_by_key(praca);
        while czynni.len() > self.limit.load(Relaxed) as usize {
            if let Some(m) = czynni.pop() {
                m.wolno.store(false, Release);
            }
        }
        if takt % ZMIANA == 0 {
            let mut chetni: Vec<_> = l.iter().filter(|m| m.jest(CZEKA)).collect();
            chetni.sort_by_key(praca);
            for c in chetni {
                match czynni.pop() {
                    Some(m) if praca(&m) > praca(&c) => m.wolno.store(false, Release),
                    _ => break,
                }
            }
        }
        self.przydziel(&l);
        let ile = |s| l.iter().filter(|m| m.jest(s)).count() as u32;
        Some(Obsada { pracuje: ile(PRACUJE), czeka: ile(CZEKA), pauza: ile(PAUZA) })
    }
}
