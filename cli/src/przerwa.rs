//! Przerwy w całej pracy: zamykanie Windows, planowane wyłączenie komputera i planowana przerwa.
//!
//! Windows pozwala wstrzymać zamykanie systemu tylko programowi z widocznym oknem najwyższego poziomu, a silnik go nie ma.
//! Dlatego na czas zadań dostaje przezroczyste okno 1×1. Gdyby Windows i tak go zabił, zostaje dziennik postępu.
use crate::polecenia::Polecenie;
use crate::serwer::{wypisz, zamek, Serwer};
use serde::Serialize;
use serde_json::{json, Value};
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::{Console, Diagnostics::Debug, LibraryLoader, Registry, Shutdown, Threading};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Przerwa {
    /// przycisk „Przerwij”
    Reczna,
    Plan,
    /// użytkownik zamyka Windows
    Windows,
    /// planowane wyłączenie komputera
    Wylaczenie,
}

pub fn unix() -> i64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64)
}
pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// ---------- plan ----------

/// Tyle czasu na rozmyślenie się przed wyłączeniem.
const ODLICZANIE: Duration = Duration::from_secs(60);
const ODLICZANIE_TERAZ: Duration = Duration::from_secs(10);
/// Komputer uśpiony w porze planu nie może się wyłączyć godzinę później, gdy ktoś przy nim pracuje.
const SPOZNIENIE: i64 = 600;
/// Taka przerwa między dwoma sprawdzeniami znaczy, że komputer spał.
const USPIENIE: i64 = 5;
/// Inny program zatrzymał zamykanie Windows: praca rusza dalej.
const NIE_WYLACZONO: Duration = Duration::from_secs(300);

pub struct Plan {
    wylacz: bool,
    /// None = po zakończeniu zadań
    o: Option<i64>,
    /// ile zadań było skończonych, gdy plan zaczął czekać na koniec pracy
    skonczone: u64,
    odliczaj: Duration,
    wznow_o: i64,
    koniec_odliczania: Option<Instant>,
    /// kiedy ostatnio sprawdzono odliczanie (sekundy unix)
    widziane: i64,
    wylaczono: Option<Instant>,
}
impl Plan {
    pub fn json(&self) -> Value {
        json!({"co": if self.wylacz { "wylacz" } else { "przerwa" }, "o": self.o, "wznow_o": self.wznow_o,
            "zostalo": self.koniec_odliczania.map(|k| k.saturating_duration_since(Instant::now()).as_secs_f64().ceil()), "wylaczam": self.wylaczono.is_some()})
    }
}
fn oglos(p: Option<&Plan>, uwaga: Option<&str>) {
    wypisz(json!({"typ": "plan", "plan": p.map(Plan::json), "uwaga": uwaga}));
}

/// Polecenia `plan` i `plan_anuluj`.
pub fn zaplanuj(s: &Arc<Serwer>, p: &Polecenie) {
    let mut plan = zamek(&s.plan);
    if p.cmd == "plan_anuluj" {
        let bylo = plan.take();
        oglos(None, None);
        drop(plan);
        if bylo.is_some_and(|b| b.wylaczono.is_some()) {
            s.wznow_wszystko(Some(Przerwa::Wylaczenie));
        }
        return;
    }
    let teraz = p.kiedy == "teraz";
    let o = if teraz { Some(unix()) } else { (p.kiedy == "godzina").then_some(p.o_czasie) };
    let zle = match (p.co.as_str(), p.kiedy.as_str()) {
        ("wylacz", "teraz" | "po_zadaniach") | ("przerwa", "teraz") => None,
        ("wylacz" | "przerwa", "godzina") if p.o_czasie > unix() => None,
        ("wylacz" | "przerwa", "godzina") => Some("ta godzina już minęła"),
        _ => Some("nieznany rodzaj przerwy"),
    };
    let zle = zle.or((p.co == "przerwa" && p.wznow_o != 0 && p.wznow_o <= o.unwrap_or(0)).then_some("przerwa kończy się przed początkiem"));
    if let Some(z) = zle {
        return oglos(plan.as_ref(), Some(z));
    }
    let bylo = plan.replace(Plan { wylacz: p.co == "wylacz", o, skonczone: s.skonczone(), odliczaj: if teraz { ODLICZANIE_TERAZ } else { ODLICZANIE }, wznow_o: p.wznow_o, koniec_odliczania: None, widziane: 0, wylaczono: None });
    oglos(plan.as_ref(), None);
    drop(plan);
    // nowy plan w chwili, gdy poprzedni już zatrzymał pracę przed wyłączeniem: tamta przerwa nie ma się czym skończyć
    if bylo.is_some_and(|b| b.wylaczono.is_some()) {
        s.wznow_wszystko(Some(Przerwa::Wylaczenie));
    }
}

