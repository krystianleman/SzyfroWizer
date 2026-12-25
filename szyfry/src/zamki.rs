//! Lista zamków archiwum. Losowy klucz główny szyfruje dane, a każdy zamek trzyma jego
//! własną, zaszyfrowaną kopię. Dlatego zamki można dodawać i usuwać bez ruszania danych.
//!
//! Dwie ochrony przed podmianą:
//! 1. każde opakowanie klucza głównego jest związane (AAD) z listą warstw i opisem swojego zamka,
//! 2. `podpis` obejmuje warstwy i WSZYSTKIE zamki; liczy się go z klucza głównego, więc zmianę
//!    widać także wtedy, gdy ktoś otwiera archiwum innym, nietkniętym zamkiem.
use crate::klucze::{KluczPrywatny, KluczPubliczny, Szyfrogramy};
use crate::{b64, blad, losowe, xchacha, Kdf, Klucze, Warstwa, Wynik};
use aes_gcm::aead::{Aead, Payload};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

pub const MAX_ZAMKOW: usize = 8;

type Glowny = Zeroizing<[u8; 32]>;

/// Hasło i/lub plik-klucz (razem jeden sekret) oraz niezależnie klucz prywatny.
#[derive(Clone, Default)]
pub struct Dostep {
    pub haslo: String,
    pub plik_klucz: Option<[u8; 32]>,
    pub prywatny: Option<KluczPrywatny>,
    /// klucze zapisane na tym komputerze: próbowane same, bez pytania i bez wzmianki w komunikatach
    pub komputer: Vec<KluczPrywatny>,
}

impl Drop for Dostep {
    fn drop(&mut self) {
        self.haslo.zeroize();
        self.plik_klucz.zeroize();
        // `prywatny` zeruje się sam
    }
}

