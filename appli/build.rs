// Prépare la partie Tauri (pages de l'interface, icône) et inscrit dans
// goulot.exe son manifeste. Il ne demande aucun droit : la fenêtre tourne sans
// droits administrateur, et lance elle-même le moteur avec ces droits.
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
