//! Drobne wywołania Windows: Kosz, rodzaj dysku.
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[repr(C)]
struct Operacja {
    okno: *mut u8,
    co: u32,
    z: *const u16,
    dokad: *const u16,
    flagi: u16,
    przerwano: i32,
    mapa: *mut u8,
    tytul: *const u16,
}
#[link(name = "shell32")]
extern "system" {
    fn SHFileOperationW(o: *mut Operacja) -> i32;
}
extern "system" {
    fn GetDriveTypeW(p: *const u16) -> u32;
    fn CreateFileW(n: *const u16, d: u32, s: u32, b: *const u8, c: u32, f: u32, t: *mut u8) -> isize;
    fn DeviceIoControl(h: isize, k: u32, we: *const u8, n: u32, wy: *mut u8, m: u32, ile: *mut u32, o: *mut u8) -> i32;
    fn CloseHandle(h: isize) -> i32;
}

fn w(p: &std::ffi::OsStr) -> Vec<u16> {
    p.encode_wide().chain([0]).collect()
}

fn dysk(p: &Path) -> Option<char> {
    use std::path::{Component, Prefix::*};
    match std::path::absolute(p).ok()?.components().next()? {
        Component::Prefix(x) => match x.kind() {
            Disk(d) | VerbatimDisk(d) => Some((d as char).to_ascii_uppercase()),
            _ => None,
        },
        _ => None,
    }
}

/// Do Kosza trafiają tylko pliki z dysków stałych: pendrive i sieć nie mają Kosza i skasowałyby plik na zawsze.
/// `zostaje`: co dopisać do odmowy, np. „archiwum zostało na miejscu”.
pub fn do_kosza(pliki: &[PathBuf], zostaje: &str) -> Result<(), String> {
    let pliki = pliki.iter().map(std::path::absolute).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    // najpierw wszystkie dyski, żeby nie zatrzymać się w połowie listy
    for p in &pliki {
        let Some(d) = dysk(p) else { return Err(format!("ten dysk nie ma Kosza, {zostaje}")) };
        // SAFETY: tekst zakończony zerem
        if unsafe { GetDriveTypeW(w(format!("{d}:\\").as_ref()).as_ptr()) } != 3 {
            return Err(format!("ten dysk nie ma Kosza, {zostaje}"));
        }
    }
    for p in &pliki {
        let mut z = w(p.as_os_str());
        z.push(0);
        // ALLOWUNDO | NOCONFIRMATION | SILENT | NOERRORUI | WANTNUKEWARNING
        let mut o = Operacja { okno: std::ptr::null_mut(), co: 3, z: z.as_ptr(), dokad: std::ptr::null(), flagi: 0x40 | 0x10 | 4 | 0x400 | 0x4000, przerwano: 0, mapa: std::ptr::null_mut(), tytul: std::ptr::null() };
        // SAFETY: struktura zgodna z SHFILEOPSTRUCTW (x64), lista ścieżek zakończona podwójnym zerem
        let k = unsafe { SHFileOperationW(&mut o) };
        if k != 0 || o.przerwano != 0 || p.exists() {
            return Err(format!("nie udało się przenieść „{}” do Kosza (kod {k})", p.display()));
        }
    }
    Ok(())
}

/// Dysk talerzowy traci dużo czasu na skakanie między plikami.
pub fn talerzowy(p: &Path) -> bool {
    let Some(d) = dysk(p) else { return true };
    // SAFETY: uchwyt bez praw dostępu, bufory o podanych długościach, uchwyt zawsze zamykany
    unsafe {
        let h = CreateFileW(w(format!("\\\\.\\{d}:").as_ref()).as_ptr(), 0, 3, std::ptr::null(), 3, 0, std::ptr::null_mut());
        if h == -1 {
            return false;
        }
        // STORAGE_PROPERTY_QUERY { StorageDeviceSeekPenaltyProperty = 7, PropertyStandardQuery = 0 }
        let we = [7u32, 0, 0];
        let mut wy = [0u32; 3];
        let mut n = 0;
        let ok = DeviceIoControl(h, 0x2D1400, we.as_ptr().cast(), 12, wy.as_mut_ptr().cast(), 12, &mut n, std::ptr::null_mut());
        CloseHandle(h);
        ok != 0 && n >= 9 && wy[2] & 0xFF != 0
    }
}
