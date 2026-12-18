// Pas de fenêtre de commande noire au lancement.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    win::principal();
    #[cfg(not(windows))]
    eprintln!("Goulot ne fonctionne que sous Windows.");
}
