//! Testy z niezależnej kontroli: ciche zgubienie plików przy pracy równoległej, przy archiwum
//! zawierającym plik o własnej nazwie i przy powtórzonych nazwach.

mod wspolne;

use obce::{lista, rozpakuj, spakuj, Format, Kolizja};
use std::fs;
use std::io::Write;
use std::sync::Barrier;
use wspolne::*;

const FORMATY: [Format; 4] = [Format::Zip, Format::SiedemZ, Format::Tar, Format::TarGz];

/// Osiem archiwów z plikiem o tej samej nazwie naraz do jednego folderu: „zmień nazwę” zachowuje
/// wszystkie, a „pomiń” dokładnie jeden i mówi o reszcie.
#[test]
fn te_same_nazwy_rownolegle() {
    let r = Roboczy::nowy("wyscig");
    const ILE: usize = 8;
    for i in 0..ILE {
        let z = r.p(&format!("z{i}"));
        zapisz(&z.join("a/b/c/czytaj.txt"), format!("plik {i}").as_bytes(), 1_600_000_000);
        spakuj(&r.p(&format!("a{i}")), FORMATY[i % 4], &wejscie(&z), 1, None, &mut |_, _| true).unwrap();
    }
    for proba in 0..40 {
        for kolizja in [Kolizja::ZmienNazwe, Kolizja::Pomin] {
            let w = r.p(&format!("w{proba}_{kolizja:?}"));
            let start = Barrier::new(ILE);
            let wyniki: Vec<_> = std::thread::scope(|s| {
                let watki: Vec<_> = (0..ILE)
                    .map(|i| {
                        let (r, w, start) = (&r, &w, &start);
                        s.spawn(move || {
                            start.wait();
                            rozpakuj(&r.p(&format!("a{i}")), w, None, None, kolizja, &mut |_, _| true).unwrap()
                        })
                    })
                    .collect();
                watki.into_iter().map(|t| t.join().unwrap()).collect()
            });
            let na_dysku: std::collections::BTreeSet<_> = obraz(&w).into_values().filter_map(|(d, _)| d).collect();
            let plikow: u64 = wyniki.iter().map(|w| w.plikow).sum();
            let pominiete: Vec<_> = wyniki.iter().flat_map(|w| w.pominiete.clone()).collect();
            let ma_byc = if kolizja == Kolizja::ZmienNazwe { ILE } else { 1 };
            assert_eq!(na_dysku.len(), ma_byc, "{kolizja:?}, próba {proba}");
            assert_eq!((plikow as usize, pominiete.len()), (ma_byc, ILE - ma_byc), "{kolizja:?}: {pominiete:?}");
            bez_smieci(&w);
        }
    }
}

/// Archiwum z plikiem o własnej nazwie, rozpakowane „tutaj” z nadpisywaniem, nie może zniszczyć
/// samego siebie (potem okno mogłoby jeszcze wyrzucić ten plik do Kosza).
#[test]
fn archiwum_nie_nadpisuje_siebie() {
    let r = Roboczy::nowy("samo");
    zapisz(&r.p("z/Dane.arch"), b"w srodku", 1_600_000_000);
    zapisz(&r.p("z/inny.txt"), b"inny", 1_600_000_000);
    for f in FORMATY {
        let w = r.p(&format!("{f:?}"));
        let a = w.join("dane.arch");
        spakuj(&a, f, &wejscie(&r.p("z")), 1, None, &mut |_, _| true).unwrap();
        let przed = fs::read(&a).unwrap();
        let s = wypakuj(&a, &w, None).unwrap();
        assert!(fs::read(&a).unwrap() == przed, "{f:?}: archiwum zniszczone");
        assert_eq!((s.plikow, s.pominiete.len()), (2, 0));
        assert_eq!(fs::read(w.join("Dane (2).arch")).unwrap(), b"w srodku");
    }
}

/// Plik wskazany do spakowania nie może zniknąć pod nowym archiwum o tej samej nazwie.
#[test]
fn wejscie_nie_jest_celem() {
    let r = Roboczy::nowy("wejscie_cel");
    zapisz(&r.p("a.zip"), b"wazne", 1_600_000_000);
    zapisz(&r.p("b.txt"), b"b", 1_600_000_000);
    let we = [(r.p("a.zip"), "a.zip".to_string()), (r.p("b.txt"), "b.txt".to_string())];
    let e = spakuj(&r.p("A.zip"), Format::Zip, &we, 1, None, &mut |_, _| true).unwrap_err();
    assert!(e.contains("inną nazwę"), "{e}");
    assert_eq!(fs::read(r.p("a.zip")).unwrap(), b"wazne");
}

/// „a/b.txt” i „a\b.txt” to w Windows jeden plik: ma być o tym uwaga.
#[test]
fn powtorzona_nazwa_daje_uwage() {
    let r = Roboczy::nowy("powtorka");
    let mut z = zip::ZipWriter::new(fs::File::create(r.p("a.zip")).unwrap());
    for (n, d) in [("a/b.txt", b"1"), ("a#b.txt", b"2")] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(d).unwrap();
    }
    z.finish().unwrap();
    let mut b = fs::read(r.p("a.zip")).unwrap();
    while let Some(i) = b.windows(7).position(|o| o == b"a#b.txt") {
        b[i + 1] = b'\\';
    }
    fs::write(r.p("a.zip"), b).unwrap();
    assert_eq!(lista(&r.p("a.zip"), None).unwrap().len(), 2);
    let s = wypakuj(&r.p("a.zip"), &r.p("w"), None).unwrap();
    assert!(s.pominiete.iter().any(|p| p.contains("powtarza")), "{:?}", s.pominiete);
}

/// Dwa archiwa TAR sklejone w jeden plik: drugie nie może przepaść bez słowa.
#[test]
fn sklejone_tary() {
    let r = Roboczy::nowy("sklejone");
    let mut razem = Vec::new();
    for n in ["a", "b"] {
        zapisz(&r.p(&format!("z{n}/{n}.txt")), b"x", 1_600_000_000);
        spakuj(&r.p("t.tar"), Format::Tar, &wejscie(&r.p(&format!("z{n}"))), 0, None, &mut |_, _| true).unwrap();
        razem.extend(fs::read(r.p("t.tar")).unwrap());
    }
    assert!(wypakuj(&r.p("t.tar"), &r.p("w1"), None).unwrap().pominiete.is_empty());
    fs::write(r.p("razem.tar"), razem).unwrap();
    let s = wypakuj(&r.p("razem.tar"), &r.p("w"), None).unwrap();
    assert!(s.plikow == 2 || s.pominiete.len() == 1, "{s:?}");
}

/// Stary ZipCrypto przepuszcza 1 na 256 złych haseł; także wtedy błąd ma prosić o hasło.
#[test]
fn zipcrypto_zle_haslo() {
    let r = Roboczy::nowy("zipcrypto");
    zapisz(&r.p("z.txt"), "ala ma kota, kot ma ale. ".repeat(3).as_bytes(), 1_600_000_000);
    if !siedem(&["a", "-tzip", "-mm=Deflate", "-mem=ZipCrypto", "-pdobre", &t(&r.p("a.zip")), &t(&r.p("z.txt"))], &r.0) {
        return;
    }
    assert_eq!(wypakuj(&r.p("a.zip"), &r.p("w"), Some("dobre")).unwrap().plikow, 1);
    for i in 0..20_000 {
        let e = obce::sprawdz(&r.p("a.zip"), Some(&format!("zle{i}")), &mut |_, _| true).unwrap_err();
        assert!(e.starts_with("HASLO:"), "zle{i}: {e}");
    }
}
