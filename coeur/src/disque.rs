//! Ce qui pèse sur un disque : l'analyse d'un lecteur, dossier par dossier.
//!
//! L'analyse ne fait que lire. Elle ne suit jamais un lien (lien symbolique,
//! jonction, point de montage) : un dossier n'est compté qu'une fois, et elle ne
//! sort pas du lecteur demandé. Seuls les gros éléments sont gardés en mémoire ;
//! les petits sont additionnés.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde_json::{json, Value};

/// En dessous, un dossier n'est pas détaillé : seule sa taille est gardée.
pub const SEUIL: u64 = 32 * 1024 * 1024;
/// Nombre d'éléments gardés au plus par dossier détaillé, les plus gros d'abord.
pub const ENFANTS_MAX: usize = 60;
/// Les premiers sont toujours gardés ; les suivants seulement s'ils pèsent assez.
/// Sans cela, un disque plein de petits fichiers encombrerait la mémoire du moteur.
pub const TOUJOURS_GARDES: usize = 12;
pub const PETIT: u64 = 1024 * 1024;
/// Profondeur au-delà de laquelle l'analyse ne descend plus (chemins anormaux).
const PROFONDEUR_MAX: usize = 96;

/// Un dossier ou un fichier, avec ce qu'il pèse.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Noeud {
    pub nom: String,
    pub taille: u64,
    pub dossier: bool,
    /// Nombre de fichiers contenus, à tous les niveaux.
    pub fichiers: u64,
    /// Les plus gros éléments du dossier ; vide pour un dossier non détaillé.
    pub enfants: Vec<Noeud>,
    /// Les éléments non gardés : leur nombre et leur taille totale.
    pub autres: u64,
    pub taille_autres: u64,
    /// Éléments que Windows a refusé de laisser lire.
    pub illisibles: u64,
}

/// Où en est une analyse en cours, lu par un autre fil.
#[derive(Default)]
pub struct Avancement {
    pub fichiers: AtomicU64,
    pub octets: AtomicU64,
    /// Mis à vrai pour arrêter l'analyse au plus vite.
    pub arret: AtomicBool,
}

/// Vrai pour tout ce qui n'est pas un vrai dossier ou un vrai fichier à cet
/// endroit : lien symbolique, jonction, point de montage, fichier resté en ligne.
pub(crate) fn est_un_lien(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const POINT_D_ANALYSE: u32 = 0x400;
        meta.file_attributes() & POINT_D_ANALYSE != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Analyse un dossier et tout ce qu'il contient.
pub fn analyser(racine: &Path, nom: &str, avancement: &Avancement) -> Noeud {
    parcourir(racine, nom.to_string(), 0, avancement)
}

fn parcourir(chemin: &Path, nom: String, profondeur: usize, avancement: &Avancement) -> Noeud {
    let mut noeud = Noeud { nom, dossier: true, ..Noeud::default() };
    let Ok(lecture) = fs::read_dir(chemin) else {
        noeud.illisibles = 1;
        return noeud;
    };
    let mut enfants = Vec::new();
    for entree in lecture {
        if avancement.arret.load(Ordering::Relaxed) {
            break;
        }
        let Ok(entree) = entree else {
            noeud.illisibles += 1;
            continue;
        };
        // Les informations viennent de l'entrée elle-même : un lien n'est pas suivi.
        let Ok(meta) = entree.metadata() else {
            noeud.illisibles += 1;
            continue;
        };
        let nom = entree.file_name().to_string_lossy().into_owned();
        if meta.is_dir() {
            if est_un_lien(&meta) || profondeur >= PROFONDEUR_MAX {
                continue;
            }
            let enfant = parcourir(&entree.path(), nom, profondeur + 1, avancement);
            noeud.taille += enfant.taille;
            noeud.fichiers += enfant.fichiers;
            noeud.illisibles += enfant.illisibles;
            enfants.push(enfant);
        } else {
            // Un lien vers un fichier ne pèse rien ici : le fichier est compté là où il est.
            let taille = if est_un_lien(&meta) { 0 } else { meta.len() };
            noeud.taille += taille;
            noeud.fichiers += 1;
            avancement.fichiers.fetch_add(1, Ordering::Relaxed);
            avancement.octets.fetch_add(taille, Ordering::Relaxed);
            enfants.push(Noeud { nom, taille, fichiers: 1, ..Noeud::default() });
        }
    }
    // Un petit dossier n'est pas détaillé ; un gros garde ses plus gros éléments.
    if noeud.taille >= SEUIL || profondeur == 0 {
        enfants.sort_by(|a, b| b.taille.cmp(&a.taille).then_with(|| a.nom.cmp(&b.nom)));
        let gardes = enfants
            .iter()
            .take(ENFANTS_MAX)
            .enumerate()
            .take_while(|(rang, enfant)| *rang < TOUJOURS_GARDES || enfant.taille >= PETIT)
            .count();
        for enfant in enfants.drain(gardes..) {
            noeud.autres += 1;
            noeud.taille_autres += enfant.taille;
        }
        noeud.enfants = enfants;
    }
    noeud
}

impl Noeud {
    /// Le dossier désigné par une suite de noms depuis la racine de l'analyse.
    /// La page ne fournit que des noms : aucun chemin n'est lu sur le disque ici.
    pub fn trouver(&self, noms: &[String]) -> Option<&Noeud> {
        let mut noeud = self;
        for nom in noms {
            noeud = noeud.enfants.iter().find(|e| e.dossier && &e.nom == nom)?;
        }
        Some(noeud)
    }
}

/// Ce qu'est un élément, pour l'utilisateur, et le ton de son étiquette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ton {
    /// Appartient à Windows ou à un programme : pas de suppression à la main.
    Protege,
    /// Fichiers de l'utilisateur.
    Personnel,
    /// Peut souvent être allégé.
    Allegeable,
    Neutre,
}