impl Dostep {
    /// Nie podano niczego: ani hasła, ani pliku-klucza, ani klucza prywatnego.
    pub fn pusty(&self) -> bool {
        self.bez_hasla() && self.prywatny.is_none()
    }
    fn bez_hasla(&self) -> bool {
        self.haslo.is_empty() && self.plik_klucz.is_none()
    }
    fn klucz(&self, odcisk: &str) -> Option<&KluczPrywatny> {
        self.prywatny.iter().chain(&self.komputer).find(|p| p.odcisk() == odcisk)
    }
    /// Sekret dla zamka; None, gdy brakuje części, której ten zamek wymaga.
    fn sekret(&self, z_plikiem: bool) -> Option<Zeroizing<Vec<u8>>> {
        if !z_plikiem && self.haslo.is_empty() {
            return None;
        }
        let mut v = Zeroizing::new(Vec::with_capacity(self.haslo.len() + 64));
        v.extend_from_slice(&(self.haslo.len() as u64).to_le_bytes());
        v.extend_from_slice(self.haslo.as_bytes());
        if z_plikiem {
            v.extend_from_slice(self.plik_klucz.as_ref()?);
        }
        Some(v)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Zamek {
    Haslo {
        kdf: Kdf,
        plik_klucz: bool,
        #[serde(with = "b64")]
        sol: [u8; 32],
        #[serde(with = "b64")]
        nonce: [u8; 24],
        /// klucz główny zaszyfrowany kluczem z hasła
        #[serde(with = "b64")]
        klucz: [u8; 48],
    },
    Klucz {
        odcisk: String,
        #[serde(with = "b64")]
        x25519: [u8; 32],
        #[serde(with = "b64")]
        mlkem: Vec<u8>,
        #[serde(with = "b64")]
        nonce: [u8; 24],
        /// klucz główny zaszyfrowany kluczem z X25519 + ML-KEM-768
        #[serde(with = "b64")]
        klucz: [u8; 48],
    },
    /// Bez tajemnicy: klucz opakowania wynika z samego nagłówka, więc archiwum otworzy każdy.
    Otwarty {
        #[serde(with = "b64")]
        nonce: [u8; 24],
        #[serde(with = "b64")]
        klucz: [u8; 48],
    },
}

/// Klucz opakowania zamka otwartego; jawny z założenia.
fn kek_otwarty(nonce: &[u8; 24]) -> Glowny {
    Zeroizing::new(blake3::derive_key("SzyfroWizer 2026 zamek otwarty dla kazdego v1", nonce))
}

#[derive(Clone, Copy)]
pub enum NowyZamek<'a> {
    Haslo { kdf: Kdf, dostep: &'a Dostep },
    Klucz(&'a KluczPubliczny),
    Otwarty,
}

/// Pola oddzielone długością, żeby różne opisy nigdy nie dały tych samych bajtów.
fn dopisz(v: &mut Vec<u8>, pole: &[u8]) {
    v.extend_from_slice(&(pole.len() as u64).to_le_bytes());
    v.extend_from_slice(pole);
}

fn json<T: Serialize>(t: &T) -> Wynik<Vec<u8>> {
    serde_json::to_vec(t).map_err(|e| e.to_string())
}

fn zapakuj(kek: &[u8; 32], nonce: &[u8; 24], glowny: &[u8; 32], aad: &[u8]) -> Wynik<[u8; 48]> {
    xchacha(kek)
        .encrypt(nonce.into(), Payload { msg: glowny, aad })
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| "błąd szyfrowania klucza".to_string())
}

fn odpakuj(kek: &[u8; 32], nonce: &[u8; 24], klucz: &[u8; 48], aad: &[u8]) -> Option<Glowny> {
    let v = Zeroizing::new(xchacha(kek).decrypt(nonce.into(), Payload { msg: klucz, aad }).ok()?);
    let mut g = Zeroizing::new([0u8; 32]);
    if v.len() != g.len() {
        return None;
    }
    g.copy_from_slice(&v);
    Some(g)
}

impl Zamek {
    /// Opis dla użytkownika; niczego tajnego nie zawiera.
    pub fn opis(&self) -> String {
        match self {
            Zamek::Haslo { kdf, plik_klucz, .. } => {
                let k = match kdf {
                    Kdf::Argon2id { mib, .. } => format!("Argon2id, {mib} MB"),
                    Kdf::Scrypt { log_n, r, .. } => match 128u64.checked_shl(u32::from(*log_n)) {
                        Some(b) => format!("scrypt, {} MB", (b.saturating_mul(u64::from(*r))) >> 20),
                        None => "scrypt".to_string(),
                    },
                    Kdf::Pbkdf2 { rundy } => format!("PBKDF2, {rundy} rund"),
                };
                format!("Hasło{} ({k})", if *plik_klucz { " i plik-klucz" } else { "" })
            }
            Zamek::Klucz { odcisk, .. } => {
                // odcisk pochodzi z pliku: do okna tylko oczekiwane znaki
                let o: String = odcisk.chars().filter(|c| c.is_ascii_hexdigit() || *c == '-').take(39).collect();
                format!("Klucz prywatny {o}")
            }
            Zamek::Otwarty { .. } => "Otwarty: archiwum otworzy każdy, bez hasła".into(),
        }
    }

    /// Dane dodatkowe opakowania: lista warstw + wszystko z zamka poza samym opakowaniem.
    fn aad(&self, warstwy: &[Warstwa]) -> Wynik<Vec<u8>> {
        let mut v = b"SzyfroWizer 2026 zamek v1".to_vec();
        dopisz(&mut v, &json(&warstwy)?);
        match self {
            Zamek::Haslo { kdf, plik_klucz, sol, nonce, .. } => {
                dopisz(&mut v, b"haslo");
                dopisz(&mut v, &json(kdf)?);
                dopisz(&mut v, &[u8::from(*plik_klucz)]);
                dopisz(&mut v, sol);
                dopisz(&mut v, nonce);
            }
            Zamek::Klucz { odcisk, x25519, mlkem, nonce, .. } => {
                dopisz(&mut v, b"klucz");
                dopisz(&mut v, odcisk.as_bytes());
                dopisz(&mut v, x25519);
                dopisz(&mut v, mlkem);
                dopisz(&mut v, nonce);
            }
            Zamek::Otwarty { nonce, .. } => {
                dopisz(&mut v, b"otwarty");
                dopisz(&mut v, nonce);
            }
        }
        Ok(v)
    }

    fn nowy(n: &NowyZamek, warstwy: &[Warstwa], glowny: &[u8; 32]) -> Wynik<Zamek> {
        let (mut z, kek) = match n {
            NowyZamek::Haslo { kdf, dostep } => {
                let z_plikiem = dostep.plik_klucz.is_some();
                let Some(sekret) = dostep.sekret(z_plikiem) else {
                    return blad("podaj hasło lub plik-klucz");
                };
                let sol = losowe()?;
                let kek = kdf.licz(&sekret, &sol)?;
                (Zamek::Haslo { kdf: *kdf, plik_klucz: z_plikiem, sol, nonce: losowe()?, klucz: [0; 48] }, kek)
            }
            NowyZamek::Klucz(p) => {
                let (s, kek) = p.zamknij()?;
                let z = Zamek::Klucz { odcisk: p.odcisk(), x25519: s.x25519, mlkem: s.mlkem, nonce: losowe()?, klucz: [0; 48] };
                (z, kek)
            }
            NowyZamek::Otwarty => {
                let nonce = losowe()?;
                (Zamek::Otwarty { nonce, klucz: [0; 48] }, kek_otwarty(&nonce))
            }
        };
        let aad = z.aad(warstwy)?;
        match &mut z {
            Zamek::Haslo { nonce, klucz, .. } | Zamek::Klucz { nonce, klucz, .. } | Zamek::Otwarty { nonce, klucz } => {
                *klucz = zapakuj(&kek, nonce, glowny, &aad)?;
            }
        }
        Ok(z)
    }

    /// Ok(None) = ten zamek nie pasuje do podanego dostępu.
    fn otworz(&self, warstwy: &[Warstwa], d: &Dostep) -> Wynik<Option<Glowny>> {
        let (kek, nonce, klucz) = match self {
            Zamek::Haslo { kdf, plik_klucz, sol, nonce, klucz } => match d.sekret(*plik_klucz) {
                Some(s) => (kdf.licz(&s, sol)?, nonce, klucz),
                None => return Ok(None),
            },
            Zamek::Klucz { odcisk, x25519, mlkem, nonce, klucz } => match d.klucz(odcisk) {
                Some(p) => {
                    let s = Szyfrogramy { x25519: *x25519, mlkem: mlkem.clone() };
                    (p.otworz(&s)?, nonce, klucz)
                }
                None => return Ok(None),
            },
            Zamek::Otwarty { nonce, klucz } => {
                // nie ma tu złego hasła, jest tylko uszkodzenie
                let g = odpakuj(&kek_otwarty(nonce), nonce, klucz, &self.aad(warstwy)?);
                return g.map(Some).ok_or_else(|| "opis szyfrowania jest uszkodzony".to_string());
            }
        };
        Ok(odpakuj(&kek, nonce, klucz, &self.aad(warstwy)?))
    }

    /// Czy podano to, czego ten zamek wymaga (niekoniecznie dobre).
    fn dotyczy(&self, d: &Dostep) -> bool {
        match self {
            Zamek::Haslo { plik_klucz, .. } => d.sekret(*plik_klucz).is_some(),
            Zamek::Klucz { odcisk, .. } => d.klucz(odcisk).is_some(),
            Zamek::Otwarty { .. } => false,
        }
    }

    /// Otwiera się bez podawania czegokolwiek: zamek otwarty albo klucz tego komputera.
    fn sam(&self, d: &Dostep) -> bool {
        match self {
            Zamek::Haslo { .. } => false,
            Zamek::Klucz { odcisk, .. } => d.komputer.iter().any(|p| p.odcisk() == *odcisk),
            Zamek::Otwarty { .. } => true,
        }
    }

    fn na_haslo(&self) -> bool {
        matches!(self, Zamek::Haslo { .. })
    }
}

/// Część nagłówka archiwum opisująca szyfrowanie (jawna, ale chroniona przed podmianą).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Krypto {
    pub warstwy: Vec<Warstwa>,
    pub zamki: Vec<Zamek>,
    /// BLAKE3 z kluczem wyliczonym z klucza głównego: warstwy i wszystkie zamki
    #[serde(with = "b64")]
    podpis: [u8; 32],
}

impl Krypto {
    pub fn nowe(warstwy: Vec<Warstwa>, zamki: &[NowyZamek]) -> Wynik<(Krypto, Klucze)> {
        if zamki.is_empty() {
            return blad("podaj hasło, plik-klucz lub klucz");
        }
        let glowny = Zeroizing::new(losowe::<32>()?);
        let mut k = Krypto { warstwy, zamki: vec![], podpis: [0; 32] };
        k.sprawdz_warstwy()?;
        for z in zamki {
            k.dolacz(&glowny, z)?;
        }
        k.podpis = k.licz_podpis(&glowny)?.into();
        let kl = Klucze::z_glownego(&glowny, &k.warstwy);
        Ok((k, kl))
    }

