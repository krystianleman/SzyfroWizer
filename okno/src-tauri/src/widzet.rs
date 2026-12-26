//! Widżet postępu: małe okno na wolnym miejscu paska zadań, gdy okno programu jest zminimalizowane.
//!
//! Windows 11 nie pozwala wstawić niczego w sam pasek, więc okno leży nad nim, a tło ma przezroczyste.
//! Rysuje się samo, bez przeglądarki: kilkaset kilobajtów pamięci i dwa odświeżenia na sekundę.
use serde::Deserialize;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::{LibraryLoader::GetModuleHandleW, Registry};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Pasek {
    pub nazwa: String,
    /// None = jeszcze nie ruszyło
    pub procent: Option<f32>,
    pub opis: String,
    /// trwa | stoi | blad | ok | uwaga (odliczanie, bez procentów)
    pub stan: String,
}

pub enum Zdarzenie {
    /// Widżet jest już na ekranie, więc okno programu może zniknąć.
    Pokazany,
    Klik,
    /// Przeciągnięty: odległość od lewego brzegu paska w pikselach przy skali 100%.
    Miejsce(f32),
    Wylacz,
}

/// Najwięcej pasków naraz.
pub const NAJWIECEJ: usize = 3;
const SZEROKOSC: f32 = 320.0;
const NAJMNIEJ: f32 = 130.0;
const WYSOKOSC: f32 = 40.0;
const ODSTEP: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Miejsce {
    Nieznane,
    /// Pasek jest pełny albo nie da się go odczytać.
    Brak,
    /// Lewy brzeg i szerokość na ekranie.
    Jest(i32, i32),
}

struct Wspolne {
    paski: Mutex<Vec<Pasek>>,
    chciany: AtomicBool,
    miejsce: Mutex<Miejsce>,
    /// miejsce wskazane przez użytkownika
    wskazane: Mutex<Option<f32>>,
    okno: AtomicIsize,
    zdarzenie: Box<dyn Fn(Zdarzenie) + Send + Sync>,
    szukanie: OnceLock<std::thread::Thread>,
}
static W: OnceLock<Wspolne> = OnceLock::new();
static OBRAZ: Mutex<Obraz> = Mutex::new(Obraz { paski: vec![], widok: None, najazd: false, chwyt: None, ciagnie: false, pokazany: false });

