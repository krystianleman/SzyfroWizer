//! RAR: wyłącznie odczyt, przez bibliotekę UnRAR (skrzynka `unrar`/`unrar_sys`).
//! Licencja UnRAR zabrania odtwarzania kompresora, więc żadnego zapisu RAR tu nie ma.
//!
//! Pliki rozpakowujemy w trybie „test”: UnRAR oddaje dane przez wywołanie zwrotne, a zapisem,
//! nazwami i kolizjami zajmuje się `Odbior`. Dzięki temu UnRAR sam nie dotyka dysku.

use crate::odbior::{Odbior, Pisarz};
use crate::{sciezki, system, Proba, Wpis, Wynik, ANULOWANO, BRAK_HASLA, ZLE_HASLO};
use std::ffi::c_int;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use unrar_sys as rar;

const ZLA_WIELKOSC_SLOWNIKA: c_int = 25;
const UCM_LARGEDICT: u32 = 5;
const DLUGOSC_NAZWY: usize = 8192;

/// Nagłówek pliku. Własna definicja, bo w dll.hpp struktura jest upakowana co do bajtu,
/// a `unrar_sys::HeaderDataEx` ma zwykłe wyrównanie: pola od komentarza w dół (słownik,
/// dowiązania, czasy) miałyby na 64 bitach przesunięte adresy.
#[repr(C, packed)]
struct Naglowek {
    arc_name: [u8; 1024],
    arc_name_w: [u16; 1024],
    file_name: [u8; 1024],
    file_name_w: [u16; 1024],
    flags: u32,
    pack_size: u32,
    pack_size_high: u32,
    unp_size: u32,
    unp_size_high: u32,
    host_os: u32,
    file_crc: u32,
    file_time: u32,
    unp_ver: u32,
    method: u32,
    file_attr: u32,
    cmt_buf: *mut u8,
    cmt_buf_size: u32,
    cmt_size: u32,
    cmt_state: u32,
    dict_size: u32,
    hash_type: u32,
    hash: [u8; 32],
    redir_type: u32,
    redir_name: *mut u16,
    redir_name_size: u32,
    dir_target: u32,
    mtime_low: u32,
    mtime_high: u32,
    ctime_low: u32,
    ctime_high: u32,
    atime_low: u32,
    atime_high: u32,
    arc_name_ex: *mut u16,
    arc_name_ex_size: u32,
    file_name_ex: *mut u16,
    file_name_ex_size: u32,
    reserved: [u32; 982],
}

struct Dane {
    nazwa: String,
    flagi: u32,
    rozmiar: Option<u64>,
    spakowany: u64,
    czas: Option<SystemTime>,
    slownik: u64,
    dowiazanie: u32,
    dowiazanie_do: String,
}

impl Dane {
    fn folder(&self) -> bool {
        self.flagi & rar::RHDF_DIRECTORY != 0
    }
    fn zaszyfrowany(&self) -> bool {
        self.flagi & rar::RHDF_ENCRYPTED != 0
    }
}

/// To, co widzi wywołanie zwrotne. UnRAR trzyma surowy wskaźnik przez cały czas pracy.
struct Most<'o, 'k> {
    haslo: Vec<u16>,
    odb: Option<&'o mut Odbior<'k>>,
    pisarz: Option<Pisarz>,
    nazwa: String,
    blad: Option<String>,
    brak_czesci: bool,
}

extern "C" fn zwrotna(co: rar::UINT, dane: rar::LPARAM, p1: rar::LPARAM, p2: rar::LPARAM) -> c_int {
    if dane == 0 {
        return 0;
    }
    // SAFETY: wskaźnik ustawia `Archiwum::otworz` na `Most`, który żyje dłużej niż uchwyt,
    // a UnRAR woła nas tylko z wątku, który wszedł do jego funkcji.
    let most = unsafe { &mut *(dane as *mut Most) };
    match co {
        rar::UCM_NEEDPASSWORDW => {
            let ile = most.haslo.len();
            if ile == 0 || p2 < 0 || ile + 1 > p2 as usize {
                return -1;
            }
            // SAFETY: bufor UnRAR ma p2 znaków, sprawdzone powyżej
            unsafe {
                std::ptr::copy_nonoverlapping(most.haslo.as_ptr(), p1 as *mut u16, ile);
                *(p1 as *mut u16).add(ile) = 0;
            }
            1
        }
        rar::UCM_NEEDPASSWORD => -1,
        rar::UCM_CHANGEVOLUMEW => {
            if p2 == rar::RAR_VOL_ASK {
                most.brak_czesci = true;
                -1
            } else {
                1
            }
        }
        rar::UCM_CHANGEVOLUME => if p2 == rar::RAR_VOL_ASK { -1 } else { 1 },
        rar::UCM_PROCESSDATA => {
            let Most { odb: Some(odb), pisarz, nazwa, blad, .. } = most else { return 1 };
            // SAFETY: UnRAR podaje adres i długość swojego bufora, ważne do końca wywołania
            let porcja = unsafe { std::slice::from_raw_parts(p1 as *const u8, p2.max(0) as usize) };
            let wynik = match pisarz {
                Some(p) => odb.pisz(p, porcja),
                None => odb.krok(nazwa),
            };
            match wynik {
                Ok(()) => 1,
                Err(e) => {
                    *blad = Some(e);
                    -1
                }
            }
        }
        UCM_LARGEDICT => 1, // wielkość słownika sprawdziliśmy sami
        _ => 0,
    }
}

