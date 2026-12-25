//! Czas do końca zadania: suma wszystkich pozostałych etapów ze zmierzonego tempa.
//! Czysty rachunek na próbkach z podanym czasem, więc wolny dysk i pauzę sprawdza test bez czekania.
use rdzen::pakuj::KOPIOWANIE;
use rdzen::Plan;

/// Stan zadania w jednej chwili.
#[derive(Clone, Default, Debug)]
pub struct Probka {
    /// sekundy od dowolnej stałej chwili
    pub teraz: f64,
    pub etap: String,
    pub zrobione: u64,
    pub wszystko: u64,
    /// bajty zapisane do archiwum i bajty wejścia, z których powstały (0 = nie wiadomo)
    pub wynik: u64,
    pub zapisane: u64,
    /// pauza albo czekanie na pamięć
    pub stoi: bool,
    /// sekundy procesora zsumowane po wątkach i ile wątków liczyło naraz
    pub cpu: f64,
    pub liczylo: u64,
    pub ram_wolny: u64,
    pub ram_calosc: u64,
}

/// Odczyt z pamięci podręcznej Windows.
const Z_PAMIECI: f64 = 2e9;
/// Liczenie danych naprawczych.
const NAPRAWCZE: f64 = 1.5e9;

#[derive(Default)]
pub struct Czas {
    poprzednia: Option<Probka>,
    /// czynne sekundy etapu i całego zadania od początku zapisu
    etap: f64,
    od_zapisu: f64,
    /// ile było zrobione w pierwszej próbce etapu: na to nie ma zmierzonego czasu
    od: f64,
    /// tempo z ostatniego pół minuty, B/s
    tempo: f64,
    /// ile miał potrwać bieżący etap, zanim się zaczął
    zapowiedz: Option<f64>,
    /// rozmiar archiwum bez danych naprawczych i praca procesora przy kompresji
    archiwum: f64,
    procesor: f64,
    zostalo: Option<f64>,
    /// po ilu sekundach etapu kompresor wczytał całe wejście
    wczytane: Option<f64>,
}

impl Czas {
    /// Ile wejścia jest naprawdę policzone. Silnik liczy bajty rozpoczęte albo tylko wczytane.
    fn policzone(&mut self, p: &Probka, plan: Option<Plan>) -> u64 {
        if !matches!(p.etap.as_str(), "Kompresja" | "Zapis") {
            return p.zrobione;
        }
        if p.zapisane > 0 {
            return p.zrobione / 2 + p.zapisane / 2;
        }
        let zapas = plan.map_or(0, |x| x.na_zapas);
        if zapas == 0 {
            return p.zrobione;
        }
        // dopóki kompresor tylko napełnia pamięć, tempo nic nie mówi
        if p.zrobione <= zapas + zapas / 50 {
            return 0;
        }
        // porcje kończą się falami, więc przeciętnie policzona jest połowa zapasu
        let zapas = zapas / 2;
        if p.zrobione < p.wszystko {
            return p.zrobione - zapas;
        }
        // wszystko wczytane, reszta liczy się w pamięci: dalej tym samym tempem
        let kiedy = *self.wczytane.get_or_insert(self.etap);
        let z = p.wszystko.saturating_sub(zapas) as f64;
        (z * self.etap / kiedy.max(0.1)).min(p.wszystko as f64 * 0.98).max(z) as u64
    }
    /// Sekundy do końca; None, dopóki nie wiadomo.
    pub fn licz(&mut self, mut p: Probka, plan: Option<Plan>) -> Option<f64> {
        p.zrobione = self.policzone(&p, plan);
        let Some(b) = self.poprzednia.replace(p.clone()) else {
            self.od = p.zrobione as f64;
            return None;
        };
        // przerwa zaczęta lub skończona między próbkami też nie jest pracą
        let dt = if p.stoi || b.stoi { 0.0 } else { (p.teraz - b.teraz).max(0.0) };
        if p.etap != b.etap {
            self.zapowiedz = self.nastepne(&b.etap, &p, plan).iter().find(|x| x.0 == p.etap).map(|x| x.1);
            (self.etap, self.tempo, self.od) = (0.0, 0.0, p.zrobione as f64);
            if p.etap == "Dane naprawcze" {
                self.archiwum = p.wszystko as f64;
            }
        } else if dt > 0.0 {
            self.etap += dt;
            let v = p.zrobione.saturating_sub(b.zrobione) as f64 / dt;
            // na początku zwykła średnia, potem ostatnie pół minuty
            self.tempo += (v - self.tempo) * (dt / self.etap.min(30.0)).min(1.0);
        }
        if matches!(p.etap.as_str(), "Kompresja" | "Zapis" | "Dane naprawcze") {
            self.od_zapisu += dt;
        }
        if dt == 0.0 {
            return self.zostalo;
        }
        let nowe = self.biezacy(&p, plan).map(|s| s + self.nastepne(&p.etap, &p, plan).iter().map(|x| x.1).sum::<f64>());
        self.zostalo = match (self.zostalo, nowe) {
            // zegar ma iść równo: różnica z nowym rachunkiem wchodzi stopniowo, najwyżej z opóźnieniem 1/10 reszty
            (Some(s), Some(n)) => {
                // duża pomyłka, zwykle z pierwszych sekund, ma zniknąć od razu
                let zwloka = if s > n * 1.5 + 2.0 || n > s * 1.5 + 2.0 { 0.75 } else { (n * 0.1).clamp(0.25, 4.0) };
                let u = (dt / zwloka).min(1.0);
                Some((s - dt).max(0.0) * (1.0 - u) + n * u)
            }
            (_, n) => n,
        };
        self.zostalo
    }

