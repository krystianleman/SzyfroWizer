//! Testy piszą wyłącznie w osobnym kluczu `HKCU\Software\SzyfroWizer_test_*` i na końcu go usuwają.
//! Prawdziwe skojarzenia są tylko czytane (`stan_prawdziwy_tylko_czyta`).

use skojarzenia::do_testow::*;
use skojarzenia::Miejsce;
use std::collections::BTreeMap;
use std::path::PathBuf;

struct Test {
    m: Miejsce,
    k: String,
}

impl Test {
    fn nowy(n: &str) -> Self {
        let nazwa = format!("SzyfroWizer_test_{n}_{}", std::process::id());
        let k = format!(r"Software\{nazwa}");
        zapisz(&k, "znacznik", &Wartosc::tekst("test")).unwrap();
        Test { m: Miejsce::testowe(&nazwa), k }
    }
    fn klasa(&self, n: &str) -> String {
        format!(r"{}\Classes\{n}", self.k)
    }
    fn tekst(&self, klucz: &str, n: &str) -> Option<String> {
        czytaj(&self.klasa(klucz), n).and_then(|w| w.jako_tekst())
    }
}

/// Opróżnia klucz testowy; odmawia pracy poza nim.
fn oproznij(p: &str) {
    assert!(p.starts_with(r"Software\SzyfroWizer_test_"), "{p}");
    for k in podklucze(p) {
        oproznij(&format!(r"{p}\{k}"));
    }
    for n in nazwy_wartosci(p).into_iter().chain([String::new()]) {
        usun_wartosc(p, &n).unwrap();
    }
    usun_gdy_pusty(p).unwrap();
}

impl Drop for Test {
    fn drop(&mut self) {
        oproznij(&self.k);
        assert!(!istnieje(&self.k));
    }
}

/// Wszystkie klucze i wartości poniżej ścieżki.
fn zrzut(p: &str) -> BTreeMap<String, Option<Wartosc>> {
    let mut o = BTreeMap::new();
    if !istnieje(p) {
        return o;
    }
    o.insert(p.to_string(), None);
    for n in nazwy_wartosci(p).into_iter().chain([String::new()]) {
        if let Some(w) = czytaj(p, &n) {
            o.insert(format!("{p} -> {n}"), Some(w));
        }
    }
    for k in podklucze(p) {
        o.extend(zrzut(&format!(r"{p}\{k}")));
    }
    o
}

fn exe() -> PathBuf {
    std::env::current_exe().unwrap()
}

fn lista(r: &[&str]) -> Vec<String> {
    r.iter().map(|t| t.to_string()).collect()
}

/// Cudze wpisy: zwykły program przy .zip, wartość innego typu przy .rar, pusta przy .7z.
fn cudze(t: &Test) {
    zapisz(&t.klasa(".zip"), "", &Wartosc::tekst("WinRAR.ZIP")).unwrap();
    zapisz(&t.klasa(r".zip\OpenWithProgids"), "WinRAR.ZIP", &Wartosc { typ: 0, dane: vec![] }).unwrap();
    zapisz(&t.klasa(".rar"), "", &Wartosc { typ: 2, dane: Wartosc::tekst("%Cos%.RAR").dane }).unwrap();
    zapisz(&t.klasa(".7z"), "", &Wartosc::tekst("")).unwrap();
    zapisz(&t.klasa(r"*\shell\Cudze\command"), "", &Wartosc::tekst("x")).unwrap();
}

#[test]
fn pelne_cofniecie() {
    let t = Test::nowy("cofnij");
    for z_cudzymi in [false, true] {
        if z_cudzymi {
            cudze(&t);
        }
        let przed = zrzut(&t.k);
        let wszystkie: Vec<String> = t.m.stan().into_iter().map(|s| s.rozszerzenie).collect();
        assert_eq!(wszystkie, ["szw", "zip", "7z", "rar", "tar", "gz", "tgz", "xz", "txz", "zst", "bz2"]);
        // powtórzenie nie może nadpisać kopii poprzednich wartości naszymi
        for _ in 0..2 {
            t.m.ustaw(&wszystkie, &exe()).unwrap();
            t.m.menu(true, &exe()).unwrap();
        }
        assert!(t.m.stan().iter().all(|s| s.nasze && s.inny_program.is_none()));
        assert_ne!(zrzut(&t.k), przed);
        // odinstalowanie jednej kopii programu nie rusza wpisów drugiej
        assert!(t.m.wskazuja(&exe()) && !t.m.wskazuja(&exe().with_file_name("inny.exe")));
        t.m.cofnij().unwrap();
        assert!(!t.m.wskazuja(&exe()));
        assert_eq!(zrzut(&t.k), przed);
        t.m.cofnij().unwrap(); // drugie cofnięcie niczego nie psuje
        assert_eq!(zrzut(&t.k), przed);
    }
}

