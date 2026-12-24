//! Obiegi całego archiwum: pakowanie, rozpakowanie, uszkodzenia, naprawa, klucze.
use rdzen::{format::Archiwum, naprawa, pakuj, pakuj::Opcje, rozpakuj, Praca};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use szyfry::{czytaj_kaskade, Dostep, Kdf, KluczPrywatny, Krypto, NowyZamek};

fn praca() -> Praca {
    static R: OnceLock<Arc<regulator::Regulator>> = OnceLock::new();
    Praca::nowa(R.get_or_init(|| regulator::Regulator::start(None)).clone())
}
fn folder(n: &str) -> PathBuf {
    let p = std::env::temp_dir().join("szw_testy/rdzen").join(format!("{n}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}
struct Los(u64);
impl Los {
    fn n(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn bajty(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.n() >> 32) as u8).collect()
    }
}
fn deflate(d: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::new(6));
    e.write_all(d).unwrap();
    e.finish().unwrap()
}
fn crc(d: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(d);
    c.sum()
}
fn png(w: u32, h: u32, idat: usize) -> Vec<u8> {
    let mut surowe = vec![];
    for y in 0..h {
        surowe.push(1);
        surowe.extend((0..w * 3).map(|x| if x < 3 { y as u8 } else { (x * y / 97 % 5) as u8 }));
    }
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut kaw = |t: &[u8], d: &[u8]| {
        p.extend((d.len() as u32).to_be_bytes());
        let s = [t, d].concat();
        p.extend(&s);
        p.extend(crc(&s).to_be_bytes());
    };
    kaw(b"IHDR", &[&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 2, 0, 0, 0]].concat());
    for c in deflate(&surowe).chunks(idat) {
        kaw(b"IDAT", c);
    }
    kaw(b"IEND", b"");
    p
}
fn docx(tekst: &str) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let o = zip::write::SimpleFileOptions::default();
    for i in 0..4 {
        z.start_file(format!("word/document{i}.xml"), o).unwrap();
        z.write_all(format!("<w:document n=\"{i}\">{tekst}</w:document>").as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn zestaw(f: &Path) {
    let mut l = Los(88172645463325252);
    let tekst: String = (0..40_000).map(|_| ["lek ", "apteka ", "zażółć ", "gęślą ", "jaźń\n", "suma "][l.n() as usize % 6]).collect();
    let w = |n: &str, d: &[u8]| {
        let p = f.join(n);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, d).unwrap();
    };
    w("teksty/zażółć gęślą.txt", tekst.as_bytes());
    w("teksty/kopia.txt", tekst.as_bytes());
    w("teksty/mały.md", b"x");
    w("teksty/pusty.txt", b"");
    w("losowe.bin", &l.bajty(3_000_000));
    w("powtórka.bin", &[l.bajty(200_000), vec![7; 500_000]].concat().repeat(3));
    w("obrazy/a.png", &png(400, 300, 8192));
    w("obrazy/zly.png", &{ let mut p = png(200, 100, 500); let n = p.len(); p[n / 2] ^= 9; p });
    w("biuro/pismo.docx", &docx(&tekst));
    w("biuro/zepsuty.docx", &docx(&tekst)[..20_000]);
    w("biuro/plik.pdf", &[b"%PDF-1.7\n5 0 obj<</Length 9>>stream\r\n".as_slice(), &deflate(tekst.as_bytes()), b"\r\nendstream\nendobj\nstream\n"].concat());
    w("program.exe", &std::fs::read(std::env::current_exe().unwrap()).unwrap()[..2_000_000]);
    std::fs::create_dir_all(f.join("pusty folder/w środku")).unwrap();
}
fn odcisk(f: &Path) -> BTreeMap<String, String> {
    let (w, _) = pakuj::zbierz(&[f.to_path_buf()], &[]).unwrap();
    w.iter()
        .map(|x| {
            let n = x.nazwa.split_once('/').map(|x| x.1).unwrap_or("").to_string();
            (n, if x.folder { "folder".into() } else { format!("{} {:?} {}", x.rozm, x.czas, blake3::hash(&std::fs::read(&x.sciezka).unwrap())) })
        })
        .collect()
}
const KDF: Kdf = Kdf::Argon2id { mib: 8, przebiegi: 1, watki: 1 };
fn haslo(h: &str) -> Dostep {
    let mut d = Dostep::default();
    d.haslo = h.into();
    d
}
fn krypto(s: &str) -> Option<(Krypto, szyfry::Klucze)> {
    Some(Krypto::nowe(czytaj_kaskade(s).unwrap(), &[NowyZamek::Haslo { kdf: KDF, dostep: &haslo("tajne") }]).unwrap())
}
fn wypakuj(a: &Path, cel: &Path, d: &Dostep) -> Result<rozpakuj::Podsumowanie, String> {
    let _ = std::fs::remove_dir_all(cel);
    rozpakuj::rozpakuj(a, cel, None, d, obce::Kolizja::Nadpisz, &praca())
}

#[test]
fn wszystkie_poziomy() {
    let f = folder("poziomy");
    let we = f.join("dane");
    zestaw(&we);
    let wzor = odcisk(&we);
    for poziom in 0..=12 {
        let a = f.join(format!("p{poziom}.szw"));
        let krypto = if poziom % 2 == 1 { krypto("kaskada2") } else { None };
        let p = pakuj::pakuj(&[we.clone()], &a, Opcje { poziom, krypto, ukryj_nazwy: poziom % 4 == 1, ..Default::default() }, &praca()).unwrap();
        println!("poziom {poziom}: {} -> {} ({:.2} s), duplikaty {}", p.przed, p.po, p.sekundy, p.duplikaty);
        assert_eq!((p.test.as_str(), p.pominiete.len()), ("PASS", 0));
        let w = wypakuj(&a, &f.join("wy"), &haslo("tajne")).unwrap();
        assert!(w.bledy.is_empty() && w.pominiete.is_empty(), "{w:?}");
        assert_eq!(odcisk(&f.join("wy/dane")), wzor, "poziom {poziom}");
        if poziom % 2 == 1 {
            assert!(wypakuj(&a, &f.join("zle"), &haslo("inne")).unwrap_err().starts_with("HASLO:"));
            // nazwy ukryte nie mogą wyciec do pliku
            let b = std::fs::read(&a).unwrap();
            assert!(!b.windows(8).any(|w| w == b"pismo.do"));
        }
        let zostalo: Vec<_> = std::fs::read_dir(&f).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".tmp")).collect();
        assert!(zostalo.is_empty());
    }
    std::fs::remove_dir_all(f).unwrap();
}

