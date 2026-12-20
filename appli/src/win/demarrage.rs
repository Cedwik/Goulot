//! « Lancer Goulot avec Windows » : deux tâches planifiées à l'ouverture de
//! session. L'une lance le moteur avec les droits administrateur (une simple
//! entrée de démarrage ferait apparaître la demande de droits à chaque
//! allumage), l'autre lance la fenêtre, rangée près de l'horloge, sans droits.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

/// La fenêtre, sans droits.
const TACHE: &str = "Goulot";
/// Le moteur, administrateur.
const TACHE_MOTEUR: &str = "Goulot moteur";
const SANS_FENETRE: u32 = 0x0800_0000;

/// Chemin complet de l'outil de Windows : on ne se fie pas à la variable PATH,
/// qu'un autre programme aurait pu modifier.
fn outil() -> Option<PathBuf> {
    let mut tampon = [0u16; 300];
    let n = unsafe { GetSystemDirectoryW(tampon.as_mut_ptr(), tampon.len() as u32) } as usize;
    if n == 0 || n >= tampon.len() {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&tampon[..n])).join("schtasks.exe"))
}

fn lancer(arguments: &[&str]) -> bool {
    let Some(outil) = outil() else { return false };
    Command::new(outil)
        .args(arguments)
        .creation_flags(SANS_FENETRE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn existe(tache: &str) -> bool {
    lancer(&["/Query", "/TN", tache])
}

pub fn actif() -> bool {
    existe(TACHE) && existe(TACHE_MOTEUR)
}

/// Une version d'avant la 1.1 a posé sa tâche : elle ouvrait la fenêtre en administrateur.
pub fn ancienne() -> bool {
    existe(TACHE) && !existe(TACHE_MOTEUR)
}

/// Lance le moteur par sa tâche planifiée, donc sans demande de droits.
/// `false` : la tâche n'existe pas (lancement avec Windows non activé).
pub fn lancer_moteur() -> bool {
    // « /I » : tout de suite, même sur batterie.
    lancer(&["/Run", "/I", "/TN", TACHE_MOTEUR])
}

pub fn regler(actif: bool) -> Result<(), String> {
    let reussi = if actif {
        let programme = std::env::current_exe().map_err(|_| "Chemin de Goulot introuvable.".to_string())?;
        let moteur = format!("\"{}\" --moteur", programme.display());
        // Lancée réduite : seule l'icône près de l'horloge apparaît.
        let fenetre = format!("\"{}\" --reduit", programme.display());
        lancer(&["/Create", "/TN", TACHE_MOTEUR, "/TR", &moteur, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F"])
            && lancer(&["/Create", "/TN", TACHE, "/TR", &fenetre, "/SC", "ONLOGON", "/RL", "LIMITED", "/F"])
    } else {
        lancer(&["/Delete", "/TN", TACHE, "/F"]);
        lancer(&["/Delete", "/TN", TACHE_MOTEUR, "/F"]);
        !existe(TACHE) && !existe(TACHE_MOTEUR)
    };
    if reussi {
        Ok(())
    } else {
        Err("Windows a refusé de modifier le lancement automatique.".to_string())
    }
}
