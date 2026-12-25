//! Obiegi wszystkich formatów i zgodność z 7-Zipem w obie strony.

mod wspolne;

use obce::{haslo_pasuje, lista, rozpoznaj, spakuj, sprawdz, Format, Kolizja};
use std::fs;
use wspolne::*;

const Z_FOLDERAMI: &[(Format, &str)] = &[
    (Format::Zip, "zip"),
    (Format::SiedemZ, "7z"),
    (Format::Tar, "tar"),
    (Format::TarGz, "tar.gz"),
    (Format::TarXz, "tar.xz"),
    (Format::TarZst, "tar.zst"),
    (Format::TarBz2, "tar.bz2"),
];

fn obieg(format: Format, rozsz: &str, haslo: Option<&str>, poziom: u8) {
    let r = Roboczy::nowy(&format!("obieg_{rozsz}_{poziom}_{}", haslo.is_some()));
    let zrodlo = r.p("zrodlo");
    drzewo(&zrodlo);
    let wzor = obraz(&zrodlo);
    let a = r.p(&format!("arch.{rozsz}"));
    let mut ostatni = 0;
    let s = spakuj(&a, format, &wejscie(&zrodlo), poziom, haslo, &mut |n, _| {
        assert!(n >= ostatni);
        ostatni = n;
        true
    })
    .unwrap();
    let plikow = wzor.values().filter(|(d, _)| d.is_some()).count() as u64;
    let bajtow = wzor.values().map(|(d, _)| d.as_ref().map_or(0, |d| d.len() as u64)).sum::<u64>();
    assert_eq!((s.plikow, s.bajtow, s.pominiete.len()), (plikow, bajtow, 0));
    assert_eq!(ostatni, bajtow);
    assert_eq!(rozpoznaj(&a), Some(format));

    let l = lista(&a, haslo).unwrap();
    assert_eq!(l.len(), wzor.len());
    for w in &l {
        let (dane, czas) = &wzor[&w.nazwa];
        assert_eq!(w.folder, dane.is_none(), "{}", w.nazwa);
        if let Some(d) = dane {
            assert_eq!(w.rozmiar, d.len() as u64, "{}", w.nazwa);
            assert_eq!(w.czas, Some(*czas as i64), "{}", w.nazwa);
            if !d.is_empty() {
                assert_eq!(w.zaszyfrowany, haslo.is_some(), "{}", w.nazwa);
            }
        }
    }
    let s = sprawdz(&a, haslo, &mut |_, _| true).unwrap();
    assert_eq!((s.plikow, s.bajtow, s.pominiete.len()), (plikow, bajtow, 0));

    let s = wypakuj(&a, &r.p("wynik"), haslo).unwrap();
    assert_eq!((s.plikow, s.bajtow, s.pominiete.len()), (plikow, bajtow, 0), "{:?}", s.pominiete);
    te_same(&wzor, &obraz(&r.p("wynik")), rozsz);

    if haslo.is_some() {
        for zle in [None, Some(""), Some("nie to")] {
            for w in [wypakuj(&a, &r.p("zle"), zle).map(|_| ()), sprawdz(&a, zle, &mut |_, _| true).map(|_| ())] {
                let e = w.unwrap_err();
                assert!(e.starts_with("HASLO:"), "{rozsz} {zle:?}: {e}");
            }
        }
        assert!(obraz(&r.p("zle")).values().all(|(d, _)| d.as_ref().is_none_or(|d| d.is_empty())));
    }

    // to samo archiwum czyta 7-Zip (nie każda wersja zna Zstandard w TAR.ZST)
    let zewn = r.p("zewn");
    fs::create_dir_all(&zewn).unwrap();
    let p = format!("-p{}", haslo.unwrap_or(""));
    if !siedem(&["x", "-y", &p, &t(&a), &format!("-o{}", t(&zewn))], &r.0) {
        return;
    }
    if rozsz.starts_with("tar.") {
        let w_srodku = r.p("zewn").join("arch.tar");
        siedem(&["x", "-y", &t(&w_srodku), &format!("-o{}", t(&r.p("zewn2")))], &r.0);
        te_same(&wzor, &obraz(&r.p("zewn2")), &format!("7-Zip {rozsz}"));
    } else {
        te_same(&wzor, &obraz(&zewn), &format!("7-Zip {rozsz}"));
    }
}

#[test]
fn obiegi_bez_hasla() {
    for &(f, r) in Z_FOLDERAMI {
        obieg(f, r, None, 5);
    }
}

