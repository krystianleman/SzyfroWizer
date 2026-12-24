//! Silnik SzyfroWizera: format .szw, kompresja, naprawa, prognoza.
pub mod format;
pub mod naprawa;
pub mod pakuj;
pub mod prognoza;
pub mod rozpakuj;
pub mod silniki;
pub mod wnetrze;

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
    opis: Mutex<(String, String)>,
}

impl Postep {
    pub fn etap(&self, nazwa: &str, wszystko: u64) {
        self.zrobione.store(0, Relaxed);
        self.wszystko.store(wszystko, Relaxed);
        self.opis.lock().unwrap_or_else(|e| e.into_inner()).0 = nazwa.into();
    }
    pub fn plik(&self, nazwa: &str) {
        self.opis.lock().unwrap_or_else(|e| e.into_inner()).1 = nazwa.into();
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
        let w = f();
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
