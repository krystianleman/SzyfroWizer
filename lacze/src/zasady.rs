//! Co wolno programowi z zewnątrz. Rzeczy nieodwracalne wymagają `potwierdzam: true`, a użytkownik może ich zabronić całkiem.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Zgody {
    /// sterowanie otwartym oknem
    pub okno: bool,
    /// pliki źródłowe do Kosza po udanej pracy
    pub kosz: bool,
    pub nadpisywanie: bool,
    /// usuwanie zamków, haseł i harmonogramów, zmiana hasła i klucza komputera
    pub usuwanie: bool,
    pub wylaczanie: bool,
}
impl Default for Zgody {
    fn default() -> Self {
        Zgody { okno: true, kosz: true, nadpisywanie: true, usuwanie: true, wylaczanie: false }
    }
}
fn plik() -> Option<PathBuf> {
    dziennik::folder().map(|f| f.join("api.json"))
}
impl Zgody {
    /// Nieczytelny plik znaczy „nic ryzykownego”, a nie „wszystko wolno”.
    pub fn wczytaj() -> Zgody {
        match plik().map(std::fs::read) {
            Some(Ok(b)) => serde_json::from_slice(&b).unwrap_or(Zgody { okno: true, kosz: false, nadpisywanie: false, usuwanie: false, wylaczanie: false }),
            _ => Zgody::default(),
        }
    }
    pub fn zapisz(&self) -> Result<(), String> {
        let p = plik().ok_or("brak folderu danych")?;
        let zle = |e: std::io::Error| format!("nie mogę zapisać ustawień: {e}");
        std::fs::create_dir_all(p.parent().unwrap_or(Path::new("."))).map_err(zle)?;
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?).map_err(zle)?;
        std::fs::rename(&tmp, &p).map_err(zle)
    }
}

/// Polecenia dostępne z zewnątrz. Nie ma tu odczytu zapisanych haseł, kopii klucza komputera ani zmian w Windows (skojarzenia, menu).
const DOZWOLONE: [&str; 35] = [
    "spakuj", "zaszyfruj", "rozpakuj", "odszyfruj", "lista", "info", "sprawdz", "napraw", "prognoza", "zadania", "pauza", "wznow", "anuluj", "kolejnosc", "przejmij",
    "przerwij_wszystko", "wznow_wszystko", "plan", "plan_anuluj", "harmonogram_lista", "harmonogram_zapisz", "harmonogram_usun", "harmonogram_wlacz", "harmonogram_uruchom",
    "klucz_nowy", "klucz_komputera", "klucz_komputera_wczytaj", "klucz_komputera_uzywaj", "klucz_komputera_nowy", "zamek_dodaj", "zamek_usun", "zmien_haslo",
    "hasla_lista", "hasla_dodaj", "hasla_usun",
];

fn t<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn istnieje(s: &str) -> bool {
    !s.is_empty() && (Path::new(s).exists() || Path::new(&format!("{s}.001")).exists())
}

/// None: polecenie bezpieczne. Some: (czy użytkownik na to pozwala, co się stanie).
fn ryzyko(p: &Value, z: &Zgody) -> Option<(bool, String)> {
    let cmd = t(p, "cmd");
    if t(p, "po_sukcesie") == "kosz" || t(&p["wpis"]["ustawienia"], "po_sukcesie") == "kosz" {
        return Some((z.kosz, "po udanej pracy pliki źródłowe trafią do Kosza".into()));
    }
    let r = match cmd {
        "rozpakuj" | "odszyfruj" if t(p, "kolizja") == "nadpisz" => (z.nadpisywanie, format!("pliki o tych samych nazwach w „{}” zostaną nadpisane", t(p, "cel"))),
        "spakuj" | "zaszyfruj" | "napraw" if istnieje(t(p, "cel")) => (z.nadpisywanie, format!("plik „{}” już istnieje i zostanie zastąpiony", t(p, "cel"))),
        "plan" if t(p, "co") == "wylacz" => (z.wylaczanie, "komputer zostanie wyłączony".into()),
        "zamek_usun" => (z.usuwanie, format!("tym hasłem lub kluczem nie da się już otworzyć „{}”", t(p, "archiwum"))),
        "zmien_haslo" => (z.usuwanie, format!("dotychczasowe hasło przestanie otwierać „{}”", t(p, "archiwum"))),
        "harmonogram_usun" => (z.usuwanie, "zadanie automatycznej archiwizacji zostanie usunięte".into()),
        "hasla_usun" => (z.usuwanie, "hasło zniknie z listy domyślnych i nie da się go odzyskać".into()),
        "klucz_komputera_nowy" | "klucz_komputera_uzywaj" => (z.usuwanie, "nowe archiwa bez hasła będzie zamykał inny klucz niż dotąd".into()),
        "anuluj" if !t(p, "id").starts_with(crate::ZNAK) => (true, "to zadanie zlecił człowiek; anulowanie kasuje jego postęp".into()),
        _ => return None,
    };
    Some(r)
}

