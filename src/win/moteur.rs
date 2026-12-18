//! Le moteur : il retient les paquets entrants des programmes limités et les
//! relâche au rythme choisi. Les autres paquets repartent aussitôt.
//!
//! Trois fils tournent pendant qu'au moins une limite existe :
//! - « réception » lit chaque paquet et le range dans le seau de son programme ;
//! - « cadence » relâche les paquets des seaux (lui seul, pour garder l'ordre) ;
//! - « relevé » met à jour la correspondance port → programme.
//!
//! Sans aucune limite, le pilote est fermé : Goulot ne touche plus au réseau.
//!
//! Quand la fenêtre « Débits en direct » est ouverte, un fil « écoute » reçoit
//! en plus une copie de chaque paquet, dans les deux sens, pour compter les
//! octets de chaque programme. Il ne retient rien et s'arrête avec la fenêtre.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use goulot::debits::Cumuls;
use goulot::paquet::{destination, extremites, Proto};
use goulot::seau::{Seau, ILLIMITE};
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};

use super::divert::{Adresse, Divert, Poignee, PAQUET_MAX};
use super::ports;

struct Paquet {
    donnees: Vec<u8>,
    adresse: Adresse,
}

#[derive(Default)]
struct Etat {
    /// programme → octets par seconde
    limites: HashMap<String, u64>,
    seaux: HashMap<String, Seau<Paquet>>,
    /// ports des programmes limités
    cibles: HashMap<(Proto, u16), String>,
    /// tous les ports connus au dernier relevé
    connus: HashSet<(Proto, u16)>,
    /// programmes qui ont une connexion ouverte
    applis: BTreeSet<String>,
    /// propriétaire de chaque port connu
    proprietaires: HashMap<(Proto, u16), String>,
    /// octets reçus et envoyés par programme depuis le début de l'écoute
    cumuls: Cumuls,
}

#[derive(Default)]
struct Partage {
    etat: Mutex<Etat>,
    reveil: Condvar,
    noms: Mutex<HashMap<u32, Option<String>>>,
    releve_demande: AtomicBool,
}

struct Session {
    poignee: Poignee,
    fin_reception: Arc<AtomicBool>,
    fin: Arc<AtomicBool>,
    reception: JoinHandle<()>,
    autres: Vec<JoinHandle<()>>,
}

struct Ecoute {
    poignee: Poignee,
    fin: Arc<AtomicBool>,
    fils: Vec<JoinHandle<()>>,
}

pub struct Moteur {
    divert: Arc<Divert>,
    partage: Arc<Partage>,
    session: Option<Session>,
    ecoute: Option<Ecoute>,
}

