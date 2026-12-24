// UnRAR (C++) ciągnie libstdc++ i pthread: łączymy statycznie, żeby exe nie wymagał DLL-i MinGW.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-arg=-static");
}