struct Obraz {
    paski: Vec<Pasek>,
    widok: Option<Widok>,
    najazd: bool,
    /// (x myszy, x okna) w chwili naciśnięcia
    chwyt: Option<(i32, i32)>,
    ciagnie: bool,
    pokazany: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Widok {
    x: i32,
    y: i32,
    pub szer: i32,
    pub wys: i32,
    pub skala: f32,
    pub jasny: bool,
    pub najazd: bool,
    /// poza paskiem zadań: potrzebuje własnego tła
    pub plywa: bool,
}
impl Widok {
    pub fn probny(szer: i32, skala: f32, jasny: bool, najazd: bool, plywa: bool) -> Widok {
        Widok { x: 0, y: 0, szer, wys: (WYSOKOSC * skala) as i32, skala, jasny, najazd, plywa }
    }
}

const ODSWIEZ: u32 = WM_APP + 1;

fn zamek<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// ---------- sterowanie z programu ----------

pub fn przygotuj(zdarzenie: impl Fn(Zdarzenie) + Send + Sync + 'static) {
    let _ = W.set(Wspolne {
        paski: Mutex::default(), chciany: AtomicBool::new(false), miejsce: Mutex::new(Miejsce::Nieznane), wskazane: Mutex::default(),
        okno: AtomicIsize::new(0), zdarzenie: Box::new(zdarzenie), szukanie: OnceLock::new(),
    });
}
pub fn ustaw(mut paski: Vec<Pasek>) {
    let Some(s) = W.get() else { return };
    paski.truncate(NAJWIECEJ);
    if paski.is_empty() {
        // okno programu jest schowane, więc widżet nie może zniknąć razem z ostatnim zadaniem
        paski.push(Pasek { nazwa: "SzyfroWizer".into(), opis: "otwórz".into(), stan: "trwa".into(), ..Default::default() });
    }
    *zamek(&s.paski) = paski;
    if s.chciany.load(Relaxed) {
        obudz(s);
    }
}
pub fn wskaz_miejsce(x: Option<f32>) {
    if let Some(s) = W.get() {
        *zamek(&s.wskazane) = x.filter(|x| x.is_finite());
    }
}
pub fn widoczny() -> bool {
    W.get().is_some_and(|s| s.chciany.load(Relaxed))
}
/// Pierwsze pokazanie uruchamia oba wątki; później już tylko czekają.
pub fn pokaz(tak: bool) {
    let Some(s) = W.get() else { return };
    if s.chciany.swap(tak, Relaxed) == tak {
        return;
    }
    if tak && s.szukanie.get().is_none() {
        let t = std::thread::spawn(szukaj_miejsca);
        let _ = s.szukanie.set(t.thread().clone());
        std::thread::spawn(petla);
    }
    if let (true, Some(t)) = (tak, s.szukanie.get()) {
        t.unpark();
    }
    obudz(s);
}
fn obudz(s: &Wspolne) {
    let h = s.okno.load(Relaxed);
    if h != 0 {
        // SAFETY: wiadomość bez wskaźników do własnego okna
        unsafe { PostMessageW(h as HWND, ODSWIEZ, 0, 0) };
    }
}

// ---------- wolne miejsce na pasku ----------

/// Lewy brzeg i szerokość w pierwszej dostatecznie szerokiej przerwie, a gdy użytkownik wskazał miejsce: w najbliższej temu miejscu.
fn wybierz_miejsce(mut zajete: Vec<(i32, i32)>, od: i32, do_: i32, skala: f32, wskazane: Option<f32>) -> Miejsce {
    zajete.push((do_, do_));
    zajete.sort();
    let odstep = (ODSTEP * skala) as i32;
    let (mut x, mut przerwy) = (od, vec![]);
    for (a, b) in zajete {
        if a - x - 2 * odstep >= (NAJMNIEJ * skala) as i32 {
            przerwy.push((x + odstep, a - odstep));
        }
        x = x.max(b);
    }
    let szer = |(a, b): (i32, i32)| (b - a).min((SZEROKOSC * skala) as i32);
    match wskazane.map(|x| od + (x * skala) as i32) {
        Some(x) => przerwy.into_iter().map(|p| (x.clamp(p.0, p.1 - szer(p)), szer(p))).min_by_key(|p| (p.0 - x).abs()),
        None => przerwy.first().map(|p| (p.0, szer(*p))),
    }
    .map_or(Miejsce::Brak, |(x, s)| Miejsce::Jest(x, s))
}

fn pasek_zadan() -> HWND {
    // SAFETY: tekst zakończony zerem
    unsafe { FindWindowW(w("Shell_TrayWnd").as_ptr(), null()) }
}
fn prostokat(h: HWND) -> Option<RECT> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: nieważny uchwyt daje 0
    (unsafe { GetWindowRect(h, &mut r) } != 0).then_some(r)
}
fn skala(h: HWND) -> f32 {
    // SAFETY: nieważny uchwyt daje 0
    match unsafe { GetDpiForWindow(h) } {
        0 => 1.0,
        d => d as f32 / 96.0,
    }
}