/// Un fil qui s'est arrêté sur une erreur ne doit pas bloquer les autres.
fn verrou<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Moteur {
    pub fn nouveau(divert: Divert) -> Moteur {
        Moteur { divert: Arc::new(divert), partage: Arc::default(), session: None, ecoute: None }
    }

    /// Met en place les limites (programme → Ko/s). Démarre ou arrête le pilote au besoin.
    pub fn appliquer(&mut self, limites: &BTreeMap<String, u64>) -> Result<(), String> {
        {
            let mut e = verrou(&self.partage.etat);
            let e = &mut *e;
            e.limites = limites.iter().map(|(nom, ko)| (nom.clone(), ko * 1000)).collect();
            for (nom, seau) in e.seaux.iter_mut() {
                // Un programme libéré garde son seau le temps qu'il se vide.
                seau.regler(e.limites.get(nom).copied().unwrap_or(ILLIMITE));
            }
        }
        if limites.is_empty() {
            self.arreter();
            return Ok(());
        }
        relever(&self.partage);
        if self.session.is_none() {
            self.demarrer()?;
        }
        self.partage.reveil.notify_all();
        Ok(())
    }

    /// Programmes qui ont une connexion réseau en ce moment (relevé immédiat).
    pub fn applications(&self) -> Vec<String> {
        relever(&self.partage);
        verrou(&self.partage.etat).applis.iter().cloned().collect()
    }

    /// Débit constaté pour un programme limité, en octets par seconde.
    pub fn mesure(&self, nom: &str) -> u64 {
        verrou(&self.partage.etat)
            .seaux
            .get(nom)
            .map_or(0, |s| s.debit_mesure(Instant::now()))
    }

    /// Octets passés et jetés pour un programme limité.
    pub fn bilan(&self, nom: &str) -> (u64, u64) {
        verrou(&self.partage.etat).seaux.get(nom).map_or((0, 0), |s| s.bilan())
    }

    /// Met en route ou arrête le comptage des débits de tous les programmes.
    pub fn surveiller(&mut self, actif: bool) -> Result<(), String> {
        if !actif {
            if let Some(e) = self.ecoute.take() {
                e.fin.store(true, Ordering::SeqCst);
                self.divert.couper_reception(e.poignee);
                for fil in e.fils {
                    let _ = fil.join();
                }
                self.divert.fermer(e.poignee);
            }
            return Ok(());
        }
        if self.ecoute.is_some() {
            return Ok(());
        }
        let poignee = self.divert.ouvrir_ecoute()?;
        verrou(&self.partage.etat).cumuls.clear();
        relever(&self.partage);
        let fin = Arc::new(AtomicBool::new(false));
        let (d, p, f) = (self.divert.clone(), self.partage.clone(), fin.clone());
        let ecoute = std::thread::spawn(move || fil_ecoute(&d, poignee, &p, &f));
        let (p, f) = (self.partage.clone(), fin.clone());
        let releve = std::thread::spawn(move || fil_releve(&p, &f));
        self.ecoute = Some(Ecoute { poignee, fin, fils: vec![ecoute, releve] });
        Ok(())
    }

    /// Compteurs du moment (octets reçus et envoyés par programme).
    pub fn cumuls(&self) -> Cumuls {
        verrou(&self.partage.etat).cumuls.clone()
    }

    /// Arrête tout : bridage et comptage.
    pub fn fermer(&mut self) {
        let _ = self.surveiller(false);
        self.arreter();
    }

    fn demarrer(&mut self) -> Result<(), String> {
        let poignee = self.divert.ouvrir()?;
        // Réveils précis à la milliseconde, pour un débit régulier.
        unsafe { timeBeginPeriod(1) };
        let fin_reception = Arc::new(AtomicBool::new(false));
        let fin = Arc::new(AtomicBool::new(false));

        let (d, p, f) = (self.divert.clone(), self.partage.clone(), fin_reception.clone());
        let reception = std::thread::spawn(move || fil_reception(&d, poignee, &p, &f));
        let (d, p, f) = (self.divert.clone(), self.partage.clone(), fin.clone());
        let cadence = std::thread::spawn(move || fil_cadence(&d, poignee, &p, &f));
        let (p, f) = (self.partage.clone(), fin.clone());
        let releve = std::thread::spawn(move || fil_releve(&p, &f));

        self.session =
            Some(Session { poignee, fin_reception, fin, reception, autres: vec![cadence, releve] });
        Ok(())
    }

    /// Ferme le pilote sans perdre de paquet : ceux qui attendent sont relâchés.
    pub fn arreter(&mut self) {
        let Some(s) = self.session.take() else { return };
        s.fin_reception.store(true, Ordering::SeqCst);
        self.divert.couper_reception(s.poignee);
        let _ = s.reception.join();
        s.fin.store(true, Ordering::SeqCst);
        self.partage.reveil.notify_all();
        for fil in s.autres {
            let _ = fil.join();
        }
        self.divert.fermer(s.poignee);
        unsafe { timeEndPeriod(1) };
        let mut e = verrou(&self.partage.etat);
        e.seaux.clear();
        e.cibles.clear();
        e.connus.clear();
    }
}

impl Drop for Moteur {
    fn drop(&mut self) {
        self.fermer();
    }
}

/// Relit les tables de Windows et refait la correspondance port → programme.
fn relever(partage: &Partage) {
    let lignes = ports::relever();
    let vivants: HashSet<u32> = lignes.iter().map(|l| l.2).collect();
    let mut noms = verrou(&partage.noms);
    noms.retain(|pid, _| vivants.contains(pid));
    for pid in &vivants {
        noms.entry(*pid).or_insert_with(|| ports::nom_processus(*pid));
    }
    let mut e = verrou(&partage.etat);
    let e = &mut *e;
    e.cibles.clear();
    e.connus.clear();
    e.applis.clear();
    e.proprietaires.clear();
    for (proto, port, pid) in lignes {
        e.connus.insert((proto, port));
        if let Some(Some(nom)) = noms.get(&pid) {
            e.proprietaires.insert((proto, port), nom.clone());
            if e.limites.contains_key(nom) {
                e.cibles.insert((proto, port), nom.clone());
            }
            e.applis.insert(nom.clone());
        }
    }
}

