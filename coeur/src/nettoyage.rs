//! Vider un dossier de fichiers temporaires : le mesurer, montrer ce qui
//! partirait, puis l'effacer.
//!
//! Ce module tourne dans la fenêtre, donc sans droits administrateur : il ne
//! peut effacer que ce que l'utilisateur peut effacer lui-même. Il ne suit
//! jamais un lien et n'en efface aucun, ne touche pas au dossier lui-même, et
//! laisse sans insister tout fichier en cours d'utilisation.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use crate::disque::est_un_lien;

/// Profondeur au-delà de laquelle on ne descend plus.
const PROFONDEUR_MAX: usize = 64;

/// Ce qu'un passage a compté, ou effacé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bilan {
    pub fichiers: u64,
    pub octets: u64,
    /// Fichiers laissés en place : en cours d'utilisation, ou refusés par Windows.
    pub refus: u64,
}

impl Bilan {
    pub fn ajouter(&mut self, autre: Bilan) {
        self.fichiers += autre.fichiers;
        self.octets += autre.octets;
        self.refus += autre.refus;
    }
}

/// Assez vieux pour partir ? Sans âge demandé, tout l'est. Une date illisible
/// ou dans le futur fait garder le fichier. C'est la plus récente des dates de
/// création et de modification qui compte : un fichier tout juste extrait d'une
/// archive porte une vieille date de modification, mais il vient d'arriver.
fn assez_vieux(meta: &fs::Metadata, age: Option<Duration>, maintenant: SystemTime) -> bool {
    let Some(age) = age else { return true };
    let Ok(modifie) = meta.modified() else { return false };
    // La date de création n'existe pas sur tous les systèmes de fichiers.
    let date = meta.created().map_or(modifie, |cree| cree.max(modifie));
    maintenant.duration_since(date).is_ok_and(|ecoule| ecoule >= age)
}

/// Le dossier de départ est-il sûr à parcourir ? Il doit être désigné par son
/// chemin complet, à deux noms au moins de la racine (jamais un lecteur entier
/// ni un dossier de premier niveau), et ne pas être lui-même un lien.
fn depart_sur(dossier: &Path) -> bool {
    use std::path::Component;
    let noms = dossier.components().filter(|c| matches!(c, Component::Normal(_))).count();
    let sans_detour = dossier.components().all(|c| !matches!(c, Component::ParentDir | Component::CurDir));
    dossier.is_absolute() && sans_detour && noms >= 2 && fs::symlink_metadata(dossier).is_ok_and(|meta| meta.is_dir() && !est_un_lien(&meta))
}

fn parcourir(dossier: &Path, age: Option<Duration>, maintenant: SystemTime, profondeur: usize, sur: &mut dyn FnMut(&Path, u64) -> bool, bilan: &mut Bilan, effacer: bool) {
    if profondeur == 0 && !depart_sur(dossier) {
        return;
    }
    let Ok(lecture) = fs::read_dir(dossier) else { return };
    for entree in lecture.flatten() {
        let Ok(meta) = entree.metadata() else { continue };
        // Un lien n'est ni suivi, ni compté, ni effacé.
        if est_un_lien(&meta) {
            continue;
        }
        let chemin = entree.path();
        if meta.is_dir() {
            if profondeur >= PROFONDEUR_MAX {
                continue;
            }
            parcourir(&chemin, age, maintenant, profondeur + 1, sur, bilan, effacer);
            // Un sous-dossier vidé part aussi ; Windows refuse s'il n'est pas vide.
            if effacer && assez_vieux(&meta, age, maintenant) {
                let _ = fs::remove_dir(&chemin);
            }
        } else if assez_vieux(&meta, age, maintenant) && sur(&chemin, meta.len()) {
            if !effacer || fs::remove_file(&chemin).is_ok() {
                bilan.fichiers += 1;
                bilan.octets += meta.len();
            } else {
                bilan.refus += 1;
            }
        }
    }
}

/// Ce que pèse le contenu d'un dossier ; `age` : seulement les fichiers au moins aussi vieux.
pub fn mesurer(dossier: &Path, age: Option<Duration>) -> Bilan {
    passage(dossier, age, SystemTime::now(), false)
}

fn passage(dossier: &Path, age: Option<Duration>, maintenant: SystemTime, effacer: bool) -> Bilan {
    let mut bilan = Bilan::default();
    parcourir(dossier, age, maintenant, 0, &mut |_, _| true, &mut bilan, effacer);
    bilan
}

/// Les plus gros fichiers qui partiraient, avec leur taille, du plus gros au plus petit.
pub fn plus_gros(dossier: &Path, age: Option<Duration>, combien: usize) -> Vec<(String, u64)> {
    let mut trouves: Vec<(String, u64)> = Vec::new();
    let mut bilan = Bilan::default();
    parcourir(
        dossier,
        age,
        SystemTime::now(),
        0,
        &mut |chemin, taille| {
            // Tout est gardé, puis élagué de temps en temps : la mémoire reste bornée.
            trouves.push((chemin.to_string_lossy().into_owned(), taille));
            if trouves.len() >= combien.saturating_mul(8).max(64) {
                trouves.sort_by_key(|trouve| std::cmp::Reverse(trouve.1));
                trouves.truncate(combien);
            }
            true
        },
        &mut bilan,
        false,
    );
    trouves.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    trouves.truncate(combien);
    trouves
}

