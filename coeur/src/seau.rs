//! Le « seau à jetons » : la règle qui tient un programme sous son débit.
//!
//! Chaque seconde, le seau reçoit `debit` jetons (un jeton = un octet). Un paquet
//! ne part que s'il reste des jetons ; sinon il attend dans une file. Quand la
//! file est pleine, les paquets en trop sont jetés : l'expéditeur (TCP) le
//! remarque et ralentit de lui-même.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Débit donné à un seau qu'on ne veut plus limiter : il se vide aussitôt.
pub const ILLIMITE: u64 = 1 << 50;

pub struct Seau<P> {
    debit: u64,
    /// Peut passer sous zéro : un gros paquet part d'un coup, puis on attend
    /// que la dette soit remboursée. Le débit moyen reste exact.
    jetons: f64,
    dernier: Instant,
    file: VecDeque<(usize, P)>,
    en_file: usize,
    fenetre_debut: Instant,
    fenetre_octets: u64,
    mesure: u64,
    passes: u64,
    jetes: u64,
}

impl<P> Seau<P> {
    pub fn nouveau(debit: u64, maintenant: Instant) -> Self {
        let mut s = Seau {
            debit: debit.max(1),
            jetons: 0.0,
            dernier: maintenant,
            file: VecDeque::new(),
            en_file: 0,
            fenetre_debut: maintenant,
            fenetre_octets: 0,
            mesure: 0,
            passes: 0,
            jetes: 0,
        };
        s.jetons = s.capacite();
        s
    }

    /// Réserve maximale : 50 ms de débit, au moins un paquet ordinaire.
    fn capacite(&self) -> f64 {
        (self.debit as f64 * 0.05).max(1500.0)
    }

    /// Taille maximale de la file : une seconde de débit, au moins 64 Ko.
    /// Plus elle est longue, moins on jette de paquets (donc moins de renvois
    /// inutiles par le serveur), au prix d'un peu de retard pour ce programme.
    fn plafond(&self) -> usize {
        self.debit.max(64_000).min(usize::MAX as u64) as usize
    }

    pub fn regler(&mut self, debit: u64) {
        self.debit = debit.max(1);
        self.jetons = self.jetons.min(self.capacite());
    }

    pub fn est_vide(&self) -> bool {
        self.file.is_empty()
    }

    /// Octets passés et octets jetés depuis la création.
    pub fn bilan(&self) -> (u64, u64) {
        (self.passes, self.jetes)
    }

    /// Met un paquet en attente. Rend `false` s'il a été jeté (file pleine).
    pub fn pousser(&mut self, taille: usize, paquet: P) -> bool {
        if !self.file.is_empty() && self.en_file + taille > self.plafond() {
            self.jetes += taille as u64;
            return false;
        }
        self.en_file += taille;
        self.file.push_back((taille, paquet));
        true
    }

    /// Met un paquet en attente sans jamais le jeter : pour un paquet qu'un
    /// premier seau a déjà retenu puis relâché (limite d'un programme, puis
    /// limite du PC entier).
    pub fn pousser_sans_jeter(&mut self, taille: usize, paquet: P) {
        self.en_file += taille;
        self.file.push_back((taille, paquet));
    }

    /// Sort, dans l'ordre d'arrivée, les paquets qui ont le droit de partir.
    pub fn tirer(&mut self, maintenant: Instant, sortie: &mut Vec<P>) {
        let ecoule = maintenant.saturating_duration_since(self.dernier);
        self.dernier = maintenant;
        self.jetons = (self.jetons + ecoule.as_secs_f64() * self.debit as f64).min(self.capacite());
        while self.jetons > 0.0 {
            let Some((taille, paquet)) = self.file.pop_front() else { break };
            self.en_file -= taille;
            self.jetons -= taille as f64;
            self.passes += taille as u64;
            self.fenetre_octets += taille as u64;
            sortie.push(paquet);
        }
        let fenetre = maintenant.saturating_duration_since(self.fenetre_debut);
        if fenetre >= Duration::from_secs(1) {
            self.mesure = (self.fenetre_octets as f64 / fenetre.as_secs_f64()) as u64;
            self.fenetre_debut = maintenant;
            self.fenetre_octets = 0;
        }
    }

    /// Sort tout ce qui attend, sans compter les jetons (à l'arrêt).
    pub fn vider(&mut self, sortie: &mut Vec<P>) {
        while let Some((taille, paquet)) = self.file.pop_front() {
            self.passes += taille as u64;
            sortie.push(paquet);
        }
        self.en_file = 0;
    }

