use super::*;

const SZYBKI: Kdf = Kdf::Argon2id { mib: 8, przebiegi: 1, watki: 1 };

fn d(h: &str) -> Dostep {
    Dostep { haslo: h.into(), plik_klucz: None, prywatny: None, komputer: vec![] }
}
fn kl(p: &KluczPrywatny) -> Dostep {
    Dostep { haslo: String::new(), plik_klucz: None, prywatny: Some(p.clone()), komputer: vec![] }
}
fn na_haslo(dostep: &Dostep) -> NowyZamek<'_> {
    NowyZamek::Haslo { kdf: SZYBKI, dostep }
}
fn w1() -> Vec<Warstwa> {
    czytaj_kaskade("kaskada2").unwrap()
}
/// Komunikat odmowy; `Klucze` celowo nie mają Debug, więc bez `unwrap_err`.
fn odmowa(k: &Krypto, d: &Dostep) -> String {
    k.otworz(d).err().expect("miało nie otworzyć")
}
fn otwiera(k: &Krypto, d: &Dostep, szyfrogram: &[u8]) {
    assert_eq!(k.otworz(d).unwrap().odszyfruj(1, szyfrogram.to_vec()).unwrap(), b"tajne dane");
}
fn json(k: &Krypto) -> String {
    serde_json::to_string(k).unwrap()
}

// ---------- szyfry ----------

#[test]
fn kazdy_szyfr_i_dlugosc() {
    let dane: Vec<u8> = (0..100_003u32).map(|i| (i * 7 % 251) as u8).collect();
    for (szyfr, nazwa, dl) in WSZYSTKIE {
        for &bity in dl {
            let w = vec![Warstwa { szyfr, bity }];
            assert_eq!(czytaj_kaskade(&format!("{nazwa}-{bity}")).unwrap(), w);
            let (_, k) = Krypto::nowe(w, &[na_haslo(&d("a"))]).unwrap();
            for proba in [&dane[..], &[], &dane[..1]] {
                let c = k.szyfruj(7, proba.to_vec()).unwrap();
                assert!(proba.len() < 16 || !c.windows(16).any(|x| x == &proba[..16]), "{nazwa}");
                assert_eq!(k.odszyfruj(7, c.clone()).unwrap(), proba, "{nazwa}-{bity}");
                assert!(k.odszyfruj(8, c.clone()).is_err(), "inny numer bloku: {nazwa}");
                for i in [0, c.len() / 2, c.len() - 1] {
                    let mut z = c.clone();
                    z[i] ^= 1;
                    assert!(k.odszyfruj(7, z).is_err(), "zmiana bitu: {nazwa}-{bity}");
                }
            }
            assert!(k.odszyfruj(7, vec![1, 2, 3]).is_err());
        }
    }
}

#[test]
fn limity_i_zle_opisy() {
    let s = [0u8; 32];
    for k in [
        Kdf::Argon2id { mib: 1 << 20, przebiegi: 1, watki: 1 },
        Kdf::Argon2id { mib: 4096, przebiegi: 64, watki: 1 },
        Kdf::Argon2id { mib: 8, przebiegi: 0, watki: 1 },
        Kdf::Scrypt { log_n: 22, r: 32, p: 1 },
        Kdf::Scrypt { log_n: 22, r: 8, p: 16 },
        Kdf::Scrypt { log_n: 255, r: 1, p: 1 },
        Kdf::Pbkdf2 { rundy: 1 },
        Kdf::Pbkdf2 { rundy: u32::MAX },
    ] {
        assert!(k.licz(b"x", &s).is_err(), "{k:?}");
    }
    for nazwa in ["argon2id", "scrypt", "pbkdf2"] {
        for sila in 0..3 {
            Kdf::wybierz(nazwa, sila).unwrap().sprawdz_limity().unwrap();
        }
    }
    assert!(czytaj_kaskade("aes-gcm+des").is_err() && czytaj_kaskade("aes-gcm-siv-192").is_err());
    assert!(Krypto::nowe(vec![], &[na_haslo(&d("a"))]).is_err());
    assert!(Krypto::nowe(vec![Warstwa { szyfr: Aegis256, bity: 128 }], &[na_haslo(&d("a"))]).is_err());
}

