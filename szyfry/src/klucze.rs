//! Para kluczy: X25519 (klasyczny) + ML-KEM-768 (FIPS 203, odporny na komputery kwantowe).
//! Żeby otworzyć zamek, trzeba złamać oba naraz.
//!
//! Plik klucza to tekst `pole: wartość`. Ostatni wiersz to suma kontrolna wszystkich poprzednich;
//! wykrywa przypadkowe uszkodzenie. Przed celową zmianą chroni zgodność klucza z odciskiem.
use crate::{b64, blad, losowe, xchacha, Kdf, Wynik};
use aes_gcm::aead::{Aead, Payload};
use ml_kem::kem::{Decapsulate, Encapsulate, KeyExport};
use ml_kem::{DecapsulationKey768, EncapsulationKey768};
use std::fmt;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

const DL_X: usize = 32;
const DL_EK: usize = 1184;
const DL_CT: usize = 1088;
/// 32 bajty X25519 + 64 bajty ziarna ML-KEM (d, z)
const DL_PRYW: usize = 96;
const DL_PUB: usize = DL_X + DL_EK;

const TYT_PRYW: &str = "SzyfroWizer - klucz prywatny";
const TYT_PUB: &str = "SzyfroWizer - klucz publiczny";
const WERSJA: &str = "1";
const MAX_PLIK: usize = 64 * 1024;

/// To, co trafia do zamka: jednorazowy klucz X25519 i szyfrogram ML-KEM.
pub(crate) struct Szyfrogramy {
    pub x25519: [u8; DL_X],
    pub mlkem: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct KluczPubliczny {
    /// X25519 | ML-KEM-768
    bajty: Box<[u8; DL_PUB]>,
}

/// Sekret leży na stercie, więc przenoszenie wartości nie zostawia kopii; zerowany przy zwolnieniu.
#[derive(Clone)]
pub struct KluczPrywatny {
    sekret: Box<Zeroizing<[u8; DL_PRYW]>>,
    publiczny: KluczPubliczny,
}

impl fmt::Debug for KluczPubliczny {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KluczPubliczny({})", self.odcisk())
    }
}
impl fmt::Debug for KluczPrywatny {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KluczPrywatny({}, sekret ukryty)", self.odcisk())
    }
}

/// Klucz zamka z obu sekretów, obu szyfrogramów i obu kluczy publicznych (wszystko stałej długości).
fn polacz(sek_x: &[u8; 32], sek_m: &[u8], s: &Szyfrogramy, p: &KluczPubliczny) -> Zeroizing<[u8; 32]> {
    let mut h = blake3::Hasher::new_derive_key("SzyfroWizer 2026 zamek X25519 + ML-KEM-768 v1");
    h.update(sek_x).update(sek_m).update(&s.x25519).update(&s.mlkem).update(&*p.bajty);
    let mut k = Zeroizing::new([0u8; 32]);
    h.finalize_xof().fill(&mut *k);
    h.zeroize();
    k
}

impl KluczPubliczny {
    fn z_bajtow(b: &[u8]) -> Wynik<Self> {
        let Ok(bajty) = <[u8; DL_PUB]>::try_from(b) else {
            return blad("klucz publiczny ma złą długość");
        };
        let k = Self { bajty: Box::new(bajty) };
        k.mlkem()?;
        Ok(k)
    }

    fn x25519(&self) -> PublicKey {
        let mut x = [0u8; DL_X];
        x.copy_from_slice(&self.bajty[..DL_X]);
        PublicKey::from(x)
    }

    /// Biblioteka sprawdza tu zakres współczynników wymagany przez FIPS 203.
    fn mlkem(&self) -> Wynik<EncapsulationKey768> {
        let zly = || "klucz publiczny jest nieprawidłowy".to_string();
        let b = self.bajty[DL_X..].try_into().map_err(|_| zly())?;
        EncapsulationKey768::new(b).map_err(|_| zly())
    }

    /// 128 bitów skrótu obu kluczy publicznych, do porównania „na oko”.
    pub fn odcisk(&self) -> String {
        let mut h = blake3::Hasher::new_derive_key("SzyfroWizer 2026 odcisk klucza v1");
        h.update(&*self.bajty);
        let o: Vec<String> =
            h.finalize().as_bytes()[..16].chunks(2).map(|c| format!("{:02X}{:02X}", c[0], c[1])).collect();
        o.join("-")
    }

