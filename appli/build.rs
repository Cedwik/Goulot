// Prépare la partie Tauri (pages de l'interface, icône) et inscrit dans
// goulot.exe la demande de droits administrateur : le pilote réseau WinDivert
// refuse de fonctionner sans eux.
fn main() {
    println!("cargo:rerun-if-env-changed=GOULOT_CONSTRUCTION");
    println!("cargo:rerun-if-env-changed=GOULOT_DATE");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("manifeste.xml"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("préparation Tauri");
}
