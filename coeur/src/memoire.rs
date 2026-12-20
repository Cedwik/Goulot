//! Suivi de la mémoire de chaque programme : RAM, mémoire de la carte
//! graphique (VRAM), historique, seuils d'alerte, et repérage des programmes
//! dont l'activité s'effondre au moment précis où l'on ouvre un outil de
//! contrôle.
//!
//! Tout est calculé à partir des relevés que la partie Windows fournit ; rien
//! ici ne dépend de Windows. Les programmes sont regroupés par nom de fichier,
//! comme pour les débits : « chrome.exe » désigne tout Chrome.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde_json::{json, Value};

/// Un point par minute sur une heure, par quart d'heure sur un jour, par deux heures sur une semaine.
const POINTS_HEURE: usize = 60;
const POINTS_JOUR: usize = 96;
const POINTS_SEMAINE: usize = 84;
const MINUTES_PAR_POINT_JOUR: usize = 15;
const POINTS_JOUR_PAR_POINT_SEMAINE: usize = 8;

const MO: u64 = 1 << 20;
const PROGRAMMES_MAX: usize = 600;
const LIGNES_MAX: usize = 250;
const ALERTES_MAX: usize = 20;

/// Outils de contrôle connus : leur ouverture est le moment que guette un programme qui se cache.
const OUTILS: [&str; 8] = [
    "taskmgr.exe",
    "procexp.exe",
    "procexp64.exe",
    "processhacker.exe",
    "systeminformer.exe",
    "perfmon.exe",
    "resmon.exe",
    "procmon.exe",
];
/// Jamais soupçonnés : Goulot lui-même et sa fenêtre.
const HORS_SOUPCON: [&str; 2] = ["goulot.exe", "msedgewebview2.exe"];
/// Activité qui compte : au moins 3 % du processeur entier, ou 500 Mo de VRAM.
const PROCESSEUR_ACTIF: f64 = 3.0;
const VRAM_ACTIVE: u64 = 500 * MO;
/// Nombre de relevés, après l'ouverture d'un outil, pendant lesquels une chute est retenue.
const RELEVES_GUETTES: u8 = 2;
/// Nombre de coïncidences à partir duquel un programme est signalé.
pub const COINCIDENCES_SUSPECTES: u32 = 2;

/// Ce que Windows dit d'un processus à un instant donné.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesure {
    pub pid: u32,
    pub parent: u32,
    /// nom du fichier en minuscules (« steam.exe »)
    pub nom: String,
    /// octets de RAM propres au processus
    pub ram: u64,
    /// octets de mémoire dédiée de la carte graphique
    pub vram: u64,
    /// temps de processeur consommé depuis le lancement, en centaines de nanosecondes
    pub processeur: u64,
    /// heure de lancement, en millisecondes depuis 1970
    pub debut: u64,
}

/// Ce que Windows dit du PC entier.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Totaux {
    pub ram_utilisee: u64,
    pub ram_totale: u64,
    pub vram_totale: Option<u64>,
    /// nombre de processeurs logiques
    pub coeurs: u32,
}

/// Une alerte à montrer une fois à l'utilisateur.
#[derive(Debug, Clone, PartialEq)]
pub struct Alerte {
    pub titre: String,
    pub texte: String,
}

/// Les derniers points d'une série, en Mo : (RAM, VRAM).
#[derive(Default)]
struct Anneau {
    points: VecDeque<(u32, u32)>,
}

impl Anneau {
    fn pousser(&mut self, point: (u32, u32), capacite: usize) {
        if self.points.len() >= capacite {
            self.points.pop_front();
        }
        self.points.push_back(point);
    }

    /// Moyenne des `n` derniers points.
    fn moyenne(&self, n: usize) -> (u32, u32) {
        let pris: Vec<&(u32, u32)> = self.points.iter().rev().take(n).collect();
        if pris.is_empty() {
            return (0, 0);
        }
        let somme = pris.iter().fold((0u64, 0u64), |s, p| (s.0 + p.0 as u64, s.1 + p.1 as u64));
        ((somme.0 / pris.len() as u64) as u32, (somme.1 / pris.len() as u64) as u32)
    }

    fn vide(&self) -> bool {
        self.points.iter().all(|p| *p == (0, 0))
    }

    fn paires(&self) -> Value {
        self.points.iter().map(|(ram, vram)| json!([ram, vram])).collect()
    }
}