    /// Losuje jednorazowe sekrety i zwraca klucz, którym opakowuje się klucz główny.
    pub(crate) fn zamknij(&self) -> Wynik<(Szyfrogramy, Zeroizing<[u8; 32]>)> {
        let mut los = losowe::<32>()?;
        let e = StaticSecret::from(los);
        los.zeroize();
        let wsp_x = e.diffie_hellman(&self.x25519());
        if !wsp_x.was_contributory() {
            return blad("klucz publiczny jest nieprawidłowy (X25519)");
        }
        let (ct, mut wsp_m) = self.mlkem()?.encapsulate();
        let s = Szyfrogramy { x25519: PublicKey::from(&e).to_bytes(), mlkem: ct.to_vec() };
        let kek = polacz(wsp_x.as_bytes(), wsp_m.as_slice(), &s, self);
        wsp_m.as_mut_slice().zeroize();
        Ok((s, kek))
    }

    pub fn zapisz(&self) -> String {
        z_suma(format!(
            "{TYT_PUB}\nwersja: {WERSJA}\nodcisk: {}\nklucz: {}\n",
            self.odcisk(),
            b64::koduj(&*self.bajty)
        ))
    }

    pub fn wczytaj(tekst: &str) -> Wynik<Self> {
        let p = Pola::czytaj(tekst, TYT_PUB, &["wersja", "odcisk", "klucz"])?;
        let k = Self::z_bajtow(&b64::dekoduj(p.pole("klucz")?)?)?;
        if k.odcisk() != p.pole("odcisk")? {
            return blad("klucz publiczny nie zgadza się ze swoim odciskiem");
        }
        Ok(k)
    }
}

impl KluczPrywatny {
    pub fn generuj() -> Wynik<Self> {
        let mut s = Box::new(Zeroizing::new([0u8; DL_PRYW]));
        getrandom::fill(&mut s[..]).map_err(|e| e.to_string())?;
        Ok(Self::z_sekretu(s))
    }

    fn z_sekretu(sekret: Box<Zeroizing<[u8; DL_PRYW]>>) -> Self {
        let mut bajty = Box::new([0u8; DL_PUB]);
        bajty[..DL_X].copy_from_slice(PublicKey::from(&Self::x25519(&sekret)).as_bytes());
        bajty[DL_X..].copy_from_slice(Self::mlkem(&sekret).encapsulation_key().to_bytes().as_slice());
        Self { sekret, publiczny: KluczPubliczny { bajty } }
    }

    fn x25519(s: &[u8; DL_PRYW]) -> StaticSecret {
        let mut x = Zeroizing::new([0u8; DL_X]);
        x.copy_from_slice(&s[..DL_X]);
        StaticSecret::from(*x)
    }

    fn mlkem(s: &[u8; DL_PRYW]) -> DecapsulationKey768 {
        let mut z = ml_kem::Seed::default();
        z.as_mut_slice().copy_from_slice(&s[DL_X..]);
        let k = DecapsulationKey768::from_seed(z);
        z.as_mut_slice().zeroize();
        k
    }

    pub fn publiczny(&self) -> KluczPubliczny {
        self.publiczny.clone()
    }
    pub fn odcisk(&self) -> String {
        self.publiczny.odcisk()
    }

    /// Zły szyfrogram ML-KEM nie daje błędu, tylko inny sekret; odrzuci go podpis opakowania.
    pub(crate) fn otworz(&self, s: &Szyfrogramy) -> Wynik<Zeroizing<[u8; 32]>> {
        if s.mlkem.len() != DL_CT {
            return blad("uszkodzony zamek klucza prywatnego");
        }
        let wsp_x = Self::x25519(&self.sekret).diffie_hellman(&PublicKey::from(s.x25519));
        if !wsp_x.was_contributory() {
            return blad("uszkodzony zamek klucza prywatnego");
        }
        let mut wsp_m = Self::mlkem(&self.sekret)
            .decapsulate_slice(&s.mlkem)
            .map_err(|_| "uszkodzony zamek klucza prywatnego".to_string())?;
        let kek = polacz(wsp_x.as_bytes(), wsp_m.as_slice(), s, &self.publiczny);
        wsp_m.as_mut_slice().zeroize();
        Ok(kek)
    }

