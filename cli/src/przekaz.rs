//! Przekazanie zadań nowej wersji. Woła to instalator ze świeżo wypakowanego `szw.exe`, więc działa też przy aktualizacji
//! wersji, które tego polecenia nie znają: stary silnik rozumie zamykanie przez instalator (`ENDSESSION_CLOSEAPP`).
//!
//! `szw przekaz lista PROGRAM WYNIK`: 0 = nic nie trwa, 10 = są zadania (opis w pliku WYNIK), 20 = trwa praca, której nie da się przenieść.
//! `szw przekaz zapisz PROGRAM WYNIK`: 0 = postęp na dysku i program zamknięty, 1 = nie udało się (powód w pliku WYNIK), wszystko pracuje dalej.
use crate::przerwa::w;
use crate::trwale::{self, Trwale};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const NA_ZAPIS: Duration = Duration::from_secs(600);

fn nazwa_mcp(pid: u32) -> Vec<u16> {
    w(&format!("Local\\SzyfroWizerMcp-{pid}"))
}
/// `szw mcp` bez zadań można zamknąć; zwykłej pracy w konsoli nie. Znacznik żyje do końca procesu.
pub fn oznacz_mcp() {
    // SAFETY: nazwa zakończona zerem; uchwyt celowo zostaje otwarty
    unsafe { CreateEventW(std::ptr::null(), 1, 0, nazwa_mcp(std::process::id()).as_ptr()) };
}

struct Uchwyt(HANDLE);
impl Drop for Uchwyt {
    fn drop(&mut self) {
        // SAFETY: uchwyt z udanego otwarcia, zamykany raz
        unsafe { CloseHandle(self.0) };
    }
}
struct Proces {
    pid: u32,
    okno_programu: bool,
    h: Uchwyt,
}
impl Proces {
    fn skonczyl(&self, ile: Duration) -> bool {
        // SAFETY: ważny uchwyt z prawem SYNCHRONIZE
        unsafe { WaitForSingleObject(self.h.0, ile.as_millis() as u32) == WAIT_OBJECT_0 }
    }
    fn zakoncz(&self) {
        // SAFETY: ważny uchwyt z prawem PROCESS_TERMINATE
        unsafe { TerminateProcess(self.h.0, 0) };
        self.skonczyl(Duration::from_secs(10));
    }
    fn mcp(&self) -> bool {
        // SAFETY: nazwa zakończona zerem
        let h = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, nazwa_mcp(self.pid).as_ptr()) };
        !h.is_null() && { drop(Uchwyt(h)); true }
    }
}

/// Procesy uruchomione z folderu programu. Inne kopie (przenośna, inna wersja) zostają w spokoju.
fn procesy(program: &Path) -> Vec<Proces> {
    let mut wynik = vec![];
    // SAFETY: struktury z ustawionym rozmiarem, bufor o podanej długości
    unsafe {
        let z = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if z as isize == -1 {
            return wynik;
        }
        let z = Uchwyt(z);
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let mut jest = Process32FirstW(z.0, &mut e) != 0;
        while jest {
            let n = String::from_utf16_lossy(&e.szExeFile[..e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)]).to_lowercase();
            if (n == "szw.exe" || n == "szyfrowizer.exe") && e.th32ProcessID != std::process::id() {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, e.th32ProcessID);
                if !h.is_null() {
                    let h = Uchwyt(h);
                    let (mut b, mut ile) = (vec![0u16; 32768], 32768u32);
                    if QueryFullProcessImageNameW(h.0, 0, b.as_mut_ptr(), &mut ile) != 0 {
                        let p = PathBuf::from(String::from_utf16_lossy(&b[..ile as usize]));
                        if p.parent().is_some_and(|f| ten_sam(f, program)) {
                            wynik.push(Proces { pid: e.th32ProcessID, okno_programu: n == "szyfrowizer.exe", h });
                        }
                    }
                }
            }
            jest = Process32NextW(z.0, &mut e) != 0;
        }
    }
    wynik
}
fn ten_sam(a: &Path, b: &Path) -> bool {
    let p = |x: &Path| std::fs::canonicalize(x).unwrap_or_else(|_| x.into()).to_string_lossy().to_lowercase();
    p(a) == p(b)
}

/// Okno, przez które silnik dowiaduje się o zamykaniu Windows.
fn okno_silnika(pid: u32) -> Option<HWND> {
    struct Szukane(u32, HWND);
    unsafe extern "system" fn sprawdz(h: HWND, l: LPARAM) -> i32 {
        let s = &mut *(l as *mut Szukane);
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        let mut b = [0u16; 32];
        let n = GetClassNameW(h, b.as_mut_ptr(), 32);
        if pid == s.0 && String::from_utf16_lossy(&b[..n.max(0) as usize]) == "SzyfroWizerSilnik" {
            s.1 = h;
            return 0;
        }
        1
    }
    let mut s = Szukane(pid, std::ptr::null_mut());
    // SAFETY: wskaźnik na lokalną strukturę żyje przez całe wyliczanie
    unsafe { EnumWindows(Some(sprawdz), &mut s as *mut Szukane as LPARAM) };
    (!s.1.is_null()).then_some(s.1)
}

