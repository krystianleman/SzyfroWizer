//! SzyfroWizer – okno programu. Cała praca na archiwach dzieje się w `szw.exe serwer`;
//! tutaj jest tylko łącznik: silnik <-> interfejs, foldery, okna wyboru, wywołania z Eksploratora.
pub mod akcje;
pub mod api;
pub mod pliki;
pub mod silnik;
pub mod widocznosc;
pub mod widzet;

use akcje::Akcja;
use pliki::Wynik;
use serde::{Deserialize, Serialize};
use silnik::{Silnik, Zdarzenie};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

const OKNO: &str = "glowne";
type Kanal = Arc<Mutex<Option<Channel<InvokeResponseBody>>>>;

struct Program {
    silnik: Silnik,
    kanal: Kanal,
    /// Wywołania z Eksploratora czekające, aż interfejs je odbierze.
    akcje: Mutex<Vec<Akcja>>,
    zadania: AtomicU32,
    /// Moment ostatniej próby zamknięcia (ms od startu), gdyby interfejs nie odpowiadał.
    zamykanie: AtomicU64,
    start: std::time::Instant,
    /// Start razem z Windows, żeby dokończyć przerwane zadania: okno nie wyskakuje na wierzch.
    cicho: AtomicBool,
    widzet: AtomicBool,
    /// zadania w toku; bez nich minimalizacja jest zwykła
    czynne: AtomicBool,
    api: Arc<api::Api>,
    api_dziala: AtomicBool,
}

fn zamek<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- silnik ----------

/// Interfejs podaje kanał, którym dostaje wiersze silnika. Uruchamia silnik, jeśli stoi.
#[tauri::command]
fn silnik_polacz(app: AppHandle, p: State<Program>, kanal: Channel<InvokeResponseBody>) -> Wynik<bool> {
    let dzialal = p.silnik.dziala();
    *zamek(&p.kanal) = Some(kanal);
    p.silnik.uruchom()?;
    // dopiero teraz: wcześniej interfejs nie miałby jak pokazać zleconego zadania
    if !p.api_dziala.swap(true, Ordering::Relaxed) {
        p.api.clone().sluchaj(Arc::new(DlaApi(app)));
    }
    Ok(dzialal)
}

struct DlaApi(AppHandle);
impl api::Okno for DlaApi {
    fn silnik(&self, wiersz: String) -> Result<(), String> {
        self.0.state::<Program>().silnik.wyslij(wiersz)
    }
    fn interfejs(&self, v: serde_json::Value) {
        let k = zamek(&self.0.state::<Program>().kanal).clone();
        if let Some(k) = k {
            let _ = k.send(InvokeResponseBody::Json(v.to_string()));
        }
    }
    fn pokaz(&self, a: Akcja) {
        zamek(&self.0.state::<Program>().akcje).push(a);
        let _ = self.0.emit("akcja", ());
        przywroc_okno(&self.0);
    }
}

/// Ustawienia API i gotowe wpisy do podłączenia. Cudzych plików ustawień program nie zmienia.
#[tauri::command]
fn api_stan() -> serde_json::Value {
    let exe = std::env::current_exe().map(|p| p.with_file_name("szw.exe").to_string_lossy().into_owned()).unwrap_or_default();
    serde_json::json!({
        "zgody": lacze::zasady::Zgody::wczytaj(),
        "polecenie": format!("claude mcp add --scope user szyfrowizer -- \"{exe}\" mcp"),
        "wpis": format!("{:#}", serde_json::json!({"mcpServers": {"szyfrowizer": {"command": exe, "args": ["mcp"]}}})),
        "bez_mcp": format!("\"{exe}\" api"),
    })
}
#[tauri::command]
fn api_ustaw(zgody: lacze::zasady::Zgody) -> Wynik<()> {
    zgody.zapisz()
}

#[tauri::command]
fn silnik_uruchom(p: State<Program>) -> Wynik<()> {
    p.silnik.uruchom()
}

// celowo nie async: kolejność poleceń musi zostać zachowana, a wysłanie to tylko wpis do kolejki
#[tauri::command]
fn silnik_wyslij(p: State<Program>, wiersz: String) -> Wynik<()> {
    p.silnik.wyslij(wiersz)
}

// ---------- foldery ----------

#[derive(Serialize)]
struct Miejsce {
    nazwa: &'static str,
    sciezka: String,
}

#[tauri::command(async)]
fn dyski() -> Vec<pliki::Dysk> {
    pliki::dyski()
}

