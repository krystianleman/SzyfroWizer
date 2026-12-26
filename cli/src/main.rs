//! szw.exe: SzyfroWizer w wierszu poleceń i silnik okna (`szw serwer`).
mod czas;
mod hasla;
mod kolejka;
mod komputer;
mod mcp;
mod polecenia;
mod przekaz;
mod przerwa;
mod serwer;
mod system;
mod trwale;
mod wewnatrz;

use polecenia::{wykonaj, Pamiec, Polecenie};
use rdzen::Praca;
use serde_json::{json, Map, Value};
use std::process::ExitCode;
use std::sync::atomic::Ordering::Relaxed;

pub const WERSJA: &str = "1.08";
const POMOC: &str = "SzyfroWizer 1.08

szw spakuj ARCHIWUM PLIK...        --poziom 0-12 (6)  --naprawa 0-100 (3)  --format szw|zip|7z|tar|tar.gz|tar.xz|tar.zst
                                   --szyfr NAZWA  --haslo H  --plik-klucz P  --klucz P (.szwklucz lub .szwpub, można powtarzać)
                                   --bez-hasla komputer (otwiera się samo na tym komputerze) | otwarte (otworzy każdy, bez ochrony)
                                   --kdf argon2id|scrypt|pbkdf2  --sila 0-2  --nazwy-jawne  --czesci-mb N  --slownik-mb N  --watki N
                                   --bez-duplikatow  --bez-wnetrza  --bez-filtrow  --bez-testu
                                   --turbo (ekstremalnie szybko: poziom 1 bez powtórek, wnętrza plików i danych naprawczych; szybciej jest jeszcze z --bez-testu)
                                   --tmp-folder F (plik tymczasowy na innym, szybkim dysku; gotowe archiwum jest kopiowane na miejsce)
                                   --do-kosza (po udanym teście odczytu pliki źródłowe trafiają do Kosza)
szw rozpakuj ARCHIWUM FOLDER [NAZWA...]   --kolizja nazwa|nadpisz|pomin  --do-kosza
                                   --wewnetrzne (gdy w środku jest tylko inne archiwum, ewentualnie z plikiem .txt, rozpakuj od razu także je)
szw lista ARCHIWUM                 szw info ARCHIWUM            szw sprawdz ARCHIWUM
szw napraw ARCHIWUM NOWY_PLIK      szw prognoza PLIK...
szw zaszyfruj ARCHIWUM PLIK...     szw klucz-nowy PLIK.szwklucz  --haslo-klucza H
szw zmien-haslo ARCHIWUM --nowe-haslo H        szw zamek-dodaj ARCHIWUM --nowe-haslo H | --nowy-klucz P
szw zamek-usun ARCHIWUM NR         szw serwer

Klucz tego komputera (szyfrowanie bez hasła):
szw klucz-komputera                szw klucz-komputera-kopia PLIK.szwklucz  --haslo-klucza H
szw klucz-komputera-wczytaj PLIK.szwklucz  --haslo-klucza H     (wczytany klucz tylko otwiera archiwa)
szw klucz-komputera-uzywaj ODCISK  (od teraz ten klucz zamyka też nowe archiwa)
szw klucz-komputera-nowy           (nowy własny klucz dla nowych archiwów; dotychczasowe zostają i nadal otwierają)

Hasła domyślne (próbowane same przy otwieraniu, gdy nie podasz hasła ani klucza; odczyta je tylko to konto Windows):
szw hasla-lista                    szw hasla-dodaj [NAZWA] --haslo H        szw hasla-usun NR

Windows:
szw skojarz OKNO_EXE [ROZSZERZENIE...]     szw menu-wlacz OKNO_EXE     szw menu-wylacz OKNO_EXE     szw odinstaluj OKNO_EXE

Automatyczna archiwizacja (zadania w Harmonogramie Windows):
szw harmonogram-dodaj NAZWA FOLDER_DOCELOWY PLIK...   --kiedy codziennie|co_tydzien|co_miesiac  --godzina GG:MM
                                   --dzien N (1-7 = pn-nd albo 1-31)  --zostaw N (0 = nadpisuj)  --plik NAZWA.szw  + opcje jak w „spakuj”
