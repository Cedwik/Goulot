//! Le texte du bandeau : ce que la petite fenêtre toujours visible écrit pour
//! chaque valeur choisie, à partir de la réponse du moteur.

use serde_json::Value;

const GO: f64 = 1_073_741_824.0;
const MO: f64 = 1_048_576.0;
/// Au-delà, le nom d'un programme est coupé.
const NOM_MAX: usize = 16;

/// La couleur du chiffre, la même que dans la fenêtre de Goulot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Teinte {
    Vert,
    Violet,
    Orange,
    Neutre,
}

/// Une valeur du bandeau, prête à être écrite : « PC », « RAM », « 18,5 Go · 58 % ».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub qui: String,
    pub quoi: &'static str,
    pub chiffre: String,
    pub teinte: Teinte,
}

/// Un nombre à une décimale au plus, avec la virgule : 18,5 ; 12.
fn nombre(valeur: f64) -> String {
    let arrondi = (valeur * 10.0).round() / 10.0;
    if arrondi.fract() == 0.0 {
        format!("{arrondi:.0}")
    } else {
        format!("{arrondi:.1}").replace('.', ",")
    }
}

fn chiffre(valeur: &str, n: f64, total: Option<f64>, en_mbit: bool) -> String {
    match valeur {
        "ram" | "vram" => {
            let taille = if n >= GO { format!("{} Go", nombre(n / GO)) } else { format!("{:.0} Mo", n / MO) };
            match total {
                Some(total) if total > 0.0 => format!("{taille} · {:.0} %", n / total * 100.0),
                _ => taille,
            }
        }
        "processeur" | "gpu" => format!("{} %", nombre(n)),
        "watts" if n >= 10.0 => format!("{n:.0} W"),
        "watts" => format!("{} W", nombre(n)),
        "disque" if n < 1e6 => format!("{:.0} Ko/s", n / 1000.0),
        "disque" => format!("{} Mo/s", nombre(n / 1e6)),
        // Les débits, dans l'unité choisie dans les réglages.
        _ => {
            let (quantite, petit, grand) = if en_mbit { (n * 8.0, "kbit/s", "Mbit/s") } else { (n, "Ko/s", "Mo/s") };
            if quantite < 1e6 {
                format!("{:.0} {petit}", quantite / 1000.0)
            } else {
                format!("{} {grand}", nombre(quantite / 1e6))
            }
        }
    }
}

