//! Szyfrowanie bloków: jedna lub kilka warstw, każda z własnym kluczem.
//! Szyfry pochodzą z gotowych bibliotek; tu jest tylko ich składanie.
mod b64;
mod klucze;
mod zamki;
pub use klucze::{KluczPrywatny, KluczPubliczny};
pub use zamki::{Dostep, Krypto, NowyZamek, Zamek, MAX_ZAMKOW};

pub type Wynik<T> = Result<T, String>;
fn blad<T>(s: impl Into<String>) -> Wynik<T> {
    Err(s.into())
}
use aes_gcm::aead::{Aead, KeyInit, Payload};
use ctr::cipher::{KeyIvInit, StreamCipher};
use hmac::Mac;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Szyfr {
    XChaCha20,
    ChaCha20,
    AesGcm,
    AesGcmSiv,
    AesCtr,
    Aegis256,
    Ascon128,
    Serpent,
    Twofish,
    Camellia,
    Aria,
}
use Szyfr::*;

pub const WSZYSTKIE: [(Szyfr, &str, &[u16]); 11] = [
    (XChaCha20, "xchacha20", &[256]),
    (ChaCha20, "chacha20", &[256]),
    (AesGcm, "aes-gcm", &[256, 192, 128]),
    (AesGcmSiv, "aes-gcm-siv", &[256, 128]),
    (AesCtr, "aes-ctr", &[256, 192, 128]),
    (Aegis256, "aegis", &[256]),
    (Ascon128, "ascon", &[128]),
    (Serpent, "serpent", &[256, 192, 128]),
    (Twofish, "twofish", &[256, 192, 128]),
    (Camellia, "camellia", &[256, 192, 128]),
    (Aria, "aria", &[256, 192, 128]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warstwa {
    pub szyfr: Szyfr,
    pub bity: u16,
}

impl Warstwa {
    /// Opis z nagłówka może być spreparowany: długość klucza musi pasować do szyfru.
    pub(crate) fn poprawna(&self) -> bool {
        WSZYSTKIE.iter().any(|(s, _, dl)| *s == self.szyfr && dl.contains(&self.bity))
    }
}

/// Czyta zapis typu `aes-gcm-256+serpent`; bez liczby bierze najdłuższy klucz.
pub fn czytaj_kaskade(s: &str) -> Wynik<Vec<Warstwa>> {
    let gotowa = match s {
        "kaskada2" => "aes-gcm+xchacha20",
        "kaskada3" => "aes-ctr+serpent+twofish",
        x => x,
    };
    let mut w = Vec::new();
    for cz in gotowa.split('+') {
        let (nazwa, bity) = match cz.rsplit_once('-') {
            Some((n, b)) if !b.is_empty() && b.chars().all(|c| c.is_ascii_digit()) => {
                // liczba spoza u16 to błąd, a nie „bez liczby”
                (n, Some(b.parse().map_err(|_| format!("{n} nie obsługuje klucza {b} bitów"))?))
            }
            _ => (cz, None),
        };
        let Some((szyfr, _, dl)) = WSZYSTKIE.iter().find(|x| x.1 == nazwa) else {
            return blad(format!("nieznany szyfr: {cz}"));
        };
        let bity = bity.unwrap_or(dl[0]);
        if !dl.contains(&bity) {
            return blad(format!("{nazwa} nie obsługuje klucza {bity} bitów"));
        }
        w.push(Warstwa { szyfr: *szyfr, bity });
    }
    if w.len() > 3 {
        return blad("kaskada może mieć najwyżej 3 warstwy");
    }
    Ok(w)
}

// ---------- hasło -> klucz ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kdf {
    Argon2id { mib: u32, przebiegi: u32, watki: u32 },
    Scrypt { log_n: u8, r: u32, p: u32 },
    Pbkdf2 { rundy: u32 },
}

impl Kdf {
    /// sila: 0 szybka, 1 normalna, 2 mocna
    pub fn wybierz(nazwa: &str, sila: u8) -> Wynik<Kdf> {
        let s = sila.min(2) as usize;
        Ok(match nazwa {
            "argon2id" => Kdf::Argon2id { mib: [64, 256, 1024][s], przebiegi: [3, 3, 4][s], watki: 4 },
            "scrypt" => Kdf::Scrypt { log_n: [16, 18, 20][s], r: 8, p: 1 },
            "pbkdf2" => Kdf::Pbkdf2 { rundy: [250_000, 1_000_000, 4_000_000][s] },
            _ => return blad(format!("nieznana metoda ochrony hasła: {nazwa}")),
        })
    }
    /// Spreparowany plik nie może zająć całej pamięci ani liczyć się bez końca.
    fn sprawdz_limity(&self) -> Wynik<()> {
        // pamięć najwyżej 4 GB, a łączna praca ograniczona także przy małej pamięci
        let ok = match *self {
            Kdf::Argon2id { mib, przebiegi, watki } => {
                (8..=4096).contains(&mib)
                    && (1..=64).contains(&przebiegi)
                    && (1..=64).contains(&watki)
                    && mib * przebiegi <= 32_768
            }
            Kdf::Scrypt { log_n, r, p } => {
                (10..=22).contains(&log_n)
                    && (1..=32).contains(&r)
                    && (1..=16).contains(&p)
                    && (128u64 << log_n) * u64::from(r) <= 4 << 30
                    && (128u64 << log_n) * u64::from(r) * u64::from(p) <= 16 << 30
            }
            Kdf::Pbkdf2 { rundy } => (10_000..=100_000_000).contains(&rundy),
        };
        if ok { Ok(()) } else { blad("parametry ochrony hasła poza dozwolonym zakresem") }
    }
    fn licz(&self, sekret: &[u8], sol: &[u8]) -> Wynik<Zeroizing<[u8; 32]>> {
        self.sprawdz_limity()?;
        let mut k = Zeroizing::new([0u8; 32]);
        match *self {
            Kdf::Argon2id { mib, przebiegi, watki } => {
                let p = argon2::Params::new(mib * 1024, przebiegi, watki, Some(32)).map_err(|e| e.to_string())?;
                argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, p)
                    .hash_password_into(sekret, sol, &mut *k)
                    .map_err(|e| match e {
                        argon2::Error::OutOfMemory => brak_pamieci(u64::from(mib)),
                        e => e.to_string(),
                    })?;
            }
            Kdf::Scrypt { log_n, r, p } => {
                // scrypt przy braku pamięci zabija cały proces (i inne zadania), więc najpierw próba
                proba_pamieci((128u64 << log_n) * u64::from(r))?;
                let p = scrypt::Params::new(log_n, r, p).map_err(|e| e.to_string())?;
                scrypt::scrypt(sekret, sol, &p, &mut *k).map_err(|e| e.to_string())?;
            }
            Kdf::Pbkdf2 { rundy } => pbkdf2::pbkdf2_hmac::<sha2::Sha512>(sekret, sol, rundy, &mut *k),
        }
        Ok(k)
    }
}

