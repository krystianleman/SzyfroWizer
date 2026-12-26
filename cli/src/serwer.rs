//! Tryb `serwer`: wiersze JSON na wejściu i wyjściu, wiele zadań naraz.
use crate::czas::{Czas, Probka};
use crate::kolejka;
use crate::polecenia::{tmp_na_dysku, wykonaj, Pamiec, Polecenie};
use crate::przerwa::{self, Plan, Przerwa};
use crate::trwale::{self, od_miejsca, zapisywalne, Magazyn, Powod, Stoi, Trwale, Zapisane};
use rdzen::{Praca, ANULOWANO};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Ile ciężkich zadań naraz; o podziale procesora i tak decyduje regulator.
const NARAZ: usize = 3;
/// Krótszych zadań nie ma po co zapisywać na dysku.
const KROTKIE: Duration = Duration::from_secs(2);
/// Od tylu sekund pracy warto wrócić do zadania samemu po starcie Windows, nawet po zaniku prądu.
const DLUGIE: Duration = Duration::from_secs(60);
/// Tyle działało bez awarii, więc wcześniejsze się nie liczą.
const STABILNE: Duration = Duration::from_secs(300);
/// Po tylu zanikach dysku z rzędu o wznowieniu decyduje użytkownik.
const PROBY_DYSKU: u32 = 5;
/// Tyle ostatnich wyników pamięta dla `zadania`: LLM mógł w tym czasie robić co innego.
const HISTORIA: usize = 50;

struct Zadanie {
    t: Trwale,
    praca: Praca,
    pomiar: Pomiar,
    od: Instant,
    /// ostatni ogłoszony postęp
    ostatni: Value,
}
impl Zadanie {
    fn nowe(t: Trwale, reg: &Arc<regulator::Regulator>) -> Zadanie {
        let praca = Praca::nowa(reg.clone());
        if t.pauza {
            praca.st.pauzuj();
        }
        Zadanie { t, praca, pomiar: Default::default(), od: Instant::now(), ostatni: Value::Null }
    }
    /// Przerwane zadanie zaczyna się w nowym otoczeniu: stare jest już anulowane.
    fn od_nowa(self, reg: &Arc<regulator::Regulator>) -> Zadanie {
        let mut t = self.t;
        t.p.wznowione = true;
        Zadanie { od: self.od, ..Zadanie::nowe(t, reg) }
    }
    fn do_zapisu(&self) -> bool {
        zapisywalne(&self.t.p.cmd)
    }
}
#[derive(Default)]
struct Pomiar {
    /// początek całego zadania
    start: Option<Instant>,
    czas: Czas,
    etap: String,
    kiedy: Option<Instant>,
    bylo: u64,
    szybkosc: f64,
    dysk: u64,
    cpu: u64,
}
#[derive(Default)]
struct Kolejka {
    czekaja: Vec<Zadanie>,
    trwaja: HashMap<String, Zadanie>,
    /// grupa -> ile naraz (None: jeszcze nie oceniona)
    grupy: HashMap<String, Option<usize>>,
    /// ile zadań grupy już przyszło, razem z anulowanymi
    przyszlo: HashMap<String, usize>,
    /// przerwane: czekają na dysk albo na użytkownika
    stoja: Vec<Zadanie>,
    /// anulowane bez swojego dysku: ich pliki robocze znikną, gdy wróci
    sprzatanie: Vec<Trwale>,
    /// cała praca wstrzymana, z postępem na dysku
    przerwa: Option<Przerwa>,
    /// koniec planowanej przerwy (sekundy unix), 0 = nieustalony
    wznow_o: i64,
    koniec: bool,
    /// skończone, ale jeszcze sprzątają po sobie: silnik nie może się w tym czasie zamknąć
    domykane: usize,
    /// ile ciężkich zadań dobiegło końca (anulowane się nie liczą): plan „po zadaniach” czeka, aż wzrośnie
    skonczone: u64,
    historia: VecDeque<Value>,
    /// już policzone, wynik zaraz trafi do historii
    koncza: Vec<Value>,
    /// rośnie przy każdej zmianie, którą trzeba zapisać
    wersja: u64,
}
impl Kolejka {
    fn zapamietaj(&mut self, p: &Polecenie, w: &Value) {
        self.koncza.retain(|z| z["id"] != *p.id);
        let mut z = opis_zadania(p);
        z["stan"] = if w["ok"] == true { "gotowe" } else if w["anulowane"] == true { "anulowane" } else { "blad" }.into();
        for k in ["wynik", "blad", "haslo"] {
            if w[k] != Value::Null && w[k] != false {
                z[k] = w[k].clone();
            }
        }
        self.historia.push_front(z);
        self.historia.truncate(HISTORIA);
    }
    fn licza(&self) -> bool {
        self.domykane > 0 || self.trwaja.values().any(|z| ciezkie(&z.t.p.cmd))
    }
}
#[derive(Default)]
struct Zapis {
    mag: Option<Magazyn>,
    /// zapisana wersja kolejki i ile progów czasu minęły jej zadania; None = zapisać przy najbliższej okazji
    wersja: Option<(u64, usize)>,
    uidy: HashSet<String>,
    autostart: Option<bool>,
}

pub struct Serwer {
    k: Mutex<Kolejka>,
    zmiana: Condvar,
    reg: Arc<regulator::Regulator>,
    pam: Pamiec,
    /// blokowany zawsze przed `k`
    zapis: Mutex<Zapis>,
    pub plan: Mutex<Option<Plan>>,
}

/// Panika jednego wątku nie może zatrzymać pozostałych zadań.
pub fn zamek<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

static NADAJNIK: OnceLock<mpsc::Sender<String>> = OnceLock::new();
static ZALEGA: AtomicUsize = AtomicUsize::new(0);
/// Pisze osobny wątek: okno, które przestało czytać, nie może zatrzymać zadań ani zapisu postępu.
pub fn wypisz(v: Value) {
    // liczby i tak zaraz będą nowe, a zawieszone okno nie może zapełnić pamięci
    if ZALEGA.load(Relaxed) > 500 && matches!(v["typ"].as_str(), Some("stan" | "mierniki" | "postep" | "czeka" | "prognoza")) {
        return;
    }
    let n = NADAJNIK.get_or_init(|| {
        let (n, o) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for w in o {
                let mut s = std::io::stdout().lock();
                // zamknięte okno nie przerywa zadań
                let _ = writeln!(s, "{w}").and_then(|_| s.flush());
                ZALEGA.fetch_sub(1, SeqCst);
            }
        });
        n
    });
    ZALEGA.fetch_add(1, SeqCst);
    let _ = n.send(v.to_string());
}
/// Przed końcem programu: ostatnie wiadomości mają dojść do okna, o ile ono jeszcze czyta.
pub fn dopisz_reszte() {
    let kon = Instant::now() + Duration::from_secs(3);
    while ZALEGA.load(SeqCst) > 0 && Instant::now() < kon {
        std::thread::sleep(Duration::from_millis(5));
    }
}

