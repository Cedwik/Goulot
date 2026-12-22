//! Ce que la fenêtre (sans droits) et le moteur (administrateur) se disent
//! par leur canal local : une demande par ligne, une réponse par ligne, en JSON.
//!
//! Le moteur ne fait pas confiance à ce qui arrive : la forme de chaque demande
//! est vérifiée ici, et son contenu une seconde fois quand elle est appliquée.

use std::io::{self, BufRead, Read};

use serde_json::{json, Value};

/// Plus longue demande acceptée par le moteur, en octets. La plus longue demande
/// honnête désigne un dossier par `NOMS_MAX` noms de 255 octets.
pub const DEMANDE_MAX: usize = 32 * 1024;
/// Au-delà, une ligne trop longue n'est même plus lue jusqu'au bout : le canal est fermé.
const LIGNE_PERDUE_MAX: u64 = 1 << 20;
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
    /// Garde, ou non, la fenêtre de Goulot au premier plan (réglage retenu).
    PremierPlan { actif: bool },
    /// Met ou retire une valeur du bandeau : celle d'un programme, ou du PC entier (`*`).
    Epingler { nom: String, valeur: String, actif: bool },
    /// Ce que le bandeau montre : ses valeurs du moment, s'il est affiché, sa place.
    Bandeau,
    /// Affiche ou masque le bandeau.
    BandeauVisible { actif: bool },
    /// Retient la place du bandeau sur l'écran.
    BandeauPlace { x: i32, y: i32 },
    /// Puissance du processeur à pleine charge, en watts, pour l'estimation de la consommation.
    Puissance { watts: u64 },
    /// Lance l'analyse d'un lecteur (`c:`), en arrière-plan.
    DisqueAnalyser { lecteur: String },
    /// Où en est l'analyse, et le contenu d'un dossier désigné par ses noms depuis la racine.
    Disque { noms: Vec<String> },
    /// Ce que pèsent les fichiers temporaires que seul Windows peut vider.
    NettoyageSysteme,
}