fn brak_pamieci(mb: u64) -> String {
    format!("za mało wolnej pamięci na sprawdzenie hasła (potrzeba {mb} MB); zamknij inne programy i spróbuj ponownie")
}

/// Rezerwuje i od razu oddaje pamięć; brak miejsca daje błąd zamiast przerwania programu.
fn proba_pamieci(bajty: u64) -> Wynik<()> {
    let mut v: Vec<u8> = Vec::new();
    let ok = usize::try_from(bajty).is_ok_and(|b| v.try_reserve_exact(b).is_ok());
    std::hint::black_box(&v);
    if ok { Ok(()) } else { Err(brak_pamieci(bajty >> 20)) }
}

pub struct Klucze {
    warstwy: Vec<(Warstwa, Zeroizing<[u8; 64]>)>,
}

fn losowe<const N: usize>() -> Wynik<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(b)
}

fn xchacha(k: &[u8; 32]) -> chacha20poly1305::XChaCha20Poly1305 {
    chacha20poly1305::XChaCha20Poly1305::new(k.into())
}

/// CTR + HMAC-SHA-512 (skrócony do 32 bajtów), najpierw szyfr, potem podpis.
macro_rules! ctr_szyfr {
    ($typ:ty, $k:expr, $iv:expr, $d:expr) => {{
        let mut c = <ctr::Ctr128BE<$typ> as KeyIvInit>::new_from_slices($k, $iv).map_err(|_| "zła długość klucza".to_string())?;
        c.apply_keystream($d);
    }};
}