const BRAK_DYSKU: &str = "dysk z plikami tego zadania jest niedostępny (os error 1167)";

pub fn ciezkie(c: &str) -> bool {
    matches!(c, "spakuj" | "zaszyfruj" | "rozpakuj" | "odszyfruj" | "sprawdz" | "napraw" | "zamek_dodaj" | "zamek_usun" | "zmien_haslo" | "harmonogram_uruchom")
}

pub fn wynik_json(id: &str, w: Result<Value, String>) -> Value {
    match w {
        Ok(v) => json!({"typ": "koniec", "id": id, "ok": true, "wynik": v}),
        Err(e) => {
            let anul = e.contains(ANULOWANO);
            let haslo = e.starts_with("HASLO:");
            let e = e.trim_start_matches("HASLO:").trim();
            json!({"typ": "koniec", "id": id, "ok": false, "blad": if anul { "anulowano" } else { e }, "haslo": haslo, "anulowane": anul})
        }
    }
}

impl Serwer {
    /// Uruchamia czekające zadania, na które jest miejsce.
    fn planuj(self: &Arc<Self>) {
        let mut k = zamek(&self.k);
        if k.przerwa.is_some() {
            return;
        }
        let mut i = 0;
        while i < k.czekaja.len() {
            let g = k.czekaja[i].t.p.grupa.clone();
            let limit_g = if g.is_empty() { Some(usize::MAX) } else { k.grupy.get(&g).copied().flatten() };
            let w_grupie = k.trwaja.values().filter(|z| !g.is_empty() && z.t.p.grupa == g).count();
            let limit = limit_g.filter(|n| *n < 64).unwrap_or(0).max(NARAZ);
            if limit_g.is_none_or(|n| w_grupie >= n) || k.trwaja.len() >= limit {
                i += 1;
                continue;
            }
            let z = k.czekaja.remove(i);
            let (t, praca) = (z.t.clone(), z.praca.clone());
            k.trwaja.insert(t.p.id.clone(), z);
            k.wersja += 1;
            let s = self.clone();
            std::thread::spawn(move || {
                let w = s.z_dyskami(&t, &praca);
                s.zakoncz(&t.p.id, w);
                zamek(&s.k).domykane -= 1;
                s.planuj();
                s.zmiana.notify_all();
            });
        }
    }
    /// Zadanie rusza tylko na tych samych dyskach, na których je zaczęto. Err zawiera kod „urządzenia nie ma”.
    fn z_dyskami(&self, t: &Trwale, praca: &Praca) -> Result<Value, String> {
        if !zapisywalne(&t.p.cmd) {
            return self.wykonaj(&t.p, praca);
        }
        if t.dyski.is_empty() {
            let (mut p, mut obok) = (t.p.clone(), None);
            if !p.wznowione {
                // zwykle zapisany już przy przyjęciu zadania; bez niego jest tylko lista po starszej wersji
                if p.cel_byl.is_none() && !p.tmp.is_empty() {
                    p.cel_byl = Some(rdzen::pakuj::stan_celu(Path::new(&p.cel)));
                }
                match tmp_na_dysku(&p) {
                    Ok(Some(f)) => p.tmp = f.to_string_lossy().into_owned(),
                    Ok(None) => {}
                    Err(e) => {
                        dziennik::wpis("UWAGA", &format!("{}: {e}", nazwa_zadania(&p)));
                        obok = Some(e);
                    }
                }
            }
            let d = trwale::dyski(&p);
            let mut k = zamek(&self.k);
            if let Some(z) = k.trwaja.get_mut(&p.id) {
                (z.t.dyski, z.t.p.tmp, z.t.p.cel_byl) = (d, p.tmp.clone(), p.cel_byl);
            }
            k.wersja += 1;
            drop(k);
            // zanim powstanie plik na innym dysku, lista zadań musi wiedzieć, gdzie go szukać
            self.utrwal();
            return self.wykonaj(&p, praca).map(|mut w| {
                if let Some(o) = obok {
                    w["uwaga"] = json!(w["uwaga"].as_str().map_or(o.clone(), |u| format!("{u}; {o}")));
                }
                w
            });
        } else if !trwale::dyski_wrocily(&t.dyski) {
            return Err(BRAK_DYSKU.into());
        }
        self.wykonaj(&t.p, praca)
    }

    /// Wynik ciężkiego zadania: koniec, przerwa w całej pracy albo postój do czasu, gdy wróci dysk lub zdecyduje użytkownik.
    fn zakoncz(self: &Arc<Self>, id: &str, w: Result<Value, String>) {
        let mut k = zamek(&self.k);
        k.domykane += 1; // zdejmuje to wątek zadania
        let Some(mut z) = k.trwaja.remove(id) else { return };
        k.wersja += 1;
        if let (Err(e), true) = (&w, z.do_zapisu()) {
            if z.praca.st.zawieszone() {
                let v = json!({"typ": "zawieszone", "id": id, "od_miejsca": od_miejsca(&z.t.p)});
                k.czekaja.insert(0, z.od_nowa(&self.reg));
                drop(k);
                self.zmiana.notify_all();
                return wypisz(v);
            }
            if z.pomiar.start.is_some_and(|s| s.elapsed() > DLUGIE) {
                z.t.proby_dysku = 0;
            }
            let powod = if obce::dysk_zniknal(e) {
                z.t.proby_dysku += (e != BRAK_DYSKU) as u32;
                Some(if z.t.proby_dysku < PROBY_DYSKU { Powod::Dysk } else { Powod::Blad })
            } else if obce::brak_miejsca(e) {
                Some(Powod::Miejsce)
            } else if !z.t.p.tmp.is_empty() && rdzen::wznow::sciezka(Path::new(&z.t.p.tmp)).exists() {
                Some(Powod::Blad)
            } else {
                None
            };
            if let Some(powod) = powod.filter(|_| !z.praca.st.anulowane()) {
                let (p, praca) = (z.t.p.clone(), z.praca.clone());
                let mut z = z.od_nowa(&self.reg);
                z.t.stoi = Some(Stoi { powod, blad: e.clone() });
                let v = stoi_json(&z.t);
                k.stoja.push(z);
                drop(k);
                self.utrwal();
                wypisz(v);
                // na końcu: pytanie o stan martwego dysku sieciowego potrafi trwać
                return dziennik::wpis("BŁĄD", &format!("{}\nzadanie przerwane, można je wznowić", opis_bledu(&p, &praca, e)));
            }
        }
        let mut konczy = opis_zadania(&z.t.p);
        (konczy["stan"], konczy["etap"]) = ("trwa".into(), "Kończę".into());
        k.koncza.push(konczy);
        drop(k);
        if w.is_ok() { self.posprzataj(&z.t, true) } else { self.porzuc_zadanie(&z.t) }
        let w = if w.is_err() && z.praca.st.zawieszone() { Err("to zadanie nie umie się wznowić, więc zostało przerwane razem z całą pracą; uruchom je jeszcze raz".into()) } else { w };
        let v = wynik_json(id, w.clone());
        zamek(&self.k).zapamietaj(&z.t.p, &v);
        wypisz(v);
        zapisz_wynik(&z.t.p, &z.praca, &w);
        // pytanie o hasło to jeszcze nie koniec pracy
        if !z.praca.st.anulowane() && !w.as_ref().is_err_and(|e| e.starts_with("HASLO:")) {
            zamek(&self.k).skonczone += 1;
        }
    }