// ---------- hasła ----------

#[test]
fn hasla_i_zmiana_hasla() {
    for kdf in [SZYBKI, Kdf::Scrypt { log_n: 10, r: 8, p: 1 }, Kdf::Pbkdf2 { rundy: 10_000 }] {
        let stare = d("zażółć");
        let w = czytaj_kaskade("kaskada3").unwrap();
        let (kr, k) = Krypto::nowe(w, &[NowyZamek::Haslo { kdf, dostep: &stare }]).unwrap();
        let c = k.szyfruj(1, b"tajne dane".to_vec()).unwrap();
        otwiera(&kr, &stare, &c);
        for zle in [d("zazolc"), d("")] {
            assert!(odmowa(&kr, &zle).starts_with("HASLO:"));
        }
        let nowe = Dostep { haslo: "nowe".into(), plik_klucz: Some([9; 32]), prywatny: None, komputer: vec![] };
        let n = kr.zmien_haslo(&stare, &nowe).unwrap();
        otwiera(&n, &nowe, &c);
        let inny_plik = Dostep { haslo: "nowe".into(), plik_klucz: Some([8; 32]), prywatny: None, komputer: vec![] };
        for zle in [d("nowe"), stare.clone(), inny_plik] {
            assert!(odmowa(&n, &zle).starts_with("HASLO:"));
        }
        assert!(kr.zmien_haslo(&d("złe"), &nowe).is_err() && kr.zmien_haslo(&stare, &d("")).is_err());
    }
}

#[test]
fn sam_plik_klucz() {
    let plik = Dostep { haslo: String::new(), plik_klucz: Some([5; 32]), prywatny: None, komputer: vec![] };
    let (kr, k) = Krypto::nowe(w1(), &[na_haslo(&plik)]).unwrap();
    let c = k.szyfruj(1, b"tajne dane".to_vec()).unwrap();
    otwiera(&kr, &plik, &c);
    assert!(kr.otworz(&d("x")).is_err());
}

// ---------- klucze prywatne ----------

#[test]
fn zamknij_prywatnym_otworz_prywatnym() {
    let p = KluczPrywatny::generuj().unwrap();
    let (kr, k) = Krypto::nowe(w1(), &[NowyZamek::Klucz(&p.publiczny())]).unwrap();
    let c = k.szyfruj(1, b"tajne dane".to_vec()).unwrap();
    // nagłówek i klucz przechodzą przez zapis, jak w prawdziwym archiwum
    let kr: Krypto = serde_json::from_str(&json(&kr)).unwrap();
    let p2 = KluczPrywatny::wczytaj(&p.zapisz(None).unwrap(), None).unwrap();
    otwiera(&kr, &kl(&p2), &c);
}

#[test]
fn zamknij_publicznym_otworz_prywatnym() {
    let p = KluczPrywatny::generuj().unwrap();
    let publ = KluczPubliczny::wczytaj(&p.publiczny().zapisz()).unwrap();
    assert_eq!(publ, p.publiczny());
    let (kr, k) = Krypto::nowe(w1(), &[NowyZamek::Klucz(&publ)]).unwrap();
    otwiera(&kr, &kl(&p), &k.szyfruj(1, b"tajne dane".to_vec()).unwrap());
    assert!(kr.zamki[0].opis().contains(&p.odcisk()));
}