    /// Débit constaté sur la dernière seconde, en octets par seconde.
    pub fn debit_mesure(&self, maintenant: Instant) -> u64 {
        if maintenant.saturating_duration_since(self.fenetre_debut) > Duration::from_millis(2500) {
            0
        } else {
            self.mesure
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fait arriver `taille` octets toutes les `pas_ms` pendant `duree_ms`.
    fn simuler(debit: u64, taille: usize, pas_ms: u64, duree_ms: u64) -> (Seau<u64>, Vec<u64>) {
        let depart = Instant::now();
        let mut s = Seau::nouveau(debit, depart);
        let mut sortis = Vec::new();
        let mut numero = 0u64;
        for ms in 0..duree_ms {
            let t = depart + Duration::from_millis(ms);
            if ms % pas_ms == 0 {
                s.pousser(taille, numero);
                numero += 1;
            }
            s.tirer(t, &mut sortis);
        }
        (s, sortis)
    }

    #[test]
    fn tient_le_debit_demande() {
        // 1,4 Mo/s qui arrivent, 100 Ko/s autorisés, pendant 10 secondes.
        let (s, sortis) = simuler(100_000, 1400, 1, 10_000);
        let (passes, jetes) = s.bilan();
        assert_eq!(passes, sortis.len() as u64 * 1400);
        assert!((990_000..=1_010_000).contains(&passes), "passé {passes}");
        assert!(jetes > 10_000_000, "jeté {jetes}");
    }

    #[test]
    fn plusieurs_debits() {
        for debit in [50_000u64, 250_000, 1_000_000, 5_000_000, 25_000_000] {
            // On envoie toujours plus que la limite : paquets de 60 Ko chaque milliseconde.
            let (s, _) = simuler(debit, 60_000, 1, 10_000);
            let passes = s.bilan().0 as f64;
            let voulu = debit as f64 * 10.0;
            // Écart toléré : 3 %, plus un paquet (le dernier part d'un bloc).
            assert!(
                (passes - voulu).abs() < voulu * 0.03 + 62_000.0,
                "débit {debit} : passé {passes}, voulu {voulu}"
            );
        }
    }

    #[test]
    fn ordre_conserve() {
        let (_, sortis) = simuler(200_000, 1000, 1, 3000);
        assert!(sortis.len() > 100);
        assert!(sortis.windows(2).all(|d| d[0] < d[1]));
    }

    #[test]
    fn sous_la_limite_rien_ne_change() {
        // 50 Ko/s qui arrivent, 1 Mo/s autorisés : tout passe, rien n'est jeté.
        let (s, sortis) = simuler(1_000_000, 500, 10, 5000);
        assert_eq!(sortis.len(), 500);
        assert_eq!(s.bilan(), (250_000, 0));
        assert!(s.est_vide());
    }

    #[test]
    fn file_bornee() {
        let depart = Instant::now();
        let mut s: Seau<()> = Seau::nouveau(100_000, depart);
        for _ in 0..10_000 {
            s.pousser(1500, ());
        }
        assert!(s.en_file <= 100_000 + 1500);
        // Un paquet plus gros que la file passe quand même si elle est vide.
        let mut s: Seau<()> = Seau::nouveau(10_000, depart);
        assert!(s.pousser(64_000, ()));
        assert!(!s.pousser(1, ()));
    }

    #[test]
    fn deux_etages() {
        // Un programme à 300 Ko/s derrière une limite du PC à 100 Ko/s : c'est la plus basse qui tient.
        let depart = Instant::now();
        let mut programme = Seau::nouveau(300_000, depart);
        let mut pc = Seau::nouveau(100_000, depart);
        let (mut entre_deux, mut sortis) = (Vec::new(), Vec::new());
        for ms in 0..10_000u64 {
            let t = depart + Duration::from_millis(ms);
            programme.pousser(1400, 1400usize);
            programme.tirer(t, &mut entre_deux);
            for taille in entre_deux.drain(..) {
                pc.pousser_sans_jeter(taille, taille);
            }
            pc.tirer(t, &mut sortis);
        }
        let total: usize = sortis.iter().sum();
        assert!((990_000..=1_010_000).contains(&total), "passé {total}");
        assert_eq!(pc.bilan().1, 0, "le second étage ne jette rien");
    }

    #[test]
    fn vider_rend_tout() {
        let depart = Instant::now();
        let mut s = Seau::nouveau(1000, depart);
        for i in 0..5 {
            s.pousser(1500, i);
        }
        let mut sortie = Vec::new();
        s.vider(&mut sortie);
        assert_eq!(sortie, vec![0, 1, 2, 3, 4]);
        assert!(s.est_vide());
        assert_eq!(s.en_file, 0);
    }

    #[test]
    fn changement_de_debit_et_mesure() {
        let depart = Instant::now();
        let mut s = Seau::nouveau(100_000, depart);
        let mut sortie = Vec::new();
        for ms in 0..4000u64 {
            let t = depart + Duration::from_millis(ms);
            if ms == 2000 {
                s.regler(400_000);
            }
            s.pousser(1400, ());
            s.tirer(t, &mut sortie);
            if ms == 1990 {
                let m = s.debit_mesure(t);
                assert!((90_000..=110_000).contains(&m), "mesure {m}");
            }
        }
        let fin = depart + Duration::from_millis(3999);
        let m = s.debit_mesure(fin);
        assert!((380_000..=420_000).contains(&m), "mesure {m}");
        assert_eq!(s.debit_mesure(fin + Duration::from_secs(5)), 0);
        // Rendu illimité, le seau se vide d'un coup.
        s.regler(ILLIMITE);
        sortie.clear();
        s.tirer(fin + Duration::from_millis(1), &mut sortie);
        assert!(s.est_vide());
    }
}
