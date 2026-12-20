//! Ce que la fenêtre (sans droits) et le moteur (administrateur) se disent
//! par leur canal local : une demande par ligne, une réponse par ligne, en JSON.
//!
//! Le moteur ne fait pas confiance à ce qui arrive : la forme de chaque demande
//! est vérifiée ici, et son contenu une seconde fois quand elle est appliquée.

use std::io::{self, BufRead, Read};

use serde_json::{json, Value};

/// Plus longue demande acceptée par le moteur, en octets.
pub const DEMANDE_MAX: usize = 4096;
/// Plus longue réponse acceptée par la fenêtre, en octets.
pub const REPONSE_MAX: usize = 1 << 20;

#[derive(Debug, PartialEq, Clone)]
pub enum Demande {
    /// Tout ce que la fenêtre affiche.
    Etat,
    /// Pose (`ko`) ou retire (`None`) la limite d'un programme, ou du PC entier (`*`).
    Limiter { nom: String, ko: Option<u64> },
    /// Met une limite en service ou en pause.
    Activer { nom: String, actif: bool },
    /// Unité d'affichage : Mbit/s (`true`) ou Mo/s.
    Unite { mbit: bool },
    /// Lancement de Goulot à l'ouverture de session.
    Demarrage { actif: bool },
    /// Icône d'un programme connecté.
    Icone { nom: String },
    /// Comptage des débits : en route fenêtre visible, arrêté fenêtre rangée.
    Surveiller { actif: bool },
    /// Mémoire de chaque programme ; `courbes` : avec les courbes sur une heure.
    Memoire { courbes: bool },
    /// Détail de la mémoire d'un programme.
    Detail { nom: String },
    /// Pose (`mo`) ou retire (`None`) le seuil d'alerte de mémoire d'un programme.
    Seuil { nom: String, mo: Option<u64> },
    /// Alertes pas encore montrées à l'utilisateur.
    Alertes,
}

impl Demande {
    /// La demande sur une ligne, sans le retour à la ligne final.
    pub fn ecrire(&self) -> String {
        match self {
            Demande::Etat => json!({ "demande": "etat" }),
            Demande::Limiter { nom, ko } => json!({ "demande": "limiter", "nom": nom, "ko": ko }),
            Demande::Activer { nom, actif } => json!({ "demande": "activer", "nom": nom, "actif": actif }),
            Demande::Unite { mbit } => json!({ "demande": "unite", "mbit": mbit }),
            Demande::Demarrage { actif } => json!({ "demande": "demarrage", "actif": actif }),
            Demande::Icone { nom } => json!({ "demande": "icone", "nom": nom }),
            Demande::Surveiller { actif } => json!({ "demande": "surveiller", "actif": actif }),
            Demande::Memoire { courbes } => json!({ "demande": "memoire", "courbes": courbes }),
            Demande::Detail { nom } => json!({ "demande": "detail", "nom": nom }),
            Demande::Seuil { nom, mo } => json!({ "demande": "seuil", "nom": nom, "mo": mo }),
            Demande::Alertes => json!({ "demande": "alertes" }),
        }
        .to_string()
    }

    /// Refuse tout ce qui n'a pas exactement la forme d'une demande connue.
    pub fn lire(ligne: &str) -> Result<Demande, String> {
        let refus = || "Demande refusée.".to_string();
        if ligne.len() > DEMANDE_MAX {
            return Err(refus());
        }
        let v: Value = serde_json::from_str(ligne).map_err(|_| refus())?;
        let nom = || v.get("nom").and_then(Value::as_str).map(str::to_string);
        let oui_non = |champ: &str| v.get(champ).and_then(Value::as_bool);
        let demande = match v.get("demande").and_then(Value::as_str) {
            Some("etat") => Some(Demande::Etat),
            Some("limiter") => match v.get("ko") {
                None | Some(Value::Null) => nom().map(|nom| Demande::Limiter { nom, ko: None }),
                Some(ko) => ko.as_u64().zip(nom()).map(|(ko, nom)| Demande::Limiter { nom, ko: Some(ko) }),
            },
            Some("activer") => nom().zip(oui_non("actif")).map(|(nom, actif)| Demande::Activer { nom, actif }),
            Some("unite") => oui_non("mbit").map(|mbit| Demande::Unite { mbit }),
            Some("demarrage") => oui_non("actif").map(|actif| Demande::Demarrage { actif }),
            Some("icone") => nom().map(|nom| Demande::Icone { nom }),
            Some("surveiller") => oui_non("actif").map(|actif| Demande::Surveiller { actif }),
            Some("memoire") => oui_non("courbes").map(|courbes| Demande::Memoire { courbes }),
            Some("detail") => nom().map(|nom| Demande::Detail { nom }),
            Some("seuil") => match v.get("mo") {
                None | Some(Value::Null) => nom().map(|nom| Demande::Seuil { nom, mo: None }),
                Some(mo) => mo.as_u64().zip(nom()).map(|(mo, nom)| Demande::Seuil { nom, mo: Some(mo) }),
            },
            Some("alertes") => Some(Demande::Alertes),
            _ => None,
        };
        demande.ok_or_else(refus)
    }
}

/// La réponse du moteur sur une ligne : le résultat, ou le refus et sa raison.
pub fn ecrire_reponse(reponse: &Result<Value, String>) -> String {
    match reponse {
        Ok(valeur) => json!({ "ok": valeur }),
        Err(message) => json!({ "erreur": message }),
    }
    .to_string()
}

