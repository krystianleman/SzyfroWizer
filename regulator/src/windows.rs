//! Pomiary i ustawienia przez Windows API (własne deklaracje, bez bibliotek).
use crate::decyzja::{Ekran, Pomiar, StanRam};
use std::ffi::c_void;
use std::sync::Mutex;

type Uchwyt = *mut c_void;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Czas {
    dol: u32,
    gora: u32,
}

impl Czas {
    fn u64(self) -> u64 {
        (self.gora as u64) << 32 | self.dol as u64
    }
}

#[repr(C)]
#[derive(Default)]
struct PamiecSystemu {
    dlugosc: u32,
    obciazenie: u32,
    fiz_calosc: u64,
    fiz_wolne: u64,
    plik_calosc: u64,
    plik_wolne: u64,
    wirt_calosc: u64,
    wirt_wolne: u64,
    wirt_dodatkowe: u64,
}

#[repr(C)]
#[derive(Default)]
struct PamiecProcesu {
    dlugosc: u32,
    bledy_stron: u32,
    szczyt_ws: usize,
    ws: usize,
    pozostale: [usize; 6],
}

#[repr(C)]
#[derive(Default)]
struct Zasilanie {
    siec: u8,
    flagi: u8,
    procent: u8,
    oszczedzanie: u8,
    zostalo_s: u32,
    pelna_s: u32,
}

#[repr(C)]
struct Dlawienie {
    wersja: u32,
    maska: u32,
    stan: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> Uchwyt;
    fn GetCurrentThread() -> Uchwyt;
    fn GetSystemTimes(bezczynny: *mut Czas, jadro: *mut Czas, uzytkownik: *mut Czas) -> i32;
    fn GetProcessTimes(p: Uchwyt, start: *mut Czas, koniec: *mut Czas, jadro: *mut Czas, uzytkownik: *mut Czas) -> i32;
    fn GlobalMemoryStatusEx(p: *mut PamiecSystemu) -> i32;
    fn K32GetProcessMemoryInfo(p: Uchwyt, info: *mut PamiecProcesu, dlugosc: u32) -> i32;
    fn GetSystemPowerStatus(z: *mut Zasilanie) -> i32;
    fn SetPriorityClass(p: Uchwyt, klasa: u32) -> i32;
    fn SetThreadPriority(w: Uchwyt, priorytet: i32) -> i32;
    fn SetProcessInformation(p: Uchwyt, rodzaj: i32, info: *const c_void, dlugosc: u32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn SHQueryUserNotificationState(stan: *mut i32) -> i32;
}

const IDLE_PRIORITY_CLASS: u32 = 0x40;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
const THREAD_PRIORITY_HIGHEST: i32 = 2;
const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
const PROCESS_POWER_THROTTLING: i32 = 4;
const EXECUTION_SPEED: u32 = 1;

/// Źródło pomiarów; w testach podstawiana jest atrapa.
pub(crate) trait Zrodlo: Send + Sync {
    /// Pełny pomiar, wołany raz na takt.
    fn pomiar(&self) -> Pomiar;
    /// Sama pamięć, w tej chwili.
    fn pamiec(&self) -> StanRam;
    /// Tryb oszczędny procesora (EcoQoS).
    fn oszczednie(&self, _wlacz: bool) {}
    /// Trwa praca, na którą czeka człowiek.
    fn pilnie(&self, _wlacz: bool) {}
    /// Ustawienia wątku pomiarowego.
    fn watek_pomiaru(&self) {}
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Liczniki {
    pub bezczynny: u64,
    pub calosc: u64,
    pub my: u64,
}

struct Poprzedni {
    liczniki: Liczniki,
    inne: f32,
    my: f32,
    ekran: Ekran,
    nr: u32,
}

pub(crate) struct System(Mutex<Poprzedni>);

/// Tylko dla testów programu: na zajętym komputerze ustępowanie innym zamieniałoby je w czekanie.
fn bez_ustepowania() -> bool {
    static B: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *B.get_or_init(|| std::env::var_os("SZW_BEZ_USTEPOWANIA").is_some())
}

impl System {
    pub fn nowy() -> System {
        if !bez_ustepowania() {
            // SAFETY: pseudouchwyt bieżącego procesu, brak wskaźników.
            unsafe { SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS) };
        }
        System(Mutex::new(Poprzedni {
            liczniki: liczniki().unwrap_or_default(),
            inne: 0.0,
            my: 0.0,
            ekran: Ekran::Zwykly,
            nr: 0,
        }))
    }
}

pub(crate) fn liczniki() -> Option<Liczniki> {
    let (mut b, mut j, mut u) = (Czas::default(), Czas::default(), Czas::default());
    let (mut start, mut koniec, mut pj, mut pu) = (Czas::default(), Czas::default(), Czas::default(), Czas::default());
    // SAFETY: wszystkie wskaźniki prowadzą do żywych zmiennych właściwego typu.
    let ok = unsafe {
        GetSystemTimes(&mut b, &mut j, &mut u) != 0
            && GetProcessTimes(GetCurrentProcess(), &mut start, &mut koniec, &mut pj, &mut pu) != 0
    };
    // czas jądra zawiera już czas bezczynności
    ok.then(|| Liczniki { bezczynny: b.u64(), calosc: j.u64() + u.u64(), my: pj.u64() + pu.u64() })
}

fn ekran() -> Ekran {
    let mut s = 0i32;
    // SAFETY: wskaźnik na żywą zmienną.
    if unsafe { SHQueryUserNotificationState(&mut s) } < 0 {
        return Ekran::Zwykly;
    }
    match s {
        2 => Ekran::Pelny,
        3 => Ekran::Gra,
        4 => Ekran::Prezentacja,
        _ => Ekran::Zwykly,
    }
}

/// Procent naładowania, gdy komputer pracuje na baterii.
fn bateria() -> Option<u8> {
    let mut z = Zasilanie::default();
    // SAFETY: wskaźnik na żywą strukturę.
    let ok = unsafe { GetSystemPowerStatus(&mut z) } != 0;
    // flaga 128 = brak baterii, 255 = stan nieznany
    (ok && z.siec == 0 && z.flagi & 128 == 0).then_some(z.procent.min(100))
}

impl Zrodlo for System {
    fn pomiar(&self) -> Pomiar {
        let mut p = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = liczniki() {
            let calosc = l.calosc.saturating_sub(p.liczniki.calosc) as f32;
            if calosc > 0.0 {
                let zajete = calosc - l.bezczynny.saturating_sub(p.liczniki.bezczynny) as f32;
                let my = l.my.saturating_sub(p.liczniki.my) as f32;
                p.my = (100.0 * my / calosc).clamp(0.0, 100.0);
                p.inne = (100.0 * (zajete - my) / calosc).clamp(0.0, 100.0);
                p.liczniki = l;
            }
        }
        // zapytanie do powłoki jest droższe: raz na sekundę
        if p.nr % 5 == 0 {
            p.ekran = ekran();
        }
        p.nr = p.nr.wrapping_add(1);
        if bez_ustepowania() {
            return Pomiar { cpu_my: p.my, ram: self.pamiec(), ..Default::default() };
        }
        Pomiar { cpu_inne: p.inne, cpu_my: p.my, ram: self.pamiec(), bateria: bateria(), ekran: p.ekran }
    }