/// Trois durées d'historique, la plus fine alimentant les deux autres.
#[derive(Default)]
struct Historique {
    heure: Anneau,
    jour: Anneau,
    semaine: Anneau,
    /// relevés de la minute en cours : sommes en octets, et leur nombre
    somme: (u64, u64),
    releves: u32,
}

impl Historique {
    fn compter(&mut self, ram: u64, vram: u64) {
        self.somme.0 += ram;
        self.somme.1 += vram;
        self.releves += 1;
    }

    /// Ferme la minute `numero` (comptée depuis le début du suivi).
    fn fermer_minute(&mut self, numero: u64) {
        let n = self.releves.max(1) as u64;
        let point = ((self.somme.0 / n / MO) as u32, (self.somme.1 / n / MO) as u32);
        self.somme = (0, 0);
        self.releves = 0;
        self.heure.pousser(point, POINTS_HEURE);
        if (numero + 1).is_multiple_of(MINUTES_PAR_POINT_JOUR as u64) {
            self.jour.pousser(self.heure.moyenne(MINUTES_PAR_POINT_JOUR), POINTS_JOUR);
            let quarts = (numero + 1) / MINUTES_PAR_POINT_JOUR as u64;
            if quarts.is_multiple_of(POINTS_JOUR_PAR_POINT_SEMAINE as u64) {
                self.semaine.pousser(self.jour.moyenne(POINTS_JOUR_PAR_POINT_SEMAINE), POINTS_SEMAINE);
            }
        }
    }
}

#[derive(Default)]
struct Programme {
    ram: u64,
    vram: u64,
    /// part du processeur entier, en pour cent
    processeur: f64,
    debut: u64,
    /// un de ses processus, pour retrouver l'emplacement du fichier
    pid: u32,
    processus: u32,
    historique: Historique,
    pic_ram: u64,
    pic_vram: u64,
    coincidences: u32,
    raison: Option<String>,
    /// au-dessus de son seuil : l'alerte a déjà été donnée
    depasse: bool,
}

#[derive(Default)]
pub struct Suivi {
    programmes: BTreeMap<String, Programme>,
    /// temps de processeur de chaque processus au relevé précédent
    processeur_avant: HashMap<u32, u64>,
    instant_avant: Option<f64>,
    minute: Option<u64>,
    outil_present: bool,
    /// la fenêtre de Goulot vient de s'ouvrir : c'est aussi un outil de contrôle
    fenetre_ouverte: bool,
    /// activité (processeur, VRAM) juste avant l'ouverture d'un outil, et relevés encore guettés
    avant: HashMap<String, (f64, u64)>,
    guet: u8,
    /// seuils d'alerte : programme → octets de RAM
    seuils: BTreeMap<String, u64>,
    alertes: VecDeque<Alerte>,
    totaux: Totaux,
    vram_utilisee: u64,
    /// RAM utilisée que la somme des programmes n'explique pas
    ecart: u64,
    general: Historique,
    ecarts: VecDeque<u64>,
    /// RAM et part du processeur de Goulot lui-même, fenêtre comprise
    propre: (u64, f64),
}

/// Numéro de processus dans le nom d'une instance du compteur Windows
/// « GPU Process Memory » : `pid_1234_luid_0x00000000_0x0000D2A5_phys_0`.
pub fn pid_d_instance(instance: &str) -> Option<u32> {
    let reste = instance.strip_prefix("pid_")?;
    let chiffres = reste.split('_').next()?;
    (!chiffres.is_empty() && chiffres.len() <= 10 && chiffres.bytes().all(|c| c.is_ascii_digit()))
        .then(|| chiffres.parse().ok())
        .flatten()
}

fn go(octets: u64) -> String {
    format!("{:.1} Go", octets as f64 / (1u64 << 30) as f64).replace('.', ",")
}

impl Suivi {
    /// Seuils d'alerte, en Mo de RAM par programme.
    pub fn regler_seuils(&mut self, seuils_mo: &BTreeMap<String, u64>) {
        self.seuils = seuils_mo.iter().map(|(nom, mo)| (nom.clone(), mo * MO)).collect();
        for (nom, programme) in self.programmes.iter_mut() {
            if !self.seuils.contains_key(nom) {
                programme.depasse = false;
            }
        }
    }

    /// La fenêtre de Goulot vient d'être montrée.
    pub fn fenetre_ouverte(&mut self) {
        self.fenetre_ouverte = true;
    }

