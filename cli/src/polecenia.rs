//! Wykonanie jednego polecenia; wspólne dla wiersza poleceń i serwera okna.
use crate::hasla::{self, Proba};
use crate::wewnatrz::Wypakowane;
use obce::{Format, Kolizja};
use rdzen::format::Archiwum;
use rdzen::prognoza::{self, Korekta};
use rdzen::dysk::Szybkosc;
use rdzen::wznow::{Odczyt, Ustawienie};
use rdzen::{blad, naprawa, pakuj, rozpakuj, Plan, Praca, Wynik, ANULOWANO};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use szyfry::{czytaj_kaskade, Dostep, Kdf, KluczPrywatny, KluczPubliczny, Krypto, NowyZamek};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Polecenie {
    pub cmd: String,
    pub id: String,
    pub wejscie: Vec<String>,
    pub archiwum: String,
    pub cel: String,
    pub format: String,
    pub poziom: u8,
    pub duplikaty: bool,
    pub wnetrze: bool,
    pub filtry: bool,
    /// ekstremalnie szybko: poziom 1 bez szukania powtórek i bez wnętrza plików
    pub turbo: bool,
    pub naprawa: u8,
    pub szyfr: String,
    pub kdf: String,
    pub sila: u8,
    pub haslo: String,
    /// zamiast hasła: nazwa albo numer hasła domyślnego
    pub haslo_nazwa: String,
    pub plik_klucz: String,
    pub klucz: String,
    pub klucze: Vec<String>,
    pub haslo_klucza: String,
    /// "" | "komputer" (klucz tego komputera) | "otwarte" (otworzy każdy)
    pub bez_hasla: String,
    pub ukryj_nazwy: bool,
    pub slownik_mb: usize,
    pub watki: usize,
    pub ram_mb: u64,
    pub test_po: bool,
    pub czesci_mb: u64,
    pub wybrane: Option<Vec<String>>,
    pub kolizja: String,
    /// gdy w archiwum jest tylko inne archiwum (ewentualnie z plikiem .txt), rozpakuj od razu także je
    pub wewnetrzne: bool,
    pub po_sukcesie: String,
    pub grupa: String,
    pub grupa_ile: usize,
    pub nowe_haslo: String,
    pub nowy_klucz: String,
    pub nr: usize,
    pub prywatny: String,
    pub odcisk: String,
    pub ids: Vec<String>,
    pub rozszerzenia: Vec<String>,
    pub wlacz: bool,
    pub okno_exe: String,
    /// harmonogram: identyfikator, opis zadania, czy zostawić dotychczasowe hasło
    pub hid: String,
    pub wpis: Option<Value>,
    pub zachowaj_haslo: bool,
    /// nazwa hasła domyślnego
    pub nazwa: String,
    /// opis karty zadania; silnik tylko go przechowuje i oddaje po wznowieniu
    pub karta: Option<Value>,
    /// przerwa i wyłączenie: co (`wylacz`, `przerwa`), kiedy (`teraz`, `godzina`, `po_zadaniach`), czas unix początku i końca
    pub co: String,
    pub kiedy: String,
    pub o_czasie: i64,
    pub wznow_o: i64,
    /// folder na plik tymczasowy przy pakowaniu; pusty = obok archiwum
    pub tmp_folder: String,
    /// Trzy pola ustawia sam serwer. Plik, w którym powstaje archiwum: z nim da się wrócić do przerwanej pracy.
    pub tmp: String,
    /// co leżało pod nazwą docelową w chwili zlecenia
    pub cel_byl: Option<pakuj::StanCelu>,
    /// zadanie było już zaczęte
    pub wznowione: bool,
    /// procesy, które je robiły
    pub pidy: Vec<u32>,
}
impl Default for Polecenie {
    fn default() -> Self {
        let s = String::new;
        Polecenie {
            cmd: s(), id: s(), wejscie: vec![], archiwum: s(), cel: s(), format: "szw".into(), poziom: 6, duplikaty: true, wnetrze: true,
            filtry: true, turbo: false, naprawa: 3, szyfr: s(), kdf: "argon2id".into(), sila: 1, haslo: s(), haslo_nazwa: s(), plik_klucz: s(), klucz: s(), klucze: vec![],
            haslo_klucza: s(), bez_hasla: s(), ukryj_nazwy: true, slownik_mb: 0, watki: 0, ram_mb: 0, test_po: true, czesci_mb: 0, wybrane: None,
            kolizja: "nazwa".into(), wewnetrzne: false, po_sukcesie: s(), grupa: s(), grupa_ile: 0, nowe_haslo: s(), nowy_klucz: s(), nr: 0, prywatny: s(), odcisk: s(),
            ids: vec![], rozszerzenia: vec![], wlacz: true, okno_exe: s(),
            hid: s(), wpis: None, zachowaj_haslo: false, nazwa: s(), karta: None, co: s(), kiedy: s(), o_czasie: 0, wznow_o: 0, tmp_folder: s(), tmp: s(), cel_byl: None, wznowione: false, pidy: vec![],
        }
    }
}