    /// Po zadaniu, do którego nikt już nie wróci: najpierw znika z listy na dysku, potem jego pliki robocze.
    fn posprzataj(&self, t: &Trwale, udane: bool) {
        if zamek(&self.zapis).uidy.contains(&t.uid) {
            self.utrwal();
        }
        if !t.p.tmp.is_empty() {
            let tmp = Path::new(&t.p.tmp);
            if udane { obce::skasuj(&rdzen::wznow::sciezka(tmp)) } else { rdzen::pakuj::porzuc(tmp, Path::new(&t.p.cel), harmonogram::dpapi) }
            if let (false, Some(w)) = (udane, t.p.wznowienie()) {
                [tmp, Path::new(&t.p.cel)].iter().filter_map(|p| p.parent()).for_each(|f| w.sprzatnij(f));
            }
        } else if let (false, Some(w)) = (udane, t.p.wznowienie()) {
            w.sprzatnij(Path::new(&t.p.cel));
        }
    }
    /// Zadanie anulowane albo nieudane. Gdy nie ma dysku z jego plikami roboczymi, sprzątanie czeka na liście, także po zamknięciu programu.
    fn porzuc_zadanie(&self, t: &Trwale) {
        let korzen = |p: &Path| p.ancestors().last().map(|k| k.to_string_lossy().to_lowercase());
        let nasze: Vec<_> = [&t.p.tmp, &t.p.cel].into_iter().filter(|s| !s.is_empty()).map(|s| korzen(Path::new(s))).collect();
        // dyski ze źródłami nie mają tu nic do rzeczy, a mogą już nie wrócić
        let dyski: Vec<_> = t.dyski.iter().filter(|d| nasze.contains(&korzen(&d.0))).cloned().collect();
        let sa = trwale::dyski_wrocily(&dyski);
        // pliki tymczasowe rozpakowania leżą też w podfolderach: szuka ich wątek pilnujący dysków
        let glebiej = matches!(t.p.cmd.as_str(), "rozpakuj" | "odszyfruj") && t.p.wznowione;
        if !sa || glebiej {
            let mut pidy = t.p.pidy.clone();
            pidy.push(std::process::id());
            let q = Polecenie { cmd: t.p.cmd.clone(), tmp: t.p.tmp.clone(), cel: t.p.cel.clone(), pidy, wznowione: true, ..Default::default() };
            let mut k = zamek(&self.k);
            k.sprzatanie.push(Trwale { uid: t.uid.clone(), dyski, p: q, ..Default::default() });
            k.wersja += 1;
            drop(k);
            self.utrwal();
        }
        if sa {
            self.posprzataj(t, false);
        }
    }
    fn wykonaj(&self, p: &Polecenie, praca: &Praca) -> Result<Value, String> {
        let w = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wykonaj(p, praca, &self.pam)));
        let w = w.unwrap_or_else(|_| Err("wewnętrzny błąd programu".into()));
        if w.is_err() && praca.st.anulowane() {
            return Err(ANULOWANO.into());
        }
        // odłączony dysk bywa zgłaszany jako zwykły brak ścieżki
        w.map_err(|e| if zapisywalne(&p.cmd) { rdzen::dysk::oznacz(e, &p.wejscie.iter().chain([&p.archiwum, &p.cel, &p.tmp]).filter(|s| !s.is_empty()).map(Into::into).collect::<Vec<_>>()) } else { e })
    }

    fn ocen_grupe(self: &Arc<Self>, g: String, zad: Vec<Polecenie>) {
        let s = self.clone();
        std::thread::spawn(move || {
            let talerz = zad.iter().any(|p| rdzen::dysk::talerzowy(Path::new(&p.archiwum)) || rdzen::dysk::talerzowy(Path::new(&p.cel)));
            let koszty: Vec<_> = std::thread::scope(|sc| {
                let w: Vec<_> = zad.iter().map(|p| sc.spawn(move || kolejka::koszt(p, talerz))).collect();
                w.into_iter().map(|h| h.join().unwrap_or(kolejka::Koszt { cpu: 0.0, watki: 1.0, dysk: 0.0, ram: 0 })).collect()
            });
            // wątki SMT liczą się za część rdzenia
            let d = kolejka::wybierz(&koszty, s.reg.watki() as f64 * 0.65, s.reg.stan().ram_budzet, talerz);
            wypisz(json!({"typ": "kolejka", "grupa": g, "tryb": if d.naraz > 1 { "rownolegle" } else { "po_kolei" }, "naraz": d.naraz,
                "czas": d.czas, "czas_drugi": d.drugi, "powod": d.powod}));
            zamek(&s.k).grupy.insert(g, Some(d.naraz));
            s.planuj();
        });
    }

    fn przyjmij(self: &Arc<Self>, mut p: Polecenie) {
        // te pola należą do serwera
        (p.tmp, p.wznowione, p.pidy, p.cel_byl) = (String::new(), false, vec![], None);
        if !ciezkie(&p.cmd) {
            let praca = Praca::nowa(self.reg.clone());
            // zapytania i ustawienia poza kolejką; prognozę można anulować przez id
            let s = self.clone();
            let t = Trwale { p: Polecenie { grupa: String::new(), ..p.clone() }, ..Default::default() };
            zamek(&s.k).trwaja.insert(format!("?{}", p.id), Zadanie { praca: praca.clone(), ..Zadanie::nowe(t, &self.reg) });
            std::thread::spawn(move || {
                let w = s.wykonaj(&p, &praca);
                zapisz_wynik(&p, &praca, &w);
                let v = wynik_json(&p.id, w);
                let mut k = zamek(&s.k);
                k.trwaja.remove(&format!("?{}", p.id));
                if p.cmd == "prognoza" {
                    k.zapamietaj(&p, &v);
                }
                drop(k);
                wypisz(v);
                s.planuj();
                s.zmiana.notify_all();
            });
            return;
        }
        if matches!(p.cmd.as_str(), "spakuj" | "zaszyfruj") && !p.cel.is_empty() {
            if let Ok(c) = std::path::absolute(&p.cel) {
                p.tmp = rdzen::pakuj::tymczasowy(&c).to_string_lossy().into_owned();
                // stan z chwili zlecenia: plik, który pojawi się, gdy zadanie czeka w kolejce, jest cudzy
                p.cel_byl = Some(rdzen::pakuj::stan_celu(&c));
            }
        }
        self.wstaw(Zadanie::nowe(Trwale { uid: trwale::nowy_uid(), p, ..Default::default() }, &self.reg));
    }
    fn wstaw(self: &Arc<Self>, z: Zadanie) {
        let (g, grupa_ile) = (z.t.p.grupa.clone(), z.t.p.grupa_ile);
        let mut k = zamek(&self.k);
        k.czekaja.push(z);
        k.wersja += 1;
        let mut ocen = None;
        if !g.is_empty() && !k.grupy.get(&g).is_some_and(|x| x.is_some()) {
            k.grupy.insert(g.clone(), None);
            let ile = k.przyszlo.entry(g.clone()).or_default();
            *ile += 1;
            let komplet = *ile >= grupa_ile;
            let zad: Vec<Polecenie> = k.czekaja.iter().filter(|z| z.t.p.grupa == g).map(|z| z.t.p.clone()).collect();
            if komplet {
                ocen = Some(zad);
            }
        }
        drop(k);
        match ocen {
            Some(z) => self.ocen_grupe(g, z),
            None => self.planuj(),
        }
    }

    fn steruj(self: &Arc<Self>, p: &Polecenie) {
        let mut k = zamek(&self.k);
        k.wersja += 1;
        if p.cmd == "kolejnosc" {
            k.czekaja.sort_by_key(|z| p.ids.iter().position(|i| *i == z.t.p.id).unwrap_or(usize::MAX));
            return;
        }
        if p.cmd == "wznow" {
            if let Some(i) = k.stoja.iter().position(|z| z.t.p.id == p.id) {
                let uid = k.stoja[i].t.uid.clone();
                drop(k);
                return self.podejmij(&uid, true);
            }
        }
        let Kolejka { trwaja, czekaja, .. } = &mut *k;
        let liczy = if trwaja.contains_key(&p.id) { p.id.clone() } else { format!("?{}", p.id) };
        if let Some(z) = trwaja.get_mut(&liczy).or_else(|| czekaja.iter_mut().find(|z| z.t.p.id == p.id)) {
            match p.cmd.as_str() {
                "pauza" => z.praca.st.pauzuj(),
                "wznow" => z.praca.st.wznow(),
                _ => z.praca.st.anuluj(),
            }
            z.t.pauza = p.cmd == "pauza";
        }
        if p.cmd != "anuluj" {
            return;
        }
        let z = match (k.czekaja.iter().position(|z| z.t.p.id == p.id), k.stoja.iter().position(|z| z.t.p.id == p.id)) {
            (Some(i), _) => k.czekaja.remove(i),
            (_, Some(i)) => k.stoja.remove(i),
            _ => return,
        };
        drop(k);
        self.porzuc_zadanie(&z.t);
        let v = wynik_json(&p.id, Err(ANULOWANO.into()));
        zamek(&self.k).zapamietaj(&z.t.p, &v);
        wypisz(v);
        self.zmiana.notify_all();
    }

    /// Przerwane zadanie wraca do kolejki. `sam`: poprosił o to użytkownik, więc liczniki awarii zaczynają się od nowa.
    fn podejmij(self: &Arc<Self>, uid: &str, sam: bool) {
        obce::usun_zalegle();
        // z listy do listy pod jedną blokadą: zadanie musi być zawsze widoczne dla „Anuluj” i dla zapisu na dysku
        let mut k = zamek(&self.k);
        let Some(i) = k.stoja.iter().position(|z| z.t.uid == uid) else { return };
        let mut z = k.stoja.remove(i);
        z.t.stoi = None;
        z.t.p.grupa.clear();
        if sam {
            (z.t.proby, z.t.proby_dysku, z.t.pauza) = (0, 0, false);
            z.praca.st.wznow();
            // użytkownik mógł przepiąć dysk pod tę samą literę świadomie
            z.t.dyski.clear();
        }
        wypisz(json!({"typ": "podjete", "id": z.t.p.id, "pauza": z.t.pauza}));
        k.czekaja.push(z);
        k.wersja += 1;
        drop(k);
        self.planuj();
    }

    // ---------- zapis na dysku i przerwy ----------

    /// Zapisuje listę zadań, jeśli coś się w niej zmieniło.
    pub fn utrwal(&self) {
        self.zapisz(&mut zamek(&self.zapis));
    }
    fn zapisz(&self, m: &mut Zapis) {
        let k = zamek(&self.k);
        let liczone = |x: &Zadanie, ile: Duration| x.pomiar.start.is_some_and(|s| s.elapsed() > ile);
        let progi = k.trwaja.values().map(|x| (x.od.elapsed() >= KROTKIE) as usize + liczone(x, DLUGIE) as usize + liczone(x, STABILNE) as usize).sum::<usize>() + k.czekaja.iter().filter(|x| x.od.elapsed() >= KROTKIE).count();
        let wersja = Some((k.wersja, progi));
        if m.wersja == wersja {
            return;
        }
        let (mut z, mut autostart) = (Zapisane { wznow_o: if k.przerwa == Some(Przerwa::Plan) { k.wznow_o } else { 0 }, sprzatanie: k.sprzatanie.clone(), ..Default::default() }, false);
        let ja = std::process::id();
        for (x, trwa) in k.trwaja.values().map(|x| (x, true)).chain(k.czekaja.iter().chain(&k.stoja).map(|x| (x, false))) {
            if !x.do_zapisu() {
                continue;
            }
            // przerwa przed wyłączeniem komputera nie czeka, aż zadanie się zestarzeje
            if x.od.elapsed() < KROTKIE && !x.t.p.wznowione && k.przerwa.is_none() && !m.uidy.contains(&x.t.uid) {
                continue;
            }
            let mut t = x.t.clone();
            t.trwa = trwa;
            if !t.p.pidy.contains(&ja) {
                t.p.pidy.push(ja);
            }
            if trwa && liczone(x, STABILNE) {
                t.proby = 0;
            }
            autostart |= t.stoi.as_ref().is_none_or(|s| s.powod == Powod::Dysk) && (k.przerwa.is_some() || t.p.wznowione || trwa && liczone(x, DLUGIE));
            z.zadania.push(t);
        }
        drop(k);
        if m.mag.is_none() && !(z.zadania.is_empty() && z.sprzatanie.is_empty()) {
            match Magazyn::nowy() {
                Ok(x) => m.mag = Some(x),
                Err(e) => return dziennik::wpis("BŁĄD", &e),
            }
        }
        if let Some(x) = &m.mag {
            if let Err(e) = x.zapisz(&z) {
                return dziennik::wpis("BŁĄD", &e);
            }
        }
        m.uidy = z.zadania.into_iter().map(|t| t.uid).collect();
        m.wersja = wersja;
        // potrzebny wpis odnawiam przy każdym zapisie, bo mógł go usunąć drugi silnik, który skończył swoją pracę
        if autostart || m.autostart == Some(true) {
            if autostart || !m.mag.as_ref().is_some_and(|x| x.sa_cudze()) {
                przerwa::autostart(autostart);
            }
            m.autostart = Some(autostart);
        }
    }

    /// Podejmuje zadania po silniku, który już nie działa.
    fn przejmij(self: &Arc<Self>) {
        let mut m = zamek(&self.zapis);
        if m.mag.is_none() {
            match Magazyn::nowy() {
                Ok(x) => m.mag = Some(x),
                Err(e) => {
                    wypisz(json!({"typ": "przejete", "zadania": []}));
                    return dziennik::wpis("BŁĄD", &e);
                }
            }
        }
        let (mut ruszaja, mut opis) = (vec![], vec![]);
        let mag = m.mag.take().unwrap();
        let w = mag.porzucone(|s| {
            let mut zad = s.zadania;
            for t in &mut zad {
                t.p.id = format!("w{}", t.uid);
                if t.trwa {
                    dziennik::wpis("UWAGA", &format!("program zakończył się w trakcie zadania, wracam do niego: {}", nazwa_zadania(&t.p)));
                    (t.p.wznowione, t.trwa, t.proby) = (true, false, t.proby + 1);
                    if t.proby >= trwale::NAJWIECEJ_PROB && t.stoi.is_none() {
                        t.stoi = Some(Stoi { powod: Powod::Awarie, blad: "program kilka razy z rzędu zakończył się w trakcie tego zadania".into() });
                    }
                }
            }
            let mut k = zamek(&self.k);
            k.sprzatanie.extend(s.sprzatanie.iter().cloned());
            if s.wznow_o > przerwa::unix() && k.przerwa.is_none() {
                (k.przerwa, k.wznow_o) = (Some(Przerwa::Plan), s.wznow_o);
            }
            for i in 0..zad.len() {
                let mut t = zad[i].clone();
                if !t.p.grupa.is_empty() {
                    t.p.grupa_ile = zad.iter().filter(|x| x.p.grupa == t.p.grupa && x.stoi.is_none()).count();
                    t.p.grupa.insert(0, 'w');
                }
                let stoi = t.stoi.is_some();
                opis.push(zadanie_json(&t));
                let z = Zadanie::nowe(t, &self.reg);
                if stoi { k.stoja.push(z) } else { ruszaja.push(z) }
            }
            k.wersja += 1;
            drop(k);
            // do chwili wstawienia do kolejki zapisuje je tylko ten spis
            let mut razem = Zapisane { zadania: zad, wznow_o: s.wznow_o, sprzatanie: s.sprzatanie };
            razem.zadania.iter_mut().for_each(|t| t.p.pidy.push(std::process::id()));
            m.uidy.extend(razem.zadania.iter().map(|t| t.uid.clone()));
            mag.zapisz(&razem)
        });
        m.mag = Some(mag);
        m.wersja = None;
        wypisz(json!({"typ": "przejete", "zadania": opis}));
        for z in ruszaja {
            self.wstaw(z);
        }
        drop(m);
        match w {
            Ok(zle) => {
                zle.iter().for_each(|p| dziennik::wpis("BŁĄD", &format!("nieczytelna lista zadań: {}", p.display())));
                if !zle.is_empty() {
                    wypisz(json!({"typ": "blad", "blad": "Windows nie odczytał listy przerwanych zadań, więc nie wracają do kolejki. Spróbuję znowu przy następnym uruchomieniu programu."}));
                }
            }
            Err(e) => dziennik::wpis("BŁĄD", &e),
        }
        let k = zamek(&self.k);
        if let Some(p) = k.przerwa {
            wypisz(json!({"typ": "przerwa", "trwa": true, "powod": p, "wznow_o": k.wznow_o}));
        }
    }

    /// Odpowiedź na `zadania`: wszystko, co trwa, czeka albo stoi, ostatnie wyniki, przerwa i plan. Bez haseł.
    fn spis(&self) -> Value {
        let plan = zamek(&self.plan).as_ref().map(Plan::json);
        let k = zamek(&self.k);
        let mut z: Vec<(Instant, Value)> = vec![];
        for x in k.trwaja.values().filter(|x| ciezkie(&x.t.p.cmd) || x.t.p.cmd == "prognoza") {
            let mut v = opis_zadania(&x.t.p);
            let po = &x.praca.postep;
            let (zr, wsz) = (po.zrobione.load(Relaxed), po.wszystko.load(Relaxed));
            v["stan"] = if x.t.pauza { "pauza" } else { "trwa" }.into();
            v["etap"] = po.opis().0.into();
            if wsz > 0 {
                (v["zrobione"], v["wszystko"], v["procent"]) = (zr.into(), wsz.into(), (zr.min(wsz) * 100 / wsz).into());
            }
            for (skad, dokad) in [("szybkosc", "bajtow_na_s"), ("trwa", "trwa_s"), ("zostalo", "zostalo_s"), ("powod", "powod")] {
                if let Some(l) = x.ostatni[skad].as_f64() {
                    v[dokad] = (l.round() as i64).into();
                } else if let Some(t) = x.ostatni[skad].as_str() {
                    v[dokad] = t.into();
                }
            }
            z.push((x.od, v));
        }
        for x in &k.czekaja {
            let mut v = opis_zadania(&x.t.p);
            v["stan"] = if x.t.pauza { "pauza" } else { "czeka" }.into();
            z.push((x.od, v));
        }
        for x in &k.stoja {
            let mut v = opis_zadania(&x.t.p);
            v["stan"] = "przerwane".into();
            if let Some(s) = &x.t.stoi {
                (v["powod"], v["blad"], v["od_miejsca"]) = (json!(s.powod), s.blad.trim_start_matches("HASLO:").trim().into(), od_miejsca(&x.t.p).into());
            }
            z.push((x.od, v));
        }
        z.sort_by_key(|x| x.0);
        let mut zadania: Vec<Value> = z.into_iter().map(|x| x.1).collect();
        zadania.extend(k.koncza.iter().cloned());
        json!({"zadania": zadania, "skonczone": k.historia, "plan": plan, "przerwa": k.przerwa.map(|p| json!({"powod": p, "wznow_o": k.wznow_o}))})
    }

    /// Wstrzymuje całą pracę z zachowaniem postępu. Nie czeka, aż zadania staną: od tego jest `czekaj_na_zapis`.
    pub fn przerwij(&self, powod: Przerwa, wznow_o: i64) {
        let mut k = zamek(&self.k);
        if k.przerwa.is_none() {
            (k.przerwa, k.wznow_o) = (Some(powod), wznow_o);
            k.wersja += 1;
            wypisz(json!({"typ": "przerwa", "trwa": true, "powod": powod, "wznow_o": wznow_o}));
        } else if powod == Przerwa::Plan && wznow_o > 0 && matches!(k.przerwa, Some(Przerwa::Reczna | Przerwa::Plan)) {
            // przerwa już trwa, a użytkownik dołożył jej godzinę końca
            (k.przerwa, k.wznow_o) = (Some(powod), wznow_o);
            k.wersja += 1;
            wypisz(json!({"typ": "przerwa", "trwa": true, "powod": powod, "wznow_o": wznow_o}));
        }
        for z in k.trwaja.values().filter(|z| ciezkie(&z.t.p.cmd)) {
            z.praca.st.zawies();
        }
    }
    /// Czeka, aż wszystkie zadania staną, i zapisuje je na dysku. false = nie zdążyły albo ktoś zakończył przerwę.
    pub fn czekaj_na_zapis(&self, ile: Duration) -> bool {
        let k = zamek(&self.k);
        let (k, t) = self.zmiana.wait_timeout_while(k, ile, |k| k.licza() && k.przerwa.is_some()).unwrap_or_else(|e| e.into_inner());
        let trwa = k.przerwa.is_some();
        drop(k);
        self.utrwal();
        trwa && !t.timed_out()
    }
    /// Koniec przerwy; `tylko`: pod warunkiem, że trwa z tego powodu.
    pub fn wznow_wszystko(self: &Arc<Self>, tylko: Option<Przerwa>) {
        let mut k = zamek(&self.k);
        if k.przerwa.is_none() || tylko.is_some_and(|t| k.przerwa != Some(t)) {
            return;
        }
        (k.przerwa, k.wznow_o) = (None, 0);
        k.wersja += 1;
        drop(k);
        // najpierw ten, kto czeka na zapis: za chwilę zadania znowu będą się liczyć
        self.zmiana.notify_all();
        wypisz(json!({"typ": "przerwa", "trwa": false}));
        self.planuj();
        self.zmiana.notify_all();
    }
    pub fn stan_przerwy(&self) -> (Option<Przerwa>, i64) {
        let k = zamek(&self.k);
        (k.przerwa, k.wznow_o)
    }
    /// Czy nie ma już czego liczyć (zadania czekające na dysk się nie liczą).
    pub fn bezczynny(&self) -> bool {
        let k = zamek(&self.k);
        !k.licza() && k.czekaja.is_empty()
    }

    pub fn inne_pracuja(&self) -> bool {
        trwale::inne_pracuja(zamek(&self.zapis).mag.as_ref())
    }
    pub fn skonczone(&self) -> u64 {
        zamek(&self.k).skonczone
    }

    /// Zadania, których dysk wrócił, ruszają same.
    fn pilnuj_dyskow(self: &Arc<Self>) {
        let mut widziane: HashSet<String> = HashSet::new();
        loop {
            std::thread::sleep(Duration::from_secs(2));
            obce::usun_zalegle();
            let k = zamek(&self.k);
            let lista: Vec<Trwale> = if k.koniec || k.przerwa.is_some() { vec![] } else { k.stoja.iter().filter(|z| z.t.stoi.as_ref().is_some_and(|s| s.powod == Powod::Dysk)).map(|z| z.t.clone()).collect() };
            let sprzatanie = if k.koniec { vec![] } else { k.sprzatanie.clone() };
            drop(k);
            for t in sprzatanie.iter().filter(|t| trwale::dyski_wrocily(&t.dyski)) {
                self.posprzataj(t, false);
                if let Some(w) = t.p.wznowienie().filter(|_| t.p.tmp.is_empty()) {
                    w.sprzatnij_glebiej(Path::new(&t.p.cel));
                }
                let mut k = zamek(&self.k);
                k.sprzatanie.retain(|x| x.uid != t.uid);
                k.wersja += 1;
            }
            let sa: HashSet<String> = lista.into_iter().filter(|t| trwale::dyski_wrocily(&t.dyski)).map(|t| t.uid).collect();
            // dwa odczyty z rzędu: świeżo podłączony dysk potrafi jeszcze na chwilę zniknąć
            for uid in sa.intersection(&widziane) {
                self.podejmij(uid, false);
            }
            widziane = sa;
        }
    }

    fn raportuj(&self, nr: u64) {
        if nr % 2 == 0 {
            if let Ok(mut v) = serde_json::to_value(self.reg.stan()) {
                v["typ"] = "stan".into();
                wypisz(v);
            }
        }
        let stan = self.reg.stan();
        let mut wiersze = vec![];
        let mut k = zamek(&self.k);
        for z in k.trwaja.values_mut().filter(|z| ciezkie(&z.t.p.cmd)) {
            z.ostatni = postep(z, &stan);
            wiersze.push(z.ostatni.clone());
        }
        for z in k.trwaja.values().filter(|z| z.t.p.cmd == "prognoza") {
            let po = &z.praca.postep;
            wiersze.push(json!({"typ": "prognoza", "id": z.t.p.id, "etap": po.opis().0, "zrobione": po.zrobione.load(Relaxed), "wszystko": po.wszystko.load(Relaxed)}));
        }
        if nr % 4 == 0 {
            for z in &k.czekaja {
                let powod = match k.grupy.get(&z.t.p.grupa) {
                    _ if k.przerwa.is_some() && od_miejsca(&z.t.p) => "praca przerwana, postęp jest zapisany",
                    _ if k.przerwa.is_some() => "praca przerwana, to zadanie zacznie się od początku",
                    Some(None) => "oceniam najszybszą kolejność",
                    Some(Some(1)) => "czeka na poprzednie archiwum",
                    _ => "czeka w kolejce",
                };
                wiersze.push(json!({"typ": "czeka", "id": z.t.p.id, "powod": powod}));
            }
        }
        // pod blokadą: spóźniony postęp zadania, które właśnie stanęło, wyglądałby w oknie jak dalsza praca
        wiersze.into_iter().for_each(wypisz);
    }
}

