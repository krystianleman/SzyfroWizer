//! Skojarzenia plików i menu prawego przycisku. Wyłącznie wpisy bieżącego użytkownika (HKCU),
//! bez uprawnień administratora, z zapisem poprzednich wartości i pełnym cofnięciem.
//!
//! Dziennik w `Software\SzyfroWizer\Skojarzenia` pamięta każdą wartość, którą wpisaliśmy, każdy
//! klucz, którego przed nami nie było, i poprzednie skojarzenia. Usuwamy tylko to, co jest
//! w dzienniku, wartość po wartości; klucz znika dopiero, gdy jest pusty. Jeśli rozszerzenie
//! przejął w międzyczasie inny program, jego wpis zostaje.
//!
//! Windows nie pozwala programom zmienić wyboru użytkownika (`UserChoice`). Gdy rozszerzenie ma
//! już wybrany program, `ustaw` tylko dodaje nas do listy, a zmianę zatwierdza się w Ustawieniach
//! (`STRONA_USTAWIEN`).

mod rejestr;

use rejestr::Wartosc;
use serde::Serialize;
use std::path::Path;

pub type Wynik<T> = Result<T, String>;

/// Strona Ustawień Windows z naszym programem, gdzie użytkownik potwierdza domyślne aplikacje.
pub const STRONA_USTAWIEN: &str = "ms-settings:defaultapps?registeredAppUser=SzyfroWizer";

const PROGRAM: &str = "SzyfroWizer";

/// Rozszerzenia, które można skojarzyć, i nazwy typów widoczne w Eksploratorze.
/// Pliki kluczy (`szwklucz`, `szwpub`) celowo nie są przejmowane.
const ROZSZERZENIA: &[(&str, &str)] = &[
    ("szw", "Archiwum SzyfroWizer"),
    ("zip", "Archiwum ZIP"),
    ("7z", "Archiwum 7z"),
    ("rar", "Archiwum RAR"),
    ("tar", "Archiwum TAR"),
    ("gz", "Archiwum GZ"),
    ("tgz", "Archiwum TAR.GZ"),
    ("xz", "Archiwum XZ"),
    ("txz", "Archiwum TAR.XZ"),
    ("zst", "Archiwum ZST"),
    ("bz2", "Archiwum BZ2"),
];