    /// Un des processus du programme, pour lire l'emplacement de son fichier.
    pub fn pid(&self, nom: &str) -> Option<u32> {
        self.programmes.get(nom).filter(|p| p.processus > 0).map(|p| p.pid)
    }

    /// Les alertes pas encore montrées ; elles ne sont données qu'une fois.
    pub fn alertes(&mut self) -> Vec<Alerte> {
        self.alertes.drain(..).collect()
    }

    fn alerter(&mut self, titre: String, texte: String) {
        if self.alertes.len() >= ALERTES_MAX {
            self.alertes.pop_front();
        }
        self.alertes.push_back(Alerte { titre, texte });
    }

    /// Prend en compte un relevé. `maintenant` : secondes écoulées depuis le début du suivi.
    pub fn relever(&mut self, maintenant: f64, mesures: &[Mesure], totaux: Totaux) {
        let duree = self.instant_avant.map(|avant| maintenant - avant).filter(|d| *d > 0.0);
        self.instant_avant = Some(maintenant);
        self.totaux = totaux;
        let coeurs = totaux.coeurs.max(1) as f64;

        // 1. Les processus regroupés par programme.
        struct Groupe {
            ram: u64,
            vram: u64,
            processeur: f64,
            debut: u64,
            pid: u32,
            processus: u32,
        }
        let mut groupes: BTreeMap<&str, Groupe> = BTreeMap::new();
        let mut processeur_maintenant = HashMap::with_capacity(mesures.len());
        // part du processeur de chaque processus, pour la consommation propre de Goulot
        let mut parts: HashMap<u32, f64> = HashMap::with_capacity(mesures.len());
        for m in mesures {
            let part = match (duree, self.processeur_avant.get(&m.pid)) {
                (Some(duree), Some(avant)) if m.processeur >= *avant => {
                    (m.processeur - avant) as f64 / (duree * 1e7 * coeurs) * 100.0
                }
                _ => 0.0,
            };
            processeur_maintenant.insert(m.pid, m.processeur);
            parts.insert(m.pid, part);
            let g = groupes.entry(m.nom.as_str()).or_insert(Groupe {
                ram: 0,
                vram: 0,
                processeur: 0.0,
                debut: m.debut,
                pid: m.pid,
                processus: 0,
            });
            g.ram += m.ram;
            g.vram += m.vram;
            g.processeur += part;
            g.processus += 1;
            if m.debut != 0 && (g.debut == 0 || m.debut < g.debut) {
                g.debut = m.debut;
                g.pid = m.pid;
            }
        }
        self.processeur_avant = processeur_maintenant;

        // 2. Un outil de contrôle vient-il de s'ouvrir ? On retient l'activité d'avant.
        let outil = OUTILS.iter().any(|nom| groupes.contains_key(nom));
        if (outil && !self.outil_present) || self.fenetre_ouverte {
            self.avant = self
                .programmes
                .iter()
                .filter(|(nom, p)| {
                    (p.processeur >= PROCESSEUR_ACTIF || p.vram >= VRAM_ACTIVE)
                        && !OUTILS.contains(&nom.as_str())
                        && !HORS_SOUPCON.contains(&nom.as_str())
                })
                .map(|(nom, p)| (nom.clone(), (p.processeur, p.vram)))
                .collect();
            self.guet = RELEVES_GUETTES;
        }
        self.outil_present = outil;
        self.fenetre_ouverte = false;

        // 3. L'état de chaque programme.
        for programme in self.programmes.values_mut() {
            programme.ram = 0;
            programme.vram = 0;
            programme.processeur = 0.0;
            programme.processus = 0;
        }
        for (nom, g) in &groupes {
            if !self.programmes.contains_key(*nom) && self.programmes.len() >= PROGRAMMES_MAX {
                continue;
            }
            let p = self.programmes.entry(nom.to_string()).or_default();
            p.ram = g.ram;
            p.vram = g.vram;
            p.processeur = g.processeur;
            p.debut = g.debut;
            p.pid = g.pid;
            p.processus = g.processus;
            p.pic_ram = p.pic_ram.max(g.ram);
            p.pic_vram = p.pic_vram.max(g.vram);
        }

        // 4. Les chutes qui coïncident avec l'ouverture de l'outil.
        if self.guet > 0 {
            self.guet -= 1;
            let mut signales = Vec::new();
            let programmes = &mut self.programmes;
            self.avant.retain(|nom, (processeur, vram)| {
                let Some(p) = programmes.get_mut(nom) else { return false };
                let raison = if p.processus == 0 {
                    Some("s'est arrêté".to_string())
                } else if *processeur >= PROCESSEUR_ACTIF && p.processeur < *processeur / 10.0 {
                    Some(format!("processeur passé de {:.0} % à {:.0} %", *processeur, p.processeur))
                } else if *vram >= VRAM_ACTIVE && p.vram < *vram / 2 {
                    Some(format!("mémoire graphique passée de {} à {}", go(*vram), go(p.vram)))
                } else {
                    None
                };
                let Some(raison) = raison else { return true };
                p.coincidences += 1;
                p.raison = Some(format!("{raison} à l'ouverture d'un outil de contrôle"));
                if p.coincidences == COINCIDENCES_SUSPECTES {
                    signales.push(nom.clone());
                }
                false
            });
            for nom in signales {
                self.alerter(
                    format!("{nom} est à surveiller"),
                    "Son activité s'effondre quand un outil de contrôle s'ouvre. Voir l'onglet Mémoire de Goulot."
                        .to_string(),
                );
            }
            if self.guet == 0 {
                self.avant.clear();
            }
        }

        // 5. Les seuils d'alerte.
        let mut depassements = Vec::new();
        for (nom, seuil) in &self.seuils {
            let Some(p) = self.programmes.get_mut(nom) else { continue };
            if p.ram > *seuil && !p.depasse {
                p.depasse = true;
                depassements.push((nom.clone(), p.ram, *seuil));
            } else if p.ram < seuil / 10 * 9 {
                // Réarmée seulement une fois nettement redescendu : pas d'alertes en rafale.
                p.depasse = false;
            }
        }
        for (nom, ram, seuil) in depassements {
            self.alerter(
                format!("{nom} dépasse son seuil de mémoire"),
                format!("{} de RAM utilisés, seuil fixé à {}.", go(ram), go(seuil)),
            );
        }

        // 6. Les totaux.
        let somme: u64 = groupes.values().map(|g| g.ram).sum();
        self.vram_utilisee = groupes.values().map(|g| g.vram).sum();
        self.ecart = totaux.ram_utilisee.saturating_sub(somme);
        let racines: HashSet<u32> = mesures.iter().filter(|m| m.nom == "goulot.exe").map(|m| m.pid).collect();
        self.propre = consommation(mesures, racines, &parts);

        // 7. L'historique, minute par minute.
        let minute = (maintenant / 60.0) as u64;
        if let Some(ancienne) = self.minute.filter(|ancienne| *ancienne != minute) {
            for programme in self.programmes.values_mut() {
                programme.historique.fermer_minute(ancienne);
            }
            self.general.fermer_minute(ancienne);
            if self.ecarts.len() >= POINTS_HEURE {
                self.ecarts.pop_front();
            }
            self.ecarts.push_back(self.ecart);
            // Un programme fermé depuis plus d'une heure et sans rien à retenir est oublié.
            let seuils = &self.seuils;
            self.programmes.retain(|nom, p| {
                p.processus > 0 || !p.historique.heure.vide() || p.coincidences > 0 || seuils.contains_key(nom)
            });
        }
        self.minute = Some(minute);
        for programme in self.programmes.values_mut() {
            programme.historique.compter(programme.ram, programme.vram);
        }
        self.general.compter(totaux.ram_utilisee, self.vram_utilisee);
    }

