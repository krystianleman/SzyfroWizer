//! Tryb `serwer`: wiersze JSON na wejściu i wyjściu, wiele zadań naraz.
use crate::czas::{Czas, Probka};
use crate::kolejka;
use crate::polecenia::{wykonaj, Pamiec, Polecenie};
use rdzen::{Praca, ANULOWANO};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Ile ciężkich zadań naraz; o podziale procesora i tak decyduje regulator.
const NARAZ: usize = 3;

struct Zadanie {
    p: Polecenie,
    praca: Praca,
    pomiar: Pomiar,
}
#[derive(Default)]
struct Pomiar {
    /// początek całego zadania
    start: Option<Instant>,
    czas: Czas,
    etap: String,
    kiedy: Option<Instant>,
    bylo: u64,
    szybkosc: f64,
    dysk: u64,
    cpu: u64,
}
#[derive(Default)]
struct Kolejka {
    czekaja: Vec<Zadanie>,
    trwaja: HashMap<String, Zadanie>,
    /// grupa -> ile naraz (None: jeszcze nie oceniona)
    grupy: HashMap<String, Option<usize>>,
    /// ile zadań grupy już przyszło, razem z anulowanymi
    przyszlo: HashMap<String, usize>,
    koniec: bool,
}

struct Serwer {
    k: Mutex<Kolejka>,
    zmiana: Condvar,
    reg: Arc<regulator::Regulator>,
    pam: Pamiec,
}

fn wypisz(v: Value) {
    let mut o = std::io::stdout().lock();
    // zamknięte okno nie przerywa zadań
    let _ = writeln!(o, "{v}").and_then(|_| o.flush());
}

fn ciezkie(c: &str) -> bool {
    matches!(c, "spakuj" | "zaszyfruj" | "rozpakuj" | "odszyfruj" | "sprawdz" | "napraw" | "zamek_dodaj" | "zamek_usun" | "zmien_haslo" | "harmonogram_uruchom")
}

pub fn wynik_json(id: &str, w: Result<Value, String>) -> Value {
    match w {
        Ok(v) => json!({"typ": "koniec", "id": id, "ok": true, "wynik": v}),
        Err(e) => {
            let anul = e.contains(ANULOWANO);
            let haslo = e.starts_with("HASLO:");
            let e = e.trim_start_matches("HASLO:").trim();
            json!({"typ": "koniec", "id": id, "ok": false, "blad": if anul { "anulowano" } else { e }, "haslo": haslo, "anulowane": anul})
        }
    }
}

