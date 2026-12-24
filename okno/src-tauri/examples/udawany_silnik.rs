//! Mały silnik do testów łącznika: `echo`, `awaria`, `smieci`, `duzo`.
use std::io::{BufRead, Write};
fn main() {
    let wy = std::io::stdout();
    let pisz = |s: &str| {
        let mut w = wy.lock();
        let _ = writeln!(w, "{s}").and_then(|_| w.flush());
    };
    pisz(r#"{"typ":"gotowy","wersja":"test"}"#);
    let mut ile = 0;
    let mut slad = None;
    for w in std::io::stdin().lock().lines().map_while(Result::ok) {
        ile += 1;
        if let Some(p) = w.strip_prefix(r#"{"slad":""#).and_then(|r| r.strip_suffix(r#""}"#)) {
            slad = Some(p.to_string());
        } else if w.contains("awaria") {
            eprintln!("panika: zażółć");
            std::process::exit(7);
        } else if w.contains("smieci") {
            pisz("to nie jest json");
            pisz("");
            pisz(r#"{"typ":"po_smieciach"}"#);
        } else if w.contains("duzo") {
            pisz(&format!(r#"{{"typ":"duzo","x":"{}"}}"#, "ą".repeat(3_000_000)));
        } else {
            pisz(&format!(r#"{{"typ":"echo","nr":{ile},"tresc":{w}}}"#));
        }
    }
    // zamknięte wejście: dowód, że wszystkie polecenia dotarły
    if let Some(p) = slad {
        let _ = std::fs::write(p, ile.to_string());
    }
}
