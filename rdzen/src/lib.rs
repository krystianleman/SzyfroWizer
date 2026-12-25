//! Silnik SzyfroWizera: format .szw, kompresja, naprawa, prognoza.
pub mod dysk;
pub mod format;
pub mod naprawa;
pub mod pakuj;
pub mod prognoza;
pub mod rozpakuj;
pub mod silniki;
pub mod wnetrze;
pub mod wznow;

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

pub type Wynik<T> = Result<T, String>;
pub const ANULOWANO: &str = "ANULOWANO";

pub fn blad<T>(s: impl Into<String>) -> Wynik<T> {
    Err(s.into())
}
pub(crate) fn io(co: &str, p: &std::path::Path, e: std::io::Error) -> String {
    format!("{co} „{}”: {e}", p.display())
}

/// Co czeka pakowanie po kompresji; z tego serwer liczy czas do końca.
#[derive(Clone, Copy, Debug, Default)]
pub struct Plan {
    pub naprawa: u8,
    pub test_po: bool,
    /// wielkość części w bajtach, 0 = jeden plik
    pub czesci: u64,
    /// praca procesora w teście jako część pracy przy kompresji
    pub udzial_testu: f64,
    /// ile wejścia kompresor trzyma w pamięci na zapas, zanim je policzy
    pub na_zapas: u64,
    /// zmierzona szybkość dysku docelowego
    pub dysk: Option<dysk::Szybkosc>,
    /// dysk pliku tymczasowego, gdy archiwum powstaje na innym niż docelowy
    pub dysk_tmp: Option<dysk::Szybkosc>,
}

/// Stan zadania czytany z zewnątrz (CLI, okno).
#[derive(Default)]
pub struct Postep {
    pub zrobione: AtomicU64,
    pub wszystko: AtomicU64,
    /// bajty zapisane do archiwum
    pub wynik: AtomicU64,
    /// czas (µs) spędzony w dysku i w obliczeniach, do wskazania wąskiego gardła
    pub czas_dysku: AtomicU64,
    pub czas_cpu: AtomicU64,
    /// bajty wejścia, których wynik jest już w archiwum; `zrobione` obejmuje też bloki w trakcie kompresji
    pub zapisane: AtomicU64,
    /// ile wątków liczy teraz i najwięcej w tym etapie
    liczy: AtomicU64,
    pub liczylo: AtomicU64,
    pub plan: Mutex<Option<Plan>>,
    opis: Mutex<(String, String)>,
}

impl Postep {
    pub fn etap(&self, nazwa: &str, wszystko: u64) {
        self.zrobione.store(0, Relaxed);
        self.wszystko.store(wszystko, Relaxed);
        self.liczylo.store(0, Relaxed);
        self.opis.lock().unwrap_or_else(|e| e.into_inner()).0 = nazwa.into();
    }
    /// Etap, którego część zrobiono przed przerwaniem.
    pub fn etap_od(&self, nazwa: &str, wszystko: u64, zrobione: u64) {
        let mut o = self.opis.lock().unwrap_or_else(|e| e.into_inner());
        self.zrobione.store(zrobione, Relaxed);
        self.wszystko.store(wszystko, Relaxed);
        self.liczylo.store(0, Relaxed);
        o.0 = nazwa.into();
    }
    pub fn plik(&self, nazwa: &str) {
        self.opis.lock().unwrap_or_else(|e| e.into_inner()).1 = nazwa.into();
    }
    pub fn ustaw_plan(&self, p: Plan) {
        *self.plan.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
    }
    pub fn plan(&self) -> Option<Plan> {
        *self.plan.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn dodaj(&self, n: u64) {
        self.zrobione.fetch_add(n, Relaxed);
    }
    /// (etap, plik)
    pub fn opis(&self) -> (String, String) {
        self.opis.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub(crate) fn mierz<T>(&self, licznik: &AtomicU64, f: impl FnOnce() -> T) -> T {
        let t = std::time::Instant::now();
        let liczy = std::ptr::eq(licznik, &self.czas_cpu);
        if liczy {
            self.liczylo.fetch_max(self.liczy.fetch_add(1, Relaxed) + 1, Relaxed);
        }
        let w = f();
        if liczy {
            self.liczy.fetch_sub(1, Relaxed);
        }
        licznik.fetch_add(t.elapsed().as_micros() as u64, Relaxed);
        w
    }
}

/// Otoczenie zadania: regulator, sterowanie (pauza, anulowanie), postęp.
#[derive(Clone)]
pub struct Praca {
    pub reg: std::sync::Arc<regulator::Regulator>,
    pub st: std::sync::Arc<regulator::Sterowanie>,
    pub postep: std::sync::Arc<Postep>,
}

impl Praca {
    pub fn nowa(reg: std::sync::Arc<regulator::Regulator>) -> Praca {
        Praca { reg, st: Default::default(), postep: Default::default() }
    }
    pub fn dalej(&self) -> Wynik<()> {
        if self.reg.bramka(&self.st) { Ok(()) } else { blad(ANULOWANO) }
    }
}