/// Plik tymczasowy na dysku wskazanym przez użytkownika. None: ma powstać obok archiwum. Err: powód, dla którego też obok.
pub fn tmp_na_dysku(p: &Polecenie) -> Result<Option<PathBuf>, String> {
    if p.tmp_folder.is_empty() || p.cel.is_empty() || !matches!(p.cmd.as_str(), "spakuj" | "zaszyfruj") {
        return Ok(None);
    }
    let odmowa = |s: String| Err(format!("plik tymczasowy powstał obok archiwum: {s}"));
    let (f, cel) = (Path::new(&p.tmp_folder), std::path::absolute(&p.cel).map_err(|e| e.to_string())?);
    if !f.is_absolute() {
        return odmowa(format!("„{}” to nie jest pełna ścieżka", f.display()));
    }
    if let Err(e) = std::fs::create_dir_all(f) {
        return odmowa(format!("folder „{}” jest niedostępny ({e})", f.display()));
    }
    let plik = pakuj::tymczasowy(&f.join(cel.file_name().unwrap_or_default()));
    // na tym samym dysku kopiowanie tylko dołożyłoby pracy
    if rdzen::dysk::wolumin(&plik) == rdzen::dysk::wolumin(&cel) {
        return Ok(None);
    }
    let razem: u64 = pakuj::zbierz(&p.wejscia(), &[]).map_or(0, |w| w.0.iter().map(|x| x.rozm).sum());
    let trzeba = razem + razem / 100 * p.naprawa as u64 + (256 << 20);
    match rdzen::dysk::wolne(&plik) {
        Some(w) if w < trzeba => odmowa(format!("na dysku z „{}” jest za mało miejsca (wolne {:.1} GB, potrzeba do {:.1} GB)", f.display(), w as f64 / 1e9, trzeba as f64 / 1e9)),
        _ => Ok(Some(plik)),
    }
}

pub fn to_szw(p: &Path) -> bool {
    let e = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if e == "szw" || p.to_string_lossy().to_lowercase().ends_with(".szw.001") {
        return true;
    }
    let mut b = [0u8; 8];
    use std::io::Read;
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == rdzen::format::MAGIC
}

fn czytaj_tekst(p: &str) -> Wynik<String> {
    let m = std::fs::metadata(p).map_err(|e| format!("nie mogę otworzyć klucza „{p}”: {e}"))?;
    if m.len() > 1 << 20 {
        return blad(format!("„{p}” to nie jest plik klucza"));
    }
    std::fs::read_to_string(p).map_err(|_| format!("„{p}” to nie jest plik klucza"))
}
fn prywatny(p: &str, haslo: &str) -> Wynik<KluczPrywatny> {
    let t = czytaj_tekst(p)?;
    if KluczPrywatny::chroniony(&t) && haslo.is_empty() {
        return blad("HASLO: plik klucza prywatnego jest chroniony hasłem");
    }
    KluczPrywatny::wczytaj(&t, Some(haslo).filter(|h| !h.is_empty()))
}
/// Do zamykania wystarczy plik publiczny; z prywatnego wyliczamy publiczny.
fn publiczny(p: &str, haslo: &str) -> Wynik<KluczPubliczny> {
    if p.to_lowercase().ends_with(".szwpub") { KluczPubliczny::wczytaj(&czytaj_tekst(p)?) } else { Ok(prywatny(p, haslo)?.publiczny()) }
}
fn skrot_pliku(p: &str) -> Wynik<[u8; 32]> {
    let mut f = std::fs::File::open(p).map_err(|e| format!("nie mogę otworzyć pliku-klucza „{p}”: {e}"))?;
    let mut h = blake3::Hasher::new();
    std::io::copy(&mut f, &mut h).map_err(|e| format!("błąd odczytu pliku-klucza: {e}"))?;
    if h.count() == 0 {
        return blad("plik-klucz jest pusty");
    }
    Ok(*h.finalize().as_bytes())
}

impl Polecenie {
    pub fn dostep(&self) -> Wynik<Dostep> {
        let mut d = Dostep::default();
        d.haslo = self.haslo.clone();
        if !self.plik_klucz.is_empty() {
            d.plik_klucz = Some(skrot_pliku(&self.plik_klucz)?);
        }
        if !self.klucz.is_empty() {
            d.prywatny = Some(prywatny(&self.klucz, &self.haslo_klucza)?);
        }
        d.komputer = crate::komputer::wszystkie();
        Ok(d)
    }
    pub fn haslo(&self) -> Option<&str> {
        Some(self.haslo.as_str()).filter(|h| !h.is_empty())
    }
    pub fn wznowienie(&self) -> Option<obce::Wznowienie> {
        self.wznowione.then(|| obce::Wznowienie { pidy: self.pidy.clone() })
    }
    fn wejscia(&self) -> Vec<PathBuf> {
        self.wejscie.iter().map(PathBuf::from).collect()
    }
    fn krypto(&self) -> Wynik<Option<(Krypto, szyfry::Klucze)>> {
        let jest_dostep = !self.haslo.is_empty() || !self.plik_klucz.is_empty() || !self.klucze.is_empty();
        match self.bez_hasla.as_str() {
            "" | "komputer" => {}
            // hasło obok zamka otwartego niczego by nie chroniło
            "otwarte" if jest_dostep => return blad("archiwum otwarte dla każdego nie może mieć hasła ani klucza"),
            "otwarte" => {}
            x => return blad(format!("nieznany sposób bez hasła: {x}")),
        }
        let jest_dostep = jest_dostep || !self.bez_hasla.is_empty();
        if self.szyfr.is_empty() && !jest_dostep {
            return Ok(None);
        }
        if !jest_dostep {
            return blad("HASLO: szyfrowanie wymaga hasła, pliku-klucza albo klucza prywatnego lub publicznego");
        }
        let w = czytaj_kaskade(if self.szyfr.is_empty() { "xchacha20" } else { &self.szyfr })?;
        let mut publiczne = self.klucze.iter().map(|k| publiczny(k, &self.haslo_klucza)).collect::<Wynik<Vec<_>>>()?;
        if self.bez_hasla == "komputer" {
            let k = crate::komputer::aktywny()?.publiczny();
            if !publiczne.contains(&k) {
                publiczne.push(k);
            }
        }
        let mut zamki: Vec<NowyZamek> = publiczne.iter().map(NowyZamek::Klucz).collect();
        let d = Dostep { haslo: self.haslo.clone(), plik_klucz: if self.plik_klucz.is_empty() { None } else { Some(skrot_pliku(&self.plik_klucz)?) }, prywatny: None, komputer: vec![] };
        if self.bez_hasla == "otwarte" {
            zamki.push(NowyZamek::Otwarty);
        }
        if !d.pusty() {
            zamki.push(NowyZamek::Haslo { kdf: Kdf::wybierz(&self.kdf, self.sila)?, dostep: &d });
        }
        Krypto::nowe(w, &zamki).map(Some)
    }
}

