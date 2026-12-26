//! Kolejność nazw po polsku, z liczbami według wartości i bez rozróżniania wielkości liter.
//! Liczy ją Rust, bo w oknie (JavaScript) układanie 160 tys. nazw trwało ok. 8 s i na ten czas zatrzymywało okno.
use windows_sys::Win32::Globalization::{LCMapStringEx, LCMAP_SORTKEY, NORM_IGNORECASE, NORM_IGNOREWIDTH, SORT_DIGITSASNUMBERS, SORT_STRINGSORT};

fn klucz(nazwa: &str, kraj: &[u16], szer: &mut Vec<u16>, wy: &mut Vec<u8>) -> Box<[u8]> {
    szer.clear();
    szer.extend(nazwa.encode_utf16());
    if szer.is_empty() {
        return Box::default();
    }
    let flagi = LCMAP_SORTKEY | NORM_IGNORECASE | NORM_IGNOREWIDTH | SORT_DIGITSASNUMBERS | SORT_STRINGSORT;
    loop {
        // SAFETY: bufory żyją przez całe wywołanie, a długości są prawdziwe (przy LCMAP_SORTKEY wynik liczony w bajtach).
        let n = unsafe { LCMapStringEx(kraj.as_ptr(), flagi, szer.as_ptr(), szer.len() as i32, wy.as_mut_ptr().cast(), wy.len() as i32, std::ptr::null(), std::ptr::null(), 0) };
        if n > 0 {
            return wy[..n as usize].into();
        }
        if wy.len() > 1 << 20 {
            return nazwa.to_lowercase().into_bytes().into();
        }
        wy.resize(wy.len() * 4, 0);
    }
}

/// Miejsce każdej nazwy na ułożonej liście; równe nazwy mają to samo miejsce.
pub fn kolejnosc<S: AsRef<str> + Sync>(nazwy: &[S]) -> Vec<u32> {
    let kraj: Vec<u16> = "pl-PL\0".encode_utf16().collect();
    let watki = std::thread::available_parallelism().map_or(1, |n| n.get()).min(nazwy.len() / 4096 + 1);
    let mut k: Vec<(Box<[u8]>, u32)> = Vec::with_capacity(nazwy.len());
    std::thread::scope(|s| {
        let kraj = &kraj;
        let czesci: Vec<_> = nazwy.chunks(nazwy.len().div_ceil(watki).max(1)).map(|c| s.spawn(move || {
            let (mut szer, mut wy) = (Vec::new(), vec![0u8; 1024]);
            c.iter().map(|n| klucz(n.as_ref(), kraj, &mut szer, &mut wy)).collect::<Vec<_>>()
        })).collect();
        for c in czesci {
            for x in c.join().expect("kolejność nazw") {
                k.push((x, k.len() as u32));
            }
        }
    });
    k.sort_unstable();
    let mut w = vec![0; k.len()];
    let mut nr = 0;
    for i in 0..k.len() {
        if i > 0 && k[i].0 != k[i - 1].0 {
            nr = i as u32;
        }
        w[k[i].1 as usize] = nr;
    }
    w
}

#[cfg(test)]
mod testy {
    use super::kolejnosc;

    #[test]
    fn uklada_po_polsku() {
        let dobrze = ["", "_a", "2.txt", "10.txt", "ala.txt", "ą.txt", "Bartek", "lis", "łoś", "zebra", "źrebię", "żaba"];
        assert_eq!(kolejnosc(&dobrze), (0..dobrze.len() as u32).collect::<Vec<_>>());
        assert_eq!(kolejnosc(&["B", "a", "b"]), [1, 0, 1]);
        assert!(kolejnosc::<&str>(&[]).is_empty());
        assert_eq!(kolejnosc(&["b".repeat(40_000), "a".repeat(40_000)]), [1, 0]);
    }

    #[test]
    fn duzy_folder() {
        let n: Vec<String> = (0..160_000u32).map(|i| format!("IMG_2024{}_zdjęcie.jpg", i.wrapping_mul(7919) % 160_000)).collect();
        let t = std::time::Instant::now();
        let k = kolejnosc(&n);
        println!("160 tys. nazw: {:?}", t.elapsed());
        let mut z: Vec<_> = (0..n.len()).collect();
        z.sort_by_key(|&i| k[i]);
        assert!(z.windows(2).all(|p| (n[p[0]].len(), &n[p[0]]) <= (n[p[1]].len(), &n[p[1]])));
    }
}