    fn pamiec(&self) -> StanRam {
        let mut s = PamiecSystemu { dlugosc: size_of::<PamiecSystemu>() as u32, ..Default::default() };
        let mut p = PamiecProcesu { dlugosc: size_of::<PamiecProcesu>() as u32, ..Default::default() };
        // SAFETY: struktury mają ustawioną długość i układ zgodny z Windows.
        unsafe {
            GlobalMemoryStatusEx(&mut s);
            K32GetProcessMemoryInfo(GetCurrentProcess(), &mut p, p.dlugosc);
        }
        StanRam { calosc: s.fiz_calosc, wolny: s.fiz_wolne, do_przydzialu: s.fiz_wolne.min(s.plik_wolne), my: p.ws as u64 }
    }

    fn oszczednie(&self, wlacz: bool) {
        let d = Dlawienie { wersja: 1, maska: EXECUTION_SPEED, stan: if wlacz { EXECUTION_SPEED } else { 0 } };
        // SAFETY: struktura żyje przez całe wywołanie; starszy Windows zwróci błąd bez skutków.
        unsafe {
            SetProcessInformation(GetCurrentProcess(), PROCESS_POWER_THROTTLING, &d as *const Dlawienie as *const c_void, size_of::<Dlawienie>() as u32);
        }
    }

    /// Klasa BELOW_NORMAL z wątkiem HIGHEST daje wątkom pilnym priorytet zwykłego programu (8), a pakowanie w tle (6) dalej ustępuje.
    fn pilnie(&self, wlacz: bool) {
        if bez_ustepowania() {
            return;
        }
        // SAFETY: pseudouchwyt bieżącego procesu, brak wskaźników.
        unsafe { SetPriorityClass(GetCurrentProcess(), if wlacz { BELOW_NORMAL_PRIORITY_CLASS } else { IDLE_PRIORITY_CLASS }) };
    }