struct Archiwum<'m, 'o, 'k> {
    uchwyt: *const rar::Handle,
    most: *mut Most<'o, 'k>,
    flagi: u32,
    /// Bufory na długie nazwy i cele dowiązań.
    nazwa: Vec<u16>,
    cel: Vec<u16>,
    _zycie: std::marker::PhantomData<&'m mut Most<'o, 'k>>,
}

impl<'m, 'o, 'k> Archiwum<'m, 'o, 'k> {
    fn otworz(plik: &Path, tryb: u32, most: &'m mut Most<'o, 'k>) -> Wynik<Self> {
        let sciezka: Vec<u16> = sciezki::dluga(plik).as_os_str().encode_wide().chain([0]).collect();
        let most: *mut Most = most;
        let mut d = rar::OpenArchiveDataEx::new(sciezka.as_ptr(), tryb);
        d.callback = Some(zwrotna);
        d.user_data = most as rar::LPARAM;
        // UnRAR zapisuje do struktury mimo sygnatury *const, stąd wskaźnik z &mut
        let uchwyt = unsafe { rar::RAROpenArchiveEx(&mut d as *mut _ as *const _) };
        let a = Archiwum {
            uchwyt,
            most,
            flagi: d.flags,
            nazwa: vec![0; DLUGOSC_NAZWY],
            cel: vec![0; DLUGOSC_NAZWY],
            _zycie: std::marker::PhantomData,
        };
        match d.open_result as c_int {
            rar::ERAR_SUCCESS if !uchwyt.is_null() => Ok(a),
            kod => Err(a.opis(kod, true)),
        }
    }

    fn most(&mut self) -> &mut Most<'o, 'k> {
        // SAFETY: wyłączność zapewnia pożyczka 'm; w tej chwili UnRAR nie wykonuje kodu
        unsafe { &mut *self.most }
    }

    /// Następny nagłówek; None = koniec archiwum.
    fn naglowek(&mut self) -> Wynik<Option<Dane>> {
        // SAFETY: same liczby, tablice i wskaźniki, zera są poprawne
        let mut n: Box<Naglowek> = unsafe { Box::new(std::mem::zeroed()) };
        self.nazwa.fill(0);
        self.cel.fill(0);
        n.file_name_ex = self.nazwa.as_mut_ptr();
        n.file_name_ex_size = DLUGOSC_NAZWY as u32;
        n.redir_name = self.cel.as_mut_ptr();
        n.redir_name_size = DLUGOSC_NAZWY as u32;
        let kod = unsafe { rar::RARReadHeaderEx(self.uchwyt, &mut *n as *mut Naglowek as *const rar::HeaderDataEx) };
        match kod {
            rar::ERAR_SUCCESS => {}
            rar::ERAR_END_ARCHIVE => return Ok(None),
            kod => return Err(self.opis(kod, self.flagi & rar::ROADF_ENCHEADERS != 0)),
        }
        let tekst = |b: &[u16]| {
            let k = b.iter().position(|&z| z == 0).unwrap_or(b.len());
            sciezki::ujednolic(&String::from_utf16_lossy(&b[..k]))
        };
        let razem = |g: u32, d: u32| (g as u64) << 32 | d as u64;
        let rozmiar = razem(n.unp_size_high, n.unp_size);
        Ok(Some(Dane {
            nazwa: tekst(&self.nazwa),
            flagi: n.flags,
            // RAR dopuszcza rozmiar nieznany przy pakowaniu
            rozmiar: (rozmiar < i64::MAX as u64).then_some(rozmiar),
            spakowany: razem(n.pack_size_high, n.pack_size),
            czas: system::z_filetime(razem(n.mtime_high, n.mtime_low)),
            slownik: n.dict_size as u64 * 1024,
            dowiazanie: n.redir_type,
            dowiazanie_do: tekst(&self.cel),
        }))
    }

