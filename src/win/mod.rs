//! Partie Windows de Goulot : démarrage, réglages sur le disque, mode d'essai.

mod curseur;
mod direct;
mod divert;
mod icone;
mod moteur;
mod ports;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use goulot::reglages::{self, Reglages};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};

use divert::Divert;
use moteur::Moteur;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Texte → UTF-16 terminé par zéro, la forme attendue par Windows.
pub fn large(texte: &str) -> Vec<u16> {
    texte.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn boite(message: &str) {
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            large(message).as_ptr(),
            large("Goulot").as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
}

pub struct Appli {
    pub moteur: Moteur,
    pub reglages: Reglages,
    pub chemin: PathBuf,
    /// Dernière erreur du pilote, affichée dans le menu.
    pub erreur: Option<String>,
}

impl Appli {
    /// Pose (`Some`) ou retire (`None`) la limite d'un programme, l'enregistre et l'applique.
    pub fn limiter(&mut self, nom: &str, ko: Option<u64>) {
        match ko {
            Some(ko) => self.reglages.limites.insert(nom.to_string(), ko),
            None => self.reglages.limites.remove(nom),
        };
        enregistrer(&self.chemin, &self.reglages);
        self.erreur = self.moteur.appliquer(&self.reglages.limites).err();
    }
}

fn lire_reglages(chemin: &Path) -> Reglages {
    let correct = std::fs::metadata(chemin)
        .map(|m| m.is_file() && m.len() <= reglages::TAILLE_MAX_FICHIER)
        .unwrap_or(false);
    if !correct {
        return Reglages::default();
    }
    std::fs::read_to_string(chemin)
        .ok()
        .and_then(|texte| Reglages::lire(&texte).ok())
        .unwrap_or_default()
}

fn enregistrer(chemin: &Path, reglages: &Reglages) {
    // Fichier provisoire puis renommage : jamais de fichier à moitié écrit.
    let provisoire = chemin.with_extension("tmp");
    if std::fs::write(&provisoire, reglages.ecrire()).is_ok() {
        let _ = std::fs::rename(&provisoire, chemin);
    }
}

fn deja_lance() -> bool {
    unsafe {
        // Le verrou vit jusqu'à la fin du programme ; Windows le libère alors.
        CreateMutexW(std::ptr::null(), 0, large("Local\\Albatapp.Goulot").as_ptr());
        GetLastError() == ERROR_ALREADY_EXISTS
    }
}

pub fn principal() {
    let Some(dossier) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    else {
        return;
    };
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.get(1).map(String::as_str) == Some("--essai") {
        std::process::exit(essai(&dossier, &arguments[2..]));
    }
    if arguments.get(1).map(String::as_str) == Some("--apercu") {
        // Montre seulement la fenêtre à curseur, sans rien limiter (contrôle de l'affichage).
        unsafe { curseur::demander("steam.exe", Some(12_000)) };
        return;
    }
    if arguments.get(1).map(String::as_str) == Some("--apercu-direct") {
        // Montre seulement « Débits en direct », sans limite ni réglages enregistrés.
        if let Ok(divert) = Divert::charger(&dossier) {
            let appli = Appli {
                moteur: Moteur::nouveau(divert),
                reglages: Reglages::default(),
                chemin: dossier.join("apercu.json"),
                erreur: None,
            };
            icone::boucle(appli, true);
        }
        return;
    }
    if deja_lance() {
        boite("Goulot est déjà lancé : son icône est près de l'horloge.");
        return;
    }
    let divert = match Divert::charger(&dossier) {
        Ok(d) => d,
        Err(message) => {
            boite(&message);
            return;
        }
    };
    let mut moteur = Moteur::nouveau(divert);
    let chemin = dossier.join("reglages.json");
    let reglages = lire_reglages(&chemin);
    let erreur = moteur.appliquer(&reglages.limites).err();
    if let Some(message) = &erreur {
        boite(message);
    }
    icone::boucle(Appli { moteur, reglages, chemin, erreur }, false);
}

/// Mode d'essai, sans icône, pour la vérification automatique :
/// `goulot.exe --essai <programme.exe> <Ko/s> <secondes> <rapport.txt>`
/// Limite le programme pendant la durée donnée et écrit ce qui s'est passé.
fn essai(dossier: &Path, arguments: &[String]) -> i32 {
    let [nom, ko, secondes, rapport] = arguments else { return 2 };
    let (Some(nom), Ok(ko), Ok(secondes)) =
        (reglages::normaliser(nom), ko.parse::<u64>(), secondes.parse::<u64>())
    else {
        return 2;
    };
    let mut lignes = vec![format!("Goulot {VERSION} : essai de {nom} à {ko} Ko/s pendant {secondes} s")];
    let code = match Divert::charger(dossier) {
        Err(message) => {
            lignes.push(format!("ECHEC chargement : {message}"));
            1
        }
        Ok(divert) => {
            let mut moteur = Moteur::nouveau(divert);
            let limites = [(nom.clone(), ko)].into_iter().collect();
            match moteur.appliquer(&limites) {
                Err(message) => {
                    lignes.push(format!("ECHEC pilote : {message}"));
                    1
                }
                Ok(()) => {
                    lignes.push("pilote démarré".to_string());
                    let fin = Instant::now() + Duration::from_secs(secondes.min(600));
                    while Instant::now() < fin {
                        std::thread::sleep(Duration::from_secs(1));
                        lignes.push(format!("débit constaté : {} octets/s", moteur.mesure(&nom)));
                    }
                    let (passes, jetes) = moteur.bilan(&nom);
                    lignes.push(format!("octets passés : {passes} ; octets jetés : {jetes}"));
                    lignes.push(format!("programmes connectés : {}", moteur.applications().join(", ")));
                    moteur.arreter();
                    lignes.push("pilote arrêté proprement".to_string());
                    0
                }
            }
        }
    };
    let _ = std::fs::write(rapport, lignes.join("\r\n"));
    code
}
