//! Partie Windows de Goulot. Le même `goulot.exe` joue deux rôles :
//!
//! - lancé normalement, il est la **fenêtre** (Tauri) et l'icône près de
//!   l'horloge, sans aucun droit particulier ;
//! - lancé avec `--moteur`, il est le **moteur** (voir `serveur.rs`), seul à
//!   tourner en administrateur.
//!
//! La fenêtre transmet ses demandes au moteur par un canal local (`tuyau.rs`) ;
//! le moteur les vérifie toutes avant de les appliquer.

mod annonce;
mod bandeau;
mod demarrage;
mod disques;
mod divert;
mod icones;
mod installes;
mod menage;
mod moteur;
mod ports;
mod serveur;
mod sonde;
mod tuyau;

use std::collections::BTreeMap;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use goulot_coeur::liaison::{self, Demande};
use goulot_coeur::reglages;
use serde_json::Value;
use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, RunEvent, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK, SW_HIDE};

use divert::Divert;
use moteur::Moteur;
use tuyau::Canal;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const FENETRE: &str = "principale";
const MENU_BANDEAU: &str = "bandeau";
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

/// Début du message d'un moteur arrêté : la page y reconnaît quand proposer « Relancer le moteur ».
const MOTEUR_ARRETE: &str = "Le moteur de Goulot s'est arrêté.";
/// Délai entre deux essais de relance automatique du moteur.
const ENTRE_RELANCES: Duration = Duration::from_secs(20);

/// Le canal vers le moteur.
struct Lien {
    /// `None` : le moteur s'est arrêté.
    canal: Mutex<Option<Canal>>,
    /// La fenêtre principale est montrée : à redire à un moteur relancé.
    visible: AtomicBool,
    derniere_relance: Mutex<Option<Instant>>,
}

impl Lien {
    fn nouveau(canal: Canal) -> Lien {
        Lien { canal: Mutex::new(Some(canal)), visible: AtomicBool::new(false), derniere_relance: Mutex::new(None) }
    }

    fn echanger(canal: &mut Option<Canal>, demande: &Demande) -> Option<String> {
        let canal = canal.as_mut()?;
        canal.ecrire(&demande.ecrire()).ok()?;
        canal.lire(liaison::REPONSE_MAX).ok()?
    }

    /// Envoie une demande au moteur et attend sa réponse. Si le moteur s'est
    /// arrêté (panne, pilote graphique mis à jour, arrêt forcé), il est relancé
    /// sans rien demander quand c'est possible, et la demande est redite.
    fn demander(&self, demande: Demande) -> Result<Value, String> {
        // Le moteur refuserait une demande plus longue : autant ne pas l'envoyer.
        if demande.ecrire().len() >= liaison::DEMANDE_MAX {
            return Err("Ce dossier est trop profond pour que Goulot y entre.".to_string());
        }
        let mut canal = self.canal.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ligne) = Self::echanger(&mut canal, &demande) {
            return liaison::lire_reponse(&ligne);
        }
        *canal = None;
        let attendre = {
            let mut derniere = self.derniere_relance.lock().unwrap_or_else(|e| e.into_inner());
            let trop_tot = derniere.is_some_and(|d| d.elapsed() < ENTRE_RELANCES);
            if !trop_tot {
                *derniere = Some(Instant::now());
            }
            trop_tot
        };
        if !attendre {
            *canal = rejoindre_sans_demande();
            if canal.is_some() {
                // Le moteur relancé relit ses réglages ; il lui manque seulement l'état de la fenêtre.
                let visible = Demande::Surveiller { actif: self.visible.load(Ordering::SeqCst) };
                let _ = Self::echanger(&mut canal, &visible);
                if let Some(ligne) = Self::echanger(&mut canal, &demande) {
                    return liaison::lire_reponse(&ligne);
                }
                *canal = None;
            }
        }
        Err(format!(
            "{MOTEUR_ARRETE} Goulot n'a pas pu le relancer tout seul : cliquez sur « Relancer le moteur » \
             et acceptez la demande de Windows."
        ))
    }

    /// Relance demandée par l'utilisateur : passe au besoin par la demande de droits de Windows.
    fn relancer(&self) -> Result<(), String> {
        let mut canal = self.canal.lock().unwrap_or_else(|e| e.into_inner());
        if Self::echanger(&mut canal, &Demande::Alertes).is_some() {
            return Ok(());
        }
        *canal = Some(joindre(false).map_err(|erreur| format!("{MOTEUR_ARRETE} {erreur}"))?);
        let visible = Demande::Surveiller { actif: self.visible.load(Ordering::SeqCst) };
        let _ = Self::echanger(&mut canal, &visible);
        Ok(())
    }
}

