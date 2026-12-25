//! Dane naprawcze Reed-Solomon liczone na gotowych (zaszyfrowanych) danych.
//! Dane dzielą się na segmenty, segment na fragmenty 4 KB, a kolejne fragmenty trafiają
//! do kolejnych pasów. Ciągłe uszkodzenie rozkłada się więc równo na wszystkie pasy segmentu.
use crate::format::{Archiwum, Naprawa, Zrodlo};
use crate::{blad, io, Praca, Wynik};
use reed_solomon_simd::{ReedSolomonDecoder, ReedSolomonEncoder};
use std::fs::File;
use std::io::Write;
use std::path::Path;

pub fn parametry(procent: u8) -> Option<Naprawa> {
    (procent > 0).then_some(Naprawa { procent: procent.min(100), fragment: 4096, w_pasie: 8192, segment: 256 << 20 })
}

/// Podział segmentu: ile fragmentów danych, ile pasów.
struct Uklad {
    f: usize,
    n: usize,
    pasy: usize,
    procent: usize,
}
impl Uklad {
    fn nowy(r: &Naprawa, bajtow: u64) -> Uklad {
        let f = r.fragment as usize;
        let n = (bajtow as usize).div_ceil(f);
        Uklad { f, n, pasy: n.div_ceil(r.w_pasie as usize).max(1), procent: r.procent as usize }
    }
    fn danych(&self, pas: usize) -> usize {
        (self.n + self.pasy - 1 - pas) / self.pasy
    }
    fn zapas(&self, pas: usize) -> usize {
        (self.danych(pas) * self.procent).div_ceil(100).max(2)
    }
    fn zapas_razem(&self) -> usize {
        (0..self.pasy).map(|p| self.zapas(p)).sum()
    }
    /// numer pierwszego fragmentu zapasu danego pasa
    fn poz_zapasu(&self, pas: usize) -> usize {
        (0..pas).map(|p| self.zapas(p)).sum()
    }
}

fn segmenty(dane: u64, r: &Naprawa) -> impl Iterator<Item = (u64, u64)> + '_ {
    (0..dane.div_ceil(r.segment)).map(move |i| (i * r.segment, r.segment.min(dane - i * r.segment)))
}

/// Fragmenty zapasu + dwie tabele skrótów (8 B na fragment).
pub fn rozmiar_sekcji(dane: u64, r: Option<Naprawa>) -> u64 {
    let Some(r) = r else { return 0 };
    segmenty(dane, &r)
        .map(|(_, dl)| {
            let u = Uklad::nowy(&r, dl);
            (u.zapas_razem() * u.f + 16 * (u.n + u.zapas_razem())) as u64
        })
        .sum()
}

fn skrot8(d: &[u8]) -> [u8; 8] {
    blake3::hash(d).as_bytes()[..8].try_into().unwrap()
}

fn rownolegle<T: Send>(n: usize, watki: usize, f: impl Fn(usize) -> Wynik<T> + Sync) -> Wynik<Vec<T>> {
    let nr = std::sync::atomic::AtomicUsize::new(0);
    let wyn = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..watki.clamp(1, n.max(1)) {
            s.spawn(|| loop {
                let i = nr.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= n {
                    break;
                }
                let w = f(i);
                wyn.lock().unwrap().push((i, w));
            });
        }
    });
    let mut v = wyn.into_inner().map_err(|_| "błąd wątku")?;
    if v.len() != n {
        return blad("błąd wątku");
    }
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

/// Zapas dla jednego segmentu (`d` dopełnione zerami do pełnych fragmentów).
fn zapas_segmentu(d: &[u8], u: &Uklad, pr: &Praca) -> Wynik<Vec<u8>> {
    let v = rownolegle(u.pasy, pr.reg.watki(), |pas| {
        let mut e = ReedSolomonEncoder::new(u.danych(pas), u.zapas(pas), u.f).map_err(|e| e.to_string())?;
        for i in 0..u.danych(pas) {
            if i % 16 == 0 {
                pr.dalej()?;
            }
            let p = (pas + i * u.pasy) * u.f;
            e.add_original_shard(&d[p..p + u.f]).map_err(|e| e.to_string())?;
        }
        let w = e.encode().map_err(|e| e.to_string())?;
        Ok(w.recovery_iter().flatten().copied().collect::<Vec<u8>>())
    })?;
    Ok(v.concat())
}

fn skroty(d: &[u8], f: usize) -> Vec<u8> {
    d.chunks(f).flat_map(skrot8).collect()
}

