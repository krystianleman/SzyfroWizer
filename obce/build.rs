// Łączenie UnRAR (C++) w toolchainie GNU.
//
// `unrar_sys` prosi o `-lpthread`; konsolidator bierze wtedy wersję z DLL, która gryzie się ze
// statyczną z biblioteki standardowej Rusta („multiple definition of pthread_…”) i wymagałaby
// libwinpthread-1.dll obok programu. Podstawiamy folder, w którym jest tylko wersja statyczna;
// ścieżka przechodzi też na programy korzystające z tej skrzynki.
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // skrzynka unrar_sys nie zgłasza, że używa rejestru i losowości z advapi32
    println!("cargo:rustc-link-lib=dylib=advapi32");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }
    println!("cargo:rustc-link-arg=-static");
    let folder = PathBuf::from(std::env::var("OUT_DIR").expect("cargo podaje OUT_DIR"));
    let w = Command::new("x86_64-w64-mingw32-gcc")
        .arg("-print-file-name=libpthread.a")
        .output()
        .expect("brak x86_64-w64-mingw32-gcc w PATH");
    let zrodlo = String::from_utf8_lossy(&w.stdout).trim().to_string();
    std::fs::copy(Path::new(&zrodlo), folder.join("libpthread.a")).expect("brak libpthread.a w MinGW");
    println!("cargo:rustc-link-search=native={}", folder.display());
}