#[test]
fn obiegi_z_haslem() {
    for poziom in [0, 5, 9] {
        obieg(Format::Zip, "zip", Some(HASLO_ASCII), poziom);
        obieg(Format::SiedemZ, "7z", Some(HASLO), poziom);
    }
}

#[test]
fn obiegi_skrajne_poziomy() {
    for poziom in [0, 9] {
        for &(f, r) in Z_FOLDERAMI {
            obieg(f, r, None, poziom);
        }
    }
}

/// Polskie hasło w ZIP: nasz obieg oraz odczyt archiwów, w których hasło zapisano inną stroną kodową.
#[test]
fn zip_z_polskim_haslem() {
    let r = Roboczy::nowy("polskiezip");
    zapisz(&r.p("x.txt"), b"tresc", 1_600_000_000);
    let we = [(r.p("x.txt"), "x.txt".to_string())];
    spakuj(&r.p("a.zip"), Format::Zip, &we, 5, Some(HASLO), &mut |_, _| true).unwrap();
    assert_eq!(wypakuj(&r.p("a.zip"), &r.p("w"), Some(HASLO)).unwrap().plikow, 1);
    // „żółw” w stronie Windows 1250 i w stronie DOS 852
    for bajty in [&b"\xBF\xF3\xB3w"[..], b"\xBE\xA2\x88w"] {
        let mut z = zip::ZipWriter::new(fs::File::create(r.p("b.zip")).unwrap());
        let o = zip::write::SimpleFileOptions::default().with_aes_encryption_bytes(zip::AesMode::Aes256, bajty);
        z.start_file("x.txt", o).unwrap();
        std::io::Write::write_all(&mut z, b"tresc").unwrap();
        z.finish().unwrap();
        assert_eq!(sprawdz(&r.p("b.zip"), Some("żółw"), &mut |_, _| true).unwrap().plikow, 1);
        assert!(sprawdz(&r.p("b.zip"), Some("żołw"), &mut |_, _| true).unwrap_err().starts_with("HASLO:"));
    }
}

/// Próba hasła: trafne pasuje, inne nie, niczego nie zapisuje i daje się przerwać.
#[test]
fn proba_hasla() {
    let r = Roboczy::nowy("proba");
    let zrodlo = r.p("zrodlo");
    drzewo(&zrodlo);
    for (f, n) in [(Format::Zip, "a.zip"), (Format::SiedemZ, "a.7z")] {
        for poziom in [0, 5] {
            let a = r.p(n);
            let _ = fs::remove_file(&a);
            spakuj(&a, f, &wejscie(&zrodlo), poziom, Some(HASLO), &mut |_, _| true).unwrap();
            let przed = fs::read_dir(r.p("")).unwrap().count();
            assert!(haslo_pasuje(&a, HASLO, &mut || true).unwrap(), "{n} {poziom}");
            for zle in ["", "nie to", "Zażółć"] {
                assert!(!haslo_pasuje(&a, zle, &mut || true).unwrap(), "{n} {poziom} {zle}");
            }
            assert_eq!(fs::read_dir(r.p("")).unwrap().count(), przed);
        }
    }
    // archiwa z 7-Zipa: jawne nazwy w 7z, dawne szyfrowanie ZIP bez kontroli hasła w nagłówku
    fs::write(r.p("los.bin"), szum(300_000, 7)).unwrap();
    for (n, arg) in [("jawne.7z", &["-mhe=off"][..]), ("kopia.7z", &["-mhe=off", "-mx=0"]), ("ciagle.7z", &["-mhe=off", "-ms=on"]), ("stare.zip", &["-mem=ZipCrypto"]), ("stare0.zip", &["-mem=ZipCrypto", "-mx=0"])] {
        let a = t(&r.p(n));
        let mut arg_ = vec!["a", "-pabc123"];
        arg_.extend(arg);
        arg_.extend([a.as_str(), "zrodlo", "los.bin"]);
        if !siedem(&arg_, &r.p("")) {
            return;
        }
        assert!(haslo_pasuje(&r.p(n), "abc123", &mut || true).unwrap(), "{n}");
        for i in 0..40 {
            assert!(!haslo_pasuje(&r.p(n), &format!("zle{i}"), &mut || true).unwrap(), "{n} zle{i}");
        }
    }
    let duze = r.p("duze.zip");
    fs::write(r.p("d.bin"), szum(20_000_000, 3)).unwrap();
    spakuj(&duze, Format::Zip, &[(r.p("d.bin"), "d.bin".into())], 1, Some(HASLO), &mut |_, _| true).unwrap();
    assert_eq!(haslo_pasuje(&duze, HASLO, &mut || false).unwrap_err(), obce::ANULOWANO);
}