#[test]
fn obcy_i_publiczny_nie_otwieraja() {
    let (p, obcy) = (KluczPrywatny::generuj().unwrap(), KluczPrywatny::generuj().unwrap());
    let publ = p.publiczny();
    let (kr, _) = Krypto::nowe(w1(), &[NowyZamek::Klucz(&publ)]).unwrap();
    for zle in [kl(&obcy), d("hasło"), d("")] {
        assert!(odmowa(&kr, &zle).starts_with("HASLO:"));
    }
    // pliku publicznego nie da się podać jako prywatnego
    assert!(KluczPrywatny::wczytaj(&publ.zapisz(), None).is_err());
    assert!(KluczPubliczny::wczytaj(&p.zapisz(None).unwrap()).is_err());

    // Obcy klucz z podrobionym odciskiem w zamku: dalej nie otwiera, bo sekrety są inne.
    let mut podrobiony = kr.clone();
    let Zamek::Klucz { odcisk, .. } = &mut podrobiony.zamki[0] else { panic!() };
    *odcisk = obcy.odcisk();
    assert!(podrobiony.otworz(&kl(&obcy)).is_err());

    // Każda z dwóch połówek osobno nie wystarcza: tylko X25519 albo tylko ML-KEM właściciela.
    let (s, kek) = publ.zamknij().unwrap();
    assert_eq!(*p.otworz(&s).unwrap(), *kek);
    for polowa in 0..2 {
        let (o, _) = obcy.publiczny().zamknij().unwrap();
        let mix = match polowa {
            0 => klucze::Szyfrogramy { x25519: s.x25519, mlkem: o.mlkem },
            _ => klucze::Szyfrogramy { x25519: o.x25519, mlkem: s.mlkem.clone() },
        };
        assert_ne!(*p.otworz(&mix).unwrap(), *kek);
        assert_ne!(*obcy.otworz(&mix).unwrap(), *kek);
    }
}

#[test]
fn haslo_i_klucz_naraz() {
    let (p, q) = (KluczPrywatny::generuj().unwrap(), KluczPrywatny::generuj().unwrap());
    let h = d("hasło");
    let (kr, k) = Krypto::nowe(w1(), &[na_haslo(&h), NowyZamek::Klucz(&p.publiczny())]).unwrap();
    let c = k.szyfruj(1, b"tajne dane".to_vec()).unwrap();
    otwiera(&kr, &h, &c);
    otwiera(&kr, &kl(&p), &c);
    // jedno dobre wystarcza, nawet gdy drugie jest złe
    otwiera(&kr, &Dostep { haslo: "złe".into(), plik_klucz: None, prywatny: Some(p.clone()), komputer: vec![] }, &c);
    otwiera(&kr, &Dostep { haslo: "hasło".into(), plik_klucz: None, prywatny: Some(q.clone()), komputer: vec![] }, &c);
    // zbędny plik-klucz nie przeszkadza zamkowi na samo hasło
    otwiera(&kr, &Dostep { haslo: "hasło".into(), plik_klucz: Some([1; 32]), prywatny: None, komputer: vec![] }, &c);
    assert!(kr.otworz(&Dostep { haslo: "złe".into(), plik_klucz: None, prywatny: Some(q), komputer: vec![] }).is_err());

    // właściciel klucza może ustawić nowe hasło bez starego
    let n = kr.zmien_haslo(&kl(&p), &d("nowe")).unwrap();
    otwiera(&n, &d("nowe"), &c);
    otwiera(&n, &kl(&p), &c);
    assert!(n.otworz(&h).is_err());
}