/// Czy nazwa (małymi literami) jest częścią archiwum `n` (.001…, .partN.rar, .r00).
pub fn czesc_archiwum(n: &str) -> Box<dyn Fn(&str) -> bool> {
    let cyfry = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(r) = n.strip_suffix(".001") {
        let r = format!("{r}.");
        Box::new(move |x| x.strip_prefix(&r).is_some_and(|k| k.len() >= 3 && cyfry(k)))
    } else if let Some((r, k)) = n.strip_suffix(".rar").and_then(|x| x.rsplit_once(".part")).filter(|x| cyfry(x.1)) {
        let (r, _) = (format!("{r}.part"), k);
        Box::new(move |x| x.strip_prefix(&r).and_then(|k| k.strip_suffix(".rar")).is_some_and(cyfry))
    } else if let Some(r) = n.strip_suffix(".rar") {
        let r = format!("{r}.r");
        Box::new(move |x| x.strip_prefix(&r).is_some_and(|k| k.len() == 2 && cyfry(k)))
    } else {
        Box::new(|_| false)
    }
}

/// Wszystkie części jednego archiwum do przeniesienia razem do Kosza.
fn wszystkie_czesci(p: &Path) -> Vec<PathBuf> {
    let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let pasuje = czesc_archiwum(&n);
    let mut v = vec![p.to_path_buf()];
    if let Some(r) = p.parent().and_then(|f| std::fs::read_dir(f).ok()) {
        v.extend(r.flatten().filter(|e| { let x = e.file_name().to_string_lossy().to_lowercase(); x != n && pasuje(&x) }).map(|e| e.path()));
    }
    v
}

pub struct Pamiec {
    pub korekta: Mutex<Korekta>,
    plik: Option<PathBuf>,
    /// ostatnia prognoza: wejście i środki przedziałów czasu
    ostatnia: Mutex<Option<(Vec<String>, String, Vec<Option<f64>>)>>,
    /// zmierzone dyski docelowe
    dyski: Mutex<HashMap<String, (Instant, Szybkosc)>>,
}
impl Pamiec {
    pub fn wczytaj() -> Pamiec {
        let plik = std::env::current_exe().ok().map(|p| p.with_file_name("szw_pomiary.json"));
        let k = plik.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Korekta>(&b).ok()).filter(|k| k.poprawna());
        Pamiec { korekta: Mutex::new(k.unwrap_or_default()), plik, ostatnia: Mutex::new(None), dyski: Mutex::default() }
    }
    fn klucz(p: &Polecenie) -> String {
        let dysk = rdzen::dysk::wolumin(Path::new(&p.cel)).unwrap_or_default();
        format!("{}|{}|{}|{}|{dysk}", p.naprawa, p.szyfr, p.wnetrze, p.turbo)
    }
    /// Szybkość dysku, na którym powstanie `cel`. Pomiar trwa ok. sekundy, więc wynik służy przez kwadrans.
    fn dysk(&self, cel: &str) -> Option<Szybkosc> {
        if cel.is_empty() {
            return None;
        }
        let w = rdzen::dysk::wolumin(Path::new(cel))?;
        // blokada na czas pomiaru: dwa pomiary naraz zaniżyłyby sobie wynik
        let mut d = self.dyski.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, s)) = d.get(&w).filter(|x| x.0.elapsed().as_secs() < 900) {
            return Some(*s);
        }
        let s = rdzen::dysk::zmierz(Path::new(cel))?;
        d.insert(w, (Instant::now(), s));
        Some(s)
    }
    /// Zapowiada etapy pakowania, żeby od początku było wiadomo, ile zostało.
    fn zaplanuj(&self, p: &Polecenie, tmp: Option<&Path>, pr: &Praca) {
        let szw = p.format == "szw";
        // małe zadanie skończy się szybciej niż pomiar
        let duze = || pakuj::zbierz(&p.wejscia(), &[]).is_ok_and(|w| w.0.iter().map(|x| x.rozm).sum::<u64>() >= 256 << 20);
        pr.postep.etap("Skanowanie", 0);
        let (mut dysk, mut dysk_tmp) = (None, None);
        if duze() {
            dysk = self.dysk(&p.cel);
            // dopiero w innym folderze jest to inny dysk, patrz `tmp_na_dysku`
            dysk_tmp = tmp.filter(|t| Some(*t) != Path::new(&p.cel).parent().map(|f| f.join(t.file_name().unwrap_or_default())).as_deref()).and_then(|t| self.dysk(&t.to_string_lossy()));
        }
        let udzial_testu = match (p.format.as_str(), p.poziom) {
            ("szw", 0 | 10..) => 1.0,
            ("szw", 1..=3) => 0.5,
            ("szw", _) => 0.1,
            ("tar", _) | (_, 0) => 0.5,
            ("tar.bz2", _) => 0.4,
            ("7z" | "tar.xz", _) => 0.08,
            _ => 0.2,
        };
        pr.postep.ustaw_plan(Plan { naprawa: if szw { p.naprawa } else { 0 }, test_po: p.test_po, czesci: if szw { p.czesci_mb << 20 } else { 0 }, udzial_testu, na_zapas: format(&p.format).map_or(0, |f| obce::na_zapas(f, p.poziom)), dysk, dysk_tmp });
    }
    fn naucz(&self, p: &Polecenie, w: &pakuj::Podsumowanie, pr: &Praca) {
        let o = self.ostatnia.lock().unwrap().take();
        let Some((_, _, s)) = o.filter(|o| o.0 == p.wejscie && o.1 == Self::klucz(p) && p.slownik_mb == 0 && p.watki == 0 && !p.turbo) else { return };
        // krótkie zadania mierzą głównie start programu, nie szybkość
        // a przerwane pauzą albo czekaniem na pamięć mierzą przerwę
        if w.sekundy < 1.0 || p.wznowione || !p.test_po || pr.st.stalo() {
            return;
        }
        let Some(c) = s[p.poziom.min(12) as usize] else { return };
        let mut k = self.korekta.lock().unwrap();
        k.ucz(p.poziom, w.sekundy / c);
        if let (Some(f), Ok(j)) = (&self.plik, serde_json::to_vec(&*k)) {
            let _ = std::fs::write(f, j);
        }
    }
}

