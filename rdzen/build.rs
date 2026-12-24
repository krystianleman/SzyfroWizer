// UnRAR (C++) prosi o pthread bez wskazania „statycznie”, a linker woli wtedy wersję DLL i zderza ją
// ze statyczną z libstdc++. Podsuwamy folder, w którym jest wyłącznie statyczna.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }
    let wy = PathBuf::from(env::var("OUT_DIR").unwrap());
    let gcc = Command::new("x86_64-w64-mingw32-gcc").arg("-print-file-name=libpthread.a").output().expect("brak gcc w PATH");
    let lib = String::from_utf8_lossy(&gcc.stdout).trim().to_string();
    fs::copy(&lib, wy.join("libpthread.a")).expect("brak libpthread.a");
    println!("cargo:rustc-link-search=native={}", wy.display());
}
