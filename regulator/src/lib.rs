//! Automatyczny regulator zasobów: oddaje komputer innym programom,
//! a na bezczynnym pracuje pełną mocą. Zmienia tylko tempo, nigdy wynik.
//!
//! Proces ma priorytet IDLE, więc Windows sam oddaje rdzenie innym programom.
//! Regulator dokłada do tego liczbę czynnych wątków, przerwy i budżet RAM.
mod decyzja;
mod mierniki;
mod miejsca;
mod pamiec;
mod windows;

#[cfg(test)]
mod testy;

pub use mierniki::{Mierniki, Odczyt, CO_ILE};
pub use pamiec::Rezerwacja;

use decyzja::{decyduj, Decyzja, Konfig, Pomiar, Popyt};
use miejsca::{Miejsca, Obsada};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};
use std::thread::Thread;
use std::time::{Duration, Instant};
use windows::{System, Zrodlo};

const TAKT: Duration = Duration::from_millis(200);
/// Po tylu taktach (10 s) bez żadnego ruchu czekanie na pamięć uznajemy za zastój.
const ZASTOJ: u64 = 50;

#[derive(Default)]
struct Flagi {
    pauza: AtomicBool,
    anuluj: AtomicBool,
    /// anulowane tylko na jakiś czas: gotowa praca ma zostać na dysku
    zawies: AtomicBool,
    czeka: AtomicU32,
    /// zadanie choć raz stało: pauza albo czekanie na pamięć
    stalo: AtomicBool,
    rodzic: Option<Sterowanie>,
    /// człowiek czeka na wynik: bez kolejki do procesora i zwalniania
    pilne: AtomicBool,
}

/// Pauza i anulowanie jednego zadania. Kopia (`clone`) steruje tym samym zadaniem.
#[derive(Default, Clone)]
pub struct Sterowanie(Arc<Flagi>);

impl Sterowanie {
    /// Sterowanie części zadania: dziedziczy pauzę i anulowanie, a własne `anuluj` nie rusza całości.
    pub fn podrzedne(&self) -> Sterowanie {
        Sterowanie(Arc::new(Flagi { rodzic: Some(self.clone()), ..Default::default() }))
    }
    pub fn pauzuj(&self) {
        self.0.stalo.store(true, Relaxed);
        self.0.pauza.store(true, Release)
    }
    pub fn wznow(&self) {
        self.0.pauza.store(false, Release)
    }
    pub fn anuluj(&self) {
        self.0.zawies.store(false, Release);
        self.0.anuluj.store(true, Release)
    }
    /// Przerywa pracę tak jak `anuluj`, ale z zachowaniem postępu. Anulowanego zadania już nie zmienia.
    pub fn zawies(&self) {
        if !self.0.anuluj.load(Acquire) {
            self.0.zawies.store(true, Release);
            self.0.anuluj.store(true, Release);
        }
    }
    pub fn zawieszone(&self) -> bool {
        self.0.zawies.load(Acquire) || self.0.rodzic.as_ref().is_some_and(|r| r.zawieszone())
    }
    pub fn anulowane(&self) -> bool {
        self.0.anuluj.load(Acquire) || self.0.rodzic.as_ref().is_some_and(|r| r.anulowane())
    }
    pub fn wstrzymane(&self) -> bool {
        self.0.pauza.load(Acquire) || self.0.rodzic.as_ref().is_some_and(|r| r.wstrzymane())
    }
    /// Czy któryś wątek zadania czeka teraz na wolną pamięć.
    pub fn czeka_na_pamiec(&self) -> bool {
        self.0.czeka.load(Relaxed) > 0
    }
    pub fn ustaw_pilne(&self) {
        self.0.pilne.store(true, Relaxed)
    }
    pub fn stalo(&self) -> bool {
        self.0.stalo.load(Relaxed)
    }
    fn zmien_czekajacych(&self, wiecej: bool) {
        if wiecej {
            self.0.stalo.store(true, Relaxed);
            self.0.czeka.fetch_add(1, Relaxed);
        } else {
            self.0.czeka.fetch_sub(1, Relaxed);
        }
    }
}