fn info(a: &Archiwum) -> Value {
    let k = a.nag.krypto.as_ref();
    json!({
        "zaszyfrowane": k.is_some(),
        "szyfry": k.map(|k| k.warstwy.iter().map(|w| {
            let n = szyfry::WSZYSTKIE.iter().find(|x| x.0 == w.szyfr).map_or("?", |x| x.1);
            format!("{n}-{}", w.bity)
        }).collect::<Vec<_>>()).unwrap_or_default(),
        "zamki": k.map(|k| k.zamki.iter().map(|z| z.opis()).collect::<Vec<_>>()).unwrap_or_default(),
        "otwarte": k.is_some_and(|k| k.otwarte()),
        "naprawa": a.nag.naprawa.map_or(0, |n| n.procent),
        "nazwy_ukryte": a.nag.nazwy_ukryte,
    })
}

fn format(s: &str) -> Wynik<Format> {
    Ok(match s {
        "zip" => Format::Zip,
        "7z" => Format::SiedemZ,
        "tar" => Format::Tar,
        "tar.gz" => Format::TarGz,
        "tar.xz" => Format::TarXz,
        "tar.zst" => Format::TarZst,
        "tar.bz2" => Format::TarBz2,
        _ => return blad(format!("nieznany format: {s}")),
    })
}

fn spakuj_obcy(p: &Polecenie, tmp: Option<PathBuf>, pr: &Praca) -> Wynik<Value> {
    let t = std::time::Instant::now();
    if !p.klucze.is_empty() || !p.plik_klucz.is_empty() {
        return blad("klucze działają tylko w formacie .szw");
    }
    if !p.bez_hasla.is_empty() {
        return blad("szyfrowanie bez hasła działa tylko w formacie .szw");
    }
    let f = format(&p.format)?;
    let cel = std::path::absolute(&p.cel).map_err(|e| e.to_string())?;
    let (pliki, mut pom) = pakuj::zbierz(&p.wejscia(), &[cel.clone()])?;
    let przed: u64 = pliki.iter().map(|x| x.rozm).sum();
    let we: Vec<(PathBuf, String)> = pliki.into_iter().map(|x| (x.sciezka, x.nazwa)).collect();
    if we.is_empty() {
        return blad("nie ma czego pakować");
    }
    let _ram = pr.reg.rezerwuj(700 << 20, &pr.st).ok_or(ANULOWANO)?;
    // dawne archiwum zastępujemy dopiero sprawdzonym nowym
    let tmp = tmp.unwrap_or_else(|| pakuj::tymczasowy(&cel));
    if let Some(w) = p.wznowienie() {
        pakuj::usun_robocze(&tmp, &cel);
        for f in [tmp.parent(), cel.parent()].into_iter().flatten() {
            w.sprzatnij(f);
        }
    }
    obce::zapomnij(&tmp);
    let mut kiedy = std::time::Instant::now();
    let mut krok = |n: u64, plik: &str| {
        pr.postep.zrobione.store(n, std::sync::atomic::Ordering::Relaxed);
        pr.postep.plik(plik);
        // rozmiar powstającego pliku: bez niego nie wiadomo, ile jest jeszcze do zapisania
        if kiedy.elapsed().as_millis() > 500 {
            kiedy = std::time::Instant::now();
            pr.postep.wynik.store(std::fs::metadata(&tmp).map_or(0, |m| m.len()), std::sync::atomic::Ordering::Relaxed);
        }
        pr.reg.bramka(&pr.st)
    };
    pr.postep.etap("Kompresja", przed);
    let wynik = obce::spakuj(&tmp, f, &we, p.poziom.min(9), p.haslo(), &mut krok).and_then(|w| {
        let gotowy = pakuj::przenies_do_celu(&tmp, &cel, None, pr)?;
        if p.test_po {
            pr.postep.etap("Test", przed);
            obce::sprawdz(&gotowy, p.haslo(), &mut krok).map_err(|e| if e == obce::ANULOWANO { e } else { format!("archiwum nie przeszło testu odczytu: {e}") })?;
        }
        let dokad = pakuj::wolny_cel(&cel, p.cel_byl);
        std::fs::rename(&gotowy, &dokad).map_err(|e| format!("nie mogę zapisać „{}”: {e}", dokad.display()))?;
        Ok((w, dokad))
    });
    pakuj::usun_robocze(&tmp, &cel);
    let (w, cel) = wynik?;
    let test = if p.test_po { "PASS" } else { "NOT_RUN" };
    pom.extend(w.pominiete);
    let po = std::fs::metadata(&cel).map_or(0, |m| m.len());
    Ok(json!({"plik": cel, "przed": przed, "po": po, "sekundy": t.elapsed().as_secs_f64(), "plikow": w.plikow, "duplikaty": 0, "naprawa": 0, "test": test, "pominiete": pom}))
}