impl Ton {
    fn nom(self) -> &'static str {
        match self {
            Ton::Protege => "protege",
            Ton::Personnel => "personnel",
            Ton::Allegeable => "allegeable",
            Ton::Neutre => "neutre",
        }
    }
}

/// Chemin ramené à une forme comparable : minuscules, séparateur `\`, sans `\` final.
pub fn normaliser(chemin: &str) -> String {
    chemin.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// `chemin` est-il `dossier` lui-même ou quelque chose qu'il contient ?
fn dans(chemin: &str, dossier: &str) -> bool {
    !dossier.is_empty() && (chemin == dossier || chemin.strip_prefix(dossier).is_some_and(|reste| reste.starts_with('\\')))
}

/// Les dossiers qui situent un élément : celui de Windows et le profil de l'utilisateur.
#[derive(Debug, Clone, Default)]
pub struct Reperes {
    /// `c:\windows`, normalisé.
    pub windows: String,
    /// `c:\users\cedric`, normalisé.
    pub profil: String,
}

impl Reperes {
    pub fn nouveau(windows: &str, profil: &str) -> Reperes {
        Reperes { windows: normaliser(windows), profil: normaliser(profil) }
    }

    /// Lecteur de Windows, sous la forme `c:`.
    fn lecteur_systeme(&self) -> &str {
        self.windows.get(..2).unwrap_or("")
    }

    /// Ce qu'est l'élément, en clair, quand Goulot le reconnaît.
    pub fn nature(&self, chemin: &str, dossier: bool) -> Option<(&'static str, Ton)> {
        let c = normaliser(chemin);
        let nom = c.rsplit('\\').next().unwrap_or("");
        let systeme = self.lecteur_systeme();
        let sous_systeme = |suite: &str| dans(&c, &format!("{systeme}{suite}"));
        let sous_profil = |suite: &str| dans(&c, &format!("{}{suite}", self.profil));
        if !dossier {
            return match nom {
                "pagefile.sys" | "swapfile.sys" => Some(("Mémoire d'appoint de Windows", Ton::Protege)),
                "hiberfil.sys" => Some(("Mise en veille prolongée de Windows", Ton::Protege)),
                _ if nom.ends_with(".vhdx") && (c.contains("\\wsl") || c.contains("\\packages\\") || c.contains("\\docker\\")) => {
                    Some(("Disque de WSL · grossit sans jamais rétrécir seul", Ton::Allegeable))
                }
                _ if nom.ends_with(".vhdx") || nom.ends_with(".vmdk") || nom.ends_with(".vdi") => {
                    Some(("Disque d'une machine virtuelle", Ton::Neutre))
                }
                _ if nom.ends_with(".gguf") || nom.ends_with(".safetensors") => Some(("Modèle d'IA", Ton::Allegeable)),
                _ if nom.ends_with(".iso") => Some(("Image de disque · souvent inutile après installation", Ton::Allegeable)),
                _ if dans(&c, &self.windows) => Some(("Fichier de Windows", Ton::Protege)),
                _ => None,
            };
        }
        if c == format!("{systeme}\\windows.old") {
            return Some(("Ancienne installation de Windows · voir Nettoyage", Ton::Allegeable));
        }
        if dans(&c, &self.windows) {
            return Some(("Windows", Ton::Protege));
        }
        if sous_systeme("\\program files") || sous_systeme("\\program files (x86)") {
            return Some(("Programmes installés · voir Programmes", Ton::Protege));
        }
        if sous_systeme("\\programdata") {
            return Some(("Données des programmes", Ton::Protege));
        }
        if nom == "$recycle.bin" {
            return Some(("Corbeille · voir Nettoyage", Ton::Allegeable));
        }
        if nom == "system volume information" {
            return Some(("Points de restauration de Windows", Ton::Protege));
        }
        if c.ends_with("\\.lmstudio\\models") || c.ends_with("\\.cache\\lm-studio\\models") || c.ends_with("\\.ollama\\models") {
            return Some(("Modèles d'IA · à trier dans leur logiciel", Ton::Allegeable));
        }
        if c.ends_with("\\steamapps\\common") || c.ends_with("\\steamapps") {
            return Some(("Jeux Steam · se désinstallent dans Steam", Ton::Allegeable));
        }
        if c.ends_with("\\.docker") || c.contains("\\docker\\wsl") {
            return Some(("Docker", Ton::Neutre));
        }
        if c == format!("{}\\downloads", self.profil) {
            return Some(("Téléchargements · souvent à trier", Ton::Allegeable));
        }
        if sous_profil("\\appdata") {
            let ton = if nom == "temp" || nom.contains("cache") { Ton::Allegeable } else { Ton::Protege };
            let texte = if ton == Ton::Allegeable { "Fichiers temporaires · voir Nettoyage" } else { "Données des programmes" };
            return Some((texte, ton));
        }
        for dossier_personnel in ["\\documents", "\\pictures", "\\videos", "\\music", "\\desktop"] {
            if sous_profil(dossier_personnel) {
                return Some(("Vos fichiers", Ton::Personnel));
            }
        }
        if c == format!("{systeme}\\users") || c == self.profil {
            return Some(("Dossiers des utilisateurs", Ton::Neutre));
        }
        None
    }

    /// Goulot peut-il proposer d'envoyer cet élément à la Corbeille ?
    /// Seulement ce qui appartient à l'utilisateur : son profil hors données des
    /// programmes, et les autres lecteurs hors dossiers de Windows. Jamais une racine.
    pub fn supprimable(&self, chemin: &str) -> bool {
        let c = normaliser(chemin);
        let morceaux: Vec<&str> = c.split('\\').collect();
        // Un lecteur (`d:`) puis au moins un nom ; rien de relatif, pas de partage réseau.
        let lecteur_valide = morceaux.first().is_some_and(|l| l.len() == 2 && l.ends_with(':') && l.as_bytes()[0].is_ascii_alphabetic());
        if !lecteur_valide || morceaux.len() < 2 || morceaux.iter().any(|m| m.is_empty() || *m == "." || *m == "..") {
            return false;
        }
        if morceaux.iter().any(|m| matches!(*m, "$recycle.bin" | "system volume information" | "windowsapps")) {
            return false;
        }
        if morceaux[0] == self.lecteur_systeme() {
            // Sur le lecteur de Windows : seulement à l'intérieur d'un dossier du profil.
            let Some(reste) = c.strip_prefix(&self.profil).and_then(|r| r.strip_prefix('\\')) else { return false };
            let premier = reste.split('\\').next().unwrap_or("");
            let interdit = matches!(premier, "appdata" | "application data" | "local settings") || premier.starts_with("ntuser");
            // Les dossiers eux-mêmes (Documents, Downloads…) restent ; on jette ce qu'ils contiennent.
            return !interdit && reste.contains('\\');
        }
        !matches!(morceaux[1], "windows" | "program files" | "program files (x86)" | "programdata" | "users" | "pagefile.sys" | "hiberfil.sys" | "swapfile.sys")
    }

    /// Le contenu d'un dossier, prêt pour la page. `chemin` : le chemin complet du dossier.
    pub fn decrire(&self, noeud: &Noeud, chemin: &str) -> Value {
        let enfants: Vec<Value> = noeud
            .enfants
            .iter()
            .map(|enfant| {
                let complet = format!("{}\\{}", chemin.trim_end_matches('\\'), enfant.nom);
                let nature = self.nature(&complet, enfant.dossier);
                json!({
                    "nom": enfant.nom,
                    "taille": enfant.taille,
                    "dossier": enfant.dossier,
                    "fichiers": enfant.fichiers,
                    // Un petit dossier n'a pas été détaillé : on ne peut pas y entrer.
                    "ouvrable": enfant.dossier && (!enfant.enfants.is_empty() || enfant.autres > 0),
                    "nature": nature.map(|(texte, _)| texte),
                    "ton": nature.map_or("neutre", |(_, ton)| ton.nom()),
                    "supprimable": self.supprimable(&complet),
                    "chemin": complet,
                })
            })
            .collect();
        json!({
            "chemin": chemin,
            "taille": noeud.taille,
            "fichiers": noeud.fichiers,
            "autres": noeud.autres,
            "taille_autres": noeud.taille_autres,
            "illisibles": noeud.illisibles,
            "enfants": enfants,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{create_dir_all, write};

    fn dossier_d_essai(nom: &str) -> std::path::PathBuf {
        let dossier = std::env::temp_dir().join(format!("goulot-disque-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dossier);
        create_dir_all(&dossier).unwrap();
        dossier
    }

    fn reperes() -> Reperes {
        Reperes::nouveau("C:\\Windows", "C:\\Users\\Cedric")
    }

    #[test]
    fn les_tailles_s_additionnent_du_plus_gros_au_plus_petit() {
        let racine = dossier_d_essai("tailles");
        create_dir_all(racine.join("jeux/wow")).unwrap();
        write(racine.join("jeux/wow/donnees.bin"), vec![0u8; 5000]).unwrap();
        write(racine.join("jeux/notes.txt"), vec![0u8; 100]).unwrap();
        write(racine.join("petit.txt"), vec![0u8; 10]).unwrap();
        let avancement = Avancement::default();
        let arbre = analyser(&racine, "C:", &avancement);
        assert_eq!((arbre.taille, arbre.fichiers), (5110, 3));
        assert_eq!(avancement.fichiers.load(Ordering::Relaxed), 3);
        assert_eq!(avancement.octets.load(Ordering::Relaxed), 5110);
        // La racine est toujours détaillée, du plus gros au plus petit.
        let noms: Vec<&str> = arbre.enfants.iter().map(|e| e.nom.as_str()).collect();
        assert_eq!(noms, ["jeux", "petit.txt"]);
        // Un dossier sous le seuil garde sa taille, pas son détail.
        assert_eq!((arbre.enfants[0].taille, arbre.enfants[0].enfants.len()), (5100, 0));
        let _ = fs::remove_dir_all(&racine);
    }

    #[cfg(unix)]
    #[test]
    fn un_lien_n_est_jamais_suivi() {
        let racine = dossier_d_essai("liens");
        let ailleurs = dossier_d_essai("ailleurs");
        write(ailleurs.join("gros.bin"), vec![0u8; 9000]).unwrap();
        write(racine.join("vrai.bin"), vec![0u8; 40]).unwrap();
        std::os::unix::fs::symlink(&ailleurs, racine.join("lien-dossier")).unwrap();
        std::os::unix::fs::symlink(ailleurs.join("gros.bin"), racine.join("lien-fichier")).unwrap();
        let arbre = analyser(&racine, "C:", &Avancement::default());
        // Le dossier lié n'est pas parcouru ; le fichier lié ne pèse rien ici.
        assert_eq!(arbre.taille, 40);
        assert!(arbre.enfants.iter().all(|e| e.nom != "lien-dossier" || !e.dossier));
        let _ = fs::remove_dir_all(&racine);
        let _ = fs::remove_dir_all(&ailleurs);
    }

    #[test]
    fn un_gros_dossier_ne_garde_que_ses_plus_gros_elements() {
        let racine = dossier_d_essai("nombreux");
        for i in 0..TOUJOURS_GARDES + 15 {
            write(racine.join(format!("f{i:03}.bin")), vec![0u8; 10 + i]).unwrap();
        }
        // Deux gros fichiers passent devant et sont gardés avec les douze premiers.
        write(racine.join("gros1.bin"), vec![0u8; PETIT as usize + 5]).unwrap();
        write(racine.join("gros2.bin"), vec![0u8; PETIT as usize]).unwrap();
        let arbre = analyser(&racine, "C:", &Avancement::default());
        assert_eq!(arbre.enfants.len(), TOUJOURS_GARDES);
        assert_eq!(arbre.enfants[0].nom, "gros1.bin");
        assert_eq!(arbre.autres, 17);
        // Les dix-sept plus petits : 10 à 26 octets.
        assert_eq!(arbre.taille_autres, (10..27).sum::<u64>());
        assert_eq!(arbre.enfants.iter().map(|e| e.taille).sum::<u64>() + arbre.taille_autres, arbre.taille);
        let _ = fs::remove_dir_all(&racine);
    }

    #[test]
    fn l_arret_est_entendu_et_un_dossier_absent_ne_casse_rien() {
        let racine = dossier_d_essai("arret");
        write(racine.join("a.bin"), vec![0u8; 10]).unwrap();
        let avancement = Avancement::default();
        avancement.arret.store(true, Ordering::Relaxed);
        assert_eq!(analyser(&racine, "C:", &avancement).fichiers, 0);
        let absent = analyser(&racine.join("absent"), "C:", &Avancement::default());
        assert_eq!((absent.taille, absent.illisibles), (0, 1));
        let _ = fs::remove_dir_all(&racine);
    }

    fn arbre_d_essai() -> Noeud {
        let fichier = |nom: &str, taille| Noeud { nom: nom.into(), taille, fichiers: 1, ..Noeud::default() };
        let dossier = |nom: &str, enfants: Vec<Noeud>| Noeud {
            nom: nom.into(),
            dossier: true,
            taille: enfants.iter().map(|e| e.taille).sum(),
            fichiers: enfants.iter().map(|e| e.fichiers).sum(),
            enfants,
            ..Noeud::default()
        };
        dossier(
            "C:",
            vec![
                dossier("Users", vec![dossier("Cedric", vec![dossier("Downloads", vec![fichier("jeu.iso", 900)]), fichier("NTUSER.DAT", 5)])]),
                dossier("Windows", vec![fichier("explorer.exe", 50)]),
                fichier("pagefile.sys", 700),
            ],
        )
    }

    #[test]
    fn on_ne_trouve_que_des_dossiers_de_l_analyse() {
        let arbre = arbre_d_essai();
        let noms = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(arbre.trouver(&noms(&["Users", "Cedric", "Downloads"])).map(|n| n.taille), Some(900));
        assert_eq!(arbre.trouver(&[]).map(|n| n.nom.as_str()), Some("C:"));
        // Ni un fichier, ni un nom inventé, ni une remontée.
        assert!(arbre.trouver(&noms(&["pagefile.sys"])).is_none());
        assert!(arbre.trouver(&noms(&["Users", ".."])).is_none());
        assert!(arbre.trouver(&noms(&["Users", "Autre"])).is_none());
    }

    #[test]
    fn goulot_reconnait_ce_qu_il_voit() {
        let r = reperes();
        let nature = |chemin: &str, dossier| r.nature(chemin, dossier).map(|(texte, ton)| (texte.split(" · ").next().unwrap(), ton));
        assert_eq!(nature("C:\\Windows", true), Some(("Windows", Ton::Protege)));
        assert_eq!(nature("C:\\Windows\\System32\\drivers", true), Some(("Windows", Ton::Protege)));
        assert_eq!(nature("C:\\Windows.old", true), Some(("Ancienne installation de Windows", Ton::Allegeable)));
        assert_eq!(nature("C:\\pagefile.sys", false), Some(("Mémoire d'appoint de Windows", Ton::Protege)));
        assert_eq!(nature("C:\\Users\\Cedric\\.lmstudio\\models", true), Some(("Modèles d'IA", Ton::Allegeable)));
        assert_eq!(nature("C:\\Users\\Cedric\\AppData\\Local\\Packages\\Ubuntu\\LocalState\\ext4.vhdx", false), Some(("Disque de WSL", Ton::Allegeable)));
        assert_eq!(nature("C:\\Users\\Cedric\\Downloads", true), Some(("Téléchargements", Ton::Allegeable)));
        assert_eq!(nature("C:\\Users\\Cedric\\AppData\\Local\\Temp", true), Some(("Fichiers temporaires", Ton::Allegeable)));
        assert_eq!(nature("C:\\Users\\Cedric\\AppData\\Roaming\\Discord", true), Some(("Données des programmes", Ton::Protege)));
        assert_eq!(nature("C:\\Users\\Cedric\\Videos\\FPV", true), Some(("Vos fichiers", Ton::Personnel)));
        assert_eq!(nature("D:\\SteamLibrary\\steamapps\\common", true), Some(("Jeux Steam", Ton::Allegeable)));
        assert_eq!(nature("C:\\Program Files\\Goulot", true), Some(("Programmes installés", Ton::Protege)));
        assert_eq!(nature("D:\\Films", true), None);
        // « Windowsette » n'est pas dans « Windows ».
        assert_eq!(nature("C:\\Windowsette", true), None);
    }

    #[test]
    fn seul_ce_qui_appartient_a_l_utilisateur_peut_partir_a_la_corbeille() {
        let r = reperes();
        for oui in [
            "C:\\Users\\Cedric\\Downloads\\jeu.iso",
            "C:\\Users\\Cedric\\Videos\\FPV",
            "C:/Users/Cedric/.lmstudio/models/qwen.gguf",
            "D:\\Films",
            "D:\\SteamLibrary\\steamapps\\common\\Palworld",
        ] {
            assert!(r.supprimable(oui), "{oui}");
        }
        for non in [
            "C:\\",
            "C:",
            "D:\\",
            "C:\\Windows\\System32",
            "C:\\Program Files\\Goulot",
            "C:\\ProgramData\\NVIDIA",
            "C:\\pagefile.sys",
            "C:\\Users\\Cedric",
            "C:\\Users\\Cedric\\Downloads",
            "C:\\Users\\Cedric\\AppData\\Local\\Temp\\x",
            "C:\\Users\\Cedric\\NTUSER.DAT",
            "C:\\Users\\Autre\\Documents\\x",
            "C:\\Users\\Cedric\\Downloads\\..\\..\\..\\Windows\\System32",
            "D:\\Windows\\System32",
            "D:\\$RECYCLE.BIN\\S-1-5",
            "D:\\System Volume Information",
            "\\\\serveur\\partage\\x",
            "Downloads\\jeu.iso",
            "",
        ] {
            assert!(!r.supprimable(non), "{non}");
        }
    }

    #[test]
    fn la_description_donne_a_la_page_ce_qu_elle_affiche() {
        let arbre = arbre_d_essai();
        let d = reperes().decrire(&arbre, "C:");
        assert_eq!(d["taille"], 1655);
        let enfants = d["enfants"].as_array().unwrap();
        assert_eq!(enfants[1]["chemin"], "C:\\Windows");
        assert_eq!((enfants[1]["ton"].as_str(), enfants[1]["supprimable"].as_bool()), (Some("protege"), Some(false)));
        assert_eq!(enfants[1]["ouvrable"], true);
        assert_eq!(enfants[2]["nature"], "Mémoire d'appoint de Windows");
        let cedric = arbre.trouver(&["Users".to_string(), "Cedric".to_string()]).unwrap();
        let d = reperes().decrire(cedric, "C:\\Users\\Cedric");
        let telechargements = &d["enfants"].as_array().unwrap()[0];
        assert_eq!(telechargements["chemin"], "C:\\Users\\Cedric\\Downloads");
        // Le dossier Downloads reste ; son contenu peut partir.
        assert_eq!(telechargements["supprimable"], false);
    }
}