    fn wykonaj(&mut self, operacja: c_int, zaszyfrowany: bool) -> Wynik<()> {
        let kod = unsafe { rar::RARProcessFileW(self.uchwyt, operacja, std::ptr::null(), std::ptr::null()) };
        if let Some(e) = self.most().blad.take() {
            return Err(e);
        }
        if kod == rar::ERAR_SUCCESS {
            Ok(())
        } else {
            Err(self.opis(kod, zaszyfrowany))
        }
    }

    fn opis(&self, kod: c_int, zaszyfrowany: bool) -> String {
        // SAFETY: jak w `most`, tylko do odczytu
        let most = unsafe { &*self.most };
        if most.brak_czesci {
            return "Brakuje kolejnej części archiwum RAR. Wszystkie części muszą być w jednym folderze.".into();
        }
        match kod {
            rar::ERAR_MISSING_PASSWORD => BRAK_HASLA.into(),
            rar::ERAR_BAD_PASSWORD => ZLE_HASLO.into(),
            // starszy RAR nie ma kontroli hasła, złe hasło widać dopiero po danych
            rar::ERAR_BAD_DATA if zaszyfrowany => ZLE_HASLO.into(),
            rar::ERAR_BAD_DATA => "Uszkodzone archiwum RAR: niezgodna suma kontrolna.".into(),
            rar::ERAR_BAD_ARCHIVE => "To nie jest poprawne archiwum RAR.".into(),
            rar::ERAR_UNKNOWN_FORMAT => "Nieobsługiwana odmiana RAR.".into(),
            rar::ERAR_NO_MEMORY => "Za mało pamięci do rozpakowania archiwum RAR.".into(),
            rar::ERAR_EOPEN => "Nie można otworzyć archiwum RAR.".into(),
            rar::ERAR_EREAD => "Błąd odczytu archiwum RAR (uszkodzone albo ucięte).".into(),
            ZLA_WIELKOSC_SLOWNIKA => system::komunikat_pamieci(),
            kod => format!("Błąd archiwum RAR (kod {kod})."),
        }
    }
}

impl Drop for Archiwum<'_, '_, '_> {
    fn drop(&mut self) {
        if !self.uchwyt.is_null() {
            unsafe { rar::RARCloseArchive(self.uchwyt) };
        }
    }
}

/// Wskazana część może być środkowa; UnRAR musi zacząć od pierwszej.
fn pierwsza_czesc(plik: &Path) -> PathBuf {
    let Some(p) = unrar::Archive::new(plik).first_part_option() else { return plik.to_path_buf() };
    if p.is_file() { p } else { plik.to_path_buf() }
}

/// Szuka bloku „koniec archiwum” RAR 4 lub RAR 5 w ostatnich 4 KB pliku.
fn ma_znacznik_konca(plik: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let mut b = Vec::new();
    let mut czytaj = || -> std::io::Result<()> {
        let mut f = std::fs::File::open(sciezki::dluga(plik))?;
        let dlugosc = f.metadata()?.len();
        f.seek(SeekFrom::Start(dlugosc.saturating_sub(4096)))?;
        f.read_to_end(&mut b).map(|_| ())
    };
    if czytaj().is_err() {
        return false;
    }
    b.windows(5).any(|o| o[0] == 0x7B && o[2] == 0x40 && o[3] >= 7 && o[4] == 0)
        || b.windows(8).any(|o| o == [0x1D, 0x77, 0x56, 0x51, 0x03, 0x05, 0x04, 0x00])
}

fn most<'o, 'k>(haslo: Option<&str>, odb: Option<&'o mut Odbior<'k>>) -> Most<'o, 'k> {
    Most {
        haslo: haslo.unwrap_or("").encode_utf16().collect(),
        odb,
        pisarz: None,
        nazwa: String::new(),
        blad: None,
        brak_czesci: false,
    }
}

