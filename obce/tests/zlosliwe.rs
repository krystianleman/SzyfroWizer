//! Archiwa uszkodzone i spreparowane, przerwanie, praca równoległa.

mod wspolne;

use obce::{bezpieczna_sciezka, lista, spakuj, sprawdz, Format, Kolizja};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use wspolne::*;

const ZLE_NAZWY: &[&str] = &[
    "../uciek.txt",
    "a/../../uciek.txt",
    r"..\uciek.txt",
    r"a\..\..\uciek.txt",
    "/uciek.txt",
    r"\uciek.txt",
    r"C:\uciek.txt",
    "C:uciek.txt",
    r"\\serwer\udzial\uciek.txt",
    r"\\?\F:\uciek.txt",
    "plik.txt:strumien",
    "NUL",
    "a/con.txt",
    "COM1",
    "lpt¹.log",
    "aux .txt",
    "...",
    "a/.. /uciek.txt",
];

#[test]
fn sciezki() {
    let c = Path::new(r"F:\cel");
    for n in ZLE_NAZWY {
        assert_eq!(bezpieczna_sciezka(c, n), None, "{n}");
    }
    for n in ["", ".", "./", "a\0b"] {
        assert_eq!(bezpieczna_sciezka(c, n), None, "{n:?}");
    }
    assert_eq!(bezpieczna_sciezka(c, &"x".repeat(256)), None);
    for (n, w) in [
        ("a/b.txt", r"F:\cel\a\b.txt"),
        (r"a\b.txt", r"F:\cel\a\b.txt"),
        ("./a//b/", r"F:\cel\a\b"),
        ("co?.txt", r"F:\cel\co_.txt"),
        ("kropka.", r"F:\cel\kropka_"),
        ("..ukryty", r"F:\cel\..ukryty"),
        ("console.txt", r"F:\cel\console.txt"),
        ("COM10", r"F:\cel\COM10"),
    ] {
        assert_eq!(bezpieczna_sciezka(c, n).as_deref(), Some(Path::new(w)), "{n}");
    }
}

fn zip_z(p: &Path, wpisy: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(File::create(p).unwrap());
    for (n, d) in wpisy {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(d).unwrap();
    }
    z.finish().unwrap();
}

/// Nagłówek TAR z dowolną nazwą, także taką, jakiej biblioteka nie pozwala zapisać.
fn wpis_tar(nazwa: &str, rodzaj: u8, cel: &str, rozmiar: u64, dane: &[u8]) -> Vec<u8> {
    let mut h = tar::Header::new_gnu();
    h.as_mut_bytes()[..nazwa.len()].copy_from_slice(nazwa.as_bytes());
    h.as_mut_bytes()[157..157 + cel.len()].copy_from_slice(cel.as_bytes());
    h.set_entry_type(tar::EntryType::new(rodzaj));
    h.set_size(rozmiar);
    h.set_mode(0o644);
    h.set_mtime(1_600_000_000);
    h.set_cksum();
    let mut w = h.as_bytes().to_vec();
    w.extend_from_slice(dane);
    w.resize(w.len().next_multiple_of(512), 0);
    w
}