    fn watek_pomiaru(&self) {
        // Proces jest IDLE; bez tego pomiar spóźniałby się właśnie wtedy, gdy komputer jest zajęty.
        wazny_watek();
    }
}

/// Krótka praca pomiarowa ma się odbyć na czas także w procesie o priorytecie IDLE.
pub(crate) fn wazny_watek() {
    // SAFETY: pseudouchwyt bieżącego wątku.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
}

pub(crate) fn priorytet_watku(pilny: bool) {
    // SAFETY: pseudouchwyt bieżącego wątku.
    unsafe { SetThreadPriority(GetCurrentThread(), if pilny { THREAD_PRIORITY_HIGHEST } else { 0 }) };
}

// ---------- liczniki wydajności Windows ----------

#[repr(C)]
#[derive(Clone, Copy)]
struct WartoscPdh {
    nazwa: *const u16,
    stan: u32,
    liczba: f64,
}

#[link(name = "pdh")]
extern "system" {
    fn PdhOpenQueryW(zrodlo: *const u16, dane: usize, zapytanie: *mut Uchwyt) -> u32;
    fn PdhAddEnglishCounterW(zapytanie: Uchwyt, sciezka: *const u16, dane: usize, licznik: *mut Uchwyt) -> u32;
    fn PdhCollectQueryData(zapytanie: Uchwyt) -> u32;
    fn PdhGetFormattedCounterArrayW(licznik: Uchwyt, format: u32, bajtow: *mut u32, ile: *mut u32, bufor: *mut WartoscPdh) -> u32;
    fn PdhCloseQuery(zapytanie: Uchwyt) -> u32;
}

const PDH_FMT_DOUBLE: u32 = 0x200;
const PDH_MORE_DATA: u32 = 0x8000_07D2;

/// Zapytanie o kilka liczników naraz; nazwy angielskie działają w każdym języku Windows.
pub(crate) struct Pdh {
    zapytanie: Uchwyt,
    /// `None`: ten komputer nie ma takiego licznika
    liczniki: Vec<Option<Uchwyt>>,
    bufor: Vec<WartoscPdh>,
}

impl Pdh {
    pub fn nowe(sciezki: &[&str]) -> Option<Pdh> {
        let mut zapytanie = std::ptr::null_mut();
        // SAFETY: wskaźnik na żywą zmienną; brak źródła oznacza dane bieżące.
        if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut zapytanie) } != 0 {
            return None;
        }
        let liczniki = sciezki.iter().map(|s| {
            let s: Vec<u16> = s.encode_utf16().chain([0]).collect();
            let mut l = std::ptr::null_mut();
            // SAFETY: otwarte zapytanie, tekst zakończony zerem.
            (unsafe { PdhAddEnglishCounterW(zapytanie, s.as_ptr(), 0, &mut l) } == 0).then_some(l)
        }).collect();
        // SAFETY: otwarte zapytanie. Pierwszy odczyt jest punktem odniesienia dla następnego.
        unsafe { PdhCollectQueryData(zapytanie) };
        Some(Pdh { zapytanie, liczniki, bufor: vec![] })
    }

    pub fn zbierz(&mut self) -> bool {
        // SAFETY: otwarte zapytanie.
        unsafe { PdhCollectQueryData(self.zapytanie) == 0 }
    }

    /// Wszystkie wystąpienia licznika od poprzedniego `zbierz`: nazwa i wartość.
    pub fn wartosci(&mut self, nr: usize) -> Option<Vec<(String, f64)>> {
        let l = self.liczniki[nr]?;
        let (mut bajtow, mut ile) = (0u32, 0u32);
        // SAFETY: zerowy rozmiar: funkcja podaje tylko, ile miejsca trzeba.
        let k = unsafe { PdhGetFormattedCounterArrayW(l, PDH_FMT_DOUBLE, &mut bajtow, &mut ile, std::ptr::null_mut()) };
        if k == 0 {
            return Some(vec![]);
        }
        if k != PDH_MORE_DATA {
            return None;
        }
        // za tablicą leżą jeszcze teksty nazw, więc liczę bajty, nie pozycje
        let miejsc = (bajtow as usize).div_ceil(size_of::<WartoscPdh>());
        self.bufor.clear();
        self.bufor.resize(miejsc, WartoscPdh { nazwa: std::ptr::null(), stan: 0, liczba: 0.0 });
        bajtow = (miejsc * size_of::<WartoscPdh>()) as u32;
        // SAFETY: bufor ma co najmniej `bajtow` bajtów i właściwe wyrównanie.
        if unsafe { PdhGetFormattedCounterArrayW(l, PDH_FMT_DOUBLE, &mut bajtow, &mut ile, self.bufor.as_mut_ptr()) } != 0 {
            return None;
        }
        // stan 0 i 1 to dane ważne; program, który dopiero ruszył, nie ma jeszcze poprzedniej próbki
        Some(self.bufor[..(ile as usize).min(miejsc)].iter().filter(|w| w.stan <= 1 && !w.nazwa.is_null() && w.liczba.is_finite()).map(|w| {
            // SAFETY: nazwa zakończona zerem leży w tym samym buforze.
            let n = unsafe { (0..).take_while(|&i| *w.nazwa.add(i) != 0).map(|i| *w.nazwa.add(i)).collect::<Vec<u16>>() };
            (String::from_utf16_lossy(&n), w.liczba)
        }).collect())
    }
}

impl Drop for Pdh {
    fn drop(&mut self) {
        // SAFETY: zamykane raz.
        unsafe { PdhCloseQuery(self.zapytanie) };
    }
}

#[cfg(test)]
pub(crate) fn klasa_priorytetu() -> u32 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetPriorityClass(p: Uchwyt) -> u32;
    }
    // SAFETY: pseudouchwyt bieżącego procesu.
    unsafe { GetPriorityClass(GetCurrentProcess()) }
}