fn rozpakuj_dowolne(p: &Polecenie, pr: &Praca) -> Wynik<Value> {
    let t = std::time::Instant::now();
    let (we, cel) = (Path::new(&p.archiwum), Path::new(&p.cel));
    if p.cel.is_empty() {
        return blad("podaj folder docelowy");
    }
    let kol = match p.kolizja.as_str() {
        "nadpisz" => Kolizja::Nadpisz,
        "pomin" => Kolizja::Pomin,
        _ => Kolizja::ZmienNazwe,
    };
    let Wypakowane { plikow, bajtow, pominiete: pom, bledy, wewnetrzne, problem } = crate::wewnatrz::rozpakuj(p, cel, kol, pr)?;
    if !bledy.is_empty() {
        return blad(format!("uszkodzone pliki: {} (pozostałe {plikow} rozpakowano). Pierwszy: {}. Spróbuj „Sprawdź i napraw”.", bledy.len(), bledy[0]));
    }
    let mut usuniete = false;
    let mut uwaga = None;
    if p.po_sukcesie == "kosz" {
        // tylko pełne, bezbłędne rozpakowanie całości pozwala ruszyć archiwum
        if let Some(x) = &problem {
            uwaga = Some(format!("{x}; archiwum zostało na miejscu"));
        } else if pom.is_empty() && p.wybrane.is_none() && !pr.st.anulowane() {
            match crate::system::do_kosza(&wszystkie_czesci(we), "archiwum zostało na miejscu") {
                Ok(()) => usuniete = true,
                Err(e) => uwaga = Some(e),
            }
        } else {
            uwaga = Some("archiwum zostało, bo nie wszystkie pliki rozpakowano".into());
        }
    }
    Ok(json!({"folder": cel, "plikow": plikow, "bajtow": bajtow, "sekundy": t.elapsed().as_secs_f64(), "pominiete": pom, "archiwum_usuniete": usuniete, "wewnetrzne": wewnetrzne, "uwaga": uwaga.or(problem)}))
}

/// Kolejność samych nazw, bez folderów, w których leżą.
fn kolejnosc<'a>(sciezki: impl Iterator<Item = &'a str>) -> Vec<u32> {
    nazwy::kolejnosc(&sciezki.map(|s| s.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(s)).collect::<Vec<_>>())
}

fn lista(p: &Polecenie) -> Wynik<Value> {
    let we = Path::new(&p.archiwum);
    if to_szw(we) {
        let a = Archiwum::otworz(we)?;
        let kl = if a.nag.nazwy_ukryte { a.klucze(&p.dostep()?)? } else { None };
        let (i, _) = a.indeks(kl.as_ref())?;
        let z = a.nag.krypto.is_some();
        let k = kolejnosc(i.pliki.iter().map(|f| f.nazwa.as_str()));
        let wpisy: Vec<Value> = i.pliki.iter().zip(k).map(|(f, k)| {
            // udział w bloku, proporcjonalnie do długości
            let s: f64 = f.zakresy.iter().map(|x| { let b = &i.bloki[x.0 as usize]; x.2 as f64 * b.spak as f64 / b.rozm.max(1) as f64 }).sum();
            json!({"n": f.nazwa, "r": f.rozm, "s": s as u64, "t": f.czas.0, "f": f.folder, "z": z, "k": k})
        }).collect();
        return Ok(json!({"format": "szw", "wpisy": wpisy, "info": info(&a)}));
    }
    let l = obce::lista(we, p.haslo())?;
    let k = kolejnosc(l.iter().map(|w| w.nazwa.as_str()));
    let wpisy: Vec<Value> = l.iter().zip(k).map(|(w, k)| json!({"n": w.nazwa.trim_end_matches('/'), "r": w.rozmiar, "s": w.spakowany, "t": w.czas, "f": w.folder, "z": w.zaszyfrowany, "k": k})).collect();
    let z = l.iter().any(|w| w.zaszyfrowany);
    Ok(json!({"format": obce::rozpoznaj(we).map(|f| format!("{f:?}").to_lowercase()), "wpisy": wpisy, "info": {"zaszyfrowane": z, "szyfry": [], "zamki": [], "naprawa": 0, "nazwy_ukryte": false}}))
}

fn nowy_plik(p: &Path, tresc: &str) -> Wynik<()> {
    use std::io::Write;
    std::fs::File::create_new(p)
        .and_then(|mut f| f.write_all(tresc.as_bytes()).and_then(|_| f.sync_all()))
        .map_err(|e| format!("nie mogę zapisać „{}”: {e}", p.display()))
}

fn stan_klucza() -> Wynik<Value> {
    let s = crate::komputer::stan()?;
    Ok(json!({"jest": s.odcisk.is_some(), "odcisk": s.odcisk, "kopia": s.kopia, "ile": s.ile, "inne": s.inne, "niepewny": s.niepewny}))
}

/// Spis leży obok programu; Windows uruchamia okno (bez konsoli), a gdy go nie ma, sam silnik.
fn harmonogram() -> Wynik<harmonogram::Harmonogram> {
    let ja = std::env::current_exe().map_err(|e| e.to_string())?;
    let okno = ja.with_file_name("SzyfroWizer.exe");
    let (program, arg) = if okno.is_file() { (okno, "--harmonogram") } else { (ja.clone(), "harmonogram-uruchom") };
    Ok(harmonogram::Harmonogram::nowy(ja.with_file_name("harmonogram.json"), program, arg))
}

