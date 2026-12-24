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

use super::disques::Disques;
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
    let mut sonde = Sonde::nouvelle();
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
    /// Goulot est rangé dans « Program Files » : seul cas où la tâche du moteur est permise.
    emplacement_sur: bool,
    /// Au démarrage, ce moteur a retiré des tâches de lancement devenues risquées ou périmées.
    lancement_retire: bool,
    /// Compteurs du dernier calcul des débits, et les lignes obtenues.
    avant: Option<(Cumuls, Instant)>,
    lignes: Vec<Ligne>,
    /// Icônes déjà lues (`None` : ce programme n'en a pas).
    icones: HashMap<String, Option<String>>,
    memoire: Arc<Memoire>,
    /// la fenêtre principale est montrée ; le comptage des débits tourne
    fenetre_visible: bool,
    comptage: bool,
    /// Analyse des disques ; oubliée quand la fenêtre est rangée.
    disques: Disques,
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
                // Le réglage vient d'être refait par l'utilisateur : l'avis n'a plus lieu d'être.
                self.lancement_retire = false;
                resultat?;
            }
            Demande::Icone { nom } => return Ok(self.icone(&nom).map_or(Value::Null, Value::String)),
            Demande::Surveiller { actif } => {
                self.fenetre_visible = actif;
                self.memoire.visible.store(actif, Ordering::Relaxed);
                if actif {
                    // Ouvrir Goulot, c'est ouvrir un outil de contrôle : un programme qui se cache réagit.
                    self.memoire.suivi().fenetre_ouverte();
                } else {
                    self.disques.oublier();
                }
                self.regler_comptage();
            }
            Demande::PremierPlan { actif } => {
                self.reglages.premier_plan = actif;
                enregistrer(&self.chemin, &self.reglages);
            }
            Demande::Epingler { nom, valeur, actif } => {
                let nom = reglages::normaliser_cible(&nom).ok_or("Nom de programme refusé.")?;
                if !self.reglages.epingler(&nom, &valeur, actif) {
                    return Err(if goulot_coeur::memoire::VALEURS.contains(&valeur.as_str()) {
                        "Le bandeau est plein : retirez-en une valeur avant d'en ajouter.".to_string()
                    } else {
                        "Valeur inconnue.".to_string()
                    });
                }
                enregistrer(&self.chemin, &self.reglages);
                self.regler_comptage();
            }
            Demande::Bandeau => return Ok(self.bandeau()),
            Demande::BandeauVisible { actif } => {
                self.reglages.bandeau_visible = actif;
                enregistrer(&self.chemin, &self.reglages);
                self.regler_comptage();
            }
            Demande::BandeauPlace { x, y } => {
                if x.abs() > 100_000 || y.abs() > 100_000 {
                    return Err("Place du bandeau refusée.".to_string());
                }
                self.reglages.bandeau_place = Some((x, y));
                enregistrer(&self.chemin, &self.reglages);
            }
            Demande::Puissance { watts } => {
                if !reglages::puissance_valide(watts) {
                    return Err("Puissance refusée : elle doit être comprise entre 10 et 500 W.".to_string());
                }
                self.reglages.processeur_watts = watts;
                enregistrer(&self.chemin, &self.reglages);
                self.memoire.suivi().regler_puissance(watts);
            }
            Demande::Memoire { courbes } => return Ok(self.memoire.suivi().liste(courbes)),
            Demande::Detail { nom } => return self.detail(&nom),
            Demande::Seuil { nom, mo } => self.seuil(&nom, mo)?,
            Demande::DisqueAnalyser { lecteur } => self.disques.analyser(&lecteur)?,
            Demande::Disque { noms } => return Ok(self.disques.decrire(&noms)),
            Demande::NettoyageSysteme => return Ok(self.disques.systeme()),
            Demande::Alertes => {
                let alertes = self.memoire.suivi().alertes();
                return Ok(alertes.iter().map(|a| json!({ "titre": a.titre, "texte": a.texte })).collect());
            }
        }
        Ok(Value::Null)
    }

    /// Le comptage des débits tourne quand quelqu'un les regarde : la fenêtre
    /// principale, ou le bandeau s'il montre un débit. Sinon il est arrêté.
    fn regler_comptage(&mut self) {
        let bandeau = self.reglages.bandeau_visible
            && self.reglages.bandeau.iter().any(|(_, valeur)| valeur == "recu" || valeur == "envoye");
        let voulu = self.fenetre_visible || bandeau;
        if voulu == self.comptage {
            return;
        }
        self.comptage = voulu;
        if voulu {
            if let Err(message) = self.moteur.surveiller(true) {
                self.erreur = Some(message);
            }
        } else {
            let _ = self.moteur.surveiller(false);
            self.avant = None;
            self.lignes.clear();
        }
    }

    /// Ce que le bandeau montre : chaque valeur choisie, avec son nombre du moment.
    fn bandeau(&mut self) -> Value {
        if self.comptage {
            self.calculer_debits();
        }
        let suivi = self.memoire.suivi();
        let valeurs: Vec<Value> = self
            .reglages
            .bandeau
            .iter()
            .map(|(nom, valeur)| {
                json!({
                    "nom": nom,
                    "valeur": valeur,
                    "nombre": suivi.valeur(nom, valeur),
                    "total": if nom == PC { suivi.total(valeur) } else { None },
                })
            })
            .collect();
        json!({
            "visible": self.reglages.bandeau_visible,
            "place": self.reglages.bandeau_place,
            "en_mbit": self.reglages.en_mbit,
            "valeurs": valeurs,
        })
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
        detail["limite"] = match self.reglages.limites.get(&nom) {
            Some(limite) => json!({ "ko": limite.ko, "en_service": limite.en_service }),
            None => Value::Null,
        };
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

    fn limites(&self) -> BTreeMap<String, (u64, bool)> {
        self.reglages.limites.iter().map(|(nom, l)| (nom.clone(), (l.ko, l.en_service))).collect()
    }

    /// Recalcule le débit de chaque programme, au plus deux fois par seconde, et le
    /// donne au suivi pour son historique et pour le bandeau.
    fn calculer_debits(&mut self) {
        let i = self;
        let maintenant = Instant::now();
        let limites = i.limites();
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
            i.memoire.suivi().debits(i.lignes.iter().map(|l| (l.nom.clone(), l.recu, l.envoye)));
        }
    }

    /// Tout ce que la fenêtre affiche, recalculé à chaque appel (une fois par seconde).
    fn etat(&mut self) -> Value {
        self.calculer_debits();
        let i = self;
        let limites = i.limites();
        let bandeau: Vec<Value> = i.reglages.bandeau.iter().map(|(nom, valeur)| json!([nom, valeur])).collect();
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
            "emplacement_sur": i.emplacement_sur,
            "lancement_retire": i.lancement_retire,
            "premier_plan": i.reglages.premier_plan,
            "bandeau": bandeau,
            "bandeau_visible": i.reglages.bandeau_visible,
            "processeur_watts": i.reglages.processeur_watts,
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
    // Hors de « Program Files », une tâche lancée avec les droits administrateur
    // serait une porte ouverte : elle est retirée, et la page dit pourquoi.
    // De même pour des tâches restées sur l'ancien dossier après un déplacement.
    let emplacement_sur = demarrage::emplacement_sur();
    let lancement_retire = demarrage::retirer_les_taches_risquees(emplacement_sur);
    let chemin = dossier.join("reglages.json");
    let reglages = lire_reglages(&chemin);
    let memoire = Arc::new(Memoire::default());
    memoire.suivi().regler_seuils(&reglages.seuils);
    memoire.suivi().regler_puissance(reglages.processeur_watts);
    let suivie = memoire.clone();
    std::thread::spawn(move || fil_memoire(&suivie));
    let mut interne = Interne {
        moteur: Moteur::nouveau(divert),
        reglages,
        chemin,
        erreur: None,
        lance_avec_windows: demarrage::actif(),
        emplacement_sur,
        lancement_retire,
        avant: None,
        lignes: Vec::new(),
        icones: HashMap::new(),
        memoire,
        fenetre_visible: false,
        comptage: false,
        disques: Disques::default(),
    };
    // Le bandeau peut demander le comptage des débits avant même que la fenêtre s'ouvre.
    interne.regler_comptage();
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
        loop {
            let reponse = match canal.lire(liaison::DEMANDE_MAX) {
                Ok(Some(ligne)) => Demande::lire(&ligne).and_then(|demande| interne.traiter(demande)),
                // Une demande trop longue est refusée, sans arrêter le moteur ni lâcher les limites.
                Err(erreur) if erreur.kind() == std::io::ErrorKind::InvalidInput => Err("Demande trop longue.".to_string()),
                Ok(None) | Err(_) => break,
            };
            if canal.ecrire(&liaison::ecrire_reponse(&reponse)).is_err() {
                break;
            }
        }
    }
    // La fenêtre est partie (quittée ou arrêtée) : paquets relâchés, pilote fermé.
    interne.moteur.fermer();
}