    fn sprawdz_warstwy(&self) -> Wynik<()> {
        if self.warstwy.is_empty() || self.warstwy.len() > 3 || !self.warstwy.iter().all(Warstwa::poprawna) {
            return blad("nieprawidłowy opis szyfrowania");
        }
        Ok(())
    }

    fn dolacz(&mut self, glowny: &[u8; 32], n: &NowyZamek) -> Wynik<()> {
        if self.zamki.len() >= MAX_ZAMKOW {
            return blad(format!("archiwum może mieć najwyżej {MAX_ZAMKOW} zamków"));
        }
        if let NowyZamek::Klucz(p) = n {
            let nowy = p.odcisk();
            if self.zamki.iter().any(|z| matches!(z, Zamek::Klucz { odcisk, .. } if *odcisk == nowy)) {
                return blad("ten klucz już otwiera archiwum");
            }
        }
        if matches!(n, NowyZamek::Otwarty) && self.otwarte() {
            return blad("archiwum już otwiera się bez hasła");
        }
        self.zamki.push(Zamek::nowy(n, &self.warstwy, glowny)?);
        Ok(())
    }

    fn licz_podpis(&self, glowny: &[u8; 32]) -> Wynik<blake3::Hash> {
        let k = Zeroizing::new(blake3::derive_key("SzyfroWizer 2026 podpis listy zamkow v1", glowny));
        let mut v = Vec::new();
        dopisz(&mut v, &json(&self.warstwy)?);
        dopisz(&mut v, &json(&self.zamki)?);
        Ok(blake3::keyed_hash(&k, &v))
    }

