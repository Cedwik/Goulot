//! Partie Windows de Goulot : démarrage, fenêtre (Tauri), icône près de
//! l'horloge, et les demandes que l'interface adresse au moteur.
//!
//! L'interface n'est qu'un affichage : chaque demande est vérifiée ici avant
//! d'être appliquée.

mod demarrage;
mod divert;
mod icones;
mod moteur;
mod ports;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use goulot_coeur::debits::{self, Cumuls, Ligne};
use goulot_coeur::reglages::{self, Limite, Reglages};
use goulot_coeur::base64;
use serde_json::{json, Value};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};

use divert::Divert;
use moteur::Moteur;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const FENETRE: &str = "principale";
/// Seconde tentative, quand le navigateur intégré refuse le dossier de données de Goulot.
const FENETRE_DE_SECOURS: &str = "secours";
/// Nom réservé, dans les demandes de l'interface, à la limite du PC entier.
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

struct Interne {
    moteur: Moteur,
    reglages: Reglages,
    chemin: PathBuf,
    /// Dernière erreur du pilote, affichée en haut de la fenêtre.
    erreur: Option<String>,
    lance_avec_windows: bool,
    /// Compteurs du dernier calcul des débits, et les lignes obtenues.
    avant: Option<(Cumuls, Instant)>,
    lignes: Vec<Ligne>,
    /// Icônes déjà lues (`None` : ce programme n'en a pas).
    icones: HashMap<String, Option<String>>,
}

struct Partage(Mutex<Interne>);

