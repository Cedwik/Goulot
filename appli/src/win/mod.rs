//! Partie Windows de Goulot. Le même `goulot.exe` joue deux rôles :
//!
//! - lancé normalement, il est la **fenêtre** (Tauri) et l'icône près de
//!   l'horloge, sans aucun droit particulier ;
//! - lancé avec `--moteur`, il est le **moteur** (voir `serveur.rs`), seul à
//!   tourner en administrateur.
//!
//! La fenêtre transmet ses demandes au moteur par un canal local (`tuyau.rs`) ;
//! le moteur les vérifie toutes avant de les appliquer.

mod demarrage;
mod divert;
mod icones;
mod moteur;
mod ports;
mod serveur;
mod tuyau;

use std::collections::BTreeMap;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use goulot_coeur::liaison::{self, Demande};
use goulot_coeur::reglages;
use serde_json::Value;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK, SW_HIDE};

use divert::Divert;
use moteur::Moteur;
use tuyau::Canal;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const FENETRE: &str = "principale";
/// Nom réservé, dans les demandes de la fenêtre, à la limite du PC entier.
const PC: &str = "*";

/// Texte → UTF-16 terminé par zéro, la forme attendue par Windows.
pub fn large(texte: &str) -> Vec<u16> {
    texte.encode_utf16().chain(std::iter::once(0)).collect()
}

fn boite(message: &str) {
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            large(message).as_ptr(),
            large("Goulot").as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
}

/// Le canal vers le moteur. `None` : le moteur s'est arrêté.
struct Lien(Mutex<Option<Canal>>);

impl Lien {
    /// Envoie une demande au moteur et attend sa réponse.
    fn demander(&self, demande: Demande) -> Result<Value, String> {
        let mut canal = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let reponse = canal.as_mut().and_then(|canal| {
            canal.ecrire(&demande.ecrire()).ok()?;
            canal.lire(liaison::REPONSE_MAX).ok()?
        });
        match reponse {
            Some(ligne) => liaison::lire_reponse(&ligne),
            None => {
                *canal = None;
                Err("Le moteur de Goulot s'est arrêté. Quittez Goulot (clic droit sur son icône près de \
                     l'horloge), puis relancez-le."
                    .to_string())
            }
        }
    }
}

/// Lance le moteur en demandant les droits administrateur à Windows.
/// `false` : la demande a été refusée.
fn lancer_moteur_avec_droits() -> bool {
    let Ok(programme) = std::env::current_exe() else { return false };
    let programme: Vec<u16> = programme.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let resultat = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            large("runas").as_ptr(),
            programme.as_ptr(),
            large("--moteur").as_ptr(),
            std::ptr::null(),
            SW_HIDE,
        )
    };
    // Convention de Windows : au-dessus de 32, le lancement a réussi.
    resultat as usize > 32
}

/// Joint le moteur ; s'il ne tourne pas, le lance. `patient` : à l'ouverture de
/// session, Windows lance le moteur de son côté, on lui laisse le temps d'arriver.
fn joindre(patient: bool) -> Result<Canal, String> {
    if let Ok(canal) = tuyau::joindre_pendant(Duration::from_secs(if patient { 10 } else { 0 })) {
        return Ok(canal);
    }
    // Par sa tâche planifiée si « Lancer Goulot avec Windows » est activé (aucune
    // demande de droits), sinon en passant par la demande de droits de Windows.
    if !demarrage::lancer_moteur() && !lancer_moteur_avec_droits() {
        return Err("Goulot a besoin des droits administrateur pour son moteur : le pilote réseau qui \
                    retient les paquets l'impose. Relancez Goulot et acceptez la demande de Windows."
            .to_string());
    }
    tuyau::joindre_pendant(Duration::from_secs(15)).map_err(|erreur| {
        format!(
            "Le moteur de Goulot n'a pas pu être joint. Vérifiez que goulot.exe, WinDivert.dll et \
             WinDivert64.sys sont dans le même dossier, puis relancez Goulot.\n\nDétail : {erreur}"
        )
    })
}

fn deja_lance() -> bool {
    unsafe {
        // Le verrou vit jusqu'à la fin du programme ; Windows le libère alors.
        CreateMutexW(std::ptr::null(), 0, large("Local\\Albatapp.Goulot").as_ptr());
        GetLastError() == ERROR_ALREADY_EXISTS
    }
}

// ---------- les demandes de la page ----------