pub fn lista(plik: &Path, haslo: Option<&str>) -> Wynik<Vec<Wpis>> {
    let mut m = most(haslo, None);
    let mut a = Archiwum::otworz(&pierwsza_czesc(plik), rar::RAR_OM_LIST, &mut m)?;
    let mut wynik = Vec::new();
    while let Some(d) = a.naglowek()? {
        a.wykonaj(rar::RAR_SKIP, false)?;
        wynik.push(Wpis {
            folder: d.folder(),
            zaszyfrowany: d.zaszyfrowany(),
            nazwa: d.nazwa,
            rozmiar: d.rozmiar.unwrap_or(0),
            spakowany: Some(d.spakowany),
            czas: d.czas.map(system::do_unix),
        });
    }
    Ok(wynik)
}

/// Najmniejszy zaszyfrowany plik, a w archiwum ciągłym pierwszy, bo dalsze zależą od niego.
pub fn do_proby(plik: &Path, haslo: &str) -> Wynik<Option<Proba>> {
    let pierwsza = pierwsza_czesc(plik);
    let mut m = most(Some(haslo), None);
    let mut a = Archiwum::otworz(&pierwsza, rar::RAR_OM_LIST, &mut m)?;
    let ciagle = a.flagi & rar::ROADF_SOLID != 0;
    let mut naj: Option<Dane> = None;
    while let Some(d) = a.naglowek()? {
        a.wykonaj(rar::RAR_SKIP, false)?;
        if d.zaszyfrowany() && !d.folder() && d.dowiazanie == 0 && d.spakowany > 0 && naj.as_ref().is_none_or(|n| !ciagle && d.spakowany < n.spakowany) {
            naj = Some(d);
        }
    }
    // RAR 5 ma w nagłówku kontrolę hasła, starszy tylko sumę na końcu pliku
    let mut b = [0u8; 7];
    let piatka = std::fs::File::open(sciezki::dluga(&pierwsza)).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b)).is_ok() && b[6] == 1;
    Ok(naj.map(|d| Proba { nazwa: d.nazwa, wczesnie: piatka }))
}

pub fn przejdz(plik: &Path, haslo: Option<&str>, odb: &mut Odbior) -> Wynik<()> {
    let mut m = most(haslo, Some(odb));
    let mut a = Archiwum::otworz(&pierwsza_czesc(plik), rar::RAR_OM_EXTRACT, &mut m)?;
    if a.flagi & (rar::ROADF_VOLUME | rar::ROADF_ENCHEADERS) == 0 && !ma_znacznik_konca(plik) {
        // UnRAR nie zgłasza ucięcia dokładnie między plikami; najstarsze RAR znacznika nie mają
        let uwaga = "(archiwum nie ma znacznika końca, może być ucięte)".to_string();
        a.most().odb.as_mut().ok_or("Błąd wewnętrzny RAR.")?.uwaga(uwaga);
    }
    while let Some(d) = a.naglowek()? {
        if d.flagi & rar::RHDF_SPLITBEFORE != 0 {
            return Err("To dalsza część archiwum RAR. Potrzebna jest pierwsza, w tym samym folderze.".into());
        }
        a.most().nazwa = d.nazwa.clone();
        let odb = a.most().odb.as_mut().ok_or("Błąd wewnętrzny RAR.")?;
        let mut operacja = rar::RAR_SKIP;
        if odb.chce(&d.nazwa) {
            match d.dowiazanie {
                _ if d.folder() => odb.folder(&d.nazwa, d.czas)?,
                0 => {
                    if d.slownik > system::limit_odczytu() {
                        return Err(system::komunikat_pamieci());
                    }
                    let p = odb.zacznij(&d.nazwa, d.czas)?;
                    if p.is_some() {
                        operacja = rar::RAR_TEST;
                    }
                    a.most().pisarz = p;
                }
                // 4 = dowiązanie twarde, 5 = kopia pliku z tego samego archiwum
                4 | 5 => odb.kopia(&d.nazwa, &d.dowiazanie_do, d.czas)?,
                _ => odb.dowiazanie(&d.nazwa),
            }
        }
        let wynik = a.wykonaj(operacja, d.zaszyfrowany());
        let pisarz = a.most().pisarz.take();
        match wynik {
            Ok(()) => {}
            Err(e) if e == ANULOWANO || e.starts_with("HASLO:") => return Err(e),
            Err(e) => return Err(format!("{e} Plik: {}", d.nazwa)),
        }
        if let (Some(p), Some(odb)) = (pisarz, a.most().odb.as_mut()) {
            if d.rozmiar.is_some_and(|r| r != p.bajtow()) {
                return Err(format!("Uszkodzony plik {}: brakuje danych.", d.nazwa));
            }
            odb.zakoncz_plik(p)?;
        }
    }
    Ok(())
}
