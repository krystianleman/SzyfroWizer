//! Sterowanie SzyfroWizerem z zewnątrz (API dla Claude i innych programów): potok do otwartego okna i zasady bezpieczeństwa.
//! Z zasad korzystają obie drogi: `szw mcp` bez okna i okno, które dostaje polecenia potokiem.
pub mod potok;
pub mod zasady;

/// Numer zadania zleconego z zewnątrz zaczyna się tak zawsze; po tym okno poznaje, komu oddać wynik.
pub const ZNAK: &str = "api";