/// Co LLM widzi o zadaniu. `nr`: numer sprzed ponownego uruchomienia programu albo podania hasła w oknie.
fn opis_zadania(p: &Polecenie) -> Value {
    let k = p.karta.as_ref().unwrap_or(&Value::Null);
    let nr = if k["api"].is_string() { &k["api"] } else { &k["nr"] };
    let mut v = json!({"id": p.id, "cmd": p.cmd});
    if nr.as_str().is_some_and(|n| n != p.id) {
        v["nr"] = nr.clone();
    }
    for (k, s) in [("archiwum", &p.archiwum), ("cel", &p.cel)] {
        if !s.is_empty() {
            v[k] = s.as_str().into();
        }
    }
    v
}
pub fn nazwa_zadania(p: &Polecenie) -> String {
    let skad = if p.archiwum.is_empty() { p.wejscie.first().map_or("", |s| s.as_str()) } else { &p.archiwum };
    let ile = if p.wejscie.len() > 1 { format!(" i {} innych", p.wejscie.len() - 1) } else { String::new() };
    format!("{} „{skad}”{ile}{}", p.cmd, if p.cel.is_empty() { String::new() } else { format!(" → „{}”", p.cel) })
}
/// Wszystko, co pomaga znaleźć przyczynę: co, gdzie, na jakim etapie, kod Windows i stan dysków. Bez haseł i kluczy.
fn opis_bledu(p: &Polecenie, pr: &Praca, blad: &str) -> String {
    let (etap, plik) = pr.postep.opis();
    let mut w = format!("{}\n{blad}", nazwa_zadania(p));
    if !etap.is_empty() {
        w += &format!("\netap: {etap}, {} z {} bajtów{}", pr.postep.zrobione.load(Relaxed), pr.postep.wszystko.load(Relaxed), if plik.is_empty() { plik } else { format!(", plik „{plik}”") });
    }
    if let Some(k) = obce::kod_windows(blad) {
        w += &format!("\nkod Windows {k}: {}", std::io::Error::from_raw_os_error(k));
    }
    if matches!(p.cmd.as_str(), "spakuj" | "zaszyfruj") {
        w += &format!("\nformat {}, poziom {}, szyfr {}, części {} MB, wątki {}, słownik {} MB{}", p.format, p.poziom, if p.szyfr.is_empty() { "brak" } else { &p.szyfr }, p.czesci_mb, p.watki, p.slownik_mb, if p.wznowione { ", wznowione" } else { "" });
    }
    if ciezkie(&p.cmd) {
        for s in p.wejscie.iter().take(1).chain([&p.archiwum, &p.cel]).filter(|s| !s.is_empty()) {
            let s = Path::new(s);
            let wolne = rdzen::dysk::wolne(s).map_or("wolne miejsce nieznane".into(), |b| format!("wolne {} MB", b >> 20));
            w += &format!("\ndysk „{}”: {}, {wolne}", s.ancestors().last().unwrap_or(s).display(), if rdzen::dysk::dostepny(s) { "dostępny" } else { "NIEDOSTĘPNY" });
        }
    }
    w
}
/// Do dziennika idzie wszystko, co nie wyszło, także przy udanym zadaniu: pominięte pliki, nieudany test, uwagi.
pub fn zapisz_wynik(p: &Polecenie, pr: &Praca, w: &Result<Value, String>) {
    match w {
        // pytanie o hasło i rezygnacja użytkownika to nie błędy
        Err(e) if e.contains(ANULOWANO) || e.starts_with("HASLO:") => {}
        Err(e) => dziennik::wpis("BŁĄD", &opis_bledu(p, pr, e)),
        Ok(v) => {
            let mut u = String::new();
            for (k, dobre) in [("test", "PASS"), ("stan", if p.cmd == "sprawdz" { "dobre" } else { "ok" })] {
                if v[k].as_str().is_some_and(|s| s != dobre && s != "NOT_RUN") {
                    u += &format!("\n{k}: {}", v[k].as_str().unwrap_or(""));
                }
            }
            for k in ["uwaga", "opis"] {
                u += &v[k].as_str().filter(|s| !s.is_empty()).map(|s| format!("\n{s}")).unwrap_or_default();
            }
            for (k, tytul) in [("pominiete", "pominięte pliki"), ("szczegoly", "szczegóły")] {
                let l = v[k].as_array().map_or(&[][..], |l| l);
                if !l.is_empty() {
                    u += &format!("\n{tytul} ({}):", l.len());
                    l.iter().take(200).filter_map(Value::as_str).for_each(|s| u += &format!("\n  {s}"));
                }
            }
            if ciezkie(&p.cmd) && !u.is_empty() {
                dziennik::wpis("UWAGA", &(nazwa_zadania(p) + &u));
            }
        }
    }
}