/// Un dossier est désigné par au plus tant de noms depuis la racine du lecteur.
pub const NOMS_MAX: usize = 96;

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
            Demande::PremierPlan { actif } => json!({ "demande": "premier_plan", "actif": actif }),
            Demande::Epingler { nom, valeur, actif } => {
                json!({ "demande": "epingler", "nom": nom, "valeur": valeur, "actif": actif })
            }
            Demande::Bandeau => json!({ "demande": "bandeau" }),
            Demande::BandeauVisible { actif } => json!({ "demande": "bandeau_visible", "actif": actif }),
            Demande::BandeauPlace { x, y } => json!({ "demande": "bandeau_place", "x": x, "y": y }),
            Demande::Puissance { watts } => json!({ "demande": "puissance", "watts": watts }),
            Demande::DisqueAnalyser { lecteur } => json!({ "demande": "disque_analyser", "lecteur": lecteur }),
            Demande::Disque { noms } => json!({ "demande": "disque", "noms": noms }),
            Demande::NettoyageSysteme => json!({ "demande": "nettoyage_systeme" }),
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
            Some("premier_plan") => oui_non("actif").map(|actif| Demande::PremierPlan { actif }),
            Some("epingler") => {
                let valeur = v.get("valeur").and_then(Value::as_str).map(str::to_string);
                nom().zip(valeur).zip(oui_non("actif")).map(|((nom, valeur), actif)| Demande::Epingler { nom, valeur, actif })
            }
            Some("bandeau") => Some(Demande::Bandeau),
            Some("bandeau_visible") => oui_non("actif").map(|actif| Demande::BandeauVisible { actif }),
            Some("bandeau_place") => {
                let entier = |champ: &str| v.get(champ).and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok());
                entier("x").zip(entier("y")).map(|(x, y)| Demande::BandeauPlace { x, y })
            }
            Some("puissance") => v.get("watts").and_then(Value::as_u64).map(|watts| Demande::Puissance { watts }),
            Some("disque_analyser") => {
                v.get("lecteur").and_then(Value::as_str).map(|lecteur| Demande::DisqueAnalyser { lecteur: lecteur.to_string() })
            }
            // Des noms de dossiers, jamais un chemin : ni séparateur, ni remontée.
            Some("disque") => v.get("noms").and_then(Value::as_array).filter(|noms| noms.len() <= NOMS_MAX).and_then(|noms| {
                noms.iter()
                    .map(|nom| {
                        nom.as_str()
                            .filter(|n| !n.is_empty() && n.len() <= 255 && *n != "." && *n != ".." && !n.contains(['\\', '/', ':', '\0']))
                            .map(str::to_string)
                    })
                    .collect::<Option<Vec<String>>>()
                    .map(|noms| Demande::Disque { noms })
            }),
            Some("nettoyage_systeme") => Some(Demande::NettoyageSysteme),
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
/// Une ligne coupée ou mal encodée est une erreur. Une ligne trop longue est
/// lue jusqu'à sa fin puis signalée par `InvalidInput` : le canal reste utilisable.
pub fn lire_ligne(lecteur: &mut impl BufRead, maxi: usize) -> io::Result<Option<String>> {
    let mut octets = Vec::new();
    if lecteur.by_ref().take(maxi as u64 + 1).read_until(b'\n', &mut octets)? == 0 {
        return Ok(None);
    }
    if octets.pop() != Some(b'\n') {
        if octets.len() < maxi {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "ligne coupée"));
        }
        // Le reste de la ligne est jeté, sans le garder en mémoire.
        let mut reste = lecteur.by_ref().take(LIGNE_PERDUE_MAX);
        let mut fin = false;
        while !fin {
            let disponible = reste.fill_buf()?;
            if disponible.is_empty() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "ligne démesurée ou coupée"));
            }
            let pris = match disponible.iter().position(|o| *o == b'\n') {
                Some(position) => {
                    fin = true;
                    position + 1
                }
                None => disponible.len(),
            };
            reste.consume(pris);
        }
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "ligne trop longue"));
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
            Demande::PremierPlan { actif: true },
            Demande::Epingler { nom: "*".into(), valeur: "ram".into(), actif: true },
            Demande::Bandeau,
            Demande::BandeauVisible { actif: false },
            Demande::BandeauPlace { x: -1200, y: 840 },
            Demande::Puissance { watts: 125 },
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
            r#"{"demande":"epingler","nom":"a.exe","actif":true}"#,
            r#"{"demande":"epingler","nom":"a.exe","valeur":3,"actif":true}"#,
            r#"{"demande":"bandeau_place","x":1}"#,
            r#"{"demande":"bandeau_place","x":99999999999,"y":0}"#,
            r#"{"demande":"puissance","watts":-65}"#,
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

    #[test]
    fn une_ligne_trop_longue_est_jetee_sans_couper_le_canal() {
        let mut flux = io::Cursor::new(format!("{}\nsuivante\n", "x".repeat(50_000)).into_bytes());
        assert_eq!(lire_ligne(&mut flux, 100).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        // La demande suivante est lue normalement.
        assert_eq!(lire_ligne(&mut flux, 100).unwrap(), Some("suivante".to_string()));
        // Coupée avant la borne, ou démesurée : le canal n'est plus fiable.
        assert_eq!(lire_ligne(&mut io::Cursor::new(b"coupe".to_vec()), 100).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(lire_ligne(&mut io::Cursor::new(vec![b'x'; 500]), 100).unwrap_err().kind(), io::ErrorKind::InvalidData);
        let demesuree = vec![b'x'; (LIGNE_PERDUE_MAX as usize) + 5000];
        assert_eq!(lire_ligne(&mut io::Cursor::new(demesuree), 100).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn le_dossier_le_plus_profond_tient_dans_une_demande() {
        let profond = Demande::Disque { noms: vec!["é".repeat(127); NOMS_MAX] };
        let ligne = profond.ecrire();
        assert!(ligne.len() < DEMANDE_MAX, "{}", ligne.len());
        assert_eq!(Demande::lire(&ligne), Ok(profond));
    }

    #[test]
    fn les_demandes_du_disque_font_l_aller_retour() {
        for demande in [
            Demande::DisqueAnalyser { lecteur: "c:".into() },
            Demande::Disque { noms: vec![] },
            Demande::Disque { noms: vec!["Users".into(), "Cédric".into(), "Mes vidéos".into()] },
            Demande::NettoyageSysteme,
        ] {
            assert_eq!(Demande::lire(&demande.ecrire()), Ok(demande));
        }
    }

    #[test]
    fn un_dossier_se_designe_par_des_noms_jamais_par_un_chemin() {
        for refusee in [
            r#"{"demande":"disque"}"#,
            r#"{"demande":"disque","noms":"Users"}"#,
            r#"{"demande":"disque","noms":["Users",".."]}"#,
            r#"{"demande":"disque","noms":["."]}"#,
            r#"{"demande":"disque","noms":["Users\\Cedric"]}"#,
            r#"{"demande":"disque","noms":["Users/Cedric"]}"#,
            r#"{"demande":"disque","noms":["D:"]}"#,
            r#"{"demande":"disque","noms":[""]}"#,
            r#"{"demande":"disque","noms":[12]}"#,
            r#"{"demande":"disque_analyser"}"#,
            r#"{"demande":"disque_analyser","lecteur":3}"#,
        ] {
            assert!(Demande::lire(refusee).is_err(), "{refusee}");
        }
        let trop = Demande::Disque { noms: vec!["a".to_string(); NOMS_MAX + 1] };
        assert!(Demande::lire(&trop.ecrire()).is_err());
    }
}