// Chaque demande part telle quelle au moteur, qui la vérifie et l'applique.

/// Tout ce que la fenêtre affiche (une fois par seconde).
#[tauri::command(async)]
fn etat(lien: State<'_, Lien>) -> Result<Value, String> {
    lien.demander(Demande::Etat)
}

/// Pose (`ko`) ou retire (`null`) la limite d'un programme, ou du PC entier.
#[tauri::command(async)]
fn limiter(lien: State<'_, Lien>, nom: String, ko: Option<u64>) -> Result<(), String> {
    lien.demander(Demande::Limiter { nom, ko }).map(drop)
}

/// Met une limite en service ou en pause, sans la perdre.
#[tauri::command(async)]
fn activer(lien: State<'_, Lien>, nom: String, actif: bool) -> Result<(), String> {
    lien.demander(Demande::Activer { nom, actif }).map(drop)
}

/// Choisit l'unité d'affichage : Mbit/s (`true`) ou Mo/s.
#[tauri::command(async)]
fn unite(lien: State<'_, Lien>, mbit: bool) -> Result<(), String> {
    lien.demander(Demande::Unite { mbit }).map(drop)
}

/// Active ou retire le lancement de Goulot à l'ouverture de session.
#[tauri::command(rename = "demarrage", async)]
fn lancement(lien: State<'_, Lien>, actif: bool) -> Result<(), String> {
    lien.demander(Demande::Demarrage { actif }).map(drop)
}

/// Icône d'un programme connecté : 32 × 32 points en base64, ou rien.
#[tauri::command(async)]
fn icone(lien: State<'_, Lien>, nom: String) -> Option<String> {
    lien.demander(Demande::Icone { nom }).ok()?.as_str().map(str::to_string)
}

/// Boutons de la barre de titre, que l'interface dessine elle-même.
#[tauri::command]
fn fenetre(app: AppHandle, fenetre: WebviewWindow, action: String) {
    match action.as_str() {
        "reduire" => drop(fenetre.minimize()),
        "agrandir" => drop(match fenetre.is_maximized() {
            Ok(true) => fenetre.unmaximize(),
            _ => fenetre.maximize(),
        }),
        "deplacer" => drop(fenetre.start_dragging()),
        "masquer" => masquer(&app),
        _ => {}
    }
}

// ---------- fenêtre et icône près de l'horloge ----------

/// Montre la fenêtre et met le comptage des débits en route.
fn montrer(app: &AppHandle) {
    let _ = app.state::<Lien>().demander(Demande::Surveiller { actif: true });
    if let Some(f) = fenetre_de(app) {
        let _ = f.unminimize();
        let _ = f.show();
        let _ = f.set_focus();
    }
}

/// Cache la fenêtre : les limites continuent d'agir, le comptage s'arrête.
fn masquer(app: &AppHandle) {
    if let Some(f) = fenetre_de(app) {
        let _ = f.hide();
    }
    let _ = app.state::<Lien>().demander(Demande::Surveiller { actif: false });
}

fn fenetre_de(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(FENETRE)
}

fn installer(app: &mut tauri::App, reduit: bool) -> tauri::Result<()> {
    // Les fichiers du navigateur intégré vont dans le profil de l'utilisateur
    // (%LOCALAPPDATA%\be.albatapp.goulot), l'emplacement habituel : WebView2
    // refuse de travailler dans un sous-dossier de « Program Files ».
    let fenetre = WebviewWindowBuilder::new(app, FENETRE, WebviewUrl::App("index.html".into()))
        .title("Goulot")
        .inner_size(1152.0, 724.0)
        .min_inner_size(900.0, 560.0)
        .center()
        .decorations(false)
        .shadow(true)
        .visible(false)
        .build();
    if let Err(erreur) = &fenetre {
        boite(&format!(
            "Goulot n'a pas pu ouvrir sa fenêtre : le composant « Microsoft Edge WebView2 » de Windows \
             a refusé de démarrer.\n\nDétail : {erreur}"
        ));
    }
    fenetre?;

    let ouvrir = MenuItem::with_id(app, "ouvrir", "Ouvrir Goulot", true, None::<&str>)?;
    let quitter = MenuItem::with_id(app, "quitter", "Quitter Goulot", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&ouvrir, &quitter])?;
    let mut icone = TrayIconBuilder::with_id("goulot")
        .tooltip("Goulot")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, evenement| match evenement.id().as_ref() {
            "ouvrir" => montrer(app),
            // Le moteur s'arrête avec la fenêtre et rend alors tout le débit.
            "quitter" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|icone, evenement| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = evenement
            {
                montrer(icone.app_handle());
            }
        });
    if let Some(image) = app.default_window_icon() {
        icone = icone.icon(image.clone());
    }
    icone.build(app)?;

    if !reduit {
        montrer(app.handle());
    }
    Ok(())
}