    /// Ce que l'onglet Mémoire affiche. `courbes` : avec les courbes sur une heure,
    /// qui ne changent qu'une fois par minute.
    pub fn liste(&self, courbes: bool) -> Value {
        let mut presents: Vec<(&String, &Programme)> =
            self.programmes.iter().filter(|(_, p)| p.processus > 0).collect();
        presents.sort_by(|a, b| b.1.ram.cmp(&a.1.ram).then(a.0.cmp(b.0)));
        let lignes: Vec<Value> = presents
            .iter()
            .take(LIGNES_MAX)
            .map(|(nom, p)| {
                let mut ligne = json!({
                    "nom": nom,
                    "ram": p.ram,
                    "vram": p.vram,
                    "seuil": self.seuils.get(*nom).map(|octets| octets / MO),
                    "depasse": p.depasse,
                    "coincidences": p.coincidences,
                });
                if courbes {
                    ligne["courbe"] = p.historique.heure.points.iter().map(|(ram, _)| *ram).collect();
                }
                ligne
            })
            .collect();
        let hausse = self.ecarts.iter().min().map_or(0, |mini| self.ecart.saturating_sub(*mini));
        let mut v = json!({
            "ram_utilisee": self.totaux.ram_utilisee,
            "ram_totale": self.totaux.ram_totale,
            "vram_utilisee": self.vram_utilisee,
            "vram_totale": self.totaux.vram_totale,
            "ecart": self.ecart,
            "ecart_hausse": hausse,
            "propre": { "ram": self.propre.0, "processeur": self.propre.1 },
            "lignes": lignes,
        });
        if courbes {
            v["courbe"] = self.general.heure.paires();
        }
        v
    }

