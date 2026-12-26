use crate::decyzja::*;
use crate::windows::{klasa_priorytetu, Zrodlo};
use crate::*;
use std::sync::atomic::{AtomicU64, AtomicUsize};

const MB: u64 = 1 << 20;

// ---------- czysta logika na zmyślonych przebiegach ----------

fn pomiar(inne: f32) -> Pomiar {
    Pomiar {
        cpu_inne: inne,
        cpu_my: 0.0,
        ram: StanRam { calosc: 32 * GB, wolny: 20 * GB, do_przydzialu: 20 * GB, my: 0 },
        bateria: None,
        ekran: Ekran::Zwykly,
    }
}

struct Symulacja {
    k: Konfig,
    pam: Pamiec,
    popyt: Popyt,
}

impl Symulacja {
    fn nowa() -> Symulacja {
        Symulacja { k: Konfig { watki_max: 16, budzet_staly: None }, pam: Pamiec::default(), popyt: Popyt { watki: 16, ..Default::default() } }
    }
    fn takt(&mut self, p: Pomiar) -> Decyzja {
        let (n, d) = decyduj(&self.k, &self.pam, &p, &self.popyt);
        self.pam = n;
        assert!(!d.powod.is_empty() && d.watki >= 1 && d.watki <= self.k.watki_max && (1..=1000).contains(&d.promil));
        d
    }
    fn takty(&mut self, n: usize, p: Pomiar) -> Decyzja {
        (0..n).map(|_| self.takt(p)).last().unwrap()
    }
}

#[test]
fn bezczynny_komputer_pelna_moc() {
    let mut s = Symulacja::nowa();
    let d = s.takty(20, pomiar(4.0));
    assert_eq!((d.watki, d.promil, d.procent, d.bieg), (15, 1000, 94, 4)); // 98% minus 4% innych
    assert_eq!(d.powod, "komputer wolny, pełna moc");
    assert!(!d.oszczednie);
}

#[test]
fn wlasne_obciazenie_nie_dlawi() {
    let mut s = Symulacja::nowa();
    let d = s.takty(50, Pomiar { cpu_my: 97.0, ..pomiar(3.0) });
    assert_eq!((d.watki, d.procent), (15, 95));
}

#[test]
fn razem_z_innymi_98_procent() {
    // zawsze zostaje 2%, a całą resztę bierzemy
    for (inne, my, watki, promil) in [(0.0, 98, 16, 1000), (50.0, 48, 8, 1000), (90.0, 8, 1, 1000), (95.0, 3, 1, 480), (98.0, 2, 1, 320), (100.0, 2, 1, 320)] {
        let d = Symulacja::nowa().takty(12, pomiar(inne));
        assert_eq!((d.procent, d.watki, d.promil), (my, watki, promil), "inne {inne}");
        assert!(!d.oszczednie);
    }
}

#[test]
fn wolny_procesor_dobierany_do_98_procent() {
    // każdy wątek liczy tylko przez część czasu, bo czeka na dysk
    for (inne, zysk) in [(0.0f32, 0.9f32), (40.0, 0.7), (50.0, 0.6), (70.0, 0.7), (90.0, 0.6)] {
        let mut s = Symulacja::nowa();
        let (mut my, mut suma) = (0.0f32, 0.0f32);
        for i in 0..200 {
            let d = s.takt(Pomiar { cpu_my: my, ..pomiar(inne) });
            my = (d.watki as f32 * d.promil as f32 / 1000.0 / 16.0 * 100.0 * zysk).min(100.0 - inne);
            suma += if i >= 100 { inne + my } else { 0.0 };
        }
        let razem = suma / 100.0;
        println!("inne {inne}, wątki liczą {zysk}: razem {razem:.1}%");
        assert!(razem > 88.0 && razem <= 99.5, "inne {inne}: razem {razem}");
        // inny program rusza pełną parą: ustępujemy w sekundę
        let d = s.takty(5, Pomiar { cpu_my: 4.0, ..pomiar(96.0) });
        assert!(d.watki <= 2, "{d:?}");
    }
}

