//! Réglages gardés sur le disque : la limite de chaque programme, en Ko/s
//! (1 Ko = 1000 octets, comme l'affichent Steam ou les navigateurs).
//! Le fichier peut avoir été modifié à la main : tout est vérifié à la lecture.

use std::collections::BTreeMap;

pub const DEBIT_MIN_KO: u64 = 10;
pub const DEBIT_MAX_KO: u64 = 1_000_000;
pub const TAILLE_MAX_FICHIER: u64 = 65_536;
const LIMITES_MAX: usize = 64;

#[derive(Default, Debug, PartialEq, Clone)]
pub struct Reglages {
    /// nom du programme en minuscules (« steam.exe ») → Ko/s
    pub limites: BTreeMap<String, u64>,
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

impl Reglages {
    /// Les entrées incorrectes sont ignorées ; un fichier illisible est refusé en bloc.
    pub fn lire(texte: &str) -> Result<Reglages, String> {
        if texte.len() as u64 > TAILLE_MAX_FICHIER {
            return Err("fichier de réglages trop gros".into());
        }
        let v: serde_json::Value =
            serde_json::from_str(texte).map_err(|_| "fichier de réglages illisible".to_string())?;
        let mut r = Reglages::default();
        if let Some(limites) = v.get("limites_ko_s").and_then(|l| l.as_object()) {
            for (nom, valeur) in limites {
                if r.limites.len() >= LIMITES_MAX {
                    break;
                }
                let (Some(nom), Some(ko)) = (normaliser(nom), valeur.as_u64()) else { continue };
                if (DEBIT_MIN_KO..=DEBIT_MAX_KO).contains(&ko) {
                    r.limites.insert(nom, ko);
                }
            }
        }
        Ok(r)
    }

    pub fn ecrire(&self) -> String {
        let v = serde_json::json!({ "limites_ko_s": self.limites });
        serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into())
    }
}

/// « 500 Ko/s », « 2 Mo/s », « 2,5 Mo/s ».
pub fn libelle_debit(ko: u64) -> String {
    if ko < 1000 {
        format!("{ko} Ko/s")
    } else if ko % 1000 < 100 {
        format!("{} Mo/s", ko / 1000)
    } else {
        format!("{},{} Mo/s", ko / 1000, (ko % 1000) / 100)
    }
}

/// Débit constaté, en octets par seconde : « — », « < 1 Ko/s », « 850 Ko/s », « 12,3 Mo/s ».
pub fn libelle_octets(octets_s: u64) -> String {
    match octets_s {
        0 => "—".to_string(),
        1..=999 => "< 1 Ko/s".to_string(),
        1000..=999_999 => format!("{} Ko/s", octets_s / 1000),
        _ => format!("{},{} Mo/s", octets_s / 1_000_000, (octets_s % 1_000_000) / 100_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour() {
        let mut r = Reglages::default();
        r.limites.insert("steam.exe".into(), 2000);
        r.limites.insert("chrome.exe".into(), 500);
        assert_eq!(Reglages::lire(&r.ecrire()).unwrap(), r);
    }

    #[test]
    fn entrees_douteuses_ignorees() {
        let texte = r#"{"limites_ko_s": {
            "Steam.EXE ": 1000,
            "..\\mechant.exe": 100,
            "c:truc.exe": 100,
            "": 100,
            "zero.exe": 0,
            "negatif.exe": -5,
            "texte.exe": "500",
            "enorme.exe": 99999999999,
            "virgule.exe": 12.5,
            "nul\u0000.exe": 100
        }, "autre": [1,2,3]}"#;
        let r = Reglages::lire(texte).unwrap();
        assert_eq!(r.limites.len(), 1);
        assert_eq!(r.limites.get("steam.exe"), Some(&1000));
    }

    #[test]
    fn fichiers_refuses_ou_vides() {
        assert!(Reglages::lire("pas du json").is_err());
        assert!(Reglages::lire(&" ".repeat(70_000)).is_err());
        assert_eq!(Reglages::lire("{}").unwrap(), Reglages::default());
        assert_eq!(Reglages::lire("[]").unwrap(), Reglages::default());
        assert_eq!(Reglages::lire(r#"{"limites_ko_s": 5}"#).unwrap(), Reglages::default());
    }

    #[test]
    fn nombre_de_limites_borne() {
        let entrees: Vec<String> = (0..500).map(|i| format!("\"a{i}.exe\": 100")).collect();
        let texte = format!("{{\"limites_ko_s\": {{{}}}}}", entrees.join(","));
        assert_eq!(Reglages::lire(&texte).unwrap().limites.len(), 64);
    }

    #[test]
    fn libelles() {
        assert_eq!(libelle_debit(0), "0 Ko/s");
        assert_eq!(libelle_debit(500), "500 Ko/s");
        assert_eq!(libelle_debit(1000), "1 Mo/s");
        assert_eq!(libelle_debit(2500), "2,5 Mo/s");
        assert_eq!(libelle_debit(1049), "1 Mo/s");
        assert_eq!(libelle_debit(25_000), "25 Mo/s");
    }

    #[test]
    fn libelles_constates() {
        assert_eq!(libelle_octets(0), "—");
        assert_eq!(libelle_octets(400), "< 1 Ko/s");
        assert_eq!(libelle_octets(1000), "1 Ko/s");
        assert_eq!(libelle_octets(850_999), "850 Ko/s");
        assert_eq!(libelle_octets(1_000_000), "1,0 Mo/s");
        assert_eq!(libelle_octets(12_345_678), "12,3 Mo/s");
        assert_eq!(libelle_octets(238_471_752), "238,4 Mo/s");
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