impl Serwer {
    /// Uruchamia czekające zadania, na które jest miejsce.
    fn planuj(self: &Arc<Self>) {
        let mut k = self.k.lock().unwrap();
        let mut i = 0;
        while i < k.czekaja.len() {
            let g = k.czekaja[i].p.grupa.clone();
            let limit_g = if g.is_empty() { Some(usize::MAX) } else { k.grupy.get(&g).copied().flatten() };
            let w_grupie = k.trwaja.values().filter(|z| !g.is_empty() && z.p.grupa == g).count();
            let limit = limit_g.filter(|n| *n < 64).unwrap_or(0).max(NARAZ);
            if limit_g.is_none_or(|n| w_grupie >= n) || k.trwaja.len() >= limit {
                i += 1;
                continue;
            }
            let z = k.czekaja.remove(i);
            let (p, praca) = (z.p.clone(), z.praca.clone());
            k.trwaja.insert(p.id.clone(), z);
            let s = self.clone();
            std::thread::spawn(move || {
                let w = s.wykonaj(&p, &praca);
                s.k.lock().unwrap().trwaja.remove(&p.id);
                wypisz(wynik_json(&p.id, w));
                s.planuj();
                s.zmiana.notify_all();
            });
        }
    }
    fn wykonaj(&self, p: &Polecenie, praca: &Praca) -> Result<Value, String> {
        let w = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wykonaj(p, praca, &self.pam)));
        let w = w.unwrap_or_else(|_| Err("wewnętrzny błąd programu".into()));
        if w.is_err() && praca.st.anulowane() { Err(ANULOWANO.into()) } else { w }
    }

    fn ocen_grupe(self: &Arc<Self>, g: String, zad: Vec<Polecenie>) {
        let s = self.clone();
        std::thread::spawn(move || {
            let talerz = zad.iter().any(|p| crate::system::talerzowy(Path::new(&p.archiwum)) || crate::system::talerzowy(Path::new(&p.cel)));
            let koszty: Vec<_> = std::thread::scope(|sc| {
                let w: Vec<_> = zad.iter().map(|p| sc.spawn(move || kolejka::koszt(p, talerz))).collect();
                w.into_iter().map(|h| h.join().unwrap_or(kolejka::Koszt { cpu: 0.0, watki: 1.0, dysk: 0.0, ram: 0 })).collect()
            });
            // wątki SMT liczą się za część rdzenia
            let d = kolejka::wybierz(&koszty, s.reg.watki() as f64 * 0.65, s.reg.stan().ram_budzet, talerz);
            wypisz(json!({"typ": "kolejka", "grupa": g, "tryb": if d.naraz > 1 { "rownolegle" } else { "po_kolei" }, "naraz": d.naraz,
                "czas": d.czas, "czas_drugi": d.drugi, "powod": d.powod}));
            s.k.lock().unwrap().grupy.insert(g, Some(d.naraz));
            s.planuj();
        });
    }

    fn przyjmij(self: &Arc<Self>, p: Polecenie) {
        let praca = Praca::nowa(self.reg.clone());
        if !ciezkie(&p.cmd) {
            // zapytania i ustawienia poza kolejką; prognozę można anulować przez id
            let s = self.clone();
            s.k.lock().unwrap().trwaja.insert(format!("?{}", p.id), Zadanie { p: Polecenie { grupa: String::new(), ..p.clone() }, praca: praca.clone(), pomiar: Default::default() });
            std::thread::spawn(move || {
                let w = s.wykonaj(&p, &praca);
                s.k.lock().unwrap().trwaja.remove(&format!("?{}", p.id));
                wypisz(wynik_json(&p.id, w));
                s.planuj();
                s.zmiana.notify_all();
            });
            return;
        }
        let g = p.grupa.clone();
        let mut k = self.k.lock().unwrap();
        k.czekaja.push(Zadanie { praca, pomiar: Default::default(), p: p.clone() });
        let mut ocen = None;
        if !g.is_empty() && !k.grupy.get(&g).is_some_and(|x| x.is_some()) {
            k.grupy.insert(g.clone(), None);
            let ile = k.przyszlo.entry(g.clone()).or_default();
            *ile += 1;
            let komplet = *ile >= p.grupa_ile;
            let zad: Vec<Polecenie> = k.czekaja.iter().filter(|z| z.p.grupa == g).map(|z| z.p.clone()).collect();
            if komplet {
                ocen = Some(zad);
            }
        }
        drop(k);
        match ocen {
            Some(z) => self.ocen_grupe(g, z),
            None => self.planuj(),
        }
    }

    fn steruj(self: &Arc<Self>, p: &Polecenie) {
        let mut k = self.k.lock().unwrap();
        let mut anulowane_w_kolejce = false;
        if p.cmd == "kolejnosc" {
            k.czekaja.sort_by_key(|z| p.ids.iter().position(|i| *i == z.p.id).unwrap_or(usize::MAX));
        } else {
            let z = k.trwaja.get(&p.id).or_else(|| k.trwaja.get(&format!("?{}", p.id))).or_else(|| k.czekaja.iter().find(|z| z.p.id == p.id));
            if let Some(z) = z {
                match p.cmd.as_str() {
                    "pauza" => z.praca.st.pauzuj(),
                    "wznow" => z.praca.st.wznow(),
                    _ => z.praca.st.anuluj(),
                }
            }
            if p.cmd == "anuluj" {
                if let Some(i) = k.czekaja.iter().position(|z| z.p.id == p.id) {
                    k.czekaja.remove(i);
                    anulowane_w_kolejce = true;
                }
            }
        }
        drop(k);
        if anulowane_w_kolejce {
            wypisz(wynik_json(&p.id, Err(ANULOWANO.into())));
            self.zmiana.notify_all();
        }
    }

    fn raportuj(&self, nr: u64) {
        if nr % 2 == 0 {
            if let Ok(mut v) = serde_json::to_value(self.reg.stan()) {
                v["typ"] = "stan".into();
                wypisz(v);
            }
        }
        let stan = self.reg.stan();
        let mut wiersze = vec![];
        let mut k = self.k.lock().unwrap();
        for z in k.trwaja.values_mut().filter(|z| ciezkie(&z.p.cmd)) {
            wiersze.push(postep(z, &stan));
        }
        if nr % 4 == 0 {
            for z in &k.czekaja {
                let powod = match k.grupy.get(&z.p.grupa) {
                    Some(None) => "oceniam najszybszą kolejność",
                    Some(Some(1)) => "czeka na poprzednie archiwum",
                    _ => "czeka w kolejce",
                };
                wiersze.push(json!({"typ": "czeka", "id": z.p.id, "powod": powod}));
            }
        }
        drop(k);
        wiersze.into_iter().for_each(wypisz);
    }
}

