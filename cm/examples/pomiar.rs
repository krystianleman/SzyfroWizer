//! Szybkość samego kompresora: pomiar PLIK POZIOM WATKI [MB_NA_WATEK]
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (poziom, watki): (u8, usize) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mb: usize = a.get(3).map_or(8, |x| x.parse().unwrap()) << 20;
    let d = std::fs::read(&a[0]).unwrap();
    let kaw: Vec<&[u8]> = (0..watki).map(|i| { let od = (i * mb) % d.len().saturating_sub(mb).max(1); &d[od..(od + mb).min(d.len())] }).collect();
    let n: usize = kaw.iter().map(|k| k.len()).sum();
    let t = Instant::now();
    let sp: Vec<Vec<u8>> = std::thread::scope(|s| {
        let h: Vec<_> = kaw.iter().map(|k| s.spawn(|| cm::pakuj(k, poziom, &mut |_| true).unwrap())).collect();
        h.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let tp = t.elapsed().as_secs_f64();
    let t = Instant::now();
    std::thread::scope(|s| for (p, k) in sp.iter().zip(&kaw) {
        s.spawn(move || assert!(cm::rozpakuj(p, k.len(), poziom, &mut |_| true).unwrap() == *k));
    });
    let to = t.elapsed().as_secs_f64();
    // skrót wyniku: zmiany szybkości nie mogą zmienić formatu
    let h = sp.iter().flatten().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
    let m: usize = sp.iter().map(|p| p.len()).sum();
    println!("poziom {poziom}, watki {watki}: {n} -> {m} ({:.2}%), pakowanie {:.2} MB/s, odczyt {:.2} MB/s, skrot {h:016x}", m as f64 * 100.0 / n as f64, n as f64 / 1e6 / tp, n as f64 / 1e6 / to);
}