fn journal(dossier: &Path) -> PathBuf {
    let profil = std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("be.albatapp.goulot"));
    match profil {
        Some(profil) if unsafe { IsUserAnAdmin() } == 0 => profil,
        _ => dossier.to_path_buf(),
    }
    .join("goulot-erreur.txt")
}

pub fn principal() {
    // On ne laisse pas l'environnement hérité changer le navigateur intégré
    // (autre exécutable, options, dossier de données).
    for variable in [
        "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        "WEBVIEW2_USER_DATA_FOLDER",
        "WEBVIEW2_RELEASE_CHANNEL_PREFERENCE",
        "WEBVIEW2_CHANNEL_SEARCH_KIND",
    ] {
        std::env::remove_var(variable);
    }
    let Some(dossier) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    else {
        return;
    };
    // Une panne imprévue laisse une trace lisible, au lieu de disparaître sans un mot :
    // à côté de goulot.exe pour le moteur, dans le profil pour la fenêtre, qui n'a
    // pas le droit d'écrire dans « Program Files ».
    let journal = journal(&dossier);
    std::panic::set_hook(Box::new(move |panne| {
        if let Some(parent) = journal.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&journal, format!("Goulot {VERSION} s'est arrêté sur une erreur :\r\n{panne}\r\n"));
    }));
    let arguments: Vec<String> = std::env::args().collect();
    match arguments.get(1).map(String::as_str) {
        Some("--moteur") => return serveur::principal(&dossier),
        Some("--essai") => std::process::exit(essai(&dossier, &arguments[2..])),
        Some("--essai-demarrage") => std::process::exit(essai_demarrage(&arguments[2..])),
        Some("--essai-liaison") => std::process::exit(essai_liaison(&arguments[2..])),
        _ => {}
    }
    if deja_lance() {
        boite("Goulot est déjà lancé : son icône est près de l'horloge.");
        return;
    }
    let reduit = arguments.iter().any(|a| a == "--reduit");
    let canal = match joindre(reduit) {
        Ok(canal) => canal,
        Err(message) => {
            boite(&message);
            return;
        }
    };

    let resultat = tauri::Builder::default()
        .manage(Lien(Mutex::new(Some(canal))))
        .invoke_handler(tauri::generate_handler![etat, limiter, activer, unite, lancement, icone, fenetre])
        .setup(move |app| {
            installer(app, reduit)?;
            Ok(())
        })
        .on_window_event(|fenetre, evenement| {
            // Fermer la fenêtre (Alt+F4 compris) la range près de l'horloge ; « Quitter » est dans le menu de l'icône.
            if let WindowEvent::CloseRequested { api, .. } = evenement {
                api.prevent_close();
                masquer(fenetre.app_handle());
            }
        })
        .run(tauri::generate_context!());
    if resultat.is_err() {
        boite("Goulot n'a pas pu ouvrir sa fenêtre. Le composant WebView2 de Windows est peut-être absent.");
    }
}

// ---------- modes d'essai, sans fenêtre, pour la vérification automatique ----------