/// Pamięć potrzebna do policzenia lub użycia zapasu.
pub fn pamiec(dane: u64, r: &Naprawa) -> u64 {
    r.segment.min(dane) * (200 + 2 * r.procent as u64) / 100 + (32 << 20)
}

/// Czyta dane archiwum i dopisuje sekcję naprawczą do `wy`.
pub fn zapisz(zr: &Zrodlo, start: u64, dane: u64, r: &Naprawa, wy: &mut impl Write, pr: &Praca) -> Wynik<()> {
    let mut tab = Vec::new();
    for (poz, dl) in segmenty(dane, r) {
        let u = Uklad::nowy(r, dl);
        let mut d = vec![0; u.n * u.f];
        // porcjami: na wolnym dysku cały segment to kilkanaście sekund bez ruchu paska i bez reakcji na pauzę
        for (i, c) in d[..dl as usize].chunks_mut(8 << 20).enumerate() {
            pr.dalej()?;
            if pr.postep.mierz(&pr.postep.czas_dysku, || zr.czytaj(c, start + poz + i as u64 * (8 << 20)))? != c.len() {
                return blad("archiwum jest ucięte");
            }
            pr.postep.dodaj(c.len() as u64);
        }
        let z = pr.postep.mierz(&pr.postep.czas_cpu, || zapas_segmentu(&d, &u, pr))?;
        tab.extend(skroty(&d, u.f));
        tab.extend(skroty(&z, u.f));
        wy.write_all(&z).map_err(|e| format!("błąd zapisu: {e}"))?;
    }
    wy.write_all(&tab).and_then(|_| wy.write_all(&tab)).map_err(|e| format!("błąd zapisu: {e}"))
}

#[derive(Default, Debug, Clone, serde::Serialize)]
pub struct Stan {
    pub fragmentow: u64,
    pub uszkodzone: u64,
    /// pasy, w których uszkodzeń jest więcej niż zapasu
    pub stracone_pasy: u64,
    pub naglowek_uszkodzony: bool,
}

/// Sprawdza fragmenty; gdy podano `wy`, zapisuje tam naprawione dane (od pozycji `start`).
fn przejdz(a: &Archiwum, wy: Option<&File>, pr: &Praca) -> Wynik<Stan> {
    let r = a.nag.naprawa.ok_or("to archiwum nie ma danych naprawczych")?;
    let mut st = Stan { naglowek_uszkodzony: a.nag_zapasowy, ..Default::default() };
    let dane = a.nag.dane;
    let zapas_b: u64 = segmenty(dane, &r).map(|(_, dl)| { let u = Uklad::nowy(&r, dl); (u.zapas_razem() * u.f) as u64 }).sum();
    let tab_b = (rozmiar_sekcji(dane, Some(r)) - zapas_b) / 2;
    let (mut pz, mut pt) = (a.start + dane, a.start + dane + zapas_b);
    let czytaj = |poz: u64, ile: usize| -> Wynik<Vec<u8>> {
        // brakujący koniec pliku lub nieczytelny sektor = zera, czyli fragment uszkodzony
        let mut v = vec![0; ile];
        if a.zr.czytaj(&mut v, poz).is_err() {
            for (i, c) in v.chunks_mut(r.fragment as usize).enumerate() {
                c.fill(0);
                let _ = a.zr.czytaj(c, poz + i as u64 * r.fragment as u64);
            }
        }
        Ok(v)
    };
    for (poz, dl) in segmenty(dane, &r) {
        let u = Uklad::nowy(&r, dl);
        let mut d = czytaj(a.start + poz, dl as usize)?;
        d.resize(u.n * u.f, 0);
        let razem = u.n + u.zapas_razem();
        let z = czytaj(pz, u.zapas_razem() * u.f)?;
        let (t1, t2) = (czytaj(pt, razem * 8)?, czytaj(pt + tab_b, razem * 8)?);
        pz += z.len() as u64;
        pt += razem as u64 * 8;
        let zgodny = |i: usize, f: &[u8]| {
            let s = skrot8(f);
            s == t1[i * 8..i * 8 + 8] || s == t2[i * 8..i * 8 + 8]
        };
        let wyn = rownolegle(u.pasy, pr.reg.watki(), |pas| {
            let zle: Vec<usize> = (0..u.danych(pas)).filter(|i| { let k = pas + i * u.pasy; !zgodny(k, &d[k * u.f..][..u.f]) }).collect();
            pr.dalej()?;
            let pz0 = u.poz_zapasu(pas);
            let zdrowe: Vec<usize> = (0..u.zapas(pas)).filter(|j| zgodny(u.n + pz0 + j, &z[(pz0 + j) * u.f..][..u.f])).collect();
            let zle_ile = zle.len() + u.zapas(pas) - zdrowe.len();
            if zle.len() > zdrowe.len() {
                return Ok((zle_ile, true, vec![]));
            }
            if zle.is_empty() || wy.is_none() {
                return Ok((zle_ile, false, vec![]));
            }
            let mut dek = ReedSolomonDecoder::new(u.danych(pas), u.zapas(pas), u.f).map_err(|e| e.to_string())?;
            let mut nast = zle.iter().peekable();
            for i in 0..u.danych(pas) {
                if nast.peek() == Some(&&i) {
                    nast.next();
                    continue;
                }
                let k = (pas + i * u.pasy) * u.f;
                dek.add_original_shard(i, &d[k..k + u.f]).map_err(|e| e.to_string())?;
            }
            for &j in zdrowe.iter().take(zle.len()) {
                dek.add_recovery_shard(j, &z[(pz0 + j) * u.f..][..u.f]).map_err(|e| e.to_string())?;
            }
            let w = dek.decode().map_err(|e| e.to_string())?;
            let mut popr = vec![];
            for &i in &zle {
                let f = w.restored_original(i).ok_or("naprawa nie powiodła się")?.to_vec();
                let k = pas + i * u.pasy;
                // tabela mogła ucierpieć w obu kopiach; wtedy o wyniku rozstrzyga skrót bloku
                popr.push((k, f));
            }
            Ok((zle_ile, false, popr))
        })?;
        for (ile, stracony, popr) in wyn {
            st.uszkodzone += ile as u64;
            st.stracone_pasy += stracony as u64;
            for (k, f) in popr {
                d[k * u.f..][..u.f].copy_from_slice(&f);
            }
        }
        st.fragmentow += razem as u64;
        if let Some(f) = wy {
            crate::format::pisz_od(f, &d[..dl as usize], a.start + poz).map_err(|e| format!("błąd zapisu: {e}"))?;
        }
        pr.postep.dodaj(dl);
    }
    Ok(st)
}

