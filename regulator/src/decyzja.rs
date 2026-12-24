//! Logika regulatora: czysta funkcja pomiar -> decyzja, bez zegara i Windows API.

pub(crate) const GB: u64 = 1 << 30;
/// Taktów w 2 sekundach (takt = 200 ms).
pub(crate) const DWIE_SEKUNDY: usize = 10;
/// Tyle CPU innych programów to zwykły szum tła.
const SZUM: f32 = 10.0;
const MOC_MIN: f32 = 5.0;
/// Przyrost mocy na takt: od zera do pełnej w 5 s.
const PRZYROST: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) enum Ekran {
    #[default]
    Zwykly,
    Pelny,
    Gra,
    Prezentacja,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct StanRam {
    pub calosc: u64,
    /// wolna pamięć fizyczna
    pub wolny: u64,
    /// ile system naprawdę może jeszcze dać (także limit pliku wymiany)
    pub do_przydzialu: u64,
    /// pamięć fizyczna naszego procesu
    pub my: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pomiar {
    pub cpu_inne: f32,
    pub cpu_my: f32,
    pub ram: StanRam,
    /// procent naładowania podczas pracy na baterii
    pub bateria: Option<u8>,
    pub ekran: Ekran,
}

/// Czego w tej chwili chcą zadania.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Popyt {
    /// wątki pracujące lub czekające na swoją kolej
    pub watki: u32,
    /// zarezerwowana pamięć: razem i bez zadań wstrzymanych
    pub ram_zajety: u64,
    pub ram_czynny: u64,
    /// pamięć, na którą czekają zadania niewstrzymane
    pub ram_czeka: u64,
    pub ktos_czeka: bool,
    /// jest zadanie w pauzie
    pub wstrzymane: bool,
}

pub(crate) struct Konfig {
    pub watki_max: u32,
    pub budzet_staly: Option<u64>,
}

/// Wszystko, co regulator pamięta między taktami.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pamiec {
    moc: f32,
    okno: [f32; DWIE_SEKUNDY],
    poz: usize,
    udzial_ram: f32,
    budzet: Option<u64>,
    bieg: u8,
    inny_bieg: u8,
    od_kiedy: usize,
}

