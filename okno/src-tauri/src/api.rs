//! Sterowanie otwartym oknem przez Claude i inne programy: `szw mcp` łączy się potokiem i wysyła polecenia jak do silnika.
//! Zadanie dostaje kartę w oknie jak każde inne, a wynik wraca także do zlecającego.
use crate::akcje::Akcja;
use lacze::potok::{Nasluch, Potok};
use lacze::zasady::{self, Zgody};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// Program, który przestał czytać, nie może zapełnić pamięci okna.
const ZALEGA: usize = 2000;
const NAJDLUZSZY: u64 = 16 << 20;

struct Klient {
    nadaj: mpsc::Sender<String>,
    zalega: Arc<AtomicUsize>,
}
impl Klient {
    fn wyslij(&self, w: &str) -> bool {
        self.zalega.fetch_add(1, Relaxed) < ZALEGA && self.nadaj.send(w.to_string()).is_ok()
    }
}
#[derive(Default)]
struct Spis {
    klienci: HashMap<u64, Klient>,
    /// numer polecenia -> kto je wysłał
    czyje: HashMap<String, u64>,
}
/// To, co okno robi z poleceniem: osobno, żeby dało się sprawdzić bez okna.
pub trait Okno: Send + Sync + 'static {
    fn silnik(&self, wiersz: String) -> Result<(), String>;
    /// wiadomość dla interfejsu, w tej samej kolejce co wiersze silnika
    fn interfejs(&self, v: Value);
    fn pokaz(&self, a: Akcja);
}
#[derive(Default)]
pub struct Api {
    s: Mutex<Spis>,
    nr: AtomicU64,
}

fn zamek<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
#[derive(serde::Deserialize)]
struct Naglowek {
    #[serde(default)]
    typ: String,
    #[serde(default)]
    id: Option<String>,
}

impl Api {
    /// Wiersz z silnika idzie też do tego, kto zlecił zadanie. Bez podłączonych programów nic nie kosztuje.
    pub fn z_silnika(&self, wiersz: &str) {
        let mut s = zamek(&self.s);
        if s.klienci.is_empty() {
            return;
        }
        let Ok(n) = serde_json::from_str::<Naglowek>(wiersz) else { return };
        match n.typ.as_str() {
            "koniec" => {
                let Some(k) = n.id.and_then(|id| s.czyje.remove(&id)) else { return };
                if s.klienci.get(&k).is_some_and(|x| !x.wyslij(wiersz)) {
                    s.klienci.remove(&k);
                }
            }
            "plan" | "silnik_koniec" => s.klienci.retain(|_, k| k.wyslij(wiersz)),
            _ => {}
        }
    }