/// Stan do pokazania w oknie. Procenty CPU liczone od całego komputera.
#[derive(Serialize, Clone, Debug, Default)]
pub struct Stan {
    /// 0 drzemka, 1 ślimak, 2 spacer, 3 sprint, 4 rakieta
    pub bieg: u8,
    pub procent: u8,
    pub powod: String,
    pub cpu_inne: u8,
    pub cpu_my: u8,
    pub ram_wolny: u64,
    pub ram_calosc: u64,
    pub ram_budzet: u64,
    pub ram_zajety: u64,
    pub watki_aktywne: u32,
    pub watki_max: u32,
    pub bateria: bool,
}

pub struct Regulator {
    konfig: Konfig,
    zrodlo: Box<dyn Zrodlo>,
    miejsca: Miejsca,
    ram: pamiec::Ram,
    stan: Mutex<Stan>,
    pomiar: OnceLock<Thread>,
    /// ile trwa prac pilnych
    pilne: Mutex<u32>,
}

/// Krótka praca, na którą czeka człowiek (prognoza): zwykły priorytet i pamięć od razu.
/// Tworzy ją i oddaje ten sam wątek.
pub struct Pilna {
    regulator: Arc<Regulator>,
    pub watki: usize,
    _ram: Rezerwacja,
}
impl Drop for Pilna {
    fn drop(&mut self) {
        windows::priorytet_watku(false);
        self.regulator.zmien_pilne(false);
    }
}
/// Każdy wątek pracy pilnej woła to na początku.
pub fn watek_pilny() {
    windows::priorytet_watku(true);
}

impl Regulator {
    /// Tyle wątków, na ile starcza pamięci (najmniej dwa). Nie czeka na budżet: przy zajętym komputerze czekałaby bez końca.
    pub fn pilna_praca(self: &Arc<Self>, na_watek: u64, st: &Sterowanie) -> Pilna {
        let wolne = self.zrodlo.pamiec().do_przydzialu.saturating_sub(300 << 20);
        let watki = ((wolne / na_watek.max(1)) as usize).clamp(2, self.watki().max(2));
        st.ustaw_pilne();
        self.zmien_pilne(true);
        watek_pilny();
        Pilna { regulator: self.clone(), watki, _ram: self.rezerwuj_od_razu(watki as u64 * na_watek, st) }
    }
    fn zmien_pilne(&self, wiecej: bool) {
        let mut n = zablokuj(&self.pilne);
        *n = if wiecej { *n + 1 } else { *n - 1 };
        if *n == wiecej as u32 {
            self.zrodlo.pilnie(wiecej);
        }
    }

    /// Obniża priorytet procesu do IDLE i uruchamia pomiar co 200 ms.
    /// `budzet_ram`: limit użytkownika w bajtach, `None` = automatycznie.
    pub fn start(budzet_ram: Option<u64>) -> Arc<Regulator> {
        let watki = std::thread::available_parallelism().map_or(1, |n| n.get());
        Regulator::start_z(Box::new(System::nowy()), watki as u32, budzet_ram, TAKT)
    }