fn postep(z: &mut Zadanie, stan: &regulator::Stan) -> Value {
    let (po, m) = (&z.praca.postep, &mut z.pomiar);
    let (etap, plik) = po.opis();
    let (zr, wsz) = (po.zrobione.load(Relaxed), po.wszystko.load(Relaxed));
    let teraz = Instant::now();
    let start = *m.start.get_or_insert(teraz);
    let czeka = z.praca.st.czeka_na_pamiec();
    let zostalo = m.czas.licz(
        Probka {
            teraz: (teraz - start).as_secs_f64(), etap: etap.clone(), zrobione: zr, wszystko: wsz, wynik: po.wynik.load(Relaxed), zapisane: po.zapisane.load(Relaxed),
            stoi: czeka || z.praca.st.wstrzymane(), cpu: po.czas_cpu.load(Relaxed) as f64 / 1e6, liczylo: po.liczylo.load(Relaxed),
            ram_wolny: stan.ram_wolny, ram_calosc: stan.ram_calosc,
        },
        po.plan(),
    );
    if czeka {
        m.kiedy = None;
        return json!({"typ": "czeka", "id": z.p.id, "powod": "czeka na wolną pamięć"});
    }
    if etap != m.etap {
        (m.etap, m.kiedy, m.szybkosc) = (etap.clone(), None, 0.0);
    }
    let (dysk, cpu) = (po.czas_dysku.load(Relaxed), po.czas_cpu.load(Relaxed));
    if let Some(k) = m.kiedy.filter(|_| !z.praca.st.wstrzymane()) {
        let dt = (teraz - k).as_secs_f64().max(0.01);
        let v = zr.saturating_sub(m.bylo) as f64 / dt;
        let a = (dt / 4.0).min(1.0);
        m.szybkosc = if m.szybkosc == 0.0 { v } else { m.szybkosc * (1.0 - a) + v * a };
    }
    let waskie = if dysk.saturating_sub(m.dysk) > cpu.saturating_sub(m.cpu) { "dysk" } else { "CPU" };
    (m.kiedy, m.bylo, m.dysk, m.cpu) = (Some(teraz), zr, dysk, cpu);
    let mut w = json!({"typ": "postep", "id": z.p.id, "etap": etap, "zrobione": zr.min(wsz.max(zr)), "wszystko": wsz, "szybkosc": m.szybkosc,
        "waskie": waskie, "plik": plik, "wynik_dotad": po.wynik.load(Relaxed)});
    // razem z przerwami, tak jak czas podany po zakończeniu
    w["trwa"] = json!((teraz - start).as_secs_f64());
    if let Some(s) = zostalo {
        w["zostalo"] = json!(s);
    }
    w
}

pub fn uruchom() {
    let ram = std::env::var("SZW_RAM_MB").ok().and_then(|v| v.parse::<u64>().ok()).map(|m| m << 20);
    let s = Arc::new(Serwer { k: Default::default(), zmiana: Condvar::new(), reg: regulator::Regulator::start(ram), pam: Pamiec::wczytaj() });
    wypisz(json!({"typ": "gotowy", "wersja": crate::WERSJA}));
    let s2 = s.clone();
    // osobny wątek: pierwszy odczyt liczników Windows trwa, a postęp zadań nie może na niego czekać
    std::thread::spawn(move || {
        let mut m = regulator::Mierniki::nowe();
        loop {
            std::thread::sleep(regulator::CO_ILE);
            if let Ok(mut v) = serde_json::to_value(m.probka(&s2.reg.stan())) {
                v["typ"] = "mierniki".into();
                wypisz(v);
            }
        }
    });
    let s2 = s.clone();
    std::thread::spawn(move || {
        for nr in 0.. {
            std::thread::sleep(Duration::from_millis(250));
            s2.raportuj(nr);
        }
    });
    for w in std::io::stdin().lock().split(b'\n') {
        let Ok(w) = w else { break };
        if w.iter().all(|b| b.is_ascii_whitespace()) {
            continue;
        }
        match serde_json::from_slice::<Polecenie>(&w) {
            Ok(p) if matches!(p.cmd.as_str(), "pauza" | "wznow" | "anuluj" | "kolejnosc") => s.steruj(&p),
            Ok(p) => s.przyjmij(p),
            Err(e) => wypisz(json!({"typ": "blad", "blad": format!("nieczytelne polecenie: {e}")})),
        }
    }
    // okno zniknęło: grupy niepełne już się nie dopełnią, wstrzymane zadania wznawiamy i kończymy
    let mut k = s.k.lock().unwrap();
    k.koniec = true;
    k.grupy.values_mut().for_each(|g| { g.get_or_insert(1); });
    k.trwaja.values().chain(&k.czekaja).for_each(|z| z.praca.st.wznow());
    drop(k);
    s.planuj();
    let k = s.k.lock().unwrap();
    drop(s.zmiana.wait_while(k, |k| !k.trwaja.is_empty() || !k.czekaja.is_empty()));
}