    /// Tekst pliku klucza. Z hasłem: Argon2id 256 MB + XChaCha20-Poly1305.
    pub fn zapisz(&self, haslo: Option<&str>) -> Wynik<String> {
        self.zapisz_z(haslo, Kdf::Argon2id { mib: 256, przebiegi: 3, watki: 4 })
    }

    pub(crate) fn zapisz_z(&self, haslo: Option<&str>, kdf: Kdf) -> Wynik<String> {
        let poczatek = format!(
            "{TYT_PRYW}\nuwaga: nie udostępniaj tego pliku i zrób jego kopię; bez niego archiwum się nie otworzy\nwersja: {WERSJA}\nodcisk: {}\n",
            self.odcisk()
        );
        let Some(haslo) = haslo else {
            let k = Zeroizing::new(b64::koduj(&self.sekret[..]));
            let t = Zeroizing::new(format!("{poczatek}ochrona: brak\nklucz: {}\n", *k));
            return Ok(z_suma(&*t));
        };
        if haslo.is_empty() {
            return blad("hasło klucza nie może być puste");
        }
        let Kdf::Argon2id { mib, przebiegi, watki } = kdf else {
            return blad("plik klucza chroni tylko Argon2id");
        };
        let (sol, nonce) = (losowe::<32>()?, losowe::<24>()?);
        let ochrona = format!("argon2id {mib} {przebiegi} {watki}");
        let kek = kdf.licz(haslo.as_bytes(), &sol)?;
        let c = xchacha(&kek)
            .encrypt((&nonce).into(), Payload { msg: &self.sekret[..], aad: &aad(&self.odcisk(), &ochrona) })
            .map_err(|_| "błąd szyfrowania klucza prywatnego".to_string())?;
        Ok(z_suma(format!(
            "{poczatek}ochrona: {ochrona}\nsol: {}\nnonce: {}\nklucz: {}\n",
            b64::koduj(&sol),
            b64::koduj(&nonce),
            b64::koduj(&c)
        )))
    }

    /// Czy do wczytania potrzebne jest hasło.
    pub fn chroniony(tekst: &str) -> bool {
        Pola::czytaj(tekst, TYT_PRYW, POLA_PRYW).is_ok_and(|p| p.pole("ochrona").is_ok_and(|o| o != "brak"))
    }

    pub fn wczytaj(tekst: &str, haslo: Option<&str>) -> Wynik<Self> {
        let p = Pola::czytaj(tekst, TYT_PRYW, POLA_PRYW)?;
        let (odcisk, ochrona) = (p.pole("odcisk")?, p.pole("ochrona")?);
        let dane = Zeroizing::new(b64::dekoduj(p.pole("klucz")?)?);
        let jawne = if ochrona == "brak" {
            dane
        } else {
            let kdf = czytaj_kdf(ochrona)?;
            let Some(haslo) = haslo.filter(|h| !h.is_empty()) else {
                return blad("HASLO: klucz prywatny jest chroniony hasłem");
            };
            let sol = b64::dekoduj(p.pole("sol")?)?;
            let nonce: [u8; 24] = b64::dekoduj(p.pole("nonce")?)?
                .try_into()
                .map_err(|_| "plik klucza jest uszkodzony".to_string())?;
            if sol.len() != 32 {
                return blad("plik klucza jest uszkodzony");
            }
            let kek = kdf.licz(haslo.as_bytes(), &sol)?;
            Zeroizing::new(
                xchacha(&kek)
                    .decrypt((&nonce).into(), Payload { msg: &dane, aad: &aad(odcisk, ochrona) })
                    .map_err(|_| "HASLO: złe hasło klucza prywatnego".to_string())?,
            )
        };
        if jawne.len() != DL_PRYW {
            return blad("plik klucza jest uszkodzony");
        }
        let mut s = Box::new(Zeroizing::new([0u8; DL_PRYW]));
        s.copy_from_slice(&jawne);
        let k = Self::z_sekretu(s);
        if k.odcisk() != odcisk {
            return blad("klucz prywatny nie zgadza się ze swoim odciskiem");
        }
        Ok(k)
    }
}