/// `goulot.exe --essai <programme.exe ou *> <Ko/s> <secondes> <rapport.txt>`
/// Limite le programme (ou le PC entier avec `*`) pendant la durée donnée et écrit ce qui s'est passé.
fn essai(dossier: &Path, arguments: &[String]) -> i32 {
    let [nom, ko, secondes, rapport] = arguments else { return 2 };
    let (Ok(ko), Ok(secondes)) = (ko.parse::<u64>(), secondes.parse::<u64>()) else { return 2 };
    let (limites, pc): (BTreeMap<String, u64>, Option<u64>) = if nom == PC {
        (BTreeMap::new(), Some(ko))
    } else {
        let Some(nom) = reglages::normaliser(nom) else { return 2 };
        ([(nom, ko)].into(), None)
    };
    let mut lignes = vec![format!("Goulot {VERSION} : essai de {nom} à {ko} Ko/s pendant {secondes} s")];
    let code = match Divert::charger(dossier) {
        Err(message) => {
            lignes.push(format!("ECHEC chargement : {message}"));
            1
        }
        Ok(divert) => {
            let mut moteur = Moteur::nouveau(divert);
            let demarre = moteur.appliquer(&limites, pc).and_then(|()| moteur.surveiller(true));
            match demarre {
                Err(message) => {
                    lignes.push(format!("ECHEC pilote : {message}"));
                    1
                }
                Ok(()) => {
                    lignes.push("pilote démarré, comptage en route".to_string());
                    let fin = Instant::now() + Duration::from_secs(secondes.min(600));
                    while Instant::now() < fin {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    for nom in limites.keys() {
                        let (passes, jetes) = moteur.bilan(nom);
                        lignes.push(format!("{nom} : octets passés {passes}, jetés {jetes}"));
                    }
                    let mut cumuls: Vec<_> = moteur.cumuls().into_iter().collect();
                    cumuls.sort();
                    for (nom, (recus, envoyes)) in cumuls {
                        let icone = moteur.chemin(&nom).and_then(|c| icones::extraire(&c)).is_some();
                        lignes.push(format!("compté : {nom} reçu {recus} envoyé {envoyes} icône {icone}"));
                    }
                    moteur.fermer();
                    lignes.push("pilote arrêté proprement".to_string());
                    0
                }
            }
        }
    };
    let _ = std::fs::write(rapport, lignes.join("\r\n"));
    code
}

/// `goulot.exe --essai-demarrage <rapport.txt>` : crée la tâche de lancement
/// automatique, vérifie qu'elle existe, la retire, vérifie qu'elle a disparu.
fn essai_demarrage(arguments: &[String]) -> i32 {
    let [rapport] = arguments else { return 2 };
    let avant = demarrage::actif();
    let creation = demarrage::regler(true);
    let presente = demarrage::actif();
    let retrait = demarrage::regler(false);
    let absente = !demarrage::actif();
    let texte = format!(
        "tâche présente avant : {avant}\r\ncréation : {creation:?}\r\nprésente après création : {presente}\r\n\
         retrait : {retrait:?}\r\nabsente après retrait : {absente}"
    );
    let _ = std::fs::write(rapport, texte);
    if creation.is_ok() && presente && retrait.is_ok() && absente { 0 } else { 1 }
}

/// `goulot.exe --essai-liaison <programme.exe> <Ko/s> <secondes> <rapport.txt>`
/// Se présente au moteur déjà lancé, comme le fait la fenêtre, lui demande de
/// limiter le programme pendant la durée donnée, puis retire la limite.
/// Lancé sans droits administrateur, il prouve que la fenêtre n'en a pas besoin.
fn essai_liaison(arguments: &[String]) -> i32 {
    let [nom, ko, secondes, rapport] = arguments else { return 2 };
    let (Ok(ko), Ok(secondes)) = (ko.parse::<u64>(), secondes.parse::<u64>()) else { return 2 };
    let administrateur = unsafe { IsUserAnAdmin() } != 0;
    let mut lignes = vec![format!("Goulot {VERSION} : essai de la liaison, droits administrateur : {administrateur}")];
    let reussi = match tuyau::joindre() {
        Err(erreur) => {
            lignes.push(format!("ECHEC : moteur injoignable ({erreur})"));
            false
        }
        Ok(canal) => {
            let lien = Lien(Mutex::new(Some(canal)));
            let version = lien.demander(Demande::Etat).map(|etat| etat["version"].to_string());
            lignes.push(format!("état reçu du moteur : {version:?}"));
            let refus = lien.demander(Demande::Limiter { nom: nom.clone(), ko: Some(1) });
            lignes.push(format!("débit de 1 Ko/s : {refus:?}"));
            let pose = lien.demander(Demande::Limiter { nom: nom.clone(), ko: Some(ko) });
            lignes.push(format!("limite de {ko} Ko/s sur {nom} : {pose:?}"));
            std::thread::sleep(Duration::from_secs(secondes.min(600)));
            let retrait = lien.demander(Demande::Limiter { nom: nom.clone(), ko: None });
            lignes.push(format!("limite retirée : {retrait:?}"));
            version.is_ok() && refus.is_err() && pose.is_ok() && retrait.is_ok()
        }
    };
    lignes.push(format!("résultat : {}", if reussi { "réussi" } else { "ECHEC" }));
    let _ = std::fs::write(rapport, lignes.join("\r\n"));
    if reussi { 0 } else { 1 }
}
