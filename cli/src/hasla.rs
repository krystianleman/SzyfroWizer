//! Hasła domyślne: pula, którą program próbuje sam, zanim zapyta użytkownika.
//! Leży w profilu, zaszyfrowana przez Windows (DPAPI), tak jak klucz komputera: odczyta ją tylko to konto.
use crate::komputer::{plik_danych, podmien};
use crate::polecenia::{to_szw, Polecenie};
use rdzen::format::Archiwum;
use rdzen::{blad, Praca, Wynik, ANULOWANO};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

/// Każda próba na archiwum SZW to z założenia wolne liczenie klucza, nawet ok. sekundy.
const NAJWIECEJ: usize = 50;
const ZABLOKOWANA: &str = "haseł domyślnych nie da się odczytać na tym koncie Windows";

#[derive(Serialize, Deserialize, Clone)]
struct Haslo {
    id: u64,
    nazwa: String,
    haslo: String,
}

static ZAPIS: Mutex<()> = Mutex::new(());
/// Ostatnio trafione idzie pierwsze: archiwa z jednego miejsca mają zwykle to samo hasło.
static TRAFIONE: AtomicU64 = AtomicU64::new(0);

fn czytaj() -> Wynik<Vec<Haslo>> {
    match std::fs::read(plik_danych("hasla_domyslne.dat")?) {
        Ok(b) => harmonogram::dpapi(&b, false).and_then(|b| serde_json::from_slice(&b).ok()).ok_or(ZABLOKOWANA.into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => blad(format!("nie mogę odczytać haseł domyślnych: {e}")),
    }
}

/// Nieczytelnej puli nie zastępuje nową: zmiana kończy się wtedy błędem.
fn zmien(f: impl FnOnce(&mut Vec<Haslo>) -> Wynik<()>) -> Wynik<Value> {
    let _z = ZAPIS.lock().unwrap_or_else(|e| e.into_inner());
    let p = plik_danych("hasla_domyslne.dat")?;
    let zle = |e: std::io::Error| format!("nie mogę zapisać haseł domyślnych: {e}");
    std::fs::create_dir_all(p.parent().ok_or("zła ścieżka danych")?).map_err(zle)?;
    let blokada = std::fs::File::create(p.with_extension("lock")).map_err(zle)?;
    blokada.lock().map_err(zle)?;
    let mut h = czytaj()?;
    f(&mut h)?;
    let b = harmonogram::dpapi(&serde_json::to_vec(&h).map_err(|e| e.to_string())?, true).ok_or("Windows nie zdołał zabezpieczyć haseł")?;
    podmien(&p, &b).map_err(zle)?;
    Ok(spis(&h))
}

/// Bez samych haseł: te podaje tylko `pokaz`.
fn spis(h: &[Haslo]) -> Value {
    json!({"hasla": h.iter().map(|h| json!({"id": h.id.to_string(), "nazwa": h.nazwa})).collect::<Vec<_>>()})
}
pub fn lista() -> Wynik<Value> {
    Ok(spis(&czytaj()?))
}
pub fn dodaj(nazwa: &str, haslo: &str) -> Wynik<Value> {
    if haslo.is_empty() {
        return blad("wpisz hasło");
    }
    zmien(|h| {
        if let Some(x) = h.iter().find(|x| x.haslo == haslo) {
            return blad(format!("to hasło już jest na liście: „{}”", x.nazwa));
        }
        if h.len() >= NAJWIECEJ {
            return blad(format!("haseł domyślnych może być najwyżej {NAJWIECEJ}"));
        }
        let id = h.iter().map(|x| x.id).max().unwrap_or(0) + 1;
        let nazwa = Some(nazwa.trim()).filter(|n| !n.is_empty()).map_or(format!("Hasło {id}"), |n| n.chars().take(60).collect());
        h.push(Haslo { id, nazwa, haslo: haslo.into() });
        Ok(())
    })
}
fn nr(id: &str) -> Wynik<u64> {
    id.parse().map_err(|_| "nie ma takiego hasła".into())
}
pub fn usun(id: &str) -> Wynik<Value> {
    let id = nr(id)?;
    zmien(|h| {
        let bylo = h.len();
        h.retain(|x| x.id != id);
        if h.len() == bylo { blad("nie ma takiego hasła") } else { Ok(()) }
    })
}
pub fn pokaz(id: &str) -> Wynik<Value> {
    let id = nr(id)?;
    czytaj()?.into_iter().find(|x| x.id == id).map(|x| json!({"haslo": x.haslo})).ok_or("nie ma takiego hasła".into())
}

/// Hasło wskazane przez API nazwą albo numerem, żeby nie trzeba było go podawać wprost.
pub fn po_nazwie(n: &str) -> Wynik<String> {
    let h = czytaj()?;
    let mut w = h.iter().filter(|x| x.nazwa == n);
    match (w.next(), w.next()) {
        (Some(x), None) => Ok(x.haslo.clone()),
        (Some(_), _) => blad(format!("na liście jest kilka haseł o nazwie „{n}”, podaj numer")),
        _ => h.iter().find(|x| x.id.to_string() == n).map(|x| x.haslo.clone()).ok_or(format!("na liście haseł domyślnych nie ma „{n}”")),
    }
}

pub enum Proba {
    /// hasło niepotrzebne, podane przez użytkownika albo nie ma czego próbować
    Zbedna,
    Trafione { nazwa: String, haslo: String },
    /// żadne nie pasuje: dopiero teraz trzeba zapytać
    Zadne,
}

/// Dobiera hasło, zanim ruszy właściwe polecenie, więc nieudane próby nie zostawiają śladów w folderze docelowym.
/// Kłopot z pulą lub archiwum nie jest tu błędem: polecenie zgłosi go samo.
pub fn dobierz(p: &Polecenie, pr: &Praca) -> Wynik<Proba> {
    if !(p.haslo.is_empty() && p.klucz.is_empty() && p.plik_klucz.is_empty()) {
        return Ok(Proba::Zbedna);
    }
    let mut hasla = czytaj().unwrap_or_default();
    if hasla.is_empty() {
        return Ok(Proba::Zbedna);
    }
    let we = Path::new(&p.archiwum);
    let sam_spis = matches!(p.cmd.as_str(), "lista" | "info");
    let archiwum = if to_szw(we) {
        let Ok(a) = Archiwum::otworz(we) else { return Ok(Proba::Zbedna) };
        if a.nag.krypto.is_none() || (sam_spis && (p.cmd == "info" || !a.nag.nazwy_ukryte)) || a.klucze(&p.dostep()?).is_ok() {
            return Ok(Proba::Zbedna);
        }
        Some(a)
    } else {
        match obce::lista(we, None) {
            Ok(l) if sam_spis || !l.iter().any(|w| w.zaszyfrowany) => return Ok(Proba::Zbedna),
            Err(e) if !e.starts_with("HASLO:") => return Ok(Proba::Zbedna),
            _ => None,
        }
    };
    // zamki tylko na klucz albo plik-klucz: same hasła nic tu nie pomogą, a komunikat ma mówić o kluczu
    if archiwum.as_ref().and_then(|a| a.nag.krypto.as_ref()).is_some_and(|k| !k.na_samo_haslo()) {
        return Ok(Proba::Zbedna);
    }
    let ostatnie = TRAFIONE.load(Relaxed);
    hasla.sort_by_key(|h| h.id != ostatnie);
    pr.postep.etap("Próbuję haseł domyślnych", 0);
    for h in hasla {
        pr.dalej()?;
        let pasuje = match &archiwum {
            Some(a) => {
                let mut d = szyfry::Dostep::default();
                d.haslo = h.haslo.clone();
                a.klucze(&d).is_ok()
            }
            None => match obce::haslo_pasuje(we, &h.haslo, &mut || pr.reg.bramka(&pr.st)) {
                Err(_) if pr.st.anulowane() => return blad(ANULOWANO),
                w => w.unwrap_or(false),
            },
        };
        if pasuje {
            TRAFIONE.store(h.id, Relaxed);
            return Ok(Proba::Trafione { nazwa: h.nazwa, haslo: h.haslo });
        }
    }
    Ok(Proba::Zadne)
}
