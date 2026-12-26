//! Dziennik postępu pakowania: plik `<archiwum>.tmp.dz` obok powstającego archiwum. Dzięki niemu przerwane zadanie
//! (wyłączenie komputera, zanik prądu, odłączony dysk) rusza od gotowych bloków, a nie od początku.
//!
//! Zasady, na których to stoi:
//! - dziennik nigdy nie wyprzedza danych: najpierw `sync` archiwum, potem wpis o gotowych blokach;
//! - numer bloku wyznacza nonce szyfru, więc numery są rezerwowane z góry i po wznowieniu numeracja rusza za
//!   ostatnią rezerwacją. Blok zapisany, ale niezdążony do dziennika, nigdy nie dostanie drugi raz tego samego numeru;
//! - są tu klucze archiwum i nazwy plików, dlatego całość przechodzi przez ochronę Windows (DPAPI) podaną przez program.
use crate::format::{skrot, Blok, Naglowek, Plik};
use crate::pakuj::{Podsumowanie, Wejscie};
use crate::{blad, io, Wynik};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use szyfry::{Klucze, Krypto};

/// Szyfruje (`true`) albo odszyfrowuje dane kluczem konta Windows.
pub type Ochrona = fn(&[u8], bool) -> Option<Vec<u8>>;
pub type Fragment = ([u8; 32], u32, u32);
/// skrót fragmentu -> blok, przesunięcie, długość
pub type Znane = HashMap<[u8; 32], (u32, u64, u64)>;

const WERSJA: u32 = 1;
/// Tyle numerów bloków rezerwujemy naraz.
const REZERWACJA: u32 = 1024;
const MAX_RAMKA: usize = 64 << 20;
/// Wpis bez danych (rezerwacja numerów) razem z ochroną Windows jest dużo krótszy.
const MALY_WPIS: usize = 4096;
const PORCJA: usize = 4 << 20;
const FRAGMENT: usize = 40;

/// Mniejsze zadania i tak liczą się krótko.
pub const OPLACA_SIE: u64 = 64 << 20;

#[derive(Clone, Serialize, Deserialize)]
pub struct Zrodlowy {
    sciezka: PathBuf,
    rozm: u64,
    plik: Plik,
}

#[derive(Serialize, Deserialize)]
enum Rekord {
    /// bajty: klucze warstw
    Poczatek { wersja: u32, id: String, start: usize, krypto: Option<Krypto> },
    /// wolno używać numerów mniejszych od tego
    Numery(u32),
    /// gotowe bloki z liczbą fragmentów (bajty: fragmenty) i przeczytane pliki
    Postep { bloki: Vec<(u32, Blok, u32)>, pliki: Vec<Zrodlowy> },
    /// bajty: kolejna część gotowego (zaszyfrowanego) indeksu
    Indeks,
    /// dalej idą części indeksu od nowa: poprzedni zapis mógł się urwać w połowie
    PoczatekIndeksu,
    Domkniecie { nag: Naglowek, pod: Podsumowanie },
    /// tyle początkowych bajtów gotowego archiwum jest już na dysku docelowym
    Kopia(u64),
    /// od tej chwili pliki `.001`, `.002`… należą do tego zadania
    Podzial,
    /// podział się nie udał i jego części już nie ma; pod tymi nazwami może teraz leżeć cudze archiwum
    PodzialCofniety,
    Koniec(Podsumowanie),
}

pub fn sciezka(tmp: &Path) -> PathBuf {
    let mut n = tmp.as_os_str().to_os_string();
    n.push(".dz");
    n.into()
}

/// Usuwa ślady zadania, które nie będzie wznawiane.
pub fn usun(tmp: &Path) {
    obce::skasuj(tmp);
    obce::skasuj(&sciezka(tmp));
}

/// Gdzie i czym prowadzić dziennik; `stary`: odczytany dziennik przerwanego zadania.
pub struct Ustawienie {
    pub tmp: PathBuf,
    pub chron: Ochrona,
    pub stary: Option<Box<Odczyt>>,
}

// ---------- odczyt ----------

