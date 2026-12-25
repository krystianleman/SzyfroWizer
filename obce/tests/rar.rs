//! RAR: przykładowe pliki leżą w źródłach skrzynki `unrar`. Gdy ich nie ma, testy są pomijane
//! z napisem NOT_RUN (RAR nie umiemy i nie wolno nam tworzyć).

mod wspolne;

use obce::{haslo_pasuje, lista, rozpoznaj, sprawdz, Format};
use std::fs;
use std::path::PathBuf;
use wspolne::*;

fn dane() -> Option<PathBuf> {
    // SZW_PROBKI_RAR: folder `data` ze źródeł skrzynki `unrar`
    let p = PathBuf::from(std::env::var_os("SZW_PROBKI_RAR").unwrap_or_default());
    if p.is_dir() {
        return Some(p);
    }
    println!("NOT_RUN: brak przykładowych plików RAR");
    None
}

#[test]
fn zwykly_i_szyfrowane() {
    let Some(d) = dane() else { return };
    let r = Roboczy::nowy("rar");
    assert_eq!(rozpoznaj(&d.join("version.rar")), Some(Format::Rar));
    let l = lista(&d.join("version.rar"), None).unwrap();
    assert_eq!((l.len(), l[0].nazwa.as_str(), l[0].rozmiar, l[0].zaszyfrowany), (1, "VERSION", 11, false));
    let s = wypakuj(&d.join("version.rar"), &r.p("w"), None).unwrap();
    assert_eq!((s.plikow, s.bajtow, s.pominiete.len()), (1, 11, 0));
    assert_eq!(fs::read(r.p("w/VERSION")).unwrap(), b"unrar-0.4.0");
    let czas = obraz(&r.p("w"))["VERSION"].1 as i64;
    assert_eq!(l[0].czas, Some(czas));
    assert!((1_400_000_000..1_800_000_000).contains(&czas), "{czas}");

    for (plik, haslo, nazwy_tajne) in [("crypted.rar", "unrar", false), ("comment-hpw-password.rar", "password", true)] {
        let a = d.join(plik);
        let s = wypakuj(&a, &r.p(plik), Some(haslo)).unwrap();
        assert_eq!(s.plikow, 1);
        assert_eq!(fs::read(r.p(plik).join(".gitignore")).unwrap(), b"target\nCargo.lock\n");
        for zle in [None, Some("nie to"), Some("Unrar")] {
            let e = sprawdz(&a, zle, &mut |_, _| true).unwrap_err();
            assert!(e.starts_with("HASLO:"), "{plik}: {e}");
        }
        match lista(&a, None) {
            Err(e) => assert!(nazwy_tajne && e.starts_with("HASLO:"), "{e}"),
            Ok(l) => assert!(!nazwy_tajne && l[0].zaszyfrowany),
        }
        bez_smieci(&r.p(plik));
        assert!(haslo_pasuje(&a, haslo, &mut || true).unwrap());
        assert!(!haslo_pasuje(&a, "nie to", &mut || true).unwrap());
    }
}

/// Każdy przykład z biblioteki: wynik taki sam jak z 7-Zipa.
#[test]
fn zgodnosc_z_siedem_zipem() {
    let Some(d) = dane() else { return };
    let r = Roboczy::nowy("rar7z");
    let mut sprawdzone = 0;
    for w in fs::read_dir(&d).unwrap() {
        let a = w.unwrap().path();
        let nazwa = a.file_name().unwrap().to_string_lossy().into_owned();
        if !nazwa.ends_with(".rar") || nazwa.contains(".part") || nazwa.contains("password") || nazwa == "crypted.rar" {
            continue;
        }
        let nasz = r.p("nasz").join(&nazwa);
        let ich = r.p("ich").join(&nazwa);
        let s = wypakuj(&a, &nasz, None).unwrap_or_else(|e| panic!("{nazwa}: {e}"));
        assert!(s.pominiete.is_empty(), "{nazwa}: {:?}", s.pominiete);
        if !siedem(&["x", "-y", &t(&a), &format!("-o{}", t(&ich))], &r.0) {
            return;
        }
        // Stary RAR zapisuje czas lokalny. My uwzględniamy czas letni z dnia zapisu pliku, 7-Zip bierze
        // przesunięcie dzisiejsze, więc zależnie od pory roku różnimy się o godzinę.
        let (ich, mut nasz) = (obraz(&ich), obraz(&nasz));
        for (n, (_, czas)) in nasz.iter_mut() {
            if let Some((_, ich)) = ich.get(n).filter(|(_, i)| i.abs_diff(*czas) == 3600) {
                *czas = *ich;
            }
        }
        te_same(&ich, &nasz, &nazwa);
        sprawdzone += 1;
    }
    assert!(sprawdzone >= 5, "{sprawdzone}");
}

