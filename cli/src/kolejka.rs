//! Kilka archiwów naraz: program sam ocenia, czy szybciej równolegle, czy po kolei.
use crate::polecenia::{to_szw, Polecenie};
use obce::Format;
use rdzen::format::Archiwum;
use std::path::Path;

/// Koszt rozpakowania jednego archiwum.
#[derive(Clone, Copy, Debug)]
pub struct Koszt {
    /// sekundy pracy jednego wątku
    pub cpu: f64,
    /// ile wątków to archiwum umie zająć samo
    pub watki: f64,
    /// sekundy pracy dysku
    pub dysk: f64,
    pub ram: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decyzja {
    pub naraz: usize,
    pub czas: f64,
    pub drugi: f64,
    pub powod: String,
}

/// Czysta decyzja, bez dotykania plików (łatwa do sprawdzenia testem).
pub fn wybierz(k: &[Koszt], rdzenie: f64, ram: u64, talerz: bool) -> Decyzja {
    let sam = |x: &Koszt| (x.cpu / x.watki.min(rdzenie).max(1.0)).max(x.dysk);
    let po_kolei: f64 = k.iter().map(sam).sum();
    let mut kolejnosc: Vec<&Koszt> = k.iter().collect();
    kolejnosc.sort_by(|a, b| sam(b).total_cmp(&sam(a)));
    let mut najl = (1, po_kolei);
    for n in 2..=k.len() {
        // w pamięci muszą się zmieścić n największych naraz
        let mut r: Vec<u64> = k.iter().map(|x| x.ram).collect();
        r.sort_unstable_by(|a, b| b.cmp(a));
        if r[..n].iter().sum::<u64>() > ram {
            break;
        }
        // n torów: następne archiwum trafia tam, gdzie najwcześniej wolne
        let mut tory = vec![0.0f64; n];
        for x in &kolejnosc {
            let t = tory.iter_mut().min_by(|a, b| a.total_cmp(b)).unwrap();
            *t += sam(x);
        }
        let najdluzszy = tory.into_iter().fold(0.0, f64::max);
        let cpu = k.iter().map(|x| x.cpu).sum::<f64>() / rdzenie;
        // talerz: głowica skacze między plikami; SSD: niewielka strata
        let dysk = k.iter().map(|x| x.dysk).sum::<f64>() * if talerz { 1.0 + 0.8 * (n - 1) as f64 } else { 1.02 };
        let t = najdluzszy.max(cpu).max(dysk);
        if t < najl.1 * 0.97 {
            najl = (n, t);
        }
    }
    // różnica w granicach błędu szacunku: po kolei, bo pierwsze pliki są gotowe wcześniej
    if najl.0 > 1 && najl.1 < po_kolei * 0.9 {
        let powod = if k.iter().all(|x| x.watki < 2.0) { "pojedyncze archiwum zajmuje jeden rdzeń" } else { "pojedyncze archiwum nie zajmuje całego procesora" };
        return Decyzja { naraz: najl.0, czas: najl.1, drugi: po_kolei, powod: powod.into() };
    }
    let dysk = k.iter().map(|x| x.dysk).sum::<f64>();
    let cpu = k.iter().map(|x| x.cpu / x.watki.min(rdzenie).max(1.0)).sum::<f64>();
    let powod = match (talerz && dysk > cpu * 0.5, dysk > cpu) {
        (true, _) => "dysk talerzowy zwalnia przy kilku plikach naraz",
        (_, true) => "ogranicza dysk, nie procesor",
        _ if k.len() > 1 && k.iter().map(|x| x.ram).sum::<u64>() > ram => "za mało wolnej pamięci na kilka naraz",
        _ => "każde archiwum samo zajmuje cały procesor",
    };
    let drugi = if najl.0 > 1 { najl.1 } else { po_kolei };
    Decyzja { naraz: 1, czas: po_kolei, drugi, powod: powod.into() }
}

/// Szybkości jednego wątku w B/s (rząd wielkości, z pomiarów na Ryzen 5 220).
fn szybkosc(silnik: u8) -> f64 {
    [4.0e9, 9.0e8, 1.6e8, 1.2e6][silnik.min(3) as usize]
}

pub fn koszt(p: &Polecenie, talerz: bool) -> Koszt {
    let we = Path::new(&p.archiwum);
    let mb_s = if talerz { 130e6 } else { 1.5e9 };
    let rozm = std::fs::metadata(we).map(|m| m.len()).unwrap_or(0) as f64;
    if to_szw(we) {
        let zawartosc = Archiwum::otworz(we).and_then(|a| {
            let kl = a.klucze(&p.dostep()?)?;
            a.indeks(kl.as_ref())
        });
        let Ok((i, _)) = zawartosc else { return Koszt { cpu: 0.0, watki: 1.0, dysk: 0.0, ram: 0 } };
        let cpu: f64 = i.bloki.iter().map(|b| b.rozm as f64 / szybkosc(b.silnik) + b.rozm as f64 / 1.0e9).sum();
        let wynik: f64 = i.pliki.iter().map(|p| p.rozm as f64).sum();
        let ram = i.bloki.iter().map(rdzen::silniki::ram_odczyt).max().unwrap_or(0);
        return Koszt { cpu, watki: i.bloki.len() as f64, dysk: (rozm + wynik) / mb_s + i.pliki.len() as f64 * 1e-4, ram };
    }
    let h = Some(p.haslo.as_str()).filter(|h| !h.is_empty());
    let (wynik, ile) = obce::lista(we, h).map(|l| (l.iter().map(|w| w.rozmiar as f64).sum::<f64>().max(rozm), l.len())).unwrap_or((rozm * 3.0, 1));
    let s = match obce::rozpoznaj(we) {
        Some(Format::Zip | Format::Gz | Format::TarGz) => 3.0e8,
        Some(Format::Zst | Format::TarZst) => 7.0e8,
        Some(Format::Tar) => 2.0e9,
        Some(Format::Bz2 | Format::TarBz2) => 4.0e7,
        _ => 1.3e8,
    };
    Koszt { cpu: wynik / s, watki: 1.0, dysk: (rozm + wynik) / mb_s + ile as f64 * 1e-4, ram: 128 << 20 }
}

#[cfg(test)]
mod testy {
    use super::*;
    const GB: u64 = 1 << 30;
    fn k(cpu: f64, watki: f64, dysk: f64, ram: u64) -> Koszt {
        Koszt { cpu, watki, dysk, ram }
    }