#[tauri::command(async)]
fn miejsca(app: AppHandle) -> Vec<Miejsce> {
    let p = app.path();
    [("Pulpit", p.desktop_dir()), ("Pobrane", p.download_dir()), ("Dokumenty", p.document_dir()), ("Obrazy", p.picture_dir())]
        .into_iter()
        .filter_map(|(nazwa, s)| s.ok().map(|s| Miejsce { nazwa, sciezka: s.to_string_lossy().into_owned() }))
        .collect()
}

#[tauri::command(async)]
fn folder(sciezka: PathBuf, tylko_foldery: bool) -> Wynik<Vec<pliki::Wpis>> {
    pliki::folder(&sciezka, tylko_foldery)
}

#[tauri::command(async)]
fn szukaj(sciezka: PathBuf, fraza: String) -> Wynik<pliki::Znalezione> {
    pliki::szukaj(&sciezka, &fraza, 20_000, Duration::from_secs(30))
}

#[tauri::command]
fn przerwij_szukanie() {
    pliki::przerwij_szukanie()
}

#[tauri::command(async)]
fn informacje(sciezki: Vec<String>) -> Vec<pliki::Informacja> {
    pliki::informacje(sciezki)
}

#[tauri::command(async)]
fn wolna_nazwa(folder: PathBuf, nazwa: String, rozszerzenie: String) -> String {
    pliki::wolna_nazwa(&folder, &nazwa, &rozszerzenie).to_string_lossy().into_owned()
}

#[tauri::command(async)]
fn pokaz_w_folderze(sciezka: String) -> Wynik<()> {
    pliki::pokaz_w_folderze(&sciezka)
}

// bez async: ShellExecute potrzebuje wątku z COM, a ma go wątek okna
#[tauri::command]
fn otworz(sciezka: String) -> Wynik<()> {
    pliki::otworz(&sciezka)
}

// ---------- okna wyboru i przeciąganie ----------

#[derive(Deserialize)]
struct Filtr {
    nazwa: String,
    rozszerzenia: Vec<String>,
}

#[derive(Deserialize)]
struct Wybor {
    /// plik | pliki | folder | zapisz
    rodzaj: String,
    tytul: String,
    #[serde(default)]
    folder: String,
    #[serde(default)]
    nazwa: String,
    #[serde(default)]
    filtry: Vec<Filtr>,
}

/// Systemowe okno wyboru. Pusta lista = zrezygnowano.
#[tauri::command]
async fn wybierz(okno: WebviewWindow, wybor: Wybor) -> Vec<String> {
    let mut d = rfd::AsyncFileDialog::new().set_parent(&okno).set_title(&wybor.tytul);
    if Path::new(&wybor.folder).is_dir() {
        d = d.set_directory(&wybor.folder);
    }
    if !wybor.nazwa.is_empty() {
        d = d.set_file_name(&wybor.nazwa);
    }
    for f in &wybor.filtry {
        d = d.add_filter(&f.nazwa, &f.rozszerzenia);
    }
    let w = match wybor.rodzaj.as_str() {
        "pliki" => d.pick_files().await.unwrap_or_default(),
        "folder" => d.pick_folder().await.into_iter().collect(),
        "zapisz" => d.save_file().await.into_iter().collect(),
        _ => d.pick_file().await.into_iter().collect(),
    };
    w.iter().map(|p| p.path().to_string_lossy().into_owned()).collect()
}

/// Przeciąganie plików z listy do Eksploratora lub innego programu. Wraca po upuszczeniu.
#[tauri::command]
async fn przeciagnij(okno: WebviewWindow, sciezki: Vec<PathBuf>) -> Wynik<bool> {
    if sciezki.is_empty() || sciezki.iter().any(|p| !p.exists()) {
        return Err("Tych plików nie ma już na dysku.".into());
    }
    let (nad, odb) = std::sync::mpsc::channel();
    let okno2 = okno.clone();
    okno.run_on_main_thread(move || {
        let nad2 = nad.clone();
        let obraz = drag::Image::Raw(include_bytes!("../icons/przeciaganie.png").to_vec());
        let w = drag::start_drag(&okno2, drag::DragItem::Files(sciezki), obraz, move |w, _| {
            let _ = nad2.send(Ok(matches!(w, drag::DragResult::Dropped)));
        }, drag::Options::default());
        if let Err(e) = w {
            let _ = nad.send(Err(format!("Przeciąganie nie powiodło się: {e}")));
        }
    })
    .map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || odb.recv().unwrap_or(Ok(false))).await.map_err(|e| e.to_string())?
}

