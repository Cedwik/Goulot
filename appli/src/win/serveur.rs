//! Le processus « moteur » (`goulot.exe --moteur`) : lui seul tourne avec les
//! droits administrateur. Il tient le pilote réseau, les limites et les
//! réglages, et répond aux demandes de la fenêtre, qui tourne sans droits.
//!
//! La fenêtre n'est qu'un affichage : chaque demande est vérifiée ici avant
//! d'être appliquée. Le moteur s'arrête avec la fenêtre et rend alors tout le débit.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use goulot_coeur::base64;
use goulot_coeur::debits::{self, Cumuls, Ligne};
use goulot_coeur::liaison::{self, Demande};
use goulot_coeur::memoire::Suivi;
use goulot_coeur::reglages::{self, Limite, Reglages};
use serde_json::{json, Value};
use windows_sys::Win32::UI::Shell::IsUserAnAdmin;

use super::divert::Divert;
use super::moteur::Moteur;
use super::sonde::Sonde;
use super::tuyau::Serveur;
use super::{boite, demarrage, icones, ports, PC, VERSION};

/// Sans fenêtre au bout de ce délai, le moteur s'arrête : il ne reste jamais seul.
const ATTENTE_FENETRE: Duration = Duration::from_secs(60);
/// Rythme des relevés de mémoire : fenêtre visible, puis fenêtre rangée.
const RELEVE_VISIBLE: Duration = Duration::from_secs(2);
const RELEVE_RANGE: Duration = Duration::from_secs(5);

/// Le suivi de la mémoire, tenu à jour par son propre fil même fenêtre rangée.
#[derive(Default)]
struct Memoire {
    suivi: Mutex<Suivi>,
    visible: AtomicBool,
}