/// Rejoint un moteur déjà revenu, ou le relance par sa tâche planifiée. Jamais
/// de demande de droits ici : elle surgirait sans que personne n'ait rien demandé.
fn rejoindre_sans_demande() -> Option<Canal> {
    if let Ok(canal) = tuyau::joindre_pendant(Duration::ZERO) {
        return Some(canal);
    }
    if !demarrage::lancer_moteur() {
        return None;
    }
    tuyau::joindre_pendant(Duration::from_secs(10)).ok()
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
             WinDivert64.sys sont dans le même dossier, puis relancez Goulot en acceptant la demande de Windows.\n\nDétail : {erreur}"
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

/// Mémoire de chaque programme ; `courbes` : avec les courbes sur une heure.
#[tauri::command(async)]
fn memoire(lien: State<'_, Lien>, courbes: bool) -> Result<Value, String> {
    lien.demander(Demande::Memoire { courbes })
}

/// Détail de la mémoire d'un programme.
#[tauri::command(async)]
fn detail(lien: State<'_, Lien>, nom: String) -> Result<Value, String> {
    lien.demander(Demande::Detail { nom })
}

/// Pose (`mo`) ou retire (`null`) le seuil d'alerte de mémoire d'un programme.
#[tauri::command(async)]
fn seuil(lien: State<'_, Lien>, nom: String, mo: Option<u64>) -> Result<(), String> {
    lien.demander(Demande::Seuil { nom, mo }).map(drop)
}

/// Montre le fichier d'un programme dans l'Explorateur de Windows.
/// La page ne donne qu'un nom : l'emplacement vient du moteur, et l'Explorateur
/// est lancé par la fenêtre, donc sans droits administrateur.
#[tauri::command(async)]
fn ouvrir(lien: State<'_, Lien>, nom: String) -> Result<(), String> {
    let refus = || "Emplacement du programme introuvable.".to_string();
    let detail = lien.demander(Demande::Detail { nom })?;
    let chemin = detail["chemin"].as_str().ok_or_else(refus)?;
    if chemin.contains('"') || !Path::new(chemin).is_absolute() || !Path::new(chemin).is_file() {
        return Err(refus());
    }
    // Chemin complet de l'Explorateur : on ne se fie pas à la variable PATH.
    let mut tampon = [0u16; 300];
    let n = unsafe { GetWindowsDirectoryW(tampon.as_mut_ptr(), tampon.len() as u32) } as usize;
    if n == 0 || n >= tampon.len() {
        return Err(refus());
    }
    let explorateur = PathBuf::from(String::from_utf16_lossy(&tampon[..n])).join("explorer.exe");
    std::process::Command::new(explorateur)
        .raw_arg(format!("/select,\"{chemin}\""))
        .spawn()
        .map(drop)
        .map_err(|_| refus())
}

// ---------- l'onglet Disque ----------

/// Où en est l'analyse du disque, et le contenu d'un dossier désigné par ses noms.
#[tauri::command(async)]
fn disque(lien: State<'_, Lien>, noms: Vec<String>) -> Result<Value, String> {
    lien.demander(Demande::Disque { noms })
}

#[tauri::command(async)]
fn disque_analyser(lien: State<'_, Lien>, lecteur: String) -> Result<(), String> {
    lien.demander(Demande::DisqueAnalyser { lecteur }).map(drop)
}

/// Envoie à la Corbeille un élément qui appartient à l'utilisateur. `false` : annulé dans Windows.
#[tauri::command(async)]
fn jeter(chemin: String) -> Result<bool, String> {
    menage::jeter(&chemin)
}

/// Montre un fichier ou un dossier dans l'Explorateur de Windows.
#[tauri::command(async)]
fn voir_dossier(chemin: String) -> Result<(), String> {
    menage::voir(&chemin)
}

/// Ce que pèsent les fichiers temporaires : ceux de l'utilisateur, mesurés ici,
/// et ceux de Windows, que seul le moteur peut lire.
#[tauri::command(async)]
fn nettoyage(lien: State<'_, Lien>) -> Result<Value, String> {
    let systeme = lien.demander(Demande::NettoyageSysteme)?;
    Ok(serde_json::json!({ "familles": menage::mesurer(), "systeme": systeme }))
}

/// La mesure des fichiers temporaires de Windows seule, redemandée tant qu'elle est en cours.
#[tauri::command(async)]
fn nettoyage_systeme(lien: State<'_, Lien>) -> Result<Value, String> {
    lien.demander(Demande::NettoyageSysteme)
}

#[tauri::command(async)]
fn nettoyage_liste(famille: String) -> Result<Value, String> {
    menage::lister(&famille)
}

/// Vide les familles choisies. Tout se fait sans droits administrateur.
#[tauri::command(async)]
fn nettoyer(familles: Vec<String>) -> Result<Value, String> {
    if familles.len() > 8 {
        return Err("Demande refusée.".to_string());
    }
    menage::nettoyer(&familles)
}

/// Ouvre une page des Paramètres de Windows : « stockage » ou « applications ».
#[tauri::command(async)]
fn page_windows(page: String) -> Result<(), String> {
    menage::page_windows(&page)
}

#[tauri::command(async)]
fn programmes() -> Value {
    installes::decrire()
}

/// Lance le désinstallateur d'un programme, désigné par sa clé dans la liste de Windows.
#[tauri::command(async)]
fn desinstaller(cle: String) -> Result<(), String> {
    installes::desinstaller(&cle)
}

#[tauri::command(async)]
fn restes() -> Value {
    installes::restes()
}

#[tauri::command(async)]
fn jeter_reste(chemin: String) -> Result<bool, String> {
    installes::jeter(&chemin)
}

/// Bouton « Relancer le moteur » de la page, quand la relance automatique n'a pas suffi.
#[tauri::command(async)]
fn relancer(lien: State<'_, Lien>) -> Result<(), String> {
    lien.relancer()
}

/// Met ou retire une valeur du bandeau : celle d'un programme, ou du PC entier (`*`).
#[tauri::command(async)]
fn epingler(lien: State<'_, Lien>, nom: String, valeur: String, actif: bool) -> Result<(), String> {
    lien.demander(Demande::Epingler { nom, valeur, actif }).map(drop)
}

/// Puissance du processeur à pleine charge, en watts, pour l'estimation de la consommation.
#[tauri::command(async)]
fn puissance(lien: State<'_, Lien>, watts: u64) -> Result<(), String> {
    lien.demander(Demande::Puissance { watts }).map(drop)
}

/// Garde, ou non, la fenêtre de Goulot au premier plan, et retient ce choix.
#[tauri::command(async)]
fn premier_plan(app: AppHandle, lien: State<'_, Lien>, actif: bool) -> Result<(), String> {
    app.state::<Cadre>().premier_plan.store(actif, Ordering::SeqCst);
    if let Some(f) = fenetre_de(&app) {
        let _ = f.set_always_on_top(actif);
    }
    lien.demander(Demande::PremierPlan { actif }).map(drop)
}

/// Affiche ou masque le bandeau, depuis les réglages ou depuis sa croix.
#[tauri::command(async)]
fn bandeau_visible(app: AppHandle, actif: bool) -> Result<(), String> {
    regler_bandeau(&app, actif)
}

/// Remet le bandeau à sa place de départ, au-dessus de la barre des tâches, et l'affiche.
#[tauri::command(async)]
fn bandeau_replacer(app: AppHandle) -> Result<(), String> {
    bandeau::replacer();
    regler_bandeau(&app, true)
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

/// Ce que la fenêtre garde d'une ouverture à l'autre, puisqu'elle est déchargée
/// quand elle est rangée : sa place, sa taille, et l'épingle de premier plan.
#[derive(Default)]
struct Cadre {
    premier_plan: AtomicBool,
    place: Mutex<Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>>,
    /// Une seule ouverture à la fois.
    ouverture: Mutex<()>,
}

/// Crée la fenêtre de Goulot. Les fichiers du navigateur intégré vont dans le
/// profil de l'utilisateur (%LOCALAPPDATA%\be.albatapp.goulot), l'emplacement
/// habituel : WebView2 refuse de travailler dans un sous-dossier de « Program Files ».
fn creer_fenetre(app: &AppHandle, page: &str) -> Option<WebviewWindow> {
    let cadre = app.state::<Cadre>();
    let fenetre = WebviewWindowBuilder::new(app, FENETRE, WebviewUrl::App(page.into()))
        .title("Goulot")
        .inner_size(1152.0, 724.0)
        .min_inner_size(900.0, 560.0)
        .center()
        .decorations(false)
        .shadow(true)
        .always_on_top(cadre.premier_plan.load(Ordering::SeqCst))
        .visible(false)
        .build();
    match fenetre {
        Ok(fenetre) => {
            // Rouverte, la fenêtre reprend la place et la taille qu'elle avait.
            if let Some((place, taille)) = *cadre.place.lock().unwrap_or_else(|e| e.into_inner()) {
                let _ = fenetre.set_size(taille);
                let _ = fenetre.set_position(place);
            }
            Some(fenetre)
        }
        Err(erreur) => {
            boite(&format!(
                "Goulot n'a pas pu ouvrir sa fenêtre : le composant « Microsoft Edge WebView2 » de Windows \
                 a refusé de démarrer.\n\nDétail : {erreur}"
            ));
            None
        }
    }
}

/// Montre la fenêtre et met le comptage des débits en route. Rangée, la fenêtre
/// n'existe plus (aucun navigateur intégré ne tourne) : elle est alors recréée.
/// À ne pas appeler depuis le fil principal : y créer une fenêtre le bloquerait.
fn montrer(app: &AppHandle, page: &str) {
    let cadre = app.state::<Cadre>();
    let _une_seule = cadre.ouverture.lock().unwrap_or_else(|e| e.into_inner());
    let Some(fenetre) = fenetre_de(app).or_else(|| creer_fenetre(app, page)) else { return };
    app.state::<Lien>().visible.store(true, Ordering::SeqCst);
    let _ = app.state::<Lien>().demander(Demande::Surveiller { actif: true });
    let _ = fenetre.unminimize();
    let _ = fenetre.show();
    let _ = fenetre.set_focus();
}

/// Ouvre Goulot depuis l'icône près de l'horloge ou depuis le bandeau.
fn ouvrir_goulot(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || montrer(&app, "index.html"));
}

/// Range la fenêtre près de l'horloge : elle est fermée pour de bon, ce qui
/// décharge le navigateur intégré. Les limites continuent d'agir.
fn masquer(app: &AppHandle) {
    if let Some(f) = fenetre_de(app) {
        let _ = f.close();
    }
}

/// La fenêtre se ferme : sa place est retenue, le comptage des débits s'arrête.
fn fenetre_fermee(fenetre: &tauri::Window) {
    let app = fenetre.app_handle();
    if !fenetre.is_maximized().unwrap_or(false) && !fenetre.is_minimized().unwrap_or(false) {
        if let (Ok(place), Ok(taille)) = (fenetre.outer_position(), fenetre.inner_size()) {
            *app.state::<Cadre>().place.lock().unwrap_or_else(|e| e.into_inner()) = Some((place, taille));
        }
    }
    app.state::<Lien>().visible.store(false, Ordering::SeqCst);
    let lien = app.clone();
    // Hors du fil principal : le moteur peut mettre un instant à répondre.
    std::thread::spawn(move || {
        let _ = lien.state::<Lien>().demander(Demande::Surveiller { actif: false });
    });
}

fn fenetre_de(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(FENETRE)
}

/// Affiche ou masque le bandeau, retient ce choix et tient la case du menu à jour.
fn regler_bandeau(app: &AppHandle, actif: bool) -> Result<(), String> {
    bandeau::afficher(actif);
    if let Some(case) = app.try_state::<CaseBandeau>() {
        let _ = case.0.set_checked(actif);
    }
    app.state::<Lien>().demander(Demande::BandeauVisible { actif }).map(drop)
}

/// La case « Afficher le bandeau » du menu de l'icône près de l'horloge.
struct CaseBandeau(CheckMenuItem<tauri::Wry>);

/// Demande régulièrement au moteur ses alertes (seuil de mémoire dépassé,
/// programme à surveiller) et les montre par une notification de Windows,
/// que la fenêtre soit ouverte ou rangée.
fn fil_alertes(app: AppHandle) {
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let Ok(alertes) = app.state::<Lien>().demander(Demande::Alertes) else { continue };
        for alerte in alertes.as_array().into_iter().flatten().take(5) {
            if let (Some(titre), Some(texte)) = (alerte["titre"].as_str(), alerte["texte"].as_str()) {
                annonce::montrer(titre, texte);
            }
        }
    }
}