#[test]
fn zwalnia_i_przyspiesza_w_sekunde() {
    let mut s = Symulacja::nowa();
    s.takty(20, pomiar(0.0));
    let d = s.takty(5, pomiar(60.0));
    assert_eq!((d.procent, d.watki), (38, 6));
    assert_eq!(d.powod, "inne programy używają 60% procesora");
    // częściowa ulga to jeszcze nie „procesor się zwolnił”
    assert_eq!(s.takt(pomiar(50.0)).powod, "inne programy używają 50% procesora");
    let mut poprz = s.takty(5, pomiar(60.0)).procent;
    let mut do_pelnej = 0;
    for i in 1..=60 {
        let d = s.takt(pomiar(0.0));
        assert!(d.procent >= poprz && d.procent - poprz <= 20, "skok {poprz} -> {}", d.procent);
        if i < 4 {
            assert_eq!(d.powod, "procesor się zwolnił, przyspieszam");
        }
        poprz = d.procent;
        if d.procent == 98 && do_pelnej == 0 {
            do_pelnej = i;
        }
    }
    assert!((4..=6).contains(&do_pelnej), "pełna moc po {do_pelnej} taktach");
}

#[test]
fn nie_faluje_przy_pulsujacym_obciazeniu() {
    // inny program: 0,6 s pracy, 0,6 s przerwy
    let mut s = Symulacja::nowa();
    let mut widziane = std::collections::BTreeSet::new();
    for i in 0..100 {
        let d = s.takt(pomiar(if i / 3 % 2 == 0 { 50.0 } else { 5.0 }));
        if i > 5 {
            widziane.insert(d.watki);
        }
    }
    assert!(widziane.len() <= 3, "liczba wątków faluje: {widziane:?}");
}

#[test]
fn ponizej_jednego_watku_sa_przerwy() {
    let mut s = Symulacja::nowa();
    s.k.watki_max = 4;
    let d = s.takty(5, pomiar(100.0));
    assert_eq!((d.watki, d.promil), (1, 80)); // 2% z 4 rdzeni
}

#[test]
fn ekran_i_bateria() {
    let zmierz = |ekran, bateria, inne| Symulacja::nowa().takty(12, Pomiar { ekran, bateria, ..pomiar(inne) });
    let d = zmierz(Ekran::Gra, None, 15.0);
    assert_eq!((d.procent, d.bieg, d.powod.as_str()), (20, 1, "gra na pełnym ekranie"));
    let d = zmierz(Ekran::Pelny, None, 5.0);
    assert_eq!((d.procent, d.bieg, d.powod.as_str()), (75, 3, "film lub program na pełnym ekranie"));
    let d = zmierz(Ekran::Zwykly, Some(80), 5.0);
    assert_eq!((d.procent, d.powod.as_str()), (50, "praca na baterii"));
    let d = zmierz(Ekran::Zwykly, Some(12), 5.0);
    assert_eq!((d.procent, d.powod.as_str()), (20, "bateria prawie pusta (12%)"));
    // najsilniejsze ograniczenie wygrywa i ono jest powodem
    assert!(d.oszczednie);
    let d = zmierz(Ekran::Gra, Some(80), 95.0);
    assert_eq!((d.procent, d.powod.as_str()), (3, "inne programy używają 95% procesora"));
}

#[test]
fn bieg_zmienia_sie_po_dwoch_sekundach() {
    let mut s = Symulacja::nowa();
    assert_eq!(s.takty(12, pomiar(0.0)).bieg, 4);
    // krótki skok nie zmienia obrazka
    assert_eq!(s.takty(3, pomiar(95.0)).bieg, 4);
    let mut s = Symulacja::nowa();
    s.takty(12, pomiar(0.0));
    let kiedy = (0..30).position(|_| s.takt(pomiar(95.0)).bieg == 1).unwrap();
    assert!((DWIE_SEKUNDY..=2 * DWIE_SEKUNDY + 2).contains(&kiedy), "najwyżej dwa kroki po 2 s, bo moc schodzi przez sekundę: {kiedy}");
}

#[test]
fn wahanie_miedzy_biegami_nie_blokuje_wskaznika() {
    // wskaźnik na 4, a stan skacze między 1 a 2: ma pokazać 2, nie rakietę
    let mut s = Symulacja::nowa();
    s.takty(12, pomiar(0.0));
    let mut d = None;
    for i in 0..30 {
        s.popyt.ram_czynny = GB;
        s.popyt.ktos_czeka = true;
        s.popyt.ram_czeka = if i % 4 < 2 { 9 * GB } else { 3 * GB / 2 };
        d = Some(s.takt(pomiar(65.0)));
    }
    assert_eq!(d.unwrap().bieg, 2);
}