const POLA_PRYW: &[&str] = &["uwaga", "wersja", "odcisk", "ochrona", "sol", "nonce", "klucz"];

fn aad(odcisk: &str, ochrona: &str) -> Vec<u8> {
    format!("{TYT_PRYW}|{WERSJA}|{odcisk}|{ochrona}").into_bytes()
}

fn czytaj_kdf(s: &str) -> Wynik<Kdf> {
    let mut cz = s.split(' ');
    let nazwa = cz.next();
    let l: Vec<u32> = cz.map(|x| x.parse().unwrap_or(0)).collect();
    match (nazwa, &l[..]) {
        (Some("argon2id"), &[mib, przebiegi, watki]) => Ok(Kdf::Argon2id { mib, przebiegi, watki }),
        _ => blad("nieznana ochrona pliku klucza"),
    }
}

// ---------- plik tekstowy ----------

fn suma(tresc: &str) -> String {
    let h = Zeroizing::new(blake3::derive_key("SzyfroWizer 2026 suma pliku klucza v1", tresc.as_bytes()));
    h[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// `tresc` kończy się znakiem nowego wiersza.
fn z_suma(tresc: impl AsRef<str>) -> String {
    let t = tresc.as_ref();
    format!("{t}suma: {}\n", suma(t))
}

struct Pola<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Pola<'a> {
    fn czytaj(tekst: &'a str, tytul: &str, dozwolone: &[&str]) -> Wynik<Self> {
        if tekst.len() > MAX_PLIK {
            return blad("to nie jest plik klucza SzyfroWizera (za duży)");
        }
        // edytor mógł dodać BOM, CRLF lub puste wiersze: to nie jest uszkodzenie
        let wiersze: Vec<&str> =
            tekst.trim_start_matches('\u{feff}').lines().map(|w| w.trim_matches([' ', '\t', '\r'])).filter(|w| !w.is_empty()).collect();
        match wiersze.first() {
            Some(&t) if t == tytul => {}
            Some(&TYT_PUB) => return blad("to jest klucz publiczny, a potrzebny jest prywatny"),
            Some(&TYT_PRYW) => return blad("to jest klucz prywatny, a potrzebny jest publiczny"),
            _ => return blad("to nie jest plik klucza SzyfroWizera"),
        }
        let mut pola: Vec<(&str, &str)> = Vec::new();
        for w in &wiersze[1..] {
            let Some((n, v)) = w.split_once(": ") else {
                return blad("plik klucza jest uszkodzony (nieczytelny wiersz)");
            };
            if pola.iter().any(|p| p.0 == n) {
                return blad("plik klucza jest uszkodzony (powtórzone pole)");
            }
            pola.push((n, v));
        }
        let p = Pola(pola);
        // wersja przed sumą: nowszy format ma dostać zrozumiały komunikat
        if p.pole("wersja")? != WERSJA {
            return blad("plik klucza pochodzi z nowszej wersji programu");
        }
        let Some(&("suma", podana)) = p.0.last() else {
            return blad("plik klucza jest uszkodzony (brak sumy kontrolnej)");
        };
        let mut tresc = Zeroizing::new(String::with_capacity(tekst.len() + 1));
        for w in &wiersze[..wiersze.len() - 1] {
            tresc.push_str(w);
            tresc.push('\n');
        }
        if suma(&tresc) != podana {
            return blad("plik klucza jest uszkodzony (suma kontrolna się nie zgadza)");
        }
        if p.0.iter().any(|(n, _)| *n != "suma" && !dozwolone.contains(n)) {
            return blad("plik klucza ma nieznane pole");
        }
        Ok(p)
    }

    fn pole(&self, nazwa: &str) -> Wynik<&'a str> {
        match self.0.iter().find(|p| p.0 == nazwa) {
            Some(p) => Ok(p.1),
            None => blad(format!("plik klucza jest uszkodzony (brak pola „{nazwa}”)")),
        }
    }
}