#[test]
fn siodme_szyfruje_nazwy() {
    let r = Roboczy::nowy("nazwy7z");
    zapisz(&r.p("tajne_nazwisko.txt"), b"abc", 1_600_000_000);
    let a = r.p("a.7z");
    spakuj(&a, Format::SiedemZ, &[(r.p("tajne_nazwisko.txt"), "tajne_nazwisko.txt".into())], 5, Some("x"), &mut |_, _| true).unwrap();
    assert!(lista(&a, None).unwrap_err().starts_with("HASLO:"));
    assert!(lista(&a, Some("y")).unwrap_err().starts_with("HASLO:"));
    let surowe = fs::read(&a).unwrap();
    let wide: Vec<u8> = "tajne".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(!surowe.windows(wide.len()).any(|o| o == wide));
}

#[test]
fn pojedyncze_pliki() {
    for (f, k) in [(Format::Gz, "gz"), (Format::Xz, "xz"), (Format::Zst, "zst"), (Format::Bz2, "bz2")] {
        let r = Roboczy::nowy(&format!("poj_{k}"));
        let tresc = [szum(300_000, 3), "żółw ".repeat(50_000).into_bytes()].concat();
        zapisz(&r.p("dane żółw.txt"), &tresc, 1_600_000_000);
        zapisz(&r.p("pusty"), b"", 1_600_000_000);
        for poziom in [0, 5, 9] {
            for plik in ["dane żółw.txt", "pusty"] {
                let a = r.p(&format!("{plik}.{k}"));
                spakuj(&a, f, &[(r.p(plik), plik.into())], poziom, None, &mut |_, _| true).unwrap();
                assert_eq!(rozpoznaj(&a), Some(f));
                let wzor = fs::read(r.p(plik)).unwrap();
                let l = lista(&a, None).unwrap();
                assert_eq!((l[0].nazwa.as_str(), l[0].rozmiar, l.len()), (plik, wzor.len() as u64, 1));
                assert_eq!(wypakuj(&a, &r.p("w"), None).unwrap().plikow, 1);
                assert!(fs::read(r.p("w").join(plik)).unwrap() == wzor, "{k} {plik}");
                if siedem(&["x", "-y", &t(&a), &format!("-o{}", t(&r.p("w7")))], &r.0) {
                    assert!(fs::read(r.p("w7").join(plik)).unwrap() == wzor, "7-Zip {k} {plik}");
                }
            }
        }
        // dwa pliki, folder ani hasło tu nie pasują
        let dwa = [(r.p("pusty"), "a".to_string()), (r.p("pusty"), "b".to_string())];
        assert!(spakuj(&r.p("x"), f, &dwa, 5, None, &mut |_, _| true).is_err());
        assert!(spakuj(&r.p("x"), f, &[(r.p("w"), "w".into())], 5, None, &mut |_, _| true).is_err());
        assert!(spakuj(&r.p("x"), f, &dwa[..1], 5, Some("h"), &mut |_, _| true).is_err());
        assert!(!r.p("x").exists());
        bez_smieci(&r.0);
    }
}