#[test]
fn opcje_wybor_i_czesci() {
    let f = folder("opcje");
    let we = f.join("dane");
    zestaw(&we);
    let wzor = odcisk(&we);
    let a = f.join("a.szw");
    let op = Opcje { poziom: 2, duplikaty: false, wnetrze: false, filtry: false, naprawa: 0, czesci_mb: 1, ..Default::default() };
    let p = pakuj::pakuj(&[we.clone()], &a, op, &praca()).unwrap();
    assert!(p.plik.ends_with(".001") && f.join("a.szw.003").exists());
    wypakuj(&f.join("a.szw.001"), &f.join("wy"), &Dostep::default()).unwrap();
    assert_eq!(odcisk(&f.join("wy/dane")), wzor);
    let b = f.join("b.szw");
    pakuj::pakuj(&[we.clone()], &b, Opcje::default(), &praca()).unwrap();
    let w = rozpakuj::rozpakuj(&b, &f.join("cz"), Some(&["dane/teksty".into(), "dane/losowe.bin".into()]), &Dostep::default(), obce::Kolizja::Pomin, &praca()).unwrap();
    assert_eq!(w.plikow, 5);
    // drugi raz: pomijanie i zmiana nazwy
    let w = rozpakuj::rozpakuj(&b, &f.join("cz"), Some(&["dane/losowe.bin".into()]), &Dostep::default(), obce::Kolizja::Pomin, &praca()).unwrap();
    assert_eq!((w.plikow, w.pominiete.len()), (0, 1));
    rozpakuj::rozpakuj(&b, &f.join("cz"), Some(&["dane/losowe.bin".into()]), &Dostep::default(), obce::Kolizja::ZmienNazwe, &praca()).unwrap();
    assert!(f.join("cz/dane/losowe (2).bin").exists());
    // anulowanie nie zostawia śladów
    let pr = praca();
    pr.st.anuluj();
    assert_eq!(pakuj::pakuj(&[we], &f.join("c.szw"), Opcje::default(), &pr).unwrap_err(), rdzen::ANULOWANO);
    assert!(!std::fs::read_dir(&f).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("c.szw")));
    std::fs::remove_dir_all(f).unwrap();
}