    /// Czy jest co próbować: użytkownik coś podał albo któryś zamek otwiera się sam.
    pub fn jest_czym_otworzyc(&self, d: &Dostep) -> bool {
        !d.pusty() || self.zamki.iter().any(|z| z.sam(d))
    }
    /// Czy samo hasło, bez pliku-klucza, może coś otworzyć.
    pub fn na_samo_haslo(&self) -> bool {
        self.zamki.iter().any(|z| matches!(z, Zamek::Haslo { plik_klucz: false, .. }))
    }
    /// Każdy otworzy to archiwum, więc szyfrowanie go nie chroni.
    pub fn otwarte(&self) -> bool {
        self.zamki.iter().any(|z| matches!(z, Zamek::Otwarty { .. }))
    }

    /// Klucz główny i numer zamka, który zadziałał.
    fn glowny(&self, d: &Dostep) -> Wynik<(Glowny, usize)> {
        self.sprawdz_warstwy()?;
        if self.zamki.is_empty() || self.zamki.len() > MAX_ZAMKOW {
            return blad("nieprawidłowa lista zamków");
        }
        if !self.jest_czym_otworzyc(d) {
            return blad(self.czego_brakuje());
        }
        // najpierw klucze prywatne (ułamek milisekundy), potem wolne z założenia hasła
        let mut kolejnosc: Vec<usize> = (0..self.zamki.len()).collect();
        kolejnosc.sort_by_key(|&i| self.zamki[i].na_haslo());
        let (mut usterka, mut odrzucone) = (None, false);
        for i in kolejnosc {
            match self.zamki[i].otworz(&self.warstwy, d) {
                Ok(Some(g)) => {
                    // blake3::Hash porównuje w stałym czasie
                    if self.licz_podpis(&g)? != blake3::Hash::from(self.podpis) {
                        return blad("opis szyfrowania został zmieniony lub uszkodzony (podpis listy zamków się nie zgadza)");
                    }
                    return Ok((g, i));
                }
                Ok(None) => odrzucone |= self.zamki[i].dotyczy(d),
                Err(e) => usterka = Some(e), // zepsuty zamek nie blokuje pozostałych prób
            }
        }
        match usterka {
            // złe hasło do sprawnego zamka ma dalej pytać o hasło, mimo że inny zamek jest zepsuty
            Some(e) if odrzucone => blad(format!("{} (innego zamka nie dało się sprawdzić: {e})", self.odmowa(d))),
            Some(e) => Err(e),
            None => blad(self.odmowa(d)),
        }
    }

