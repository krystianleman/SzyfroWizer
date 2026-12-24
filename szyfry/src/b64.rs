//! Base64 dla pól binarnych: w JSON-ie zajmuje ok. 1/3 tego co tablica liczb.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{de::Error, Deserialize, Deserializer, Serializer};

pub fn koduj(b: &[u8]) -> String {
    STANDARD.encode(b)
}

/// Odrzuca też niezerowe bity końcowe, więc jeden ciąg bajtów ma dokładnie jeden zapis.
pub fn dekoduj(s: &str) -> crate::Wynik<Vec<u8>> {
    STANDARD.decode(s).map_err(|_| "nieprawidłowy zapis base64".to_string())
}

pub fn serialize<S: Serializer, T: AsRef<[u8]>>(t: &T, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&koduj(t.as_ref()))
}

pub fn deserialize<'de, D: Deserializer<'de>, T: TryFrom<Vec<u8>>>(d: D) -> Result<T, D::Error> {
    let s = String::deserialize(d)?;
    let b = dekoduj(&s).map_err(D::Error::custom)?;
    T::try_from(b).map_err(|_| D::Error::custom("zła długość pola"))
}