/// Efface le contenu d'un dossier, pas le dossier lui-même.
pub fn vider(dossier: &Path, age: Option<Duration>) -> Bilan {
    passage(dossier, age, SystemTime::now(), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{create_dir_all, write, File};

    fn dossier_d_essai(nom: &str) -> std::path::PathBuf {
        let dossier = std::env::temp_dir().join(format!("goulot-nettoyage-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dossier);
        create_dir_all(&dossier).unwrap();
        dossier
    }

    /// Pose la date de modification d'un fichier.
    fn dater(chemin: &Path, date: SystemTime) {
        File::options().write(true).open(chemin).unwrap().set_modified(date).unwrap();
    }

    #[test]
    fn mesurer_puis_vider_donnent_le_meme_compte() {
        let racine = dossier_d_essai("compte");
        create_dir_all(racine.join("a/b")).unwrap();
        write(racine.join("un.tmp"), vec![0u8; 100]).unwrap();
        write(racine.join("a/deux.tmp"), vec![0u8; 250]).unwrap();
        write(racine.join("a/b/trois.tmp"), vec![0u8; 7]).unwrap();
        let attendu = Bilan { fichiers: 3, octets: 357, refus: 0 };
        assert_eq!(mesurer(&racine, None), attendu);
        assert_eq!(vider(&racine, None), attendu);
        // Le dossier reste, vide ; ses sous-dossiers vidés sont partis.
        assert!(racine.is_dir());
        assert_eq!(fs::read_dir(&racine).unwrap().count(), 0);
        assert_eq!(mesurer(&racine, None), Bilan::default());
        let _ = fs::remove_dir_all(&racine);
    }

    #[test]
    fn un_fichier_recent_est_garde_quand_un_age_est_demande() {
        let racine = dossier_d_essai("age");
        create_dir_all(racine.join("en-cours")).unwrap();
        write(racine.join("vieux.tmp"), vec![0u8; 40]).unwrap();
        write(racine.join("recent.tmp"), vec![0u8; 60]).unwrap();
        write(racine.join("futur.tmp"), vec![0u8; 9]).unwrap();
        write(racine.join("en-cours/installe.tmp"), vec![0u8; 5]).unwrap();
        // L'essai se place deux jours plus tard : « vieux » a alors deux jours,
        // les autres ont été touchés depuis, et « futur » porte une date à venir.
        let jour = Duration::from_secs(24 * 3600);
        let plus_tard = SystemTime::now() + 2 * jour;
        dater(&racine.join("recent.tmp"), plus_tard - Duration::from_secs(3600));
        dater(&racine.join("en-cours/installe.tmp"), plus_tard - Duration::from_secs(60));
        dater(&racine.join("futur.tmp"), plus_tard + 10 * jour);
        assert_eq!(passage(&racine, Some(jour), plus_tard, false), Bilan { fichiers: 1, octets: 40, refus: 0 });
        assert_eq!(passage(&racine, Some(jour), plus_tard, true).fichiers, 1);
        assert!(!racine.join("vieux.tmp").exists());
        assert!(racine.join("recent.tmp").exists() && racine.join("futur.tmp").exists());
        // Le dossier d'un programme en cours de travail n'est pas retiré.
        assert!(racine.join("en-cours/installe.tmp").exists());
        let _ = fs::remove_dir_all(&racine);
    }

    #[test]
    fn un_fichier_tout_juste_pose_reste_meme_avec_une_vieille_date() {
        // Extrait d'une archive à l'instant : sa date de modification est ancienne, pas sa création.
        let racine = dossier_d_essai("extrait");
        write(racine.join("extrait.tmp"), vec![0u8; 12]).unwrap();
        dater(&racine.join("extrait.tmp"), SystemTime::now() - Duration::from_secs(3 * 24 * 3600));
        let un_jour = Some(Duration::from_secs(24 * 3600));
        // Là où le disque ne note pas la date de création, seule la modification compte.
        let attendu = if fs::metadata(racine.join("extrait.tmp")).unwrap().created().is_ok() { 0 } else { 1 };
        assert_eq!(mesurer(&racine, un_jour).fichiers, attendu);
        let _ = fs::remove_dir_all(&racine);
    }

    #[test]
    fn un_depart_douteux_n_est_pas_parcouru() {
        // Ni chemin relatif, ni racine, ni dossier de premier niveau : rien n'est lu, rien n'est effacé.
        for douteux in ["", ".", "relatif/dossier", "/", "/tmp", "/tmp/../tmp/x"] {
            assert!(!depart_sur(Path::new(douteux)), "{douteux}");
            assert_eq!(mesurer(Path::new(douteux), None), Bilan::default(), "{douteux}");
        }
        let racine = dossier_d_essai("depart");
        assert!(depart_sur(&racine));
        write(racine.join("fichier.tmp"), b"x").unwrap();
        assert!(!depart_sur(&racine.join("fichier.tmp")));
        let _ = fs::remove_dir_all(&racine);
    }

    #[cfg(unix)]
    #[test]
    fn un_dossier_de_depart_qui_est_un_lien_n_est_pas_suivi() {
        let hote = dossier_d_essai("hote");
        let precieux = dossier_d_essai("cible");
        write(precieux.join("document.txt"), vec![0u8; 77]).unwrap();
        std::os::unix::fs::symlink(&precieux, hote.join("temp")).unwrap();
        assert_eq!(mesurer(&hote.join("temp"), None), Bilan::default());
        assert_eq!(vider(&hote.join("temp"), None), Bilan::default());
        assert!(plus_gros(&hote.join("temp"), None, 5).is_empty());
        assert!(precieux.join("document.txt").exists());
        let _ = fs::remove_dir_all(&hote);
        let _ = fs::remove_dir_all(&precieux);
    }

    #[cfg(unix)]
    #[test]
    fn un_lien_n_est_ni_suivi_ni_efface() {
        let racine = dossier_d_essai("liens");
        let precieux = dossier_d_essai("precieux");
        write(precieux.join("photos.zip"), vec![0u8; 900]).unwrap();
        write(racine.join("vrai.tmp"), vec![0u8; 10]).unwrap();
        std::os::unix::fs::symlink(&precieux, racine.join("piege")).unwrap();
        std::os::unix::fs::symlink(precieux.join("photos.zip"), racine.join("piege.zip")).unwrap();
        assert_eq!(mesurer(&racine, None), Bilan { fichiers: 1, octets: 10, refus: 0 });
        assert_eq!(vider(&racine, None).fichiers, 1);
        // Rien n'a bougé de l'autre côté des liens, et les liens sont toujours là.
        assert!(precieux.join("photos.zip").exists());
        assert!(racine.join("piege").symlink_metadata().is_ok());
        assert!(racine.join("piege.zip").symlink_metadata().is_ok());
        let _ = fs::remove_dir_all(&racine);
        let _ = fs::remove_dir_all(&precieux);
    }

    #[cfg(unix)]
    #[test]
    fn un_fichier_refuse_est_compte_a_part() {
        use std::os::unix::fs::PermissionsExt;
        let racine = dossier_d_essai("refus");
        create_dir_all(racine.join("verrou")).unwrap();
        write(racine.join("verrou/garde.tmp"), vec![0u8; 30]).unwrap();
        write(racine.join("libre.tmp"), vec![0u8; 20]).unwrap();
        fs::set_permissions(racine.join("verrou"), fs::Permissions::from_mode(0o555)).unwrap();
        let bilan = vider(&racine, None);
        let _ = fs::set_permissions(racine.join("verrou"), fs::Permissions::from_mode(0o755));
        // En administrateur (essais en conteneur), rien n'est refusé : on vérifie alors seulement le total.
        assert_eq!(bilan.fichiers + bilan.refus, 2);
        assert_eq!(bilan.refus == 0, !racine.join("verrou/garde.tmp").exists());
        let _ = fs::remove_dir_all(&racine);
    }

    #[test]
    fn les_plus_gros_viennent_d_abord_et_un_dossier_absent_ne_casse_rien() {
        let racine = dossier_d_essai("gros");
        for (nom, taille) in [("a.tmp", 5), ("b.tmp", 500), ("c.tmp", 50), ("d.tmp", 5000)] {
            write(racine.join(nom), vec![0u8; taille]).unwrap();
        }
        let gros = plus_gros(&racine, None, 2);
        let noms: Vec<(&str, u64)> = gros.iter().map(|(chemin, taille)| (chemin.rsplit(['/', '\\']).next().unwrap(), *taille)).collect();
        assert_eq!(noms, [("d.tmp", 5000), ("b.tmp", 500)]);
        // Lister n'efface rien.
        assert_eq!(mesurer(&racine, None).fichiers, 4);
        // Au-delà de quelques centaines de fichiers, les plus gros restent les bons.
        for rang in 0..700u64 {
            write(racine.join(format!("n{rang}.tmp")), vec![0u8; ((rang * 37) % 691) as usize]).unwrap();
        }
        let tailles: Vec<u64> = plus_gros(&racine, None, 3).iter().map(|(_, taille)| *taille).collect();
        assert_eq!(tailles, [5000, 690, 689]);
        let absent = racine.join("absent");
        assert_eq!(mesurer(&absent, None), Bilan::default());
        assert_eq!(vider(&absent, None), Bilan::default());
        assert!(plus_gros(&absent, None, 5).is_empty());
        let _ = fs::remove_dir_all(&racine);
    }
}
