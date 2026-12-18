//! « Lancer Goulot avec Windows » : une tâche planifiée à l'ouverture de
//! session, avec les droits administrateur (une simple entrée de démarrage
//! ferait apparaître la demande de droits à chaque allumage).

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

const TACHE: &str = "Goulot";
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

pub fn actif() -> bool {
    lancer(&["/Query", "/TN", TACHE])
}

pub fn regler(actif: bool) -> Result<(), String> {
    let reussi = if actif {
        let programme = std::env::current_exe().map_err(|_| "Chemin de Goulot introuvable.".to_string())?;
        // Lancé réduit : seule l'icône près de l'horloge apparaît.
        let commande = format!("\"{}\" --reduit", programme.display());
        lancer(&["/Create", "/TN", TACHE, "/TR", &commande, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F"])
    } else {
        lancer(&["/Delete", "/TN", TACHE, "/F"])
    };
    if reussi {
        Ok(())
    } else {
        Err("Windows a refusé de modifier le lancement automatique.".to_string())
    }
}