#[test]
fn klucz_prywatny_zamiast_hasla() {
    let f = folder("klucze");
    let we = f.join("dane");
    zestaw(&we);
    let (moj, obcy) = (KluczPrywatny::generuj().unwrap(), KluczPrywatny::generuj().unwrap());
    let kr = Krypto::nowe(czytaj_kaskade("aes-gcm").unwrap(), &[NowyZamek::Klucz(&moj.publiczny())]).unwrap();
    let a = f.join("k.szw");
    pakuj::pakuj(&[we.clone()], &a, Opcje { poziom: 3, krypto: Some(kr), ..Default::default() }, &praca()).unwrap();
    let d = |k: &KluczPrywatny| {
        let mut d = Dostep::default();
        d.prywatny = Some(KluczPrywatny::wczytaj(&k.zapisz(None).unwrap(), None).unwrap());
        d
    };
    assert!(wypakuj(&a, &f.join("wy"), &d(&obcy)).unwrap_err().starts_with("HASLO:"));
    assert!(wypakuj(&a, &f.join("wy"), &Dostep::default()).unwrap_err().starts_with("HASLO:"));
    // dołożenie hasła do tego samego archiwum, bez ruszania danych
    pakuj::zmien_krypto(&a, |k| k.dodaj_zamek(&d(&moj), NowyZamek::Haslo { kdf: KDF, dostep: &haslo("dodane") }), &praca()).unwrap();
    for dost in [d(&moj), haslo("dodane")] {
        wypakuj(&a, &f.join("wy"), &dost).unwrap();
        assert_eq!(odcisk(&f.join("wy/dane")), odcisk(&we));
    }
    assert_eq!(rozpakuj::sprawdz(&a, &haslo("dodane"), &praca()).unwrap()["stan"], "dobre");
    std::fs::remove_dir_all(f).unwrap();
}

/// Dwa archiwa naraz do jednego folderu: żaden plik nie może po cichu zastąpić drugiego.
#[test]
fn rownolegle_do_jednego_folderu() {
    let f = folder("rownolegle");
    let ile = 150;
    let mut archiwa = vec![];
    for a in 0..3 {
        let we = f.join(format!("we{a}/wspolny"));
        std::fs::create_dir_all(&we).unwrap();
        for i in 0..ile {
            std::fs::write(we.join(format!("plik{i}.txt")), format!("archiwum {a}, plik {i}")).unwrap();
        }
        let p = f.join(format!("a{a}.szw"));
        pakuj::pakuj(&[we], &p, Opcje { poziom: 1, naprawa: 0, ..Default::default() }, &praca()).unwrap();
        archiwa.push(p);
    }
    for (kol, nr) in [(obce::Kolizja::ZmienNazwe, 0), (obce::Kolizja::Pomin, 1)] {
        for runda in 0..5 {
            let cel = f.join(format!("cel{nr}_{runda}"));
            let start = std::sync::Barrier::new(3);
            let w: Vec<_> = std::thread::scope(|s| {
                let h: Vec<_> = archiwa.iter().map(|a| s.spawn(|| { start.wait(); rozpakuj::rozpakuj(a, &cel, None, &Dostep::default(), kol, &praca()).unwrap() })).collect();
                h.into_iter().map(|h| h.join().unwrap()).collect()
            });
            assert!(w.iter().all(|w| w.bledy.is_empty()), "{w:?}");
            let tresci: std::collections::HashSet<String> = std::fs::read_dir(cel.join("wspolny")).unwrap().flatten().map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
            let pominiete: usize = w.iter().map(|w| w.pominiete.len()).sum();
            let zapisane: u64 = w.iter().map(|w| w.plikow).sum();
            assert_eq!(tresci.len() as u64, zapisane, "runda {runda}: program podaje więcej plików, niż jest na dysku");
            assert_eq!((tresci.len() + pominiete, pominiete), (3 * ile, [0, 2 * ile][nr]), "runda {runda}");
        }
    }
    std::fs::remove_dir_all(f).unwrap();
}

