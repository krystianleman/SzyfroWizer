//! Windows: ochrona hasła (DPAPI) i program `schtasks`.
use crate::Wynik;
use std::os::windows::process::CommandExt;
use std::path::Path;

#[repr(C)]
struct Blob {
    n: u32,
    p: *mut u8,
}
#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(we: *const Blob, opis: *const u16, sol: *const Blob, r: *mut u8, okno: *mut u8, flagi: u32, wy: *mut Blob) -> i32;
    fn CryptUnprotectData(we: *const Blob, opis: *mut *mut u16, sol: *const Blob, r: *mut u8, okno: *mut u8, flagi: u32, wy: *mut Blob) -> i32;
}
extern "system" {
    fn LocalFree(p: *mut u8) -> *mut u8;
    fn MultiByteToWideChar(strona: u32, flagi: u32, z: *const u8, n: i32, na: *mut u16, m: i32) -> i32;
}

/// Szyfruje (`chron`) albo odszyfrowuje dane kluczem bieżącego użytkownika Windows.
pub fn dpapi(d: &[u8], chron: bool) -> Option<Vec<u8>> {
    const SOL: &[u8] = b"SzyfroWizer harmonogram";
    let we = Blob { n: d.len() as u32, p: d.as_ptr() as *mut u8 };
    let sol = Blob { n: SOL.len() as u32, p: SOL.as_ptr() as *mut u8 };
    let mut wy = Blob { n: 0, p: std::ptr::null_mut() };
    let z = std::ptr::null_mut;
    // SAFETY: bufory żyją do końca wywołania; 1 = bez okienek; wynik zwalniany przez LocalFree
    unsafe {
        let ok = if chron { CryptProtectData(&we, std::ptr::null(), &sol, z(), z(), 1, &mut wy) } else { CryptUnprotectData(&we, std::ptr::null_mut(), &sol, z(), z(), 1, &mut wy) };
        if ok == 0 || wy.p.is_null() {
            return None;
        }
        let bufor = std::slice::from_raw_parts_mut(wy.p, wy.n as usize);
        let v = bufor.to_vec();
        bufor.fill(0);
        LocalFree(wy.p);
        Some(v)
    }
}
pub fn zamknij(d: &str) -> Wynik<String> {
    let v = dpapi(d.as_bytes(), true).ok_or("Windows nie zdołał zabezpieczyć hasła")?;
    Ok(v.iter().map(|b| format!("{b:02x}")).collect())
}
pub fn otworz(s: &str) -> Wynik<String> {
    let zly = "zapisanego hasła nie da się odczytać na tym koncie Windows; wpisz je ponownie w harmonogramie";
    if !s.is_ascii() || s.len() % 2 != 0 {
        return Err(zly.into());
    }
    let b: Option<Vec<u8>> = (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect();
    b.and_then(|b| dpapi(&b, false)).and_then(|b| String::from_utf8(b).ok()).ok_or(zly.into())
}

/// Tekst z konsoli jest w stronie kodowej OEM.
fn z_oem(b: &[u8]) -> String {
    let mut w = vec![0u16; b.len() + 1];
    // SAFETY: bufor wyjściowy ma co najmniej tyle znaków, ile bajtów wejścia; 1 = CP_OEMCP
    let n = unsafe { MultiByteToWideChar(1, 0, b.as_ptr(), b.len() as i32, w.as_mut_ptr(), w.len() as i32) };
    String::from_utf16_lossy(&w[..n.max(0) as usize]).trim().to_string()
}

pub fn schtasks(arg: &[&str]) -> Wynik<()> {
    let sys = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
    // CREATE_NO_WINDOW
    let r = std::process::Command::new(Path::new(&sys).join("System32\\schtasks.exe")).args(arg).creation_flags(0x0800_0000).output();
    let r = r.map_err(|e| format!("nie mogę uruchomić Harmonogramu zadań Windows: {e}"))?;
    if r.status.success() { Ok(()) } else { Err(format!("Harmonogram zadań Windows: {}", z_oem(&r.stderr))) }
}