    /// Szybkość dysku, na którym powstaje archiwum: pomiar poprawiony tym, co widać w trakcie.
    fn dysk(&self, p: &Probka, plan: Option<Plan>) -> Option<(f64, f64)> {
        let d = plan?.dysk_tmp.or(plan?.dysk)?;
        let (mut zapis, odczyt) = (d.zapis, d.odczyt);
        // część zapisu może jeszcze czekać w pamięci Windows, reszta naprawdę trafiła na dysk
        let na_dysku = p.wynik as f64 - p.ram_calosc as f64 * 0.1;
        if self.od_zapisu > 5.0 {
            zapis = zapis.max(na_dysku / self.od_zapisu);
        }
        Some((zapis, odczyt))
    }

    fn biezacy(&mut self, p: &Probka, plan: Option<Plan>) -> Option<f64> {
        if p.wszystko == 0 {
            return None;
        }
        let (zr, wsz) = (p.zrobione.min(p.wszystko) as f64, p.wszystko as f64);
        let pakowanie = matches!(p.etap.as_str(), "Kompresja" | "Zapis");
        if pakowanie && zr > 0.0 {
            let z = if p.zapisane > 0 { p.zapisane as f64 } else { zr };
            // zanim skończy się pierwszy blok, wynik jest nieznany; brany jest ostrożnie
            self.archiwum = if p.wynik > 0 { p.wynik as f64 / z * wsz } else { wsz };
            let caly = self.caly_etap(p);
            self.procesor = if p.liczylo > 0 { caly.min(p.cpu / p.liczylo as f64 * wsz / zr) } else { caly };
        }
        let czesc = zr / wsz;
        // fala porcji trwa dłużej niż okno ostatniego tempa
        let falami = pakowanie && plan.is_some_and(|x| x.na_zapas > 0);
        let srednie = (zr - self.od) / self.etap.max(0.1);
        // z ułamka procenta wychodzą przypadkowe godziny
        let z_tempa = (zr > self.od && self.etap > 1.0 && (czesc > 0.01 || self.etap > 20.0)).then(|| (wsz - zr) / ((srednie + if falami { srednie } else { self.tempo }) / 2.0).max(1.0));
        let z_zapowiedzi = self.zapowiedz.map(|z| (z - self.etap).max(z * (1.0 - czesc) * 0.5));
        let mut s = match (z_tempa, z_zapowiedzi) {
            (Some(t), Some(z)) => {
                // zmierzone tempo przejmuje rachunek po dziesiątej części etapu albo po minucie
                let w = (czesc * 10.0).max(self.etap / 60.0).min(1.0);
                t * w + z * (1.0 - w)
            }
            (t, z) => t.or(z)?,
        };
        // Windows przyjmuje zapis do pamięci szybciej, niż dysk nadąża, i odda ten czas na końcu
        if let Some((zapis, _)) = self.dysk(p, plan).filter(|_| pakowanie || p.etap == "Dane naprawcze") {
            s = s.max(self.archiwum / zapis - self.od_zapisu);
        }
        if let Some(d) = plan.and_then(|x| x.dysk).filter(|_| p.etap == KOPIOWANIE) {
            s = s.max((wsz - self.od) / d.zapis - self.etap);
        }
        Some(s)
    }