pub struct Odczyt {
    pub id: String,
    pub start: usize,
    pub krypto: Option<(Krypto, Klucze)>,
    pub numery: u32,
    pub bloki: HashMap<u32, Blok>,
    pub znane: Znane,
    pliki: HashMap<PathBuf, Zrodlowy>,
    pub domkniecie: Option<(Naglowek, Podsumowanie, Vec<u8>)>,
    pub podzial: bool,
    pub kopia: u64,
    pub koniec: Option<Podsumowanie>,
    dlugosc: u64,
    /// za ostatnim dobrym wpisem leży ucięty: rezerwacja `numery` jest większa niż zapisana w dzienniku
    uciety: bool,
}

impl Odczyt {
    /// None: nie ma dziennika albo nie da się go użyć (inne konto Windows, uszkodzenie); zadanie zaczyna się od początku.
    /// Err: pliku nie dało się teraz przeczytać (zajęty, kłopot z dyskiem). Postęp dalej tam jest, więc niczego nie wolno kasować.
    pub fn wczytaj(tmp: &Path, chron: Ochrona) -> Wynik<Option<Odczyt>> {
        let p = sciezka(tmp);
        Self::czytaj(tmp, &p, chron).map_err(|e| io("nie mogę odczytać dziennika postępu", &p, e))
    }
    fn czytaj(tmp: &Path, p: &Path, chron: Ochrona) -> std::io::Result<Option<Odczyt>> {
        // „nie ma ścieżki” zgłasza też odłączony dysk, a wtedy postęp dalej na nim jest
        let brak = |e: std::io::Error| if e.kind() == std::io::ErrorKind::NotFound && crate::dysk::dostepny(p) { Ok(None) } else { Err(e) };
        let f = match File::open(p) {
            Ok(f) => f,
            Err(e) => return brak(e),
        };
        let mut f = std::io::BufReader::with_capacity(1 << 20, f);
        let mut w: Option<Odczyt> = None;
        let mut indeks = vec![];
        let mut dl = 0u64;
        // ostatni wpis mógł zostać ucięty: liczy się wszystko do pierwszego złego
        while let Some((b, n)) = ramka(&mut f)? {
            let Some((r, bajty)) = otworz(&b, chron) else { break };
            dl += n;
            match (&mut w, r) {
                (None, Rekord::Poczatek { wersja: WERSJA, id, start, krypto }) => {
                    let krypto = match krypto {
                        Some(k) => { let Some(l) = Klucze::wczytaj(&k.warstwy, &bajty) else { return Ok(None) }; Some((k, l)) }
                        None => None,
                    };
                    w = Some(Odczyt { id, start, krypto, numery: 0, bloki: HashMap::new(), znane: HashMap::new(), pliki: HashMap::new(), domkniecie: None, podzial: false, kopia: 0, koniec: None, dlugosc: 0, uciety: false });
                }
                (None, _) => return Ok(None),
                (Some(o), Rekord::Numery(n)) => o.numery = o.numery.max(n),
                (Some(o), Rekord::Postep { bloki, pliki }) => {
                    let mut fr = bajty.chunks_exact(FRAGMENT);
                    for (nr, blok, ile) in bloki {
                        for x in fr.by_ref().take(ile as usize) {
                            let l = |i: usize| u32::from_le_bytes([x[i], x[i + 1], x[i + 2], x[i + 3]]) as u64;
                            if l(32) + l(36) > blok.rozm {
                                return Ok(None);
                            }
                            o.znane.entry(x[..32].try_into().unwrap()).or_insert((nr, l(32), l(36)));
                        }
                        o.bloki.insert(nr, blok);
                    }
                    o.pliki.extend(pliki.into_iter().map(|p| (p.sciezka.clone(), p)));
                }
                (Some(_), Rekord::Indeks) => indeks.extend_from_slice(&bajty),
                (Some(_), Rekord::PoczatekIndeksu) => indeks.clear(),
                (Some(o), Rekord::Domkniecie { nag, pod }) => {
                    let z = std::mem::take(&mut indeks);
                    if skrot(&z) == nag.indeks_skrot {
                        o.domkniecie = Some((nag, pod, z));
                    }
                }
                (Some(o), Rekord::Kopia(n)) => o.kopia = n,
                (Some(o), Rekord::Podzial) => o.podzial = true,
                (Some(o), Rekord::PodzialCofniety) => o.podzial = false,
                (Some(o), Rekord::Koniec(p)) => o.koniec = Some(p),
                (Some(_), Rekord::Poczatek { .. }) => return Ok(None),
            }
        }
        let Some(mut o) = w else { return Ok(None) };
        o.dlugosc = dl;
        if o.numery == 0 {
            return Ok(None);
        }
        if o.koniec.is_some() {
            return Ok(Some(o));
        }
        if o.krypto.is_some() {
            match koncowka(p, dl)? {
                Koncowka::Brak => {}
                // w uciętym wpisie mogła być rezerwacja numerów: następna zaczyna się za nią
                Koncowka::Ucieta => (o.numery, o.uciety) = (o.numery.saturating_add(REZERWACJA), true),
                // zły wpis w środku: nie wiadomo, które numery bloków są już zużyte, a klucz nie może zaszyfrować dwóch treści tym samym
                Koncowka::Zla => return Ok(None),
            }
        }
        // dysk mógł zgubić koniec pliku mimo potwierdzonego zapisu
        let jest = match std::fs::metadata(tmp) {
            Ok(m) => m.len(),
            Err(e) => return brak(e),
        };
        let numery = o.numery;
        o.bloki.retain(|nr, b| *nr < numery && b.poz.checked_add(b.spak).is_some_and(|k| k + o.start as u64 <= jest));
        let bloki = &o.bloki;
        o.znane.retain(|_, x| bloki.contains_key(&x.0));
        if o.domkniecie.as_ref().is_some_and(|d| d.0.indeks.0 + o.start as u64 > jest) {
            return Ok(None);
        }
        Ok(Some(o))
    }