szw harmonogram-lista              szw harmonogram-uruchom ID
szw harmonogram-usun ID            szw harmonogram-wlacz ID     szw harmonogram-wylacz ID

Dla Claude i innych LLM (te same narzędzia w konsoli i w oknie programu):
szw mcp                            serwer Model Context Protocol (stdin/stdout)
szw api                            opis narzędzi w JSON Schema
szw api NARZĘDZIE -                jedno wywołanie, argumenty jako JSON na wejściu (albo @plik.json)

Dostęp do zaszyfrowanych: --haslo H (albo --haslo - : z klawiatury/potoku), --plik-klucz P, --klucz P.szwklucz, --haslo-klucza H
Szyfry: xchacha20 chacha20 aes-gcm aes-gcm-siv aes-ctr aegis ascon serpent twofish camellia aria (z -128/-192/-256),
        kaskady: a+b+c, kaskada2, kaskada3
--json: wynik i postęp jako wiersze JSON";

fn zbuduj(arg: &[String]) -> Result<(Polecenie, bool), String> {
    let mut m = Map::new();
    let (mut poz, mut klucze, mut js, mut pliki_tylko) = (vec![], vec![], false, false);
    let mut i = 1;
    while i < arg.len() {
        let a = &arg[i];
        i += 1;
        if pliki_tylko || !a.starts_with("--") {
            poz.push(a.clone());
            continue;
        }
        let nazwa = a[2..].replace('-', "_");
        match nazwa.as_str() {
            "" => pliki_tylko = true,
            "json" => js = true,
            "nazwy_jawne" => drop(m.insert("ukryj_nazwy".into(), false.into())),
            "bez_duplikatow" => drop(m.insert("duplikaty".into(), false.into())),
            "bez_wnetrza" => drop(m.insert("wnetrze".into(), false.into())),
            "bez_filtrow" => drop(m.insert("filtry".into(), false.into())),
            "bez_testu" => drop(m.insert("test_po".into(), false.into())),
            // reszta (test, dane naprawcze) też kosztuje czas, a w wierszu poleceń ma własne opcje
            "turbo" => {
                m.insert("turbo".into(), true.into());
                m.entry("naprawa").or_insert(0.into());
                m.insert("poziom".into(), 1.into());
            }
            "wewnetrzne" => drop(m.insert(nazwa, true.into())),
            "do_kosza" => drop(m.insert("po_sukcesie".into(), "kosz".into())),
            _ => {
                let w = arg.get(i).ok_or(format!("brak wartości dla {a}"))?.clone();
                i += 1;
                match nazwa.as_str() {
                    "poziom" | "naprawa" | "sila" | "watki" | "slownik_mb" | "czesci_mb" | "dzien" | "zostaw" => {
                        let n: u64 = w.parse().map_err(|_| format!("{a}: „{w}” to nie liczba"))?;
                        let max = match nazwa.as_str() { "poziom" => 12, "naprawa" => 100, "sila" => 2, "watki" => 64, "dzien" => 31, "zostaw" => 365, _ => 1 << 30 };
                        if n > max {
                            return Err(format!("{a}: najwięcej {max}"));
                        }
                        m.insert(nazwa, n.into());
                    }
                    "klucz" => klucze.push(w),
                    "haslo" if w == "-" => {
                        eprint!("Hasło: ");
                        let mut s = String::new();
                        std::io::stdin().read_line(&mut s).map_err(|e| e.to_string())?;
                        m.insert(nazwa, s.trim_end_matches(['\r', '\n']).into());
                    }
                    "tmp_folder" | "haslo" | "plik_klucz" | "haslo_klucza" | "bez_hasla" | "nowe_haslo" | "nowy_klucz" | "szyfr" | "kdf" | "format" | "kolizja" | "kiedy" | "godzina" | "plik" => drop(m.insert(nazwa, w.into())),
                    _ => return Err(format!("nieznana opcja {a}")),
                }
            }
        }
    }
    let cmd = arg[0].replace('-', "_");
    let mut poz = poz.into_iter();
    let mut wez = |co: &str| poz.next().ok_or(format!("podaj {co}"));
    match cmd.as_str() {
        "spakuj" | "zaszyfruj" => {
            m.insert("cel".into(), wez("nazwę archiwum")?.into());
            m.insert("wejscie".into(), poz.collect::<Vec<_>>().into());
            m.insert("klucze".into(), klucze.into());
        }
        "harmonogram_dodaj" => {
            let (nazwa, cel) = (wez("nazwę zadania")?, wez("folder docelowy")?);
            let pelna = |p: String| std::path::absolute(&p).map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string());
            let wejscie = poz.map(pelna).collect::<Result<Vec<_>, _>>()?;
            let mut w = Map::new();
            if m.contains_key("po_sukcesie") {
                return Err("--do-kosza nie działa w automatycznej archiwizacji".into());
            }
            let dzien = m.remove("dzien").unwrap_or(1.into());
            w.insert("kiedy".into(), json!({"co": m.remove("kiedy").unwrap_or("codziennie".into()), "godzina": m.remove("godzina").unwrap_or("18:00".into()), "dzien_tygodnia": dzien, "dzien_miesiaca": dzien}));
            w.insert("zostaw".into(), m.remove("zostaw").unwrap_or(0.into()));
            let format = m.get("format").and_then(Value::as_str).unwrap_or("szw").to_string();
            w.insert("plik".into(), m.remove("plik").unwrap_or(format!("{nazwa}.{format}").into()));
            w.insert("nazwa".into(), nazwa.into());
            w.insert("cel".into(), pelna(cel)?.into());
            w.insert("wejscie".into(), wejscie.into());
            let hasla: Vec<_> = ["haslo", "haslo_klucza"].iter().filter_map(|k| m.remove(*k).map(|v| (k.to_string(), v))).collect();
            // Windows uruchamia zadanie z innego folderu, więc ścieżki muszą być pełne
            m.insert("klucze".into(), klucze.into_iter().map(pelna).collect::<Result<Vec<_>, _>>()?.into());
            if let Some(Value::String(p)) = m.remove("plik_klucz") {
                m.insert("plik_klucz".into(), pelna(p)?.into());
            }
            w.insert("ustawienia".into(), Value::Object(std::mem::take(&mut m)));
            m.extend(hasla);
            m.insert("wpis".into(), w.into());
        }
        "harmonogram_lista" => {}
        "harmonogram_uruchom" | "harmonogram_usun" | "harmonogram_wlacz" | "harmonogram_wylacz" => {
            m.insert("hid".into(), wez("identyfikator zadania")?.into());
            m.insert("wlacz".into(), (cmd == "harmonogram_wlacz").into());
        }
        "prognoza" => drop(m.insert("wejscie".into(), poz.collect::<Vec<_>>().into())),
        "klucz_komputera" | "klucz_komputera_nowy" | "hasla_lista" => {}
        "hasla_dodaj" => drop(m.insert("nazwa".into(), poz.next().unwrap_or_default().into())),
        "hasla_usun" => drop(m.insert("hid".into(), wez("numer hasła")?.into())),
        "klucz_komputera_kopia" | "klucz_komputera_wczytaj" => drop(m.insert("prywatny".into(), wez("nazwę pliku klucza")?.into())),
        "klucz_komputera_uzywaj" => drop(m.insert("odcisk".into(), wez("odcisk klucza")?.into())),
        "skojarz" | "menu_wlacz" | "menu_wylacz" | "odinstaluj" => {
            m.insert("okno_exe".into(), wez("ścieżkę SzyfroWizer.exe")?.into());
            m.insert("wlacz".into(), (cmd != "menu_wylacz").into());
            m.insert("rozszerzenia".into(), poz.collect::<Vec<_>>().into());
        }
        "klucz_nowy" => drop(m.insert("prywatny".into(), wez("nazwę pliku klucza")?.into())),
        "rozpakuj" | "odszyfruj" | "napraw" | "lista" | "info" | "sprawdz" | "zmien_haslo" | "zamek_dodaj" | "zamek_usun" => {
            m.insert("archiwum".into(), wez("archiwum")?.into());
            if matches!(cmd.as_str(), "rozpakuj" | "odszyfruj" | "napraw") {
                m.insert("cel".into(), wez("miejsce docelowe")?.into());
                let w: Vec<String> = poz.collect();
                if !w.is_empty() {
                    m.insert("wybrane".into(), w.into());
                }
            } else if cmd == "zamek_usun" {
                m.insert("nr".into(), wez("numer zamka")?.parse::<u64>().map_err(|_| "zły numer zamka")?.into());
            }
            if let Some(k) = klucze.pop() {
                m.insert("klucz".into(), k.into());
            }
        }
        _ => return Err(format!("nieznane polecenie „{}”\n\n{POMOC}", arg[0])),
    }
    let cmd = match cmd.as_str() { "harmonogram_dodaj" => "harmonogram_zapisz", "harmonogram_wylacz" => "harmonogram_wlacz", "menu_wlacz" | "menu_wylacz" => "menu", x => x };
    m.insert("cmd".into(), cmd.into());
    m.insert("id".into(), "cli".into());
    serde_json::from_value(Value::Object(m)).map(|p| (p, js)).map_err(|e| e.to_string())
}