    /// Etapy po `etap` i ich czas.
    fn nastepne(&self, etap: &str, p: &Probka, plan: Option<Plan>) -> Vec<(&'static str, f64)> {
        let a = self.archiwum;
        // te zadania czytają całe archiwum kilka razy tym samym tempem
        match etap {
            "Kontrola fragmentów" if plan.is_none() => return vec![("Test", self.caly_etap(p) * if self.w_pamieci(p, p.wszystko as f64) { 0.5 } else { 1.0 })],
            "Naprawa" => return vec![("Dane naprawcze", self.caly_etap(p)), ("Kontrola fragmentów", self.caly_etap(p))],
            _ => {}
        }
        let Some(pl) = plan else { return vec![] };
        let ile = match etap {
            "Kompresja" | "Zapis" => 0,
            "Dane naprawcze" => 1,
            KOPIOWANIE => 2,
            "Test" => 3,
            _ => return vec![],
        };
        let (zapis, odczyt) = self.dysk(p, plan).unwrap_or((Z_PAMIECI, Z_PAMIECI));
        let czytanie = a / if self.w_pamieci(p, a) { Z_PAMIECI } else { odczyt.min(Z_PAMIECI) };
        let zapas = a * pl.naprawa as f64 / 100.0;
        let dzielone = pl.czesci > 0 && a + zapas > pl.czesci as f64;
        // gotowe archiwum przechodzi na dysk docelowy i tam jest sprawdzane
        let cel = pl.dysk.filter(|_| pl.dysk_tmp.is_some() && !dzielone);
        let test = cel.map_or(czytanie, |d| czytanie.max(if self.w_pamieci(p, a) { 0.0 } else { a / d.odczyt }));
        let etapy = [
            (pl.naprawa > 0).then(|| ("Dane naprawcze", czytanie + a / NAPRAWCZE + zapas / zapis)),
            cel.map(|d| (KOPIOWANIE, (a + zapas) / d.zapis)),
            pl.test_po.then(|| ("Test", test.max(self.procesor * pl.udzial_testu))),
            dzielone.then(|| ("Podział na części", czytanie + (a + zapas) / if pl.dysk_tmp.is_some() { pl.dysk.map_or(zapis, |d| d.zapis) } else { zapis })),
        ];
        etapy.into_iter().skip(ile).flatten().collect()
    }

    /// Czy świeżo zapisane archiwum zostaje w pamięci podręcznej.
    fn w_pamieci(&self, p: &Probka, bajty: f64) -> bool {
        bajty < p.ram_wolny as f64 * 0.5
    }
    fn caly_etap(&self, p: &Probka) -> f64 {
        self.etap * p.wszystko as f64 / (p.zrobione as f64 - self.od).max(1.0)
    }
}

#[cfg(test)]
mod testy {
    use super::*;
    use rdzen::dysk::Szybkosc;
    const GB: f64 = 1073741824.0;
    const MB: f64 = 1048576.0;

    /// Udawane pakowanie: procesor liczy `cpu` B/s wejścia, dysk pisze i czyta podanym tempem, a Windows
    /// przyjmuje do pamięci najwyżej `bufor` bajtów na zapas.
    struct Komputer {
        cpu: f64,
        stosunek: f64,
        zapis: f64,
        odczyt: f64,
        bufor: f64,
        ram: f64,
        pauzy: Vec<(f64, f64)>,
    }
    struct Chwila {
        /// czynne sekundy od startu i to, co pokazała karta
        czynne: f64,
        teraz: f64,
        pokazane: Option<f64>,
        stoi: bool,
        etap: String,
    }

