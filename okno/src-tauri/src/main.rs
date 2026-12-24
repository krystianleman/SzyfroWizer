#![windows_subsystem = "windows"]
fn main() {
    // Harmonogram Windows: praca w tle, bez okna i bez oddawania zadania już otwartemu programowi
    let mut a = std::env::args().skip(1);
    if a.next().as_deref() == Some("--harmonogram") {
        std::process::exit(okno::silnik::z_harmonogramu(&a.next().unwrap_or_default()));
    }
    okno::uruchom();
}