#[test]
fn archiwa_z_siedem_zipa() {
    let r = Roboczy::nowy("z7zipa");
    let zrodlo = r.p("zrodlo");
    drzewo(&zrodlo);
    let wzor = obraz(&zrodlo);
    let przypadki: &[(&str, &[&str], bool)] = &[
        ("d.zip", &["-tzip"], false),
        ("d64.zip", &["-tzip", "-mm=Deflate64"], false),
        ("bz.zip", &["-tzip", "-mm=BZip2"], false),
        ("lzma.zip", &["-tzip", "-mm=LZMA"], false),
        ("ppmd.zip", &["-tzip", "-mm=PPMd"], false),
        ("aes.zip", &["-tzip", "-mem=AES256"], true),
        ("aes128.zip", &["-tzip", "-mem=AES128"], true),
        ("stare.zip", &["-tzip", "-mem=ZipCrypto"], true),
        ("a.7z", &[], false),
        ("lzma.7z", &["-m0=LZMA"], false),
        ("ppmd.7z", &["-m0=PPMd"], false),
        ("bz.7z", &["-m0=BZip2"], false),
        ("rozdzielne.7z", &["-ms=off"], false),
        ("kopia.7z", &["-mx=0"], false),
        ("bcj.7z", &["-mf=BCJ", "-m0=LZMA2"], false),
        ("tajne.7z", &["-mhe=on"], true),
        ("jawne_nazwy.7z", &["-mhe=off"], true),
        ("gnu.tar", &["-ttar", "-mm=gnu"], false),
        ("pax.tar", &["-ttar", "-mm=pax"], false),
    ];
    for (nazwa, opcje, tajne) in przypadki {
        let a = r.p(nazwa);
        let plik = t(&a);
        let mut arg = vec!["a", "-y", plik.as_str()];
        arg.extend_from_slice(opcje);
        let haslo = if nazwa.ends_with(".zip") { HASLO_ASCII } else { HASLO };
        let p = format!("-p{haslo}");
        if *tajne {
            arg.push(&p);
        }
        arg.push("*");
        if !siedem(&arg, &zrodlo) {
            return;
        }
        let haslo = tajne.then_some(haslo);
        let s = wypakuj(&a, &r.p(&format!("w_{nazwa}")), haslo).unwrap_or_else(|e| panic!("{nazwa}: {e}"));
        assert!(s.pominiete.is_empty(), "{nazwa}: {:?}", s.pominiete);
        te_same(&wzor, &obraz(&r.p(&format!("w_{nazwa}"))), nazwa);
        assert_eq!(lista(&a, haslo).unwrap().len(), wzor.len(), "{nazwa}");
        if *tajne {
            for zle in [None, Some("zle1"), Some("zle2"), Some("inne")] {
                let e = sprawdz(&a, zle, &mut |_, _| true).unwrap_err();
                assert!(e.starts_with("HASLO:"), "{nazwa}: {e}");
            }
        }
    }
    // TAR spakowany drugi raz
    for (typ, k) in [("-tgzip", "gz"), ("-txz", "xz"), ("-tbzip2", "bz2")] {
        let a = r.p(&format!("pax.tar.{k}"));
        siedem(&["a", typ, &t(&a), &t(&r.p("pax.tar"))], &r.0);
        let w = r.p(&format!("w_{k}"));
        wypakuj(&a, &w, None).unwrap();
        te_same(&wzor, &obraz(&w), k);
    }
}

#[test]
fn wybrane_i_kolizje() {
    for (f, k) in Z_FOLDERAMI {
        let r = Roboczy::nowy(&format!("wybrane_{k}"));
        let z = r.p("z");
        zapisz(&z.join("a/1.txt"), b"jeden", 1_600_000_000);
        zapisz(&z.join("a/b/2.txt"), b"dwa", 1_600_000_000);
        zapisz(&z.join("ab.txt"), b"trzy", 1_600_000_000);
        let a = r.p("arch");
        spakuj(&a, *f, &wejscie(&z), 5, None, &mut |_, _| true).unwrap();
        let w = r.p("w");
        let wez = |co: &[&str], kol| {
            let co: Vec<String> = co.iter().map(|t| t.to_string()).collect();
            obce::rozpakuj(&a, &w, Some(&co), None, kol, &mut |_, _| true).unwrap()
        };
        let s = wez(&["a", "nie ma"], Kolizja::Pomin);
        assert_eq!(s.plikow, 2, "{k}");
        assert_eq!(s.pominiete, ["nie ma (nie ma w archiwum)"]);
        assert!(!w.join("ab.txt").exists());

        fs::write(w.join("a/1.txt"), "moje").unwrap();
        let s = wez(&["a/1.txt"], Kolizja::Pomin);
        assert_eq!((s.plikow, s.pominiete.len()), (0, 1));
        assert_eq!(fs::read(w.join("a/1.txt")).unwrap(), b"moje");
        wez(&["a/1.txt"], Kolizja::ZmienNazwe);
        wez(&["a/1.txt"], Kolizja::ZmienNazwe);
        assert_eq!(fs::read(w.join("a/1.txt")).unwrap(), b"moje");
        assert_eq!(fs::read(w.join("a/1 (2).txt")).unwrap(), b"jeden");
        assert_eq!(fs::read(w.join("a/1 (3).txt")).unwrap(), b"jeden");
        // nadpisanie działa też na pliku tylko do odczytu
        let mut prawa = fs::metadata(w.join("a/1.txt")).unwrap().permissions();
        prawa.set_readonly(true);
        fs::set_permissions(w.join("a/1.txt"), prawa).unwrap();
        wez(&["a/1.txt"], Kolizja::Nadpisz);
        assert_eq!(fs::read(w.join("a/1.txt")).unwrap(), b"jeden");
    }
}