    fn czego_brakuje(&self) -> String {
        let h = self.zamki.iter().any(Zamek::na_haslo);
        let k = self.zamki.iter().any(|z| !z.na_haslo());
        let co = match (h, k) {
            (true, true) => "hasło lub klucz prywatny",
            (false, true) => "klucz prywatny",
            _ => "hasło lub plik-klucz",
        };
        format!("HASLO: archiwum jest zaszyfrowane, podaj {co}")
    }

    fn odmowa(&self, d: &Dostep) -> String {
        match (d.bez_hasla(), d.prywatny.is_some()) {
            (true, _) => "HASLO: ten klucz prywatny nie pasuje do archiwum".into(),
            (false, false) => "HASLO: złe hasło lub plik-klucz".into(),
            (false, true) => "HASLO: ani hasło, ani klucz prywatny nie pasują do archiwum".into(),
        }
    }

    /// Otwiera pierwszy pasujący zamek.
    pub fn otworz(&self, d: &Dostep) -> Wynik<Klucze> {
        Ok(Klucze::z_glownego(&*self.glowny(d)?.0, &self.warstwy))
    }

    pub fn dodaj_zamek(&self, d: &Dostep, n: NowyZamek) -> Wynik<Krypto> {
        let (g, _) = self.glowny(d)?;
        let mut k = self.clone();
        k.dolacz(&g, &n)?;
        k.podpis = k.licz_podpis(&g)?.into();
        Ok(k)
    }

    /// Kto ma starą kopię archiwum, nadal otworzy ją usuniętym zamkiem: klucz główny się nie zmienia.
    pub fn usun_zamek(&self, d: &Dostep, nr: usize) -> Wynik<Krypto> {
        let (g, _) = self.glowny(d)?;
        if nr >= self.zamki.len() {
            return blad("nie ma zamka o tym numerze");
        }
        if self.zamki.len() == 1 {
            return blad("nie można usunąć ostatniego zamka: archiwum nie dałoby się otworzyć");
        }
        let mut k = self.clone();
        k.zamki.remove(nr);
        k.podpis = k.licz_podpis(&g)?.into();
        Ok(k)
    }

    /// Nowe hasło bez ponownego szyfrowania danych; pozostałe zamki bez zmian.
    /// Zmienia zamek otwarty starym hasłem. Gdy podano tylko klucz prywatny: jedyny zamek z hasłem.
    pub fn zmien_haslo(&self, stare: &Dostep, nowe: &Dostep) -> Wynik<Krypto> {
        let (g, nr) = if stare.bez_hasla() {
            let (g, _) = self.glowny(stare)?;
            let hasla: Vec<usize> = (0..self.zamki.len()).filter(|&i| self.zamki[i].na_haslo()).collect();
            match hasla[..] {
                [i] => (g, i),
                [] => return blad("archiwum nie ma zamka z hasłem; dodaj nowy zamek"),
                _ => return blad("archiwum ma kilka haseł; podaj to, które chcesz zmienić"),
            }
        } else {
            let samo_haslo = Dostep { haslo: stare.haslo.clone(), plik_klucz: stare.plik_klucz, prywatny: None, komputer: vec![] };
            self.glowny(&samo_haslo)?
        };
        let Zamek::Haslo { kdf, .. } = &self.zamki[nr] else {
            return blad("ten zamek nie jest hasłem");
        };
        let mut k = self.clone();
        k.zamki[nr] = Zamek::nowy(&NowyZamek::Haslo { kdf: *kdf, dostep: nowe }, &self.warstwy, &g)?;
        k.podpis = k.licz_podpis(&g)?.into();
        Ok(k)
    }
}
