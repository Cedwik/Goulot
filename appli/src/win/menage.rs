//! Faire de la place, côté fenêtre : vider les fichiers temporaires de
//! l'utilisateur, envoyer un élément à la Corbeille, vider la Corbeille.
//!
//! Tout se fait ici sans droits administrateur : Goulot ne peut effacer que ce
//! que l'utilisateur peut effacer lui-même. Les emplacements à vider sont fixés
//! dans ce fichier ; la page ne fournit que le nom d'une famille. Avant tout
//! envoi à la Corbeille, la page demande un second clic ; Windows peut ajouter
//! sa propre question, selon ses réglages.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Duration;

use goulot_coeur::disque::Reperes;
use goulot_coeur::nettoyage::{self, Bilan};
use goulot_coeur::programmes::chemin_complet;
use serde_json::{json, Value};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows_sys::Win32::UI::Shell::{
    SHEmptyRecycleBinW, SHFileOperationW, SHQueryRecycleBinW, ShellExecuteW, FOF_ALLOWUNDO, FOF_WANTNUKEWARNING, FO_DELETE,
    SHFILEOPSTRUCTW, SHQUERYRBINFO,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SW_SHOWNORMAL};

use super::large;

const UN_JOUR: Duration = Duration::from_secs(24 * 3600);
const UN_AN: Duration = Duration::from_secs(365 * 24 * 3600);
/// Nombre de fichiers montrés avant un nettoyage.
const LISTE_MAX: usize = 60;

/// Une famille de fichiers temporaires de l'utilisateur.
struct Famille {
    nom: &'static str,
    dossiers: Vec<PathBuf>,
    /// Seuls les fichiers au moins aussi vieux partent.
    age: Option<Duration>,
    /// Goulot peut la vider lui-même.
    vidable: bool,
}

fn variable(nom: &str) -> Option<PathBuf> {
    std::env::var_os(nom).map(PathBuf::from).filter(|chemin| chemin.is_absolute())
}

pub fn dossier_windows() -> String {
    let mut tampon = [0u16; 300];
    let n = unsafe { GetWindowsDirectoryW(tampon.as_mut_ptr(), tampon.len() as u32) } as usize;
    if n == 0 || n >= tampon.len() {
        return "C:\\Windows".to_string();
    }
    String::from_utf16_lossy(&tampon[..n])
}

fn sous_dossiers(dossier: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dossier).map(|lecture| lecture.flatten().map(|e| e.path()).filter(|c| c.is_dir()).collect()).unwrap_or_default()
}

/// Les caches des navigateurs : seulement les dossiers de cache, jamais ceux
/// qui tiennent les mots de passe, les sessions ou l'historique.
fn caches_des_navigateurs(local: &Path) -> Vec<PathBuf> {
    let mut caches = Vec::new();
    for navigateur in ["Google\\Chrome", "Microsoft\\Edge", "BraveSoftware\\Brave-Browser", "Vivaldi"] {
        for profil in sous_dossiers(&local.join(navigateur).join("User Data")) {
            let nom = profil.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            if nom == "default" || nom.starts_with("profile ") {
                for cache in ["Cache", "Code Cache", "GPUCache"] {
                    caches.push(profil.join(cache));
                }
            }
        }
    }
    for profil in sous_dossiers(&local.join("Mozilla\\Firefox\\Profiles")) {
        caches.push(profil.join("cache2"));
    }
    caches
}

fn familles() -> Vec<Famille> {
    let Some(local) = variable("LOCALAPPDATA") else { return Vec::new() };
    let mut familles = vec![
        Famille { nom: "temporaires", dossiers: vec![local.join("Temp")], age: Some(UN_JOUR), vidable: true },
        Famille { nom: "navigateurs", dossiers: caches_des_navigateurs(&local), age: None, vidable: true },
        Famille { nom: "plantages", dossiers: vec![local.join("CrashDumps")], age: None, vidable: true },
    ];
    // Les vieux téléchargements sont des fichiers de l'utilisateur : mesurés, jamais vidés d'ici.
    if let Some(profil) = variable("USERPROFILE") {
        familles.push(Famille { nom: "telechargements", dossiers: vec![profil.join("Downloads")], age: Some(UN_AN), vidable: false });
    }
    familles
}

fn corbeille() -> (u64, u64) {
    let mut infos: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
    infos.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
    if unsafe { SHQueryRecycleBinW(null(), &mut infos) } != 0 {
        return (0, 0);
    }
    (infos.i64Size.max(0) as u64, infos.i64NumItems.max(0) as u64)
}

/// La fenêtre de Goulot, pour que les questions de Windows s'affichent devant elle.
fn fenetre() -> HWND {
    unsafe { FindWindowW(null(), large("Goulot").as_ptr()) }
}

/// Ce que pèse chaque famille de l'utilisateur, et la Corbeille.
pub fn mesurer() -> Value {
    let mut mesures: Vec<Value> = familles()
        .iter()
        .map(|famille| {
            let mut bilan = Bilan::default();
            for dossier in &famille.dossiers {
                bilan.ajouter(nettoyage::mesurer(dossier, famille.age));
            }
            let dossier = famille.dossiers.iter().find(|d| d.is_dir()).map(|d| d.to_string_lossy().into_owned());
            json!({ "famille": famille.nom, "octets": bilan.octets, "fichiers": bilan.fichiers, "vidable": famille.vidable, "dossier": dossier })
        })
        .collect();
    let (octets, elements) = corbeille();
    mesures.push(json!({ "famille": "corbeille", "octets": octets, "fichiers": elements, "vidable": true, "dossier": null }));
    Value::Array(mesures)
}