impl Partage {
    fn verrou(&self) -> MutexGuard<'_, Interne> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Interne {
    /// Enregistre les réglages et les met en place dans le moteur.
    fn appliquer(&mut self) {
        enregistrer(&self.chemin, &self.reglages);
        self.erreur = self
            .moteur
            .appliquer(&self.reglages.en_service(), self.reglages.pc_en_service())
            .err();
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

// ---------- les demandes de l'interface ----------

/// Tout ce que la fenêtre affiche, recalculé à chaque appel (une fois par seconde).
#[tauri::command(async)]
fn etat(partage: State<'_, Partage>) -> Value {
    let mut garde = partage.verrou();
    let i = &mut *garde;
    let maintenant = Instant::now();
    let limites: BTreeMap<String, (u64, bool)> =
        i.reglages.limites.iter().map(|(nom, l)| (nom.clone(), (l.ko, l.en_service))).collect();
    let ecoule = i.avant.as_ref().map(|(_, instant)| maintenant.duration_since(*instant));
    // Deux appels rapprochés (après un clic) : les débits du dernier calcul restent valables.
    if ecoule.is_none_or(|duree| duree >= Duration::from_millis(500)) {
        let cumuls = i.moteur.cumuls();
        let connectees = i.moteur.applications();
        let mesures: HashMap<String, u64> = limites
            .iter()
            .filter(|(_, (_, en_service))| *en_service)
            .map(|(nom, _)| (nom.clone(), i.moteur.mesure(nom)))
            .collect();
        i.lignes = match &i.avant {
            Some((anciens, instant)) => debits::lignes(
                anciens,
                &cumuls,
                maintenant.duration_since(*instant).as_secs_f64(),
                &connectees,
                &limites,
                &mesures,
            ),
            None => debits::lignes(&cumuls, &cumuls, 1.0, &connectees, &limites, &mesures),
        };
        i.avant = Some((cumuls, maintenant));
    }
    let lignes: Vec<Value> = i
        .lignes
        .iter()
        .map(|l| {
            // La limite affichée est toujours celle du moment, même entre deux calculs.
            let limite = limites.get(&l.nom);
            json!({
                "nom": l.nom,
                "recu": l.recu,
                "envoye": l.envoye,
                "ko": limite.map(|(ko, _)| *ko),
                "en_service": limite.is_some_and(|(_, en_service)| *en_service),
            })
        })
        .collect();
    json!({
        "version": VERSION,
        "construction": option_env!("GOULOT_CONSTRUCTION").unwrap_or(""),
        "date": option_env!("GOULOT_DATE").unwrap_or(""),
        "erreur": i.erreur,
        "en_mbit": i.reglages.en_mbit,
        "demarrage": i.lance_avec_windows,
        "pc": i.reglages.tout_le_pc.map(|l| json!({ "ko": l.ko, "en_service": l.en_service })),
        "lignes": lignes,
    })
}

/// Pose (`ko`) ou retire (`null`) la limite d'un programme, ou du PC entier.
#[tauri::command(async)]
fn limiter(partage: State<'_, Partage>, nom: String, ko: Option<u64>) -> Result<(), String> {
    let refus = || "Débit refusé : il doit être compris entre 10 Ko/s et 1 000 Mo/s.".to_string();
    let mut i = partage.verrou();
    if nom == PC {
        i.reglages.tout_le_pc = match ko {
            Some(ko) if reglages::debit_valide(ko) => Some(Limite { ko, en_service: true }),
            Some(_) => return Err(refus()),
            None => None,
        };
    } else {
        let nom = reglages::normaliser(&nom).ok_or("Nom de programme refusé.")?;
        if !i.reglages.poser(&nom, ko) {
            return Err(if ko.is_some_and(reglages::debit_valide) {
                "Trop de limites : retirez-en une avant d'en ajouter.".to_string()
            } else {
                refus()
            });
        }
    }
    i.appliquer();
    Ok(())
}

/// Met une limite en service ou en pause, sans la perdre.
#[tauri::command(async)]
fn activer(partage: State<'_, Partage>, nom: String, actif: bool) -> Result<(), String> {
    let mut i = partage.verrou();
    let limite = if nom == PC {
        i.reglages.tout_le_pc.as_mut()
    } else {
        let nom = reglages::normaliser(&nom).ok_or("Nom de programme refusé.")?;
        i.reglages.limites.get_mut(&nom)
    };
    limite.ok_or("Aucune limite à mettre en service.")?.en_service = actif;
    i.appliquer();
    Ok(())
}

/// Choisit l'unité d'affichage : Mbit/s (`true`) ou Mo/s.
#[tauri::command(async)]
fn unite(partage: State<'_, Partage>, mbit: bool) {
    let mut i = partage.verrou();
    i.reglages.en_mbit = mbit;
    enregistrer(&i.chemin, &i.reglages);
}

/// Active ou retire le lancement de Goulot à l'ouverture de session.
#[tauri::command(rename = "demarrage", async)]
fn lancement(partage: State<'_, Partage>, actif: bool) -> Result<(), String> {
    let resultat = demarrage::regler(actif);
    partage.verrou().lance_avec_windows = demarrage::actif();
    resultat
}

/// Icône d'un programme connecté : 32 × 32 points en base64, ou rien.
#[tauri::command(async)]
fn icone(partage: State<'_, Partage>, nom: String) -> Option<String> {
    let nom = reglages::normaliser(&nom)?;
    let chemin = {
        let i = partage.verrou();
        if let Some(connue) = i.icones.get(&nom) {
            return connue.clone();
        }
        // Le chemin vient du moteur (programmes réellement en route), jamais de l'interface.
        i.moteur.chemin(&nom)?
    };
    let image = icones::extraire(&chemin).map(|points| base64::coder(&points));
    let mut i = partage.verrou();
    if i.icones.len() < 500 {
        i.icones.insert(nom, image.clone());
    }
    image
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
    {
        let partage = app.state::<Partage>();
        let mut i = partage.verrou();
        if let Err(message) = i.moteur.surveiller(true) {
            i.erreur = Some(message);
        }
    }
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
    let partage = app.state::<Partage>();
    let mut i = partage.verrou();
    let _ = i.moteur.surveiller(false);
    i.avant = None;
    i.lignes.clear();
}

/// Peut-on vraiment créer des fichiers dans ce dossier ? (Un antivirus ou un
/// réglage de Windows peut l'interdire, même à un administrateur.)
fn dossier_utilisable(dossier: &Path) -> bool {
    if std::fs::create_dir_all(dossier).is_err() {
        return false;
    }
    let essai = dossier.join("essai.tmp");
    let reussi = std::fs::write(&essai, b"essai").is_ok();
    let _ = std::fs::remove_file(&essai);
    reussi
}

fn fenetre_de(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(FENETRE).or_else(|| app.get_webview_window(FENETRE_DE_SECOURS))
}

fn creer_fenetre(app: &tauri::App, etiquette: &str, donnees: Option<PathBuf>) -> tauri::Result<WebviewWindow> {
    let mut fenetre = WebviewWindowBuilder::new(app, etiquette, WebviewUrl::App("index.html".into()))
        .title("Goulot")
        .inner_size(1152.0, 724.0)
        .min_inner_size(900.0, 560.0)
        .center()
        .decorations(false)
        .shadow(true)
        .visible(false);
    if let Some(donnees) = donnees {
        fenetre = fenetre.data_directory(donnees);
    }
    fenetre.build()
}

fn installer(app: &mut tauri::App, dossier: &Path, reduit: bool) -> tauri::Result<()> {
    // Les fichiers du navigateur intégré vont de préférence dans le dossier de
    // Goulot, que seul un administrateur peut modifier. Si le navigateur le
    // refuse (dossier protégé par un antivirus, par exemple), on se rabat sur
    // l'emplacement habituel, dans le profil de l'utilisateur.
    let donnees = dossier.join("donnees");
    let marque = dossier.join("fenetre-dans-le-profil.txt");
    let fenetre = if !marque.exists() && dossier_utilisable(&donnees) {
        creer_fenetre(app, FENETRE, Some(donnees)).or_else(|_| {
            // On s'en souvient : le navigateur affiche son propre message d'erreur
            // avant d'échouer, inutile de le revoir à chaque lancement.
            let _ = std::fs::write(
                &marque,
                "Le composant WebView2 de Windows a refusé le dossier « donnees » de Goulot.\r\n\
                 Les fichiers de la fenêtre sont donc rangés dans votre profil (%LOCALAPPDATA%\\be.albatapp.goulot).\r\n\
                 Supprimez ce fichier pour que Goulot réessaie le dossier « donnees ».\r\n",
            );
            creer_fenetre(app, FENETRE_DE_SECOURS, None)
        })
    } else {
        creer_fenetre(app, FENETRE, None)
    };
    if let Err(erreur) = &fenetre {
        boite(&format!(
            "Goulot n'a pas pu ouvrir sa fenêtre : le composant « Microsoft Edge WebView2 » de Windows \
             a refusé de démarrer.\n\nÀ essayer : placer le dossier Goulot dans C:\\Program Files, \
             ou autoriser goulot.exe dans l'antivirus.\n\nDétail : {erreur}"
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
            "quitter" => {
                // Rend tout le débit avant de partir : paquets relâchés, pilote fermé.
                app.state::<Partage>().verrou().moteur.fermer();
                app.exit(0);
            }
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

pub fn principal() {
    // Goulot tourne en administrateur : on ne laisse pas l'environnement hérité
    // changer le navigateur intégré (autre exécutable, options, dossier de données).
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
    // Une panne imprévue laisse une trace lisible à côté de goulot.exe, au lieu de disparaître sans un mot.
    let journal = dossier.join("goulot-erreur.txt");
    std::panic::set_hook(Box::new(move |panne| {
        let _ = std::fs::write(&journal, format!("Goulot {VERSION} s'est arrêté sur une erreur :\r\n{panne}\r\n"));
    }));
    let arguments: Vec<String> = std::env::args().collect();
    match arguments.get(1).map(String::as_str) {
        Some("--essai") => std::process::exit(essai(&dossier, &arguments[2..])),
        Some("--essai-demarrage") => std::process::exit(essai_demarrage(&arguments[2..])),
        _ => {}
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
    let chemin = dossier.join("reglages.json");
    let mut interne = Interne {
        moteur: Moteur::nouveau(divert),
        reglages: lire_reglages(&chemin),
        chemin,
        erreur: None,
        lance_avec_windows: demarrage::actif(),
        avant: None,
        lignes: Vec::new(),
        icones: HashMap::new(),
    };
    interne.erreur = interne
        .moteur
        .appliquer(&interne.reglages.en_service(), interne.reglages.pc_en_service())
        .err();

    let reduit = arguments.iter().any(|a| a == "--reduit");
    let resultat = tauri::Builder::default()
        .manage(Partage(Mutex::new(interne)))
        .invoke_handler(tauri::generate_handler![etat, limiter, activer, unite, lancement, icone, fenetre])
        .setup(move |app| {
            installer(app, &dossier, reduit)?;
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