/// Osobny wątek, bo pytania idą do Eksploratora, a zajęty Eksplorator nie może zatrzymać rysowania.
fn szukaj_miejsca() {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::UI::Accessibility::*;
    // SAFETY: zwykłe użycie COM we własnym wątku
    let a: Option<IUIAutomation> = unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
    };
    // SAFETY: jw.; prostokąty przychodzą jedną paczką
    let zajete = |h: HWND, r: &RECT| -> Option<Vec<(i32, i32)>> {
        let a = a.as_ref()?;
        unsafe {
            let pyt = a.CreateCacheRequest().ok()?;
            pyt.AddProperty(UIA_BoundingRectanglePropertyId).ok()?;
            let l = a.ElementFromHandle(windows::Win32::Foundation::HWND(h)).ok()?.FindAllBuildCache(TreeScope_Descendants, &a.CreateTrueCondition().ok()?, &pyt).ok()?;
            let mut v = vec![];
            for i in 0..l.Length().ok()? {
                let p = l.GetElement(i).ok()?.CachedBoundingRectangle().ok()?;
                // szerokie elementy to pojemniki na przyciski
                if p.right > p.left && p.right - p.left < (r.right - r.left) / 4 {
                    v.push((p.left, p.right));
                }
            }
            (!v.is_empty()).then_some(v)
        }
    };
    let s = W.get().unwrap();
    loop {
        if !s.chciany.load(Relaxed) {
            std::thread::park();
            continue;
        }
        let h = pasek_zadan();
        let nowe = match prostokat(h) {
            Some(r) if r.right - r.left > r.bottom - r.top => {
                zajete(h, &r).map_or(Miejsce::Brak, |z| wybierz_miejsce(z, r.left, r.right, skala(h), *zamek(&s.wskazane)))
            }
            _ => Miejsce::Brak,
        };
        let zmiana = std::mem::replace(&mut *zamek(&s.miejsce), nowe) != nowe;
        if zmiana {
            obudz(s);
        }
        std::thread::park_timeout(Duration::from_secs(2));
    }
}

// ---------- rysowanie ----------

type Kolor = (u8, u8, u8);
struct Plotno {
    w: i32,
    h: i32,
    /// BGRA z przemnożoną przezroczystością, tak jak chce UpdateLayeredWindow
    p: Vec<u32>,
}
impl Plotno {
    fn punkt(&mut self, x: i32, y: i32, (r, g, b): Kolor, a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let d = &mut self.p[(y * self.w + x) as usize];
        let k = |stary: u32, nowy: f32| (nowy * a + stary as f32 * (1.0 - a)).round().clamp(0.0, 255.0) as u32;
        *d = k(*d >> 24, 255.0) << 24 | k(*d >> 16 & 255, r as f32) << 16 | k(*d >> 8 & 255, g as f32) << 8 | k(*d & 255, b as f32);
    }
    /// Prostokąt z zaokrąglonymi rogami i gładką krawędzią.
    fn prostokat(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, kolor: Kolor, a: f32) {
        let r = r.min(w / 2.0).min(h / 2.0);
        for py in y.floor() as i32..(y + h).ceil() as i32 {
            for px in x.floor() as i32..(x + w).ceil() as i32 {
                let (dx, dy) = ((px as f32 + 0.5 - x - w / 2.0).abs() - w / 2.0 + r, (py as f32 + 0.5 - y - h / 2.0).abs() - h / 2.0 + r);
                let odl = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
                self.punkt(px, py, kolor, a * (0.5 - odl).clamp(0.0, 1.0));
            }
        }
    }
    /// Zwraca szerokość napisu. Za długi kończy się wielokropkiem. Rysowany cztery razy większy i zmniejszany, bo samo GDI daje poszarpane litery.
    fn napis(&mut self, t: &str, (x, y, w, h): (i32, i32, i32, i32), px: f32, gruby: bool, do_prawej: bool, kolor: Kolor) -> i32 {
        if w <= 0 || h <= 0 || t.is_empty() {
            return 0;
        }
        const N: i32 = 4;
        let (dw, dh) = (w * N, h * N);
        let mut r = RECT { left: 0, top: 0, right: dw, bottom: dh };
        let mut szer = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let tekst: Vec<u16> = t.encode_utf16().collect();
        // SAFETY: wszystkie obiekty GDI są zwalniane tutaj, a bufor bitmapy żyje do DeleteObject
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut bity: *mut core::ffi::c_void = null_mut();
            let bmp = CreateDIBSection(dc, &opis_bitmapy(dw, dh), DIB_RGB_COLORS, &mut bity, null_mut(), 0);
            if dc.is_null() || bmp.is_null() || bity.is_null() {
                DeleteObject(bmp);
                DeleteDC(dc);
                return 0;
            }
            let font = CreateFontW(-((px * N as f32).round() as i32), 0, 0, 0, if gruby { 600 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET as _, 0, 0, ANTIALIASED_QUALITY as _, 0, self::w("Segoe UI").as_ptr());
            let (b0, f0) = (SelectObject(dc, bmp), SelectObject(dc, font));
            SetBkMode(dc, TRANSPARENT as _);
            SetTextColor(dc, 0x00FF_FFFF);
            let styl = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
            DrawTextW(dc, tekst.as_ptr(), tekst.len() as i32, &mut szer, styl | DT_CALCRECT);
            DrawTextW(dc, tekst.as_ptr(), tekst.len() as i32, &mut r, styl | DT_END_ELLIPSIS | if do_prawej { DT_RIGHT } else { DT_LEFT });
            GdiFlush();
            // biały napis na czarnym tle: jasność punktu to krycie
            let maska = std::slice::from_raw_parts(bity as *const u32, (dw * dh) as usize);
            let mut suma = vec![0u32; (w * h) as usize];
            for (i, p) in maska.iter().enumerate().filter(|(_, p)| **p & 255 != 0) {
                let i = i as i32;
                suma[(i / dw / N * w + i % dw / N) as usize] += p & 255;
            }
            for (i, p) in suma.into_iter().enumerate().filter(|(_, p)| *p > 0) {
                // lekkie wzmocnienie: cienkie kreski po zmniejszeniu bledną
                self.punkt(x + i as i32 % w, y + i as i32 / w, kolor, (p as f32 / (255 * N * N) as f32).powf(0.8));
            }
            SelectObject(dc, b0);
            SelectObject(dc, f0);
            DeleteObject(font);
            DeleteObject(bmp);
            DeleteDC(dc);
        }
        (szer.right / N + 1).min(w)
    }
}
fn opis_bitmapy(w: i32, h: i32) -> BITMAPINFO {
    // SAFETY: same liczby, zero jest poprawną wartością
    let mut b: BITMAPINFO = unsafe { std::mem::zeroed() };
    b.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..b.bmiHeader };
    b
}