/// Co pół sekundy: czy nadeszła pora planu albo końca przerwy.
fn takt(s: &Arc<Serwer>, sekunda: bool) {
    let (przerwa, wznow_o) = s.stan_przerwy();
    if przerwa == Some(Przerwa::Plan) && wznow_o > 0 && unix() >= wznow_o {
        s.wznow_wszystko(Some(Przerwa::Plan));
    }
    let mut g = zamek(&s.plan);
    let Some(p) = g.as_mut() else { return };
    if let Some(t) = p.wylaczono {
        if t.elapsed() > NIE_WYLACZONO {
            *g = None;
            oglos(None, Some("Windows nie wyłączył komputera, więc zadania ruszyły dalej"));
            drop(g);
            s.wznow_wszystko(Some(Przerwa::Wylaczenie));
        }
        return;
    }
    let spal = unix() - std::mem::replace(&mut p.widziane, unix()) > USPIENIE;
    match p.koniec_odliczania {
        // komputer zasnął w trakcie odliczania: po obudzeniu ktoś przy nim siedzi i musi mieć czas, żeby je odwołać
        Some(_) if spal => {
            if p.o.is_some_and(|t| unix() - t > SPOZNIENIE) {
                *g = None;
                return oglos(None, Some("komputer spał, więc planowane wyłączenie przepadło"));
            }
            p.koniec_odliczania = Some(Instant::now() + ODLICZANIE);
            return oglos(Some(p), None);
        }
        // w trakcie odliczania doszło nowe zadanie: wyłączenie czeka na jego koniec
        Some(_) if p.o.is_none() && (!s.bezczynny() || s.inne_pracuja()) => {
            p.koniec_odliczania = None;
            return oglos(Some(p), None);
        }
        Some(k) if Instant::now() < k => {
            if sekunda {
                oglos(Some(p), None);
            }
            return;
        }
        Some(_) => {}
        None => {
            let pora = match p.o {
                Some(t) if unix() - t > SPOZNIENIE => {
                    *g = None;
                    return oglos(None, Some("pora planowanej przerwy minęła, gdy komputer spał, więc plan przepadł"));
                }
                Some(t) => unix() >= t,
                // bez zadań nie ma na co czekać: komputer nie może się wyłączyć od samego włączenia przełącznika
                // silnik po zamkniętym oknie i archiwizacja z harmonogramu też muszą skończyć
                None => s.skonczone() > p.skonczone && s.bezczynny() && !s.inne_pracuja(),
            };
            if !pora {
                return;
            }
            if p.wylacz {
                p.koniec_odliczania = Some(Instant::now() + p.odliczaj);
                return oglos(Some(p), None);
            }
        }
    }
    if !p.wylacz {
        let wznow_o = p.wznow_o;
        *g = None;
        oglos(None, None);
        drop(g);
        s.przerwij(Przerwa::Plan, wznow_o);
        if s.czekaj_na_zapis(Duration::from_secs(600)) {
            wypisz(json!({"typ": "zapisane"}));
        }
        return;
    }
    p.wylaczono = Some(Instant::now());
    oglos(Some(p), None);
    drop(g);
    s.przerwij(Przerwa::Wylaczenie, 0);
    let zapisane = s.czekaj_na_zapis(Duration::from_secs(600));
    // przez ten czas ktoś mógł się rozmyślić
    if zamek(&s.plan).as_ref().is_none_or(|p| p.wylaczono.is_none()) {
        return s.wznow_wszystko(Some(Przerwa::Wylaczenie));
    }
    if s.stan_przerwy().0.is_none() {
        // „Wznów pracę” w trakcie zapisu
        *zamek(&s.plan) = None;
        return oglos(None, Some("praca ruszyła dalej, więc komputer zostaje włączony"));
    }
    let w = if zapisane { wylacz_komputer() } else { Err("zadania nie zatrzymały się na czas".into()) };
    if let Err(e) = w {
        *zamek(&s.plan) = None;
        dziennik::wpis("BŁĄD", &format!("wyłączenie komputera: {e}"));
        oglos(None, Some(&format!("nie udało się wyłączyć komputera: {e}")));
        s.wznow_wszystko(Some(Przerwa::Wylaczenie));
    }
}

