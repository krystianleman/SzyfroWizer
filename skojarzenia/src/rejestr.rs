//! Cienka warstwa na rejestr HKEY_CURRENT_USER. Ścieżki podajemy względem HKCU.
//!
//! Celowo nie ma tu kasowania rekurencyjnego: da się usunąć tylko pojedynczą wartość
//! i klucz, który jest już zupełnie pusty.

use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::*;

use crate::Wynik;

/// Wartość z rejestru razem z typem, żeby dało się ją odtworzyć bez zmian.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wartosc {
    pub typ: u32,
    pub dane: Vec<u8>,
}

impl Wartosc {
    pub fn tekst(t: &str) -> Self {
        Wartosc { typ: REG_SZ, dane: t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() }
    }

    pub fn jako_tekst(&self) -> Option<String> {
        if self.typ != REG_SZ && self.typ != REG_EXPAND_SZ {
            return None;
        }
        let w: Vec<u16> = self.dane.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        let k = w.iter().position(|&z| z == 0).unwrap_or(w.len());
        Some(String::from_utf16_lossy(&w[..k]))
    }
}

fn wide(t: &str) -> Vec<u16> {
    t.encode_utf16().chain([0]).collect()
}

fn blad(co: &str, sciezka: &str, kod: u32) -> String {
    format!("Rejestr: nie można {co} „{sciezka}”: {}", std::io::Error::from_raw_os_error(kod as i32))
}

struct Klucz(HKEY);

impl Drop for Klucz {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn otworz_w(korzen: HKEY, sciezka: &str, prawa: u32) -> Result<Klucz, u32> {
    let mut k: HKEY = null_mut();
    match unsafe { RegOpenKeyExW(korzen, wide(sciezka).as_ptr(), 0, prawa, &mut k) } {
        ERROR_SUCCESS => Ok(Klucz(k)),
        kod => Err(kod),
    }
}

pub fn istnieje(sciezka: &str) -> bool {
    otworz_w(HKEY_CURRENT_USER, sciezka, KEY_READ).is_ok()
}

fn utworz(sciezka: &str) -> Wynik<Klucz> {
    let mut k: HKEY = null_mut();
    let kod = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wide(sciezka).as_ptr(),
            0,
            null(),
            0,
            KEY_READ | KEY_WRITE,
            null(),
            &mut k,
            null_mut(),
        )
    };
    if kod == ERROR_SUCCESS {
        Ok(Klucz(k))
    } else {
        Err(blad("utworzyć klucza", sciezka, kod))
    }
}

fn czytaj_z(k: &Klucz, nazwa: &str) -> Option<Wartosc> {
    let n = wide(nazwa);
    let mut dane = vec![0u8; 512];
    loop {
        let (mut typ, mut ile) = (0, dane.len() as u32);
        match unsafe { RegQueryValueExW(k.0, n.as_ptr(), null(), &mut typ, dane.as_mut_ptr(), &mut ile) } {
            ERROR_SUCCESS => {
                dane.truncate(ile as usize);
                return Some(Wartosc { typ, dane });
            }
            ERROR_MORE_DATA => dane.resize((ile as usize).max(dane.len() * 2), 0),
            _ => return None,
        }
    }
}

/// Wartość klucza; pusta nazwa to wartość domyślna.
pub fn czytaj(sciezka: &str, nazwa: &str) -> Option<Wartosc> {
    czytaj_z(&otworz_w(HKEY_CURRENT_USER, sciezka, KEY_READ).ok()?, nazwa)
}

/// Widok połączony: wpisy użytkownika, a pod nimi całego komputera.
pub fn czytaj_klasy(sciezka: &str, nazwa: &str) -> Option<Wartosc> {
    czytaj_z(&otworz_w(HKEY_CLASSES_ROOT, sciezka, KEY_READ).ok()?, nazwa)
}

pub fn zapisz(sciezka: &str, nazwa: &str, w: &Wartosc) -> Wynik<()> {
    let k = utworz(sciezka)?;
    let ile = u32::try_from(w.dane.len()).map_err(|_| "Rejestr: za długa wartość.")?;
    match unsafe { RegSetValueExW(k.0, wide(nazwa).as_ptr(), 0, w.typ, w.dane.as_ptr(), ile) } {
        ERROR_SUCCESS => Ok(()),
        kod => Err(blad("zapisać", sciezka, kod)),
    }
}

/// Usuwa jedną wartość; brak wartości albo klucza to nie błąd.
pub fn usun_wartosc(sciezka: &str, nazwa: &str) -> Wynik<()> {
    let k = match otworz_w(HKEY_CURRENT_USER, sciezka, KEY_READ | KEY_WRITE) {
        Ok(k) => k,
        Err(ERROR_FILE_NOT_FOUND) => return Ok(()),
        Err(kod) => return Err(blad("otworzyć", sciezka, kod)),
    };
    match unsafe { RegDeleteValueW(k.0, wide(nazwa).as_ptr()) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        kod => Err(blad("usunąć wartości z", sciezka, kod)),
    }
}

/// Usuwa klucz tylko wtedy, gdy nie ma w nim ani wartości, ani podkluczy.
pub fn usun_gdy_pusty(sciezka: &str) -> Wynik<()> {
    let (mut kluczy, mut wartosci) = (1, 1);
    {
        let Ok(k) = otworz_w(HKEY_CURRENT_USER, sciezka, KEY_READ) else { return Ok(()) };
        let kod = unsafe {
            RegQueryInfoKeyW(
                k.0,
                null_mut(),
                null_mut(),
                null(),
                &mut kluczy,
                null_mut(),
                null_mut(),
                &mut wartosci,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if kod != ERROR_SUCCESS || kluczy != 0 || wartosci != 0 {
            return Ok(());
        }
    }
    // ta funkcja Windows sama odmawia, gdy klucz ma podklucze
    match unsafe { RegDeleteKeyExW(HKEY_CURRENT_USER, wide(sciezka).as_ptr(), 0, 0) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        kod => Err(blad("usunąć pustego klucza", sciezka, kod)),
    }
}

/// Nazwy wartości klucza (bez domyślnej).
pub fn nazwy_wartosci(sciezka: &str) -> Vec<String> {
    let Ok(k) = otworz_w(HKEY_CURRENT_USER, sciezka, KEY_READ) else { return Vec::new() };
    let mut wynik = Vec::new();
    // nazwa wartości ma najwyżej 16383 znaki
    let mut b = vec![0u16; 16384];
    for i in 0.. {
        let mut ile = b.len() as u32;
        let kod =
            unsafe { RegEnumValueW(k.0, i, b.as_mut_ptr(), &mut ile, null(), null_mut(), null_mut(), null_mut()) };
        if kod != ERROR_SUCCESS {
            break;
        }
        if ile > 0 {
            wynik.push(String::from_utf16_lossy(&b[..ile as usize]));
        }
    }
    wynik
}

/// Nazwy podkluczy.
pub fn podklucze(sciezka: &str) -> Vec<String> {
    let Ok(k) = otworz_w(HKEY_CURRENT_USER, sciezka, KEY_READ) else { return Vec::new() };
    let mut wynik = Vec::new();
    let mut b = [0u16; 256];
    for i in 0.. {
        let mut ile = b.len() as u32;
        let kod = unsafe { RegEnumKeyExW(k.0, i, b.as_mut_ptr(), &mut ile, null(), null_mut(), null_mut(), null_mut()) };
        if kod != ERROR_SUCCESS {
            break;
        }
        wynik.push(String::from_utf16_lossy(&b[..ile as usize]));
    }
    wynik
}