    fn przebieg(k: &Komputer, wejscie: f64, plan: Plan) -> (Vec<Chwila>, f64) {
        let dt = 0.25;
        let (mut c, mut wy) = (Czas::default(), vec![]);
        let (mut teraz, mut czynne, mut zr, mut wynik, mut na_dysku, mut cpu) = (0.0, 0.0, 0.0f64, 0.0f64, 0.0f64, 0.0);
        let a = wejscie * k.stosunek;
        let czytanie = if a < k.ram * 0.5 { 2e9 } else { k.odczyt };
        let mut etapy = vec![("Kompresja", wejscie)];
        if plan.naprawa > 0 {
            etapy.push(("Dane naprawcze", a));
        }
        if plan.test_po {
            etapy.push(("Test", wejscie));
        }
        if plan.czesci > 0 {
            etapy.push(("Podział na części", a));
        }
        let mut nr = 0;
        while nr < etapy.len() {
            let (etap, wszystko) = etapy[nr];
            let stoi = k.pauzy.iter().any(|(od, ile)| teraz >= *od && teraz < od + ile);
            teraz += dt;
            if !stoi {
                czynne += dt;
                na_dysku = (na_dysku + k.zapis * dt).min(wynik);
                let krok = match etap {
                    "Kompresja" => {
                        // kompresor staje, gdy pamięć na zapis jest pełna
                        let v = k.cpu.min((na_dysku + k.bufor - wynik).max(0.0) / dt / k.stosunek);
                        cpu += dt * 12.0 * v / k.cpu;
                        v
                    }
                    "Test" => (k.cpu / plan.udzial_testu).min(czytanie / k.stosunek),
                    // ten sam dysk czyta i pisze na zmianę
                    "Podział na części" => 1.0 / (1.0 / k.zapis + 1.0 / czytanie),
                    _ => czytanie,
                } * dt;
                zr = (zr + krok).min(wszystko);
                if etap == "Kompresja" {
                    wynik = zr * k.stosunek;
                }
            }
            let p = Probka { teraz, etap: etap.into(), zrobione: zr as u64, wszystko: wszystko as u64, wynik: wynik as u64, zapisane: if etap == "Kompresja" { zr as u64 } else { 0 }, stoi, cpu, liczylo: 12, ram_wolny: k.ram as u64, ram_calosc: 32 << 30 };
            wy.push(Chwila { czynne, teraz, pokazane: c.licz(p, Some(plan)), stoi, etap: etap.into() });
            // koniec danych naprawczych czeka, aż wszystko naprawdę trafi na dysk
            let zapisane = etap != "Dane naprawcze" || na_dysku >= wynik - 1.0;
            if zr >= wszystko && zapisane {
                nr += 1;
                zr = 0.0;
            }
        }
        (wy, czynne)
    }
    fn plan(k: &Komputer, naprawa: u8, udzial_testu: f64) -> Plan {
        Plan { naprawa, test_po: true, czesci: 0, udzial_testu, dysk: Some(Szybkosc { zapis: k.zapis, odczyt: k.odczyt }), dysk_tmp: None, na_zapas: 0 }
    }
    /// Największy błąd pokazanego czasu względem prawdziwego, od `od` sekund do ostatniej dziesiątej części.
    fn blad(w: &[Chwila], koniec: f64, od: f64) -> f64 {
        let b = w.iter().filter(|c| c.czynne > od && c.czynne < koniec * 0.9 && !c.stoi).map(|c| {
            let prawda = koniec - c.czynne;
            (c.pokazane.unwrap_or(f64::INFINITY) - prawda).abs() / koniec
        });
        b.fold(0.0, f64::max)
    }
    fn usb() -> Komputer {
        Komputer { cpu: 200.0 * MB, stosunek: 0.9, zapis: 21.0 * MB, odczyt: 21.0 * MB, bufor: 2.0 * GB, ram: 16.0 * GB, pauzy: vec![] }
    }