/// Zadanie dla okna, bez haseł.
fn zadanie_json(t: &Trwale) -> Value {
    let p = &t.p;
    json!({"id": p.id, "cmd": p.cmd, "archiwum": p.archiwum, "cel": p.cel, "wejscie": p.wejscie, "format": p.format, "karta": p.karta, "pauza": t.pauza,
        "od_miejsca": od_miejsca(p), "stoi": t.stoi.as_ref().map(|_| stoi_json(t))})
}
fn stoi_json(t: &Trwale) -> Value {
    let Some(s) = &t.stoi else { return Value::Null };
    json!({"typ": "przerwane", "id": t.p.id, "powod": s.powod, "blad": s.blad, "od_miejsca": od_miejsca(&t.p)})
}

fn postep(z: &mut Zadanie, stan: &regulator::Stan) -> Value {
    let (po, m) = (&z.praca.postep, &mut z.pomiar);
    let (etap, plik) = po.opis();
    let (zr, wsz) = (po.zrobione.load(Relaxed), po.wszystko.load(Relaxed));
    let teraz = Instant::now();
    let start = *m.start.get_or_insert(teraz);
    let czeka = z.praca.st.czeka_na_pamiec();
    let zostalo = m.czas.licz(
        Probka {
            teraz: (teraz - start).as_secs_f64(), etap: etap.clone(), zrobione: zr, wszystko: wsz, wynik: po.wynik.load(Relaxed), zapisane: po.zapisane.load(Relaxed),
            stoi: czeka || z.praca.st.wstrzymane(), cpu: po.czas_cpu.load(Relaxed) as f64 / 1e6, liczylo: po.liczylo.load(Relaxed),
            ram_wolny: stan.ram_wolny, ram_calosc: stan.ram_calosc,
        },
        po.plan(),
    );
    if czeka {
        m.kiedy = None;
        return json!({"typ": "czeka", "id": z.t.p.id, "powod": "czeka na wolną pamięć"});
    }
    if etap != m.etap {
        (m.etap, m.kiedy, m.szybkosc) = (etap.clone(), None, 0.0);
    }
    let (dysk, cpu) = (po.czas_dysku.load(Relaxed), po.czas_cpu.load(Relaxed));
    if let Some(k) = m.kiedy.filter(|_| !z.praca.st.wstrzymane()) {
        let dt = (teraz - k).as_secs_f64().max(0.01);
        let v = zr.saturating_sub(m.bylo) as f64 / dt;
        let a = (dt / 4.0).min(1.0);
        m.szybkosc = if m.szybkosc == 0.0 { v } else { m.szybkosc * (1.0 - a) + v * a };
    }
    let waskie = if dysk.saturating_sub(m.dysk) > cpu.saturating_sub(m.cpu) { "dysk" } else { "CPU" };
    (m.kiedy, m.bylo, m.dysk, m.cpu) = (Some(teraz), zr, dysk, cpu);
    let mut w = json!({"typ": "postep", "id": z.t.p.id, "etap": etap, "zrobione": zr.min(wsz.max(zr)), "wszystko": wsz, "szybkosc": m.szybkosc,
        "waskie": waskie, "plik": plik, "wynik_dotad": po.wynik.load(Relaxed)});
    // razem z przerwami, tak jak czas podany po zakończeniu
    w["trwa"] = json!((teraz - start).as_secs_f64());
    if let Some(s) = zostalo {
        w["zostalo"] = json!(s);
    }
    w
}

