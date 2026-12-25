//! Widżet na prawdziwym pasku zadań z udawanym postępem: widzet_zywy [sekundy]. Wypisuje zdarzenia.
use okno::widzet::{self, Pasek, Zdarzenie};

fn main() {
    let ile: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(12);
    widzet::przygotuj(|z| match z {
        Zdarzenie::Pokazany => println!("pokazany"),
        Zdarzenie::Klik => println!("klik"),
        Zdarzenie::Miejsce(x) => println!("miejsce {x}"),
        Zdarzenie::Wylacz => println!("wylacz"),
    });
    let p = |n: &str, x: f32, o: &str| Pasek { nazwa: n.into(), procent: Some(x), opis: o.into(), stan: "trwa".into() };
    for i in 0..ile * 2 {
        let x = i as f32 * 100.0 / (ile * 2) as f32;
        let mut v = vec![p("Zdjęcia rodzinne.szw", x, "ok. 3 min")];
        if i >= ile {
            v.extend([p("faktury 2026.zip", x / 2.0, ""), p("projekt.7z", x / 4.0, "")]);
        }
        widzet::ustaw(v);
        widzet::pokaz(true);
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    widzet::pokaz(false);
    std::thread::sleep(std::time::Duration::from_millis(500));
}