#[test]
fn dodaj_i_usun_zamek() {
    let (p, q) = (KluczPrywatny::generuj().unwrap(), KluczPrywatny::generuj().unwrap());
    let (a, b) = (d("a"), d("b"));
    let (k0, k) = Krypto::nowe(w1(), &[na_haslo(&a)]).unwrap();
    // dane zaszyfrowane raz, na początku; każdy kolejny nagłówek ma je otwierać
    let c = k.szyfruj(1, b"tajne dane".to_vec()).unwrap();
    assert!(k0.dodaj_zamek(&d("złe"), na_haslo(&b)).is_err());
    let k1 = k0.dodaj_zamek(&a, NowyZamek::Klucz(&p.publiczny())).unwrap();
    let k2 = k1.dodaj_zamek(&kl(&p), na_haslo(&b)).unwrap();
    let k3 = k2.dodaj_zamek(&b, NowyZamek::Klucz(&q.publiczny())).unwrap();
    assert_eq!(k3.zamki[..3], k2.zamki[..], "istniejące zamki bez zmian");
    for x in [&a, &b, &kl(&p), &kl(&q)] {
        otwiera(&k3, x, &c);
    }
    assert!(k3.dodaj_zamek(&a, NowyZamek::Klucz(&p.publiczny())).is_err(), "ten sam klucz drugi raz");
    assert!(k3.zmien_haslo(&kl(&p), &d("x")).is_err(), "dwa hasła: nie wiadomo, które");

    let k4 = k3.usun_zamek(&b, 0).unwrap(); // hasło „a”
    assert!(k4.otworz(&a).is_err());
    for x in [&b, &kl(&p), &kl(&q)] {
        otwiera(&k4, x, &c);
    }
    assert!(k4.usun_zamek(&b, 3).is_err() && k4.usun_zamek(&a, 0).is_err());
    let k6 = k4.usun_zamek(&b, 0).unwrap().usun_zamek(&b, 1).unwrap();
    assert_eq!(k6.zamki.len(), 1);
    otwiera(&k6, &b, &c);
    assert!(k6.usun_zamek(&b, 0).is_err(), "ostatni zamek");
}

#[test]
fn osiem_zamkow_miesci_sie_w_naglowku() {
    let kl8: Vec<_> = (0..8).map(|_| KluczPrywatny::generuj().unwrap()).collect();
    let publ: Vec<_> = kl8.iter().map(|p| p.publiczny()).collect();
    let z: Vec<_> = publ.iter().map(NowyZamek::Klucz).collect();
    let (kr, _) = Krypto::nowe(czytaj_kaskade("kaskada3").unwrap(), &z).unwrap();
    let dl = json(&kr).len();
    println!("nagłówek z 8 zamkami na klucz: {dl} bajtów");
    assert!(dl < 24 * 1024, "{dl}");
    assert!(kr.dodaj_zamek(&kl(&kl8[7]), na_haslo(&d("x"))).is_err(), "dziewiąty");
}

// ---------- podmiana ----------

#[test]
fn podmiana_warstw_i_listy_zamkow() {
    let p = KluczPrywatny::generuj().unwrap();
    let h = d("h");
    let publ = p.publiczny();
    let (kr, _) = Krypto::nowe(w1(), &[na_haslo(&h), NowyZamek::Klucz(&publ)]).unwrap();
    let (inne, _) = Krypto::nowe(w1(), &[na_haslo(&h)]).unwrap();
    let mut zle = Vec::new();
    let mut z = kr.clone();
    z.warstwy.pop();
    zle.push(z);
    let mut z = kr.clone();
    z.warstwy.swap(0, 1);
    zle.push(z);
    let mut z = kr.clone();
    z.warstwy[0].bity = 128;
    zle.push(z);
    let mut z = kr.clone();
    z.zamki.swap(0, 1);
    zle.push(z);
    let mut z = kr.clone();
    z.zamki.push(inne.zamki[0].clone());
    zle.push(z);
    for (i, z) in zle.iter().enumerate() {
        for x in [&h, &kl(&p)] {
            assert!(z.otworz(x).is_err(), "podmiana {i}");
        }
    }
    // wycięcie zamka poza programem widzi ten, kto otwiera pozostałym
    let mut z = kr.clone();
    z.zamki.remove(0);
    assert!(odmowa(&z, &kl(&p)).contains("podpis"));
}