    /// Wpis pliku, który od tamtej pory się nie zmienił i ma wszystkie bloki gotowe.
    pub fn gotowy(&self, w: &Wejscie) -> Option<Plik> {
        let z = self.ten_sam(w)?;
        z.plik.zakresy.iter().all(|x| self.bloki.contains_key(&x.0)).then(|| Plik { atrybuty: w.atrybuty, nazwa: w.nazwa.clone(), ..z.plik.clone() })
    }
    fn ten_sam(&self, w: &Wejscie) -> Option<&Zrodlowy> {
        self.pliki.get(&w.sciezka).filter(|z| z.rozm == w.rozm && z.plik.rozm == w.rozm && z.plik.czas == w.czas && z.plik.nazwa == w.nazwa)
    }
    /// Czy na dysku leży dokładnie to, co trafiło do archiwum.
    pub fn zgodne(&self, pliki: &[Wejscie]) -> bool {
        let p: Vec<_> = pliki.iter().filter(|p| !p.folder).collect();
        p.len() == self.pliki.len() && p.iter().all(|w| self.ten_sam(w).is_some())
    }
    pub fn koniec_danych(&self) -> u64 {
        self.bloki.values().map(|b| b.poz + b.spak).max().unwrap_or(0)
    }
}

enum Koncowka {
    Brak,
    Ucieta,
    Zla,
}
/// Co leży za ostatnim dobrym wpisem: nic, wpis ucięty przez zanik prądu czy uszkodzenie w środku dziennika.
fn koncowka(p: &Path, od: u64) -> std::io::Result<Koncowka> {
    let mut f = File::open(p)?;
    f.seek(SeekFrom::Start(od))?;
    let mut b = vec![];
    f.read_to_end(&mut b)?;
    if b.is_empty() {
        return Ok(Koncowka::Brak);
    }
    if b.len() < 12 || b.iter().all(|x| *x == 0) {
        return Ok(Koncowka::Ucieta);
    }
    let dl = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
    // zepsute pole długości udaje ucięty wpis. Rezerwacje numerów to małe wpisy: jeśli dalej leży choć jeden dobry, przepadło ich więcej
    let dalszy = |i: usize| {
        let (n, od) = (dl(i), i + 12);
        n > 0 && n <= MALY_WPIS && od + n <= b.len() && blake3::hash(&b[od..od + n]).as_bytes()[..8] == b[i + 4..od]
    };
    let ostatni = dl(0) <= MAX_RAMKA && dl(0) + 12 >= b.len();
    Ok(if ostatni && !(1..b.len() - 12).any(dalszy) { Koncowka::Ucieta } else { Koncowka::Zla })
}