#[test]
fn wpisy_i_odznaczanie() {
    let t = Test::nowy("wpisy");
    cudze(&t);
    let przed = zrzut(&t.k);
    t.m.ustaw(&lista(&["zip", ".RAR"]), &exe()).unwrap();
    assert_eq!(t.tekst(".zip", "").unwrap(), "SzyfroWizer.zip");
    assert_eq!(t.tekst(r".zip\OpenWithProgids", "SzyfroWizer.zip").unwrap(), "");
    assert_eq!(t.tekst(r"SzyfroWizer.zip\shell\open\command", "").unwrap(), format!("\"{}\" \"%1\"", exe().display()));
    let nasze: Vec<_> = t.m.stan().into_iter().filter(|s| s.nasze).map(|s| s.rozszerzenie).collect();
    assert_eq!(nasze, ["zip", "rar"]);
    // odznaczenie .zip oddaje go poprzedniemu programowi, .rar zostaje nasz
    t.m.ustaw(&lista(&["rar"]), &exe()).unwrap();
    let s = t.m.stan();
    assert!(!s[1].nasze && s[1].inny_program.is_some());
    assert_eq!(t.tekst(".zip", "").unwrap(), "WinRAR.ZIP");
    assert!(!istnieje(&t.klasa("SzyfroWizer.zip")));
    assert!(s[3].nasze);
    // pusta lista: poza dziennikiem nic nie zostaje
    t.m.ustaw(&[], &exe()).unwrap();
    let bez_dziennika: BTreeMap<_, _> =
        zrzut(&t.k).into_iter().filter(|(k, _)| !k.starts_with(&format!(r"{}\SzyfroWizer", t.k))).collect();
    assert_eq!(bez_dziennika, przed);
    t.m.cofnij().unwrap();
    assert_eq!(zrzut(&t.k), przed);
}

#[test]
fn przejete_przez_inny_program() {
    let t = Test::nowy("przejete");
    zapisz(&t.klasa(".zip"), "", &Wartosc::tekst("Stary")).unwrap();
    t.m.ustaw(&lista(&["zip"]), &exe()).unwrap();
    zapisz(&t.klasa(".zip"), "", &Wartosc::tekst("Nowy")).unwrap();
    // cofnięcie nie rusza cudzego wyboru
    t.m.cofnij().unwrap();
    assert_eq!(t.tekst(".zip", "").unwrap(), "Nowy");
    // a ponowne przejęcie zapamiętuje najnowszy, nie najstarszy
    zapisz(&t.klasa(".zip"), "", &Wartosc::tekst("Stary")).unwrap();
    t.m.ustaw(&lista(&["zip"]), &exe()).unwrap();
    zapisz(&t.klasa(".zip"), "", &Wartosc::tekst("Nowy")).unwrap();
    t.m.ustaw(&lista(&["zip"]), &exe()).unwrap();
    t.m.cofnij().unwrap();
    assert_eq!(t.tekst(".zip", "").unwrap(), "Nowy");
}

/// Wartość dopisana przez kogoś w naszym kluczu nie ginie przy cofnięciu.
#[test]
fn cudzy_dopisek_zostaje() {
    let t = Test::nowy("dopisek");
    t.m.ustaw(&lista(&["zip"]), &exe()).unwrap();
    zapisz(&t.klasa("SzyfroWizer.zip"), "cudze", &Wartosc::tekst("x")).unwrap();
    t.m.cofnij().unwrap();
    assert_eq!(t.tekst("SzyfroWizer.zip", "cudze").unwrap(), "x");
    assert_eq!(t.tekst("SzyfroWizer.zip", ""), None);
    assert!(!istnieje(&t.klasa(r"SzyfroWizer.zip\shell")) && !istnieje(&t.klasa(".zip")));
}

#[test]
fn menu_prawego_przycisku() {
    let t = Test::nowy("menu");
    cudze(&t);
    let przed = zrzut(&t.k);
    t.m.menu(true, &exe()).unwrap();
    let akcje = |klucz: &str| -> Vec<String> {
        zrzut(&t.klasa(klucz))
            .into_iter()
            .filter(|(k, _)| k.contains(r"\command -> "))
            .map(|(_, w)| {
                let w = w.unwrap().jako_tekst().unwrap();
                let reszta = w.strip_prefix(&format!("\"{}\" --akcja ", exe().display())).unwrap().to_string();
                reszta.strip_suffix(" \"%1\"").unwrap().to_string()
            })
            .collect()
    };
    for k in ["*", "Directory"] {
        assert_eq!(akcje(&format!(r"{k}\shell\SzyfroWizer")), ["spakuj", "zaszyfruj"]);
    }
    let a = |r: &str| akcje(&format!(r"SystemFileAssociations\.{r}\shell\SzyfroWizer.archiwum"));
    assert_eq!(a("zip"), ["rozpakuj-tutaj", "rozpakuj", "sprawdz"]);
    assert_eq!(a("szw"), ["rozpakuj-tutaj", "rozpakuj", "odszyfruj", "sprawdz"]);
    assert!(a("szwklucz").is_empty() && a("szwpub").is_empty());
    // wyłączenie samego menu zostawia skojarzenia
    t.m.ustaw(&lista(&["zip"]), &exe()).unwrap();
    t.m.menu(false, &exe()).unwrap();
    assert!(t.m.stan()[1].nasze);
    assert!(!istnieje(&t.klasa(r"*\shell\SzyfroWizer")) && istnieje(&t.klasa(r"*\shell\Cudze")));
    assert!(!istnieje(&t.klasa("SystemFileAssociations")));
    t.m.cofnij().unwrap();
    assert_eq!(zrzut(&t.k), przed);
}

#[test]
fn bledne_dane() {
    let t = Test::nowy("bledne");
    let przed = zrzut(&t.k);
    for r in ["txt", "szwklucz", "szwpub", "", r"zip\x"] {
        assert!(t.m.ustaw(&lista(&["zip", r]), &exe()).is_err(), "{r}");
    }
    assert!(t.m.ustaw(&lista(&["zip"]), &PathBuf::from(r"F:\nie ma\SzyfroWizer.exe")).is_err());
    assert!(t.m.menu(true, &PathBuf::from("wzgledna.exe")).is_err());
    assert_eq!(zrzut(&t.k), przed);
}

#[test]
fn stan_prawdziwy_tylko_czyta() {
    let s = skojarzenia::stan();
    assert_eq!(s.len(), 11);
    println!("{s:?}");
}