/// Zmiana dowolnego bajtu zapisanego nagłówka: albo się nie wczyta, albo nie otworzy ŻADNYM zamkiem.
#[test]
fn zmiana_kazdego_bajtu_wykryta() {
    let p = KluczPrywatny::generuj().unwrap();
    let h = d("h");
    let (kr, _) = Krypto::nowe(w1(), &[na_haslo(&h), NowyZamek::Klucz(&p.publiczny())]).unwrap();
    let t = json(&kr).into_bytes();
    let (mut niewczytane, mut odrzucone) = (0, 0);
    for i in 0..t.len() {
        for maska in [1u8, 2, 0x20] {
            let mut z = t.clone();
            z[i] ^= maska;
            let Ok(k) = serde_json::from_slice::<Krypto>(&z) else {
                niewczytane += 1;
                continue;
            };
            assert!(k.otworz(&kl(&p)).is_err(), "klucz, bajt {i} maska {maska}: {}", String::from_utf8_lossy(&z));
            // hasło liczy się wolno: co siódma zmiana w długim szyfrogramie, reszta zawsze
            if t.len() - i < 400 || i < 400 || i % 7 == 0 {
                assert!(k.otworz(&h).is_err(), "hasło, bajt {i} maska {maska}");
            }
            odrzucone += 1;
        }
    }
    println!("nagłówek {} bajtów: {niewczytane} zmian niewczytanych, {odrzucone} odrzuconych", t.len());
    assert!(odrzucone > 1000);
}

/// To samo na poziomie bajtów pól zamka (bez pośrednictwa base64) i samego opakowania, bez podpisu listy.
#[test]
fn zmiana_kazdego_bajtu_pola_klucza() {
    let p = KluczPrywatny::generuj().unwrap();
    let (kr, _) = Krypto::nowe(w1(), &[NowyZamek::Klucz(&p.publiczny())]).unwrap();
    for pole in 0..4 {
        for i in 0..2000 {
            let mut z = kr.clone();
            let Zamek::Klucz { x25519, mlkem, nonce, klucz, .. } = &mut z.zamki[0] else { panic!() };
            let b: &mut [u8] = [&mut x25519[..], &mut mlkem[..], &mut nonce[..], &mut klucz[..]].into_iter().nth(pole).unwrap();
            let Some(x) = b.get_mut(i) else { break };
            *x ^= 0x80; // także najstarszy bit X25519, który sama krzywa ignoruje
            let e = odmowa(&z, &kl(&p));
            assert!(!e.contains("podpis"), "ma to wykryć już opakowanie: pole {pole}, bajt {i}: {e}");
        }
    }
}

// ---------- pliki kluczy ----------

#[test]
fn plik_klucza_z_haslem() {
    let p = KluczPrywatny::generuj().unwrap();
    let t = p.zapisz_z(Some("sezam"), SZYBKI).unwrap();
    assert!(KluczPrywatny::chroniony(&t));
    for zle in [None, Some(""), Some("Sezam")] {
        assert!(KluczPrywatny::wczytaj(&t, zle).err().unwrap().starts_with("HASLO:"));
    }
    let q = KluczPrywatny::wczytaj(&t, Some("sezam")).unwrap();
    // tekst jawny zawiera cały sekret, więc równość tekstów = równość kluczy
    assert_eq!(q.zapisz(None).unwrap(), p.zapisz(None).unwrap());
    assert!(p.zapisz(Some("")).is_err());

    let jawny = p.zapisz(None).unwrap();
    assert!(!KluczPrywatny::chroniony(&jawny) && !KluczPrywatny::chroniony("śmieci"));
    let sekret = jawny.lines().find(|l| l.starts_with("klucz: ")).unwrap();
    assert!(!t.contains(sekret));
    assert!(!format!("{p:?}").contains(&sekret[7..20]) && format!("{p:?}").contains(&p.odcisk()));
}

#[test]
fn plik_klucza_domyslna_ochrona() {
    let p = KluczPrywatny::generuj().unwrap();
    let t = p.zapisz(Some("sezam")).unwrap();
    assert!(t.contains("ochrona: argon2id 256 3 4\n"));
    assert_eq!(KluczPrywatny::wczytaj(&t, Some("sezam")).unwrap().odcisk(), p.odcisk());
}