pub fn lire_reponse(ligne: &str) -> Result<Value, String> {
    let illisible = || "Réponse du moteur illisible.".to_string();
    let mut v: Value = serde_json::from_str(ligne).map_err(|_| illisible())?;
    if let Some(message) = v.get("erreur").and_then(Value::as_str) {
        return Err(message.to_string());
    }
    v.get_mut("ok").map(Value::take).ok_or_else(illisible)
}

/// Lit une ligne d'au plus `maxi` octets. `None` : l'autre bout a fermé le canal.
/// Une ligne trop longue, coupée ou mal encodée est une erreur.
pub fn lire_ligne(lecteur: &mut impl BufRead, maxi: usize) -> io::Result<Option<String>> {
    let mut octets = Vec::new();
    if lecteur.by_ref().take(maxi as u64 + 1).read_until(b'\n', &mut octets)? == 0 {
        return Ok(None);
    }
    if octets.pop() != Some(b'\n') {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "ligne trop longue ou coupée"));
    }
    String::from_utf8(octets)
        .map(Some)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "ligne mal encodée"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_demande_fait_l_aller_retour() {
        let demandes = [
            Demande::Etat,
            Demande::Limiter { nom: "steam.exe".into(), ko: Some(2000) },
            Demande::Limiter { nom: "*".into(), ko: None },
            Demande::Activer { nom: "lm studio.exe".into(), actif: false },
            Demande::Unite { mbit: true },
            Demande::Demarrage { actif: true },
            Demande::Icone { nom: "chrome.exe".into() },
            Demande::Surveiller { actif: false },
            Demande::Memoire { courbes: true },
            Demande::Detail { nom: "wow.exe".into() },
            Demande::Seuil { nom: "lm studio.exe".into(), mo: Some(12_288) },
            Demande::Seuil { nom: "lm studio.exe".into(), mo: None },
            Demande::Alertes,
        ];
        for demande in demandes {
            let ligne = demande.ecrire();
            assert!(!ligne.contains('\n'));
            assert_eq!(Demande::lire(&ligne), Ok(demande));
        }
    }

    #[test]
    fn un_nom_piege_reste_sur_une_ligne() {
        let demande = Demande::Icone { nom: "a\nb\"c\\d.exe".into() };
        let ligne = demande.ecrire();
        assert!(!ligne.contains('\n'));
        assert_eq!(Demande::lire(&ligne), Ok(demande));
    }

    #[test]
    fn les_demandes_mal_formees_sont_refusees() {
        for ligne in [
            "",
            "etat",
            "[]",
            r#"{"demande":"quitter"}"#,
            r#"{"demande":"limiter","ko":2000}"#,
            r#"{"demande":"limiter","nom":"steam.exe","ko":-5}"#,
            r#"{"demande":"limiter","nom":"steam.exe","ko":"2000"}"#,
            r#"{"demande":"limiter","nom":7,"ko":2000}"#,
            r#"{"demande":"activer","nom":"steam.exe"}"#,
            r#"{"demande":"activer","nom":"steam.exe","actif":1}"#,
            r#"{"demande":"unite"}"#,
            r#"{"demande":"icone"}"#,
            r#"{"demande":"memoire"}"#,
            r#"{"demande":"detail"}"#,
            r#"{"demande":"seuil","mo":2048}"#,
            r#"{"demande":"seuil","nom":"a.exe","mo":1.5}"#,
        ] {
            assert!(Demande::lire(ligne).is_err(), "{ligne}");
        }
        let trop_longue = format!(r#"{{"demande":"icone","nom":"{}"}}"#, "a".repeat(DEMANDE_MAX));
        assert!(Demande::lire(&trop_longue).is_err());
    }

    #[test]
    fn les_reponses_font_l_aller_retour() {
        let reussie = Ok(json!({ "version": "1.1.0", "lignes": [] }));
        assert_eq!(lire_reponse(&ecrire_reponse(&reussie)), reussie);
        assert_eq!(lire_reponse(&ecrire_reponse(&Ok(Value::Null))), Ok(Value::Null));
        let refusee = Err("Débit refusé.".to_string());
        assert_eq!(lire_reponse(&ecrire_reponse(&refusee)), refusee);
        assert!(lire_reponse("pas du json").is_err());
        assert!(lire_reponse("{}").is_err());
    }

    #[test]
    fn les_lignes_sont_lues_une_a_une_et_bornees() {
        let mut flux = io::Cursor::new(b"un\ndeux\n".to_vec());
        assert_eq!(lire_ligne(&mut flux, 10).unwrap(), Some("un".to_string()));
        assert_eq!(lire_ligne(&mut flux, 10).unwrap(), Some("deux".to_string()));
        assert_eq!(lire_ligne(&mut flux, 10).unwrap(), None);
        // Exactement à la borne : acceptée. Un octet de plus : refusée.
        assert_eq!(lire_ligne(&mut io::Cursor::new(b"abcd\n".to_vec()), 4).unwrap(), Some("abcd".to_string()));
        assert!(lire_ligne(&mut io::Cursor::new(b"abcde\n".to_vec()), 4).is_err());
        // Canal fermé au milieu d'une ligne, ou octets qui ne sont pas du texte.
        assert!(lire_ligne(&mut io::Cursor::new(b"coupe".to_vec()), 10).is_err());
        assert!(lire_ligne(&mut io::Cursor::new(vec![0xff, b'\n']), 10).is_err());
    }
}
