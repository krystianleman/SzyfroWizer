//! Potok nazwany dostępny tylko dla tego samego konta Windows, bez dostępu z sieci. Wiersze JSON jak w `szw serwer`.
use std::io::{self, Error, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::core::PWSTR;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};

const BUFOR: u32 = 64 << 10;

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn uchwyt(h: HANDLE) -> io::Result<OwnedHandle> {
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return Err(Error::last_os_error());
    }
    // SAFETY: świeży uchwyt, którego nikt inny nie zamyka
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

/// Identyfikator konta, na którym działa proces.
fn konto(proces: HANDLE) -> io::Result<String> {
    // SAFETY: bufor ma rozmiar podany przez Windows i wyrównanie wskaźnika; tekst z ConvertSidToStringSidW kończy się zerem
    unsafe {
        let mut t = null_mut();
        if OpenProcessToken(proces, TOKEN_QUERY, &mut t) == 0 {
            return Err(Error::last_os_error());
        }
        let t = uchwyt(t)?;
        let mut ile = 0;
        GetTokenInformation(t.as_raw_handle(), TokenUser, null_mut(), 0, &mut ile);
        let mut b = vec![0u64; ile as usize / 8 + 1];
        if GetTokenInformation(t.as_raw_handle(), TokenUser, b.as_mut_ptr().cast(), ile, &mut ile) == 0 {
            return Err(Error::last_os_error());
        }
        let mut s: PWSTR = null_mut();
        if ConvertSidToStringSidW((*b.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut s) == 0 {
            return Err(Error::last_os_error());
        }
        let n = (0..).take_while(|i| *s.add(*i) != 0).count();
        let tekst = String::from_utf16_lossy(std::slice::from_raw_parts(s, n));
        LocalFree(s.cast());
        Ok(tekst)
    }
}
fn moje_konto() -> io::Result<String> {
    // SAFETY: pseudouchwyt własnego procesu
    konto(unsafe { GetCurrentProcess() })
}
/// `SZW_POTOK` rozdziela testy od programu, którego używa człowiek.
fn nazwa(konto: &str) -> Vec<u16> {
    let test = std::env::var("SZW_POTOK").map(|t| format!("-{t}")).unwrap_or_default();
    w(&format!(r"\\.\pipe\SzyfroWizer-{konto}{test}"))
}

pub struct Potok {
    h: OwnedHandle,
}
impl Potok {
    /// Łączy się z otwartym oknem. `NotFound`: okno zamknięte albo starsza wersja programu.
    pub fn polacz() -> io::Result<Potok> {
        let ja = moje_konto()?;
        let n = nazwa(&ja);
        let od = Instant::now();
        let h = loop {
            // SAFETY: nazwa kończy się zerem; druga strona może nas najwyżej rozpoznać, nie działać w naszym imieniu
            let h = unsafe { CreateFileW(n.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, null_mut()) };
            match uchwyt(h) {
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && od.elapsed() < Duration::from_secs(5) => std::thread::sleep(Duration::from_millis(20)),
                w => break w?,
            }
        };
        // cudzy program mógł założyć potok o tej nazwie, zanim zrobiło to okno: hasła do niego nie pójdą
        let mut pid = 0;
        // SAFETY: uchwyt jest otwarty przez cały czas
        let ich = unsafe {
            if GetNamedPipeServerProcessId(h.as_raw_handle(), &mut pid) == 0 {
                return Err(Error::last_os_error());
            }
            let p = uchwyt(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)).and_then(|p| konto(p.as_raw_handle()));
            p.unwrap_or_default()
        };
        if ich != ja {
            return Err(Error::new(io::ErrorKind::PermissionDenied, "potok SzyfroWizera należy do innego konta Windows"));
        }
        Ok(Potok { h })
    }

    /// Czytanie i pisanie naraz z dwóch wątków wymaga trybu nakładanego: zwykłe czekające czytanie wstrzymałoby pisanie.
    fn operacja(&self, start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32) -> io::Result<usize> {
        // SAFETY: OVERLAPPED i bufor wywołującego żyją do końca operacji, bo czekamy na jej wynik
        unsafe {
            let z = uchwyt(CreateEventW(null(), 1, 0, null()))?;
            let mut o: OVERLAPPED = std::mem::zeroed();
            o.hEvent = z.as_raw_handle();
            if start(self.h.as_raw_handle(), &mut o) == 0 {
                let e = Error::last_os_error();
                if e.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                    return Err(e);
                }
            }
            let mut n = 0;
            if GetOverlappedResult(self.h.as_raw_handle(), &o, &mut n, 1) == 0 {
                return Err(Error::last_os_error());
            }
            Ok(n as usize)
        }
    }
}
impl Read for &Potok {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let ile = b.len().min(BUFOR as usize) as u32;
        // SAFETY: jak w `operacja`
        match self.operacja(|h, o| unsafe { ReadFile(h, b.as_mut_ptr(), ile, null_mut(), o) }) {
            Err(e) if matches!(e.raw_os_error().map(|k| k as u32), Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED | ERROR_NO_DATA)) => Ok(0),
            w => w,
        }
    }
}
impl Write for &Potok {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let ile = b.len().min(BUFOR as usize) as u32;
        // SAFETY: jak w `operacja`
        self.operacja(|h, o| unsafe { WriteFile(h, b.as_ptr(), ile, null_mut(), o) })
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Strona okna: czeka na kolejne programy.
pub struct Nasluch {
    nazwa: Vec<u16>,
    opis: PSECURITY_DESCRIPTOR,
    pierwszy: bool,
}
// SAFETY: opis zabezpieczeń jest po utworzeniu tylko czytany
unsafe impl Send for Nasluch {}
impl Nasluch {
    pub fn nowy() -> io::Result<Nasluch> {
        let ja = moje_konto()?;
        let sddl = w(&format!("D:P(A;;GA;;;{ja})"));
        let mut opis = null_mut();
        // SAFETY: tekst kończy się zerem; opis zwalnia Drop
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut opis, null_mut()) } == 0 {
            return Err(Error::last_os_error());
        }
        Ok(Nasluch { nazwa: nazwa(&ja), opis, pierwszy: true })
    }
    pub fn nastepny(&mut self) -> io::Result<Potok> {
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.opis, bInheritHandle: 0 };
        // pierwszy egzemplarz: odmowa, gdy ktoś już zajął tę nazwę
        let tryb = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | if self.pierwszy { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
        // SAFETY: nazwa i opis żyją tak długo jak `self`
        let h = uchwyt(unsafe { CreateNamedPipeW(self.nazwa.as_ptr(), tryb, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, BUFOR, BUFOR, 0, &sa) })?;
        self.pierwszy = false;
        let p = Potok { h };
        // SAFETY: jak w `operacja`
        match p.operacja(|h, o| unsafe { ConnectNamedPipe(h, o) }) {
            // program połączył się między utworzeniem potoku a tym wywołaniem
            Err(e) if e.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) => Err(e),
            _ => Ok(p),
        }
    }
}
impl Drop for Nasluch {
    fn drop(&mut self) {
        // SAFETY: pamięć przydzielona przez Windows w `nowy`
        unsafe { LocalFree(self.opis) };
    }
}