type Zrodla = Vec<(PathBuf, Option<(u64, (i64, u32))>)>;
/// Pliki (z rozmiarem i czasem zmiany) oraz foldery, które mają trafić do archiwum.
fn stan_zrodel(p: &Polecenie) -> Wynik<Zrodla> {
    let mut w: Zrodla = pakuj::zbierz(&p.wejscia(), &[])?.0.into_iter().map(|x| (x.sciezka, (!x.folder).then_some((x.rozm, x.czas)))).collect();
    w.sort();
    Ok(w)
}
/// Czy `x` to `folder` albo leży w nim. Gdy nie da się ustalić, odpowiada „tak”, bo wtedy niczego nie usuwamy.
fn w_srodku(x: &Path, folder: &Path) -> bool {
    match (x.canonicalize(), folder.canonicalize()) {
        (Ok(x), Ok(f)) => x.starts_with(f),
        _ => true,
    }
}
/// Przenosi źródła do Kosza, ale tylko gdy sprawdzone archiwum zawiera dokładnie to, co leży na dysku.
fn zrodla_do_kosza(p: &Polecenie, przed: &Zrodla, w: &Value, pr: &Praca) -> Wynik<()> {
    let zostaly = |dlaczego: &str| blad(format!("pliki źródłowe zostały, bo {dlaczego}"));
    if w["test"] != "PASS" {
        return zostaly("archiwum nie było sprawdzone testem odczytu");
    }
    if w["pominiete"].as_array().is_none_or(|x| !x.is_empty()) || w["plikow"].as_u64() != Some(przed.iter().filter(|x| x.1.is_some()).count() as u64) {
        return zostaly("nie wszystkie udało się spakować");
    }
    let we = p.wejscia().iter().map(std::path::absolute).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    if we.iter().any(|x| x.parent().is_none()) {
        return zostaly("całego dysku nie można przenieść do Kosza");
    }
    let archiwum = w["plik"].as_str().unwrap_or_default();
    if we.iter().any(|x| w_srodku(Path::new(archiwum), x)) {
        return zostaly("archiwum leży w pakowanym folderze");
    }
    if p.klucze.iter().chain([&p.plik_klucz]).filter(|k| !k.is_empty()).any(|k| we.iter().any(|x| w_srodku(Path::new(k), x))) {
        return zostaly("jest wśród nich klucz do tego archiwum");
    }
    // wskazany osobno plik z folderu, który też jest na liście, zniknie razem z nim
    let mut lista: Vec<PathBuf> = vec![];
    for (i, x) in we.iter().enumerate() {
        if !we.iter().enumerate().any(|(j, y)| j != i && w_srodku(x, y) && (j < i || !w_srodku(y, x))) {
            lista.push(x.clone());
        }
    }
    if stan_zrodel(p).ok().as_ref() != Some(przed) {
        return zostaly("w trakcie pakowania coś się w nich zmieniło");
    }
    if pr.st.anulowane() {
        return zostaly("zadanie anulowano");
    }
    pr.postep.etap("Przenoszenie do Kosza", 0);
    crate::system::do_kosza(&lista, "pliki źródłowe zostały na miejscu")
}

/// Otwieranie bez podanego hasła: najpierw hasła domyślne, a pytanie dopiero, gdy żadne nie pasuje.
fn z_domyslnym(p: &Polecenie, pr: &Praca, pam: &Pamiec) -> Wynik<Value> {
    match hasla::dobierz(p, pr)? {
        Proba::Zbedna => wykonaj_z(p, pr, pam),
        Proba::Trafione { nazwa, haslo } => {
            dziennik::tajne(&haslo);
            let mut w = wykonaj_z(&Polecenie { haslo, ..p.clone() }, pr, pam)?;
            w["haslo_domyslne"] = nazwa.into();
            Ok(w)
        }
        // zapis archiwum .szw da się sprawdzić także bez hasła
        Proba::Zadne if p.cmd == "sprawdz" && to_szw(Path::new(&p.archiwum)) => wykonaj_z(p, pr, pam),
        Proba::Zadne => blad("HASLO: żadne z haseł domyślnych nie pasuje do tego archiwum, podaj hasło"),
    }
}

pub fn wykonaj(p: &Polecenie, pr: &Praca, pam: &Pamiec) -> Wynik<Value> {
    let z_listy;
    let p = if p.haslo_nazwa.is_empty() { p } else {
        z_listy = Polecenie { haslo: hasla::po_nazwie(&p.haslo_nazwa)?, haslo_nazwa: String::new(), ..p.clone() };
        &z_listy
    };
    [&p.haslo, &p.haslo_klucza, &p.nowe_haslo].into_iter().for_each(|h| dziennik::tajne(h));
    if matches!(p.cmd.as_str(), "rozpakuj" | "odszyfruj" | "sprawdz" | "lista" | "info") { z_domyslnym(p, pr, pam) } else { wykonaj_z(p, pr, pam) }
}