fn opis(t: &Trwale) -> String {
    let co = match t.p.cmd.as_str() {
        "spakuj" => "pakowanie",
        "rozpakuj" => "rozpakowanie",
        "zaszyfruj" => "szyfrowanie",
        "odszyfruj" => "odszyfrowanie",
        "sprawdz" => "sprawdzanie",
        _ => "naprawa",
    };
    let dalej = if t.stoi.is_some() {
        "czeka na Twoją decyzję, jak teraz"
    } else if t.pauza {
        "zostanie wstrzymane"
    } else if trwale::od_miejsca(&t.p) {
        "ruszy od miejsca, w którym stanie"
    } else {
        "zacznie od początku"
    };
    format!("{} ({co}): {dalej}", crate::serwer::nazwa_zadania(&t.p))
}

/// Praca z tego folderu, której następna wersja nie podejmie: harmonogram i polecenia z konsoli.
fn nieprzenosne(p: &[Proces]) -> usize {
    p.iter().filter(|x| !x.okno_programu && okno_silnika(x.pid).is_none() && !x.mcp() && !x.skonczyl(Duration::ZERO)).count()
}

fn lista(program: &Path) -> (u8, Vec<String>) {
    let p = procesy(program);
    if nieprzenosne(&p) > 0 {
        return (20, vec!["Trwa archiwizacja z harmonogramu albo polecenie z wiersza poleceń. Nie da się ich przenieść do nowej wersji. Poczekaj, aż się skończą.".into()]);
    }
    let z = if p.iter().any(|x| okno_silnika(x.pid).is_some()) { trwale::na_dysku(true) } else { vec![] };
    (if z.is_empty() { 0 } else { 10 }, z.iter().map(opis).collect())
}

fn zapisz(program: &Path) -> Result<Vec<String>, String> {
    let termin = Instant::now() + NA_ZAPIS;
    if let (20, o) = lista(program) {
        return Err(o.concat());
    }
    // okno mogło w ostatniej chwili uruchomić silnik od nowa, stąd powtórki
    for _ in 0..5 {
        let p = procesy(program);
        if p.is_empty() {
            break;
        }
        // najpierw silniki: po zniknięciu okna silnik wznowiłby zadania wstrzymane przez użytkownika
        let silniki: Vec<_> = p.iter().filter_map(|x| Some((x, okno_silnika(x.pid)?))).collect();
        for (_, h) in &silniki {
            // SAFETY: wiadomości bez wskaźników; druga nie czeka na odpowiedź
            unsafe {
                SendMessageTimeoutW(*h, WM_QUERYENDSESSION, 0, ENDSESSION_CLOSEAPP as LPARAM, SMTO_ABORTIFHUNG, 15000, std::ptr::null_mut());
                SendNotifyMessageW(*h, WM_ENDSESSION, 1, ENDSESSION_CLOSEAPP as LPARAM);
            }
        }
        if !silniki.iter().all(|(x, _)| x.skonczyl(termin.saturating_duration_since(Instant::now()))) {
            for (_, h) in &silniki {
                // SAFETY: jak wyżej; odwołane zamykanie wznawia zadania
                unsafe { SendNotifyMessageW(*h, WM_ENDSESSION, 0, ENDSESSION_CLOSEAPP as LPARAM) };
            }
            return Err("SzyfroWizer nie zdążył zapisać postępu zadań w 10 minut. Wstrzymaj zadania w programie i spróbuj ponownie.".into());
        }
        p.iter().filter(|x| !x.skonczyl(Duration::ZERO) && (x.okno_programu || x.mcp())).for_each(Proces::zakoncz);
    }
    let zostaly = procesy(program).len();
    if zostaly > 0 {
        return Err(format!("Nie udało się zamknąć SzyfroWizera (procesów: {zostaly}). Zamknij go i spróbuj ponownie."));
    }
    if let Some(p) = trwale::nieczytelne() {
        return Err(format!("Zapisanej listy zadań nie da się odczytać: {}", p.display()));
    }
    Ok(trwale::na_dysku(false).iter().map(opis).collect())
}

pub fn polecenie(a: &[String]) -> u8 {
    let [co, program, wynik] = a else { return 2 };
    let program = Path::new(program);
    let (kod, wiersze) = match co.as_str() {
        "lista" => lista(program),
        "zapisz" => match zapisz(program) {
            Ok(z) => {
                dziennik::wpis("INFO", &format!("instalator: postęp zapisany, zadań do podjęcia: {}", z.len()));
                (0, z)
            }
            Err(e) => {
                dziennik::wpis("BŁĄD", &format!("instalator: {e}"));
                (1, vec![e])
            }
        },
        _ => return 2,
    };
    // znacznik UTF-8, bo inaczej instalator zepsuje polskie litery
    match std::fs::write(wynik, format!("\u{feff}{}", wiersze.join("\r\n"))) {
        Ok(()) => kod,
        Err(_) => 2,
    }
}