#[test]
fn uszkodzony_plik_klucza() {
    let p = KluczPrywatny::generuj().unwrap();
    let (pryw, publ) = (p.zapisz(None).unwrap(), p.publiczny().zapisz());
    let chr = p.zapisz_z(Some("x"), SZYBKI).unwrap();
    for (t, prywatny) in [(&pryw, true), (&chr, true), (&publ, false)] {
        for i in 0..t.len() {
            let mut z = t.clone().into_bytes();
            z[i] ^= 1;
            let Ok(z) = String::from_utf8(z) else { continue };
            let ok = if prywatny { KluczPrywatny::wczytaj(&z, Some("x")).is_ok() } else { KluczPubliczny::wczytaj(&z).is_ok() };
            assert!(!ok, "bajt {i}: {z}");
        }
    }
    // CRLF, BOM i puste wiersze z edytora nie psują klucza
    let win = format!("\u{feff}{}\r\n\r\n", pryw.replace('\n', "\r\n"));
    assert_eq!(KluczPrywatny::wczytaj(&win, None).unwrap().odcisk(), p.odcisk());
    for smiec in ["", "abc", "SzyfroWizer - klucz prywatny", &"x".repeat(1 << 20)] {
        assert!(KluczPrywatny::wczytaj(smiec, None).is_err() && KluczPubliczny::wczytaj(smiec).is_err());
    }
}

// ---------- niezależna kontrola ----------

#[test]
fn liczba_bitow_spoza_zakresu_to_blad() {
    for zle in ["aes-gcm-65792", "serpent-99999999999", "aes-gcm-0", "aes-gcm-", "", "+"] {
        assert!(czytaj_kaskade(zle).is_err(), "{zle}");
    }
    assert_eq!(czytaj_kaskade("serpent").unwrap()[0].bity, 256);
}

#[test]
fn brak_pamieci_to_blad_a_nie_koniec_programu() {
    assert!(proba_pamieci(1 << 20).is_ok());
    assert!(proba_pamieci(1 << 60).unwrap_err().contains("pamięci"));
}

/// Jeden zepsuty zamek nie może ukryć tego, że hasło do drugiego jest złe (okno pyta wtedy ponownie).
#[test]
fn zepsuty_zamek_nie_ukrywa_zlego_hasla() {
    let (a, b) = (d("a"), d("b"));
    let (mut kr, _) = Krypto::nowe(w1(), &[na_haslo(&a), na_haslo(&b)]).unwrap();
    let Zamek::Haslo { kdf, .. } = &mut kr.zamki[1] else { panic!() };
    *kdf = Kdf::Pbkdf2 { rundy: 1 };
    let e = odmowa(&kr, &d("złe"));
    assert!(e.starts_with("HASLO:") && e.contains("zakresem"), "{e}");
    // sam zepsuty zamek: pytanie o hasło nic by nie dało
    kr.zamki.remove(0);
    assert!(!odmowa(&kr, &d("b")).starts_with("HASLO:"));
}

/// Strumień w kolejnych blokach = szyfr(numer bloku archiwum | licznik), liczone tu osobno.
/// Sam obieg tam i z powrotem nie wykryłby np. powtarzającego się strumienia.
#[test]
fn licznik_ctr_w_kolejnych_blokach() {
    use ctr::cipher::{BlockCipherEncrypt, KeyInit};
    fn sprawdz<C: BlockCipherEncrypt + KeyInit + ctr::cipher::BlockSizeUser<BlockSize = aes_gcm::aead::consts::U16>>(szyfr: Szyfr, dl: usize) {
        let k: Vec<u8> = (0..dl as u8).collect();
        let c = <C as KeyInit>::new_from_slice(&k).unwrap();
        for id in [0u64, 5, u64::MAX] {
            let mut jest = vec![0u8; 16 * 300 + 5];
            strumien(Warstwa { szyfr, bity: dl as u16 * 8 }, &k, id, &mut jest).unwrap();
            let mut ma: Vec<u8> = Vec::new();
            for n in 0..301u64 {
                let mut b = [0u8; 16];
                b[..8].copy_from_slice(&id.to_be_bytes());
                b[8..].copy_from_slice(&n.to_be_bytes());
                c.encrypt_block((&mut b).into());
                ma.extend_from_slice(&b);
            }
            assert_eq!(jest, ma[..jest.len()], "{szyfr:?}-{dl}, blok {id}");
        }
    }
    sprawdz::<aes::Aes256>(AesCtr, 32);
    sprawdz::<aes::Aes192>(AesCtr, 24);
    sprawdz::<aes::Aes128>(AesCtr, 16);
    sprawdz::<camellia::Camellia256>(Camellia, 32);
    sprawdz::<camellia::Camellia192>(Camellia, 24);
    sprawdz::<camellia::Camellia128>(Camellia, 16);
    sprawdz::<aria::Aria256>(Aria, 32);
    sprawdz::<aria::Aria192>(Aria, 24);
    sprawdz::<aria::Aria128>(Aria, 16);
    for dl in [32, 24, 16] {
        sprawdz::<serpent::Serpent>(Serpent, dl);
        sprawdz::<twofish::Twofish>(Twofish, dl);
    }
}