#[test]
fn drzemka_przy_pauzie_i_braku_zadan() {
    let mut s = Symulacja::nowa();
    s.takty(12, pomiar(0.0));
    s.popyt = Popyt { wstrzymane: true, ram_zajety: GB, ..Default::default() };
    let d = s.takty(12, pomiar(0.0));
    assert_eq!((d.bieg, d.procent, d.powod.as_str()), (0, 0, "pauza"));
    s.popyt = Popyt::default();
    let d = s.takt(pomiar(0.0));
    assert_eq!((d.bieg, d.powod.as_str()), (0, "brak zadań"));
}

#[test]
fn brak_pamieci_obniza_bieg() {
    let mut s = Symulacja::nowa();
    s.takty(12, pomiar(0.0));
    s.popyt = Popyt { watki: 2, ram_zajety: GB, ram_czynny: GB, ram_czeka: 7 * GB, ktos_czeka: true, wstrzymane: false };
    let d = s.takty(30, Pomiar { cpu_my: 12.0, ..pomiar(0.0) });
    assert_eq!((d.bieg, d.powod.as_str()), (1, "mało wolnej pamięci"));
    // ta sama kolejka, ale procesor i tak w pełni zajęty: RAM nie jest wąskim gardłem
    let d = s.takty(30, Pomiar { cpu_my: 99.0, ..pomiar(0.0) });
    assert_eq!((d.bieg, d.procent), (4, 98));
    s.popyt = Popyt { ram_zajety: GB, ram_czeka: GB, ktos_czeka: true, wstrzymane: true, ..Default::default() };
    let d = s.takty(30, pomiar(0.0));
    assert_eq!(d.powod, "pamięć trzymają wstrzymane zadania");
}

#[test]
fn praca_pilna_nie_czeka_na_zajetym_komputerze() {
    let a = Arc::new(Atrapa { inne: AtomicU32::new(100), wolny: AtomicU64::new(GB / 4), my: AtomicU64::new(0) });
    let r = Regulator::start_z(Box::new(a.clone()), 8, None, Duration::from_millis(5));
    std::thread::sleep(Duration::from_millis(60));
    let st = Sterowanie::default();
    let t = Instant::now();
    let p = r.pilna_praca(100 * MB, &st);
    assert_eq!(p.watki, 2, "mało pamięci, więc najmniej wątków");
    std::thread::scope(|s| (0..8).for_each(|_| drop(s.spawn(|| (0..1000).for_each(|_| assert!(r.bramka(&st)))))));
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert_eq!(r.popyt_ram().unwrap().ram_zajety, 200 * MB);
    drop(p);
    assert_eq!(r.popyt_ram().unwrap().ram_zajety, 0);
    a.wolny.store(20 * GB, Relaxed);
    assert_eq!(r.pilna_praca(100 * MB, &st).watki, 8);
    st.anuluj();
    assert!(!r.bramka(&st));
}

#[test]
fn budzet_ram() {
    let mut s = Symulacja::nowa();
    let r = rezerwa(32 * GB);
    assert_eq!(s.takt(pomiar(0.0)).budzet, 20 * GB - r);
    // własna zajęta pamięć nie zmniejsza budżetu
    s.popyt.ram_zajety = 6 * GB;
    let mut p = pomiar(0.0);
    p.ram = StanRam { calosc: 32 * GB, wolny: 14 * GB, do_przydzialu: 14 * GB, my: 6 * GB };
    assert_eq!(s.takt(p).budzet, 20 * GB - r);
    // cudzy program zabiera pamięć: natychmiast w dół
    p.ram.do_przydzialu = 3 * GB;
    assert_eq!(s.takt(p).budzet, 9 * GB - r);
    // i stopniowo z powrotem
    p.ram.do_przydzialu = 14 * GB;
    let b = s.takt(p).budzet;
    assert!(b > 9 * GB - r && b < 14 * GB);
    assert_eq!(s.takty(150, p).budzet, 20 * GB - r);
    // limit użytkownika
    s.k.budzet_staly = Some(2 * GB);
    assert_eq!(s.takt(p).budzet, 2 * GB);
    assert_eq!((rezerwa(4 * GB), rezerwa(16 * GB), rezerwa(128 * GB)), (GB / 2, GB / 2, 2 * GB));
}

// ---------- współbieżność na atrapie pomiarów ----------

struct Atrapa {
    inne: AtomicU32,
    wolny: AtomicU64,
    my: AtomicU64,
}