impl Default for Pamiec {
    fn default() -> Pamiec {
        Pamiec { moc: 100.0, okno: [0.0; DWIE_SEKUNDY], poz: 0, udzial_ram: 100.0, budzet: None, bieg: 0, inny_bieg: 0, od_kiedy: 0 }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Decyzja {
    pub watki: u32,
    /// udział czasu pracy ostatniego wątku w promilach (poniżej 1000 = przerwy)
    pub promil: u32,
    pub budzet: u64,
    pub oszczednie: bool,
    pub bieg: u8,
    pub procent: u8,
    pub powod: String,
}

/// Stała rezerwa RAM dla systemu: 1/8 pamięci, od 1 do 4 GB.
pub(crate) fn rezerwa(calosc: u64) -> u64 {
    (calosc / 8).clamp(GB, 4 * GB)
}

/// Pamięć zarezerwowana, ale jeszcze niezajęta, nadal wygląda na wolną: odejmujemy ją.
pub(crate) fn naprawde_wolne(r: &StanRam, zajety: u64) -> u64 {
    r.do_przydzialu.saturating_sub(zajety.saturating_sub(r.my))
}

fn moc_przy(inne: f32) -> f32 {
    (100.0 - 1.2 * (inne - SZUM).max(0.0)).clamp(MOC_MIN, 100.0)
}

fn ktory_bieg(procent: u8) -> u8 {
    match procent {
        0 => 0,
        1..=20 => 1,
        21..=50 => 2,
        51..=85 => 3,
        _ => 4,
    }
}

pub(crate) fn decyduj(k: &Konfig, stara: &Pamiec, p: &Pomiar, d: &Popyt) -> (Pamiec, Decyzja) {
    let mut n = *stara;

    // ---------- CPU ----------
    n.okno[n.poz] = p.cpu_inne;
    n.poz = (n.poz + 1) % DWIE_SEKUNDY;
    let szczyt = n.okno.iter().fold(0.0f32, |a, &b| a.max(b));

    let mut sufit = (100.0f32, String::new());
    let mut ogranicz = |do_ilu: f32, powod: String| {
        if do_ilu < sufit.0 {
            sufit = (do_ilu, powod);
        }
    };
    match p.ekran {
        Ekran::Gra => ogranicz(20.0, "gra na pełnym ekranie".into()),
        Ekran::Pelny => ogranicz(50.0, "film lub program na pełnym ekranie".into()),
        Ekran::Prezentacja => ogranicz(50.0, "trwa prezentacja".into()),
        Ekran::Zwykly => {}
    }
    match p.bateria {
        Some(b) if b <= 20 => ogranicz(20.0, format!("bateria prawie pusta ({b}%)")),
        Some(_) => ogranicz(50.0, "praca na baterii".into()),
        None => {}
    }
    let teraz = moc_przy(p.cpu_inne).min(sufit.0);
    let spokojnie = moc_przy(szczyt).min(sufit.0);
    if teraz < n.moc {
        n.moc = teraz; // zwalnia od razu
    } else if spokojnie > n.moc {
        n.moc = (n.moc + PRZYROST).min(spokojnie); // przyspiesza po 2 s spokoju, małymi krokami
    }
    let watki = n.moc / 100.0 * k.watki_max as f32;

    // ---------- RAM ----------
    // Budżet = to, co już zajęliśmy + to, co system może dać ponad swoją rezerwę.
    let wlasne = p.ram.my.min(d.ram_zajety);
    let auto = (wlasne + p.ram.do_przydzialu).saturating_sub(rezerwa(p.ram.calosc));
    let cel = k.budzet_staly.map_or(auto, |b| b.min(auto));
    let budzet = match n.budzet {
        Some(b) if cel > b => b + (cel - b).div_ceil(4),
        _ => cel,
    };
    n.budzet = Some(budzet);

    // Udział RAM: jaka część potrzebnej pamięci jest przyznana. Gdy mimo kolejki
    // procesor i tak pracuje, brak pamięci nie jest wąskim gardłem.
    let udzial = if d.ram_czeka > 0 {
        (100.0 * d.ram_czynny as f32 / (d.ram_czynny as f32 + d.ram_czeka as f32)).max(p.cpu_my)
    } else {
        100.0
    };
    n.udzial_ram += 0.3 * (udzial - n.udzial_ram);
    if (n.udzial_ram - udzial).abs() < 1.0 {
        n.udzial_ram = udzial;
    }

    // ---------- bieg i powód ----------
    let pracuje = d.watki > 0 || d.ktos_czeka || d.ram_czynny > 0 || (!d.wstrzymane && p.cpu_my >= 3.0);
    let (procent, powod) = if !pracuje {
        (0, if d.wstrzymane { "pauza" } else { "brak zadań" }.to_string())
    } else {
        let powod = if n.udzial_ram + 1.0 < n.moc {
            if d.ram_czynny == 0 && d.ram_zajety > 0 {
                "pamięć trzymają wstrzymane zadania".into()
            } else if k.budzet_staly.is_some_and(|b| b < auto) {
                "czeka na pamięć (ustawiony limit)".into()
            } else {
                "mało wolnej pamięci".into()
            }
        } else if n.moc >= 99.0 {
            "komputer wolny, pełna moc".into()
        } else if teraz > n.moc + 0.5 && p.cpu_inne <= 2.0 * SZUM {
            "procesor się zwolnił, przyspieszam".into()
        } else if sufit.0 <= n.moc + 0.5 {
            sufit.1
        } else {
            format!("inne programy używają {:.0}% procesora", p.cpu_inne)
        };
        (n.moc.min(n.udzial_ram).round().clamp(1.0, 100.0) as u8, powod)
    };
    zmien_bieg(&mut n, ktory_bieg(procent));

    let decyzja = Decyzja {
        watki: (watki.round() as u32).max(1),
        promil: (watki * 1000.0).clamp(1.0, 1000.0) as u32,
        budzet,
        oszczednie: teraz.min(spokojnie) <= 50.0,
        bieg: n.bieg,
        procent,
        powod,
    };
    (n, decyzja)
}

/// Bieg zmienia się dopiero, gdy przez 2 s chcemy stale wyższego albo stale niższego;
/// wybierany jest najbliższy z tego okresu, więc wahania sąsiednich biegów nie blokują zmiany.
fn zmien_bieg(n: &mut Pamiec, chce: u8) {
    if chce == n.bieg {
        n.od_kiedy = 0;
        return;
    }
    let ta_sama_strona = n.od_kiedy > 0 && (chce > n.bieg) == (n.inny_bieg > n.bieg);
    n.inny_bieg = match ta_sama_strona {
        true if chce > n.bieg => chce.min(n.inny_bieg),
        true => chce.max(n.inny_bieg),
        false => chce,
    };
    n.od_kiedy = if ta_sama_strona { n.od_kiedy + 1 } else { 1 };
    // pierwszy takt zaczyna odliczanie, więc 2 s mijają po dziesięciu następnych
    if n.od_kiedy > DWIE_SEKUNDY {
        n.bieg = n.inny_bieg;
        n.od_kiedy = 0;
    }
}
