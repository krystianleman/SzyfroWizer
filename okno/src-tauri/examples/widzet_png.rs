//! Obrazki widżetu do obejrzenia i do testów: widzet_png <folder>. Zapisuje surowe BGRA, nazwa zawiera rozmiar.
use okno::widzet::{narysuj, Pasek, Widok};

fn main() {
    let gdzie = std::path::PathBuf::from(std::env::args().nth(1).expect("folder"));
    let p = |n: &str, x: Option<f32>, o: &str, s: &str| Pasek { nazwa: n.into(), procent: x, opis: o.into(), stan: s.into() };
    let sceny = [
        ("jeden", vec![p("Zdjęcia rodzinne.szw", Some(42.3), "ok. 3 min", "trwa")]),
        ("dwa", vec![p("Zdjęcia rodzinne.szw", Some(42.3), "", "trwa"), p("faktury 2026.zip", Some(8.0), "", "trwa")]),
        ("trzy", vec![p("Zdjęcia rodzinne.szw", Some(42.3), "", "trwa"), p("faktury 2026.zip", Some(88.0), "", "stoi"), p("projekt.7z", None, "", "trwa")]),
        ("wstrzymane", vec![p("Zdjęcia rodzinne.szw", Some(42.3), "wstrzymane", "stoi")]),
        ("gotowe", vec![p("Zdjęcia rodzinne.szw", Some(100.0), "Gotowe", "ok")]),
        ("blad", vec![p("Zdjęcia rodzinne z wakacji nad morzem 2026.szw", Some(100.0), "Błąd, kliknij", "blad")]),
        ("wylaczenie", vec![p("Wyłączenie komputera", Some(70.0), "za 42 s", "uwaga")]),
    ];
    for (n, paski) in &sceny {
        for (w, v) in [("ciemny", Widok::probny(320, 1.0, false, false, false)), ("jasny", Widok::probny(320, 1.0, true, true, false)), ("150", Widok::probny(480, 1.5, false, false, false)), ("waski", Widok::probny(150, 1.0, false, false, false)), ("plywa", Widok::probny(320, 1.0, false, false, true))] {
            let o: Vec<u8> = narysuj(paski, &v).iter().flat_map(|x| x.to_le_bytes()).collect();
            std::fs::write(gdzie.join(format!("{n}_{w}_{}x{}.bgra", v.szer, v.wys)), o).unwrap();
        }
    }
}