/// Zwykłe wyłączenie, bez wymuszania: inne programy zdążą zapytać o niezapisane dokumenty.
fn wylacz_komputer() -> Result<(), String> {
    // testy: zamiast wyłączenia wpis do pliku
    if let Some(p) = std::env::var_os("SZW_WYLACZ_ATRAPA") {
        return std::fs::write(p, "wylacz").map_err(|e| e.to_string());
    }
    if std::env::var_os("SZW_DANE").is_some() {
        return Err("tryb testowy".into());
    }
    let sys = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
    dziennik::wpis("INFO", "planowane wyłączenie komputera, postęp zadań zapisany");
    let r = std::process::Command::new(std::path::Path::new(&sys).join("System32\\shutdown.exe")).args(["/s", "/t", "0"]).creation_flags(0x0800_0000).output().map_err(|e| e.to_string())?;
    if r.status.success() { Ok(()) } else { Err(format!("kod {}", r.status.code().unwrap_or(-1))) }
}

// ---------- start po włączeniu komputera ----------

/// RunOnce: Windows sam usuwa wpis, zanim uruchomi program, więc zepsuty program nie będzie startował w kółko.
pub fn autostart(wlacz: bool) {
    let klucz = match (std::env::var("SZW_AUTOSTART"), std::env::var_os("SZW_DANE")) {
        (Ok(k), _) => k,
        (_, Some(_)) => return,
        _ => "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce".into(),
    };
    let Some(okno) = std::env::current_exe().ok().map(|p| p.with_file_name("SzyfroWizer.exe")).filter(|p| !wlacz || p.is_file()) else { return };
    let (klucz, nazwa, tekst) = (w(&klucz), w("SzyfroWizer"), w(&format!("\"{}\" --wznow", okno.display())));
    // SAFETY: teksty zakończone zerem, długość w bajtach razem z zerem
    let k = unsafe {
        if wlacz {
            Registry::RegSetKeyValueW(Registry::HKEY_CURRENT_USER, klucz.as_ptr(), nazwa.as_ptr(), Registry::REG_SZ, tekst.as_ptr().cast(), tekst.len() as u32 * 2)
        } else {
            Registry::RegDeleteKeyValueW(Registry::HKEY_CURRENT_USER, klucz.as_ptr(), nazwa.as_ptr())
        }
    };
    if k != 0 && wlacz {
        dziennik::wpis("BŁĄD", &format!("nie udało się ustawić startu po włączeniu komputera (kod {k})"));
    }
}

// ---------- okno silnika ----------

static SERWER: OnceLock<Arc<Serwer>> = OnceLock::new();
static OKNO: AtomicIsize = AtomicIsize::new(0);
const POKAZ: u32 = WM_APP + 1;

