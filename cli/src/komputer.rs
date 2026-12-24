//! Klucz tego komputera: szyfrowanie bez hasła. Powstaje sam przy pierwszym użyciu i leży
//! w profilu użytkownika, zaszyfrowany przez Windows (DPAPI), więc odczyta go tylko to konto.
//! Plik jest poza folderem programu: przetrwa aktualizację i odinstalowanie.
use rdzen::{blad, Wynik};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use szyfry::KluczPrywatny;

#[derive(Serialize, Deserialize)]
struct Pozycja {
    odcisk: String,
    /// tekst pliku .szwklucz po DPAPI, szesnastkowo
    klucz: String,
    /// użytkownik ma kopię poza tym komputerem
    kopia: bool,
}
/// Pierwszy klucz zamyka nowe archiwa, wszystkie otwierają. Klucz z wczytanej kopii staje na początku tylko przez `uzywaj`.
#[derive(Serialize, Deserialize, Default)]
struct Spis {
    klucze: Vec<Pozycja>,
}

static ZAPIS: Mutex<()> = Mutex::new(());

pub struct Stan {
    pub odcisk: Option<String>,
    pub kopia: bool,
    pub ile: usize,
    /// odciski pozostałych kluczy: tylko otwierają
    pub inne: Vec<String>,
}

fn plik() -> Wynik<PathBuf> {
    let f = std::env::var_os("SZW_DANE").map(PathBuf::from).or_else(|| std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("SzyfroWizer")));
    Ok(f.ok_or("Windows nie podał folderu danych użytkownika")?.join("klucze_komputera.json"))
}
fn czytaj() -> Wynik<Spis> {
    let p = plik()?;
    match std::fs::read(&p) {
        // uszkodzonego pliku nie zastępujemy nowym: z nim przepadłby klucz do archiwów
        Ok(b) => serde_json::from_slice(&b).map_err(|_| format!("plik kluczy tego komputera jest uszkodzony: „{}”", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Spis::default()),
        Err(e) => blad(format!("nie mogę odczytać kluczy tego komputera: {e}")),
    }
}
fn odsun(p: &Pozycja) -> Option<KluczPrywatny> {
    let b: Option<Vec<u8>> = p.klucz.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
    let t = String::from_utf8(harmonogram::dpapi(&b?, false)?).ok()?;
    KluczPrywatny::wczytaj(&t, None).ok().filter(|k| k.odcisk() == p.odcisk)
}
fn pozycja(k: &KluczPrywatny, kopia: bool) -> Wynik<Pozycja> {
    let b = harmonogram::dpapi(k.zapisz(None)?.as_bytes(), true).ok_or("Windows nie zdołał zabezpieczyć klucza")?;
    let p = Pozycja { odcisk: k.odcisk(), klucz: b.iter().map(|b| format!("{b:02x}")).collect(), kopia };
    // zanim cokolwiek zostanie tym kluczem zamknięte, musi dać się odczytać
    if odsun(&p).is_none() {
        return blad("Windows nie odczytał zapisanego klucza");
    }
    Ok(p)
}

/// Zmiana spisu pod blokadą także między procesami (okno i zadanie z harmonogramu).
fn zmien<T>(f: impl FnOnce(&mut Spis) -> Wynik<T>) -> Wynik<T> {
    let _z = ZAPIS.lock().unwrap_or_else(|e| e.into_inner());
    let p = plik()?;
    let zle = |e: std::io::Error| format!("nie mogę zapisać klucza tego komputera: {e}");
    std::fs::create_dir_all(p.parent().ok_or("zła ścieżka danych")?).map_err(zle)?;
    let blokada = std::fs::File::create(p.with_extension("lock")).map_err(zle)?;
    blokada.lock().map_err(zle)?;
    let mut s = czytaj()?;
    let w = f(&mut s)?;
    let tmp = p.with_extension("nowy");
    let b = serde_json::to_vec_pretty(&s).map_err(|e| e.to_string())?;
    std::fs::File::create(&tmp).and_then(|mut x| std::io::Write::write_all(&mut x, &b).and_then(|_| x.sync_all())).map_err(zle)?;
    std::fs::rename(&tmp, &p).map_err(zle)?;
    Ok(w)
}

fn aktywny_w(s: &mut Spis) -> Wynik<KluczPrywatny> {
    match s.klucze.first() {
        Some(p) => odsun(p).ok_or_else(|| "klucza tego komputera nie da się odczytać na tym koncie Windows; wczytaj jego kopię w oknie „Klucze”".to_string()),
        None => {
            let k = KluczPrywatny::generuj()?;
            s.klucze.push(pozycja(&k, false)?);
            Ok(k)
        }
    }
}
/// Klucz do zamykania; przy pierwszym użyciu powstaje.
pub fn aktywny() -> Wynik<KluczPrywatny> {
    match czytaj()?.klucze.first().and_then(odsun) {
        Some(k) => Ok(k),
        None => zmien(aktywny_w),
    }
}
/// Klucze do otwierania. Kłopot z nimi nie może przeszkodzić w otwarciu archiwum hasłem.
pub fn wszystkie() -> Vec<KluczPrywatny> {
    czytaj().map(|s| s.klucze.iter().filter_map(odsun).collect()).unwrap_or_default()
}
pub fn stan() -> Wynik<Stan> {
    let s = czytaj()?;
    let p = s.klucze.first();
    Ok(Stan { odcisk: p.map(|p| p.odcisk.clone()), kopia: p.is_some_and(|p| p.kopia), ile: s.klucze.len(), inne: s.klucze.iter().skip(1).map(|p| p.odcisk.clone()).collect() })
}
/// Zapisuje kopię funkcją `zapisz` i odnotowuje, że istnieje.
pub fn kopia(zapisz: impl FnOnce(&KluczPrywatny) -> Wynik<()>) -> Wynik<()> {
    zmien(|s| {
        let k = aktywny_w(s)?;
        zapisz(&k)?;
        s.klucze[0].kopia = true;
        Ok(())
    })
}
/// Wczytuje kopię z innego komputera albo sprzed reinstalacji. Dotychczasowe klucze zostają.
/// Kopia może być cudza, więc komputer bez klucza najpierw dostaje własny: wczytany tylko otwiera.
pub fn dodaj(k: &KluczPrywatny) -> Wynik<()> {
    zmien(|s| {
        let nowa = pozycja(k, true)?;
        if s.klucze.is_empty() {
            aktywny_w(s)?;
        }
        match s.klucze.iter().position(|p| p.odcisk == nowa.odcisk) {
            Some(i) => s.klucze[i] = nowa,
            None => s.klucze.push(nowa),
        }
        Ok(())
    })
}
/// Od teraz nowe archiwa zamyka klucz o tym odcisku (np. po przenosinach). Dotychczasowy nadal otwiera.
pub fn uzywaj(odcisk: &str) -> Wynik<()> {
    zmien(|s| {
        let i = s.klucze.iter().position(|p| p.odcisk.eq_ignore_ascii_case(odcisk.trim())).ok_or("na tym komputerze nie ma klucza o takim odcisku")?;
        if odsun(&s.klucze[i]).is_none() {
            return blad("tego klucza nie da się odczytać na tym koncie Windows; wczytaj jego kopię jeszcze raz");
        }
        s.klucze[..=i].rotate_right(1);
        Ok(())
    })
}
