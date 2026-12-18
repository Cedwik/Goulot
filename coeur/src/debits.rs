//! Débits en direct : à partir de deux relevés des compteurs (octets reçus et
//! envoyés par programme depuis l'ouverture de la fenêtre), calcule les lignes
//! à afficher.

use std::collections::{BTreeMap, BTreeSet, HashMap};

/// programme → (octets reçus, octets envoyés), cumulés
pub type Cumuls = HashMap<String, (u64, u64)>;

#[derive(Debug, PartialEq, Clone)]
pub struct Ligne {
    pub nom: String,
    /// octets par seconde
    pub recu: u64,
    pub envoye: u64,
    /// limite posée (Ko/s) et si elle est en service
    pub limite: Option<(u64, bool)>,
}

/// `connectees` : les programmes qui ont une connexion ouverte, affichés même sans trafic.
/// `limites` : programme → (Ko/s, en service).
/// `mesures` : pour les limites en service, le débit réellement laissé passer
/// (les compteurs, eux, voient les paquets avant le bridage).
/// Les plus gourmands d'abord ; à égalité, ordre alphabétique.
pub fn lignes(
    avant: &Cumuls,
    apres: &Cumuls,
    secondes: f64,
    connectees: &[String],
    limites: &BTreeMap<String, (u64, bool)>,
    mesures: &HashMap<String, u64>,
) -> Vec<Ligne> {
    let duree = if secondes.is_finite() && secondes > 0.05 { secondes } else { 1.0 };
    let par_seconde = |maintenant: u64, autrefois: u64| -> u64 {
        (maintenant.saturating_sub(autrefois) as f64 / duree) as u64
    };
    let mut resultat: Vec<Ligne> = apres
        .iter()
        .map(|(nom, (recus, envoyes))| {
            let (recus_avant, envoyes_avant) = avant.get(nom).copied().unwrap_or((0, 0));
            let limite = limites.get(nom).copied();
            let recu = match limite {
                Some((_, true)) => mesures.get(nom).copied().unwrap_or(0),
                _ => par_seconde(*recus, recus_avant),
            };
            Ligne { nom: nom.clone(), recu, envoye: par_seconde(*envoyes, envoyes_avant), limite }
        })
        .collect();
    // Programmes connectés ou limités qui n'ont encore rien échangé.
    let sans_trafic: BTreeSet<&String> =
        connectees.iter().chain(limites.keys()).filter(|nom| !apres.contains_key(*nom)).collect();
    for nom in sans_trafic {
        let limite = limites.get(nom).copied();
        let recu = match limite {
            Some((_, true)) => mesures.get(nom).copied().unwrap_or(0),
            _ => 0,
        };
        resultat.push(Ligne { nom: nom.clone(), recu, envoye: 0, limite });
    }
    resultat.sort_by(|a, b| {
        (b.recu + b.envoye).cmp(&(a.recu + a.envoye)).then_with(|| a.nom.cmp(&b.nom))
    });
    resultat
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cumuls(valeurs: &[(&str, u64, u64)]) -> Cumuls {
        valeurs.iter().map(|(n, r, e)| (n.to_string(), (*r, *e))).collect()
    }

    fn sans_limite() -> BTreeMap<String, (u64, bool)> {
        BTreeMap::new()
    }

    #[test]
    fn debits_et_ordre() {
        let avant = cumuls(&[("steam.exe", 1_000_000, 10_000), ("chrome.exe", 500, 500)]);
        let apres = cumuls(&[
            ("steam.exe", 5_000_000, 30_000),
            ("chrome.exe", 500, 500),
            ("lm studio.exe", 40_000_000, 0),
            ("alpha.exe", 0, 0),
        ]);
        let connectees = ["discord.exe".to_string(), "steam.exe".to_string(), "discord.exe".to_string()];
        let l = lignes(&avant, &apres, 2.0, &connectees, &sans_limite(), &HashMap::new());
        let noms: Vec<&str> = l.iter().map(|x| x.nom.as_str()).collect();
        assert_eq!(noms, ["lm studio.exe", "steam.exe", "alpha.exe", "chrome.exe", "discord.exe"]);
        assert_eq!((l[0].recu, l[0].envoye), (20_000_000, 0));
        assert_eq!((l[1].recu, l[1].envoye), (2_000_000, 10_000));
        assert_eq!((l[4].recu, l[4].envoye, l[4].limite), (0, 0, None));
    }

    #[test]
    fn programmes_limites() {
        let avant = cumuls(&[("steam.exe", 0, 0), ("pause.exe", 0, 0)]);
        let apres = cumuls(&[("steam.exe", 9_000_000, 2000), ("pause.exe", 3_000_000, 0)]);
        let limites: BTreeMap<String, (u64, bool)> = [
            ("steam.exe".to_string(), (2000, true)),
            ("jeu.exe".to_string(), (5000, true)),
            ("pause.exe".to_string(), (1000, false)),
        ]
        .into();
        let mesures: HashMap<String, u64> = [("steam.exe".to_string(), 1_990_000)].into();
        let l = lignes(&avant, &apres, 1.0, &[], &limites, &mesures);
        // Limite en pause : c'est le débit compté qui s'affiche.
        assert_eq!(l[0], Ligne { nom: "pause.exe".into(), recu: 3_000_000, envoye: 0, limite: Some((1000, false)) });
        // 9 Mo sont arrivés, mais seuls 1,99 Mo/s ont été laissés passer.
        assert_eq!(l[1], Ligne { nom: "steam.exe".into(), recu: 1_990_000, envoye: 2000, limite: Some((2000, true)) });
        assert_eq!(l[2], Ligne { nom: "jeu.exe".into(), recu: 0, envoye: 0, limite: Some((5000, true)) });
    }

    #[test]
    fn cas_tordus() {
        let apres = cumuls(&[("a.exe", 100, 100)]);
        // compteur revenu en arrière, durée nulle ou absurde : jamais de panique ni de débit fou
        let avant = cumuls(&[("a.exe", 5000, 5000)]);
        for secondes in [0.0, -3.0, f64::NAN, f64::INFINITY] {
            let l = lignes(&avant, &apres, secondes, &[], &sans_limite(), &HashMap::new());
            assert_eq!((l[0].recu, l[0].envoye), (0, 0));
        }
        let l = lignes(&Cumuls::new(), &apres, 0.0, &[], &sans_limite(), &HashMap::new());
        assert_eq!((l[0].recu, l[0].envoye), (100, 100));
        assert!(lignes(&Cumuls::new(), &Cumuls::new(), 1.0, &[], &sans_limite(), &HashMap::new()).is_empty());
    }
}