/// Les cases du bandeau, d'après la réponse du moteur à la demande `bandeau`.
/// Une valeur inconnue ou mal formée est laissée de côté.
pub fn cases(reponse: &Value) -> Vec<Case> {
    let en_mbit = reponse["en_mbit"].as_bool().unwrap_or(false);
    let Some(valeurs) = reponse["valeurs"].as_array() else { return Vec::new() };
    valeurs
        .iter()
        .take(crate::reglages::BANDEAU_MAX)
        .filter_map(|v| {
            let valeur = v["valeur"].as_str()?;
            let (quoi, teinte) = match valeur {
                "recu" => ("↓", Teinte::Vert),
                "envoye" => ("↑", Teinte::Violet),
                "ram" => ("RAM", Teinte::Vert),
                "vram" => ("VRAM", Teinte::Violet),
                "processeur" => ("CPU", Teinte::Neutre),
                "gpu" => ("GPU", Teinte::Neutre),
                "disque" => ("Disque", Teinte::Neutre),
                "watts" => ("≈", Teinte::Orange),
                _ => return None,
            };
            let nom = v["nom"].as_str()?;
            let qui = if nom == crate::reglages::PC {
                "PC".to_string()
            } else {
                let court = nom.strip_suffix(".exe").unwrap_or(nom);
                if court.chars().count() > NOM_MAX {
                    court.chars().take(NOM_MAX - 1).chain(std::iter::once('…')).collect()
                } else {
                    court.to_string()
                }
            };
            let chiffre = match v["nombre"].as_f64().filter(|n| n.is_finite()) {
                Some(n) => chiffre(valeur, n, v["total"].as_f64(), en_mbit),
                None => "—".to_string(),
            };
            Some(Case { qui, quoi, chiffre, teinte })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn textes(reponse: Value) -> Vec<String> {
        cases(&reponse).iter().map(|c| format!("{} {} {}", c.qui, c.quoi, c.chiffre)).collect()
    }

    #[test]
    fn chaque_valeur_a_son_ecriture() {
        let go = 1_073_741_824.0_f64;
        let reponse = json!({ "en_mbit": false, "valeurs": [
            { "nom": "*", "valeur": "ram", "nombre": 18.5 * go, "total": 32.0 * go },
            { "nom": "lm studio.exe", "valeur": "vram", "nombre": 8.4 * go, "total": null },
            { "nom": "chrome.exe", "valeur": "ram", "nombre": 945.0 * 1_048_576.0, "total": null },
            { "nom": "steam.exe", "valeur": "recu", "nombre": 11_800_000, "total": null },
            { "nom": "steam.exe", "valeur": "envoye", "nombre": 96_000, "total": null },
            { "nom": "wow.exe", "valeur": "processeur", "nombre": 12.54, "total": null },
            { "nom": "wow.exe", "valeur": "gpu", "nombre": 64, "total": null },
            { "nom": "wow.exe", "valeur": "disque", "nombre": 2_400_000, "total": null },
            { "nom": "*", "valeur": "watts", "nombre": 187.4, "total": null },
            { "nom": "*", "valeur": "watts", "nombre": 0.0, "total": null },
            { "nom": "*", "valeur": "watts", "nombre": 3.26, "total": null },
        ]});
        assert_eq!(
            textes(reponse),
            [
                "PC RAM 18,5 Go · 58 %",
                "lm studio VRAM 8,4 Go",
                "chrome RAM 945 Mo",
                "steam ↓ 11,8 Mo/s",
                "steam ↑ 96 Ko/s",
                "wow CPU 12,5 %",
                "wow GPU 64 %",
                "wow Disque 2,4 Mo/s",
                "PC ≈ 187 W",
                "PC ≈ 0 W",
                "PC ≈ 3,3 W",
            ]
        );
    }

    #[test]
    fn les_debits_suivent_l_unite_choisie() {
        let reponse = json!({ "en_mbit": true, "valeurs": [
            { "nom": "steam.exe", "valeur": "recu", "nombre": 11_800_000, "total": null },
            { "nom": "steam.exe", "valeur": "envoye", "nombre": 96_000, "total": null },
        ]});
        assert_eq!(textes(reponse), ["steam ↓ 94,4 Mbit/s", "steam ↑ 768 kbit/s"]);
    }

    #[test]
    fn une_valeur_absente_ou_fausse_ne_casse_rien() {
        let reponse = json!({ "valeurs": [
            { "nom": "ferme.exe", "valeur": "ram", "nombre": null, "total": null },
            { "nom": "x.exe", "valeur": "inconnue", "nombre": 1 },
            { "nom": 12, "valeur": "ram", "nombre": 1 },
            { "nom": "un programme au nom vraiment très long.exe", "valeur": "gpu", "nombre": 1 },
        ]});
        assert_eq!(textes(reponse), ["ferme RAM —", "un programme au… GPU 1 %"]);
        assert!(cases(&json!({})).is_empty());
        assert!(cases(&json!({ "valeurs": "non" })).is_empty());
    }

    #[test]
    fn les_teintes_sont_celles_de_la_fenetre() {
        let reponse = json!({ "valeurs": [
            { "nom": "*", "valeur": "recu", "nombre": 1 }, { "nom": "*", "valeur": "vram", "nombre": 1 },
            { "nom": "*", "valeur": "watts", "nombre": 1 }, { "nom": "*", "valeur": "gpu", "nombre": 1 },
        ]});
        let teintes: Vec<Teinte> = cases(&reponse).iter().map(|c| c.teinte).collect();
        assert_eq!(teintes, [Teinte::Vert, Teinte::Violet, Teinte::Orange, Teinte::Neutre]);
    }
}
