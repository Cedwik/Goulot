//! Réglages gardés sur le disque : la limite de chaque programme, la limite
//! du PC entier, l'unité d'affichage. Les débits sont en Ko/s (1 Ko = 1000
//! octets). Le fichier peut avoir été modifié à la main : tout est vérifié à
//! la lecture.

use std::collections::BTreeMap;

use serde_json::{json, Value};

pub const DEBIT_MIN_KO: u64 = 10;
pub const DEBIT_MAX_KO: u64 = 1_000_000;
pub const TAILLE_MAX_FICHIER: u64 = 65_536;
/// Seuils d'alerte de mémoire, en Mo de RAM.
pub const SEUIL_MIN_MO: u64 = 100;
pub const SEUIL_MAX_MO: u64 = 1_000_000;
/// Puissance du processeur à pleine charge, en watts, pour estimer la consommation.
pub const PUISSANCE_MIN: u64 = 10;
pub const PUISSANCE_MAX: u64 = 500;
pub const PUISSANCE_TYPE: u64 = 65;
/// Nombre de valeurs que le bandeau peut montrer.
pub const BANDEAU_MAX: usize = 12;
/// Nom réservé au PC entier.
pub const PC: &str = "*";
const LIMITES_MAX: usize = 64;

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Limite {
    pub ko: u64,
    /// `false` : la limite est gardée, mais en pause.
    pub en_service: bool,
}

#[derive(Debug, PartialEq, Clone)]
pub struct Reglages {
    /// nom du programme en minuscules (« steam.exe ») → sa limite
    pub limites: BTreeMap<String, Limite>,
    /// limite du PC entier
    pub tout_le_pc: Option<Limite>,
    /// afficher en Mbit/s plutôt qu'en Mo/s
    pub en_mbit: bool,
    /// nom du programme → Mo de RAM au-delà desquels alerter
    pub seuils: BTreeMap<String, u64>,
    /// garder la fenêtre de Goulot au premier plan
    pub premier_plan: bool,
    /// valeurs montrées dans le bandeau, dans l'ordre : (programme ou `*`, valeur)
    pub bandeau: Vec<(String, String)>,
    pub bandeau_visible: bool,
    /// coin haut gauche du bandeau, en points de l'écran ; `None` : au-dessus de la barre des tâches
    pub bandeau_place: Option<(i32, i32)>,
    /// puissance du processeur à pleine charge, en watts
    pub processeur_watts: u64,
}

impl Default for Reglages {
    fn default() -> Self {
        Reglages {
            limites: BTreeMap::new(),
            tout_le_pc: None,
            en_mbit: false,
            seuils: BTreeMap::new(),
            premier_plan: false,
            bandeau: Vec::new(),
            bandeau_visible: true,
            bandeau_place: None,
            processeur_watts: PUISSANCE_TYPE,
        }
    }
}

/// Met un nom de programme sous sa forme de référence, ou le refuse.
pub fn normaliser(nom: &str) -> Option<String> {
    let n = nom.trim().to_lowercase();
    let correct = !n.is_empty()
        && n.chars().count() <= 100
        && !n
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c));
    correct.then_some(n)
}

pub fn debit_valide(ko: u64) -> bool {
    (DEBIT_MIN_KO..=DEBIT_MAX_KO).contains(&ko)
}

pub fn seuil_valide(mo: u64) -> bool {
    (SEUIL_MIN_MO..=SEUIL_MAX_MO).contains(&mo)
}

pub fn puissance_valide(watts: u64) -> bool {
    (PUISSANCE_MIN..=PUISSANCE_MAX).contains(&watts)
}

/// Nom d'un programme sous sa forme de référence, ou `*` pour le PC entier.
pub fn normaliser_cible(nom: &str) -> Option<String> {
    if nom == PC { Some(PC.to_string()) } else { normaliser(nom) }
}

fn lire_limite(v: &Value) -> Option<Limite> {
    let ko = v.get("ko_s")?.as_u64()?;
    let en_service = v.get("en_service").and_then(Value::as_bool).unwrap_or(true);
    debit_valide(ko).then_some(Limite { ko, en_service })
}

fn ecrire_limite(l: &Limite) -> Value {
    json!({ "ko_s": l.ko, "en_service": l.en_service })
}