    /// Dysk USB 21 MB/s, archiwum większe od pamięci: po kompresji jeszcze dwa pełne odczyty.
    #[test]
    fn wolny_dysk_liczy_wszystkie_etapy() {
        let k = usb();
        let (w, koniec) = przebieg(&k, 40.0 * GB, plan(&k, 3, 0.1));
        // sam zapis to ok. 1/3 całości, stary rachunek pokazywał tylko jego
        assert!(koniec > 2.8 * 36.0 * GB / k.zapis, "{koniec}");
        let b = blad(&w, koniec, 15.0);
        assert!(b < 0.10, "błąd {:.0}% z {koniec:.0} s", b * 100.0);
        // przejście między etapami nie przestawia zegara
        for x in w.windows(2).filter(|x| x[0].etap != x[1].etap && x[0].czynne > 15.0) {
            let (a, b) = (x[0].pokazane.unwrap(), x[1].pokazane.unwrap());
            assert!((a - b).abs() < koniec * 0.05, "skok {a:.0} -> {b:.0} przy {}", x[1].etap);
        }
    }

    /// Małe archiwum mieści się w pamięci: test go nie czyta z dysku, ale zapis musi się skończyć.
    #[test]
    fn archiwum_w_pamieci_windows() {
        let k = usb();
        let (w, koniec) = przebieg(&k, 3.0 * GB, plan(&k, 3, 0.1));
        let b = blad(&w, koniec, 10.0);
        assert!(b < 0.12, "błąd {:.0}% z {koniec:.0} s", b * 100.0);
    }

    /// Szybki dysk: o czasie decyduje procesor, a test na najwyższych poziomach trwa tyle co kompresja.
    #[test]
    fn szybki_dysk_i_wolny_procesor() {
        for udzial in [0.1, 1.0] {
            let k = Komputer { cpu: 5.0 * MB, stosunek: 0.4, zapis: 1.5e9, odczyt: 3e9, bufor: 4.0 * GB, ram: 16.0 * GB, pauzy: vec![] };
            let (w, koniec) = przebieg(&k, 2.0 * GB, plan(&k, 3, udzial));
            let b = blad(&w, koniec, 5.0);
            assert!(b < 0.08, "udział {udzial}: błąd {:.0}% z {koniec:.0} s", b * 100.0);
        }
    }

    /// Pauza zatrzymuje licznik i po wznowieniu nie zmienia prognozy.
    #[test]
    fn pauza_nie_wydluza_reszty() {
        let mut k = usb();
        k.pauzy = vec![(300.0, 3600.0), (6000.0, 900.0)];
        let (w, koniec) = przebieg(&k, 40.0 * GB, plan(&k, 3, 0.1));
        let (_, bez) = przebieg(&usb(), 40.0 * GB, plan(&k, 3, 0.1));
        assert!((koniec - bez).abs() < 1.0);
        let w_pauzie: Vec<f64> = w.iter().filter(|c| c.stoi && c.teraz < 4000.0).filter_map(|c| c.pokazane).collect();
        assert!(w_pauzie.len() > 1000 && w_pauzie.iter().all(|x| x == &w_pauzie[0]), "w pauzie czas stoi");
        let b = blad(&w, koniec, 15.0);
        assert!(b < 0.10, "błąd {:.0}%", b * 100.0);
    }

    /// Bez pomiaru dysku i z podziałem na części: tempo widać dopiero z przebiegu, ale etapy się liczą.
    #[test]
    fn bez_pomiaru_i_podzial() {
        let k = Komputer { zapis: 100.0 * MB, odczyt: 100.0 * MB, bufor: 0.5 * GB, ..usb() };
        let p = Plan { czesci: 4 << 30, ..plan(&k, 0, 0.1) };
        let (w, koniec) = przebieg(&k, 40.0 * GB, p);
        let b = blad(&w, koniec, 15.0);
        assert!(b < 0.10, "podział: błąd {:.0}%", b * 100.0);
        let (w, _) = przebieg(&k, 40.0 * GB, Plan { dysk: None, ..p });
        assert!(w.iter().filter(|c| c.czynne > 5.0).all(|c| c.pokazane.is_some_and(f64::is_finite)));
    }