#[test]
fn brak_kolejnej_czesci_i_uszkodzenie() {
    let Some(d) = dane() else { return };
    let r = Roboczy::nowy("rarzle");
    let e = wypakuj(&d.join("archive.part1.rar"), &r.p("w"), None).unwrap_err();
    assert!(e.contains("części"), "{e}");
    bez_smieci(&r.p("w"));
    // przekłamanie każdego kolejnego bajtu: albo błąd, albo nienaruszona treść
    let dobre = fs::read(d.join("version.rar")).unwrap();
    let mut bledow = 0;
    for i in 0..dobre.len() {
        let mut b = dobre.clone();
        b[i] ^= 1;
        fs::write(r.p("zly.rar"), &b).unwrap();
        let w = r.p(&format!("w{i}"));
        let wynik = wypakuj(&r.p("zly.rar"), &w, None);
        let pliki = obraz(&w);
        assert!(pliki.values().all(|(d, _)| d.as_deref() == Some(b"unrar-0.4.0")), "bajt {i}");
        match wynik {
            Err(_) => bledow += 1,
            // „sukces” bez pliku pozwoliłby programowi usunąć archiwum
            Ok(s) => assert_eq!((s.plikow, pliki.len()), (1, 1), "bajt {i}"),
        }
    }
    assert!(bledow > dobre.len() / 2, "{bledow} z {}", dobre.len());
}

/// Ucięcie w dowolnym miejscu nie może dać czystego sukcesu z mniejszą liczbą plików.
#[test]
fn uciete() {
    let Some(d) = dane() else { return };
    let r = Roboczy::nowy("rarciety");
    for plik in ["version.rar", "solid.rar", "utf8.rar"] {
        let dobre = fs::read(d.join(plik)).unwrap();
        let wzor = sprawdz(&d.join(plik), None, &mut |_, _| true).unwrap();
        assert!(wzor.pominiete.is_empty(), "{plik}: {:?}", wzor.pominiete);
        for n in (8..dobre.len()).step_by((dobre.len() / 3000).max(1)) {
            fs::write(r.p("c.rar"), &dobre[..n]).unwrap();
            if let Ok(s) = sprawdz(&r.p("c.rar"), None, &mut |_, _| true) {
                assert!(s.plikow == wzor.plikow || !s.pominiete.is_empty(), "{plik} ucięty do {n}");
            }
        }
    }
}

/// UnRAR ma wspólny obiekt błędów dla całego procesu; sprawdzamy, że równoległa praca,
/// także z błędami haseł, nie miesza wyników.
#[test]
fn rownolegle() {
    let Some(d) = dane() else { return };
    let r = Roboczy::nowy("rarrown");
    std::thread::scope(|s| {
        for i in 0..8 {
            let (d, r) = (&d, &r);
            s.spawn(move || {
                for k in 0..60 {
                    let w = r.p(&format!("w{i}"));
                    if (i + k) % 2 == 0 {
                        assert_eq!(wypakuj(&d.join("version.rar"), &w, None).unwrap().plikow, 1);
                    } else if i % 4 == 1 {
                        assert!(wypakuj(&d.join("crypted.rar"), &w, Some("zle")).unwrap_err().starts_with("HASLO:"));
                    } else {
                        assert_eq!(wypakuj(&d.join("crypted.rar"), &w, Some("unrar")).unwrap().plikow, 1);
                    }
                }
            });
        }
    });
}