impl Reglages {
    /// Les entrées incorrectes sont ignorées ; un fichier illisible est refusé en bloc.
    pub fn lire(texte: &str) -> Result<Reglages, String> {
        if texte.len() as u64 > TAILLE_MAX_FICHIER {
            return Err("fichier de réglages trop gros".into());
        }
        let v: Value =
            serde_json::from_str(texte).map_err(|_| "fichier de réglages illisible".to_string())?;
        let mut r = Reglages::default();
        // Ancienne forme (Goulot 0.x) : « limites_ko_s »: {"steam.exe": 2000}
        if let Some(anciennes) = v.get("limites_ko_s").and_then(Value::as_object) {
            for (nom, valeur) in anciennes {
                let limite = json!({ "ko_s": valeur });
                r.ajouter(nom, lire_limite(&limite));
            }
        }
        if let Some(limites) = v.get("limites").and_then(Value::as_object) {
            for (nom, valeur) in limites {
                r.ajouter(nom, lire_limite(valeur));
            }
        }
        r.tout_le_pc = v.get("tout_le_pc").and_then(lire_limite);
        r.en_mbit = v.get("unite").and_then(Value::as_str) == Some("mbit");
        r.premier_plan = v.get("premier_plan").and_then(Value::as_bool).unwrap_or(false);
        r.bandeau_visible = v.get("bandeau_visible").and_then(Value::as_bool).unwrap_or(true);
        r.processeur_watts =
            v.get("processeur_watts").and_then(Value::as_u64).filter(|w| puissance_valide(*w)).unwrap_or(PUISSANCE_TYPE);
        // Position : deux entiers raisonnables, sinon l'emplacement par défaut.
        r.bandeau_place = v.get("bandeau_place").and_then(Value::as_array).and_then(|p| match p.as_slice() {
            [x, y] => Some((x.as_i64()?, y.as_i64()?)),
            _ => None,
        })
        .filter(|(x, y)| x.abs() <= 100_000 && y.abs() <= 100_000)
        .map(|(x, y)| (x as i32, y as i32));
        if let Some(valeurs) = v.get("bandeau").and_then(Value::as_array) {
            for valeur in valeurs {
                if let (Some(nom), Some(quoi)) = (
                    valeur.get(0).and_then(Value::as_str).and_then(normaliser_cible),
                    valeur.get(1).and_then(Value::as_str),
                ) {
                    r.epingler(&nom, quoi, true);
                }
            }
        }
        if let Some(seuils) = v.get("seuils_mo").and_then(Value::as_object) {
            for (nom, valeur) in seuils {
                if let (Some(nom), Some(mo)) = (normaliser(nom), valeur.as_u64()) {
                    r.poser_seuil(&nom, Some(mo));
                }
            }
        }
        Ok(r)
    }

    fn ajouter(&mut self, nom: &str, limite: Option<Limite>) {
        if let (Some(nom), Some(limite)) = (normaliser(nom), limite) {
            if self.limites.len() < LIMITES_MAX || self.limites.contains_key(&nom) {
                self.limites.insert(nom, limite);
            }
        }
    }