/// Ramka: długość u32, początek BLAKE3 8 B, treść. Zwraca treść i ile bajtów zajęła; None = koniec albo zły wpis.
fn ramka(f: &mut impl Read) -> std::io::Result<Option<(Vec<u8>, u64)>> {
    let mut calosc = |b: &mut [u8]| match f.read_exact(b) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    };
    let mut n = [0u8; 12];
    if !calosc(&mut n)? {
        return Ok(None);
    }
    let dl = u32::from_le_bytes(n[..4].try_into().unwrap()) as usize;
    if dl > MAX_RAMKA {
        return Ok(None);
    }
    let mut b = vec![0; dl];
    if !calosc(&mut b)? {
        return Ok(None);
    }
    Ok((blake3::hash(&b).as_bytes()[..8] == n[4..]).then_some((b, dl as u64 + 12)))
}
fn otworz(b: &[u8], chron: Ochrona) -> Option<(Rekord, Vec<u8>)> {
    let d = zstd::stream::decode_all(&chron(b, false)?[..]).ok()?;
    let j = u32::from_le_bytes(d.get(..4)?.try_into().unwrap()) as usize;
    let r = serde_json::from_slice(d.get(4..4usize.checked_add(j)?)?).ok()?;
    Some((r, d[4 + j..].to_vec()))
}

// ---------- zapis ----------

#[derive(Default)]
struct Czeka {
    bloki: Vec<(u32, Blok, Vec<Fragment>)>,
    pliki: Vec<Zrodlowy>,
}

pub struct Zapis {
    p: PathBuf,
    chron: Ochrona,
    f: Mutex<File>,
    czeka: Mutex<Czeka>,
}