fn wykonaj_z(p: &Polecenie, pr: &Praca, pam: &Pamiec) -> Wynik<Value> {
    let we = Path::new(&p.archiwum);
    match p.cmd.as_str() {
        "spakuj" | "zaszyfruj" => {
            let mut p = p.clone();
            if p.cmd == "zaszyfruj" {
                (p.poziom, p.wnetrze, p.turbo) = (0, false, false);
                p.format = "szw".into();
                if p.szyfr.is_empty() {
                    p.szyfr = "xchacha20".into();
                }
            }
            if p.cel.is_empty() {
                return blad("podaj nazwę archiwum");
            }
            // serwer wybrał już miejsce; polecenie z konsoli i z harmonogramu wybiera je tutaj
            let (mut tmp, mut obok) = (Some(PathBuf::from(&p.tmp)).filter(|_| !p.tmp.is_empty()), None);
            if tmp.is_none() {
                match tmp_na_dysku(&p) {
                    Ok(t) => tmp = t,
                    Err(e) => obok = Some(e),
                }
            }
            pam.zaplanuj(&p, tmp.as_deref(), pr);
            // stan sprzed pakowania: późniejsza zmiana w źródłach zatrzyma ich usunięcie
            let przed = if p.po_sukcesie == "kosz" { if p.wznowione { Some(stan_zrodel(&p).unwrap_or_default()) } else { Some(stan_zrodel(&p)?) } } else { None };
            let dokoncz = |mut w: Value| {
                if let Some(s) = &przed {
                    let r = if w["inne_zrodla"] == true { blad("pliki źródłowe zostały, bo zmieniły się od czasu spakowania") } else { zrodla_do_kosza(&p, s, &w, pr) };
                    w["zrodla_usuniete"] = r.is_ok().into();
                    w["uwaga"] = json!(r.err());
                }
                let inny = std::path::absolute(&p.cel).ok().zip(w["plik"].as_str()).and_then(|(c, jest)| {
                    let c = c.display().to_string();
                    (jest != c && jest != c.clone() + ".001").then(|| format!("pod nazwą „{c}” pojawił się w międzyczasie inny plik, więc archiwum zapisano jako „{jest}”"))
                });
                if let Some(i) = inny {
                    w["uwaga"] = json!(match w["uwaga"].as_str() { Some(u) => format!("{i}; {u}"), None => i });
                }
                if w["uwaga"].is_null() {
                    w["uwaga"] = json!(obok);
                }
                w
            };
            if p.format != "szw" {
                return spakuj_obcy(&p, tmp, pr).map(dokoncz);
            }
            let spakuj = |od_nowa: bool| {
                let dziennik = if p.tmp.is_empty() { None } else {
                    let tmp = PathBuf::from(&p.tmp);
                    // dziennik, którego nie da się teraz odczytać, zatrzymuje zadanie: postęp dalej w nim jest
                    let stary = if od_nowa || !p.wznowione { None } else { Odczyt::wczytaj(&tmp, harmonogram::dpapi)?.map(Box::new) };
                    Some(Ustawienie { tmp, chron: harmonogram::dpapi, stary })
                };
                let op = pakuj::Opcje {
                    poziom: p.poziom, duplikaty: p.duplikaty, wnetrze: p.wnetrze, filtry: p.filtry, turbo: p.turbo, naprawa: p.naprawa,
                    // zaczęte archiwum ma już swoje klucze; pliku klucza mogłoby teraz nie być
                    krypto: if dziennik.as_ref().is_some_and(|d| d.stary.is_some()) { None } else { p.krypto()? },
                    ukryj_nazwy: p.ukryj_nazwy, slownik_mb: p.slownik_mb, watki: p.watki, test_po: p.test_po, czesci_mb: p.czesci_mb, dziennik, tmp: tmp.clone(), cel_byl: p.cel_byl,
                };
                pakuj::pakuj(&p.wejscia(), Path::new(&p.cel), op, pr)
            };
            let w = match spakuj(false) {
                Err(e) if p.wznowione && e.starts_with(pakuj::ZLY_POSTEP) => spakuj(true)?,
                w => w?,
            };
            pam.naucz(&p, &w, pr);
            serde_json::to_value(w).map_err(|e| e.to_string()).map(dokoncz)
        }
        "rozpakuj" | "odszyfruj" => rozpakuj_dowolne(p, pr),
        "lista" => lista(p),
        "info" => {
            if to_szw(we) { Ok(info(&Archiwum::otworz(we)?)) } else { Ok(lista(p)?["info"].take()) }
        }
        "sprawdz" => {
            if to_szw(we) {
                return rozpakuj::sprawdz(we, &p.dostep()?, pr);
            }
            pr.postep.etap("Test", obce::lista(we, p.haslo())?.iter().map(|w| w.rozmiar).sum());
            match obce::sprawdz(we, p.haslo(), &mut |n, _| { pr.postep.zrobione.store(n, std::sync::atomic::Ordering::Relaxed); pr.reg.bramka(&pr.st) }) {
                Ok(_) => Ok(json!({"stan": "dobre", "uszkodzone_fragmenty": 0, "pelny": true, "szczegoly": []})),
                Err(e) if e.starts_with("HASLO:") || e == ANULOWANO || pr.st.anulowane() => Err(e),
                Err(e) => Ok(json!({"stan": "uszkodzone", "uszkodzone_fragmenty": 0, "pelny": true, "szczegoly": [e]})),
            }
        }
        "napraw" => {
            if !to_szw(we) {
                return blad("naprawiać można tylko archiwa .szw z danymi naprawczymi");
            }
            let s = naprawa::napraw(we, Path::new(&p.cel), pr)?;
            Ok(json!({"plik": p.cel, "naprawione": s.uszkodzone, "fragmentow": s.fragmentow, "naglowek": s.naglowek_uszkodzony}))
        }
        "zamek_dodaj" | "zmien_haslo" | "zamek_usun" => {
            let d = p.dostep()?;
            let mut nd = Dostep::default();
            nd.haslo = p.nowe_haslo.clone();
            let kdf = Kdf::wybierz(&p.kdf, p.sila)?;
            pakuj::zmien_krypto(we, |k| match p.cmd.as_str() {
                "zamek_usun" => k.usun_zamek(&d, p.nr),
                "zmien_haslo" => k.zmien_haslo(&d, &nd),
                _ if !p.nowy_klucz.is_empty() => k.dodaj_zamek(&d, NowyZamek::Klucz(&publiczny(&p.nowy_klucz, &p.haslo_klucza)?)),
                _ => k.dodaj_zamek(&d, NowyZamek::Haslo { kdf, dostep: &nd }),
            }, pr)?;
            Ok(info(&Archiwum::otworz(we)?))
        }
        "klucz_nowy" => {
            let pryw = PathBuf::from(&p.prywatny).with_extension("szwklucz");
            let publ = pryw.with_extension("szwpub");
            if publ.exists() {
                return blad(format!("plik „{}” już istnieje", publ.display()));
            }
            let k = KluczPrywatny::generuj()?;
            nowy_plik(&pryw, &k.zapisz(Some(p.haslo_klucza.as_str()).filter(|h| !h.is_empty()))?)?;
            nowy_plik(&publ, &k.publiczny().zapisz())?;
            Ok(json!({"prywatny": pryw, "publiczny": publ, "odcisk": k.publiczny().odcisk()}))
        }
        "hasla_lista" => hasla::lista(),
        "hasla_dodaj" => hasla::dodaj(&p.nazwa, &p.haslo),
        "hasla_usun" => hasla::usun(&p.hid),
        "hasla_pokaz" => hasla::pokaz(&p.hid),
        "klucz_komputera" => stan_klucza(),
        "klucz_komputera_kopia" => {
            let cel = PathBuf::from(&p.prywatny).with_extension("szwklucz");
            crate::komputer::kopia(|k| nowy_plik(&cel, &k.zapisz(Some(p.haslo_klucza.as_str()).filter(|h| !h.is_empty()))?))?;
            let mut s = stan_klucza()?;
            s["prywatny"] = json!(cel);
            Ok(s)
        }
        "klucz_komputera_wczytaj" => {
            crate::komputer::dodaj(&prywatny(&p.prywatny, &p.haslo_klucza)?)?;
            stan_klucza()
        }
        "klucz_komputera_uzywaj" => {
            crate::komputer::uzywaj(&p.odcisk)?;
            stan_klucza()
        }
        "klucz_komputera_nowy" => {
            crate::komputer::nowy()?;
            stan_klucza()
        }
        "prognoza" => {
            // bez hasła i dla samego klucza nie ma zamiany hasła na klucz
            let z_haslem = !p.szyfr.is_empty() && p.bez_hasla.is_empty() && p.klucze.is_empty() && !p.kdf.is_empty();
            let kdf = if z_haslem { Some(Kdf::wybierz(&p.kdf, p.sila)?) } else { None };
            let op = prognoza::Opcje { naprawa: p.naprawa, warstwy: if p.szyfr.is_empty() { vec![] } else { czytaj_kaskade(&p.szyfr)? }, kdf, wnetrze: p.wnetrze && !p.turbo, test_po: p.test_po, slownik_mb: p.slownik_mb, turbo: p.turbo };
            if !p.cel.is_empty() {
                pr.postep.etap("Mierzę dysk", 0);
            }
            let kor = pam.korekta.lock().unwrap().clone();
            let w = prognoza::licz(&p.wejscia(), &op, &kor, pam.dysk(&p.cel), pr)?;
            let s = w.poziomy.iter().map(|x| x.srodek).collect();
            *pam.ostatnia.lock().unwrap() = Some((p.wejscie.clone(), Pamiec::klucz(p), s));
            serde_json::to_value(w).map_err(|e| e.to_string())
        }
        "skojarzenia" => serde_json::to_value(skojarzenia::stan()).map_err(|e| e.to_string()),
        "skojarz" => skojarzenia::ustaw(&p.rozszerzenia, Path::new(&p.okno_exe)).map(|_| json!({})),
        "odkojarz" => skojarzenia::cofnij().map(|_| json!({})),
        "menu" => skojarzenia::menu(p.wlacz, Path::new(&p.okno_exe)).map(|_| json!({})),
        // przed usunięciem plików; wpisy drugiej, przenośnej kopii programu zostają
        "odinstaluj" => {
            crate::przerwa::autostart(false);
            let zadan = harmonogram()?.usun_wszystkie();
            let nasze = skojarzenia::wskazuja(Path::new(&p.okno_exe));
            if nasze {
                skojarzenia::cofnij()?;
            }
            Ok(json!({"zadan": zadan?, "skojarzenia": nasze}))
        }
        "harmonogram_lista" => harmonogram()?.lista(),
        "harmonogram_zapisz" => {
            let w = serde_json::from_value(p.wpis.clone().ok_or("brak opisu zadania")?).map_err(|e| format!("nieczytelny opis zadania: {e}"))?;
            let hasla = json!({"haslo": p.haslo, "haslo_klucza": p.haslo_klucza});
            harmonogram()?.zapisz(w, if p.zachowaj_haslo { None } else { hasla.as_object().cloned() })
        }
        "harmonogram_usun" => harmonogram()?.usun(&p.hid).map(|_| json!({})),
        "harmonogram_wlacz" => harmonogram()?.wlacz(&p.hid, p.wlacz),
        "harmonogram_uruchom" => harmonogram()?.uruchom(&p.hid, |m| {
            let p: Polecenie = serde_json::from_value(Value::Object(m)).map_err(|e| format!("nieczytelne ustawienia: {e}"))?;
            wykonaj(&p, pr, pam).map_err(|e| if pr.st.anulowane() { ANULOWANO.into() } else { e })
        }),
        x => blad(format!("nieznane polecenie: {x}")),
    }
}
