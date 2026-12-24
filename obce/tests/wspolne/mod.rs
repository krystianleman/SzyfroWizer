//! Pomocnicze rzeczy testów: folder roboczy, drzewo plików, porównywanie, 7-Zip.
#![allow(dead_code)]

use obce::{Kolizja, Podsumowanie, Wynik};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Domyślne miejsce 7-Zipa; inne podaje zmienna `SZW_7ZIP`.
const SIEDEM_ZIP: &str = r"C:\Program Files\7-Zip\7z.exe";
pub const HASLO: &str = "Zażółć gęślą 123!";
/// 7-Zip nie tworzy ZIP z AES i hasłem z polskimi literami („Parametr jest niepoprawny”).
pub const HASLO_ASCII: &str = "Tajne haslo 123!";

/// Folder testu, usuwany na końcu (także po błędzie).
pub struct Roboczy(pub PathBuf);

impl Roboczy {
    pub fn nowy(nazwa: &str) -> Self {
        // postać \\?\, bo testy tworzą ścieżki dłuższe niż 260 znaków
        let p = std::env::temp_dir().join(format!(r"szw_testy\obce\{nazwa}_{}", std::process::id()));
        let p = PathBuf::from(format!(r"\\?\{}", p.display()));
        fs::create_dir_all(&p).unwrap();
        Roboczy(p)
    }
    pub fn p(&self, n: &str) -> PathBuf {
        self.0.join(n)
    }
}

impl Drop for Roboczy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn chwila(s: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(s)
}

pub fn zapisz(p: &Path, dane: &[u8], czas: u64) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, dane).unwrap();
    fs::File::options().write(true).open(p).unwrap().set_modified(chwila(czas)).unwrap();
}

/// Bajty pozornie losowe, ale zawsze te same.
pub fn szum(n: usize, mut z: u64) -> Vec<u8> {
    (0..n)
        .map(|_| {
            z ^= z << 13;
            z ^= z >> 7;
            z ^= z << 17;
            z as u8
        })
        .collect()
}

/// Polskie nazwy, puste pliki i foldery, dane ściśliwe i losowe, bardzo długa ścieżka.
pub fn drzewo(w: &Path) {
    zapisz(&w.join("Zażółć gęślą jaźń.txt"), "Pchnąć w tę łódź jeża.\r\n".repeat(3000).as_bytes(), 1_625_140_802);
    zapisz(&w.join("ŁÓDŹ/zima.bin"), &szum(700_000, 7), 1_612_180_800);
    zapisz(&w.join("ŁÓDŹ/pusty.dat"), b"", 1_500_000_000);
    zapisz(&w.join("ŁÓDŹ/b/jeden"), b"x", 1_400_000_000);
    zapisz(&w.join("zera.bin"), &vec![0; 3_000_000], 1_700_000_000);
    fs::create_dir_all(w.join("pusty folder")).unwrap();
    let dluga = (0..5).fold(w.to_path_buf(), |p, i| p.join(format!("{i}_{}", "bardzo_długi_folder_".repeat(3))));
    zapisz(&dluga.join("na końcu.txt"), b"daleko", 1_650_000_000);
    assert!(dluga.as_os_str().len() > 300);
}

/// Względna ścieżka -> (zawartość albo None dla folderu, czas pliku w sekundach).
pub type Obraz = BTreeMap<String, (Option<Vec<u8>>, u64)>;

pub fn obraz(w: &Path) -> Obraz {
    fn idz(korzen: &Path, p: &Path, o: &mut Obraz) {
        for w in fs::read_dir(p).unwrap() {
            let w = w.unwrap();
            let nazwa = w.path().strip_prefix(korzen).unwrap().to_string_lossy().replace('\\', "/");
            if w.file_type().unwrap().is_dir() {
                o.insert(nazwa, (None, 0));
                idz(korzen, &w.path(), o);
            } else {
                let czas = w.metadata().unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap();
                o.insert(nazwa, (Some(fs::read(w.path()).unwrap()), czas.as_secs()));
            }
        }
    }
    let mut o = Obraz::new();
    idz(w, w, &mut o);
    o
}

/// Jak assert_eq, ale bez wypisywania megabajtów.
pub fn te_same(a: &Obraz, b: &Obraz, opis: &str) {
    let nazwy = |o: &Obraz| o.keys().cloned().collect::<Vec<_>>();
    assert_eq!(nazwy(a), nazwy(b), "{opis}: inne nazwy");
    for (n, (dane, czas)) in a {
        assert!(*dane == b[n].0, "{opis}: inna zawartość {n}");
        assert_eq!(*czas, b[n].1, "{opis}: inny czas {n}");
    }
}

/// Zawartość folderu jako lista wejściowa dla `spakuj`.
pub fn wejscie(w: &Path) -> Vec<(PathBuf, String)> {
    fs::read_dir(w)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (e.path(), e.file_name().into_string().unwrap())
        })
        .collect()
}

pub fn wypakuj(plik: &Path, cel: &Path, haslo: Option<&str>) -> Wynik<Podsumowanie> {
    obce::rozpakuj(plik, cel, None, haslo, Kolizja::Nadpisz, &mut |_, _| true)
}

/// Uruchamia 7-Zip; ścieżki bez `\\?\`, bo nie wszystkie przełączniki je znoszą.
/// Zwraca false (i wypisuje NOT_RUN), gdy 7-Zipa nie ma na komputerze.
pub fn siedem(argumenty: &[&str], folder: &Path) -> bool {
    let program = std::env::var_os("SZW_7ZIP").map_or_else(|| PathBuf::from(SIEDEM_ZIP), PathBuf::from);
    if !program.is_file() {
        println!("NOT_RUN: brak 7-Zipa ({}), pomijam porównanie", program.display());
        return false;
    }
    let krotka = |t: &str| t.replace(r"\\?\", "");
    let w = Command::new(program)
        .args(argumenty.iter().map(|a| krotka(a)))
        .current_dir(krotka(&folder.to_string_lossy()))
        .output()
        .unwrap();
    assert!(
        w.status.success(),
        "7z {argumenty:?}: {}{}",
        String::from_utf8_lossy(&w.stdout),
        String::from_utf8_lossy(&w.stderr)
    );
    true
}

pub fn t(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Po błędzie w folderze nie może zostać żaden plik tymczasowy.
pub fn bez_smieci(w: &Path) {
    if w.exists() {
        for n in obraz(w).keys() {
            assert!(!n.contains(".szw_"), "został plik tymczasowy {n}");
        }
    }
}