fn mb(n: &Value) -> String {
    format!("{:.2} MB", n.as_f64().unwrap_or(0.0) / 1e6)
}

fn pokaz(cmd: &str, w: &Value) {
    match cmd {
        "lista" => {
            for p in w["wpisy"].as_array().into_iter().flatten() {
                println!("{:>14}  {}{}", if p["f"] == true { "<folder>".into() } else { p["r"].to_string() }, p["n"].as_str().unwrap_or(""), if p["z"] == true { " *" } else { "" });
            }
        }
        "prognoza" => {
            println!("{} plików, {}", w["plikow"], mb(&w["bajty"]));
            println!("poziom   rozmiar                  pakowanie         rozpakowanie       RAM");
            for p in w["poziomy"].as_array().into_iter().flatten() {
                let s = |a: &str, b: &str| format!("{:.1}–{:.1} s", p[a].as_f64().unwrap_or(0.0), p[b].as_f64().unwrap_or(0.0));
                println!("{:>4}     {:<24} {:<17} {:<18} {}", p["poziom"], format!("{}–{}", mb(&p["rozmiar_min"]), mb(&p["rozmiar_max"])), s("czas_min", "czas_max"), s("odczyt_min", "odczyt_max"), mb(&p["ram"]));
            }
        }
        "spakuj" | "zaszyfruj" => {
            let (a, b) = (w["przed"].as_f64().unwrap_or(0.0), w["po"].as_f64().unwrap_or(0.0));
            println!("{} plików, {} → {} ({:.1}%), {:.1} s, test odczytu: {}", w["plikow"], mb(&w["przed"]), mb(&w["po"]), if a > 0.0 { b * 100.0 / a } else { 100.0 }, w["sekundy"].as_f64().unwrap_or(0.0), w["test"].as_str().unwrap_or(""));
            if w["zrodla_usuniete"] == true {
                println!("pliki źródłowe przeniesione do Kosza");
            }
        }
        "harmonogram_lista" => {
            for x in w["wpisy"].as_array().into_iter().flatten() {
                let o = &x["historia"].as_array().and_then(|h| h.last()).cloned().unwrap_or_default();
                println!("{}  {}  następny: {}  ostatni wynik: {}", x["id"].as_str().unwrap_or(""), x["nazwa"].as_str().unwrap_or(""), x["nastepny"].as_str().unwrap_or("wyłączone"), o["stan"].as_str().unwrap_or("jeszcze nie działało"));
            }
        }
        "hasla_lista" | "hasla_dodaj" | "hasla_usun" => {
            for h in w["hasla"].as_array().into_iter().flatten() {
                println!("{:>4}  {}", h["id"].as_str().unwrap_or(""), h["nazwa"].as_str().unwrap_or(""));
            }
        }
        "rozpakuj" | "odszyfruj" => println!("{} plików, {}, {:.1} s", w["plikow"], mb(&w["bajtow"]), w["sekundy"].as_f64().unwrap_or(0.0)),
        _ => println!("{}", serde_json::to_string_pretty(w).unwrap_or_default()),
    }
    for p in w["pominiete"].as_array().into_iter().flatten() {
        eprintln!("pominięto: {}", p.as_str().unwrap_or(""));
    }
    for a in w["wewnetrzne"].as_array().into_iter().flatten() {
        println!("rozpakowano też archiwum z wnętrza: {}", a.as_str().unwrap_or(""));
    }
    if let Some(n) = w["haslo_domyslne"].as_str() {
        eprintln!("otwarte hasłem domyślnym „{n}”");
    }
    if let Some(u) = w["uwaga"].as_str() {
        eprintln!("uwaga: {u}");
    }
}

