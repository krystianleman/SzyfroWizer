//! Drobne wywołania Windows: Kosz.
use std::os::windows::ffi::OsStrExt;
use rdzen::dysk::litera;
use std::path::PathBuf;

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
}

fn w(p: &std::ffi::OsStr) -> Vec<u16> {
    p.encode_wide().chain([0]).collect()
}

/// Do Kosza trafiają tylko pliki z dysków stałych: pendrive i sieć nie mają Kosza i skasowałyby plik na zawsze.
/// `zostaje`: co dopisać do odmowy, np. „archiwum zostało na miejscu”.
pub fn do_kosza(pliki: &[PathBuf], zostaje: &str) -> Result<(), String> {
    let pliki = pliki.iter().map(std::path::absolute).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    // najpierw wszystkie dyski, żeby nie zatrzymać się w połowie listy
    for p in &pliki {
        let Some(d) = litera(p) else { return Err(format!("ten dysk nie ma Kosza, {zostaje}")) };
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