fn siedem_z(p: &Path, wpisy: &[(&str, &[u8])]) {
    let mut z = sevenz_rust2::ArchiveWriter::create(p).unwrap();
    for (n, d) in wpisy {
        z.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(n), Some(*d)).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn ucieczka_z_folderu() {
    let r = Roboczy::nowy("ucieczka");
    let mut wpisy: Vec<(&str, &[u8])> = ZLE_NAZWY.iter().map(|n| (*n, &b"zlo"[..])).collect();
    wpisy.push(("dobry.txt", b"dobry"));
    zip_z(&r.p("a.zip"), &wpisy);
    siedem_z(&r.p("a.7z"), &wpisy);
    let mut dane: Vec<u8> = wpisy.iter().flat_map(|(n, d)| wpis_tar(n, b'0', "", d.len() as u64, d)).collect();
    dane.resize(dane.len() + 1024, 0);
    fs::write(r.p("a.tar"), dane).unwrap();
    for a in ["a.zip", "a.7z", "a.tar"] {
        let w = r.p(&format!("w_{a}")).join("gleboko");
        let s = wypakuj(&r.p(a), &w, None).unwrap();
        assert_eq!(s.plikow, 1, "{a}: {:?}", s.pominiete);
        assert_eq!(s.pominiete.len(), ZLE_NAZWY.len(), "{a}: {:?}", s.pominiete);
        assert_eq!(obraz(&r.p(&format!("w_{a}"))).keys().collect::<Vec<_>>(), ["gleboko", "gleboko/dobry.txt"]);
    }
}

#[test]
fn dowiazania() {
    let r = Roboczy::nowy("dowiazania");
    fs::create_dir_all(r.p("poza")).unwrap();
    let poza = t(&r.p("poza")).replace(r"\\?\", "");
    let mut dane = [
        wpis_tar("furtka", b'2', "../poza", 0, b""),
        wpis_tar("furtka/zlo.txt", b'0', "", 3, b"zlo"),
        wpis_tar("tajne", b'1', "../../../Windows/win.ini", 0, b""),
        wpis_tar("dobry", b'0', "", 5, b"dobry"),
        wpis_tar("kopia", b'1', "dobry", 0, b""),
        wpis_tar("urzadzenie", b'3', "", 0, b""),
    ]
    .concat();
    dane.resize(dane.len() + 1024, 0);
    fs::write(r.p("a.tar"), &dane).unwrap();
    // to samo spakowane: kopie dowiązań twardych biorą się z plików jeszcze tymczasowych
    let mut g = flate2::write::GzEncoder::new(File::create(r.p("a.tgz")).unwrap(), flate2::Compression::fast());
    g.write_all(&dane).unwrap();
    g.finish().unwrap();
    for a in ["a.tar", "a.tgz"] {
        let w = r.p(&format!("w_{a}"));
        let s = wypakuj(&r.p(a), &w, None).unwrap();
        assert_eq!(s.pominiete.len(), 3, "{:?}", s.pominiete);
        assert_eq!(fs::read(w.join("kopia")).unwrap(), b"dobry");
        assert_eq!(fs::read(w.join("furtka/zlo.txt")).unwrap(), b"zlo");
        assert!(!w.join("tajne").exists());
        assert!(!fs::symlink_metadata(w.join("furtka")).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_dir(r.p("poza")).unwrap().count(), 0);
    }
    // łącze katalogowe istniejące już w folderze docelowym
    let w = r.p("zlaczem");
    fs::create_dir_all(&w).unwrap();
    let ok = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J", &t(&w.join("furtka")).replace(r"\\?\", ""), &poza])
        .output()
        .unwrap();
    assert!(ok.status.success());
    let s = wypakuj(&r.p("a.tar"), &w, None).unwrap();
    assert!(s.pominiete.iter().any(|p| p.starts_with("furtka/zlo.txt")), "{:?}", s.pominiete);
    assert_eq!(fs::read_dir(r.p("poza")).unwrap().count(), 0);
    fs::remove_dir(w.join("furtka")).unwrap();
}

/// Dwa wpisy spisu wskazujące te same dane, jak w bombach ZIP.
#[test]
fn bomba_zip_nakladajaca_sie() {
    let r = Roboczy::nowy("bomba");
    zip_z(&r.p("a.zip"), &[("aaaa", &[0; 100_000])]);
    let b = fs::read(r.p("a.zip")).unwrap();
    let koniec = b.len() - 22;
    let spis = u32::from_le_bytes(b[koniec + 16..koniec + 20].try_into().unwrap()) as usize;
    let mut drugi = b[spis..koniec].to_vec();
    drugi[46..50].copy_from_slice(b"bbbb");
    let mut stopka = b[koniec..].to_vec();
    stopka[8..10].copy_from_slice(&2u16.to_le_bytes());
    stopka[10..12].copy_from_slice(&2u16.to_le_bytes());
    stopka[12..16].copy_from_slice(&(2 * drugi.len() as u32).to_le_bytes());
    fs::write(r.p("bomba.zip"), [&b[..koniec], &drugi, &stopka].concat()).unwrap();
    let e = wypakuj(&r.p("bomba.zip"), &r.p("w"), None).unwrap_err();
    assert!(e.contains("Spreparowane"), "{e}");
    assert_eq!(obraz(&r.p("w")).len(), 0);
}

/// Długa nazwa TAR zapowiadająca 8 GB danych nie może trafić do pamięci.
#[test]
fn bomba_tar_w_naglowku() {
    let r = Roboczy::nowy("bombatar");
    for rodzaj in [b'L', b'x'] {
        // 200 MB zer po kompresji zajmuje niewiele
        let mut z = zstd::stream::write::Encoder::new(File::create(r.p("b.tar.zst")).unwrap(), 1).unwrap();
        z.write_all(&wpis_tar("x", rodzaj, "", 8 << 30, b"")).unwrap();
        for _ in 0..200 {
            z.write_all(&vec![b'a'; 1 << 20]).unwrap();
        }
        z.finish().unwrap();
        for e in [lista(&r.p("b.tar.zst"), None).unwrap_err(), wypakuj(&r.p("b.tar.zst"), &r.p("w"), None).unwrap_err()] {
            assert!(e.contains("zbyt duży"), "{e}");
        }
    }
}

#[test]
fn uszkodzone_i_uciete() {
    let r = Roboczy::nowy("uszkodzone");
    zapisz(&r.p("z/losowe.bin"), &szum(400_000, 5), 1_600_000_000);
    let we = [(r.p("z/losowe.bin"), "losowe.bin".to_string())];
    for (f, haslo) in [
        (Format::Zip, None),
        (Format::Zip, Some("h")),
        (Format::SiedemZ, None),
        (Format::SiedemZ, Some("h")),
        (Format::TarGz, None),
        (Format::TarXz, None),
        (Format::TarZst, None),
        (Format::TarBz2, None),
        (Format::Gz, None),
        (Format::Xz, None),
        (Format::Zst, None),
        (Format::Bz2, None),
    ] {
        let a = r.p("a");
        spakuj(&a, f, &we, 5, haslo, &mut |_, _| true).unwrap();
        let dobre = fs::read(&a).unwrap();
        let mut przeklamane = dobre.clone();
        przeklamane[dobre.len() / 2] ^= 0x10;
        let uciete = dobre[..dobre.len() * 3 / 4].to_vec();
        // ucięta sama końcówka: brakuje już tylko sumy kontrolnej strumienia
        let bez_konca = dobre[..dobre.len() - 3].to_vec();
        for (opis, dane) in [("przekłamane", przeklamane), ("ucięte", uciete), ("bez końca", bez_konca)] {
            fs::write(&a, &dane).unwrap();
            assert!(sprawdz(&a, haslo, &mut |_, _| true).is_err(), "{f:?} {opis}: sprawdz");
            let w = r.p("w");
            assert!(wypakuj(&a, &w, haslo).is_err(), "{f:?} {opis}: rozpakuj");
            assert!(obraz(&w).is_empty(), "{f:?} {opis}: {:?}", obraz(&w).keys());
        }
    }
    // TAR bez kompresji nie ma sumy danych, ale ucięcie trzeba wykryć
    let a = r.p("a.tar");
    spakuj(&a, Format::Tar, &we, 5, None, &mut |_, _| true).unwrap();
    let dobre = fs::read(&a).unwrap();
    fs::write(&a, &dobre[..200_000]).unwrap();
    assert!(lista(&a, None).is_err());
    assert!(wypakuj(&a, &r.p("w"), None).is_err());
    assert!(obraz(&r.p("w")).is_empty());
    // ucięcie dokładnie między plikami: same dane są dobre, więc zostaje uwaga
    let dwa = [wpis_tar("a", b'0', "", 1, b"a"), wpis_tar("b", b'0', "", 1, b"b")].concat();
    fs::write(&a, &dwa[..1024]).unwrap();
    let s = sprawdz(&a, None, &mut |_, _| true).unwrap();
    assert_eq!((s.plikow, s.pominiete.len()), (1, 1));
}

/// W ZIP jeden zły plik nie przekreśla pozostałych, ale wynik jest błędem.
#[test]
fn zip_ratuje_dobre_pliki() {
    let r = Roboczy::nowy("ratunek");
    zip_z(&r.p("a.zip"), &[("pierwszy", b"AAAAAAAA"), ("zly", &szum(1000, 9)), ("trzeci", b"CCCCCCCC")]);
    let mut b = fs::read(r.p("a.zip")).unwrap();
    let wzor = &szum(1000, 9)[500..520];
    if let Some(i) = b.windows(20).position(|o| o == wzor) {
        b[i] ^= 1;
    } else {
        panic!("dane losowe powinny być zapisane bez kompresji");
    }
    fs::write(r.p("a.zip"), b).unwrap();
    let e = wypakuj(&r.p("a.zip"), &r.p("w"), None).unwrap_err();
    assert!(e.contains("zly") && !e.contains("pierwszy"), "{e}");
    assert_eq!(obraz(&r.p("w")).keys().collect::<Vec<_>>(), ["pierwszy", "trzeci"]);
}

/// Losowe przekłamania w całym pliku: ma być błąd albo wynik, nigdy zawieszenie czy panika.
#[test]
fn losowe_przeklamania() {
    let r = Roboczy::nowy("losowe");
    zapisz(&r.p("z/a.txt"), "abc żółw ".repeat(300).as_bytes(), 1_600_000_000);
    zapisz(&r.p("z/b/c.bin"), &szum(900, 5), 1_600_000_000);
    for f in [Format::Zip, Format::SiedemZ, Format::Tar, Format::TarGz, Format::TarXz, Format::TarZst, Format::TarBz2] {
        let a = r.p("a");
        spakuj(&a, f, &wejscie(&r.p("z")), 5, None, &mut |_, _| true).unwrap();
        let dobre = fs::read(&a).unwrap();
        for i in 0..300u64 {
            let mut b = dobre.clone();
            for los in szum(24, i * 7919 + 1).chunks(8) {
                let l = u64::from_le_bytes(los.try_into().unwrap());
                let n = b.len() as u64;
                b[(l % n) as usize] = (l >> 40) as u8;
            }
            fs::write(&a, &b).unwrap();
            let _ = lista(&a, None);
            let _ = wypakuj(&a, &r.p("w"), None);
        }
        bez_smieci(&r.p("w"));
    }
}

#[test]
fn wielkosc_liter_i_powtorki() {
    let r = Roboczy::nowy("litery");
    zip_z(&r.p("a.zip"), &[("A.txt", b"duze"), ("a.txt", b"male")]);
    let s = wypakuj(&r.p("a.zip"), &r.p("w"), None).unwrap();
    assert_eq!((s.plikow, s.pominiete.len()), (2, 0));
    assert_eq!(fs::read(r.p("w/A.txt")).unwrap(), b"duze");
    assert_eq!(fs::read(r.p("w/a (2).txt")).unwrap(), b"male");
    // TAR dopisywany (tar -r): obowiązuje późniejsza wersja, także przy „zmień nazwę”
    let mut dane = [wpis_tar("x", b'0', "", 5, b"stary"), wpis_tar("./x", b'0', "", 4, b"nowy")].concat();
    dane.resize(dane.len() + 1024, 0);
    fs::write(r.p("b.tar"), dane).unwrap();
    obce::rozpakuj(&r.p("b.tar"), &r.p("w2"), None, None, Kolizja::ZmienNazwe, &mut |_, _| true).unwrap();
    assert_eq!(obraz(&r.p("w2")).keys().collect::<Vec<_>>(), ["x"]);
    assert_eq!(fs::read(r.p("w2/x")).unwrap(), b"nowy");
}

/// Nazwy ze starego programu: strona kodowa DOS 852 bez znacznika UTF-8.
#[test]
fn nazwy_cp852() {
    let r = Roboczy::nowy("cp852");
    // „żółw.txt” ma w UTF-8 11 bajtów; podstawiamy nazwę jednobajtową tej samej długości
    zip_z(&r.p("a.zip"), &[("abcdefgh.txt", b"x")]);
    let mut b = fs::read(r.p("a.zip")).unwrap();
    let nowa = b"\xBE\xA2\x88w\xA5\xA9\xBE\xAB.txt"; // żółwąężź
    while let Some(i) = b.windows(12).position(|o| o == b"abcdefgh.txt") {
        b[i..i + 12].copy_from_slice(nowa);
    }
    fs::write(r.p("a.zip"), b).unwrap();
    assert_eq!(lista(&r.p("a.zip"), None).unwrap()[0].nazwa, "żółwąężź.txt");
}

#[test]
fn przerwanie_sprzata() {
    let r = Roboczy::nowy("przerwanie");
    zapisz(&r.p("z/duzy.bin"), &szum(2_000_000, 3), 1_600_000_000);
    for f in [Format::Zip, Format::SiedemZ, Format::Tar, Format::TarGz, Format::TarZst] {
        let a = r.p("a");
        spakuj(&a, f, &wejscie(&r.p("z")), 1, None, &mut |_, _| true).unwrap();
        let w = r.p("w");
        let e = obce::rozpakuj(&a, &w, None, None, Kolizja::Nadpisz, &mut |n, _| n < 500_000).unwrap_err();
        assert_eq!(e, obce::ANULOWANO, "{f:?}");
        assert!(obraz(&w).is_empty(), "{f:?}");
    }
}

/// Kilka archiwów naraz do jednego folderu, jak przy przeciągnięciu do okna.
#[test]
fn rownolegle_do_jednego_folderu() {
    let r = Roboczy::nowy("rownolegle");
    let formaty = [Format::Zip, Format::SiedemZ, Format::Tar, Format::TarGz, Format::TarXz, Format::TarZst, Format::TarBz2, Format::Zip];
    for (i, f) in formaty.iter().enumerate() {
        let z = r.p(&format!("z{i}"));
        zapisz(&z.join(format!("wspolny/plik{i}.bin")), &szum(300_000, i as u64 + 1), 1_600_000_000);
        zapisz(&z.join(format!("wspolny/gleboko/nizej/t{i}.txt")), b"t", 1_600_000_000);
        spakuj(&r.p(&format!("a{i}")), *f, &wejscie(&z), 3, None, &mut |_, _| true).unwrap();
    }
    std::thread::scope(|s| {
        for i in 0..formaty.len() {
            let r = &r;
            s.spawn(move || {
                let w = wypakuj(&r.p(&format!("a{i}")), &r.p("w"), None).unwrap();
                assert_eq!((w.plikow, w.pominiete.len()), (2, 0), "{:?}", w.pominiete);
            });
        }
    });
    for i in 0..formaty.len() {
        assert!(fs::read(r.p(&format!("w/wspolny/plik{i}.bin"))).unwrap() == szum(300_000, i as u64 + 1));
    }
}