fn installer(app: &mut tauri::App, reduit: bool, page: &str) -> tauri::Result<()> {
    // Réglages retenus par le moteur : premier plan, bandeau affiché, place du bandeau.
    let (etat, valeurs) = {
        let lien = app.state::<Lien>();
        (lien.demander(Demande::Etat).unwrap_or_default(), lien.demander(Demande::Bandeau).unwrap_or_default())
    };
    let bandeau_visible = valeurs["visible"].as_bool().unwrap_or(true);
    let place = valeurs["place"].as_array().and_then(|p| match p.as_slice() {
        [x, y] => Some((x.as_i64()? as i32, y.as_i64()? as i32)),
        _ => None,
    });
    app.state::<Cadre>().premier_plan.store(etat["premier_plan"].as_bool().unwrap_or(false), Ordering::SeqCst);
    // Le bandeau est dessiné par Windows, dans son propre fil : pas de navigateur intégré pour lui.
    bandeau::lancer(app.handle().clone(), bandeau_visible, place);

    let ouvrir = MenuItem::with_id(app, "ouvrir", "Ouvrir Goulot", true, None::<&str>)?;
    let case = CheckMenuItem::with_id(app, MENU_BANDEAU, "Afficher le bandeau", true, bandeau_visible, None::<&str>)?;
    let quitter = MenuItem::with_id(app, "quitter", "Quitter Goulot", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&ouvrir, &case, &quitter])?;
    app.manage(CaseBandeau(case));
    let mut icone = TrayIconBuilder::with_id("goulot")
        .tooltip("Goulot")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, evenement| match evenement.id().as_ref() {
            "ouvrir" => ouvrir_goulot(app),
            MENU_BANDEAU => {
                let _ = regler_bandeau(app, !bandeau::visible());
            }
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
                ouvrir_goulot(icone.app_handle());
            }
        });
    if let Some(image) = app.default_window_icon() {
        icone = icone.icon(image.clone());
    }
    icone.build(app)?;

    let alertes = app.handle().clone();
    std::thread::spawn(move || fil_alertes(alertes));

    // Lancé réduit (avec Windows), Goulot n'ouvre aucune fenêtre : seuls le moteur,
    // l'icône et le bandeau tournent, sans navigateur intégré.
    if !reduit {
        let app = app.handle().clone();
        let page = page.to_string();
        std::thread::spawn(move || montrer(&app, &page));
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
        Some("--essai-memoire") => std::process::exit(essai_memoire(&arguments[2..])),
        Some("--essai-disque") => std::process::exit(essai_disque(&arguments[2..])),
        Some("--essai-annonce") => {
            annonce::montrer("lm studio.exe dépasse son seuil de mémoire", "13,1 Go de RAM utilisés, seuil fixé à 12,0 Go.");
            return;
        }
        _ => {}
    }
    if deja_lance() {
        // Relancer Goulot ouvre la fenêtre de celui qui tourne déjà.
        if !bandeau::demander_ouverture() {
            boite("Goulot est déjà lancé : son icône est près de l'horloge.");
        }
        return;
    }
    let reduit = arguments.iter().any(|a| a == "--reduit");
    // « --memoire » ouvre directement l'onglet Mémoire.
    let page = if arguments.iter().any(|a| a == "--memoire") { "index.html#memoire" } else { "index.html" };
    let canal = match joindre(reduit) {
        Ok(canal) => canal,
        Err(message) => {
            boite(&message);
            return;
        }
    };

    let resultat = tauri::Builder::default()
        .manage(Lien::nouveau(canal))
        .manage(Cadre::default())
        .invoke_handler(tauri::generate_handler![
            etat,
            limiter,
            activer,
            unite,
            lancement,
            icone,
            memoire,
            detail,
            seuil,
            ouvrir,
            relancer,
            disque,
            disque_analyser,
            jeter,
            voir_dossier,
            nettoyage,
            nettoyage_systeme,
            nettoyage_liste,
            nettoyer,
            page_windows,
            programmes,
            desinstaller,
            restes,
            jeter_reste,
            epingler,
            puissance,
            premier_plan,
            bandeau_visible,
            bandeau_replacer,
            fenetre
        ])
        .setup(move |app| {
            installer(app, reduit, page)?;
            Ok(())
        })
        .on_window_event(|fenetre, evenement| {
            // Fermer la fenêtre (Alt+F4 compris) la range près de l'horloge ; « Quitter » est dans le menu de l'icône.
            if let WindowEvent::CloseRequested { .. } = evenement {
                fenetre_fermee(fenetre);
            }
        })
        .build(tauri::generate_context!());
    match resultat {
        // Sans fenêtre, Goulot continue : il ne s'arrête que par « Quitter ».
        Ok(application) => application.run(|_, evenement| {
            if let RunEvent::ExitRequested { api, code: None, .. } = evenement {
                api.prevent_exit();
            }
        }),
        Err(_) => boite("Goulot n'a pas pu démarrer. Le composant WebView2 de Windows est peut-être absent."),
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
    let sur = demarrage::emplacement_sur();
    let avant = demarrage::actif();
    let creation = demarrage::regler(true);
    let presente = demarrage::actif();
    // La tâche créée doit être reconnue comme visant ce programme, sinon elle serait retirée au prochain lancement.
    let visee = demarrage::moteur_vise_ce_programme();
    let retrait = demarrage::regler(false);
    let absente = !demarrage::actif();
    let texte = format!(
        "emplacement sûr : {sur}\r\ntâche présente avant : {avant}\r\ncréation : {creation:?}\r\nprésente après création : {presente}\r\n\
         vise ce programme : {visee:?}\r\n\
         retrait : {retrait:?}\r\nabsente après retrait : {absente}"
    );
    let _ = std::fs::write(rapport, texte);
    // Dans « Program Files » : la tâche se crée puis se retire. Ailleurs : elle est refusée.
    let conforme = if sur { creation.is_ok() && presente && visee == Some(true) && retrait.is_ok() && absente } else { creation.is_err() && !presente && visee.is_none() && absente };
    if conforme { 0 } else { 1 }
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
            let lien = Lien::nouveau(canal);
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

/// `goulot.exe --essai-memoire <programme.exe> <rapport.txt>`
/// Relève la mémoire comme le fait le moteur, deux fois à trois secondes
/// d'écart, et écrit ce qu'il trouve, dont la RAM du programme donné.
fn essai_memoire(arguments: &[String]) -> i32 {
    use goulot_coeur::memoire::Suivi;
    let [nom, rapport] = arguments else { return 2 };
    let Some(nom) = reglages::normaliser(nom) else { return 2 };
    let mut sonde = sonde::Sonde::nouvelle();
    let mut suivi = Suivi::default();
    let (mesures, totaux) = sonde.relever();
    suivi.relever(0.0, &mesures, totaux);
    std::thread::sleep(Duration::from_secs(3));
    let (mesures, totaux) = sonde.relever();
    suivi.relever(3.0, &mesures, totaux);
    let liste = suivi.liste(false);
    let mo = |v: &Value| v.as_u64().unwrap_or(0) >> 20;
    let mut lignes = vec![
        format!("Goulot {VERSION} : essai du relevé de mémoire, RAM propre à chaque processus : {}", sonde.ram_propre()),
        format!("processus consultés : {}", mesures.len()),
        format!("processeurs logiques : {}", totaux.coeurs),
        format!("RAM du PC : {} Mo utilisés sur {} Mo", mo(&liste["ram_utilisee"]), mo(&liste["ram_totale"])),
        format!("RAM non expliquée par les programmes : {} Mo", mo(&liste["ecart"])),
        format!("VRAM : {} Mo utilisés, total {}", mo(&liste["vram_utilisee"]), liste["vram_totale"]),
        format!("Goulot lui-même : {} Mo", mo(&liste["propre"]["ram"])),
    ];
    for ligne in liste["lignes"].as_array().into_iter().flatten().take(5) {
        lignes.push(format!("  {} : {} Mo", ligne["nom"], mo(&ligne["ram"])));
    }
    let detail = suivi.detail(&nom);
    let ram = detail.as_ref().map_or(0, |d| mo(&d["ram"]));
    let debut = detail.as_ref().map_or(0, |d| d["debut"].as_u64().unwrap_or(0));
    lignes.push(format!("{nom} : {ram} Mo, lancé à {debut} ms depuis 1970"));
    // Mesures de la 1.3 : carte graphique, disque, puissance. Elles sont données
    // telles quelles : une machine sans carte graphique n'a ni usage ni capteur.
    lignes.push(match totaux.gpu_watts {
        Some(watts) => format!("capteur de la carte graphique : {watts:.1} W"),
        None => "capteur de la carte graphique : illisible sur cette machine".to_string(),
    });
    if let Some(d) = &detail {
        lignes.push(format!(
            "{nom} : processeur {:.1} %, carte graphique {:.1} %, disque {} octets/s, puissance estimée {:.1} W",
            d["processeur"].as_f64().unwrap_or(0.0),
            d["gpu"].as_f64().unwrap_or(0.0),
            d["disque"].as_u64().unwrap_or(0),
            d["watts_gpu"].as_f64().unwrap_or(0.0) + d["watts_processeur"].as_f64().unwrap_or(0.0),
        ));
    }
    lignes.push(format!("puissance estimée du PC : {:.1} W", suivi.valeur("*", "watts").unwrap_or(0.0)));
    let reussi = mesures.len() >= 20
        && mo(&liste["ram_totale"]) >= 1024
        && mo(&liste["ram_utilisee"]) >= 256
        && mo(&liste["propre"]["ram"]) >= 1
        && ram >= 1
        && debut > 1_600_000_000_000;
    lignes.push(format!("résultat : {}", if reussi { "réussi" } else { "ECHEC" }));
    let _ = std::fs::write(rapport, lignes.join("\r\n"));
    if reussi { 0 } else { 1 }
}

/// `goulot.exe --essai-disque <lecteur> <rapport.txt>`
/// Essai en lecture seule de l'onglet Disque : analyse d'un lecteur comme le
/// fait le moteur, mesure des fichiers temporaires, liste des programmes.
/// Rien n'est effacé, désinstallé ni envoyé à la Corbeille par cet essai.
fn essai_disque(arguments: &[String]) -> i32 {
    let [lecteur, rapport] = arguments else { return 2 };
    let mut lignes = vec![format!("Goulot {VERSION} : essai en lecture seule de l'onglet Disque sur {lecteur}")];
    let mut fautes = Vec::new();
    let attendre = |fini: &dyn Fn() -> bool| {
        let depart = Instant::now();
        while !fini() && depart.elapsed() < Duration::from_secs(240) {
            std::thread::sleep(Duration::from_millis(500));
        }
        fini()
    };

    // 1. L'analyse du lecteur, par le même chemin que le moteur.
    let disques = disques::Disques::default();
    if disques.analyser("zz").is_ok() || disques.analyser("serveur").is_ok() {
        fautes.push("un lecteur invalide a été accepté".to_string());
    }
    match disques.analyser(lecteur) {
        Err(message) => fautes.push(format!("analyse refusée : {message}")),
        Ok(()) => {
            if !attendre(&|| disques.decrire(&[])["analyse"] == true) {
                fautes.push("l'analyse n'a pas fini en 4 minutes".to_string());
            }
            let etat = disques.decrire(&[]);
            lignes.push(format!("disques du PC : {}", etat["lecteurs"]));
            lignes.push(format!(
                "analyse de {} : {} fichiers, {} Mo, en {:.1} s",
                etat["lecteur"],
                etat["fichiers_vus"],
                etat["octets_vus"].as_u64().unwrap_or(0) >> 20,
                etat["duree"].as_f64().unwrap_or(0.0)
            ));
            let enfants = etat["dossier"]["enfants"].as_array().cloned().unwrap_or_default();
            for enfant in enfants.iter().take(6) {
                lignes.push(format!(
                    "  {} : {} Mo, {}, supprimable : {}",
                    enfant["chemin"],
                    enfant["taille"].as_u64().unwrap_or(0) >> 20,
                    enfant["nature"],
                    enfant["supprimable"]
                ));
            }
            if etat["fichiers_vus"].as_u64().unwrap_or(0) == 0 || enfants.is_empty() {
                fautes.push("l'analyse n'a rien trouvé".to_string());
            }
            // On entre dans le premier dossier qui s'ouvre, par son nom.
            if let Some(nom) = enfants.iter().find(|e| e["ouvrable"] == true).and_then(|e| e["nom"].as_str()) {
                let dedans = disques.decrire(&[nom.to_string()]);
                lignes.push(format!("dans {nom} : {} éléments", dedans["dossier"]["enfants"].as_array().map_or(0, Vec::len)));
                if dedans["dossier"].is_null() {
                    fautes.push(format!("le dossier {nom} est introuvable dans l'analyse"));
                }
            }
            if !disques.decrire(&["..".to_string()])["dossier"].is_null() {
                fautes.push("une remontée de dossier a été acceptée".to_string());
            }
        }
    }

    // 2. Les fichiers temporaires de Windows, mesurés comme par le moteur.
    disques.systeme();
    if !attendre(&|| disques.systeme()["en_cours"] == false) {
        fautes.push("la mesure des fichiers de Windows n'a pas fini".to_string());
    }
    for famille in disques.systeme()["familles"].as_array().into_iter().flatten() {
        lignes.push(format!("  Windows, {} : {} Mo ({})", famille["famille"], famille["octets"].as_u64().unwrap_or(0) >> 20, famille["dossier"]));
    }

    // 3. Les fichiers temporaires de l'utilisateur : mesure et liste seulement.
    for famille in menage::mesurer().as_array().into_iter().flatten() {
        lignes.push(format!("  {} : {} Mo, {} fichiers", famille["famille"], famille["octets"].as_u64().unwrap_or(0) >> 20, famille["fichiers"]));
    }
    let liste = menage::lister("temporaires").map(|l| l.as_array().map_or(0, Vec::len)).unwrap_or(0);
    lignes.push(format!("liste des fichiers temporaires : {liste} fichier(s) montrés"));
    if menage::lister("inconnue").is_ok() {
        fautes.push("une famille inconnue a été acceptée".to_string());
    }

    // 4. Les programmes installés et les restes, lus dans la liste de Windows.
    let programmes = installes::decrire();
    let liste = programmes.as_array().cloned().unwrap_or_default();
    let prets = liste.iter().filter(|p| p["desinstallable"] == true).count();
    lignes.push(format!("programmes installés : {}, dont {prets} que Goulot saurait désinstaller", liste.len()));
    for programme in liste.iter().take(5) {
        lignes.push(format!(
            "  {} · {} · {} Mo · {}",
            programme["nom"],
            programme["editeur"],
            programme["octets"].as_u64().unwrap_or(0) >> 20,
            programme["date"]
        ));
    }
    if liste.is_empty() {
        fautes.push("aucun programme lu dans la liste de Windows".to_string());
    }
    let restes = installes::restes();
    lignes.push(format!("dossiers que plus aucun programme ne revendique : {}", restes.as_array().map_or(0, Vec::len)));
    for reste in restes.as_array().into_iter().flatten().take(8) {
        lignes.push(format!("  {} : {} Mo", reste["chemin"], reste["octets"].as_u64().unwrap_or(0) >> 20));
    }

    for faute in &fautes {
        lignes.push(format!("ECHEC : {faute}"));
    }
    lignes.push(format!("résultat : {}", if fautes.is_empty() { "conforme" } else { "non conforme" }));
    let _ = std::fs::write(rapport, lignes.join("\r\n"));
    i32::from(!fautes.is_empty())
}