    fn start_z(zrodlo: Box<dyn Zrodlo>, watki_max: u32, budzet_staly: Option<u64>, takt: Duration) -> Arc<Regulator> {
        let r = Arc::new(Regulator {
            konfig: Konfig { watki_max, budzet_staly },
            zrodlo,
            miejsca: Miejsca::nowe(watki_max),
            ram: Default::default(),
            stan: Mutex::default(),
            pomiar: OnceLock::new(),
            pilne: Mutex::default(),
        });
        // Budżet i stan muszą być znane przed pierwszą rezerwacją. CPU zmierzy pierwszy takt.
        let p = Pomiar { ram: r.zrodlo.pamiec(), ..Default::default() };
        let (_, d) = decyduj(&r.konfig, &Default::default(), &p, &Popyt::default());
        r.ram.budzet.store(d.budzet, Relaxed);
        r.zapisz_stan(&p, &d, &Popyt::default(), 0);

        let slaby = Arc::downgrade(&r);
        let watek = std::thread::Builder::new().name("regulator".into()).spawn(move || {
            if let Some(r) = slaby.upgrade() {
                r.zrodlo.watek_pomiaru();
            }
            let mut pamiec = decyzja::Pamiec::default();
            let mut popyt = Popyt::default();
            let mut obsada = Obsada::default();
            let mut oszczednie = None;
            loop {
                // park_timeout budzi się też bez powodu, czasem setki razy z rzędu,
                // a od długości taktu zależą wszystkie progi czasowe
                let termin = Instant::now() + takt;
                while let Some(zostalo) = termin.checked_duration_since(Instant::now()).filter(|z| !z.is_zero()) {
                    if slaby.strong_count() == 0 {
                        return;
                    }
                    std::thread::park_timeout(zostalo);
                }
                let Some(r) = slaby.upgrade() else { break };
                let p = r.zrodlo.pomiar();
                if let Some(ram) = r.popyt_ram() {
                    popyt = ram;
                }
                popyt.watki = obsada.pracuje + obsada.czeka;
                popyt.wstrzymane |= obsada.pauza > 0;
                let (nowa, d) = decyduj(&r.konfig, &pamiec, &p, &popyt);
                pamiec = nowa;
                // najpierw limity (bez blokad), potem porządki
                r.miejsca.limit.store(d.watki, Relaxed);
                r.miejsca.promil.store(d.promil, Relaxed);
                r.ram.budzet.store(d.budzet, Relaxed);
                let nr = r.miejsca.takt.fetch_add(1, Relaxed) + 1;
                let bezruch = nr.saturating_sub(r.miejsca.ruch.load(Relaxed)) >= ZASTOJ;
                r.ram.zastoj.store(popyt.ktos_czeka && bezruch && p.cpu_my < 3.0, Relaxed);
                let eko = d.oszczednie && sprobuj(&r.pilne).is_none_or(|n| *n == 0);
                if oszczednie != Some(eko) {
                    r.zrodlo.oszczednie(eko);
                    oszczednie = Some(eko);
                }
                if let Some(o) = r.miejsca.takt() {
                    obsada = o;
                }
                r.takt_ram();
                r.zapisz_stan(&p, &d, &popyt, obsada.pracuje);
            }
        });
        // Bez wątku pomiaru (skrajny brak zasobów) zostają limity ze startu i priorytet IDLE.
        if let Ok(w) = watek {
            let _ = r.pomiar.set(w.thread().clone());
        }
        r
    }

    fn zapisz_stan(&self, p: &Pomiar, d: &Decyzja, popyt: &Popyt, aktywne: u32) {
        let Some(mut s) = sprobuj(&self.stan) else { return };
        *s = Stan {
            bieg: d.bieg,
            procent: d.procent,
            powod: d.powod.clone(),
            cpu_inne: p.cpu_inne.round() as u8,
            cpu_my: p.cpu_my.round() as u8,
            ram_wolny: p.ram.wolny,
            ram_calosc: p.ram.calosc,
            ram_budzet: d.budzet,
            ram_zajety: popyt.ram_zajety,
            watki_aktywne: aktywne,
            watki_max: self.konfig.watki_max,
            bateria: p.bateria.is_some(),
        };
    }

    /// Tyle wątków roboczych ma utworzyć rdzeń (rdzenie logiczne).
    pub fn watki(&self) -> usize {
        self.konfig.watki_max as usize
    }

    /// Wołana co ok. 64 KB pracy. Śpi podczas pauzy i gdy trzeba zwolnić; `false` = anulowano.
    pub fn bramka(&self, st: &Sterowanie) -> bool {
        if st.0.pilne.load(Relaxed) {
            self.miejsca.odnotuj_ruch();
            while st.wstrzymane() && !st.anulowane() {
                std::thread::sleep(miejsca::DRZEMKA);
            }
            return !st.anulowane();
        }
        self.miejsca.bramka(st)
    }

    pub fn stan(&self) -> Stan {
        zablokuj(&self.stan).clone()
    }
}

impl Drop for Regulator {
    fn drop(&mut self) {
        // budzi wątek pomiaru, który nie znajdzie już regulatora i się skończy
        if let Some(w) = self.pomiar.get() {
            w.unpark();
        }
    }
}

/// Panika innego wątku nie psuje tych danych, więc zatrucie blokady pomijamy.
fn zablokuj<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Dla wątku pomiaru: wątek roboczy IDLE mógł zostać wywłaszczony z blokadą w ręku,
/// a pomiar nie może wtedy stanąć.
fn sprobuj<T>(m: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    for _ in 0..5 {
        match m.try_lock() {
            Ok(g) => return Some(g),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    None
}