/// Jedno zadanie: nazwa i opis nad paskiem. Dwa i trzy: po jednym wierszu z nazwą, paskiem i procentem.
pub fn narysuj(paski: &[Pasek], v: &Widok) -> Vec<u32> {
    let mut c = Plotno { w: v.szer, h: v.wys, p: vec![0; (v.szer * v.wys) as usize] };
    let (sz, wy, s) = (v.szer as f32, v.wys as f32, v.skala);
    let (atrament, drugi, tlo): (Kolor, Kolor, Kolor) = if v.jasny { ((27, 27, 27), (86, 92, 96), (0, 0, 0)) } else { ((255, 255, 255), (196, 203, 208), (255, 255, 255)) };
    if v.plywa {
        c.prostokat((0.0, 0.0, sz, wy), 8.0 * s, if v.jasny { (243, 246, 247) } else { (32, 38, 43) }, 0.97);
    } else {
        // prawie niewidoczne tło: bez niego kliknięcie między literami trafiałoby w pasek zadań
        c.prostokat((0.0, 0.0, sz, wy), 0.0, tlo, 0.005);
    }
    if v.najazd {
        c.prostokat((0.0, 0.0, sz, wy), 5.0 * s, tlo, if v.jasny { 0.06 } else { 0.08 });
    }
    let barwa = |p: &Pasek| match (p.stan.as_str(), v.jasny) {
        ("stoi" | "uwaga", false) => (243, 185, 75),
        ("stoi" | "uwaga", true) => (176, 112, 0),
        ("blad", false) => (255, 138, 117),
        ("blad", true) => (196, 43, 28),
        ("ok", false) => (108, 203, 142),
        ("ok", true) => (15, 123, 65),
        (_, false) => (44, 196, 179),
        (_, true) => (15, 133, 123),
    };
    let proc = |p: &Pasek| p.procent.map(|x| format!("{}%", x.clamp(0.0, 100.0).floor()));
    let tasma = |c: &mut Plotno, p: &Pasek, x: f32, y: f32, w: f32, h: f32| {
        c.prostokat((x, y, w, h), h / 2.0, tlo, if v.jasny { 0.16 } else { 0.2 });
        let ile = p.procent.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0 * w;
        if ile > 0.5 {
            c.prostokat((x, y, ile.max(h), h), h / 2.0, barwa(p), 1.0);
        }
    };
    let mar = 8.0 * s;
    if let [p] = paski {
        let (y, h) = ((wy - 30.0 * s) / 2.0, (18.0 * s) as i32);
        let pole = (mar as i32, y as i32, (sz - 2.0 * mar) as i32, h);
        let procent = proc(p).filter(|_| matches!(p.stan.as_str(), "trwa" | "stoi")).unwrap_or_default();
        // w wąskim miejscu przy procencie nie ma już czasu
        let opis = if sz < 200.0 * s && !procent.is_empty() { String::new() } else { p.opis.clone() };
        let opis = [procent, opis].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("  ");
        let kolor = if p.stan == "trwa" { drugi } else { barwa(p) };
        // opis ma pierwszeństwo, ale nie zabiera więcej niż dwie trzecie
        let szer = c.napis(&opis, (pole.0 + pole.2 / 3, pole.1, pole.2 - pole.2 / 3, h), 12.0 * s, false, true, kolor);
        c.napis(&p.nazwa, (pole.0, pole.1, pole.2 - szer - mar as i32, h), 12.0 * s, true, false, atrament);
        tasma(&mut c, p, mar, y + 23.0 * s, sz - 2.0 * mar, 5.0 * s);
    } else {
        let n = paski.len().max(1) as f32;
        let (wiersz, px) = ((wy - 2.0 * s) / n, if n > 2.0 { 10.5 * s } else { 12.0 * s });
        let procent = 36.0 * s;
        // w wąskim miejscu zostają same paski
        let nazwa = if sz < 200.0 * s { 0.0 } else { (sz * 0.4).min(130.0 * s) };
        for (i, p) in paski.iter().enumerate() {
            let y = s + wiersz * i as f32;
            c.napis(&p.nazwa, (mar as i32, y as i32, (nazwa - mar) as i32, wiersz.ceil() as i32), px, false, false, atrament);
            let x = mar.max(nazwa + mar / 2.0);
            tasma(&mut c, p, x, (y + wiersz / 2.0 - 2.0 * s).round(), sz - x - procent - mar, 4.0 * s);
            let t = proc(p).unwrap_or("–".into());
            c.napis(&t, ((sz - mar - procent) as i32, y as i32, procent as i32, wiersz.ceil() as i32), px, false, true, if p.stan == "trwa" { drugi } else { barwa(p) });
        }
    }
    c.p
}