impl Memoire {
    fn suivi(&self) -> MutexGuard<'_, Suivi> {
        self.suivi.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn fil_memoire(memoire: &Memoire) {
    let sonde = Sonde::nouvelle();
    let depart = Instant::now();
    loop {
        // Le relevé se fait sans tenir le verrou : les demandes de la fenêtre n'attendent pas.
        let (mesures, totaux) = sonde.relever();
        memoire.suivi().relever(depart.elapsed().as_secs_f64(), &mesures, totaux);
        std::thread::sleep(if memoire.visible.load(Ordering::Relaxed) { RELEVE_VISIBLE } else { RELEVE_RANGE });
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
    memoire: Arc<Memoire>,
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

impl Interne {
    /// Enregistre les réglages et les met en place dans le moteur.
    fn appliquer(&mut self) {
        enregistrer(&self.chemin, &self.reglages);
        self.erreur = self
            .moteur
            .appliquer(&self.reglages.en_service(), self.reglages.pc_en_service())
            .err();
    }

    fn traiter(&mut self, demande: Demande) -> Result<Value, String> {
        match demande {
            Demande::Etat => return Ok(self.etat()),
            Demande::Limiter { nom, ko } => self.limiter(&nom, ko)?,
            Demande::Activer { nom, actif } => self.activer(&nom, actif)?,
            Demande::Unite { mbit } => {
                self.reglages.en_mbit = mbit;
                enregistrer(&self.chemin, &self.reglages);
            }
            Demande::Demarrage { actif } => {
                let resultat = demarrage::regler(actif);
                self.lance_avec_windows = demarrage::actif();
                resultat?;
            }
            Demande::Icone { nom } => return Ok(self.icone(&nom).map_or(Value::Null, Value::String)),
            Demande::Surveiller { actif: true } => {
                if let Err(message) = self.moteur.surveiller(true) {
                    self.erreur = Some(message);
                }
                self.memoire.visible.store(true, Ordering::Relaxed);
                // Ouvrir Goulot, c'est ouvrir un outil de contrôle : un programme qui se cache réagit.
                self.memoire.suivi().fenetre_ouverte();
            }
            Demande::Surveiller { actif: false } => {
                let _ = self.moteur.surveiller(false);
                self.avant = None;
                self.lignes.clear();
                self.memoire.visible.store(false, Ordering::Relaxed);
            }
            Demande::Memoire { courbes } => return Ok(self.memoire.suivi().liste(courbes)),
            Demande::Detail { nom } => return self.detail(&nom),
            Demande::Seuil { nom, mo } => self.seuil(&nom, mo)?,
            Demande::Alertes => {
                let alertes = self.memoire.suivi().alertes();
                return Ok(alertes.iter().map(|a| json!({ "titre": a.titre, "texte": a.texte })).collect());
            }
        }
        Ok(Value::Null)
    }

    /// Emplacement du fichier d'un programme en route, d'après l'un de ses processus.
    fn emplacement(&self, nom: &str) -> Option<String> {
        let pid = self.memoire.suivi().pid(nom)?;
        // Le numéro a pu être repris par un autre programme depuis le relevé : on vérifie le nom.
        ports::nom_processus(pid).filter(|(trouve, _)| trouve == nom).map(|(_, chemin)| chemin)
    }

    /// Mémoire d'un programme : valeurs du moment, historique, emplacement du fichier.
    fn detail(&self, nom: &str) -> Result<Value, String> {
        let nom = reglages::normaliser(nom).ok_or("Nom de programme refusé.")?;
        let mut detail = self.memoire.suivi().detail(&nom).ok_or("Ce programme n'est plus suivi.")?;
        detail["chemin"] = self.emplacement(&nom).map_or(Value::Null, Value::String);
        Ok(detail)
    }

    /// Pose (`mo`) ou retire (`None`) le seuil d'alerte de mémoire d'un programme.
    fn seuil(&mut self, nom: &str, mo: Option<u64>) -> Result<(), String> {
        let nom = reglages::normaliser(nom).ok_or("Nom de programme refusé.")?;
        if !self.reglages.poser_seuil(&nom, mo) {
            return Err(if mo.is_some_and(reglages::seuil_valide) {
                "Trop de seuils : retirez-en un avant d'en ajouter.".to_string()
            } else {
                "Seuil refusé : il doit être compris entre 100 Mo et 1 000 Go.".to_string()
            });
        }
        enregistrer(&self.chemin, &self.reglages);
        self.memoire.suivi().regler_seuils(&self.reglages.seuils);
        Ok(())
    }

    /// Tout ce que la fenêtre affiche, recalculé à chaque appel (une fois par seconde).
    fn etat(&mut self) -> Value {
        let i = self;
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

    /// Pose (`ko`) ou retire (`None`) la limite d'un programme, ou du PC entier.
    fn limiter(&mut self, nom: &str, ko: Option<u64>) -> Result<(), String> {
        let refus = || "Débit refusé : il doit être compris entre 10 Ko/s et 1 000 Mo/s.".to_string();
        if nom == PC {
            self.reglages.tout_le_pc = match ko {
                Some(ko) if reglages::debit_valide(ko) => Some(Limite { ko, en_service: true }),
                Some(_) => return Err(refus()),
                None => None,
            };
        } else {
            let nom = reglages::normaliser(nom).ok_or("Nom de programme refusé.")?;
            if !self.reglages.poser(&nom, ko) {
                return Err(if ko.is_some_and(reglages::debit_valide) {
                    "Trop de limites : retirez-en une avant d'en ajouter.".to_string()
                } else {
                    refus()
                });
            }
        }
        self.appliquer();
        Ok(())
    }

    /// Met une limite en service ou en pause, sans la perdre.
    fn activer(&mut self, nom: &str, actif: bool) -> Result<(), String> {
        let limite = if nom == PC {
            self.reglages.tout_le_pc.as_mut()
        } else {
            let nom = reglages::normaliser(nom).ok_or("Nom de programme refusé.")?;
            self.reglages.limites.get_mut(&nom)
        };
        limite.ok_or("Aucune limite à mettre en service.")?.en_service = actif;
        self.appliquer();
        Ok(())
    }

    /// Icône d'un programme connecté : 32 × 32 points en base64, ou rien.
    fn icone(&mut self, nom: &str) -> Option<String> {
        let nom = reglages::normaliser(nom)?;
        if let Some(connue) = self.icones.get(&nom) {
            return connue.clone();
        }
        // Le chemin vient du moteur (programmes réellement en route), jamais de la fenêtre.
        let chemin = self.moteur.chemin(&nom).or_else(|| self.emplacement(&nom))?;
        let image = icones::extraire(&chemin).map(|points| base64::coder(&points));
        if self.icones.len() < 500 {
            self.icones.insert(nom, image.clone());
        }
        image
    }
}

pub fn principal(dossier: &Path) {
    if unsafe { IsUserAnAdmin() } == 0 {
        boite("Le moteur de Goulot a besoin des droits administrateur : lancez simplement goulot.exe, il s'en charge.");
        return;
    }
    // Un seul moteur à la fois : s'il y en a déjà un, celui-ci se retire sans bruit.
    let Ok(serveur) = Serveur::creer() else { return };
    let divert = match Divert::charger(dossier) {
        Ok(d) => d,
        Err(message) => {
            boite(&message);
            return;
        }
    };
    // Tâche de lancement posée par une version d'avant la 1.1 : elle ouvrait la
    // fenêtre en administrateur. Elle est refaite sous sa nouvelle forme.
    if demarrage::ancienne() {
        let _ = demarrage::regler(true);
    }
    let chemin = dossier.join("reglages.json");
    let reglages = lire_reglages(&chemin);
    let memoire = Arc::new(Memoire::default());
    memoire.suivi().regler_seuils(&reglages.seuils);
    let suivie = memoire.clone();
    std::thread::spawn(move || fil_memoire(&suivie));
    let mut interne = Interne {
        moteur: Moteur::nouveau(divert),
        reglages,
        chemin,
        erreur: None,
        lance_avec_windows: demarrage::actif(),
        avant: None,
        lignes: Vec::new(),
        icones: HashMap::new(),
        memoire,
    };
    interne.erreur = interne
        .moteur
        .appliquer(&interne.reglages.en_service(), interne.reglages.pc_en_service())
        .err();

    let jointe = Arc::new(AtomicBool::new(false));
    let temoin = jointe.clone();
    std::thread::spawn(move || {
        std::thread::sleep(ATTENTE_FENETRE);
        if !temoin.load(Ordering::SeqCst) {
            // Windows ferme alors le pilote : plus rien n'est retenu.
            std::process::exit(0);
        }
    });
    if let Ok(mut canal) = serveur.attendre() {
        jointe.store(true, Ordering::SeqCst);
        while let Ok(Some(ligne)) = canal.lire(liaison::DEMANDE_MAX) {
            let reponse = Demande::lire(&ligne).and_then(|demande| interne.traiter(demande));
            if canal.ecrire(&liaison::ecrire_reponse(&reponse)).is_err() {
                break;
            }
        }
    }
    // La fenêtre est partie (quittée ou arrêtée) : paquets relâchés, pilote fermé.
    interne.moteur.fermer();
}
