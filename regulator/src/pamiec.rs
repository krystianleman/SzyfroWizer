//! Rezerwacje RAM: kolejka według zgłoszeń, budżet i wyjścia awaryjne z zastoju.
use crate::decyzja::{naprawde_wolne, rezerwa, Popyt};
use crate::miejsca::DRZEMKA;
use crate::{zablokuj, Regulator, Sterowanie};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};

struct Zgloszenie {
    nr: u64,
    bajty: u64,
    st: Sterowanie,
}

#[derive(Default)]
struct Ksiega {
    numer: u64,
    przyznane: HashMap<u64, (u64, Sterowanie)>,
    kolejka: VecDeque<Zgloszenie>,
}

impl Ksiega {
    /// (razem, bez zadań wstrzymanych)
    fn sumy(&self) -> (u64, u64) {
        self.przyznane.values().fold((0, 0), |(r, c), (b, st)| {
            (r.saturating_add(*b), if st.wstrzymane() { c } else { c.saturating_add(*b) })
        })
    }
}

#[derive(Default)]
pub(crate) struct Ram {
    ksiega: Mutex<Ksiega>,
    zmiana: Condvar,
    pub budzet: AtomicU64,
    /// nikt od 10 s się nie rusza, a ktoś czeka: wolno wpuścić jednego ponad budżet
    pub zastoj: AtomicBool,
}

/// Przyznana pamięć; `Drop` ją oddaje.
pub struct Rezerwacja {
    regulator: Arc<Regulator>,
    nr: u64,
    bajty: u64,
}

impl Rezerwacja {
    pub fn bajty(&self) -> u64 {
        self.bajty
    }
}

impl Drop for Rezerwacja {
    fn drop(&mut self) {
        let mut k = zablokuj(&self.regulator.ram.ksiega);
        k.przyznane.remove(&self.nr);
        self.regulator.miejsca.odnotuj_ruch();
        self.regulator.rozdziel(&mut k);
    }
}

impl Regulator {
    /// Czeka na budżet pamięci; `None` = anulowano.
    /// Wątek nie powinien prosić o drugą rezerwację, trzymając pierwszą.
    pub fn rezerwuj(self: &Arc<Self>, bajty: u64, st: &Sterowanie) -> Option<Rezerwacja> {
        if st.anulowane() {
            return None;
        }
        let mut k = zablokuj(&self.ram.ksiega);
        k.numer += 1;
        let nr = k.numer;
        k.kolejka.push_back(Zgloszenie { nr, bajty, st: st.clone() });
        self.rozdziel(&mut k);
        if !k.przyznane.contains_key(&nr) {
            // czekający na pamięć nie blokuje miejsca pracy
            drop(k);
            self.miejsca.oddaj();
            st.zmien_czekajacych(true);
            k = zablokuj(&self.ram.ksiega);
            while !k.przyznane.contains_key(&nr) && !st.anulowane() {
                k = self.ram.zmiana.wait_timeout(k, DRZEMKA).unwrap_or_else(|e| e.into_inner()).0;
                self.rozdziel(&mut k);
            }
            st.zmien_czekajacych(false);
        }
        if st.anulowane() {
            k.kolejka.retain(|z| z.nr != nr);
            k.przyznane.remove(&nr);
            self.rozdziel(&mut k);
            return None;
        }
        Some(Rezerwacja { regulator: self.clone(), nr, bajty })
    }

    /// Bez kolejki i ponad budżet: pozostałe zadania dostaną w tym czasie odpowiednio mniej.
    pub(crate) fn rezerwuj_od_razu(self: &Arc<Self>, bajty: u64, st: &Sterowanie) -> Rezerwacja {
        let mut k = zablokuj(&self.ram.ksiega);
        k.numer += 1;
        let nr = k.numer;
        k.przyznane.insert(nr, (bajty, st.clone()));
        Rezerwacja { regulator: self.clone(), nr, bajty }
    }

    /// Przyznaje pamięć po kolei. Wstrzymani i anulowani nie blokują kolejki.
    fn rozdziel(&self, k: &mut Ksiega) {
        let mut i = 0;
        let mut nowi = false;
        while let Some(z) = k.kolejka.get(i) {
            if z.st.wstrzymane() || z.st.anulowane() {
                i += 1;
                continue;
            }
            let (razem, czynne) = k.sumy();
            // Trzymają tylko wstrzymani (albo nikt): budżet się sam nie zwolni,
            // więc wystarczy, że pamięć fizycznie jest.
            let awaryjnie = czynne == 0 || self.ram.zastoj.load(Relaxed);
            if razem.saturating_add(z.bajty) <= self.ram.budzet.load(Relaxed) || (awaryjnie && self.fizycznie(z.bajty, razem)) {
                if let Some(z) = k.kolejka.remove(i) {
                    k.przyznane.insert(z.nr, (z.bajty, z.st));
                }
                self.ram.zastoj.store(false, Relaxed);
                self.miejsca.odnotuj_ruch();
                nowi = true;
            } else if awaryjnie {
                i += 1; // ten się teraz nie zmieści w ogóle, mniejszy może tak
            } else {
                break; // pierwszy w kolejce czeka na zwrot pamięci, nikt go nie wyprzedza
            }
        }
        if nowi {
            self.ram.zmiana.notify_all();
        }
    }

    /// Czy pamięć naprawdę jest teraz wolna, z ćwiartką rezerwy systemu na zapas.
    fn fizycznie(&self, bajty: u64, zajety: u64) -> bool {
        let r = self.zrodlo.pamiec();
        naprawde_wolne(&r, zajety) >= bajty.saturating_add(rezerwa(r.calosc) / 4)
    }

    /// `None`, gdy blokada jest chwilowo zajęta.
    pub(crate) fn popyt_ram(&self) -> Option<Popyt> {
        let k = crate::sprobuj(&self.ram.ksiega)?;
        let (ram_zajety, ram_czynny) = k.sumy();
        let mut p = Popyt { ram_zajety, ram_czynny, wstrzymane: ram_zajety > ram_czynny, ..Default::default() };
        for z in k.kolejka.iter().filter(|z| !z.st.anulowane()) {
            if z.st.wstrzymane() {
                p.wstrzymane = true;
            } else {
                p.ktos_czeka = true;
                p.ram_czeka = p.ram_czeka.saturating_add(z.bajty);
            }
        }
        Some(p)
    }

    pub(crate) fn takt_ram(&self) {
        if let Some(mut k) = crate::sprobuj(&self.ram.ksiega) {
            self.rozdziel(&mut k);
        }
    }
}