impl Zrodlo for Arc<Atrapa> {
    fn pomiar(&self) -> Pomiar {
        Pomiar { cpu_inne: self.inne.load(Relaxed) as f32, ram: self.pamiec(), ..Default::default() }
    }
    fn pamiec(&self) -> StanRam {
        let w = self.wolny.load(Relaxed);
        StanRam { calosc: 32 * GB, wolny: w, do_przydzialu: w, my: self.my.load(Relaxed) }
    }
}

fn atrapa(inne: u32, watki: u32, budzet: Option<u64>, takt_ms: u64) -> (Arc<Atrapa>, Arc<Regulator>) {
    let a = Arc::new(Atrapa { inne: inne.into(), wolny: (20 * GB).into(), my: 0.into() });
    let r = Regulator::start_z(Box::new(a.clone()), watki, budzet, Duration::from_millis(takt_ms));
    (a, r)
}

fn czekaj_na(co: &str, warunek: impl Fn() -> bool) {
    let t = Instant::now();
    while !warunek() {
        assert!(t.elapsed() < Duration::from_secs(20), "nie doczekano: {co}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn praca(us: u64) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_micros(us) {
        std::hint::spin_loop();
    }
}

#[test]
fn bramka_ogranicza_watki_i_dzieli_sprawiedliwie() {
    let (_a, r) = atrapa(60, 8, None, 40); // 38% z 8 = 3 wątki
    let st = Sterowanie::default();
    czekaj_na("limit", || r.miejsca.limit.load(Relaxed) == 3);
    let (teraz, probek, ponad) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let kroki: Vec<AtomicUsize> = (0..8).map(|_| AtomicUsize::new(0)).collect();
    std::thread::scope(|s| {
        for k in &kroki {
            s.spawn(|| {
                while r.bramka(&st) {
                    let n = teraz.fetch_add(1, SeqCst) + 1;
                    probek.fetch_add(1, Relaxed);
                    if n > 3 {
                        ponad.fetch_add(1, Relaxed);
                    }
                    praca(300);
                    teraz.fetch_sub(1, SeqCst);
                    k.fetch_add(1, Relaxed);
                }
            });
        }
        std::thread::sleep(Duration::from_millis(2500));
        let aktywne = r.stan().watki_aktywne;
        st.anuluj(); // najpierw, bo inaczej nieudany test czeka na wątki bez końca
        assert_eq!(aktywne, 3);
    });
    let k: Vec<_> = kroki.iter().map(|k| k.load(Relaxed)).collect();
    let (probek, ponad) = (probek.into_inner(), ponad.into_inner());
    println!("kroki wątków {k:?}, ponad limitem {ponad} z {probek}");
    assert!(ponad * 100 <= probek, "ponad limitem {ponad} z {probek}");
    assert!(k.iter().all(|&x| x > 0), "zagłodzony wątek: {k:?}");
    assert!(k.iter().max().unwrap() < &(k.iter().min().unwrap() * 5), "niesprawiedliwie: {k:?}");
}

#[test]
fn przerwy_ponizej_jednego_watku() {
    let (_a, r) = atrapa(100, 4, None, 20); // 2% z 4 = 0,08 wątku
    let st = Sterowanie::default();
    czekaj_na("przerwy", || r.miejsca.promil.load(Relaxed) == 80);
    let t = Instant::now();
    let mut pracowal = Duration::ZERO;
    while t.elapsed() < Duration::from_millis(1500) {
        assert!(r.bramka(&st));
        let p = Instant::now();
        praca(2000);
        pracowal += p.elapsed();
    }
    let udzial = pracowal.as_secs_f64() / t.elapsed().as_secs_f64();
    println!("udział pracy {udzial:.3} (cel 0,080)");
    assert!((0.02..0.15).contains(&udzial), "udział {udzial}");
}

#[test]
fn pauza_wznowienie_anulowanie_w_bramce() {
    let (_a, r) = atrapa(0, 4, None, 10);
    let (st, kroki) = (Sterowanie::default(), Arc::new(AtomicUsize::new(0)));
    let w: Vec<_> = (0..4)
        .map(|_| {
            let (r, st, k) = (r.clone(), st.clone(), kroki.clone());
            std::thread::spawn(move || {
                while r.bramka(&st) {
                    k.fetch_add(1, Relaxed);
                    praca(200);
                }
            })
        })
        .collect();
    czekaj_na("praca", || kroki.load(Relaxed) > 100);
    st.pauzuj();
    czekaj_na("stan pauzy", || r.stan().powod == "pauza");
    let k = kroki.load(Relaxed);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(kroki.load(Relaxed), k, "praca podczas pauzy");
    st.wznow();
    czekaj_na("wznowienie", || kroki.load(Relaxed) > k + 100);
    st.pauzuj();
    czekaj_na("stan pauzy", || r.stan().powod == "pauza");
    let t = Instant::now();
    st.anuluj();
    w.into_iter().for_each(|w| w.join().unwrap());
    assert!(t.elapsed() < Duration::from_secs(1), "anulowanie w pauzie trwało {:?}", t.elapsed());
}

#[test]
fn wstrzymane_zadanie_oddaje_miejsca_innym() {
    let (_a, r) = atrapa(100, 4, None, 10); // tylko jedno miejsce
    let (a, b) = (Sterowanie::default(), Sterowanie::default());
    std::thread::scope(|s| {
        s.spawn(|| while r.bramka(&a) {});
        czekaj_na("a pracuje", || r.stan().watki_aktywne == 1);
        a.pauzuj();
        let ok = s.spawn(|| (0..50).all(|_| r.bramka(&b))).join().unwrap();
        assert!(ok);
        a.anuluj();
    });
}

#[test]
fn rezerwacje_czekaja_na_budzet_i_kolejke() {
    let (_a, r) = atrapa(0, 4, Some(100 * MB), 10);
    let st = Sterowanie::default();
    let a = r.rezerwuj(60 * MB, &st).unwrap();
    let kolejnosc = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        s.spawn(|| {
            let _x = r.rezerwuj(80 * MB, &st).unwrap();
            zablokuj(&kolejnosc).push("duża");
        });
        czekaj_na("duża w kolejce", || st.czeka_na_pamiec());
        s.spawn(|| {
            let _x = r.rezerwuj(30 * MB, &st).unwrap(); // zmieściłaby się, ale nie wyprzedza
            zablokuj(&kolejnosc).push("mała");
        });
        std::thread::sleep(Duration::from_millis(150));
        assert!(zablokuj(&kolejnosc).is_empty());
        czekaj_na("stan", || r.stan().ram_zajety == 60 * MB);
        drop(a);
    });
    assert_eq!(zablokuj(&kolejnosc).as_slice(), ["duża", "mała"]);
    assert!(!st.czeka_na_pamiec());
    czekaj_na("zwrot pamięci", || r.stan().ram_zajety == 0);
}

