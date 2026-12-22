//! Les programmes installés, lus dans la liste de Windows, et les dossiers que
//! plus aucun d'eux ne revendique.
//!
//! Tout se fait dans la fenêtre, sans droits administrateur. Un programme est
//! retiré par son propre désinstallateur, celui que Windows lancerait ; Goulot
//! ne touche jamais au registre de Windows, il ne fait que le lire.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use goulot_coeur::nettoyage;
use goulot_coeur::programmes::{self, Programme};
use serde_json::{json, Value};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
    KEY_WOW64_32KEY, KEY_WOW64_64KEY, RRF_NOEXPAND, RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};

use super::{large, menage};

const LISTE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
/// Au-delà, la liste de Windows est anormale : on s'arrête.
const PROGRAMMES_MAX: u32 = 4000;

/// Les trois endroits où Windows tient sa liste : programmes 64 bits, 32 bits,
/// et ceux installés pour l'utilisateur seul. La lettre sert à désigner la clé.
const RUCHES: [(&str, HKEY, u32); 3] =
    [("m", HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), ("x", HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), ("u", HKEY_CURRENT_USER, 0)];

fn texte(cle: HKEY, sous_cle: &[u16], valeur: &str) -> Option<String> {
    let valeur = large(valeur);
    let mut tampon = [0u16; 2048];
    let mut octets = (tampon.len() * 2) as u32;
    // Sans développement des variables : la valeur est prise telle qu'elle est écrite.
    let drapeaux = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let code = unsafe { RegGetValueW(cle, sous_cle.as_ptr(), valeur.as_ptr(), drapeaux, null_mut(), tampon.as_mut_ptr().cast(), &mut octets) };
    if code != 0 {
        return None;
    }
    let lettres = (octets as usize / 2).min(tampon.len());
    let lu = String::from_utf16_lossy(&tampon[..lettres]);
    let lu = lu.trim_end_matches('\0').trim();
    (!lu.is_empty()).then(|| lu.to_string())
}

fn nombre(cle: HKEY, sous_cle: &[u16], valeur: &str) -> Option<u32> {
    let valeur = large(valeur);
    let mut lu = 0u32;
    let mut octets = 4u32;
    let code = unsafe { RegGetValueW(cle, sous_cle.as_ptr(), valeur.as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&mut lu as *mut u32).cast(), &mut octets) };
    (code == 0).then_some(lu)
}

/// Ce que la liste de Windows dit d'un programme, composants et mises à jour compris.
struct Entree {
    programme: Programme,
    /// Chemin de son icône : sert à savoir quel dossier est le sien.
    icone: Option<String>,
    /// Montré dans « Applications installées » ; les composants et mises à jour ne le sont pas.
    visible: bool,
}

/// Les programmes que Windows montre dans sa liste.
fn visibles() -> Vec<Programme> {
    lire().into_iter().filter(|entree| entree.visible).map(|entree| entree.programme).collect()
}

/// Toute la liste de Windows. Les entrées masquées (composants, mises à jour) ne
/// sont jamais proposées à la désinstallation, mais leurs dossiers sont bien à elles.
fn lire() -> Vec<Entree> {
    let mut programmes = Vec::new();
    for (lettre, ruche, vue) in RUCHES {
        let mut liste: HKEY = null_mut();
        if unsafe { RegOpenKeyExW(ruche, large(LISTE).as_ptr(), 0, KEY_READ | vue, &mut liste) } != 0 {
            continue;
        }
        for rang in 0..PROGRAMMES_MAX {
            let mut nom = [0u16; 260];
            let mut longueur = nom.len() as u32;
            let code = unsafe { RegEnumKeyExW(liste, rang, nom.as_mut_ptr(), &mut longueur, null(), null_mut(), null_mut(), null_mut()) };
            if code != 0 {
                break;
            }
            // `nom` se termine par un zéro : il sert tel quel de sous-clé.
            let sous_cle = &nom[..=(longueur as usize).min(nom.len() - 1)];
            let affiche = texte(liste, sous_cle, "DisplayName");
            let masque = nombre(liste, sous_cle, "SystemComponent") == Some(1) || texte(liste, sous_cle, "ParentKeyName").is_some();
            let visible = affiche.is_some() && !masque;
            let cle = String::from_utf16_lossy(&nom[..longueur as usize]);
            programmes.push(Entree {
                visible,
                programme: Programme {
                    cle: format!("{lettre}:{cle}"),
                    nom: affiche.unwrap_or_default(),
                    editeur: texte(liste, sous_cle, "Publisher").unwrap_or_default(),
                    taille_ko: nombre(liste, sous_cle, "EstimatedSize").map(u64::from).filter(|ko| *ko > 0),
                    date: texte(liste, sous_cle, "InstallDate"),
                    emplacement: texte(liste, sous_cle, "InstallLocation"),
                    commande: texte(liste, sous_cle, "UninstallString"),
                    msi: nombre(liste, sous_cle, "WindowsInstaller") == Some(1),
                },
                icone: texte(liste, sous_cle, "DisplayIcon"),
            });
        }
        unsafe { RegCloseKey(liste) };
    }
    programmes
}

/// Comment Goulot peut retirer ce programme : par Windows Installer, par son
/// désinstallateur, ou pas du tout (il faut alors passer par Windows).
fn lancement(programme: &Programme) -> Option<(PathBuf, String)> {
    let cle = programme.cle.split_once(':').map_or("", |(_, cle)| cle);
    if programme.msi {
        let identifiant = programmes::identifiant_msi(cle)?;
        let installateur = PathBuf::from(menage::dossier_windows()).join("System32").join("msiexec.exe");
        return Some((installateur, format!("/x {identifiant}")));
    }
    let (executable, arguments) = programmes::decouper_commande(programme.commande.as_deref()?)?;
    Path::new(&executable).is_file().then(|| (PathBuf::from(executable), arguments))
}