    /// Plik tymczasowy na szybkim dysku: czas kopii i testu na wolnym dysku docelowym jest wliczony od początku.
    #[test]
    fn dysk_tymczasowy() {
        let (a, cel) = (40.0 * GB, Szybkosc { zapis: 80.0 * MB, odczyt: 100.0 * MB });
        let plan = Plan { test_po: true, udzial_testu: 0.1, dysk: Some(cel), dysk_tmp: Some(Szybkosc { zapis: 1e9, odczyt: 2e9 }), ..Default::default() };
        let etapy = [("Kompresja", a / (100.0 * MB)), (KOPIOWANIE, a / cel.zapis), ("Test", a / cel.odczyt)];
        let koniec: f64 = etapy.iter().map(|e| e.1).sum();
        let (mut c, mut t) = (Czas::default(), 0.0);
        for (etap, ile) in etapy {
            let mut e = 0.0;
            while e < ile {
                let zr = (e / ile * a) as u64;
                let w = if etap == "Kompresja" { zr } else { 0 };
                let o = c.licz(Probka { teraz: t, etap: etap.into(), zrobione: zr, wszystko: a as u64, wynik: w, zapisane: w, cpu: t, liczylo: 12, ram_wolny: 8 << 30, ram_calosc: 16 << 30, ..Default::default() }, Some(plan));
                if t > 15.0 && t < koniec * 0.95 {
                    assert!((o.unwrap() - (koniec - t)).abs() < koniec * 0.08, "{etap} {t:.0}: {o:?} zamiast {:.0}", koniec - t);
                }
                (e, t) = (e + 1.0, t + 1.0);
            }
        }
    }

    /// Dysk zajęty przez inny program: praca staje na kilka sekund. Zegar nie może w tym czasie dojść do zera.
    #[test]
    fn zastoje() {
        let (mut c, mut zr) = (Czas::default(), 0.0f64);
        for i in 0..400 {
            let t = i as f64 * 0.25;
            // sekunda pracy, dwie sekundy przestoju: 100 sekund na całość
            zr += if t % 3.0 < 1.0 { 0.75 } else { 0.0 };
            let o = c.licz(Probka { teraz: t, etap: "Rozpakowanie".into(), zrobione: (zr * 1e6) as u64, wszystko: 100_000_000, ..Default::default() }, None);
            if t > 15.0 && t < 95.0 {
                let prawda = 100.0 - zr;
                assert!((o.unwrap() - prawda).abs() < prawda * 0.25 + 1.5, "{t}: {o:?} zamiast {prawda}");
            }
        }
    }

    /// 7z wczytuje na zapas dziesiątki porcji: pasek dochodzi do końca długo przed kompresją.
    #[test]
    fn wczytane_na_zapas() {
        let plan = Plan { na_zapas: 200_000_000, udzial_testu: 0.1, ..Default::default() };
        let mut c = Czas::default();
        for i in 0..790 {
            let t = i as f64 * 0.25;
            // 5 MB/s, 1 GB, więc 200 sekund; co 40 sekund kończy się fala i wchodzi następna
            let wczytane = ((t / 40.0) as u64 + 1) * 200_000_000;
            let o = c.licz(Probka { teraz: t, etap: "Kompresja".into(), zrobione: wczytane.min(1_000_000_000), wszystko: 1_000_000_000, ..Default::default() }, Some(plan));
            if t < 40.0 {
                assert!(o.is_none(), "{t}: {o:?}");
            } else if t > 45.0 {
                let prawda = 200.0 - t;
                // po pierwszej fali wiadomo tylko z grubsza, od drugiej dokładniej
                assert!((o.unwrap() - prawda).abs() < if t < 82.0 { 75.0 } else { 40.0 }, "{t}: {o:?} zamiast {prawda}");
            }
        }
        // całe wejście mieści się w zapasie: nie ma z czego liczyć, więc nie ma liczby
        let mut c = Czas::default();
        assert!((0..40).all(|i| c.licz(Probka { teraz: i as f64, etap: "Kompresja".into(), zrobione: 90_000_000, wszystko: 100_000_000, ..Default::default() }, Some(plan)).is_none()));
    }

    /// Samo rozpakowanie nie ma planu: jeden etap, czas z tempa.
    #[test]
    fn zadanie_bez_planu() {
        let mut c = Czas::default();
        let mut o = None;
        for i in 0..80 {
            o = c.licz(Probka { teraz: i as f64 * 0.25, etap: "Rozpakowanie".into(), zrobione: i * 25, wszystko: 10_000, ..Default::default() }, None);
        }
        // 100 B/s, zostało 8025 B
        assert!((o.unwrap() - 80.0).abs() < 3.0, "{o:?}");
        assert!(Czas::default().licz(Probka::default(), None).is_none());
    }
}