#[test]
fn wieksza_niz_budzet_tylko_sama_i_gdy_jest_pamiec() {
    let (a, r) = atrapa(0, 4, Some(100 * MB), 10);
    let st = Sterowanie::default();
    let mala = r.rezerwuj(10 * MB, &st).unwrap();
    std::thread::scope(|s| {
        let w = s.spawn(|| r.rezerwuj(5 * GB, &st).unwrap());
        std::thread::sleep(Duration::from_millis(150));
        assert!(!w.is_finished(), "nie jest sama");
        a.wolny.store(3 * GB, Relaxed);
        drop(mala);
        std::thread::sleep(Duration::from_millis(150));
        assert!(!w.is_finished(), "brak fizycznej pamięci");
        // mniejsza nie czeka na zawsze za tą, której teraz nie da się spełnić
        drop(r.rezerwuj(10 * MB, &st).unwrap());
        a.wolny.store(20 * GB, Relaxed);
        assert_eq!(w.join().unwrap().bajty(), 5 * GB);
    });
}

#[test]
fn pauza_z_pamiecia_nie_blokuje_innych() {
    let (atr, r) = atrapa(0, 4, Some(100 * MB), 10);
    let (a, b) = (Sterowanie::default(), Sterowanie::default());
    let ra = r.rezerwuj(90 * MB, &a).unwrap();
    std::thread::scope(|s| {
        let w = s.spawn(|| r.rezerwuj(50 * MB, &b).unwrap());
        std::thread::sleep(Duration::from_millis(100));
        assert!(!w.is_finished());
        a.pauzuj(); // pamięć fizycznie jest, więc drugi rusza ponad limit
        drop(w.join().unwrap());
        // gdy pamięci fizycznie brak, czeka z czytelnym powodem; wznowienie i zwrot odblokowują
        atr.wolny.store(250 * MB, Relaxed);
        czekaj_na("budżet 0", || r.stan().ram_budzet == 0);
        let w = s.spawn(|| r.rezerwuj(50 * MB, &b).unwrap());
        czekaj_na("powód", || r.stan().powod == "pamięć trzymają wstrzymane zadania");
        assert!(!w.is_finished());
        a.wznow();
        drop(ra);
        atr.wolny.store(20 * GB, Relaxed);
        drop(w.join().unwrap());
    });
}

