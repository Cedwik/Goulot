//! « Lancer Goulot avec Windows » : deux tâches planifiées à l'ouverture de
//! session. L'une lance le moteur avec les droits administrateur (une simple
//! entrée de démarrage ferait apparaître la demande de droits à chaque
//! allumage), l'autre lance la fenêtre, rangée près de l'horloge, sans droits.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use goulot_coeur::disque::installe_dans;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::UI::Shell::{SHGetFolderPathW, CSIDL_PROGRAM_FILES, CSIDL_PROGRAM_FILESX86};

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

/// Les dossiers « Program Files » de ce PC, demandés à Windows lui-même : les
/// variables d'environnement, qu'un autre programme peut changer, ne sont pas crues.
fn dossiers_proteges() -> Vec<String> {
    [CSIDL_PROGRAM_FILES, CSIDL_PROGRAM_FILESX86]
        .iter()
        .filter_map(|dossier| {
            let mut tampon = [0u16; 300];
            // Windows écrit au plus 260 caractères, zéro final compris.
            let code = unsafe { SHGetFolderPathW(std::ptr::null_mut(), *dossier as i32, std::ptr::null_mut(), 0, tampon.as_mut_ptr()) };
            let longueur = tampon.iter().position(|c| *c == 0)?;
            (code == 0 && longueur > 3).then(|| String::from_utf16_lossy(&tampon[..longueur]))
        })
        .collect()
}

/// Goulot est-il rangé là où seuls les administrateurs peuvent écrire ?
/// Ailleurs (Bureau, Téléchargements…), n'importe quel programme pourrait
/// remplacer `goulot.exe` : une tâche lancée avec les droits administrateur lui
/// donnerait ces droits sans que Windows ne demande rien.
pub fn emplacement_sur() -> bool {
    std::env::current_exe().is_ok_and(|programme| installe_dans(&programme.to_string_lossy(), &dossiers_proteges()))
}

/// Retire les tâches qui n'ont plus lieu d'être. Hors d'un emplacement sûr :
/// toutes. Et toujours celle d'une version d'avant la 1.1, restée seule, qui
/// ouvrait la fenêtre en administrateur. `true` : quelque chose a été retiré.
pub fn retirer_les_taches_risquees(emplacement_sur: bool) -> bool {
    let (fenetre, moteur) = (existe(TACHE), existe(TACHE_MOTEUR));
    let risquees = (!emplacement_sur && (fenetre || moteur)) || (fenetre && !moteur);
    if risquees {
        lancer(&["/Delete", "/TN", TACHE, "/F"]);
        lancer(&["/Delete", "/TN", TACHE_MOTEUR, "/F"]);
    }
    risquees
}

/// Lance le moteur par sa tâche planifiée, donc sans demande de droits.
/// `false` : la tâche n'existe pas (lancement avec Windows non activé).
pub fn lancer_moteur() -> bool {
    // « /I » : tout de suite, même sur batterie.
    lancer(&["/Run", "/I", "/TN", TACHE_MOTEUR])
}

pub fn regler(actif: bool) -> Result<(), String> {
    if actif && !emplacement_sur() {
        return Err("Pour se lancer avec Windows, Goulot doit être installé dans « C:\\Program Files » : ailleurs, un autre programme \
                    pourrait prendre sa place et hériter de ses droits. Quittez Goulot, déplacez son dossier, puis réessayez."
            .to_string());
    }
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