fn jasny_pasek() -> bool {
    let (mut v, mut ile) = (0u32, 4u32);
    // SAFETY: bufor ma 4 bajty, tyle ile zgłaszam
    let k = unsafe {
        Registry::RegGetValueW(Registry::HKEY_CURRENT_USER, w("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize").as_ptr(), w("SystemUsesLightTheme").as_ptr(),
            Registry::RRF_RT_REG_DWORD, null_mut(), &mut v as *mut _ as *mut _, &mut ile)
    };
    k == 0 && v == 1
}

// ---------- okno ----------

fn petla() {
    // SAFETY: teksty i struktury żyją do końca wywołań, procedury mają właściwe sygnatury
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (klasa, modul) = (w("SzyfroWizerWidzet"), GetModuleHandleW(null()));
        let k = WNDCLASSW { lpfnWndProc: Some(procedura), hInstance: modul, lpszClassName: klasa.as_ptr(), hCursor: LoadCursorW(null_mut(), IDC_HAND), ..std::mem::zeroed() };
        RegisterClassW(&k);
        let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST, klasa.as_ptr(), w("SzyfroWizer").as_ptr(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), modul, null());
        if h.is_null() {
            return dziennik::wpis("BŁĄD", &format!("nie udało się utworzyć widżetu: {}", std::io::Error::last_os_error()));
        }
        W.get().unwrap().okno.store(h as isize, Relaxed);
        // pasek zadań po kliknięciu wychodzi na wierzch, więc widżet od razu wraca nad niego
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(zmiana_okna), 0, 0, WINEVENT_OUTOFCONTEXT);
        odswiez(h);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
}
unsafe extern "system" fn zmiana_okna(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    if let Some(s) = W.get() {
        obudz(s);
    }
}