fn strumien(w: Warstwa, k: &[u8], id: u64, d: &mut [u8]) -> Wynik<()> {
    // osobny klucz na archiwum, więc licznik bloku w górnej połowie IV wystarcza
    let mut iv = [0u8; 16];
    iv[..8].copy_from_slice(&id.to_be_bytes());
    match (w.szyfr, w.bity) {
        (AesCtr, 256) => ctr_szyfr!(aes::Aes256, k, &iv, d),
        (AesCtr, 192) => ctr_szyfr!(aes::Aes192, k, &iv, d),
        (AesCtr, 128) => ctr_szyfr!(aes::Aes128, k, &iv, d),
        (Camellia, 256) => ctr_szyfr!(camellia::Camellia256, k, &iv, d),
        (Camellia, 192) => ctr_szyfr!(camellia::Camellia192, k, &iv, d),
        (Camellia, 128) => ctr_szyfr!(camellia::Camellia128, k, &iv, d),
        (Aria, 256) => ctr_szyfr!(aria::Aria256, k, &iv, d),
        (Aria, 192) => ctr_szyfr!(aria::Aria192, k, &iv, d),
        (Aria, 128) => ctr_szyfr!(aria::Aria128, k, &iv, d),
        (Serpent, _) => {
            use ctr::cipher::InnerIvInit;
            let b = <serpent::Serpent as KeyInit>::new_from_slice(k).map_err(|_| "zła długość klucza".to_string())?;
            let rdzen = ctr::CtrCore::<_, ctr::flavors::Ctr128BE>::inner_iv_init(b, &iv.into());
            ctr::cipher::StreamCipherCoreWrapper::from_core(rdzen).apply_keystream(d);
        }
        (Twofish, _) => {
            use ctr::cipher::InnerIvInit;
            let b = <twofish::Twofish as KeyInit>::new_from_slice(k).map_err(|_| "zła długość klucza".to_string())?;
            let rdzen = ctr::CtrCore::<_, ctr::flavors::Ctr128BE>::inner_iv_init(b, &iv.into());
            ctr::cipher::StreamCipherCoreWrapper::from_core(rdzen).apply_keystream(d);
        }
        _ => return blad("nieobsługiwana długość klucza"),
    }
    Ok(())
}

fn podpis(k: &[u8], id: u64, d: &[u8]) -> hmac::Hmac<sha2::Sha512> {
    let mut m = <hmac::Hmac<sha2::Sha512> as hmac::KeyInit>::new_from_slice(k).expect("HMAC przyjmuje każdą długość");
    m.update(&id.to_le_bytes());
    m.update(&(d.len() as u64).to_le_bytes());
    m.update(d);
    m
}

macro_rules! aead {
    ($typ:ty, $k:expr, $n:expr, $aad:expr, $d:expr, $kier:ident) => {{
        let c = <$typ as KeyInit>::new_from_slice($k).map_err(|_| "zła długość klucza".to_string())?;
        c.$kier($n.into(), Payload { msg: $d, aad: $aad }).map_err(|_| USZKODZONE.to_string())?
    }};
}
const USZKODZONE: &str = "blok uszkodzony lub zmieniony (podpis się nie zgadza)";