    pub fn ecrire(&self) -> String {
        let limites: BTreeMap<&String, Value> =
            self.limites.iter().map(|(nom, l)| (nom, ecrire_limite(l))).collect();
        let v = json!({
            "limites": limites,
            "tout_le_pc": self.tout_le_pc.as_ref().map(ecrire_limite),
            "unite": if self.en_mbit { "mbit" } else { "mo" },
            "seuils_mo": self.seuils,
            "premier_plan": self.premier_plan,
            "bandeau": self.bandeau,
            "bandeau_visible": self.bandeau_visible,
            "bandeau_place": self.bandeau_place,
            "processeur_watts": self.processeur_watts,
        });
        serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into())
    }

    /// Pose (`Some`) ou retire (`None`) une limite ; une limite posée est mise en service.
    /// Rend `false` si la demande est refusée (débit hors bornes, trop de limites).
    pub fn poser(&mut self, nom: &str, ko: Option<u64>) -> bool {
        match ko {
            None => {
                self.limites.remove(nom);
                true
            }
            Some(ko) if debit_valide(ko) => {
                if self.limites.len() >= LIMITES_MAX && !self.limites.contains_key(nom) {
                    return false;
                }
                self.limites.insert(nom.to_string(), Limite { ko, en_service: true });
                true
            }
            Some(_) => false,
        }
    }

    /// Pose (`Some`) ou retire (`None`) le seuil d'alerte de mémoire d'un programme.
    /// Rend `false` si la demande est refusée (seuil hors bornes, trop de seuils).
    pub fn poser_seuil(&mut self, nom: &str, mo: Option<u64>) -> bool {
        match mo {
            None => {
                self.seuils.remove(nom);
                true
            }
            Some(mo) if seuil_valide(mo) => {
                if self.seuils.len() >= LIMITES_MAX && !self.seuils.contains_key(nom) {
                    return false;
                }
                self.seuils.insert(nom.to_string(), mo);
                true
            }
            Some(_) => false,
        }
    }

    /// Met (`true`) ou retire une valeur du bandeau. `nom` : déjà normalisé, ou `*`.
    /// Rend `false` si la demande est refusée (valeur inconnue, bandeau plein).
    pub fn epingler(&mut self, nom: &str, quoi: &str, actif: bool) -> bool {
        if !crate::memoire::VALEURS.contains(&quoi) {
            return false;
        }
        let place = self.bandeau.iter().position(|(n, q)| n == nom && q == quoi);
        match (actif, place) {
            (true, Some(_)) | (false, None) => true,
            (false, Some(i)) => {
                self.bandeau.remove(i);
                true
            }
            (true, None) if self.bandeau.len() < BANDEAU_MAX => {
                self.bandeau.push((nom.to_string(), quoi.to_string()));
                true
            }
            (true, None) => false,
        }
    }

    /// Limites à appliquer en ce moment : programme → Ko/s.
    pub fn en_service(&self) -> BTreeMap<String, u64> {
        self.limites
            .iter()
            .filter(|(_, l)| l.en_service)
            .map(|(nom, l)| (nom.clone(), l.ko))
            .collect()
    }

    /// Limite du PC entier à appliquer en ce moment, en Ko/s.
    pub fn pc_en_service(&self) -> Option<u64> {
        self.tout_le_pc.filter(|l| l.en_service).map(|l| l.ko)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour() {
        let mut r = Reglages::default();
        r.limites.insert("steam.exe".into(), Limite { ko: 2000, en_service: true });
        r.limites.insert("chrome.exe".into(), Limite { ko: 500, en_service: false });
        assert_eq!(Reglages::lire(&r.ecrire()).unwrap(), r);
        r.tout_le_pc = Some(Limite { ko: 40_000, en_service: false });
        r.en_mbit = true;
        assert_eq!(Reglages::lire(&r.ecrire()).unwrap(), r);
        assert!(r.poser_seuil("lm studio.exe", Some(12_288)));
        assert_eq!(Reglages::lire(&r.ecrire()).unwrap(), r);
    }

    #[test]
    fn bandeau_premier_plan_et_puissance_font_l_aller_retour() {
        let mut r = Reglages::default();
        assert!(r.bandeau_visible && !r.premier_plan && r.processeur_watts == 65);
        assert!(r.epingler("lm studio.exe", "vram", true));
        assert!(r.epingler("*", "ram", true));
        assert!(r.epingler("*", "ram", true), "deux fois la même valeur : une seule entrée");
        assert_eq!(r.bandeau.len(), 2);
        assert!(!r.epingler("a.exe", "temperature", true));
        r.premier_plan = true;
        r.bandeau_visible = false;
        r.bandeau_place = Some((-1200, 840));
        r.processeur_watts = 125;
        assert_eq!(Reglages::lire(&r.ecrire()).unwrap(), r);
        assert!(r.epingler("lm studio.exe", "vram", false));
        assert_eq!(r.bandeau, vec![("*".to_string(), "ram".to_string())]);
        for i in 0..11 {
            assert!(r.epingler(&format!("p{i}.exe"), "ram", true));
        }
        assert!(!r.epingler("de-trop.exe", "ram", true), "douze valeurs au plus");
    }

    #[test]
    fn reglages_du_bandeau_douteux_ignores() {
        let lu = Reglages::lire(
            r#"{"bandeau": [["Chrome.EXE", "ram"], ["a.exe", "inconnue"], ["..\\x.exe", "ram"], "ram", ["*"]],
                "bandeau_place": [5000000, 3], "processeur_watts": 9000, "premier_plan": "oui"}"#,
        )
        .unwrap();
        assert_eq!(lu.bandeau, vec![("chrome.exe".to_string(), "ram".to_string())]);
        assert_eq!(lu.bandeau_place, None);
        assert_eq!(lu.processeur_watts, 65);
        assert!(!lu.premier_plan);
    }

    #[test]
    fn seuils_bornes_et_verifies_a_la_lecture() {
        let mut r = Reglages::default();
        assert!(!r.poser_seuil("a.exe", Some(99)));
        assert!(!r.poser_seuil("a.exe", Some(1_000_001)));
        assert!(r.poser_seuil("a.exe", Some(100)));
        assert!(r.poser_seuil("a.exe", None));
        assert!(r.seuils.is_empty());
        for i in 0..64 {
            assert!(r.poser_seuil(&format!("p{i}.exe"), Some(2048)));
        }
        assert!(!r.poser_seuil("de-trop.exe", Some(2048)), "64 seuils au plus");
        assert!(r.poser_seuil("p3.exe", Some(4096)), "un seuil existant se change toujours");
        let lu = Reglages::lire(
            r#"{"seuils_mo": {"Chrome.EXE": 6144, "petit.exe": 5, "texte.exe": "6144", "..\\x.exe": 6144}}"#,
        )
        .unwrap();
        assert_eq!(lu.seuils, [("chrome.exe".to_string(), 6144)].into());
    }

    #[test]
    fn ancien_fichier_repris() {
        let r = Reglages::lire(r#"{"limites_ko_s": {"lm studio.exe": 30000}}"#).unwrap();
        assert_eq!(r.limites.get("lm studio.exe"), Some(&Limite { ko: 30_000, en_service: true }));
        assert_eq!(r.tout_le_pc, None);
        assert!(!r.en_mbit);
    }

    #[test]
    fn entrees_douteuses_ignorees() {
        let texte = r#"{"limites": {
            "Steam.EXE ": {"ko_s": 1000},
            "pause.exe": {"ko_s": 2000, "en_service": false},
            "bizarre.exe": {"ko_s": 2000, "en_service": "non"},
            "..\\mechant.exe": {"ko_s": 100},
            "c:truc.exe": {"ko_s": 100},
            "": {"ko_s": 100},
            "zero.exe": {"ko_s": 0},
            "negatif.exe": {"ko_s": -5},
            "texte.exe": {"ko_s": "500"},
            "enorme.exe": {"ko_s": 99999999999},
            "virgule.exe": {"ko_s": 12.5},
            "nombre.exe": 500,
            "nul\u0000.exe": {"ko_s": 100}
        }, "tout_le_pc": {"ko_s": 3}, "unite": 7, "autre": [1,2,3]}"#;
        let r = Reglages::lire(texte).unwrap();
        assert_eq!(r.limites.len(), 3);
        assert_eq!(r.limites.get("steam.exe"), Some(&Limite { ko: 1000, en_service: true }));
        assert_eq!(r.limites.get("pause.exe"), Some(&Limite { ko: 2000, en_service: false }));
        assert_eq!(r.limites.get("bizarre.exe"), Some(&Limite { ko: 2000, en_service: true }));
        assert_eq!(r.tout_le_pc, None);
        assert!(!r.en_mbit);
    }

    #[test]
    fn fichiers_refuses_ou_vides() {
        assert!(Reglages::lire("pas du json").is_err());
        assert!(Reglages::lire(&" ".repeat(70_000)).is_err());
        assert_eq!(Reglages::lire("{}").unwrap(), Reglages::default());
        assert_eq!(Reglages::lire("[]").unwrap(), Reglages::default());
        assert_eq!(Reglages::lire(r#"{"limites": 5}"#).unwrap(), Reglages::default());
    }

    #[test]
    fn nombre_de_limites_borne() {
        let entrees: Vec<String> = (0..500).map(|i| format!("\"a{i}.exe\": {{\"ko_s\": 100}}")).collect();
        let texte = format!("{{\"limites\": {{{}}}}}", entrees.join(","));
        let mut r = Reglages::lire(&texte).unwrap();
        assert_eq!(r.limites.len(), 64);
        assert!(!r.poser("de-trop.exe", Some(1000)));
        assert!(r.poser("a0.exe", Some(1000)), "changer une limite existante reste permis");
        assert!(r.poser("a0.exe", None));
        assert!(r.poser("de-trop.exe", Some(1000)));
    }

    #[test]
    fn poser_et_en_service() {
        let mut r = Reglages::default();
        assert!(r.poser("steam.exe", Some(5000)));
        assert!(r.poser("chrome.exe", Some(1000)));
        assert!(!r.poser("x.exe", Some(5)));
        assert!(!r.poser("x.exe", Some(2_000_000)));
        r.limites.get_mut("chrome.exe").unwrap().en_service = false;
        assert_eq!(r.en_service(), [("steam.exe".to_string(), 5000)].into());
        assert_eq!(r.pc_en_service(), None);
        r.tout_le_pc = Some(Limite { ko: 40_000, en_service: true });
        assert_eq!(r.pc_en_service(), Some(40_000));
        r.tout_le_pc = Some(Limite { ko: 40_000, en_service: false });
        assert_eq!(r.pc_en_service(), None);
        // Reposer une limite en pause la remet en service.
        assert!(r.poser("chrome.exe", Some(3000)));
        assert_eq!(r.limites["chrome.exe"], Limite { ko: 3000, en_service: true });
    }

    #[test]
    fn noms() {
        assert_eq!(normaliser(" Chrome.EXE"), Some("chrome.exe".into()));
        assert_eq!(normaliser("Épic Jeux.exe"), Some("épic jeux.exe".into()));
        assert_eq!(normaliser("a/b.exe"), None);
        assert_eq!(normaliser("a\tb.exe"), None);
        assert_eq!(normaliser(&"x".repeat(101)), None);
        assert_eq!(normaliser("   "), None);
    }
}