/// Gra, film albo prezentacja na całym ekranie z paskiem zadań.
fn pelny_ekran(pasek: HWND) -> bool {
    // SAFETY: zapytania o okna; bufor klasy ma podaną długość
    unsafe {
        let h = GetForegroundWindow();
        let ekran = MonitorFromWindow(pasek, MONITOR_DEFAULTTOPRIMARY);
        if h.is_null() || h == pasek || MonitorFromWindow(h, MONITOR_DEFAULTTONULL) != ekran {
            return false;
        }
        // przy pasku, który sam się chowa, zwykłe zmaksymalizowane okno też zajmuje cały ekran
        if IsZoomed(h) != 0 && GetWindowLongW(h, GWL_STYLE) as u32 & WS_THICKFRAME != 0 {
            return false;
        }
        let mut m: MONITORINFO = std::mem::zeroed();
        m.cbSize = size_of::<MONITORINFO>() as u32;
        let (Some(r), true) = (prostokat(h), GetMonitorInfoW(ekran, &mut m) != 0) else { return false };
        let e = m.rcMonitor;
        if r.left > e.left || r.top > e.top || r.right < e.right || r.bottom < e.bottom {
            return false;
        }
        let mut k = [0u16; 64];
        let n = GetClassNameW(h, k.as_mut_ptr(), 64).max(0) as usize;
        // pulpit, menu Start i widok zadań też zajmują cały ekran
        !matches!(String::from_utf16_lossy(&k[..n]).as_str(), "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow" | "XamlExplorerHostIslandWindow")
    }
}

/// Gdzie i jak duży ma teraz być widżet. None = schowany.
fn widok(s: &Wspolne, najazd: bool) -> Option<Widok> {
    if !s.chciany.load(Relaxed) {
        return None;
    }
    let pasek = pasek_zadan();
    let miejsce = *zamek(&s.miejsce);
    if miejsce == Miejsce::Nieznane || pelny_ekran(pasek) {
        return None;
    }
    let (sk, jasny) = (skala(pasek), jasny_pasek());
    let wys = (WYSOKOSC * sk) as i32;
    // SAFETY: struktura z podanym rozmiarem; nieważny uchwyt paska daje ekran główny
    let m = unsafe {
        let mut m: MONITORINFO = std::mem::zeroed();
        m.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(pasek, MONITOR_DEFAULTTOPRIMARY), &mut m);
        m
    };
    if let (Miejsce::Jest(x, szer), Some(r)) = (miejsce, prostokat(pasek)) {
        let (gora, dol) = (r.top.max(m.rcMonitor.top), r.bottom.min(m.rcMonitor.bottom));
        // pasek, który sam się chowa, zabiera widżet ze sobą
        if dol - gora < (r.bottom - r.top) * 2 / 3 {
            return None;
        }
        let wys = wys.min(r.bottom - r.top);
        return Some(Widok { x, y: r.top + (r.bottom - r.top - wys) / 2, szer, wys, skala: sk, jasny, najazd, plywa: false });
    }
    let (szer, o) = ((SZEROKOSC * sk) as i32, (12.0 * sk) as i32);
    Some(Widok { x: m.rcWork.right - szer - o, y: m.rcWork.bottom - wys - o, szer, wys, skala: sk, jasny, najazd, plywa: true })
}