impl Klucze {
    fn z_glownego(g: &[u8; 32], w: &[Warstwa]) -> Klucze {
        let warstwy = w
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let mut k = Zeroizing::new([0u8; 64]);
                blake3::Hasher::new_derive_key("SzyfroWizer 2026 klucz warstwy v1")
                    .update(g)
                    .update(&[i as u8])
                    .update(format!("{w:?}").as_bytes())
                    .finalize_xof()
                    .fill(&mut *k);
                (*w, k)
            })
            .collect();
        Klucze { warstwy }
    }

    fn warstwa(w: Warstwa, k: &[u8; 64], id: u64, d: Vec<u8>, szyfruj: bool) -> Wynik<Vec<u8>> {
        let kl = &k[..w.bity as usize / 8];
        let aad = id.to_le_bytes();
        let mut n = [0u8; 32];
        n[..8].copy_from_slice(&id.to_le_bytes());
        let n12: &[u8; 12] = n[..12].try_into().unwrap();
        macro_rules! obie {
            ($typ:ty, $n:expr) => {
                if szyfruj { aead!($typ, kl, $n, &aad, &d, encrypt) } else { aead!($typ, kl, $n, &aad, &d, decrypt) }
            };
        }
        Ok(match (w.szyfr, w.bity) {
            (XChaCha20, _) => {
                let n24: &[u8; 24] = n[..24].try_into().unwrap();
                obie!(chacha20poly1305::XChaCha20Poly1305, n24)
            }
            (ChaCha20, _) => obie!(chacha20poly1305::ChaCha20Poly1305, n12),
            (AesGcm, 256) => obie!(aes_gcm::Aes256Gcm, n12),
            (AesGcm, 192) => obie!(aes_gcm::AesGcm<aes::Aes192, aes_gcm::aead::consts::U12>, n12),
            (AesGcm, 128) => obie!(aes_gcm::Aes128Gcm, n12),
            (AesGcmSiv, 256) => obie!(aes_gcm_siv::Aes256GcmSiv, n12),
            (AesGcmSiv, 128) => obie!(aes_gcm_siv::Aes128GcmSiv, n12),
            (Ascon128, _) => {
                let n16: &[u8; 16] = n[..16].try_into().unwrap();
                obie!(ascon_aead::AsconAead128, n16)
            }
            (Aegis256, _) => {
                let a = aegis::aegis256::Aegis256::<32>::new(kl.try_into().unwrap(), &n);
                let mut d = d;
                if szyfruj {
                    let t = a.encrypt_in_place(&mut d, &aad);
                    d.extend_from_slice(&t);
                } else {
                    let Some(m) = d.len().checked_sub(32) else { return blad(USZKODZONE) };
                    let t: [u8; 32] = d[m..].try_into().unwrap();
                    d.truncate(m);
                    a.decrypt_in_place(&mut d, &t, &aad).map_err(|_| USZKODZONE.to_string())?;
                }
                d
            }
            _ => {
                let mut d = d;
                let mk = &k[32..];
                if szyfruj {
                    strumien(w, kl, id, &mut d)?;
                    let t = podpis(mk, id, &d).finalize().into_bytes();
                    d.extend_from_slice(&t[..32]);
                } else {
                    let Some(m) = d.len().checked_sub(32) else { return blad(USZKODZONE) };
                    let t: [u8; 32] = d[m..].try_into().unwrap();
                    d.truncate(m);
                    podpis(mk, id, &d).verify_truncated_left(&t).map_err(|_| USZKODZONE.to_string())?;
                    strumien(w, kl, id, &mut d)?;
                }
                d
            }
        })
    }

    /// Klucze warstw do wznowienia pracy. Wywołujący musi je zabezpieczyć (DPAPI).
    pub fn zapisz(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.warstwy.iter().flat_map(|w| w.1.iter().copied()).collect())
    }
    pub fn wczytaj(warstwy: &[Warstwa], b: &[u8]) -> Option<Klucze> {
        if warstwy.is_empty() || b.len() != warstwy.len() * 64 || !warstwy.iter().all(Warstwa::poprawna) {
            return None;
        }
        Some(Klucze { warstwy: warstwy.iter().zip(b.chunks_exact(64)).map(|(w, k)| (*w, Zeroizing::new(k.try_into().unwrap()))).collect() })
    }

    pub fn szyfruj(&self, id: u64, mut d: Vec<u8>) -> Wynik<Vec<u8>> {
        for (w, k) in &self.warstwy {
            d = Self::warstwa(*w, k, id, d, true)?;
        }
        Ok(d)
    }
    pub fn odszyfruj(&self, id: u64, mut d: Vec<u8>) -> Wynik<Vec<u8>> {
        for (w, k) in self.warstwy.iter().rev() {
            d = Self::warstwa(*w, k, id, d, false)?;
        }
        Ok(d)
    }
}

#[cfg(test)]
mod testy;
#[cfg(test)]
mod wektory;
