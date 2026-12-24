use super::*;

fn ch(rok: i32, mies: u8, dzien: u8, godz: u8, min: u8) -> Chwila {
    Chwila { rok, mies, dzien, godz, min }
}

#[test]
fn terminy() {
    let k = |co: &str, t: u8, m: u8| Kiedy { co: co.into(), godzina: "18:30".into(), dzien_tygodnia: t, dzien_miesiaca: m };
    assert_eq!(ch(2026, 12, 24, 0, 0).dzien_tygodnia(), 4); // czwartek
    assert_eq!(ch(2028, 2, 29, 0, 0).dzien_tygodnia(), 2);
    let n = |k: Kiedy, c| k.nastepny(c).unwrap().iso();
    assert_eq!(n(k("codziennie", 1, 1), ch(2026, 12, 24, 18, 29)), "2026-12-24T18:30:00");
    assert_eq!(n(k("codziennie", 1, 1), ch(2026, 12, 31, 18, 30)), "2027-01-01T18:30:00");
    assert_eq!(n(k("co_tydzien", 4, 1), ch(2026, 12, 24, 19, 0)), "2026-12-31T18:30:00");
    assert_eq!(n(k("co_miesiac", 1, 31), ch(2027, 2, 1, 0, 0)), "2027-02-28T18:30:00");
    assert_eq!(n(k("co_miesiac", 1, 30), ch(2028, 2, 1, 0, 0)), "2028-02-29T18:30:00");
    assert_eq!(n(k("co_miesiac", 1, 31), ch(2027, 4, 30, 18, 30)), "2027-05-31T18:30:00");
    for g in ["", "24:00", "7", "12:60", "+1:00", "12:5", "a:00"] {
        assert!(Kiedy { godzina: g.into(), ..Default::default() }.sprawdz().is_err(), "{g}");
    }
    // krótsze miesiące mają osobny wyzwalacz „ostatni dzień”, każdy miesiąc jest dokładnie raz
    for (d, ile) in [(28, 1), (29, 2), (30, 2), (31, 2)] {
        let x = k("co_miesiac", 1, d).xml(ch(2026, 1, 1, 0, 0)).unwrap();
        assert_eq!(x.matches("<CalendarTrigger>").count(), ile);
        assert_eq!((x.matches("<February/>").count(), x.matches("<April/>").count(), x.matches("<January/>").count()), (1, 1, 1));
    }
}

#[test]
fn hasla_i_nazwy() {
    let s = okna::zamknij("zażółć „tajne”").unwrap();
    assert!(!s.contains("tajne"));
    assert_eq!(okna::otworz(&s).unwrap(), "zażółć „tajne”");
    for z in ["", "zz", "00ff", "ż", &s[..s.len() - 2]] {
        assert!(okna::otworz(z).is_err());
    }
    assert_eq!(z_dopiskiem("a.b.szw", ".nowe"), "a.b.nowe.szw");
    assert_eq!(z_dopiskiem("a.tar.gz", " x"), "a x.tar.gz");
    assert_eq!(z_dopiskiem("bez", "!"), "bez!");
}

/// Przebiegi bez Harmonogramu Windows: podmiana, błąd, niepełna kopia, rotacja.
#[test]
fn podmiana_archiwum() {
    let f = std::env::temp_dir().join("szw_testy/harmonogram").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&f);
    std::fs::create_dir_all(f.join("cel")).unwrap();
    std::fs::create_dir_all(f.join("dane")).unwrap();
    let h = Harmonogram::nowy(f.join("harmonogram.json"), f.join("x.exe"), "");
    let tekst = |p: &str| f.join(p).to_string_lossy().replace('/', "\\");
    let w = |id: &str, zostaw| Wpis { id: id.into(), nazwa: id.into(), wejscie: vec![tekst("dane")], cel: tekst("cel"), plik: format!("{id}.szw"), zostaw, ..Default::default() };
    h.zmien(|s| { s.wpisy = vec![w("a", 0), w("b", 2)]; Ok(()) }).unwrap();
    let pakuj = |tresc: &'static str, pom: Vec<&'static str>, test: &'static str| {
        move |m: Map<String, Value>| {
            std::fs::write(m["cel"].as_str().unwrap(), tresc).unwrap();
            Ok(json!({"test": test, "po": tresc.len(), "pominiete": pom}))
        }
    };
    let a = f.join("cel/a.szw");
    let czytaj = |p: &Path| std::fs::read_to_string(p).unwrap();
    h.uruchom("a", pakuj("1", vec![], "PASS")).unwrap();
    h.uruchom("a", pakuj("2", vec!["x: dowiązanie"], "PASS")).unwrap();
    assert_eq!(czytaj(&a), "2");
    // błąd, zły test: stare zostaje, bez śmieci
    h.uruchom("a", |_| Err("brak dysku".into())).unwrap_err();
    h.uruchom("a", pakuj("3", vec![], "NOT_RUN")).unwrap_err();
    assert_eq!((czytaj(&a).as_str(), std::fs::read_dir(f.join("cel")).unwrap().count()), ("2", 1));
    // plik zablokowany: pełne archiwum zostaje, niepełne obok
    assert_eq!(h.uruchom("a", pakuj("4", vec!["p.txt: zajęty"], "PASS")).unwrap()["stan"], "niepelne");
    assert_eq!((czytaj(&a), czytaj(&f.join("cel/a (niepełne).szw"))), ("2".into(), "4".into()));
    let l = h.czytaj().unwrap().wpisy.remove(0).historia;
    assert_eq!(l.iter().map(|p| p.stan.as_str()).collect::<Vec<_>>(), ["ok", "ok", "blad", "blad", "niepelne"]);
    // rotacja usuwa tylko własne archiwa
    std::fs::write(f.join("cel/b 2020-01-01 10-00.szw"), "cudze").unwrap();
    let stare: Vec<String> = (0..2).map(|i| tekst(&format!("cel/b{i}"))).collect();
    stare.iter().for_each(|p| std::fs::write(p, "s").unwrap());
    h.zmien(|s| { s.wpisy[1].archiwa = stare.clone(); Ok(()) }).unwrap();
    h.uruchom("b", pakuj("5", vec![], "PASS")).unwrap();
    assert!(!Path::new(&stare[0]).exists() && Path::new(&stare[1]).exists() && f.join("cel/b 2020-01-01 10-00.szw").exists());
    // trwa: drugie uruchomienie tego samego zadania odmawia
    h.uruchom("a", |m| { assert!(h.uruchom("a", |_| panic!()).unwrap_err().contains("trwa")); pakuj("6", vec![], "PASS")(m) }).unwrap();
    // cel wewnątrz źródła
    let mut z = w("c", 0);
    z.cel = tekst("dane/kopie");
    assert!(Harmonogram::sprawdz(&z).unwrap_err().contains("wewnątrz"));
    z.cel = tekst("dane2");
    Harmonogram::sprawdz(&z).unwrap();
    std::fs::remove_dir_all(f).unwrap();
}