fn skrot_szyfrow() -> String {
    let mut h = blake3::Hasher::new();
    for (szyfr, _, dl) in WSZYSTKIE {
        for &bity in dl {
            let k = Klucze::z_glownego(&[7; 32], &[Warstwa { szyfr, bity }]);
            h.update(&k.szyfruj(3, (0..1000u32).map(|i| i as u8).collect()).unwrap());
        }
    }
    h.finalize().to_hex().to_string()
}

/// Próbka: wiersze: skrót wyników wszystkich szyfrów, nagłówek, zaszyfrowany blok (base64), dalej plik klucza prywatnego (testowy).
const PROBKA: &str = include_str!("probka_v1.txt");

/// Zapis z dysku musi dać się otworzyć także po zmianie kodu lub aktualizacji bibliotek.
/// FAIL = stare archiwa przestały się otwierać; nie podmieniać próbki, tylko cofnąć zmianę
/// albo podnieść wersję formatu.
#[test]
fn zgodnosc_z_zapisana_probka() {
    let mut cz = PROBKA.splitn(4, '\n');
    let skrot = cz.next().unwrap().trim();
    let kr: Krypto = serde_json::from_str(cz.next().unwrap()).unwrap();
    let c = b64::dekoduj(cz.next().unwrap().trim()).unwrap();
    let p = KluczPrywatny::wczytaj(cz.next().unwrap(), Some("sezam")).unwrap();
    for x in [d("Zażółć"), kl(&p)] {
        otwiera(&kr, &x, &c);
    }
    assert_eq!(skrot_szyfrow(), skrot);
}

/// Tworzy próbkę dla NOWEJ wersji formatu: ścieżka w zmiennej SZW_PROBKA.
#[test]
#[ignore]
fn utworz_probke() {
    let Ok(cel) = std::env::var("SZW_PROBKA") else { return };
    let (p, h) = (KluczPrywatny::generuj().unwrap(), d("Zażółć"));
    let (kr, k) =
        Krypto::nowe(czytaj_kaskade("kaskada3").unwrap(), &[na_haslo(&h), NowyZamek::Klucz(&p.publiczny())]).unwrap();
    let c = b64::koduj(&k.szyfruj(1, b"tajne dane".to_vec()).unwrap());
    let pryw = p.zapisz_z(Some("sezam"), SZYBKI).unwrap();
    std::fs::write(cel, format!("{}\n{}\n{c}\n{pryw}", skrot_szyfrow(), json(&kr))).unwrap();
}

// ---------- szybkość ----------