pub fn sprawdz(p: &Value, z: &Zgody) -> Result<(), String> {
    let cmd = t(p, "cmd");
    if !DOZWOLONE.contains(&cmd) {
        return Err(format!("polecenie „{cmd}” nie jest dostępne przez API"));
    }
    match ryzyko(p, z) {
        None => Ok(()),
        Some((false, co)) => Err(format!("użytkownik nie pozwolił na to w ustawieniach API ({co}). Zmienić może to tylko on, w oknie SzyfroWizera: „API dla AI”.")),
        Some((true, _)) if p["potwierdzam"] == true => Ok(()),
        Some((true, co)) => Err(format!("to wymaga zgody użytkownika: {co}. Zapytaj go i dopiero po jego zgodzie powtórz z „potwierdzam”: true.")),
    }
}

#[cfg(test)]
mod testy {
    use super::*;
    use serde_json::json;

    #[test]
    fn ryzykowne_wymagaja_zgody() {
        let z = Zgody::default();
        let jest = std::env::current_exe().unwrap();
        for (v, wolno) in [
            (json!({"cmd": "hasla_pokaz", "potwierdzam": true}), "nie jest dostępne"),
            (json!({"cmd": "klucz_komputera_kopia", "potwierdzam": true}), "nie jest dostępne"),
            (json!({"cmd": "odinstaluj", "potwierdzam": true}), "nie jest dostępne"),
            (json!({"cmd": "spakuj", "cel": "Z:/nie/ma.szw"}), ""),
            (json!({"cmd": "spakuj", "cel": "Z:/nie/ma.szw", "po_sukcesie": "kosz"}), "zapytaj"),
            (json!({"cmd": "spakuj", "cel": "Z:/nie/ma.szw", "po_sukcesie": "kosz", "potwierdzam": true}), ""),
            (json!({"cmd": "spakuj", "cel": jest}), "zapytaj"),
            (json!({"cmd": "napraw", "cel": jest, "potwierdzam": "true"}), "zapytaj"),
            (json!({"cmd": "rozpakuj", "kolizja": "nadpisz"}), "zapytaj"),
            (json!({"cmd": "plan", "co": "przerwa"}), ""),
            (json!({"cmd": "plan", "co": "wylacz", "potwierdzam": true}), "nie pozwolił"),
            (json!({"cmd": "anuluj", "id": "api-1-1"}), ""),
            (json!({"cmd": "anuluj", "id": "z12"}), "zapytaj"),
            (json!({"cmd": "harmonogram_zapisz", "wpis": {"ustawienia": {"po_sukcesie": "kosz"}}}), "zapytaj"),
            (json!({"cmd": "hasla_usun", "hid": "1"}), "zapytaj"),
        ] {
            let w = sprawdz(&v, &z);
            match wolno {
                "" => assert_eq!(w, Ok(()), "{v}"),
                s => assert!(w.as_ref().is_err_and(|e| e.to_lowercase().contains(s)), "{v}: {w:?}"),
            }
        }
        let z = Zgody { wylaczanie: true, kosz: false, ..z };
        assert!(sprawdz(&json!({"cmd": "plan", "co": "wylacz", "potwierdzam": true}), &z).is_ok());
        assert!(sprawdz(&json!({"cmd": "spakuj", "po_sukcesie": "kosz", "potwierdzam": true}), &z).unwrap_err().contains("nie pozwolił"));
    }
}