    /// Wątek na cały czas działania okna.
    pub fn sluchaj(self: Arc<Self>, okno: Arc<dyn Okno>) {
        std::thread::spawn(move || {
            let mut n = match Nasluch::nowy() {
                Ok(n) => n,
                Err(e) => return dziennik::wpis("BŁĄD", &format!("API okna nie działa: {e}")),
            };
            let mut zle = 0;
            loop {
                match n.nastepny() {
                    Ok(p) => {
                        zle = 0;
                        let (a, o) = (self.clone(), okno.clone());
                        std::thread::spawn(move || a.obsluz(Arc::new(p), &*o));
                    }
                    Err(e) => {
                        zle += 1;
                        // poprzednie okno mogło jeszcze nie zwolnić nazwy
                        if zle > 30 {
                            return dziennik::wpis("BŁĄD", &format!("API okna nie działa: {e}"));
                        }
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
            }
        });
    }

    fn obsluz(&self, p: Arc<Potok>, okno: &dyn Okno) {
        let nr = self.nr.fetch_add(1, Relaxed);
        let (nadaj, odbior) = mpsc::channel::<String>();
        let zalega = Arc::new(AtomicUsize::new(0));
        zamek(&self.s).klienci.insert(nr, Klient { nadaj: nadaj.clone(), zalega: zalega.clone() });
        let zwrot = Klient { nadaj, zalega: zalega.clone() };
        let p2 = p.clone();
        std::thread::spawn(move || {
            for w in odbior {
                zalega.fetch_sub(1, Relaxed);
                if (&*p2).write_all(format!("{w}\n").as_bytes()).is_err() {
                    break;
                }
            }
        });
        let mut c = BufReader::new(&*p);
        loop {
            let mut w = Vec::new();
            match std::io::Read::take(&mut c, NAJDLUZSZY).read_until(b'\n', &mut w) {
                Ok(n) if n > 0 && w.ends_with(b"\n") => {}
                _ => break,
            }
            let Ok(v) = serde_json::from_slice::<Value>(&w) else { continue };
            let id = v["id"].as_str().unwrap_or("").to_string();
            if let Err(e) = self.wykonaj(nr, v, okno) {
                zamek(&self.s).czyje.remove(&id);
                // przez ten sam licznik: inaczej zszedłby poniżej zera i kolejne wyniki przestałyby wracać
                zwrot.wyslij(&json!({"typ": "koniec", "id": id, "ok": false, "blad": e}).to_string());
            }
        }
        // rozłączenie nie rusza zadań: należą już do okna
        let mut s = zamek(&self.s);
        s.klienci.remove(&nr);
        s.czyje.retain(|_, k| *k != nr);
    }

    fn wykonaj(&self, nr: u64, mut v: Value, okno: &dyn Okno) -> Result<(), String> {
        let zgody = Zgody::wczytaj();
        if !zgody.okno {
            return Err("użytkownik wyłączył w ustawieniach sterowanie oknem; użyj gdzie=konsola".into());
        }
        let (cmd, id) = (v["cmd"].as_str().unwrap_or("").to_string(), v["id"].as_str().unwrap_or("").to_string());
        if cmd == "pokaz" {
            let pliki: Vec<String> = v["sciezki"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
            if let Some(brak) = pliki.iter().find(|p| !std::path::Path::new(p).exists()) {
                return Err(format!("nie ma pliku ani folderu „{brak}”"));
            }
            let co = v["co"].as_str().unwrap_or("");
            if pliki.is_empty() || !["otworz", "spakuj", "zaszyfruj", "rozpakuj", "odszyfruj"].contains(&co) {
                return Err("pokaz: brak ścieżek albo nieznane „co”".into());
            }
            okno.pokaz(Akcja { akcja: if co == "otworz" { String::new() } else { co.into() }, pliki });
            if let Some(k) = zamek(&self.s).klienci.get(&nr) {
                k.wyslij(&json!({"typ": "koniec", "id": id, "ok": true, "wynik": {"pokazane": true}}).to_string());
            }
            return Ok(());
        }
        zasady::sprawdz(&v, &zgody)?;
        let steruje = matches!(cmd.as_str(), "pauza" | "wznow" | "anuluj" | "kolejnosc" | "przejmij" | "przerwij_wszystko" | "wznow_wszystko" | "plan" | "plan_anuluj");
        if !steruje {
            if !id.starts_with(lacze::ZNAK) {
                return Err("polecenie bez numeru api-…".into());
            }
            zamek(&self.s).czyje.insert(id.clone(), nr);
        }
        if matches!(cmd.as_str(), "spakuj" | "zaszyfruj" | "rozpakuj" | "odszyfruj" | "sprawdz" | "napraw") {
            let karta = karta(&v, &id);
            // karta przed zadaniem: pierwszy postęp musi mieć dokąd trafić
            okno.interfejs(json!({"typ": "zlecone", "id": id, "karta": karta}));
            v["karta"] = karta;
        } else if matches!(cmd.as_str(), "pauza" | "wznow") {
            okno.interfejs(json!({"typ": "sterowane", "id": id, "cmd": cmd}));
        }
        let w = okno.silnik(v.to_string());
        if let (Err(e), false) = (&w, steruje) {
            okno.interfejs(json!({"typ": "koniec", "id": id, "ok": false, "blad": e}));
        }
        w
    }
}

/// Opis karty bez haseł: taki sam, jaki okno robi dla własnych zadań.
fn karta(v: &Value, id: &str) -> Value {
    let mut cmd = v.clone();
    if let Some(m) = cmd.as_object_mut() {
        ["haslo", "haslo_klucza", "nowe_haslo", "id", "potwierdzam"].iter().for_each(|k| drop(m.remove(*k)));
    }
    let t = |k: &str| v[k].as_str().unwrap_or("");
    let rodzaj = t("cmd");
    let sciezka = if matches!(rodzaj, "spakuj" | "zaszyfruj") { t("cel") } else { t("archiwum") };
    let nazwa = sciezka.rsplit(['\\', '/']).next().unwrap_or(sciezka);
    json!({"nr": id, "api": id, "rodzaj": rodzaj, "nazwa": nazwa, "cmd": cmd, "uklad": if rodzaj == "sprawdz" { json!({"typ": "sprawdz", "archiwum": sciezka}) } else { Value::Null }})
}

#[cfg(test)]
mod testy {
    use super::*;

    #[derive(Default)]
    struct Atrapa {
        silnik: Mutex<Vec<Value>>,
        interfejs: Mutex<Vec<Value>>,
        pokazane: Mutex<Vec<Akcja>>,
    }
    impl Okno for Atrapa {
        fn silnik(&self, w: String) -> Result<(), String> {
            zamek(&self.silnik).push(serde_json::from_str(&w).unwrap());
            Ok(())
        }
        fn interfejs(&self, v: Value) {
            zamek(&self.interfejs).push(v);
        }
        fn pokaz(&self, a: Akcja) {
            zamek(&self.pokazane).push(a);
        }
    }

    #[test]
    fn wynik_wraca_tylko_do_zlecajacego() {
        std::env::set_var("SZW_POTOK", format!("okno{}", std::process::id()));
        std::env::set_var("SZW_DANE", std::env::temp_dir().join(format!("szw_api_{}", std::process::id())));
        let (api, o) = (Arc::new(Api::default()), Arc::new(Atrapa::default()));
        api.clone().sluchaj(o.clone());
        let polacz = || loop {
            match Potok::polacz() {
                Ok(p) => return p,
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        let (a, b) = (polacz(), polacz());
        let pisz = |p: &Potok, v: Value| (&*p).write_all(format!("{v}\n").as_bytes()).unwrap();
        let (mut ca, mut cb) = (BufReader::new(&a), BufReader::new(&b));
        let mut czytaj = |ktory: bool| {
            let mut s = String::new();
            if ktory { ca.read_line(&mut s) } else { cb.read_line(&mut s) }.unwrap();
            serde_json::from_str::<Value>(&s).unwrap()
        };
        pisz(&a, json!({"cmd": "spakuj", "id": "api-1", "cel": "Q:\\x\\a.szw", "wejscie": ["Q:\\x"], "haslo": "tajne-haslo"}));
        pisz(&b, json!({"cmd": "hasla_pokaz", "id": "api-2", "hid": "1"}));
        assert!(czytaj(false)["blad"].as_str().unwrap().contains("nie jest dostępne"));
        pisz(&b, json!({"cmd": "lista", "id": "api-3", "archiwum": "Q:\\a.szw"}));
        while zamek(&o.silnik).len() < 2 {
            std::thread::sleep(Duration::from_millis(5));
        }
        // karta w oknie i jej kopia w silniku nie mają hasła; samo polecenie ma
        let z = zamek(&o.silnik).iter().find(|v| v["cmd"] == "spakuj").unwrap().clone();
        assert_eq!(z["haslo"], "tajne-haslo");
        assert!(!z["karta"].to_string().contains("tajne-haslo"));
        assert!(!format!("{:?}", zamek(&o.interfejs)).contains("tajne-haslo"));
        assert_eq!(zamek(&o.interfejs)[0]["karta"]["nazwa"], "a.szw");
        api.z_silnika(r#"{"typ":"postep","id":"api-1"}"#);
        api.z_silnika(r#"{"typ":"koniec","id":"api-3","ok":true,"wynik":{"n":3}}"#);
        api.z_silnika(r#"{"typ":"koniec","id":"api-1","ok":true,"wynik":{"n":1}}"#);
        assert_eq!(czytaj(true)["wynik"]["n"], 1);
        assert_eq!(czytaj(false)["wynik"]["n"], 3);
        let tu = std::env::temp_dir();
        pisz(&a, json!({"cmd": "pokaz", "id": "api-4", "co": "otworz", "sciezki": [tu]}));
        assert_eq!(czytaj(true)["wynik"]["pokazane"], true);
        assert_eq!(zamek(&o.pokazane).len(), 1);
        drop((ca, cb));
        drop((a, b));
        while !zamek(&api.s).klienci.is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