#[test]
fn pakowanie_szczegoly() {
    let r = Roboczy::nowy("pakowanie");
    let z = r.p("z");
    zapisz(&z.join("x.txt"), b"x", 1_600_000_000);
    // archiwum tworzone w pakowanym folderze nie pakuje samego siebie; powtórzona pozycja też nie szkodzi
    let a = z.join("a.zip");
    let we = [(z.clone(), "z".to_string()), (z.join("x.txt"), "z/x.txt".to_string())];
    for _ in 0..2 {
        assert_eq!(spakuj(&a, Format::Zip, &we, 5, None, &mut |_, _| true).unwrap().plikow, 1);
    }
    let nazwy: Vec<_> = lista(&a, None).unwrap().into_iter().map(|w| w.nazwa).collect();
    assert_eq!(nazwy, ["z", "z/x.txt"]);
    // błąd i przerwanie zostawiają poprzednie archiwum nietknięte
    let przed = fs::read(&a).unwrap();
    let brak = [(r.p("nie ma"), "n".to_string())];
    assert!(spakuj(&a, Format::Zip, &brak, 5, None, &mut |_, _| true).is_err());
    for f in [Format::Zip, Format::SiedemZ, Format::Tar, Format::TarXz] {
        assert_eq!(spakuj(&a, f, &we, 5, None, &mut |_, _| false).unwrap_err(), obce::ANULOWANO);
    }
    assert!(fs::read(&a).unwrap() == przed);
    bez_smieci(&r.0);
    // dwa różne pliki pod jedną nazwą
    zapisz(&r.p("inny.txt"), b"y", 1_600_000_000);
    let dwa = [(z.join("x.txt"), "a".to_string()), (r.p("inny.txt"), "A".to_string())];
    assert!(spakuj(&a, Format::Zip, &dwa, 5, None, &mut |_, _| true).is_err());
    let e = spakuj(&r.p("a.rar"), Format::Rar, &we, 5, None, &mut |_, _| true).unwrap_err();
    assert!(e.contains("RAR"));
}

/// Plik ponad 4 GB (ZIP64). Długi i zajmuje ok. 10 GB, więc tylko na życzenie:
/// `cargo test --release -j 4 -p obce --test obiegi -- --ignored`
#[test]
#[ignore]
fn ponad_4_gb() {
    let r = Roboczy::nowy("duzy");
    let duzy = 4_500_000_000u64;
    fs::File::create(r.p("duzy.bin")).unwrap().set_len(duzy).unwrap();
    let we = [(r.p("duzy.bin"), "duzy.bin".to_string())];
    for (f, h, k) in [(Format::Zip, Some("a"), "zip"), (Format::SiedemZ, None, "7z"), (Format::TarZst, None, "tar.zst")] {
        let a = r.p(&format!("a.{k}"));
        assert_eq!(spakuj(&a, f, &we, 1, h, &mut |_, _| true).unwrap().bajtow, duzy);
        assert_eq!(lista(&a, h).unwrap()[0].rozmiar, duzy);
        assert_eq!(sprawdz(&a, h, &mut |_, _| true).unwrap().bajtow, duzy);
        siedem(&["t", "-pa", &t(&a)], &r.0);
    }
    assert_eq!(wypakuj(&r.p("a.zip"), &r.p("w"), Some("a")).unwrap().bajtow, duzy);
    assert_eq!(fs::metadata(r.p("w/duzy.bin")).unwrap().len(), duzy);
}

#[test]
fn rozpoznawanie_po_tresci() {
    let r = Roboczy::nowy("rozpoznaj");
    zapisz(&r.p("x.txt"), b"tekst", 1_600_000_000);
    for (f, _) in Z_FOLDERAMI {
        let a = r.p("mylace.rar");
        spakuj(&a, *f, &[(r.p("x.txt"), "x.txt".into())], 5, None, &mut |_, _| true).unwrap();
        assert_eq!(rozpoznaj(&a), Some(*f));
    }
    assert_eq!(rozpoznaj(&r.p("x.txt")), None);
    assert!(lista(&r.p("x.txt"), None).is_err());
    assert!(lista(&r.p("nie ma.zip"), None).is_err());
}
