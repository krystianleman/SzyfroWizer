//! Pomiary do pokazania w oknie: CPU, RAM, karta graficzna i najbardziej zajęty dysk.
//! Próbka co sekundę, wynik to średnia krocząca z 5 s. Regulator z tego nie korzysta:
//! liczbę wątków dobiera nadal co 200 ms z własnych pomiarów.
use crate::windows::{liczniki, wazny_watek, Liczniki, Pdh};
use crate::Stan;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::time::Duration;

pub const CO_ILE: Duration = Duration::from_secs(1);
/// ile ostatnich próbek wchodzi do średniej
const OKNO: usize = 5;
/// inny dysk zastępuje pokazywany dopiero, gdy jest wyraźnie bardziej zajęty (punkty procentowe)
const PRZEWAGA: f64 = 10.0;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct DyskTeraz {
    /// litery woluminów, np. „F:”, a bez liter numer dysku
    pub nazwa: String,
    pub procent: u8,
    /// odczyt i zapis razem, bajty na sekundę
    pub szybkosc: u64,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Odczyt {
    /// moc regulatora, ta sama co `Stan::procent`, ale uśredniona
    pub moc: u8,
    pub cpu_my: u8,
    pub cpu_inne: u8,
    pub ram_zajety: u64,
    pub ram_wolny: u64,
    pub ram_calosc: u64,
    /// `None`: brak karty, sterownika albo licznika
    pub gpu: Option<u8>,
    pub dysk: Option<DyskTeraz>,
}

/// Ostatnie próbki jednej wartości.
#[derive(Default)]
struct Srednia(VecDeque<f64>);

impl Srednia {
    fn dodaj(&mut self, x: f64) -> f64 {
        if self.0.len() == OKNO {
            self.0.pop_front();
        }
        self.0.push_back(x);
        self.0.iter().sum::<f64>() / self.0.len() as f64
    }
}

/// Obciążenie karty jak w Menedżerze zadań: najbardziej zajęty silnik, a w nim suma wszystkich programów.
/// Nazwa: `pid_12_luid_0x0_0x1_phys_0_eng_3_engtype_3D`.
fn gpu(wartosci: &[(String, f64)]) -> f64 {
    let mut silniki: HashMap<&str, f64> = HashMap::new();
    for (n, v) in wartosci {
        *silniki.entry(n.find("_luid_").map_or(n.as_str(), |i| &n[i..])).or_default() += v.max(0.0);
    }
    silniki.into_values().fold(0.0, f64::max).min(100.0)
}

/// „1 D: E:” -> „D: E:”, „2” -> „2”
fn litery(n: &str) -> &str {
    n.split_once(' ').map_or(n, |x| x.1)
}

#[derive(Default)]
struct Dyski {
    /// nazwa -> (zajętość w %, bajty na sekundę)
    znane: HashMap<String, (Srednia, Srednia)>,
    pokazywany: String,
}

impl Dyski {
    fn probka(&mut self, wolne: &[(String, f64)], bajty: &[(String, f64)]) -> Option<DyskTeraz> {
        self.znane.retain(|n, _| wolne.iter().any(|x| x.0 == *n)); // odłączony dysk
        let mut teraz = vec![];
        for (n, bezczynny) in wolne.iter().filter(|x| x.0 != "_Total") {
            let b = bajty.iter().find(|x| x.0 == *n).map_or(0.0, |x| x.1);
            let s = self.znane.entry(n.clone()).or_default();
            teraz.push((n, s.0.dodaj((100.0 - bezczynny).clamp(0.0, 100.0)), s.1.dodaj(b.max(0.0))));
        }
        teraz.sort_by(|a, b| a.0.cmp(b.0)); // przy remisie zawsze ten sam
        let naj = teraz.iter().fold(None, |m: Option<&(&String, f64, f64)>, x| if m.is_some_and(|m| m.1 >= x.1) { m } else { Some(x) })?;
        let w = teraz.iter().find(|x| *x.0 == self.pokazywany && x.1 + PRZEWAGA > naj.1).unwrap_or(naj);
        self.pokazywany = w.0.clone();
        Some(DyskTeraz { nazwa: litery(w.0).into(), procent: w.1.round() as u8, szybkosc: w.2 as u64 })
    }
}

/// Procent (nasz, innych) między dwoma odczytami liczników, które tylko rosną.
fn cpu(od: Liczniki, doo: Liczniki) -> (f64, f64) {
    let calosc = doo.calosc.saturating_sub(od.calosc) as f64;
    if calosc <= 0.0 {
        return (0.0, 0.0);
    }
    let zajete = calosc - doo.bezczynny.saturating_sub(od.bezczynny) as f64;
    let my = doo.my.saturating_sub(od.my) as f64;
    ((100.0 * my / calosc).clamp(0.0, 100.0), (100.0 * (zajete - my) / calosc).clamp(0.0, 100.0))
}

/// Tworzyć i używać w jednym, osobnym wątku.
pub struct Mierniki {
    pdh: Option<Pdh>,
    /// liczniki sprzed 0-5 s: różnica skrajnych to od razu średnia z całego okna
    cpu: VecDeque<Liczniki>,
    moc: Srednia,
    ram_zajety: Srednia,
    ram_wolny: Srednia,
    gpu: Srednia,
    dyski: Dyski,
}

impl Mierniki {
    pub fn nowe() -> Mierniki {
        wazny_watek();
        Mierniki {
            pdh: Pdh::nowe(&[r"\GPU Engine(*)\Utilization Percentage", r"\PhysicalDisk(*)\% Idle Time", r"\PhysicalDisk(*)\Disk Bytes/sec"]),
            cpu: liczniki().into_iter().collect(),
            moc: Srednia::default(),
            ram_zajety: Srednia::default(),
            ram_wolny: Srednia::default(),
            gpu: Srednia::default(),
            dyski: Dyski::default(),
        }
    }

    /// Wołane co `CO_ILE`.
    pub fn probka(&mut self, stan: &Stan) -> Odczyt {
        if let Some(l) = liczniki() {
            self.cpu.push_back(l);
            if self.cpu.len() > OKNO + 1 {
                self.cpu.pop_front();
            }
        }
        let (my, inne) = self.cpu.front().zip(self.cpu.back()).map_or((0.0, 0.0), |(a, b)| cpu(*a, *b));
        let mut w = Odczyt {
            moc: self.moc.dodaj(stan.procent as f64).round() as u8,
            cpu_my: my.round() as u8,
            cpu_inne: inne.round() as u8,
            ram_zajety: self.ram_zajety.dodaj(stan.ram_zajety as f64) as u64,
            ram_wolny: self.ram_wolny.dodaj(stan.ram_wolny as f64) as u64,
            ram_calosc: stan.ram_calosc,
            ..Default::default()
        };
        if let Some(p) = self.pdh.as_mut().and_then(|p| p.zbierz().then_some(p)) {
            w.gpu = p.wartosci(0).filter(|x| !x.is_empty()).map(|x| self.gpu.dodaj(gpu(&x)).round() as u8);
            if let (Some(wolne), Some(bajty)) = (p.wartosci(1), p.wartosci(2)) {
                w.dysk = self.dyski.probka(&wolne, &bajty);
            }
        }
        w
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    fn s(x: &[(&str, f64)]) -> Vec<(String, f64)> {
        x.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    }

    #[test]
    fn srednia_z_pieciu_ostatnich() {
        let mut a = Srednia::default();
        assert_eq!(a.dodaj(10.0), 10.0);
        assert_eq!(a.dodaj(20.0), 15.0);
        for _ in 0..5 {
            a.dodaj(0.0);
        }
        // skok z 0 na 100 rozkłada się na pięć równych kroków
        assert_eq!([100.0; 6].map(|x| a.dodaj(x)), [20.0, 40.0, 60.0, 80.0, 100.0, 100.0]);
    }

    #[test]
    fn cpu_z_licznikow() {
        let l = |bezczynny, calosc, my| Liczniki { bezczynny, calosc, my };
        assert_eq!(cpu(l(100, 1000, 50), l(600, 2000, 350)), (30.0, 20.0));
        assert_eq!(cpu(l(1, 1, 1), l(1, 1, 1)), (0.0, 0.0));
    }

    #[test]
    fn gpu_najbardziej_zajety_silnik() {
        let w = s(&[
            ("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 20.0), ("pid_2_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 15.0),
            ("pid_1_luid_0x0_0x1_phys_0_eng_1_engtype_Copy", 30.0), ("pid_2_luid_0x0_0x2_phys_0_eng_0_engtype_3D", 5.0),
        ]);
        assert_eq!(gpu(&w), 35.0);
        assert_eq!(gpu(&s(&[("pid_1_luid_a", 80.0), ("pid_2_luid_a", 80.0)])), 100.0);
        assert_eq!(gpu(&[]), 0.0);
    }

    #[test]
    fn pokazuje_najbardziej_zajety_dysk_bez_skakania() {
        let mut d = Dyski::default();
        let b = s(&[("0 C:", 1e6), ("1 D: E:", 5e6), ("_Total", 6e6)]);
        let mut p = |c: f64, e: f64| d.probka(&s(&[("0 C:", 100.0 - c), ("1 D: E:", 100.0 - e), ("_Total", 0.0)]), &b).unwrap();
        assert_eq!(p(10.0, 60.0), DyskTeraz { nazwa: "D: E:".into(), procent: 60, szybkosc: 5_000_000 });
        // drobna przewaga nie zmienia dysku, wyraźna tak
        assert!((0..6).all(|_| p(65.0, 60.0).nazwa == "D: E:"));
        assert_eq!((0..6).map(|_| p(95.0, 60.0)).last().unwrap(), DyskTeraz { nazwa: "C:".into(), procent: 95, szybkosc: 1_000_000 });
        // odłączony dysk znika
        assert_eq!(d.probka(&s(&[("1 D: E:", 90.0)]), &b).unwrap().nazwa, "D: E:");
        assert_eq!(d.probka(&[], &[]), None);
        assert_eq!(litery("2"), "2");
    }

    #[test]
    fn prawdziwe_liczniki() {
        let mut m = Mierniki::nowe();
        let stan = Stan { procent: 50, ram_calosc: 100, ram_wolny: 40, ..Default::default() };
        let mut w = m.probka(&stan);
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(300));
            let t = std::time::Instant::now();
            w = m.probka(&stan);
            println!("{:?} {w:?}", t.elapsed());
        }
        assert_eq!((w.moc, w.ram_wolny, w.ram_calosc), (50, 40, 100));
        assert!(w.cpu_my as u32 + w.cpu_inne as u32 <= 101);
        let d = w.dysk.expect("licznik dysku jest w każdym Windows");
        assert!(d.procent <= 100 && !d.nazwa.is_empty() && d.nazwa != "_Total");
        assert!(w.gpu.is_none_or(|g| g <= 100));
    }
}