/// Biblioteki rozbioru plików zgłaszają awarią dane, których nie umieją odtworzyć. Silnik to łapie i pakuje
/// taki fragment bez rozbioru, więc komunikat o awarii tylko straszyłby użytkownika.
fn zwykla_awaria(miejsce: &str) -> bool {
    ["preflate-rs-", "lepton_jpeg-", "cabac-"].iter().any(|b| miejsce.contains(b))
}

fn main() -> ExitCode {
    let arg: Vec<String> = std::env::args().skip(1).collect();
    dziennik::start(if arg.first().is_some_and(|a| a == "serwer") { "silnik" } else if arg.first().is_some_and(|a| a == "mcp" || a == "api") { "api" } else { "szw" }, WERSJA, zwykla_awaria);
    match arg.first().map(String::as_str) {
        None | Some("--help" | "-h" | "pomoc") => {
            println!("{POMOC}");
            return ExitCode::SUCCESS;
        }
        Some("serwer") => {
            serwer::uruchom();
            return ExitCode::SUCCESS;
        }
        Some("mcp") => {
            przekaz::oznacz_mcp();
            mcp::uruchom();
            return ExitCode::SUCCESS;
        }
        // woła instalator; w pomocy go nie ma
        Some("przekaz") => return ExitCode::from(przekaz::polecenie(&arg[1..])),
        Some("api") => return if mcp::jedno(&arg[1..]) { ExitCode::SUCCESS } else { ExitCode::FAILURE },
        _ => {}
    }
    let (p, js) = match zbuduj(&arg) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let ram = std::env::var("SZW_RAM_MB").ok().and_then(|v| v.parse::<u64>().ok()).map(|m| m << 20);
    let pr = Praca::nowa(regulator::Regulator::start(ram));
    let p2 = pr.clone();
    // blokada trwa przez cały wypis: po wyniku nie pojawi się już żaden wiersz postępu
    let koniec = std::sync::Arc::new(std::sync::Mutex::new(false));
    let k2 = koniec.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(if js { 250 } else { 500 }));
        let (z, w, (e, plik)) = (p2.postep.zrobione.load(Relaxed), p2.postep.wszystko.load(Relaxed), p2.postep.opis());
        let stop = k2.lock().unwrap();
        if *stop {
            return;
        }
        if js {
            println!("{}", json!({"typ": "postep", "id": "cli", "etap": e, "zrobione": z, "wszystko": w, "plik": plik, "wynik_dotad": p2.postep.wynik.load(Relaxed)}));
        } else if w > 0 {
            eprint!("\r{e}: {:>3}%   ", (z * 100 / w).min(100));
        }
    });
    // planowane wyłączenie komputera w innym silniku ma poczekać na tę archiwizację
    let pracuje = (p.cmd == "harmonogram_uruchom").then(trwale::pracuje);
    let w = wykonaj(&p, &pr, &Pamiec::wczytaj());
    drop(pracuje);
    *koniec.lock().unwrap() = true;
    serwer::zapisz_wynik(&p, &pr, &w);
    if js {
        let ok = w.is_ok();
        println!("{}", serwer::wynik_json("cli", w));
        return if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    eprint!("\r                                        \r");
    match w {
        Ok(v) => {
            pokaz(&p.cmd, &v);
            let zle = p.cmd == "sprawdz" && v["stan"] != "dobre";
            if zle { ExitCode::FAILURE } else { ExitCode::SUCCESS }
        }
        Err(e) => {
            eprintln!("Błąd: {}", e.trim_start_matches("HASLO:").trim());
            ExitCode::FAILURE
        }
    }
}
