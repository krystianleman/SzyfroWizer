//! Uruchamia `szw.exe serwer` i przenosi wiersze JSON w obie strony.
//! Okno nie wie nic o treści poleceń, poza tym że odpowiedź musi być poprawnym JSON.
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const BEZ_KONSOLI: u32 = 0x0800_0000; // CREATE_NO_WINDOW
const OGON_BLEDU: usize = 3000;

/// Zadanie uruchomione przez Harmonogram Windows. Zwraca kod wyjścia silnika, żeby Windows widział niepowodzenie.
pub fn z_harmonogramu(id: &str) -> i32 {
    let exe = std::env::current_exe().unwrap_or_default().with_file_name("szw.exe");
    let w = Command::new(exe).args(["harmonogram-uruchom", id]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(BEZ_KONSOLI).status();
    w.ok().and_then(|s| s.code()).unwrap_or(3)
}

pub enum Zdarzenie {
    /// Jeden wiersz JSON od silnika.
    Wiersz(String),
    /// Silnik zakończył pracę (sam, z błędem albo po awarii).
    Koniec { kod: Option<i32>, szczegoly: String },
}

pub type Odbiorca = Arc<dyn Fn(Zdarzenie) + Send + Sync>;

struct Polaczenie {
    nr: u64,
    nadawca: Sender<String>,
    /// Zamyka się, gdy wątek piszący oddał wszystko silnikowi.
    dopisane: Receiver<()>,
}

pub struct Silnik {
    exe: PathBuf,
    odbiorca: Odbiorca,
    stan: Arc<Mutex<(u64, Option<Polaczenie>)>>,
}

fn zamek<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Silnik {
    pub fn nowy(exe: PathBuf, odbiorca: Odbiorca) -> Self {
        Silnik { exe, odbiorca, stan: Arc::new(Mutex::new((0, None))) }
    }

    pub fn dziala(&self) -> bool {
        zamek(&self.stan).1.is_some()
    }

    /// Uruchamia silnik; gdy już działa, nic nie robi.
    pub fn uruchom(&self) -> Result<(), String> {
        let mut stan = zamek(&self.stan);
        if stan.1.is_some() {
            return Ok(());
        }
        if !self.exe.is_file() {
            return Err(format!("Brak pliku silnika: {}. Zainstaluj program ponownie.", self.exe.display()));
        }
        let mut proces = Command::new(&self.exe)
            .arg("serwer")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(BEZ_KONSOLI)
            .spawn()
            .map_err(|e| format!("Nie udało się uruchomić silnika: {e}"))?;
        let (Some(mut we), Some(wy), Some(mut bl)) = (proces.stdin.take(), proces.stdout.take(), proces.stderr.take()) else {
            let _ = proces.kill();
            return Err("Nie udało się połączyć z silnikiem.".into());
        };
        stan.0 += 1;
        let nr = stan.0;

        // pisanie w osobnym wątku: zajęty silnik nie zatrzyma okna
        let (nadawca, odbior) = channel::<String>();
        let (koniec_pisania, dopisane) = channel::<()>();
        thread::spawn(move || {
            for mut wiersz in odbior {
                wiersz.push('\n');
                if we.write_all(wiersz.as_bytes()).and_then(|_| we.flush()).is_err() {
                    break;
                }
            }
            drop(koniec_pisania);
        });

        let ogon = Arc::new(Mutex::new(Vec::<u8>::new()));
        let ogon2 = ogon.clone();
        let czytanie_bledow = thread::spawn(move || {
            let mut b = [0u8; 1024];
            while let Ok(n) = bl.read(&mut b) {
                if n == 0 {
                    break;
                }
                let mut o = zamek(&ogon2);
                o.extend_from_slice(&b[..n]);
                let za_duzo = o.len().saturating_sub(OGON_BLEDU);
                o.drain(..za_duzo);
            }
        });

        let odbiorca = self.odbiorca.clone();
        let wspolny = self.stan.clone();
        thread::spawn(move || {
            let mut wy = BufReader::with_capacity(1 << 16, wy);
            let mut bufor = Vec::new();
            loop {
                bufor.clear();
                match wy.read_until(b'\n', &mut bufor) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let wiersz = String::from_utf8_lossy(&bufor).trim().to_string();
                // wiersz spoza protokołu nie może wywrócić interfejsu
                if serde_json::from_str::<serde::de::IgnoredAny>(&wiersz).is_ok() {
                    odbiorca(Zdarzenie::Wiersz(wiersz));
                }
            }
            // wyjście zamknięte: proces ma 3 s na zakończenie, potem jest zamykany
            let od = Instant::now();
            let kod = loop {
                match proces.try_wait() {
                    Ok(Some(s)) => break s.code(),
                    Ok(None) if od.elapsed() < Duration::from_secs(3) => thread::sleep(Duration::from_millis(30)),
                    _ => {
                        let _ = proces.kill();
                        break proces.wait().ok().and_then(|s| s.code());
                    }
                }
            };
            let _ = czytanie_bledow.join();
            let szczegoly = String::from_utf8_lossy(&zamek(&ogon)).trim().to_string();
            {
                let mut s = zamek(&wspolny);
                if s.1.as_ref().is_some_and(|p| p.nr == nr) {
                    s.1 = None;
                }
            }
            odbiorca(Zdarzenie::Koniec { kod, szczegoly });
        });
        stan.1 = Some(Polaczenie { nr, nadawca, dopisane });
        Ok(())
    }

    /// Kolejkuje jeden wiersz. Znak nowego wiersza w środku rozbiłby protokół.
    pub fn wyslij(&self, wiersz: String) -> Result<(), String> {
        if wiersz.contains(['\n', '\r']) {
            return Err("Polecenie musi być jednym wierszem.".into());
        }
        match &zamek(&self.stan).1 {
            Some(p) => p.nadawca.send(wiersz).map_err(|_| "Silnik nie odpowiada.".to_string()),
            None => Err("Silnik nie działa.".into()),
        }
    }

    /// Zamyka wejście silnika po dopisaniu kolejki (najwyżej 2 s). Rozpoczęte zadania silnik kończy sam.
    pub fn domknij(&self) {
        if let Some(p) = zamek(&self.stan).1.take() {
            drop(p.nadawca);
            let _ = p.dopisane.recv_timeout(Duration::from_secs(2));
        }
    }
}