pub fn sprawdz(a: &Archiwum, pr: &Praca) -> Wynik<Stan> {
    pr.postep.etap("Kontrola fragmentów", a.nag.dane);
    przejdz(a, None, pr)
}

/// Tworzy naprawioną kopię `cel`; oryginału nie zmienia.
pub fn napraw(we: &Path, cel: &Path, pr: &Praca) -> Wynik<Stan> {
    if cel.exists() {
        return blad(format!("plik „{}” już istnieje", cel.display()));
    }
    let a = Archiwum::otworz(we)?;
    let Some(r) = a.nag.naprawa else { return blad("to archiwum nie ma danych naprawczych") };
    let _ram = pr.reg.rezerwuj(pamiec(a.nag.dane, &r), &pr.st).ok_or(crate::ANULOWANO)?;
    let tmp = crate::pakuj::tymczasowy(cel);
    let wynik = (|| {
        let f = File::options().read(true).write(true).create_new(true).open(&tmp).map_err(|e| io("nie mogę utworzyć", &tmp, e))?;
        pr.postep.etap("Naprawa", a.nag.dane);
        let st = przejdz(&a, Some(&f), pr)?;
        if st.stracone_pasy > 0 {
            return blad(format!(
                "uszkodzeń jest więcej, niż obejmuje zapas ({}% danych naprawczych): {} złych fragmentów z {}. Naprawa niemożliwa.",
                r.procent, st.uszkodzone, st.fragmentow
            ));
        }
        drop(f);
        crate::pakuj::dokoncz(&tmp, &a.nag, a.start as usize, None, pr)?;
        // niezależna kontrola naprawionej kopii
        let n = Archiwum::otworz(&tmp)?;
        let po = sprawdz(&n, pr)?;
        let b = n.zr.wez(n.start + n.nag.indeks.0, n.nag.indeks.1)?;
        if po.uszkodzone > 0 || crate::format::skrot(&b) != n.nag.indeks_skrot {
            return blad("naprawa nie powiodła się: wynik nie przeszedł kontroli");
        }
        drop(n);
        std::fs::rename(&tmp, cel).map_err(|e| io("nie mogę zapisać", cel, e))?;
        Ok(st)
    })();
    if wynik.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    wynik
}
