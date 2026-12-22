//! Le disque, vu par le moteur : lui seul peut tout lire. Il analyse un
//! lecteur en arrière-plan et mesure les fichiers temporaires de Windows.
//!
//! Le moteur ne fait ici que lire et compter. Il n'efface jamais rien : ce qui
//! peut l'être l'est par la fenêtre, sans droits administrateur.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use goulot_coeur::disque::{self, Avancement, Noeud, Reperes};
use goulot_coeur::nettoyage;
use serde_json::{json, Value};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};

use super::large;

/// Type d'un disque fixe, d'après `GetDriveTypeW`.
const DISQUE_FIXE: u32 = 3;

#[derive(Default)]
struct Etat {
    /// Lecteur analysé ou en cours d'analyse, sous la forme `C:`.
    lecteur: String,
    arbre: Option<Noeud>,
    en_cours: bool,
    avancement: Arc<Avancement>,
    /// Durée de la dernière analyse, en secondes, et moment où elle s'est finie.
    duree: Option<f64>,
    date: Option<u64>,
    /// Tailles des fichiers temporaires de Windows, une fois mesurées.
    systeme: Option<Value>,
    systeme_en_cours: bool,
}

#[derive(Clone, Default)]
pub struct Disques(Arc<Mutex<Etat>>);

fn maintenant() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Le dossier de Windows, par Windows lui-même et non par une variable d'environnement.
fn dossier_windows() -> String {
    let mut tampon = [0u16; 300];
    let n = unsafe { GetWindowsDirectoryW(tampon.as_mut_ptr(), tampon.len() as u32) } as usize;
    if n == 0 || n >= tampon.len() {
        return "C:\\Windows".to_string();
    }
    String::from_utf16_lossy(&tampon[..n])
}

fn reperes() -> Reperes {
    // Le profil ne sert ici qu'aux étiquettes : la fenêtre revérifie avant toute suppression.
    Reperes::nouveau(&dossier_windows(), &std::env::var("USERPROFILE").unwrap_or_default())
}

/// `c:` ou `C:` → `C:`, si c'est un disque fixe de ce PC.
fn lecteur_valide(lecteur: &str) -> Option<String> {
    let octets = lecteur.as_bytes();
    if octets.len() != 2 || !octets[0].is_ascii_alphabetic() || octets[1] != b':' {
        return None;
    }
    let lecteur = lecteur.to_ascii_uppercase();
    let fixe = unsafe { GetDriveTypeW(large(&format!("{lecteur}\\")).as_ptr()) } == DISQUE_FIXE;
    fixe.then_some(lecteur)
}

/// Les disques fixes du PC, avec leur taille et leur place libre.
fn lecteurs() -> Vec<Value> {
    let presents = unsafe { GetLogicalDrives() };
    let systeme = dossier_windows().get(..2).unwrap_or("C:").to_ascii_uppercase();
    (0..26u8)
        .filter(|rang| presents & (1 << rang) != 0)
        .filter_map(|rang| lecteur_valide(&format!("{}:", (b'A' + rang) as char)))
        .filter_map(|lecteur| {
            let (mut libre, mut total) = (0u64, 0u64);
            let lu = unsafe { GetDiskFreeSpaceExW(large(&format!("{lecteur}\\")).as_ptr(), std::ptr::null_mut(), &mut total, &mut libre) };
            (lu != 0 && total > 0).then(|| json!({ "lecteur": lecteur, "total": total, "libre": libre, "systeme": lecteur == systeme }))
        })
        .collect()
}

impl Disques {
    fn etat(&self) -> MutexGuard<'_, Etat> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Lance l'analyse d'un lecteur, dans un fil à part et à basse priorité.
    pub fn analyser(&self, lecteur: &str) -> Result<(), String> {
        let lecteur = lecteur_valide(lecteur).ok_or("Ce lecteur n'est pas un disque de ce PC.")?;
        let avancement = Arc::new(Avancement::default());
        {
            let mut etat = self.etat();
            if etat.en_cours {
                return Err("Une analyse est déjà en cours.".to_string());
            }
            etat.en_cours = true;
            etat.arbre = None;
            etat.lecteur = lecteur.clone();
            etat.avancement = avancement.clone();
        }
        let partage = self.clone();
        let lance = std::thread::Builder::new().stack_size(16 << 20).spawn(move || {
            // Priorité d'arrière-plan : l'analyse ne gêne ni un jeu ni un téléchargement.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
            let depart = Instant::now();
            let arbre = disque::analyser(Path::new(&format!("{lecteur}\\")), &lecteur, &avancement);
            let mut etat = partage.etat();
            etat.en_cours = false;
            // Une analyse arrêtée en route est incomplète : elle n'est pas gardée.
            if !avancement.arret.load(Ordering::Relaxed) {
                etat.arbre = Some(arbre);
                etat.duree = Some(depart.elapsed().as_secs_f64());
                etat.date = Some(maintenant());
            }
        });
        if lance.is_err() {
            self.etat().en_cours = false;
            return Err("Goulot n'a pas pu lancer l'analyse.".to_string());
        }
        Ok(())
    }