/// Plik ze środka o nazwie samego archiwum nie może go zastąpić, nawet przy „Zastąp”.
#[test]
fn archiwum_nie_nadpisuje_siebie() {
    let f = folder("siebie");
    std::fs::create_dir_all(f.join("we")).unwrap();
    std::fs::write(f.join("we/x.szw"), "zwykły plik").unwrap();
    std::fs::write(f.join("we/inny.txt"), "nowy").unwrap();
    std::fs::write(f.join("inny.txt"), "stary").unwrap();
    let a = f.join("x.szw");
    pakuj::pakuj(&[f.join("we/x.szw"), f.join("we/inny.txt")], &a, Opcje { poziom: 1, ..Default::default() }, &praca()).unwrap();
    let przed = std::fs::read(&a).unwrap();
    rozpakuj::rozpakuj(&a, &f, None, &Dostep::default(), obce::Kolizja::Nadpisz, &praca()).unwrap();
    assert!(std::fs::read(&a).unwrap() == przed, "archiwum nadpisane plikiem ze środka");
    assert_eq!(std::fs::read_to_string(f.join("x (2).szw")).unwrap(), "zwykły plik");
    assert_eq!(std::fs::read_to_string(f.join("inny.txt")).unwrap(), "nowy");
    std::fs::remove_dir_all(f).unwrap();
}

/// Kryterium etapu 2: 1000 losowych uszkodzeń w granicy zapasu, 100% naprawionych; ponad granicę jasny błąd.
#[test]
fn tysiac_uszkodzen() {
    let f = folder("naprawa");
    let mut l = Los(4101842887655102017);
    std::fs::write(f.join("a.bin"), l.bajty(2_500_000)).unwrap();
    let a = f.join("a.szw");
    pakuj::pakuj(&[f.join("a.bin")], &a, Opcje { poziom: 1, naprawa: 10, krypto: krypto("xchacha20"), ..Default::default() }, &praca()).unwrap();
    let dobre = std::fs::read(&a).unwrap();
    let ar = Archiwum::otworz(&a).unwrap();
    let (start, dane) = (ar.start as usize, ar.nag.dane as usize);
    drop(ar);
    let zapas = dane.div_ceil(4096).div_ceil(10);
    let (zle, nap) = (f.join("z.szw"), f.join("n.szw"));
    let (mut naprawione, mut odmowy) = (0, 0);
    for i in 0..1000 {
        let mut b = dobre.clone();
        match i % 4 {
            // rozrzucone pojedyncze bajty w różnych fragmentach
            0 => (0..1 + l.n() as usize % zapas).for_each(|_| b[start + l.n() as usize % dane] ^= 1 + (l.n() % 255) as u8),
            // ciągły obszar w danych
            1 => {
                let n = 1 + l.n() as usize % ((zapas - 1) * 4096);
                let od = start + l.n() as usize % (dane - n);
                b[od..od + n].fill(0);
            }
            // zniszczony początek pliku razem z nagłówkiem
            2 => {
                let n = start + 1 + l.n() as usize % ((zapas - 1) * 4096);
                b[..n].fill(l.n() as u8);
            }
            // obszar w sekcji naprawczej, tabelach i kopiach (do połowy sekcji)
            _ => {
                let ogon = b.len() - start - dane;
                let od = start + dane + l.n() as usize % (ogon - 4096);
                let n = 1 + l.n() as usize % 4096;
                b[od..od + n].fill(0x5A);
            }
        }
        std::fs::write(&zle, &b).unwrap();
        naprawa::napraw(&zle, &nap, &praca()).unwrap_or_else(|e| panic!("proba {i}: {e}"));
        assert!(std::fs::read(&nap).unwrap() == dobre, "proba {i}: wynik inny niż oryginał");
        std::fs::remove_file(&nap).unwrap();
        naprawione += 1;
    }
    for i in 0..60 {
        let mut b = dobre.clone();
        let n = (zapas + 2 + i) * 4096;
        let od = start + l.n() as usize % (dane - n);
        b[od..od + n].iter_mut().for_each(|x| *x ^= 0x77);
        std::fs::write(&zle, &b).unwrap();
        assert!(naprawa::napraw(&zle, &nap, &praca()).unwrap_err().contains("Naprawa niemożliwa"));
        assert!(!nap.exists());
        // rozpakowanie uszkodzonego: błąd, nigdy cichy zły plik
        let w = wypakuj(&zle, &f.join("wy"), &haslo("tajne"));
        assert!(w.map_or(true, |w| !w.bledy.is_empty()));
        assert!(!f.join("wy/a.bin").exists());
        odmowy += 1;
    }
    println!("naprawione {naprawione}/1000, jasne odmowy {odmowy}/60");
    std::fs::remove_dir_all(f).unwrap();
}