#[test]
fn podrzedne_dziedziczy_pauze_i_anulowanie() {
    let (_atr, r) = atrapa(0, 4, Some(100 * MB), 10);
    let (a, b) = (Sterowanie::default(), Sterowanie::default());
    let pod = a.podrzedne();
    let ra = r.rezerwuj(80 * MB, &pod).unwrap();
    std::thread::scope(|s| {
        // robotnicy wstrzymanego zadania stoją w kolejce przed drugim zadaniem
        let w: Vec<_> = (0..5).map(|_| s.spawn(|| r.rezerwuj(80 * MB, &pod).is_none())).collect();
        czekaj_na("kolejka", || pod.czeka_na_pamiec());
        a.pauzuj();
        let t = Instant::now();
        drop(r.rezerwuj(50 * MB, &b).unwrap());
        assert!(t.elapsed() < Duration::from_millis(300), "wstrzymane zadanie blokuje inne: {:?}", t.elapsed());
        a.wznow();
        pod.anuluj(); // koniec robotników nie anuluje całego zadania
        assert!(w.into_iter().all(|w| w.join().unwrap()) && !a.anulowane());
    });
    drop(ra);
    let pod2 = a.podrzedne();
    a.anuluj();
    assert!(pod2.anulowane() && r.rezerwuj(1, &pod2).is_none());
}

#[test]
fn anulowanie_i_pauza_podczas_czekania_na_ram() {
    let (_a, r) = atrapa(0, 4, Some(100 * MB), 10);
    let (a, b, c) = (Sterowanie::default(), Sterowanie::default(), Sterowanie::default());
    let ra = r.rezerwuj(90 * MB, &a).unwrap();
    std::thread::scope(|s| {
        let w = s.spawn(|| r.rezerwuj(50 * MB, &b).is_none());
        czekaj_na("czekanie", || b.czeka_na_pamiec());
        // wstrzymany w kolejce nie blokuje następnego
        b.pauzuj();
        drop(r.rezerwuj(10 * MB, &c).unwrap());
        drop(ra);
        std::thread::sleep(Duration::from_millis(100));
        assert!(!w.is_finished(), "wstrzymany nie dostaje pamięci");
        let t = Instant::now();
        b.anuluj();
        assert!(w.join().unwrap());
        assert!(t.elapsed() < Duration::from_secs(1));
    });
    assert!(r.rezerwuj(1, &b).is_none());
    czekaj_na("nic nie zostało", || r.stan().ram_zajety == 0);
}

#[test]
fn zagniezdzone_rezerwacje_wychodza_z_zastoju() {
    // dwa zadania trzymają po 60 MB i oba chcą drugie tyle: bez zaworu byłoby zakleszczenie
    let (_a, r) = atrapa(0, 4, Some(120 * MB), 5);
    let bariera = std::sync::Barrier::new(2);
    let st = Sterowanie::default();
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                let _x = r.rezerwuj(60 * MB, &st).unwrap();
                bariera.wait();
                let _y = r.rezerwuj(60 * MB, &st).unwrap();
            });
        }
    });
}

