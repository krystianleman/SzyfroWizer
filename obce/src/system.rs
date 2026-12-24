//! Usługi Windows: strony kodowe, czasy, ilość pamięci.

use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Globalization::{GetOEMCP, MultiByteToWideChar, WideCharToMultiByte};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime,
};

/// Sekundy między 1601 a 1970 rokiem.
const EPOKA: i64 = 11_644_473_600;

/// Strona DOS-owa dla starych archiwów. Gdy system ma UTF-8 lub angielską, przyjmujemy polską 852.
pub fn strona_dos() -> u32 {
    match unsafe { GetOEMCP() } {
        0 | 437 | 65001 => 852,
        s => s,
    }
}

/// Nazwa z archiwum: UTF-8, a jeśli to nie UTF-8, strona DOS-owa.
pub fn dekoduj(bajty: &[u8]) -> String {
    match std::str::from_utf8(bajty) {
        Ok(t) => t.to_string(),
        Err(_) => ze_strony(bajty, strona_dos()).unwrap_or_else(|| String::from_utf8_lossy(bajty).into_owned()),
    }
}

fn ze_strony(bajty: &[u8], strona: u32) -> Option<String> {
    let n = i32::try_from(bajty.len()).ok()?;
    let mut wide = vec![0u16; bajty.len() * 2];
    let ile = unsafe { MultiByteToWideChar(strona, 0, bajty.as_ptr(), n, wide.as_mut_ptr(), wide.len() as i32) };
    (ile > 0).then(|| String::from_utf16_lossy(&wide[..ile as usize]))
}

/// Tekst w stronie kodowej; None, gdy choć jednego znaku nie da się zapisać.
pub fn do_strony(tekst: &str, strona: u32) -> Option<Vec<u8>> {
    let wide: Vec<u16> = tekst.encode_utf16().collect();
    let mut b = vec![0u8; wide.len() * 4];
    let ile = unsafe {
        WideCharToMultiByte(
            strona,
            0,
            wide.as_ptr(),
            i32::try_from(wide.len()).ok()?,
            b.as_mut_ptr(),
            b.len() as i32,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    if ile <= 0 {
        return None;
    }
    b.truncate(ile as usize);
    (ze_strony(&b, strona)? == tekst).then_some(b)
}

pub fn z_unix(sekundy: i64, nano: u32) -> Option<SystemTime> {
    let baza = if sekundy >= 0 {
        UNIX_EPOCH.checked_add(Duration::from_secs(sekundy as u64))?
    } else {
        UNIX_EPOCH.checked_sub(Duration::from_secs(sekundy.unsigned_abs()))?
    };
    baza.checked_add(Duration::from_nanos(nano as u64))
}

pub fn do_unix(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        // zaokrąglenie w dół, jak przy czasach po 1970
        Err(e) => -(e.duration().as_nanos().div_ceil(1_000_000_000) as i64),
    }
}

/// Liczba setek nanosekund od 1601 roku (FILETIME); 0 = brak czasu.
pub fn z_filetime(ft: u64) -> Option<SystemTime> {
    if ft == 0 {
        return None;
    }
    let s = i64::try_from(ft / 10_000_000).ok()? - EPOKA;
    z_unix(s, (ft % 10_000_000) as u32 * 100)
}

pub fn do_filetime(t: SystemTime) -> Option<u64> {
    let ns = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i128::try_from(d.as_nanos()).ok()?,
        Err(e) => -i128::try_from(e.duration().as_nanos()).ok()?,
    };
    u64::try_from(ns.div_euclid(100) + EPOKA as i128 * 10_000_000).ok()
}

/// Czas lokalny z pól DOS -> chwila (z uwzględnieniem czasu letniego w danym dniu).
pub fn z_lokalnego(r: u16, mies: u16, d: u16, g: u16, min: u16, s: u16) -> Option<SystemTime> {
    let lokalny = SYSTEMTIME {
        wYear: r,
        wMonth: mies,
        wDayOfWeek: 0,
        wDay: d,
        wHour: g,
        wMinute: min,
        wSecond: s,
        wMilliseconds: 0,
    };
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let mut ft = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    unsafe {
        if TzSpecificLocalTimeToSystemTime(std::ptr::null(), &lokalny, &mut utc) == 0
            || SystemTimeToFileTime(&utc, &mut ft) == 0
        {
            return None;
        }
    }
    z_filetime((ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64)
}

/// Chwila -> czas lokalny: rok, miesiąc, dzień, godzina, minuta, sekunda.
pub fn do_lokalnego(t: SystemTime) -> Option<[u16; 6]> {
    let f = do_filetime(t)?;
    let ft = FILETIME { dwLowDateTime: f as u32, dwHighDateTime: (f >> 32) as u32 };
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let mut l: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut l) == 0
        {
            return None;
        }
    }
    Some([l.wYear, l.wMonth, l.wDay, l.wHour, l.wMinute, l.wSecond])
}

/// (cała pamięć, wolna pamięć) w bajtach.
fn pamiec() -> (u64, u64) {
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return (4 << 30, 1 << 30);
    }
    (m.ullTotalPhys, m.ullAvailPhys)
}

/// Ile pamięci wolno zająć słownikowi dekompresora: połowa RAM, od 1 do 8 GB.
/// To ochrona przed spreparowanym archiwum, które żąda więcej, niż komputer ma.
pub fn limit_odczytu() -> u64 {
    (pamiec().0 / 2).clamp(1 << 30, 8 << 30)
}

pub fn komunikat_pamieci() -> String {
    format!(
        "Archiwum żąda więcej pamięci, niż pozwala bezpieczny limit ({} MB). Może być uszkodzone albo spreparowane.",
        limit_odczytu() >> 20
    )
}

/// Liczba wątków pakowania, gdy każdy zajmie `na_watek` bajtów.
pub fn watki(na_watek: u64) -> u32 {
    let rdzenie = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let budzet = (pamiec().1 / 3).clamp(256 << 20, 3 << 30);
    (budzet / na_watek.max(1)).clamp(1, rdzenie.min(16)) as u32
}