// ---------- program ----------

/// Potrzebna silnikowi do wpisów w Eksploratorze.
#[tauri::command]
fn sciezka_programu() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

#[tauri::command]
fn pobierz_akcje(p: State<Program>) -> Vec<Akcja> {
    std::mem::take(&mut zamek(&p.akcje))
}

#[tauri::command]
fn pokaz_okno(okno: WebviewWindow, p: State<Program>) {
    // użytkownik mógł otworzyć okno, zanim strona się wczytała
    let otwarte = okno.is_visible().unwrap_or(false) && !okno.is_minimized().unwrap_or(true);
    if p.cicho.swap(false, Ordering::Relaxed) && !otwarte {
        pokaz_zwiniete(&okno);
        dopasuj_widzet(okno.app_handle());
        // strona nie słuchała jeszcze, gdy poszła pierwsza wiadomość o widoczności
        let _ = okno.emit("widocznosc", false);
        return;
    }
    let _ = okno.show();
    let _ = okno.set_focus();
}

// ---------- widżet na pasku zadań ----------

/// Zwinięte, ale z przyciskiem na pasku. Kolejność jest ważna: samo `minimize` ukrytego okna nie daje przycisku.
fn pokaz_zwiniete(o: &WebviewWindow) {
    let _ = o.minimize();
    let _ = o.show();
}
fn przywroc_okno(app: &AppHandle) {
    if let Some(p) = app.try_state::<Program>() {
        // użytkownik sam otworzył okno, więc cichy start już go nie zwinie
        p.cicho.store(false, Ordering::Relaxed);
    }
    widzet::pokaz(false);
    if let Some(o) = app.get_webview_window(OKNO) {
        let _ = o.show();
        let _ = o.unminimize();
        let _ = o.set_focus();
    }
}
/// Widżet zastępuje zminimalizowane okno, dopóki trwają zadania; po ich końcu zostaje z wynikiem, aż ktoś go kliknie.
fn dopasuj_widzet(app: &AppHandle) {
    let (Some(p), Some(o)) = (app.try_state::<Program>(), app.get_webview_window(OKNO)) else { return };
    let male = o.is_minimized().unwrap_or(false);
    widzet::pokaz(male && p.widzet.load(Ordering::Relaxed) && (widzet::widoczny() || p.czynne.load(Ordering::Relaxed)));
}
fn zdarzenie_widzetu(app: &AppHandle, z: widzet::Zdarzenie) {
    match z {
        // przycisk na pasku znika dopiero wtedy, gdy widżet naprawdę jest na ekranie
        widzet::Zdarzenie::Pokazany => {
            // sprawdzenie i schowanie razem, w wątku okna: inaczej mogłoby zniknąć okno przed chwilą przywrócone
            let app2 = app.clone();
            let _ = app.run_on_main_thread(move || {
                let Some(o) = app2.get_webview_window(OKNO).filter(|o| widzet::widoczny() && o.is_minimized().unwrap_or(false)) else { return };
                let _ = o.hide();
                if let Ok(h) = o.hwnd() {
                    // okno pokazane przez `przywolaj_okno` Tauri uważa za ukryte i samo by go nie schowało
                    // SAFETY: własne okno, wywołanie w jego wątku
                    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(h.0 as _, windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE) };
                }
            });
        }
        widzet::Zdarzenie::Klik => przywroc_okno(app),
        widzet::Zdarzenie::Miejsce(x) => {
            let _ = app.emit("widzet_miejsce", x);
        }
        widzet::Zdarzenie::Wylacz => {
            app.state::<Program>().widzet.store(false, Ordering::Relaxed);
            widzet::pokaz(false);
            let _ = app.emit("widzet_wylaczony", ());
            // okno wraca jako zwykły przycisk na pasku
            if let Some(o) = app.get_webview_window(OKNO) {
                let _ = o.show();
            }
        }
    }
}