#[test]
fn chaos_bez_zakleszczen() {
    const BUDZET: u64 = 200 * MB;
    let (a, r) = atrapa(0, 6, Some(BUDZET), 5);
    let zadania: Vec<Sterowanie> = (0..4).map(|_| Sterowanie::default()).collect();
    let (skonczone, koniec) = (AtomicUsize::new(0), AtomicBool::new(false));
    std::thread::scope(|s| {
        for (z, st) in zadania.iter().enumerate() {
            for w in 0..6u64 {
                let (r, skonczone) = (&r, &skonczone);
                s.spawn(move || {
                    // zadanie 3 kończy się wyłącznie przez anulowanie
                    for i in 0..if z == 3 { u64::MAX } else { 40 } {
                        let Some(_rez) = r.rezerwuj((5 + (i % 90 * 37 + w * 13) % 90) * MB, st) else { break };
                        for _ in 0..5 {
                            if !r.bramka(st) {
                                break;
                            }
                            praca(50);
                        }
                    }
                    assert_eq!(st.anulowane(), z == 3);
                    skonczone.fetch_add(1, Relaxed);
                });
            }
        }
        // ktoś ciągle zmienia obciążenie i wstrzymuje zadania
        let mieszacz = s.spawn(|| {
            let mut i = 0usize;
            while !koniec.load(Relaxed) || i <= 6 {
                a.inne.store([0, 100, 40, 80][i % 4], Relaxed);
                let st = &zadania[i % 4];
                st.pauzuj();
                std::thread::sleep(Duration::from_millis(15));
                st.wznow();
                if i == 6 {
                    zadania[3].anuluj();
                }
                i += 1;
            }
        });
        let t = Instant::now();
        while skonczone.load(Relaxed) < 24 && t.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let ile = skonczone.load(Relaxed);
        koniec.store(true, Relaxed);
        mieszacz.join().unwrap();
        if ile < 24 {
            zadania.iter().for_each(|z| z.anuluj());
        }
        assert_eq!(ile, 24, "zakleszczenie, stan: {:?}", r.stan());
        println!("24 wątki w {:?}", t.elapsed());
    });
    czekaj_na("pamięć oddana", || r.stan().ram_zajety == 0);
}

#[test]
fn budzet_nieprzekraczany() {
    let (_a, r) = atrapa(0, 8, Some(100 * MB), 5);
    let (st, zajete, szczyt) = (Sterowanie::default(), AtomicU64::new(0), AtomicU64::new(0));
    std::thread::scope(|s| {
        for w in 0..12u64 {
            let (r, st, zajete, szczyt) = (&r, &st, &zajete, &szczyt);
            s.spawn(move || {
                for i in 0..200u64 {
                    let b = (1 + (i * 31 + w * 17) % 70) * MB;
                    let rez = r.rezerwuj(b, st).unwrap();
                    szczyt.fetch_max(zajete.fetch_add(b, SeqCst) + b, SeqCst);
                    std::thread::yield_now();
                    zajete.fetch_sub(b, SeqCst);
                    drop(rez);
                }
            });
        }
    });
    let s = szczyt.into_inner();
    assert!(s <= 100 * MB && s > 60 * MB, "szczyt {} MB", s / MB);
}

#[test]
fn czekanie_na_pamiec_nie_przedluza_zajmowania_miejsca() {
    // wątek długo czekał na RAM, wrócił i ucichł z miejscem w ręku: następny ma wejść jak zwykle
    let m = miejsca::Miejsca::nowe(1);
    let (st, wszedl) = (Sterowanie::default(), AtomicBool::new(false));
    let (gotowy, koniec) = (std::sync::Barrier::new(2), std::sync::Barrier::new(2));
    let takty = std::thread::scope(|s| {
        s.spawn(|| {
            assert!(m.bramka(&st));
            m.oddaj();
            m.takt.fetch_add(500, Relaxed);
            assert!(m.bramka(&st));
            gotowy.wait();
            koniec.wait();
        });
        gotowy.wait();
        s.spawn(|| {
            assert!(m.bramka(&st));
            wszedl.store(true, Release);
        });
        czekaj_na("drugi w kolejce", || m.takt().is_some_and(|o| o.czeka == 1));
        let mut takty = 0;
        while !wszedl.load(Acquire) && takty < 100 {
            m.takt.fetch_add(1, Relaxed);
            m.takt();
            takty += 1;
            std::thread::sleep(Duration::from_millis(5));
        }
        koniec.wait();
        takty
    });
    assert!(takty <= 20, "miejsce zablokowane przez {takty} taktów");
}

#[test]
fn przedwczesne_pobudki_nie_przyspieszaja_taktu() {
    let (_a, r) = atrapa(0, 2, None, 50);
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(500) {
        r.pomiar.get().unwrap().unpark();
        std::thread::yield_now();
    }
    let takty = r.miejsca.takt.load(Relaxed) - 1;
    assert!((2..=10).contains(&takty), "{takty} taktów w 500 ms");
}

#[test]
fn watek_pomiaru_konczy_sie_z_regulatorem() {
    let (a, r) = atrapa(0, 2, None, 10_000);
    assert!(r.bramka(&Sterowanie::default()));
    assert_eq!(Arc::strong_count(&a), 2);
    drop(r);
    czekaj_na("koniec regulatora", || Arc::strong_count(&a) == 1);
}