fn zamek<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Zapis {
    pub fn nowy(tmp: &Path, chron: Ochrona, id: &str, start: usize, krypto: Option<(&Krypto, &Klucze)>) -> Wynik<Zapis> {
        let p = sciezka(tmp);
        obce::zapomnij(&p);
        let f = File::create(&p).map_err(|e| io("nie mogę utworzyć", &p, e))?;
        let z = Zapis { p, chron, f: Mutex::new(f), czeka: Mutex::default() };
        let klucze = krypto.map(|k| k.1.zapisz()).unwrap_or_default();
        z.dopisz(&Rekord::Poczatek { wersja: WERSJA, id: id.into(), start, krypto: krypto.map(|k| k.0.clone()) }, &klucze)?;
        Ok(z)
    }
    /// Dopisuje za ostatnim dobrym wpisem.
    pub fn dalej(tmp: &Path, chron: Ochrona, o: &Odczyt) -> Wynik<Zapis> {
        let p = sciezka(tmp);
        let otworz = || -> std::io::Result<File> {
            let mut f = File::options().write(true).open(&p)?;
            if !o.uciety {
                f.set_len(o.dlugosc)?;
            }
            f.seek(SeekFrom::Start(o.dlugosc))?;
            Ok(f)
        };
        let f = otworz().map_err(|e| io("nie mogę otworzyć", &p, e))?;
        let z = Zapis { p, chron, f: Mutex::new(f), czeka: Mutex::default() };
        if o.uciety {
            // ucięty wpis jest jedynym śladem, że numery mogły pójść dalej: znika dopiero, gdy rezerwacja jest zapisana
            z.dopisz(&Rekord::Numery(o.numery), &[])?;
            let mut f = zamek(&z.f);
            f.stream_position().and_then(|k| f.set_len(k)).map_err(|e| io("błąd zapisu", &z.p, e))?;
        }
        Ok(z)
    }

    fn dopisz(&self, r: &Rekord, bajty: &[u8]) -> Wynik<()> {
        let j = serde_json::to_vec(r).map_err(|e| e.to_string())?;
        let mut d = Vec::with_capacity(4 + j.len() + bajty.len());
        d.extend_from_slice(&(j.len() as u32).to_le_bytes());
        d.extend_from_slice(&j);
        d.extend_from_slice(bajty);
        let z = zstd::bulk::compress(&d, 1).map_err(|e| e.to_string())?;
        let z = (self.chron)(&z, true).ok_or("Windows nie zdołał zabezpieczyć dziennika postępu")?;
        if z.len() > MAX_RAMKA {
            return blad("za duży wpis dziennika postępu");
        }
        let mut b = Vec::with_capacity(12 + z.len());
        b.extend_from_slice(&(z.len() as u32).to_le_bytes());
        b.extend_from_slice(&blake3::hash(&z).as_bytes()[..8]);
        b.extend_from_slice(&z);
        let mut f = zamek(&self.f);
        f.write_all(&b).and_then(|_| f.sync_data()).map_err(|e| io("błąd zapisu", &self.p, e))
    }

    /// Rezerwuje następne numery od `od`; wolno ich użyć dopiero po powrocie.
    pub fn rezerwuj(&self, od: u32) -> Wynik<u32> {
        let n = od.checked_add(REZERWACJA).ok_or("za dużo bloków w archiwum")?;
        self.dopisz(&Rekord::Numery(n), &[])?;
        Ok(n)
    }
    pub fn blok(&self, nr: u32, b: Blok, f: Vec<Fragment>) {
        zamek(&self.czeka).bloki.push((nr, b, f));
    }
    pub fn plik(&self, w: &Wejscie, p: &Plik) {
        zamek(&self.czeka).pliki.push(Zrodlowy { sciezka: w.sciezka.clone(), rozm: w.rozm, plik: p.clone() });
    }

    /// Utrwala to, co gotowe: najpierw dane archiwum, potem wpis o nich.
    pub fn utrwal(&self, archiwum: &File, tmp: &Path) -> Wynik<()> {
        let c = std::mem::take(&mut *zamek(&self.czeka));
        if c.bloki.is_empty() && c.pliki.is_empty() {
            return Ok(());
        }
        if !c.bloki.is_empty() {
            archiwum.sync_data().map_err(|e| io("błąd zapisu", tmp, e))?;
        }
        let (mut bloki, mut bajty) = (vec![], vec![]);
        for (nr, b, f) in c.bloki {
            bloki.push((nr, b, f.len() as u32));
            for (s, od, dl) in f {
                bajty.extend_from_slice(&s);
                bajty.extend_from_slice(&od.to_le_bytes());
                bajty.extend_from_slice(&dl.to_le_bytes());
            }
            if bajty.len() > PORCJA || bloki.len() > 10_000 {
                self.dopisz(&Rekord::Postep { bloki: std::mem::take(&mut bloki), pliki: vec![] }, &bajty)?;
                bajty.clear();
            }
        }
        // plik może wskazywać bloki, których jeszcze nie ma w dzienniku; przy odczycie rozstrzyga `gotowy`
        let mut pliki = c.pliki.into_iter();
        loop {
            // plik złożony z wielu kawałków ma długi wpis, więc liczy się także ich liczba
            let (mut porcja, mut ile) = (vec![], 0);
            while ile < 50_000 {
                let Some(p) = pliki.next() else { break };
                ile += 10 + p.plik.zakresy.len() + p.plik.przepis.len();
                porcja.push(p);
            }
            if porcja.is_empty() && bloki.is_empty() {
                return Ok(());
            }
            self.dopisz(&Rekord::Postep { bloki: std::mem::take(&mut bloki), pliki: porcja }, &bajty)?;
            bajty.clear();
        }
    }

    /// Gotowy indeks trafia tu, zanim znajdzie się w archiwum: drugi raz nie wolno go zaszyfrować tym samym kluczem.
    pub fn domkniecie(&self, nag: &Naglowek, pod: &Podsumowanie, indeks: &[u8]) -> Wynik<()> {
        self.dopisz(&Rekord::PoczatekIndeksu, &[])?;
        for c in indeks.chunks(PORCJA) {
            self.dopisz(&Rekord::Indeks, c)?;
        }
        self.dopisz(&Rekord::Domkniecie { nag: nag.clone(), pod: pod.clone() }, &[])
    }
    pub fn kopia(&self, ile: u64) -> Wynik<()> {
        self.dopisz(&Rekord::Kopia(ile), &[])
    }
    pub fn podzial(&self) -> Wynik<()> {
        self.dopisz(&Rekord::Podzial, &[])
    }
    pub fn podzial_cofniety(&self) -> Wynik<()> {
        self.dopisz(&Rekord::PodzialCofniety, &[])
    }
    pub fn koniec(&self, pod: &Podsumowanie) -> Wynik<()> {
        self.dopisz(&Rekord::Koniec(pod.clone()), &[])
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    fn chron(b: &[u8], _: bool) -> Option<Vec<u8>> {
        Some(b.to_vec())
    }
    /// Szyfrowany dziennik z rezerwacjami 1024, 2048, 3072; zwraca, gdzie kończy się każdy wpis.
    fn dziennik(tmp: &Path) -> Vec<u64> {
        let (k, klucze) = Krypto::nowe(szyfry::czytaj_kaskade("xchacha20").unwrap(), &[szyfry::NowyZamek::Otwarty]).unwrap();
        std::fs::write(tmp, [0; 100]).unwrap();
        let z = Zapis::nowy(tmp, chron, "id", 10, Some((&k, &klucze))).unwrap();
        let dl = || std::fs::metadata(sciezka(tmp)).unwrap().len();
        let mut w = vec![dl()];
        for n in 0..3 {
            z.rezerwuj(n * REZERWACJA).unwrap();
            w.push(dl());
        }
        w
    }

    #[test]
    fn numery_po_uszkodzeniu() {
        let f = std::env::temp_dir().join(format!("szw_wznow_{}", std::process::id()));
        std::fs::create_dir_all(&f).unwrap();
        let tmp = f.join("a.tmp");
        let psuj = |zmien: &dyn Fn(&mut Vec<u8>, &[u64])| {
            let k = dziennik(&tmp);
            let mut b = std::fs::read(sciezka(&tmp)).unwrap();
            zmien(&mut b, &k);
            std::fs::write(sciezka(&tmp), b).unwrap();
            Odczyt::wczytaj(&tmp, chron).unwrap()
        };
        assert_eq!(psuj(&|_, _| {}).unwrap().numery, 3 * REZERWACJA);
        // zepsuta długość drugiej rezerwacji, a trzecia dobra: nie wiadomo, które numery są zużyte
        for dl in [u32::MAX, 5000, 60 << 20] {
            assert!(psuj(&|b, k| b[k[1] as usize..][..4].copy_from_slice(&dl.to_le_bytes())).is_none(), "{dl}");
        }
        // ucięty ostatni wpis: zapas numerów, który przetrwa następne przerwanie
        for ile in [3, 15] {
            let o = psuj(&|b, k| b.truncate(k[2] as usize + ile)).unwrap();
            assert!(o.uciety && o.numery == 3 * REZERWACJA);
            drop(Zapis::dalej(&tmp, chron, &o).unwrap());
            let o = Odczyt::wczytaj(&tmp, chron).unwrap().unwrap();
            assert!(!o.uciety && o.numery == 3 * REZERWACJA);
        }
        std::fs::remove_dir_all(&f).unwrap();
        // brak pliku na działającym dysku to co innego niż brak dysku
        assert!(Odczyt::wczytaj(&tmp, chron).unwrap().is_none());
        let brak = ('D'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))).find(|p| std::fs::metadata(p).is_err()).unwrap();
        assert!(Odczyt::wczytaj(&brak.join("a.tmp"), chron).is_err());
    }
}