    /// Où en est l'analyse, et le contenu du dossier désigné par ses noms.
    pub fn decrire(&self, noms: &[String]) -> Value {
        let etat = self.etat();
        let dossier = etat.arbre.as_ref().and_then(|arbre| arbre.trouver(noms)).map(|noeud| {
            let chemin = std::iter::once(etat.lecteur.as_str()).chain(noms.iter().map(String::as_str)).collect::<Vec<_>>().join("\\");
            reperes().decrire(noeud, &chemin)
        });
        json!({
            "lecteurs": lecteurs(),
            "lecteur": etat.lecteur,
            "en_cours": etat.en_cours,
            "fichiers_vus": etat.avancement.fichiers.load(Ordering::Relaxed),
            "octets_vus": etat.avancement.octets.load(Ordering::Relaxed),
            "analyse": etat.arbre.is_some(),
            "duree": etat.duree,
            "date": etat.date,
            "noms": noms,
            "dossier": dossier,
        })
    }

    /// Fenêtre rangée : l'analyse est oubliée, pour que le moteur reste léger.
    pub fn oublier(&self) {
        let mut etat = self.etat();
        etat.avancement.arret.store(true, Ordering::Relaxed);
        etat.arbre = None;
        etat.systeme = None;
    }

    /// Ce que pèsent les fichiers temporaires que seul Windows peut vider.
    /// La mesure prend du temps : elle se fait à part, et la page redemande.
    pub fn systeme(&self) -> Value {
        let mut etat = self.etat();
        if let Some(tailles) = &etat.systeme {
            return json!({ "en_cours": false, "familles": tailles });
        }
        if !etat.systeme_en_cours {
            etat.systeme_en_cours = true;
            let partage = self.clone();
            let lance = std::thread::Builder::new().spawn(move || {
                unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
                let tailles = mesurer_systeme();
                let mut etat = partage.etat();
                etat.systeme = Some(tailles);
                etat.systeme_en_cours = false;
            });
            if lance.is_err() {
                etat.systeme_en_cours = false;
            }
        }
        json!({ "en_cours": true, "familles": [] })
    }
}

/// Les dossiers de fichiers temporaires qui appartiennent à Windows ou à des
/// pilotes. Leurs emplacements sont fixés ici : rien ne vient de la page.
fn mesurer_systeme() -> Value {
    let windows = PathBuf::from(dossier_windows());
    let racine = windows.parent().map_or_else(|| PathBuf::from("C:\\"), Path::to_path_buf);
    let familles: [(&str, Vec<PathBuf>); 5] = [
        ("mises_a_jour", vec![windows.join("SoftwareDistribution").join("Download")]),
        ("windows_temp", vec![windows.join("Temp")]),
        ("ancien_windows", vec![racine.join("Windows.old")]),
        ("rapports", vec![racine.join("ProgramData").join("Microsoft").join("Windows").join("WER")]),
        ("pilotes", vec![racine.join("NVIDIA"), racine.join("ProgramData").join("NVIDIA Corporation").join("Downloader")]),
    ];
    let mesurees: Vec<Value> = familles
        .iter()
        .map(|(famille, dossiers)| {
            let mut bilan = nettoyage::Bilan::default();
            for dossier in dossiers {
                bilan.ajouter(nettoyage::mesurer(dossier, None));
            }
            let present = dossiers.iter().find(|d| d.is_dir()).map(|d| d.to_string_lossy().into_owned());
            json!({ "famille": famille, "octets": bilan.octets, "fichiers": bilan.fichiers, "dossier": present })
        })
        .collect();
    Value::Array(mesurees)
}