// ---------- na żywo ----------

fn serializowalny<T: Serialize + Clone + Send + Sync>() {}

/// Obciążenie uruchamiane przez test na żywo jako osobny proces; samodzielnie nic nie robi.
#[test]
fn obciazenie_potomne() {
    let Ok(n) = std::env::var("REGULATOR_TEST_OBCIAZENIE") else { return };
    let watki: usize = n.parse().unwrap();
    std::thread::scope(|s| {
        for _ in 0..watki {
            s.spawn(|| praca(4_000_000));
        }
    });
}

#[test]
#[ignore = "na żywo, ok. 13 s pełnego obciążenia; uruchamiać osobno"]
fn na_zywo() {
    use std::os::windows::process::CommandExt;
    serializowalny::<Stan>();
    let r = Regulator::start(None);
    assert_eq!(klasa_priorytetu(), 0x40, "priorytet IDLE");
    let st = Sterowanie::default();
    let rdzenie = r.watki();
    let kroki = AtomicUsize::new(0);
    let etap = |nazwa: &str, sekundy: f32| {
        let start = kroki.load(Relaxed);
        let mut probki = Vec::new();
        for _ in 0..(sekundy * 5.0) as usize {
            std::thread::sleep(Duration::from_millis(200));
            probki.push(r.stan());
        }
        let k = (kroki.load(Relaxed) - start) as f32 / sekundy;
        // średnia z drugiej połowy etapu
        let p = &probki[probki.len() / 2..];
        let sr = |f: &dyn Fn(&Stan) -> f32| p.iter().map(f).sum::<f32>() / p.len() as f32;
        let (inne, my, proc, akt) = (sr(&|s| s.cpu_inne as f32), sr(&|s| s.cpu_my as f32), sr(&|s| s.procent as f32), sr(&|s| s.watki_aktywne as f32));
        println!("{nazwa}: inne {inne:.0}%, my {my:.0}%, moc {proc:.0}%, wątki {akt:.1}/{rdzenie}, {k:.0} kroków/s, bieg {}, {}", p[p.len() - 1].bieg, p[p.len() - 1].powod);
        let szczyt = probki.iter().map(|s| s.cpu_inne).max().unwrap_or(100);
        (inne, my, proc, akt, szczyt)
    };
    let (sam, razem, po) = std::thread::scope(|s| {
        for _ in 0..rdzenie {
            s.spawn(|| {
                while r.bramka(&st) {
                    praca(500);
                    kroki.fetch_add(1, Relaxed);
                }
            });
        }
        let sam = etap("sam", 3.0);
        let mut dziecko = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["testy::obciazenie_potomne", "--exact"])
            .env("REGULATOR_TEST_OBCIAZENIE", (rdzenie / 2).max(1).to_string())
            .creation_flags(0x20) // NORMAL_PRIORITY_CLASS: potomek IDLE dziedziczyłby IDLE
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let razem = etap("z obciążeniem", 3.6);
        dziecko.wait().unwrap();
        let po = etap("po obciążeniu", 5.0);
        st.anuluj();
        (sam, razem, po)
    });
    println!("{:?}", r.stan());
    // podczas obciążenia moc zgodna z tym, ile zabierają inni
    assert!(razem.0 > 35.0, "obciążenie testowe niewidoczne: {}", razem.0);
    assert!(razem.2 <= (100.0 - 1.2 * (razem.0 - 10.0)).max(5.0) + 8.0, "moc {} przy cudzych {}%", razem.2, razem.0);
    assert!(razem.3 < rdzenie as f32 * 0.8, "wątki nie ograniczone: {}", razem.3);
    // własne obciążenie nie dławi: na wolnym komputerze pełna moc
    // (po cudzym skoku moc wraca kilka sekund, dlatego liczy się cały etap)
    if sam.4 <= 15 {
        assert!(sam.2 > 90.0 && sam.1 > 70.0, "moc {} i CPU {} na wolnym komputerze", sam.2, sam.1);
    } else {
        println!("UWAGA: komputer nie był wolny przed testem, pełnej mocy nie sprawdzono");
    }
    if po.0 < 8.0 {
        assert!(po.2 > razem.2 + 15.0, "brak powrotu mocy: {} -> {}", razem.2, po.2);
    } else {
        println!("UWAGA: komputer nie był wolny po teście, powrotu mocy nie sprawdzono");
    }
}
