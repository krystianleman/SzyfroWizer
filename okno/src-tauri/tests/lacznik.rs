//! Łącznik z silnikiem na prawdziwym procesie (examples/udawany_silnik.rs).
use okno::silnik::{Silnik, Zdarzenie};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn exe() -> PathBuf {
    // układ folderu target zależy od wersji cargo, więc szukam w górę
    let test = std::env::current_exe().unwrap();
    test.ancestors().map(|p| p.join("examples").join("udawany_silnik.exe")).find(|p| p.is_file()).expect("brak examples/udawany_silnik.exe")
}

fn start(exe: PathBuf) -> (Silnik, Receiver<Zdarzenie>) {
    let (n, o) = channel();
    let n = Mutex::new(n);
    (Silnik::nowy(exe, Arc::new(move |z| drop(n.lock().unwrap().send(z)))), o)
}

fn wiersz(o: &Receiver<Zdarzenie>) -> String {
    match o.recv_timeout(Duration::from_secs(10)).expect("brak odpowiedzi") {
        Zdarzenie::Wiersz(w) => w,
        Zdarzenie::Koniec { kod, szczegoly } => panic!("koniec {kod:?} {szczegoly}"),
    }
}

#[test]
fn kolejnosc_smieci_i_duzy_wiersz() {
    let (s, o) = start(exe());
    s.uruchom().unwrap();
    s.uruchom().unwrap(); // drugi raz nie tworzy drugiego silnika
    assert!(wiersz(&o).contains("gotowy"));
    for i in 0..500 {
        s.wyslij(format!(r#"{{"i":{i},"plik":"zażółć"}}"#)).unwrap();
    }
    for i in 0..500 {
        let w = wiersz(&o);
        assert!(w.contains(&format!(r#""i":{i},"#)) && w.contains("zażółć"), "{w}");
    }
    s.wyslij(r#"{"cmd":"smieci"}"#.into()).unwrap();
    assert!(wiersz(&o).contains("po_smieciach"));
    s.wyslij(r#"{"cmd":"duzo"}"#.into()).unwrap();
    assert!(wiersz(&o).len() > 6_000_000);
    assert!(s.wyslij("{}\n{}".into()).is_err());
    s.domknij();
}

#[test]
fn awaria_i_ponowny_start() {
    let (s, o) = start(exe());
    s.uruchom().unwrap();
    wiersz(&o);
    s.wyslij(r#"{"cmd":"awaria"}"#.into()).unwrap();
    match o.recv_timeout(Duration::from_secs(10)).unwrap() {
        Zdarzenie::Koniec { kod, szczegoly } => {
            assert_eq!(kod, Some(7));
            assert!(szczegoly.contains("panika: zażółć"));
        }
        Zdarzenie::Wiersz(w) => panic!("{w}"),
    }
    assert!(!s.dziala());
    assert!(s.wyslij("{}".into()).is_err());
    s.uruchom().unwrap();
    assert!(wiersz(&o).contains("gotowy"));
}

#[test]
fn domkniecie_oddaje_cala_kolejke() {
    let slad = std::env::temp_dir().join(r"szw_testy\okno_slad.txt");
    std::fs::create_dir_all(slad.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&slad);
    let (s, o) = start(exe());
    s.uruchom().unwrap();
    s.wyslij(format!(r#"{{"slad":"{}"}}"#, slad.to_string_lossy().replace('\\', "/"))).unwrap();
    for i in 0..1000 {
        s.wyslij(format!(r#"{{"i":{i}}}"#)).unwrap();
    }
    s.domknij();
    while !matches!(o.recv_timeout(Duration::from_secs(10)).unwrap(), Zdarzenie::Koniec { .. }) {}
    assert_eq!(std::fs::read_to_string(&slad).unwrap(), "1001");
}

#[test]
fn brak_pliku_silnika() {
    let (s, _o) = start(PathBuf::from(r"F:\nie ma\szw.exe"));
    assert!(s.uruchom().unwrap_err().contains("Brak pliku silnika"));
}
