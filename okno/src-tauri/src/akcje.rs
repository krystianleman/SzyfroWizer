//! Wywołania z Eksploratora: `SzyfroWizer.exe --akcja rozpakuj PLIK...`.
use serde::Serialize;
use std::path::Path;

pub const ZNANE: [&str; 6] = ["spakuj", "rozpakuj", "rozpakuj-tutaj", "zaszyfruj", "odszyfruj", "sprawdz"];

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Akcja {
    /// Pusta = otwórz archiwum lub folder.
    pub akcja: String,
    pub pliki: Vec<String>,
}

/// `argumenty` bez nazwy programu. Ścieżki względne liczone od `folder` wywołującego.
pub fn czytaj(argumenty: &[String], folder: &Path) -> Option<Akcja> {
    let mut akcja = String::new();
    let mut pliki = Vec::new();
    let mut i = 0;
    while i < argumenty.len() {
        let a = &argumenty[i];
        if a == "--akcja" {
            i += 1;
            if let Some(n) = argumenty.get(i).filter(|n| ZNANE.contains(&n.as_str())) {
                akcja = n.clone();
            }
        } else if !a.is_empty() && !a.starts_with("--") {
            pliki.push(folder.join(a).to_string_lossy().into_owned());
        }
        i += 1;
    }
    (!pliki.is_empty()).then_some(Akcja { akcja, pliki })
}

#[cfg(test)]
mod testy {
    use super::*;
    fn s(x: &[&str]) -> Vec<String> {
        x.iter().map(|x| x.to_string()).collect()
    }
    #[test]
    fn czyta_akcje() {
        let f = Path::new(r"D:\praca");
        assert_eq!(czytaj(&[], f), None);
        assert_eq!(czytaj(&s(&["--akcja", "spakuj"]), f), None);
        assert_eq!(czytaj(&s(&["--akcja", "rozpakuj", r"F:\a b.szw", "c.zip"]), f), Some(Akcja { akcja: "rozpakuj".into(), pliki: s(&[r"F:\a b.szw", r"D:\praca\c.zip"]) }));
        assert_eq!(czytaj(&s(&["--akcja", "format", r"F:\a.szw"]), f).unwrap().akcja, "");
        assert_eq!(czytaj(&s(&[r"F:\a.szw"]), f).unwrap().akcja, "");
    }
}