#[tauri::command]
fn widzet_ustaw(app: AppHandle, p: State<Program>, wlaczony: bool, x: Option<f32>) {
    p.widzet.store(wlaczony, Ordering::Relaxed);
    widzet::wskaz_miejsce(x);
    dopasuj_widzet(&app);
}
#[tauri::command]
fn widzet_stan(app: AppHandle, p: State<Program>, paski: Vec<widzet::Pasek>, czynne: bool) {
    p.czynne.store(czynne, Ordering::Relaxed);
    widzet::ustaw(paski);
    if czynne && !widzet::widoczny() {
        dopasuj_widzet(&app);
    }
}
/// Ważna wiadomość przy schowanym oknie: pokazuje je na wierzchu, ale nie zabiera klawiatury.
#[tauri::command]
fn przywolaj_okno(okno: WebviewWindow) {
    let Ok(h) = okno.hwnd() else { return };
    if okno.is_visible().unwrap_or(false) && !okno.is_minimized().unwrap_or(false) {
        return;
    }
    widzet::pokaz(false);
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    // SAFETY: własne okno, wywołanie w jego wątku
    unsafe {
        ShowWindow(h.0 as _, SW_SHOWNOACTIVATE);
        for po in [HWND_TOPMOST, HWND_NOTOPMOST] {
            SetWindowPos(h.0 as _, po, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// Błąd interfejsu dla dziennika. Treść przygotowuje interfejs, bez haseł.
#[tauri::command(async)]
fn dziennik_wpis(tekst: String) {
    dziennik::wpis("BŁĄD", &tekst);
}

/// Otwiera dziennik błędów w Notatniku; pusty dziennik powstaje, żeby było co otworzyć.
#[tauri::command]
fn dziennik_otworz() -> Wynik<()> {
    let p = dziennik::plik().ok_or("Windows nie podał folderu danych użytkownika.")?;
    if !p.exists() {
        dziennik::wpis("INFO", "dziennik jest pusty: nie było żadnych błędów");
    }
    pliki::otworz(&p.to_string_lossy())
}

/// Ile zadań trwa: od tego zależy pytanie przy zamykaniu okna.
#[tauri::command]
fn ile_zadan(p: State<Program>, ile: u32) {
    p.zadania.store(ile, Ordering::Relaxed);
}

/// Zamyka okno. Silnik dostaje wszystkie wysłane polecenia i sam kończy to, co zaczął.
#[tauri::command(async)]
fn zamknij(app: AppHandle, p: State<Program>) {
    p.silnik.domknij();
    app.exit(0);
}

fn zapisz_akcje(app: &AppHandle, argumenty: &[String], folder: &Path) {
    if let Some(a) = akcje::czytaj(argumenty, folder) {
        zamek(&app.state::<Program>().akcje).push(a);
        let _ = app.emit("akcja", ());
    }
}

fn przy_zamykaniu(app: &AppHandle) -> bool {
    let p = app.state::<Program>();
    if p.zadania.load(Ordering::Relaxed) == 0 {
        return true;
    }
    // druga próba w ciągu 10 s zamyka zawsze, nawet gdy interfejs się zawiesił
    let teraz = p.start.elapsed().as_millis() as u64 + 1;
    let ostatnio = p.zamykanie.swap(teraz, Ordering::Relaxed);
    if ostatnio != 0 && teraz - ostatnio < 10_000 {
        return true;
    }
    let _ = app.emit("zamykanie", ());
    false
}

fn komunikat_startu(blad: &str) {
    dziennik::wpis("BŁĄD", &format!("nie udało się otworzyć okna: {blad}"));
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("SzyfroWizer")
        .set_description(format!("Nie udało się otworzyć okna: {blad}\n\nProgram potrzebuje składnika Microsoft Edge WebView2."))
        .show();
}

/// Tytuł okna z numerem jak w nazwie wydania: „1.0.3” z tauri.conf.json to 1.03.
fn tytul(wersja: &str) -> String {
    let (glowna, reszta) = wersja.split_once('.').unwrap_or((wersja, ""));
    format!("SzyfroWizer {glowna}.{}", reszta.replace('.', ""))
}

#[test]
fn numer_w_tytule_okna() {
    assert_eq!(tytul("1.0.3"), "SzyfroWizer 1.03");
    assert_eq!(tytul("1.1.0"), "SzyfroWizer 1.10");
}

pub fn uruchom() {
    let kontekst = tauri::generate_context!();
    dziennik::start("okno", tytul(&kontekst.package_info().version.to_string()).trim_start_matches("SzyfroWizer "), |_| false);
    let cicho = std::env::args().any(|a| a == "--wznow");
    let folder_programu = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let kanal: Kanal = Arc::default();
    let kanal2 = kanal.clone();
    let api: Arc<api::Api> = Arc::default();
    let api2 = api.clone();
    let silnik = Silnik::nowy(
        folder_programu.join("szw.exe"),
        Arc::new(move |z| {
            let tekst = match z {
                Zdarzenie::Wiersz(w) => w,
                Zdarzenie::Koniec { kod, szczegoly } => {
                    if kod != Some(0) {
                        // ujemne kody Windows czyta się szesnastkowo: 0xC0000005 to błędny dostęp do pamięci
                        dziennik::wpis("AWARIA", &format!("silnik przestał działać, kod {}\n{szczegoly}", kod.map_or("nieznany".into(), |k| format!("{k} (0x{:08X})", k as u32))));
                    }
                    serde_json::json!({"typ": "silnik_koniec", "kod": kod, "szczegoly": szczegoly}).to_string()
                }
            };
            api2.z_silnika(&tekst);
            let k = zamek(&kanal2).clone();
            if let Some(k) = k {
                let _ = k.send(InvokeResponseBody::Json(tekst));
            }
        }),
    );

    let mut program = tauri::Builder::default();
    // okno testowe ma własny potok i nie może oddać głosu oknu, którego używa człowiek
    if std::env::var_os("SZW_POTOK").is_none() {
        program = program.plugin(tauri_plugin_single_instance::init(|app, argumenty, folder| {
            zapisz_akcje(app, argumenty.get(1..).unwrap_or(&[]), Path::new(&folder));
            przywroc_okno(app);
        }));
    }
    let wynik = program
        .manage(Program {
            silnik,
            kanal,
            akcje: Mutex::default(),
            zadania: AtomicU32::new(0),
            zamykanie: AtomicU64::new(0),
            start: std::time::Instant::now(),
            cicho: AtomicBool::new(cicho),
            widzet: AtomicBool::new(false),
            czynne: AtomicBool::new(false),
            api,
            api_dziala: AtomicBool::new(false),
        })
        .setup(move |app| {
            let a = app.handle().clone();
            widzet::przygotuj(move |z| zdarzenie_widzetu(&a, z));
            let argumenty: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
            zapisz_akcje(app.handle(), &argumenty, &std::env::current_dir().unwrap_or_default());

            let mut b = WebviewWindowBuilder::new(app, OKNO, WebviewUrl::default())
                .title(tytul(&app.package_info().version.to_string()))
                .inner_size(1240.0, 780.0)
                .min_inner_size(640.0, 420.0)
                .center()
                .visible(false)
                .zoom_hotkeys_enabled(true)
                .general_autofill_enabled(false)
                .on_navigation(|u| u.host_str() == Some("tauri.localhost") || u.scheme() == "tauri");
            // tryb przenośny: folder `dane` obok programu trzyma dane przeglądarki okna
            let dane = folder_programu.join("dane");
            if dane.is_dir() {
                b = b.data_directory(dane);
            }
            // błąd zwrócony z `setup` Tauri zamienia na ciche zamknięcie, więc komunikat pokazuję tutaj
            let okno = b.build().unwrap_or_else(|e| {
                komunikat_startu(&e.to_string());
                std::process::exit(1)
            });

            // interfejs sam pokazuje okno po narysowaniu; to jest zabezpieczenie
            let okno2 = okno.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(4));
                if !okno2.is_visible().unwrap_or(true) && !widzet::widoczny() {
                    if okno2.state::<Program>().cicho.load(Ordering::Relaxed) {
                        pokaz_zwiniete(&okno2);
                    } else {
                        let _ = okno2.show();
                    }
                }
            });

            let uchwyt = okno.hwnd().map(|h| h.0 as isize).unwrap_or(0);
            let app2 = app.handle().clone();
            std::thread::spawn(move || {
                let mut poprzednio = None;
                loop {
                    let widac = widocznosc::widoczne(uchwyt);
                    if poprzednio != Some(widac) {
                        poprzednio = Some(widac);
                        let _ = app2.emit("widocznosc", widac);
                    }
                    std::thread::sleep(Duration::from_millis(1000));
                }
            });
            Ok(())
        })
        .on_window_event(|okno, z| {
            if let WindowEvent::Resized(_) = z {
                dopasuj_widzet(okno.app_handle());
            }
            if let WindowEvent::CloseRequested { api, .. } = z {
                if !przy_zamykaniu(okno.app_handle()) {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            silnik_polacz, silnik_uruchom, silnik_wyslij, api_stan, api_ustaw, dyski, miejsca, folder, szukaj, przerwij_szukanie, informacje,
            wolna_nazwa, pokaz_w_folderze, otworz, wybierz, przeciagnij, pobierz_akcje, pokaz_okno, ile_zadan, zamknij, sciezka_programu, dziennik_wpis, dziennik_otworz,
            widzet_ustaw, widzet_stan, przywolaj_okno
        ])
        .run(kontekst);
    if let Err(e) = wynik {
        komunikat_startu(&e.to_string());
    }
}
