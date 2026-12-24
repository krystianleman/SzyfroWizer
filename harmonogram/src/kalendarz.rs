//! Terminy: presety, najbliższe uruchomienie, wyzwalacz dla Harmonogramu zadań Windows.
use crate::Wynik;
use serde::{Deserialize, Serialize};

/// Data i godzina lokalna, do minuty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Chwila {
    pub rok: i32,
    pub mies: u8,
    pub dzien: u8,
    pub godz: u8,
    pub min: u8,
}

pub fn dni_miesiaca(rok: i32, mies: u8) -> u8 {
    match mies {
        2 if rok % 4 == 0 && (rok % 100 != 0 || rok % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Chwila {
    pub fn teraz() -> Chwila {
        extern "system" {
            fn GetLocalTime(t: *mut [u16; 8]);
        }
        let mut t = [0u16; 8];
        // SAFETY: SYSTEMTIME to 8 liczb u16: rok, miesiąc, dzień tygodnia, dzień, godzina, minuta, sekunda, ms
        unsafe { GetLocalTime(&mut t) };
        Chwila { rok: t[0] as i32, mies: t[1] as u8, dzien: t[3] as u8, godz: t[4] as u8, min: t[5] as u8 }
    }
    /// 1 = poniedziałek … 7 = niedziela
    pub fn dzien_tygodnia(&self) -> u8 {
        // wzór Sakamoto: 0 = niedziela
        let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let y = if self.mies < 3 { self.rok - 1 } else { self.rok };
        let d = (y + y / 4 - y / 100 + y / 400 + t[self.mies as usize - 1] + self.dzien as i32).rem_euclid(7);
        if d == 0 { 7 } else { d as u8 }
    }
    fn jutro(self) -> Chwila {
        if self.dzien < dni_miesiaca(self.rok, self.mies) {
            Chwila { dzien: self.dzien + 1, ..self }
        } else if self.mies < 12 {
            Chwila { dzien: 1, mies: self.mies + 1, ..self }
        } else {
            Chwila { dzien: 1, mies: 1, rok: self.rok + 1, ..self }
        }
    }
    pub fn iso(&self) -> String {
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:00", self.rok, self.mies, self.dzien, self.godz, self.min)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Kiedy {
    /// codziennie | co_tydzien | co_miesiac
    pub co: String,
    /// GG:MM
    pub godzina: String,
    /// 1 = poniedziałek … 7 = niedziela
    pub dzien_tygodnia: u8,
    /// 1-31; w krótszym miesiącu ostatni dzień
    pub dzien_miesiaca: u8,
}
impl Default for Kiedy {
    fn default() -> Self {
        Kiedy { co: "codziennie".into(), godzina: "18:00".into(), dzien_tygodnia: 1, dzien_miesiaca: 1 }
    }
}

impl Kiedy {
    fn czas(&self) -> Wynik<(u8, u8)> {
        let zla = || format!("nieprawidłowa godzina „{}”, wpisz np. 18:00", self.godzina);
        let (g, m) = self.godzina.split_once(':').ok_or_else(zla)?;
        let cyfry = |s: &str| (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        if !cyfry(g) || m.len() != 2 || !cyfry(m) {
            return Err(zla());
        }
        let (g, m) = (g.parse().map_err(|_| zla())?, m.parse().map_err(|_| zla())?);
        if g > 23 || m > 59 { Err(zla()) } else { Ok((g, m)) }
    }
    pub fn sprawdz(&self) -> Wynik<()> {
        self.czas()?;
        match self.co.as_str() {
            "codziennie" => Ok(()),
            "co_tydzien" if (1..=7).contains(&self.dzien_tygodnia) => Ok(()),
            "co_miesiac" if (1..=31).contains(&self.dzien_miesiaca) => Ok(()),
            "co_tydzien" | "co_miesiac" => Err("nieprawidłowy dzień".into()),
            _ => Err(format!("nieznany termin „{}”", self.co)),
        }
    }
    fn pasuje(&self, c: &Chwila) -> bool {
        match self.co.as_str() {
            "co_tydzien" => c.dzien_tygodnia() == self.dzien_tygodnia,
            "co_miesiac" => c.dzien == self.dzien_miesiaca.min(dni_miesiaca(c.rok, c.mies)),
            _ => true,
        }
    }
    /// Najbliższy termin po `teraz`.
    pub fn nastepny(&self, teraz: Chwila) -> Wynik<Chwila> {
        self.sprawdz()?;
        let (godz, min) = self.czas()?;
        let mut c = Chwila { godz, min, ..teraz };
        while c <= teraz || !self.pasuje(&c) {
            c = c.jutro();
        }
        Ok(c)
    }
    /// Wyzwalacze w XML Harmonogramu zadań.
    pub fn xml(&self, teraz: Chwila) -> Wynik<String> {
        const M: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        const D: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
        let start = self.nastepny(teraz)?.iso();
        let wyzwalacz = |s: String| format!("<CalendarTrigger><StartBoundary>{start}</StartBoundary><Enabled>true</Enabled>{s}</CalendarTrigger>");
        Ok(match self.co.as_str() {
            "co_tydzien" => wyzwalacz(format!("<ScheduleByWeek><DaysOfWeek><{}/></DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek>", D[self.dzien_tygodnia as usize - 1])),
            "co_miesiac" => {
                let d = self.dzien_miesiaca;
                // luty zawsze przez „ostatni dzień”, gdy dzień jest późniejszy niż 28: rok przestępny też się zgadza dla 29-31
                let (ma, krotsze): (Vec<_>, Vec<_>) = (1..=12u8).partition(|m| d <= dni_miesiaca(2025, *m));
                let mies = |v: Vec<u8>, dzien: String| {
                    let m: String = v.iter().map(|m| format!("<{}/>", M[*m as usize - 1])).collect();
                    wyzwalacz(format!("<ScheduleByMonth><DaysOfMonth><Day>{dzien}</Day></DaysOfMonth><Months>{m}</Months></ScheduleByMonth>"))
                };
                let mut w = mies(ma, d.to_string());
                if !krotsze.is_empty() {
                    w += &mies(krotsze, "Last".into());
                }
                w
            }
            _ => wyzwalacz("<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".into()),
        })
    }
}