/// Les plus gros fichiers qu'un nettoyage de cette famille effacerait.
pub fn lister(nom: &str) -> Result<Value, String> {
    let familles = familles();
    let famille = familles.iter().find(|f| f.nom == nom).ok_or("Famille inconnue.")?;
    let mut fichiers: Vec<(String, u64)> = famille.dossiers.iter().flat_map(|d| nettoyage::plus_gros(d, famille.age, LISTE_MAX)).collect();
    fichiers.sort_by_key(|fichier| std::cmp::Reverse(fichier.1));
    fichiers.truncate(LISTE_MAX);
    Ok(fichiers.into_iter().map(|(chemin, octets)| json!({ "chemin": chemin, "octets": octets })).collect())
}

/// Vide les familles demandées. Seules celles que Goulot sait vider sont acceptées.
pub fn nettoyer(noms: &[String]) -> Result<Value, String> {
    let familles = familles();
    let mut total = Bilan::default();
    let mut corbeille_videe = false;
    for nom in noms {
        if nom == "corbeille" {
            // Windows demande lui-même confirmation avant de vider la Corbeille.
            let (octets, elements) = corbeille();
            if elements > 0 && unsafe { SHEmptyRecycleBinW(fenetre(), null(), 0) } == 0 {
                let (reste, _) = corbeille();
                total.octets += octets.saturating_sub(reste);
                total.fichiers += elements;
                corbeille_videe = true;
            }
            continue;
        }
        let famille = familles.iter().find(|f| f.nom == nom && f.vidable).ok_or("Goulot ne vide pas cette famille.")?;
        for dossier in &famille.dossiers {
            total.ajouter(nettoyage::vider(dossier, famille.age));
        }
    }
    Ok(json!({ "octets": total.octets, "fichiers": total.fichiers, "refus": total.refus, "corbeille": corbeille_videe }))
}

/// Envoie un fichier ou un dossier à la Corbeille. Windows prévient si l'élément
/// est trop gros pour y tenir. `Ok(false)` : annulé.
fn vers_la_corbeille(chemin: &str) -> Result<bool, String> {
    if !chemin_complet(chemin) || !Path::new(chemin).exists() {
        return Err("Cet élément est introuvable.".to_string());
    }
    // Liste de chemins terminée par deux zéros, comme Windows l'attend.
    let source: Vec<u16> = chemin.replace('/', "\\").encode_utf16().chain([0, 0]).collect();
    let mut operation = SHFILEOPSTRUCTW {
        hwnd: fenetre(),
        wFunc: FO_DELETE,
        pFrom: source.as_ptr(),
        pTo: null(),
        fFlags: (FOF_ALLOWUNDO | FOF_WANTNUKEWARNING) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: null_mut(),
        lpszProgressTitle: null(),
    };
    let code = unsafe { SHFileOperationW(&mut operation) };
    if operation.fAnyOperationsAborted != 0 {
        return Ok(false);
    }
    if code != 0 || Path::new(chemin).exists() {
        return Err("Windows a refusé de déplacer cet élément vers la Corbeille. Supprimez-le depuis l'Explorateur.".to_string());
    }
    Ok(true)
}

fn reperes() -> Reperes {
    Reperes::nouveau(&dossier_windows(), &std::env::var("USERPROFILE").unwrap_or_default())
}

/// Envoie à la Corbeille un élément de l'onglet « Ce qui pèse » : seulement ce
/// qui appartient à l'utilisateur, revérifié ici quoi que la page ait affiché.
pub fn jeter(chemin: &str) -> Result<bool, String> {
    let refus = || "Goulot ne supprime pas cet élément : il appartient à Windows ou à un programme.".to_string();
    let reperes = reperes();
    if !reperes.supprimable(chemin) {
        return Err(refus());
    }
    // Le chemin tel que Windows le résout vraiment (jonctions traversées, noms
    // courts développés) doit être acceptable lui aussi : un dossier de l'utilisateur
    // qui mènerait ailleurs par un lien ne sert pas de passage.
    let reel = std::fs::canonicalize(chemin).map_err(|_| "Cet élément est introuvable.".to_string())?;
    let reel = reel.to_string_lossy();
    let reel = reel.strip_prefix(r"\\?\").unwrap_or(&reel);
    if !reperes.supprimable(reel) {
        return Err(refus());
    }
    vers_la_corbeille(chemin)
}

/// Envoie à la Corbeille un reste de programme, déjà revérifié par l'appelant.
pub fn jeter_verifie(chemin: &str) -> Result<bool, String> {
    vers_la_corbeille(chemin)
}

/// Montre un fichier ou un dossier dans l'Explorateur de Windows.
pub fn voir(chemin: &str) -> Result<(), String> {
    let refus = || "Emplacement introuvable.".to_string();
    if !chemin_complet(chemin) || !Path::new(chemin).exists() {
        return Err(refus());
    }
    // Chemin complet de l'Explorateur : on ne se fie pas à la variable PATH.
    let explorateur = PathBuf::from(dossier_windows()).join("explorer.exe");
    std::process::Command::new(explorateur)
        .raw_arg(format!("/select,\"{}\"", chemin.replace('/', "\\")))
        .spawn()
        .map(drop)
        .map_err(|_| refus())
}

/// Ouvre une page des Paramètres de Windows, parmi celles que Goulot connaît.
pub fn page_windows(page: &str) -> Result<(), String> {
    let adresse = match page {
        "stockage" => "ms-settings:storagesense",
        "applications" => "ms-settings:appsfeatures",
        _ => return Err("Page inconnue.".to_string()),
    };
    let ouvert = unsafe { ShellExecuteW(null_mut(), large("open").as_ptr(), large(adresse).as_ptr(), null(), null(), SW_SHOWNORMAL) };
    if ouvert as usize > 32 {
        Ok(())
    } else {
        Err("Windows n'a pas pu ouvrir ses Paramètres.".to_string())
    }
}