fn odswiez(h: HWND) {
    let Some(s) = W.get() else { return };
    let mut o = zamek(&OBRAZ);
    if o.ciagnie {
        return;
    }
    let v = widok(s, o.najazd);
    let Some(v) = v else {
        // SAFETY: własne okno; przy schowanym na stałe zegar nie jest potrzebny
        unsafe {
            ShowWindow(h, SW_HIDE);
            if s.chciany.load(Relaxed) {
                SetTimer(h, 1, 500, None);
            } else {
                KillTimer(h, 1);
                (o.pokazany, o.najazd) = (false, false);
            }
        }
        o.widok = None;
        return;
    };
    let paski = zamek(&s.paski).clone();
    if o.widok != Some(v) || o.paski != paski {
        poloz(h, &narysuj(&paski, &v), &v);
        let opis = paski.iter().map(|p| format!("{} {}", p.nazwa, p.procent.map_or(p.opis.clone(), |x| format!("{x:.0}%")))).collect::<Vec<_>>().join(", ");
        // SAFETY: tekst zakończony zerem; czyta go czytnik ekranu
        unsafe { SetWindowTextW(h, w(&format!("SzyfroWizer: {opis}")).as_ptr()) };
        (o.widok, o.paski) = (Some(v), paski);
    }
    // SAFETY: własne okno
    unsafe {
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        SetTimer(h, 1, 500, None);
    }
    if !std::mem::replace(&mut o.pokazany, true) {
        drop(o);
        (s.zdarzenie)(Zdarzenie::Pokazany);
    }
}
fn poloz(h: HWND, punkty: &[u32], v: &Widok) {
    // SAFETY: bitmapa ma dokładnie szer * wys punktów; obiekty zwalniane na końcu
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut bity: *mut core::ffi::c_void = null_mut();
        let bmp = CreateDIBSection(dc, &opis_bitmapy(v.szer, v.wys), DIB_RGB_COLORS, &mut bity, null_mut(), 0);
        if !bmp.is_null() && !bity.is_null() {
            std::ptr::copy_nonoverlapping(punkty.as_ptr(), bity as *mut u32, punkty.len());
            let stary = SelectObject(dc, bmp);
            let (gdzie, ile, zero) = (POINT { x: v.x, y: v.y }, SIZE { cx: v.szer, cy: v.wys }, POINT { x: 0, y: 0 });
            let b = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(h, null_mut(), &gdzie, &ile, dc, &zero, 0, &b, ULW_ALPHA);
            SelectObject(dc, stary);
        }
        DeleteObject(bmp);
        DeleteDC(dc);
    }
}

fn menu(h: HWND) {
    // SAFETY: menu zwalniane po użyciu; blokada OBRAZ nie jest tu trzymana, bo menu ma własną pętlę wiadomości
    let co = unsafe {
        let m = CreatePopupMenu();
        AppendMenuW(m, MF_STRING, 1, w("Otwórz SzyfroWizer").as_ptr());
        AppendMenuW(m, MF_STRING, 2, w("Nie pokazuj widżetu na pasku zadań").as_ptr());
        SetMenuDefaultItem(m, 1, 0);
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        SetForegroundWindow(h);
        let co = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN, p.x, prostokat(h).map_or(p.y, |r| r.top), 0, h, null()); // nad widżetem, bo on wraca na wierzch
        PostMessageW(h, WM_NULL, 0, 0);
        DestroyMenu(m);
        co
    };
    if let Some(s) = W.get() {
        match co {
            1 => (s.zdarzenie)(Zdarzenie::Klik),
            2 => (s.zdarzenie)(Zdarzenie::Wylacz),
            _ => {}
        }
    }
}

