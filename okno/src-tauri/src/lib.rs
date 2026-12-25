//! SzyfroWizer – okno programu. Cała praca na archiwach dzieje się w `szw.exe serwer`;
//! tutaj jest tylko łącznik: silnik <-> interfejs, foldery, okna wyboru, wywołania z Eksploratora.
pub mod akcje;
pub mod pliki;
pub mod silnik;
pub mod widocznosc;

use akcje::Akcja;
use pliki::Wynik;
use serde::{Deserialize, Serialize};
use silnik::{Silnik, Zdarzenie};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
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
}

fn zamek<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- silnik ----------

/// Interfejs podaje kanał, którym dostaje wiersze silnika. Uruchamia silnik, jeśli stoi.
#[tauri::command]
fn silnik_polacz(p: State<Program>, kanal: Channel<InvokeResponseBody>) -> Wynik<bool> {
    let dzialal = p.silnik.dziala();
    *zamek(&p.kanal) = Some(kanal);
    p.silnik.uruchom()?;
    Ok(dzialal)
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
fn pokaz_okno(okno: WebviewWindow) {
    let _ = okno.show();
    let _ = okno.set_focus();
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
    let folder_programu = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let kanal: Kanal = Arc::default();
    let kanal2 = kanal.clone();
    let silnik = Silnik::nowy(
        folder_programu.join("szw.exe"),
        Arc::new(move |z| {
            let tekst = match z {
                Zdarzenie::Wiersz(w) => w,
                Zdarzenie::Koniec { kod, szczegoly } => serde_json::json!({"typ": "silnik_koniec", "kod": kod, "szczegoly": szczegoly}).to_string(),
            };
            let k = zamek(&kanal2).clone();
            if let Some(k) = k {
                let _ = k.send(InvokeResponseBody::Json(tekst));
            }
        }),
    );

    let wynik = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argumenty, folder| {
            zapisz_akcje(app, argumenty.get(1..).unwrap_or(&[]), Path::new(&folder));
            if let Some(o) = app.get_webview_window(OKNO) {
                let _ = o.unminimize();
                let _ = o.show();
                let _ = o.set_focus();
            }
        }))
        .manage(Program {
            silnik,
            kanal,
            akcje: Mutex::default(),
            zadania: AtomicU32::new(0),
            zamykanie: AtomicU64::new(0),
            start: std::time::Instant::now(),
        })
        .setup(move |app| {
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
                if !okno2.is_visible().unwrap_or(true) {
                    let _ = okno2.show();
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
            if let WindowEvent::CloseRequested { api, .. } = z {
                if !przy_zamykaniu(okno.app_handle()) {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            silnik_polacz, silnik_uruchom, silnik_wyslij, dyski, miejsca, folder, szukaj, przerwij_szukanie, informacje,
            wolna_nazwa, pokaz_w_folderze, otworz, wybierz, przeciagnij, pobierz_akcje, pokaz_okno, ile_zadan, zamknij, sciezka_programu
        ])
        .run(tauri::generate_context!());
    if let Err(e) = wynik {
        komunikat_startu(&e.to_string());
    }
}