pub fn uruchom() {
    let ram = std::env::var("SZW_RAM_MB").ok().and_then(|v| v.parse::<u64>().ok()).map(|m| m << 20);
    let s = Arc::new(Serwer { k: Default::default(), zmiana: Condvar::new(), reg: regulator::Regulator::start(ram), pam: Pamiec::wczytaj(), zapis: Default::default(), plan: Default::default() });
    przerwa::przygotuj(&s);
    wypisz(json!({"typ": "gotowy", "wersja": crate::WERSJA}));
    let s2 = s.clone();
    // osobny wątek: pierwszy odczyt liczników Windows trwa, a postęp zadań nie może na niego czekać
    std::thread::spawn(move || {
        let mut m = regulator::Mierniki::nowe();
        loop {
            std::thread::sleep(regulator::CO_ILE);
            if let Ok(mut v) = serde_json::to_value(m.probka(&s2.reg.stan())) {
                v["typ"] = "mierniki".into();
                wypisz(v);
            }
        }
    });
    let s2 = s.clone();
    std::thread::spawn(move || {
        for nr in 0.. {
            std::thread::sleep(Duration::from_millis(250));
            s2.raportuj(nr);
            if nr % 4 == 0 {
                s2.utrwal();
            }
        }
    });
    let s2 = s.clone();
    std::thread::spawn(move || s2.pilnuj_dyskow());
    for w in std::io::stdin().lock().split(b'\n') {
        let Ok(w) = w else { break };
        if w.iter().all(|b| b.is_ascii_whitespace()) {
            continue;
        }
        match serde_json::from_slice::<Polecenie>(&w) {
            Ok(p) if matches!(p.cmd.as_str(), "pauza" | "wznow" | "anuluj" | "kolejnosc") => s.steruj(&p),
            Ok(p) if p.cmd == "przejmij" => s.przejmij(),
            // od razu w tym wątku: odpowiedź ma opisywać stan po poprzednich poleceniach
            Ok(p) if p.cmd == "zadania" => wypisz(wynik_json(&p.id, Ok(s.spis()))),
            Ok(p) if p.cmd == "przerwij_wszystko" => {
                s.przerwij(Przerwa::Reczna, 0);
                let s = s.clone();
                std::thread::spawn(move || {
                    if s.czekaj_na_zapis(Duration::MAX) {
                        wypisz(json!({"typ": "zapisane"}));
                    }
                });
            }
            Ok(p) if p.cmd == "wznow_wszystko" => s.wznow_wszystko(None),
            Ok(p) if p.cmd.starts_with("plan") => przerwa::zaplanuj(&s, &p),
            Ok(p) => s.przyjmij(p),
            // bez treści: bywa w niej hasło
            Err(e) => {
                let e = format!("nieczytelne polecenie (znak {})", e.column());
                dziennik::wpis("BŁĄD", &e);
                wypisz(json!({"typ": "blad", "blad": e}));
            }
        }
    }
    // okno zniknęło: nie ma już kto odwołać wyłączenia komputera
    *zamek(&s.plan) = None;
    // grupy niepełne już się nie dopełnią, wstrzymane zadania wznawiamy i kończymy; przerwane czekają na dysku
    let mut k = zamek(&s.k);
    k.koniec = true;
    k.grupy.values_mut().for_each(|g| { g.get_or_insert(1); });
    k.trwaja.values().chain(&k.czekaja).for_each(|z| z.praca.st.wznow());
    k.wersja += 1;
    drop(k);
    s.planuj();
    let k = zamek(&s.k);
    drop(s.zmiana.wait_while(k, |k| k.licza() || !k.trwaja.is_empty() || !k.czekaja.is_empty() && k.przerwa.is_none()));
    s.utrwal();
    // pusta lista zabiera ze sobą swoje pliki
    drop(zamek(&s.zapis).mag.take());
    dopisz_reszte();
}