/// (nazwa klucza ustalająca kolejność, napis w menu, akcja okna)
type Polecenie = (&'static str, &'static str, &'static str);

const DLA_WSZYSTKICH: &[Polecenie] = &[("1spakuj", "Spakuj...", "spakuj"), ("2zaszyfruj", "Zaszyfruj...", "zaszyfruj")];
const DLA_ARCHIWOW: &[Polecenie] = &[
    ("1tutaj", "Rozpakuj tutaj", "rozpakuj-tutaj"),
    ("2folder", "Rozpakuj do folderu...", "rozpakuj"),
    ("3sprawdz", "Sprawdź i napraw", "sprawdz"),
];
const DLA_SZW: &[Polecenie] = &[
    ("1tutaj", "Rozpakuj tutaj", "rozpakuj-tutaj"),
    ("2folder", "Rozpakuj do folderu...", "rozpakuj"),
    ("3odszyfruj", "Odszyfruj...", "odszyfruj"),
    ("4sprawdz", "Sprawdź i napraw", "sprawdz"),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skojarzenie {
    pub rozszerzenie: String,
    /// Plik otwiera się teraz w SzyfroWizerze.
    pub nasze: bool,
    /// Program, który otwiera ten plik teraz, jeśli to nie my.
    pub inny_program: Option<String>,
}

pub fn stan() -> Vec<Skojarzenie> {
    Miejsce::prawdziwe().stan()
}

/// Ustawia dokładnie podaną listę: nowe rozszerzenia dodaje, a nasze wcześniejsze, których na
/// liście nie ma, oddaje poprzednim programom.
pub fn ustaw(rozszerzenia: &[String], okno_exe: &Path) -> Wynik<()> {
    Miejsce::prawdziwe().ustaw(rozszerzenia, okno_exe)
}

/// Usuwa wszystkie nasze wpisy (także menu) i przywraca poprzednie wartości.
pub fn cofnij() -> Wynik<()> {
    Miejsce::prawdziwe().cofnij()
}

/// Czy nasze wpisy w Windows uruchamiają właśnie ten program (a nie np. drugą, przenośną kopię).
pub fn wskazuja(okno_exe: &Path) -> bool {
    Miejsce::prawdziwe().wskazuja(okno_exe)
}

/// Włącza albo wyłącza menu prawego przycisku.
pub fn menu(wlacz: bool, okno_exe: &Path) -> Wynik<()> {
    Miejsce::prawdziwe().menu(wlacz, okno_exe)
}

/// Gdzie pracujemy. W programie `Software`, w testach `Software\SzyfroWizer_test_…`; pod spodem
/// ten sam układ: `Classes`, `SzyfroWizer`, `RegisteredApplications`.
#[doc(hidden)]
pub struct Miejsce {
    korzen: String,
    prawdziwe: bool,
}

/// Czy `sciezka` to `klucz` albo coś pod nim.
fn w_kluczu(sciezka: &str, klucz: &str) -> bool {
    sciezka.strip_prefix(klucz).is_some_and(|r| r.is_empty() || r.starts_with('\\'))
}

impl Miejsce {
    fn prawdziwe() -> Self {
        Miejsce { korzen: "Software".into(), prawdziwe: true }
    }

    /// Tylko dla testów; przyjmuje wyłącznie klucze `SzyfroWizer_test_…`.
    pub fn testowe(nazwa: &str) -> Self {
        assert!(nazwa.starts_with("SzyfroWizer_test_") && !nazwa.contains('\\'));
        Miejsce { korzen: format!(r"Software\{nazwa}"), prawdziwe: false }
    }

    fn klasa(&self, n: &str) -> String {
        format!(r"{}\Classes\{n}", self.korzen)
    }
    fn nasze(&self, n: &str) -> String {
        format!(r"{}\{PROGRAM}\{n}", self.korzen)
    }
    fn dziennik(&self, n: &str) -> String {
        self.nasze(&format!(r"Skojarzenia\{n}"))
    }

    // ---------- zapis i cofanie przez dziennik ----------

    /// Odnotowuje klucze na ścieżce, które dopiero powstaną.
    fn odnotuj_klucze(&self, sciezka: &str) -> Wynik<()> {
        let poczatek = self.korzen.len() + 1;
        let konce = sciezka[poczatek..].match_indices('\\').map(|(i, _)| poczatek + i).chain([sciezka.len()]);
        for k in konce {
            if !rejestr::istnieje(&sciezka[..k]) {
                rejestr::zapisz(&self.dziennik("Utworzone"), &sciezka[..k], &Wartosc::tekst(""))?;
            }
        }
        Ok(())
    }

    /// Nasz wpis; najpierw dziennik, potem wartość, żeby przerwanie w środku niczego nie zgubiło.
    fn wpisz(&self, sciezka: &str, nazwa: &str, tekst: &str) -> Wynik<()> {
        self.odnotuj_klucze(sciezka)?;
        rejestr::zapisz(&self.dziennik("Wpisane"), &format!("{sciezka}\t{nazwa}"), &Wartosc::tekst(""))?;
        rejestr::zapisz(sciezka, nazwa, &Wartosc::tekst(tekst))
    }

    /// Usuwa nasze wpisy wskazane przez (ścieżka, nazwa) i klucze, które przez to opustoszały.
    fn usun_wpisy(&self, ktore: impl Fn(&str, &str) -> bool) -> Wynik<()> {
        let wpisane = self.dziennik("Wpisane");
        for w in rejestr::nazwy_wartosci(&wpisane) {
            let Some((sciezka, nazwa)) = w.split_once('\t') else { continue };
            if ktore(sciezka, nazwa) {
                rejestr::usun_wartosc(sciezka, nazwa)?;
                rejestr::usun_wartosc(&wpisane, &w)?;
            }
        }
        let utworzone = self.dziennik("Utworzone");
        let mut klucze = rejestr::nazwy_wartosci(&utworzone);
        // od najgłębszych
        klucze.sort_by_key(|k| std::cmp::Reverse(k.matches('\\').count()));
        for k in klucze {
            rejestr::usun_gdy_pusty(&k)?;
            if !rejestr::istnieje(&k) {
                rejestr::usun_wartosc(&utworzone, &k)?;
            }
        }
        Ok(())
    }

    fn odswiez(&self) {
        if self.prawdziwe {
            use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
        }
    }

    // ---------- skojarzenia ----------

    /// Typ pliku, w którym otwiera się dziś rozszerzenie.
    fn obecny(&self, r: &str) -> Option<String> {
        let niepusty = |w: Option<Wartosc>| w.and_then(|w| w.jako_tekst()).filter(|t| !t.is_empty());
        if self.prawdziwe {
            let fe = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{r}");
            niepusty(rejestr::czytaj(&format!(r"{fe}\UserChoiceLatest\ProgId"), "ProgId"))
                .or_else(|| niepusty(rejestr::czytaj(&format!(r"{fe}\UserChoice"), "ProgId")))
                .or_else(|| niepusty(rejestr::czytaj_klasy(&format!(".{r}"), "")))
        } else {
            niepusty(rejestr::czytaj(&self.klasa(&format!(".{r}")), ""))
        }
    }

    pub fn stan(&self) -> Vec<Skojarzenie> {
        ROZSZERZENIA
            .iter()
            .map(|(r, _)| {
                let obecny = self.obecny(r);
                let nasze = obecny.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(&typ(r)));
                Skojarzenie {
                    rozszerzenie: r.to_string(),
                    nasze,
                    inny_program: obecny.filter(|_| !nasze).map(|o| nazwa_programu(&o).unwrap_or(o)),
                }
            })
            .collect()
    }

    pub fn ustaw(&self, rozszerzenia: &[String], okno_exe: &Path) -> Wynik<()> {
        let exe = sciezka_exe(okno_exe)?;
        let mut wybrane = Vec::new();
        for r in rozszerzenia {
            let n = r.trim_start_matches('.').to_lowercase();
            match ROZSZERZENIA.iter().find(|(z, _)| *z == n) {
                Some(z) => wybrane.push(z),
                None => return Err(format!("Rozszerzenia „{r}” nie można skojarzyć.")),
            }
        }
        for (r, _) in ROZSZERZENIA {
            if !wybrane.iter().any(|(w, _)| w == r) {
                self.oddaj(r)?;
            }
        }
        if wybrane.is_empty() {
            self.usun_wpisy(|s, n| self.zgloszenie(s, n))?;
        }
        for (r, opis) in wybrane {
            self.przejmij(r, opis, &exe)?;
        }
        self.odswiez();
        Ok(())
    }

    /// Czy domyślna wartość rozszerzenia wskazuje teraz na nas.
    fn domyslne_nasze(&self, r: &str) -> bool {
        rejestr::czytaj(&self.klasa(&format!(".{r}")), "")
            .and_then(|w| w.jako_tekst())
            .is_some_and(|w| w.eq_ignore_ascii_case(&typ(r)))
    }

    fn przejmij(&self, r: &str, opis: &str, exe: &str) -> Wynik<()> {
        let typ = typ(r);
        let t = self.klasa(&typ);
        self.wpisz(&t, "", opis)?;
        self.wpisz(&format!(r"{t}\DefaultIcon"), "", &format!("\"{exe}\",0"))?;
        self.wpisz(&format!(r"{t}\shell\open\command"), "", &format!("\"{exe}\" \"%1\""))?;

        let e = self.klasa(&format!(".{r}"));
        if !self.domyslne_nasze(r) {
            // brak wpisu w kopii oznacza, że wcześniej nie było żadnej wartości
            let kopia = self.dziennik("Poprzednie");
            match rejestr::czytaj(&e, "") {
                Some(w) => rejestr::zapisz(&kopia, &format!(".{r}"), &w)?,
                None => rejestr::usun_wartosc(&kopia, &format!(".{r}"))?,
            }
            self.odnotuj_klucze(&e)?;
            rejestr::zapisz(&e, "", &Wartosc::tekst(&typ))?;
        }
        self.wpisz(&format!(r"{e}\OpenWithProgids"), &typ, "")?;

        // zgłoszenie do listy aplikacji domyślnych w Ustawieniach
        let c = self.nasze("Capabilities");
        self.wpisz(&c, "ApplicationName", PROGRAM)?;
        self.wpisz(&c, "ApplicationDescription", "Archiwa: pakowanie, szyfrowanie i naprawa")?;
        self.wpisz(&format!(r"{c}\FileAssociations"), &format!(".{r}"), &typ)?;
        self.wpisz(&format!(r"{}\RegisteredApplications", self.korzen), PROGRAM, &c)
    }

    /// Przywraca poprzednią wartość domyślną, o ile nadal wskazuje na nas.
    fn oddaj(&self, r: &str) -> Wynik<()> {
        let kropka = format!(".{r}");
        let e = self.klasa(&kropka);
        let kopia = self.dziennik("Poprzednie");
        if self.domyslne_nasze(r) {
            match rejestr::czytaj(&kopia, &kropka) {
                Some(w) => rejestr::zapisz(&e, "", &w)?,
                None => rejestr::usun_wartosc(&e, "")?,
            }
        }
        rejestr::usun_wartosc(&kopia, &kropka)?;
        let (typ, zgloszenia) = (self.klasa(&typ(r)), self.nasze(r"Capabilities\FileAssociations"));
        self.usun_wpisy(|s, n| w_kluczu(s, &typ) || w_kluczu(s, &e) || (s == zgloszenia && n == kropka))
    }

    fn zgloszenie(&self, sciezka: &str, nazwa: &str) -> bool {
        w_kluczu(sciezka, &self.nasze("Capabilities"))
            || (nazwa == PROGRAM && sciezka == format!(r"{}\RegisteredApplications", self.korzen))
    }

    // ---------- menu ----------

    fn miejsca_menu(&self) -> Vec<(String, &'static str, &'static [Polecenie])> {
        // Na archiwach pojawiają się obie grupy, dlatego mają różne klucze i napisy.
        let mut m = vec![
            (self.klasa(r"*\shell\SzyfroWizer"), PROGRAM, DLA_WSZYSTKICH),
            (self.klasa(r"Directory\shell\SzyfroWizer"), PROGRAM, DLA_WSZYSTKICH),
        ];
        for (r, _) in ROZSZERZENIA {
            m.push((
                self.klasa(&format!(r"SystemFileAssociations\.{r}\shell\SzyfroWizer.archiwum")),
                "SzyfroWizer: archiwum",
                if *r == "szw" { DLA_SZW } else { DLA_ARCHIWOW },
            ));
        }
        m
    }

    pub fn menu(&self, wlacz: bool, okno_exe: &Path) -> Wynik<()> {
        let exe = if wlacz { sciezka_exe(okno_exe)? } else { String::new() };
        let miejsca = self.miejsca_menu();
        // także stare polecenia, gdyby nowa wersja miała ich mniej
        self.usun_wpisy(|s, _| miejsca.iter().any(|(k, _, _)| w_kluczu(s, k)))?;
        if wlacz {
            for (klucz, napis, polecenia) in &miejsca {
                self.wpisz(klucz, "MUIVerb", napis)?;
                self.wpisz(klucz, "Icon", &format!("\"{exe}\",0"))?;
                // pusta wartość każe Windows szukać podmenu w podkluczu `shell`
                self.wpisz(klucz, "SubCommands", "")?;
                for (id, tekst, akcja) in *polecenia {
                    let p = format!(r"{klucz}\shell\{id}");
                    self.wpisz(&p, "MUIVerb", tekst)?;
                    // bez tego Windows ukrywa polecenie przy zaznaczeniu ponad 15 plików
                    self.wpisz(&p, "MultiSelectModel", "Player")?;
                    self.wpisz(&format!(r"{p}\command"), "", &format!("\"{exe}\" --akcja {akcja} \"%1\""))?;
                }
            }
        }
        self.odswiez();
        Ok(())
    }

    pub fn wskazuja(&self, okno_exe: &Path) -> bool {
        let Ok(exe) = sciezka_exe(okno_exe) else { return false };
        let poczatek = format!("\"{}\"", exe.to_lowercase());
        rejestr::nazwy_wartosci(&self.dziennik("Wpisane"))
            .iter()
            .filter_map(|w| w.split_once('\t'))
            .filter(|(s, _)| s.ends_with(r"\command"))
            .filter_map(|(s, n)| rejestr::czytaj(s, n).and_then(|w| w.jako_tekst()))
            .any(|t| t.to_lowercase().starts_with(&poczatek))
    }

    pub fn cofnij(&self) -> Wynik<()> {
        for (r, _) in ROZSZERZENIA {
            self.oddaj(r)?;
        }
        self.usun_wpisy(|_, _| true)?;
        // klucze, w których ktoś dopisał coś swojego, zostają; przestajemy je pamiętać
        let utworzone = self.dziennik("Utworzone");
        for k in rejestr::nazwy_wartosci(&utworzone) {
            rejestr::usun_wartosc(&utworzone, &k)?;
        }
        for n in ["Utworzone", "Wpisane", "Poprzednie"] {
            rejestr::usun_gdy_pusty(&self.dziennik(n))?;
        }
        rejestr::usun_gdy_pusty(&self.nasze("Skojarzenia"))?;
        rejestr::usun_gdy_pusty(&format!(r"{}\{PROGRAM}", self.korzen))?;
        self.odswiez();
        Ok(())
    }
}

/// Nasz typ pliku, np. `SzyfroWizer.zip`.
fn typ(r: &str) -> String {
    format!("{PROGRAM}.{r}")
}

fn sciezka_exe(p: &Path) -> Wynik<String> {
    let t = p.to_str().ok_or("Nieprawidłowa ścieżka programu.")?;
    let t = t.strip_prefix(r"\\?\").unwrap_or(t);
    // `%` w ścieżce zostałby odczytany jako parametr polecenia
    if !Path::new(t).is_absolute() || !Path::new(t).is_file() || t.contains(['"', '%']) {
        return Err(format!("Nie ma programu pod ścieżką „{t}” albo ścieżka zawiera niedozwolony znak."));
    }
    Ok(t.to_string())
}

/// Nazwa programu dla typu pliku, np. „WinRAR”.
fn nazwa_programu(typ: &str) -> Option<String> {
    use windows_sys::Win32::UI::Shell::{AssocQueryStringW, ASSOCSTR_FRIENDLYAPPNAME};
    let t: Vec<u16> = typ.encode_utf16().chain([0]).collect();
    let mut b = [0u16; 512];
    let mut ile = b.len() as u32;
    let hr = unsafe {
        AssocQueryStringW(0, ASSOCSTR_FRIENDLYAPPNAME, t.as_ptr(), std::ptr::null(), b.as_mut_ptr(), &mut ile)
    };
    let k = b.iter().position(|&z| z == 0)?;
    (hr == 0 && k > 0).then(|| String::from_utf16_lossy(&b[..k]))
}

/// Dostęp do rejestru dla testów.
#[doc(hidden)]
pub mod do_testow {
    pub use crate::rejestr::{czytaj, istnieje, nazwy_wartosci, podklucze, usun_gdy_pusty, usun_wartosc, zapisz, Wartosc};
}