/// La liste pour la page, du plus gros au plus petit.
pub fn decrire() -> Value {
    let mut programmes = visibles();
    programmes.sort_by(|a, b| b.taille_ko.cmp(&a.taille_ko).then_with(|| a.nom.to_lowercase().cmp(&b.nom.to_lowercase())));
    programmes
        .iter()
        .map(|p| {
            json!({
                "cle": p.cle,
                "nom": p.nom,
                "editeur": p.editeur,
                "octets": p.taille_ko.map(|ko| ko * 1024),
                "date": p.date.as_deref().and_then(programmes::date_lisible),
                "desinstallable": lancement(p).is_some(),
            })
        })
        .collect()
}

/// Lance le désinstallateur d'un programme. La page ne donne que la clé du
/// programme : la commande est relue dans la liste de Windows et revérifiée.
pub fn desinstaller(cle: &str) -> Result<(), String> {
    let programme = visibles().into_iter().find(|p| p.cle == cle).ok_or("Ce programme n'est plus dans la liste de Windows.")?;
    let (executable, arguments) = lancement(&programme)
        .ok_or("Goulot ne sait pas lancer ce désinstallateur : passez par les Paramètres de Windows.")?;
    std::process::Command::new(executable)
        .raw_arg(arguments)
        .spawn()
        .map(drop)
        .map_err(|_| "Le désinstallateur n'a pas pu être lancé.".to_string())
}

/// Un chemin lu dans la liste de Windows, sous les formes qui peuvent désigner
/// son dossier : tel quel, variables développées, et tel que Windows le résout
/// (noms courts `PROGRA~1` développés, liens traversés).
fn formes(chemin: &str, variables: &[(String, String)]) -> Vec<String> {
    let developpe = programmes::developper(chemin.trim().trim_matches('"'), variables);
    let mut formes = vec![developpe.clone()];
    if let Ok(reel) = std::fs::canonicalize(&developpe) {
        let reel = reel.to_string_lossy();
        formes.push(reel.strip_prefix(r"\\?\").unwrap_or(&reel).to_string());
    }
    formes
}

/// Les dossiers de programmes que plus aucun programme installé ne revendique.
fn orphelins() -> Vec<String> {
    let installes = lire();
    let variables: Vec<(String, String)> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles", "ProgramData", "LOCALAPPDATA", "APPDATA", "SystemDrive", "SystemRoot"]
        .iter()
        .filter_map(|nom| std::env::var(nom).ok().map(|valeur| (nom.to_string(), valeur)))
        .collect();
    let mut chemins = Vec::new();
    let mut noms = Vec::new();
    // Toutes les entrées comptent, même masquées : un composant installé a aussi son dossier.
    for Entree { programme, icone, .. } in &installes {
        if let Some(emplacement) = &programme.emplacement {
            chemins.extend(formes(emplacement, &variables));
        }
        if let Some(commande) = programme.commande.as_deref() {
            let commande = programmes::developper(commande, &variables);
            if let Some((executable, _)) = programmes::decouper_commande(&commande) {
                chemins.extend(formes(&executable, &variables));
            }
        }
        // L'icône : « C:\…\app.exe,0 ».
        if let Some(icone) = icone {
            let sans_rang = icone.trim_matches('"').rsplit_once(',').map_or(icone.as_str(), |(chemin, _)| chemin);
            chemins.extend(formes(sans_rang, &variables));
        }
        noms.push(programme.nom.clone());
        noms.push(programme.editeur.clone());
    }
    // Goulot lui-même n'a pas d'installateur : son dossier n'est pas un reste.
    if let Ok(goulot) = std::env::current_exe() {
        chemins.push(goulot.to_string_lossy().into_owned());
    }
    let mut dossiers = Vec::new();
    let racines = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].map(|v| std::env::var_os(v).map(PathBuf::from));
    let local = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Programs"));
    for racine in racines.into_iter().chain([local]).flatten().filter(|r| r.is_absolute()) {
        let Ok(lecture) = std::fs::read_dir(&racine) else { continue };
        for entree in lecture.flatten() {
            // Un lien n'est pas un dossier de programme abandonné.
            let vrai_dossier = entree.metadata().is_ok_and(|m| m.is_dir()) && !entree.file_type().is_ok_and(|t| t.is_symlink());
            let chemin = entree.path().to_string_lossy().into_owned();
            if vrai_dossier && !dossiers.contains(&chemin) {
                dossiers.push(chemin);
            }
        }
    }
    programmes::orphelins(&dossiers, &chemins, &noms)
}

/// Les restes pour la page, avec ce qu'ils pèsent.
pub fn restes() -> Value {
    let mut restes: Vec<(String, nettoyage::Bilan)> =
        orphelins().into_iter().map(|chemin| (chemin.clone(), nettoyage::mesurer(Path::new(&chemin), None))).collect();
    restes.sort_by_key(|reste| std::cmp::Reverse(reste.1.octets));
    restes.into_iter().map(|(chemin, bilan)| json!({ "chemin": chemin, "octets": bilan.octets, "fichiers": bilan.fichiers })).collect()
}

/// Envoie un reste à la Corbeille, s'il figure toujours parmi les restes au
/// moment de la demande : la page ne peut pas en désigner un autre.
pub fn jeter(chemin: &str) -> Result<bool, String> {
    if !orphelins().iter().any(|reste| reste == chemin) {
        return Err("Ce dossier n'est plus dans la liste des restes.".to_string());
    }
    menage::jeter_verifie(chemin)
}