unsafe extern "system" fn procedura(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(s) = W.get() else { return DefWindowProcW(h, m, wp, lp) };
    let mysz = || {
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        p.x
    };
    match m {
        ODSWIEZ | WM_TIMER | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => odswiez(h),
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN => {
            if let Some(r) = prostokat(h) {
                zamek(&OBRAZ).chwyt = Some((mysz(), r.left));
                SetCapture(h);
            }
        }
        WM_MOUSEMOVE => {
            let mut o = zamek(&OBRAZ);
            if let Some((x0, okno0)) = o.chwyt {
                let dx = mysz() - x0;
                let v = o.widok;
                if let Some(v) = v.filter(|v| !v.plywa && (o.ciagnie || dx.abs() as f32 > 5.0 * v.skala)) {
                    o.ciagnie = true;
                    drop(o);
                    SetWindowPos(h, HWND_TOPMOST, okno0 + dx, v.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                }
            } else if !o.najazd {
                o.najazd = true;
                drop(o);
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                TrackMouseEvent(&mut t);
                odswiez(h);
            }
        }
        // WM_MOUSELEAVE
        0x02A3 => {
            zamek(&OBRAZ).najazd = false;
            odswiez(h);
        }
        WM_LBUTTONUP => {
            let mut o = zamek(&OBRAZ);
            let (chwyt, ciagnal) = (o.chwyt.take(), std::mem::take(&mut o.ciagnie));
            // położenie na ekranie nie zgadza się już z zapamiętanym
            if ciagnal {
                o.widok = None;
            }
            drop(o);
            ReleaseCapture();
            if ciagnal {
                let pasek = pasek_zadan();
                if let (Some(r), Some(p)) = (prostokat(h), prostokat(pasek)) {
                    let x = (r.left - p.left) as f32 / skala(pasek);
                    *zamek(&s.wskazane) = Some(x);
                    // bez tego odświeżenie odesłałoby widżet na chwilę w stare miejsce
                    *zamek(&s.miejsce) = Miejsce::Jest(r.left, r.right - r.left);
                    (s.zdarzenie)(Zdarzenie::Miejsce(x));
                    if let Some(t) = s.szukanie.get() {
                        t.unpark();
                    }
                }
                odswiez(h);
            } else if chwyt.is_some() {
                (s.zdarzenie)(Zdarzenie::Klik);
            }
        }
        WM_CAPTURECHANGED => {
            let mut o = zamek(&OBRAZ);
            if o.chwyt.take().is_some() && std::mem::take(&mut o.ciagnie) {
                o.widok = None;
            }
        }
        WM_RBUTTONUP => menu(h),
        // Alt+F4 ani zamykanie z zewnątrz nie zostawia programu bez okna
        WM_CLOSE => {}
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    0
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn miejsce_na_pasku() {
        // typowy układ: pogoda, przerwa, Start z ikonami, przerwa, zegar
        let z = vec![(0, 125), (545, 580), (586, 806), (810, 1380), (1640, 1919)];
        assert_eq!(wybierz_miejsce(z.clone(), 0, 1919, 1.0, None), Miejsce::Jest(133, 320));
        // przeciągnięty w prawo zostaje w prawej przerwie, a z ikon jest z nich wypychany
        assert_eq!(wybierz_miejsce(z.clone(), 0, 1919, 1.0, Some(1500.0)), Miejsce::Jest(1388, 244));
        assert_eq!(wybierz_miejsce(z.clone(), 0, 1919, 1.0, Some(600.0)), Miejsce::Jest(217, 320));
        assert_eq!(wybierz_miejsce(z.clone(), 0, 1919, 1.0, Some(-50.0)), Miejsce::Jest(133, 320));
        // ikony od lewej: zostaje miejsce przed zegarem
        assert_eq!(wybierz_miejsce(vec![(0, 900), (1300, 1919)], 0, 1919, 1.5, None), Miejsce::Jest(912, 376));
        assert_eq!(wybierz_miejsce(vec![(0, 1000), (1100, 1919)], 0, 1919, 1.0, None), Miejsce::Brak);
        // zachodzące na siebie elementy
        assert_eq!(wybierz_miejsce(vec![(0, 700), (100, 200), (1000, 1919)], 0, 1919, 1.0, None), Miejsce::Jest(708, 284));
    }

    #[test]
    fn rysunek_miesci_sie_i_pokazuje_postep() {
        let p = |n: &str, x: f32, s: &str| Pasek { nazwa: n.into(), procent: Some(x), opis: "ok. 3 min".into(), stan: s.into() };
        for szer in [130, 200, 320] {
            for ile in 0..=3 {
                for jasny in [false, true] {
                    let v = Widok::probny(szer, 1.0, jasny, false, false);
                    let paski: Vec<_> = (0..ile).map(|i| p("bardzo długa nazwa archiwum ze zdjęciami.szw", 40.0 * i as f32, "trwa")).collect();
                    let o = narysuj(&paski, &v);
                    assert_eq!(o.len(), (v.szer * v.wys) as usize);
                    // składowe nie mogą przekraczać krycia, bo Windows rozjaśniłby punkt
                    assert!(o.iter().all(|k| [k >> 16 & 255, k >> 8 & 255, k & 255].iter().all(|x| *x <= (k >> 24) + 1)));
                }
            }
        }
        let v = Widok::probny(320, 1.0, false, false, false);
        let zielone = |x: f32| narysuj(&[p("a", x, "trwa")], &v).iter().filter(|k| *k & 0xFFFFFF == 0x2CC4B3).count();
        let (a, b, c) = (zielone(0.0), zielone(50.0), zielone(100.0));
        assert!(a == 0 && b > 300 && c > b * 9 / 5, "{a} {b} {c}");
    }
}