    #[test]
    fn wybor() {
        // cztery archiwa po jednym wątku na SSD: równolegle
        let d = wybierz(&[k(10.0, 1.0, 0.5, GB / 8); 4], 12.0, 8 * GB, false);
        assert_eq!(d.naraz, 4);
        assert!(d.czas < 11.0 && d.drugi == 40.0);
        // archiwa, które same zajmują cały procesor: po kolei
        assert_eq!(wybierz(&[k(60.0, 40.0, 0.5, GB / 8); 3], 12.0, 8 * GB, false).naraz, 1);
        // dysk talerzowy jest wąskim gardłem: po kolei
        assert_eq!(wybierz(&[k(5.0, 1.0, 20.0, GB / 8); 3], 12.0, 8 * GB, true).naraz, 1);
        // pamięci starcza na dwa
        assert_eq!(wybierz(&[k(10.0, 1.0, 0.1, 3 * GB); 4], 12.0, 7 * GB, false).naraz, 2);
        // jedno wielkie i drobiazgi: zysk poniżej 10% nie jest wart zamieszania
        assert_eq!(wybierz(&[k(100.0, 1.0, 1.0, GB), k(1.0, 1.0, 0.1, GB)], 12.0, 8 * GB, false).naraz, 1);
        assert_eq!(wybierz(&[k(1.0, 1.0, 1.0, GB)], 12.0, 8 * GB, false).naraz, 1);
    }
}