/// `cargo test --release -p szyfry szybkosc -- --ignored --nocapture`
#[test]
#[ignore]
fn szybkosc() {
    let mb = 1 << 20;
    let dane: Vec<u8> = (0..mb as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let mut opisy: Vec<String> =
        WSZYSTKIE.iter().flat_map(|(_, n, dl)| dl.iter().map(move |b| format!("{n}-{b}"))).collect();
    opisy.extend(["kaskada2".into(), "kaskada3".into()]);
    println!("{:<20}{:>14}{:>14}   MB/s, 1 wątek, bloki 1 MB", "szyfr", "szyfrowanie", "odszyfr.");
    for o in opisy {
        let (_, k) = Krypto::nowe(czytaj_kaskade(&o).unwrap(), &[na_haslo(&d("a"))]).unwrap();
        let c = k.szyfruj(1, dane.clone()).unwrap();
        // najlepsza z 3 prób po co najmniej 0,3 s; kopia wejścia poza pomiarem
        let mierz = |f: &dyn Fn(Vec<u8>) -> Vec<u8>, we: &[u8]| {
            (0..3)
                .map(|_| {
                    let (mut n, mut t) = (0u32, 0f64);
                    while t < 0.3 {
                        let kopia = we.to_vec();
                        let s = std::time::Instant::now();
                        std::hint::black_box(f(kopia));
                        t += s.elapsed().as_secs_f64();
                        n += 1;
                    }
                    f64::from(n) / t
                })
                .fold(0f64, f64::max)
        };
        let s = mierz(&|x| k.szyfruj(1, x).unwrap(), &dane);
        let r = mierz(&|x| k.odszyfruj(1, x).unwrap(), &c);
        println!("{o:<20}{s:>14.0}{r:>14.0}");
    }
}

// ---------- bez hasła ----------

#[test]
fn zamek_otwarty_otwiera_sie_sam() {
    let (k, kl0) = Krypto::nowe(w1(), &[NowyZamek::Otwarty]).unwrap();
    let c = kl0.szyfruj(1, b"tajne dane".to_vec()).unwrap();
    let k: Krypto = serde_json::from_str(&json(&k)).unwrap();
    assert!(k.otwarte() && k.jest_czym_otworzyc(&d("")));
    otwiera(&k, &d(""), &c);
    otwiera(&k, &d("cokolwiek"), &c);
    // podmiana warstw albo opakowania: uszkodzenie, a nie pytanie o hasło
    let mut z = k.clone();
    z.warstwy = czytaj_kaskade("xchacha20").unwrap();
    assert!(!odmowa(&z, &d("")).starts_with("HASLO"));
    let mut z = k.clone();
    if let Zamek::Otwarty { klucz, .. } = &mut z.zamki[0] {
        klucz[0] ^= 1;
    }
    assert!(!odmowa(&z, &d("")).starts_with("HASLO"));
    assert!(k.dodaj_zamek(&d(""), NowyZamek::Otwarty).is_err());
    // zamiana na hasło: nowy zamek, potem usunięcie otwartego
    let h = k.dodaj_zamek(&d(""), na_haslo(&d("nowe"))).unwrap().usun_zamek(&d(""), 0).unwrap();
    assert!(!h.otwarte() && odmowa(&h, &d("")).starts_with("HASLO"));
    otwiera(&h, &d("nowe"), &c);
}

#[test]
fn klucz_komputera_bez_pytania() {
    let (p, q) = (KluczPrywatny::generuj().unwrap(), KluczPrywatny::generuj().unwrap());
    let (k, kl0) = Krypto::nowe(w1(), &[NowyZamek::Klucz(&p.publiczny())]).unwrap();
    let c = kl0.szyfruj(1, b"tajne dane".to_vec()).unwrap();
    let tu = |v: Vec<KluczPrywatny>| Dostep { haslo: String::new(), plik_klucz: None, prywatny: None, komputer: v };
    otwiera(&k, &tu(vec![q.clone(), p.clone()]), &c);
    otwiera(&k, &kl(&p), &c);
    // obcy komputer pyta o klucz, zamiast twierdzić, że podano zły
    let o = odmowa(&k, &tu(vec![q.clone()]));
    assert!(o.starts_with("HASLO") && o.contains("podaj klucz prywatny"), "{o}");
    assert!(!k.jest_czym_otworzyc(&tu(vec![q.clone()])) && !k.otwarte());
    // klucz komputera nie zmienia komunikatu przy archiwum na hasło
    let (h, _) = Krypto::nowe(w1(), &[na_haslo(&d("a"))]).unwrap();
    assert_eq!(odmowa(&h, &tu(vec![q])), odmowa(&h, &d("")));
}