fn fil_reception(divert: &Divert, poignee: Poignee, partage: &Partage, fin: &AtomicBool) {
    let mut tampon = vec![0u8; PAQUET_MAX];
    let mut echecs = 0u32;
    let mut dernier_releve = Instant::now();
    loop {
        let mut adresse = Adresse::vide();
        let Some(n) = divert.recevoir(poignee, &mut tampon, &mut adresse) else {
            // À l'arrêt, l'échec signifie « plus rien à lire ».
            if fin.load(Ordering::SeqCst) {
                break;
            }
            echecs += 1;
            if echecs > 1000 {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
            continue;
        };
        echecs = 0;
        let paquet = &tampon[..n];
        let mut sort = retenir(partage, paquet, &adresse);
        if matches!(sort, Sort::Inconnu) {
            // Le premier paquet d'une connexion neuve arrive avant le relevé
            // périodique : on relève tout de suite (au plus 50 fois par seconde),
            // sinon le début du téléchargement échapperait à la limite.
            if dernier_releve.elapsed() >= Duration::from_millis(20) {
                relever(partage);
                dernier_releve = Instant::now();
                sort = retenir(partage, paquet, &adresse);
            } else {
                partage.releve_demande.store(true, Ordering::Relaxed);
            }
        }
        if !matches!(sort, Sort::Retenu) {
            divert.envoyer(poignee, paquet, &adresse);
        }
    }
}

enum Sort {
    /// Rangé dans un seau (ou jeté par lui).
    Retenu,
    /// Programme non limité.
    Libre,
    /// Port absent du dernier relevé : sans doute une connexion toute neuve.
    Inconnu,
}

/// Range le paquet dans le seau de son programme, s'il est limité.
fn retenir(partage: &Partage, paquet: &[u8], adresse: &Adresse) -> Sort {
    let Some(cle) = destination(paquet) else { return Sort::Libre };
    let mut e = verrou(&partage.etat);
    let e = &mut *e;
    let Some(nom) = e.cibles.get(&cle) else {
        return if e.connus.contains(&cle) { Sort::Libre } else { Sort::Inconnu };
    };
    let Some(debit) = e.limites.get(nom).copied() else { return Sort::Libre };
    if !e.seaux.contains_key(nom) {
        e.seaux.insert(nom.clone(), Seau::nouveau(debit, Instant::now()));
    }
    let Some(seau) = e.seaux.get_mut(nom) else { return Sort::Libre };
    let etait_vide = seau.est_vide();
    // Un paquet refusé par le seau (file pleine) est abandonné : c'est voulu.
    seau.pousser(paquet.len(), Paquet { donnees: paquet.to_vec(), adresse: *adresse });
    if etait_vide {
        partage.reveil.notify_all();
    }
    Sort::Retenu
}

/// Compte les octets de chaque programme à partir des copies de paquets.
fn fil_ecoute(divert: &Divert, poignee: Poignee, partage: &Partage, fin: &AtomicBool) {
    let mut tampon = vec![0u8; PAQUET_MAX];
    let mut echecs = 0u32;
    loop {
        let mut adresse = Adresse::vide();
        let Some(n) = divert.recevoir(poignee, &mut tampon, &mut adresse) else {
            if fin.load(Ordering::SeqCst) {
                break;
            }
            echecs += 1;
            if echecs > 1000 {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
            continue;
        };
        echecs = 0;
        let Some((proto, depart, arrivee)) = extremites(&tampon[..n]) else { continue };
        // Le port local est celui de départ pour un envoi, d'arrivée pour une réception.
        let sortant = adresse.sortant();
        let cle = (proto, if sortant { depart } else { arrivee });
        let mut e = verrou(&partage.etat);
        let e = &mut *e;
        let Some(nom) = e.proprietaires.get(&cle) else {
            if !e.connus.contains(&cle) {
                partage.releve_demande.store(true, Ordering::Relaxed);
            }
            continue;
        };
        if !e.cumuls.contains_key(nom) {
            e.cumuls.insert(nom.clone(), (0, 0));
        }
        if let Some((recus, envoyes)) = e.cumuls.get_mut(nom) {
            if sortant {
                *envoyes += n as u64;
            } else {
                *recus += n as u64;
            }
        }
    }
}

fn fil_cadence(divert: &Divert, poignee: Poignee, partage: &Partage, fin: &AtomicBool) {
    let mut sortie: Vec<Paquet> = Vec::new();
    let mut e = verrou(&partage.etat);
    loop {
        let arret = fin.load(Ordering::SeqCst);
        let maintenant = Instant::now();
        let mut en_attente = false;
        for seau in e.seaux.values_mut() {
            if arret {
                seau.vider(&mut sortie);
            } else {
                seau.tirer(maintenant, &mut sortie);
                en_attente |= !seau.est_vide();
            }
        }
        if !sortie.is_empty() {
            drop(e);
            for p in sortie.drain(..) {
                divert.envoyer(poignee, &p.donnees, &p.adresse);
            }
            e = verrou(&partage.etat);
            if !arret {
                // Des paquets ont pu arriver pendant l'envoi : on refait un tour
                // avant de s'endormir, pour ne manquer aucun réveil.
                continue;
            }
        }
        if arret {
            break;
        }
        let pause = Duration::from_millis(if en_attente { 2 } else { 200 });
        e = partage
            .reveil
            .wait_timeout(e, pause)
            .unwrap_or_else(|p| p.into_inner())
            .0;
    }
}

fn fil_releve(partage: &Partage, fin: &AtomicBool) {
    let mut depuis = 0u32;
    while !fin.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(20));
        depuis += 1;
        // Au moins une fois par seconde, et sans attendre si un port inconnu est apparu.
        if partage.releve_demande.swap(false, Ordering::Relaxed) || depuis >= 50 {
            relever(partage);
            depuis = 0;
        }
    }
}