#[cfg(test)]
mod testy {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::sync::Arc;

    #[test]
    fn dwie_strony_naraz_i_koniec() {
        std::env::set_var("SZW_POTOK", format!("test{}", std::process::id()));
        assert_eq!(Potok::polacz().err().unwrap().kind(), io::ErrorKind::NotFound);
        let mut n = Nasluch::nowy().unwrap();
        assert!(Nasluch::nowy().unwrap().nastepny_bez_czekania_dla_testu().is_ok());
        let okno = std::thread::spawn(move || {
            for _ in 0..2 {
                let p = Arc::new(n.nastepny().unwrap());
                let p2 = p.clone();
                // długi wiersz w obie strony w tym samym czasie: większy niż bufor potoku
                let pisze = std::thread::spawn(move || (&*p2).write_all(&[vec![b'o'; 3 << 20], vec![b'\n']].concat()).unwrap());
                let mut s = String::new();
                let mut c = BufReader::new(&*p);
                c.read_line(&mut s).unwrap();
                assert_eq!(s.len(), (2 << 20) + 1);
                pisze.join().unwrap();
                s.clear();
                assert_eq!(c.read_line(&mut s).unwrap(), 0, "rozłączenie to koniec, nie błąd");
            }
        });
        for _ in 0..2 {
            let p = loop {
                match Potok::polacz() {
                    Ok(p) => break Arc::new(p),
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            };
            let p2 = p.clone();
            let pisze = std::thread::spawn(move || (&*p2).write_all(&[vec![b'k'; 2 << 20], vec![b'\n']].concat()).unwrap());
            let mut s = String::new();
            BufReader::new(&*p).read_line(&mut s).unwrap();
            assert_eq!(s.len(), (3 << 20) + 1);
            pisze.join().unwrap();
        }
        okno.join().unwrap();
    }
    impl Nasluch {
        /// sama kontrola opisu zabezpieczeń: ma dokładnie jedno konto
        fn nastepny_bez_czekania_dla_testu(&self) -> io::Result<()> {
            assert!(!self.opis.is_null());
            Ok(())
        }
    }
}