    /// Le détail d'un programme, en route ou fermé depuis peu.
    pub fn detail(&self, nom: &str) -> Option<Value> {
        let p = self.programmes.get(nom)?;
        Some(json!({
            "nom": nom,
            "ram": p.ram,
            "vram": p.vram,
            "processeur": p.processeur,
            "processus": p.processus,
            "debut": p.debut,
            "pic_ram": p.pic_ram,
            "pic_vram": p.pic_vram,
            "seuil": self.seuils.get(nom).map(|octets| octets / MO),
            "coincidences": p.coincidences,
            "raison": p.raison,
            "heure": p.historique.heure.paires(),
            "jour": p.historique.jour.paires(),
            "semaine": p.historique.semaine.paires(),
        }))
    }
}

/// RAM et part du processeur des processus `famille` et de tous leurs descendants.
fn consommation(mesures: &[Mesure], mut famille: HashSet<u32>, parts: &HashMap<u32, f64>) -> (u64, f64) {
    // Les descendants, de proche en proche (la profondeur réelle est de deux ou trois).
    for _ in 0..8 {
        let avant = famille.len();
        for m in mesures {
            if famille.contains(&m.parent) {
                famille.insert(m.pid);
            }
        }
        if famille.len() == avant {
            break;
        }
    }
    mesures
        .iter()
        .filter(|m| famille.contains(&m.pid))
        .fold((0, 0.0), |s, m| (s.0 + m.ram, s.1 + parts.get(&m.pid).copied().unwrap_or(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GO: u64 = 1 << 30;

    fn mesure(pid: u32, nom: &str, ram: u64, vram: u64, processeur: u64) -> Mesure {
        Mesure { pid, parent: 0, nom: nom.into(), ram, vram, processeur, debut: 1_000 + pid as u64 }
    }

    fn totaux() -> Totaux {
        Totaux { ram_utilisee: 10 * GO, ram_totale: 32 * GO, vram_totale: Some(12 * GO), coeurs: 4 }
    }

    /// Temps de processeur cumulé qui donne `pour_cent` du PC (4 cœurs) pendant `secondes`.
    fn temps(pour_cent: f64, secondes: f64) -> u64 {
        (pour_cent / 100.0 * secondes * 1e7 * 4.0) as u64
    }

    #[test]
    fn le_pid_se_lit_dans_le_nom_d_une_instance_du_compteur() {
        assert_eq!(pid_d_instance("pid_1234_luid_0x00000000_0x0000D2A5_phys_0"), Some(1234));
        assert_eq!(pid_d_instance("pid_4294967295_luid_0"), Some(u32::MAX));
        for faux in ["", "pid_", "pid__luid", "pid_12a_luid", "pid_4294967296_luid", "luid_0x0_pid_12", "pid_-5_luid"] {
            assert_eq!(pid_d_instance(faux), None, "{faux}");
        }
    }

    #[test]
    fn les_processus_du_meme_nom_sont_additionnes() {
        let mut s = Suivi::default();
        let mesures = [
            mesure(10, "chrome.exe", 2 * GO, 0, 0),
            mesure(11, "chrome.exe", GO, 300 * MO, 0),
            mesure(20, "wow.exe", 4 * GO, GO, 0),
        ];
        s.relever(0.0, &mesures, totaux());
        let v = s.liste(false);
        assert_eq!(v["lignes"][0]["nom"], "wow.exe");
        assert_eq!(v["lignes"][1]["nom"], "chrome.exe");
        assert_eq!(v["lignes"][1]["ram"], 3 * GO);
        assert_eq!(v["lignes"][1]["vram"], 300 * MO);
        assert_eq!(v["vram_utilisee"], GO + 300 * MO);
        // 10 Go utilisés, 7 Go expliqués par les programmes.
        assert_eq!(v["ecart"], 3 * GO);
        assert_eq!(v["ram_totale"], 32 * GO);
        assert!(v.get("courbe").is_none());
        // Le plus ancien processus donne l'heure de lancement et sert à retrouver le fichier.
        assert_eq!(s.pid("chrome.exe"), Some(10));
        assert_eq!(s.detail("chrome.exe").unwrap()["debut"], 1_010);
        assert_eq!(s.detail("chrome.exe").unwrap()["processus"], 2);
        assert_eq!(s.pid("absent.exe"), None);
        assert!(s.detail("absent.exe").is_none());
    }

    #[test]
    fn la_part_du_processeur_se_calcule_entre_deux_releves() {
        let mut s = Suivi::default();
        s.relever(0.0, &[mesure(1, "jeu.exe", GO, 0, 0)], totaux());
        assert_eq!(s.detail("jeu.exe").unwrap()["processeur"], 0.0);
        s.relever(5.0, &[mesure(1, "jeu.exe", GO, 0, temps(25.0, 5.0))], totaux());
        let part = s.detail("jeu.exe").unwrap()["processeur"].as_f64().unwrap();
        assert!((part - 25.0).abs() < 0.01, "{part}");
    }

    #[test]
    fn l_historique_garde_une_moyenne_par_minute() {
        let mut s = Suivi::default();
        // Minute 0 : 1 Go puis 3 Go ; minute 1 : 4 Go.
        s.relever(0.0, &[mesure(1, "a.exe", GO, 0, 0)], totaux());
        s.relever(30.0, &[mesure(1, "a.exe", 3 * GO, 2 * GO, 0)], totaux());
        s.relever(60.0, &[mesure(1, "a.exe", 4 * GO, 0, 0)], totaux());
        let d = s.detail("a.exe").unwrap();
        assert_eq!(d["heure"], json!([[2048, 1024]]));
        assert_eq!(d["pic_ram"], 4 * GO);
        assert_eq!(d["pic_vram"], 2 * GO);
        let v = s.liste(true);
        assert_eq!(v["lignes"][0]["courbe"], json!([2048]));
        assert_eq!(v["courbe"], json!([[10240, 1024]]));
    }

    #[test]
    fn les_trois_durees_se_remplissent_et_restent_bornees() {
        let mut s = Suivi::default();
        // Huit jours, un relevé par minute.
        for minute in 0..(8 * 24 * 60) {
            s.relever(minute as f64 * 60.0, &[mesure(1, "a.exe", GO, 0, 0)], totaux());
        }
        let d = s.detail("a.exe").unwrap();
        assert_eq!(d["heure"].as_array().unwrap().len(), 60);
        assert_eq!(d["jour"].as_array().unwrap().len(), 96);
        assert_eq!(d["semaine"].as_array().unwrap().len(), 84);
        assert_eq!(d["semaine"][0], json!([1024, 0]));
    }

    #[test]
    fn un_programme_ferme_reste_une_heure_puis_est_oublie() {
        let mut s = Suivi::default();
        s.relever(0.0, &[mesure(1, "a.exe", GO, 0, 0), mesure(2, "b.exe", GO, 0, 0)], totaux());
        for minute in 1..=30 {
            s.relever(minute as f64 * 60.0, &[mesure(2, "b.exe", GO, 0, 0)], totaux());
        }
        assert!(s.detail("a.exe").is_some(), "encore dans l'historique");
        assert_eq!(s.liste(false)["lignes"].as_array().unwrap().len(), 1, "mais plus dans la liste");
        for minute in 31..=62 {
            s.relever(minute as f64 * 60.0, &[mesure(2, "b.exe", GO, 0, 0)], totaux());
        }
        assert!(s.detail("a.exe").is_none());
    }

    #[test]
    fn un_seuil_depasse_alerte_une_seule_fois() {
        let mut s = Suivi::default();
        s.regler_seuils(&[("lm studio.exe".to_string(), 4096)].into());
        s.relever(0.0, &[mesure(1, "lm studio.exe", 3 * GO, 0, 0)], totaux());
        assert!(s.alertes().is_empty());
        s.relever(5.0, &[mesure(1, "lm studio.exe", 5 * GO, 0, 0)], totaux());
        let alertes = s.alertes();
        assert_eq!(alertes.len(), 1);
        assert_eq!(alertes[0].titre, "lm studio.exe dépasse son seuil de mémoire");
        assert_eq!(alertes[0].texte, "5,0 Go de RAM utilisés, seuil fixé à 4,0 Go.");
        assert_eq!(s.liste(false)["lignes"][0]["depasse"], true);
        assert_eq!(s.liste(false)["lignes"][0]["seuil"], 4096);
        // Toujours au-dessus, ou à peine redescendu : pas de nouvelle alerte.
        s.relever(10.0, &[mesure(1, "lm studio.exe", 6 * GO, 0, 0)], totaux());
        s.relever(15.0, &[mesure(1, "lm studio.exe", 4 * GO - 100 * MO, 0, 0)], totaux());
        s.relever(20.0, &[mesure(1, "lm studio.exe", 5 * GO, 0, 0)], totaux());
        assert!(s.alertes().is_empty());
        // Nettement redescendu, puis remonté : nouvelle alerte.
        s.relever(25.0, &[mesure(1, "lm studio.exe", 3 * GO, 0, 0)], totaux());
        s.relever(30.0, &[mesure(1, "lm studio.exe", 5 * GO, 0, 0)], totaux());
        assert_eq!(s.alertes().len(), 1);
        // Les alertes ne sont données qu'une fois.
        assert!(s.alertes().is_empty());
    }

    /// Un mineur à 40 % du processeur, puis l'ouverture du Gestionnaire des tâches.
    /// `apres` donne les processus à l'instant voulu, une fois l'outil ouvert.
    fn ouverture(s: &mut Suivi, depart: f64, apres: &dyn Fn(f64) -> Vec<Mesure>) {
        let actif = |t: f64| vec![
            mesure(1, "mineur.exe", GO, 0, temps(40.0, t)),
            mesure(2, "jeu.exe", GO, 2 * GO, temps(20.0, t)),
        ];
        s.relever(depart, &actif(depart), totaux());
        s.relever(depart + 5.0, &actif(depart + 5.0), totaux());
        let mut maintenant = apres(depart + 10.0);
        maintenant.push(mesure(9, "taskmgr.exe", 50 * MO, 0, 0));
        s.relever(depart + 10.0, &maintenant, totaux());
        // L'outil refermé, pour que sa prochaine ouverture compte.
        s.relever(depart + 15.0, &apres(depart + 15.0), totaux());
        s.relever(depart + 20.0, &apres(depart + 20.0), totaux());
    }

    #[test]
    fn une_chute_a_l_ouverture_d_un_outil_est_retenue_a_la_deuxieme_fois() {
        let mut s = Suivi::default();
        // Le mineur se fige à l'instant `gel` (processeur à zéro), le jeu continue.
        let fige = |gel: f64| {
            move |t: f64| vec![
                mesure(1, "mineur.exe", GO, 0, temps(40.0, gel)),
                mesure(2, "jeu.exe", GO, 2 * GO, temps(20.0, t)),
            ]
        };
        ouverture(&mut s, 0.0, &fige(5.0));
        let d = s.detail("mineur.exe").unwrap();
        assert_eq!(d["coincidences"], 1);
        assert_eq!(d["raison"], "processeur passé de 40 % à 0 % à l'ouverture d'un outil de contrôle");
        assert_eq!(s.detail("jeu.exe").unwrap()["coincidences"], 0);
        assert!(s.alertes().is_empty(), "une seule coïncidence ne prouve rien");

        ouverture(&mut s, 100.0, &fige(105.0));
        assert_eq!(s.detail("mineur.exe").unwrap()["coincidences"], 2);
        let alertes = s.alertes();
        assert_eq!(alertes.len(), 1);
        assert_eq!(alertes[0].titre, "mineur.exe est à surveiller");
    }

    #[test]
    fn un_programme_qui_s_arrete_ou_libere_sa_vram_est_retenu() {
        let mut s = Suivi::default();
        // Le mineur disparaît ; le jeu rend sa mémoire graphique.
        ouverture(&mut s, 0.0, &|t| vec![mesure(2, "jeu.exe", GO, 500 * MO, temps(20.0, t))]);
        assert_eq!(s.detail("mineur.exe").unwrap()["raison"], "s'est arrêté à l'ouverture d'un outil de contrôle");
        assert_eq!(
            s.detail("jeu.exe").unwrap()["raison"],
            "mémoire graphique passée de 2,0 Go à 0,5 Go à l'ouverture d'un outil de contrôle"
        );
    }

    #[test]
    fn l_ouverture_de_la_fenetre_de_goulot_compte_comme_un_outil() {
        let mut s = Suivi::default();
        s.relever(0.0, &[mesure(1, "mineur.exe", GO, 0, 0)], totaux());
        s.relever(5.0, &[mesure(1, "mineur.exe", GO, 0, temps(40.0, 5.0))], totaux());
        s.fenetre_ouverte();
        s.relever(10.0, &[mesure(1, "mineur.exe", GO, 0, temps(40.0, 5.0))], totaux());
        assert_eq!(s.detail("mineur.exe").unwrap()["coincidences"], 1);
    }

    #[test]
    fn sans_outil_une_baisse_n_est_pas_retenue_et_goulot_n_est_jamais_soupconne() {
        let mut s = Suivi::default();
        let actifs = |t: f64| vec![
            mesure(1, "rendu.exe", GO, 0, temps(40.0, t)),
            mesure(2, "goulot.exe", 20 * MO, 0, temps(40.0, t)),
        ];
        s.relever(0.0, &actifs(0.0), totaux());
        s.relever(5.0, &actifs(5.0), totaux());
        // Le rendu se termine de lui-même : aucun outil n'a été ouvert.
        s.relever(10.0, &actifs(5.0), totaux());
        assert_eq!(s.detail("rendu.exe").unwrap()["coincidences"], 0);
        // Puis la fenêtre de Goulot s'ouvre alors que Goulot lui-même ralentit.
        s.relever(15.0, &actifs(10.0), totaux());
        s.fenetre_ouverte();
        s.relever(20.0, &actifs(10.0), totaux());
        assert_eq!(s.detail("goulot.exe").unwrap()["coincidences"], 0);
        assert_eq!(s.detail("rendu.exe").unwrap()["coincidences"], 1);
    }

    #[test]
    fn la_consommation_de_goulot_compte_sa_fenetre() {
        let mut s = Suivi::default();
        let famille = |t: f64| vec![
            Mesure { parent: 1, ..mesure(100, "goulot.exe", 10 * MO, 0, temps(1.0, t)) },
            Mesure { parent: 1, ..mesure(101, "goulot.exe", 5 * MO, 0, 0) },
            Mesure { parent: 101, ..mesure(200, "msedgewebview2.exe", 80 * MO, 0, temps(2.0, t)) },
            Mesure { parent: 200, ..mesure(201, "msedgewebview2.exe", 40 * MO, 0, 0) },
            // Le WebView2 d'un autre programme n'est pas compté.
            Mesure { parent: 7, ..mesure(300, "msedgewebview2.exe", 500 * MO, 0, temps(9.0, t)) },
        ];
        s.relever(0.0, &famille(0.0), totaux());
        s.relever(5.0, &famille(5.0), totaux());
        let v = s.liste(false);
        assert_eq!(v["propre"]["ram"], 135 * MO);
        assert!((v["propre"]["processeur"].as_f64().unwrap() - 3.0).abs() < 0.01);
    }

    #[test]
    fn la_hausse_de_la_memoire_inexpliquee_se_mesure_sur_l_heure() {
        let mut s = Suivi::default();
        let mesures = [mesure(1, "a.exe", 2 * GO, 0, 0)];
        s.relever(0.0, &mesures, Totaux { ram_utilisee: 5 * GO, ..totaux() });
        s.relever(60.0, &mesures, Totaux { ram_utilisee: 5 * GO, ..totaux() });
        s.relever(120.0, &mesures, Totaux { ram_utilisee: 8 * GO, ..totaux() });
        let v = s.liste(false);
        assert_eq!(v["ecart"], 6 * GO);
        assert_eq!(v["ecart_hausse"], 3 * GO);
        // Une somme des programmes supérieure au total ne donne jamais un écart négatif.
        s.relever(125.0, &mesures, Totaux { ram_utilisee: GO, ..totaux() });
        assert_eq!(s.liste(false)["ecart"], 0);
    }

    #[test]
    fn retirer_un_seuil_efface_son_depassement() {
        let mut s = Suivi::default();
        s.regler_seuils(&[("a.exe".to_string(), 1024)].into());
        s.relever(0.0, &[mesure(1, "a.exe", 2 * GO, 0, 0)], totaux());
        assert_eq!(s.liste(false)["lignes"][0]["depasse"], true);
        s.regler_seuils(&BTreeMap::new());
        assert_eq!(s.liste(false)["lignes"][0]["depasse"], false);
        assert_eq!(s.liste(false)["lignes"][0]["seuil"], Value::Null);
    }
}
