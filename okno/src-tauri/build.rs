fn main() {
    // MinGW dokłada własny manifest, a Windows czyta pierwszy; dlatego nasz ma komplet ustawień
    let okna = tauri_build::WindowsAttributes::new().app_manifest(include_str!("manifest.xml"));
    if let Err(e) = tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(okna)) {
        panic!("tauri-build: {e:#}");
    }
    println!("cargo:rerun-if-changed=manifest.xml");
    println!("cargo:rerun-if-changed=../ui");
}
