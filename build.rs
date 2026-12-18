// Inscrit dans goulot.exe la demande de droits administrateur :
// le pilote réseau WinDivert refuse de fonctionner sans eux.
use embed_manifest::manifest::ExecutionLevel;
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest(
            new_manifest("Albatapp.Goulot")
                .requested_execution_level(ExecutionLevel::RequireAdministrator),
        )
        .expect("manifeste Windows");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=GOULOT_CONSTRUCTION");
    println!("cargo:rerun-if-env-changed=GOULOT_DATE");
}