pub fn przygotuj(s: &Arc<Serwer>) {
    if SERWER.set(s.clone()).is_err() {
        return;
    }
    // SAFETY: wywołania bez wskaźników
    unsafe {
        // pusty czytnik kart albo wyjęty dysk ma dać błąd, a nie okienko Windows zatrzymujące zadanie
        Debug::SetErrorMode(Debug::SEM_FAILCRITICALERRORS);
        // silnik ma usłyszeć o zamykaniu Windows przed oknem programu
        Threading::SetProcessShutdownParameters(0x300, 0);
        // program konsolowy Windows zabija po 5 s, bez pytania; uruchomiony z potoku konsoli nie potrzebuje
        if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
            Console::FreeConsole();
        }
    }
    std::thread::spawn(okno);
    let s = s.clone();
    std::thread::spawn(move || {
        for nr in 0u64.. {
            std::thread::sleep(Duration::from_millis(500));
            takt(&s, nr % 2 == 0);
            let h = OKNO.load(Relaxed);
            if h != 0 {
                // SAFETY: uchwyt własnego okna; wiadomość bez wskaźników
                unsafe { PostMessageW(h as HWND, POKAZ, !s.bezczynny() as usize, 0) };
            }
        }
    });
}

fn okno() {
    let klasa = w("SzyfroWizerSilnik");
    // SAFETY: teksty i struktury żyją do końca wywołań, procedura okna ma właściwą sygnaturę
    unsafe {
        let modul = LibraryLoader::GetModuleHandleW(std::ptr::null());
        let k = WNDCLASSW { lpfnWndProc: Some(procedura), hInstance: modul, lpszClassName: klasa.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&k);
        let styl = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let h = CreateWindowExW(styl, klasa.as_ptr(), w("SzyfroWizer").as_ptr(), WS_POPUP, 0, 0, 1, 1, std::ptr::null_mut(), std::ptr::null_mut(), modul, std::ptr::null());
        if h.is_null() {
            return dziennik::wpis("BŁĄD", &format!("nie udało się utworzyć okna silnika, więc zamykanie Windows nie zaczeka na zapis postępu: {}", std::io::Error::last_os_error()));
        }
        SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
        OKNO.store(h as isize, Relaxed);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
}

unsafe extern "system" fn procedura(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(s) = SERWER.get() else { return DefWindowProcW(h, m, wp, lp) };
    match m {
        POKAZ => {
            if (IsWindowVisible(h) != 0) != (wp != 0) {
                ShowWindow(h, if wp != 0 { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
            0
        }
        WM_QUERYENDSESSION => {
            dziennik::wpis("INFO", "Windows się zamyka, zapisuję postęp zadań");
            Shutdown::ShutdownBlockReasonCreate(h, w("Zapisuję postęp zadań, to potrwa chwilę").as_ptr());
            s.przerwij(Przerwa::Windows, 0);
            1
        }
        WM_ENDSESSION => {
            if wp != 0 {
                // wymuszone zamykanie potrafi pominąć pytanie
                s.przerwij(Przerwa::Windows, 0);
                let ok = s.czekaj_na_zapis(Duration::from_secs(600));
                dziennik::wpis("INFO", if ok { "postęp zapisany, Windows może się zamknąć" } else { "nie wszystkie zadania stanęły przed zamknięciem Windows" });
            } else {
                s.wznow_wszystko(Some(Przerwa::Windows));
            }
            Shutdown::ShutdownBlockReasonDestroy(h);
            if wp != 0 && lp as u32 & ENDSESSION_CLOSEAPP != 0 {
                // zamyka nas instalator, a nie Windows
                crate::serwer::dopisz_reszte();
                std::process::exit(0);
            }
            0
        }
        // to okno nie ma przycisku zamykania
        WM_CLOSE => 0,
        _ => DefWindowProcW(h, m, wp, lp),
    }
}
