//! Débits en direct : à partir de deux relevés des compteurs (octets reçus et
//! envoyés par programme depuis l'ouverture de la fenêtre), calcule les lignes
//! à afficher.

use std::collections::{BTreeMap, HashMap};

/// programme → (octets reçus, octets envoyés), cumulés
pub type Cumuls = HashMap<String, (u64, u64)>;

#[derive(Debug, PartialEq, Clone)]
pub struct Ligne {
    pub nom: String,
    /// octets par seconde
    pub recu: u64,
    pub envoye: u64,
    pub limite_ko: Option<u64>,
}

/// `mesures` : pour les programmes limités, le débit réellement laissé passer
/// (les compteurs, eux, voient les paquets avant le bridage).
/// Les plus gourmands d'abord ; à égalité, ordre alphabétique.
pub fn lignes(
    avant: &Cumuls,
    apres: &Cumuls,
    secondes: f64,
    limites: &BTreeMap<String, u64>,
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
            let limite_ko = limites.get(nom).copied();
            let recu = match limite_ko {
                Some(_) => mesures.get(nom).copied().unwrap_or(0),
                None => par_seconde(*recus, recus_avant),
            };
            Ligne { nom: nom.clone(), recu, envoye: par_seconde(*envoyes, envoyes_avant), limite_ko }
        })
        .collect();
    // Un programme limité reste affiché même s'il n'a encore rien échangé.
    for (nom, ko) in limites {
        if !apres.contains_key(nom) {
            resultat.push(Ligne {
                nom: nom.clone(),
                recu: mesures.get(nom).copied().unwrap_or(0),
                envoye: 0,
                limite_ko: Some(*ko),
            });
        }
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

    #[test]
    fn debits_et_ordre() {
        let avant = cumuls(&[("steam.exe", 1_000_000, 10_000), ("chrome.exe", 500, 500)]);
        let apres = cumuls(&[
            ("steam.exe", 5_000_000, 30_000),
            ("chrome.exe", 500, 500),
            ("lm studio.exe", 40_000_000, 0),
            ("alpha.exe", 0, 0),
        ]);
        let l = lignes(&avant, &apres, 2.0, &BTreeMap::new(), &HashMap::new());
        let noms: Vec<&str> = l.iter().map(|x| x.nom.as_str()).collect();
        assert_eq!(noms, ["lm studio.exe", "steam.exe", "alpha.exe", "chrome.exe"]);
        assert_eq!((l[0].recu, l[0].envoye), (20_000_000, 0));
        assert_eq!((l[1].recu, l[1].envoye), (2_000_000, 10_000));
        assert_eq!((l[3].recu, l[3].envoye, l[3].limite_ko), (0, 0, None));
    }

    #[test]
    fn programme_limite() {
        let avant = cumuls(&[("steam.exe", 0, 0)]);
        let apres = cumuls(&[("steam.exe", 9_000_000, 2000)]);
        let limites: BTreeMap<String, u64> =
            [("steam.exe".to_string(), 2000), ("jeu.exe".to_string(), 5000)].into();
        let mesures: HashMap<String, u64> = [("steam.exe".to_string(), 1_990_000)].into();
        let l = lignes(&avant, &apres, 1.0, &limites, &mesures);
        // 9 Mo sont arrivés, mais seuls 1,99 Mo/s ont été laissés passer.
        assert_eq!(l[0], Ligne { nom: "steam.exe".into(), recu: 1_990_000, envoye: 2000, limite_ko: Some(2000) });
        assert_eq!(l[1], Ligne { nom: "jeu.exe".into(), recu: 0, envoye: 0, limite_ko: Some(5000) });
    }

    #[test]
    fn cas_tordus() {
        let apres = cumuls(&[("a.exe", 100, 100)]);
        // compteur revenu en arrière, durée nulle ou absurde : jamais de panique ni de débit fou
        let avant = cumuls(&[("a.exe", 5000, 5000)]);
        for secondes in [0.0, -3.0, f64::NAN, f64::INFINITY] {
            let l = lignes(&avant, &apres, secondes, &BTreeMap::new(), &HashMap::new());
            assert_eq!((l[0].recu, l[0].envoye), (0, 0));
        }
        let l = lignes(&Cumuls::new(), &apres, 0.0, &BTreeMap::new(), &HashMap::new());
        assert_eq!((l[0].recu, l[0].envoye), (100, 100));
        assert!(lignes(&Cumuls::new(), &Cumuls::new(), 1.0, &BTreeMap::new(), &HashMap::new()).is_empty());
    }
}
