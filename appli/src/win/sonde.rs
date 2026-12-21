//! Ce que Windows dit de chaque processus : sa RAM, son temps de processeur,
//! ses lectures et écritures, la mémoire et la part de la carte graphique qu'il
//! occupe ; et les totaux du PC, dont la puissance que tire la carte graphique.
//! Lecture seule : rien n'est modifié, aucun processus n'est ouvert au-delà du
//! droit de consulter ses compteurs.

use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use goulot_coeur::memoire::{pid_d_instance, Mesure, Totaux};
use goulot_coeur::reglages;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::{FreeLibrary, GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE,
    PDH_MORE_DATA,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_QWORD};
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessIoCounters, GetProcessTimes, OpenProcess, IO_COUNTERS,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::large;

/// Au-delà, la liste des processus est tronquée : un PC en compte quelques centaines.
const PROCESSUS_MAX: usize = 4000;
/// Écart entre le 1er janvier 1601 (origine des dates de Windows) et le 1er janvier 1970, en millisecondes.
const DE_1601_A_1970_MS: u64 = 11_644_473_600_000;

fn duree(t: &FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

pub struct Sonde {
    /// Windows sait donner la RAM propre à un processus (Windows 11) ; sinon,
    /// on prend sa RAM totale, pages partagées comprises.
    ram_propre: bool,
    vram_totale: Option<u64>,
    coeurs: u32,
    usage: Usage,
    capteur: Option<Capteur>,
    /// Relevés faits depuis le dernier essai de branchement du capteur.
    sans_capteur: u32,
}

/// Sans capteur, on réessaie de le brancher tous les tant de relevés (une à deux
/// minutes) : un pilote graphique mis à jour remplace sa bibliothèque.
const RELEVES_AVANT_REBRANCHEMENT: u32 = 30;

impl Sonde {
    pub fn nouvelle() -> Sonde {
        let ram_propre = unsafe {
            let mut compteurs: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
            let taille = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
            // Un Windows plus ancien accepte la demande sans remplir ce compteur : il reste alors à zéro,
            // ce qui n'arrive jamais pour un programme en route.
            K32GetProcessMemoryInfo(GetCurrentProcess(), (&mut compteurs as *mut PROCESS_MEMORY_COUNTERS_EX2).cast(), taille) != 0
                && compteurs.PrivateWorkingSetSize > 0
        };
        Sonde {
            ram_propre,
            vram_totale: vram_totale(),
            coeurs: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
            usage: Usage::default(),
            capteur: Capteur::charger(),
            sans_capteur: 0,
        }
    }

    /// La RAM comptée est-elle celle propre à chaque processus ?
    pub fn ram_propre(&self) -> bool {
        self.ram_propre
    }

    /// Un relevé complet : tous les processus consultables, et les totaux du PC.
    pub fn relever(&mut self) -> (Vec<Mesure>, Totaux) {
        let vram = vram_par_processus();
        let usage = self.usage.relever();
        let mut mesures = Vec::new();
        unsafe {
            let cliche = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if cliche != INVALID_HANDLE_VALUE {
                let mut entree: PROCESSENTRY32W = std::mem::zeroed();
                entree.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
                let mut suite = Process32FirstW(cliche, &mut entree);
                while suite != 0 && mesures.len() < PROCESSUS_MAX {
                    if let Some(mesure) = self.mesurer(&entree, &vram, &usage) {
                        mesures.push(mesure);
                    }
                    suite = Process32NextW(cliche, &mut entree);
                }
                CloseHandle(cliche);
            }
        }
        let gpu_watts = self.lire_capteur();
        let mut totaux = Totaux {
            vram_totale: self.vram_totale,
            coeurs: self.coeurs,
            gpu_watts,
            ..Totaux::default()
        };
        unsafe {
            let mut etat: MEMORYSTATUSEX = std::mem::zeroed();
            etat.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut etat) != 0 {
                totaux.ram_totale = etat.ullTotalPhys;
                totaux.ram_utilisee = etat.ullTotalPhys.saturating_sub(etat.ullAvailPhys);
            }
        }
        (mesures, totaux)
    }

    /// Les compteurs d'un processus. `None` : nom refusé, ou processus que Windows ne laisse pas consulter.
    unsafe fn mesurer(
        &self,
        entree: &PROCESSENTRY32W,
        vram: &HashMap<u32, f64>,
        usage: &HashMap<u32, f64>,
    ) -> Option<Mesure> {
        let pid = entree.th32ProcessID;
        if pid == 0 {
            return None;
        }
        let longueur = entree.szExeFile.iter().position(|c| *c == 0).unwrap_or(entree.szExeFile.len());
        let nom = reglages::normaliser(&String::from_utf16_lossy(&entree.szExeFile[..longueur]))?;
        let processus = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if processus.is_null() {
            return None;
        }
        let mut compteurs: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
        let taille = if self.ram_propre {
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>()
        } else {
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()
        };
        let lu = K32GetProcessMemoryInfo(
            processus,
            (&mut compteurs as *mut PROCESS_MEMORY_COUNTERS_EX2).cast(),
            taille as u32,
        ) != 0;
        let vide = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut creation, mut sortie, mut noyau, mut utilisateur) = (vide, vide, vide, vide);
        let temps = GetProcessTimes(processus, &mut creation, &mut sortie, &mut noyau, &mut utilisateur) != 0;
        let mut echanges: IO_COUNTERS = std::mem::zeroed();
        let disque = if GetProcessIoCounters(processus, &mut echanges) != 0 {
            echanges.ReadTransferCount.saturating_add(echanges.WriteTransferCount)
        } else {
            0
        };
        CloseHandle(processus);
        if !lu {
            return None;
        }
        let ram = if self.ram_propre { compteurs.PrivateWorkingSetSize } else { compteurs.WorkingSetSize };
        Some(Mesure {
            pid,
            parent: entree.th32ParentProcessID,
            nom,
            ram: ram as u64,
            vram: vram.get(&pid).copied().unwrap_or(0.0) as u64,
            processeur: if temps { duree(&noyau).saturating_add(duree(&utilisateur)) } else { 0 },
            gpu: usage.get(&pid).copied().unwrap_or(0.0),
            disque,
            debut: if temps { (duree(&creation) / 10_000).saturating_sub(DE_1601_A_1970_MS) } else { 0 },
        })
    }
}

/// Mémoire dédiée de la carte graphique occupée par chaque processus, en octets,
/// d'après le compteur de performances de Windows. Vide s'il n'existe pas
/// (pas de carte graphique, ou pilote trop ancien).
fn vram_par_processus() -> HashMap<u32, f64> {
    let mut resultat = HashMap::new();
    unsafe {
        let mut requete: isize = 0;
        if PdhOpenQueryW(null(), 0, &mut requete) != 0 {
            return resultat;
        }
        let mut compteur: isize = 0;
        let chemin = large(r"\GPU Process Memory(*)\Dedicated Usage");
        if PdhAddEnglishCounterW(requete, chemin.as_ptr(), 0, &mut compteur) == 0
            && PdhCollectQueryData(requete) == 0
        {
            lire_compteur(compteur, false, &mut resultat);
        }
        PdhCloseQuery(requete);
    }
    resultat
}

/// Part de la carte graphique utilisée par chaque processus, en pour cent.
/// C'est un taux : Windows le calcule entre deux relevés de la même requête,
/// qui reste donc ouverte. Elle est refaite de temps en temps, pour prendre en
/// compte les programmes lancés depuis.
#[derive(Default)]
struct Usage {
    requete: Option<(isize, isize)>,
    releves: u32,
    dernier: HashMap<u32, f64>,
}

impl Usage {
    const RELEVES_PAR_REQUETE: u32 = 30;

    fn relever(&mut self) -> HashMap<u32, f64> {
        unsafe {
            if self.releves >= Self::RELEVES_PAR_REQUETE {
                self.fermer();
            }
            let Some((requete, compteur)) = self.requete else {
                self.ouvrir();
                // Premier relevé d'une requête neuve : pas encore de taux, on garde le précédent.
                return self.dernier.clone();
            };
            self.releves += 1;
            if PdhCollectQueryData(requete) != 0 {
                self.fermer();
                return HashMap::new();
            }
            let mut resultat = HashMap::new();
            lire_compteur(compteur, true, &mut resultat);
            self.dernier = resultat;
        }
        self.dernier.clone()
    }

    unsafe fn ouvrir(&mut self) {
        let mut requete: isize = 0;
        if PdhOpenQueryW(null(), 0, &mut requete) != 0 {
            return;
        }
        let mut compteur: isize = 0;
        let chemin = large(r"\GPU Engine(*)\Utilization Percentage");
        if PdhAddEnglishCounterW(requete, chemin.as_ptr(), 0, &mut compteur) == 0 && PdhCollectQueryData(requete) == 0 {
            self.requete = Some((requete, compteur));
            self.releves = 0;
        } else {
            PdhCloseQuery(requete);
        }
    }

    unsafe fn fermer(&mut self) {
        if let Some((requete, _)) = self.requete.take() {
            PdhCloseQuery(requete);
        }
    }
}

impl Drop for Usage {
    fn drop(&mut self) {
        unsafe { self.fermer() };
    }
}

impl Sonde {
    /// Puissance des cartes graphiques. Un capteur qui ne répond plus (pilote
    /// déchargé ou remplacé par une mise à jour) est débranché, sa bibliothèque
    /// rendue à Windows, puis rebranché plus tard sur le pilote du moment.
    fn lire_capteur(&mut self) -> Option<f64> {
        if let Some(capteur) = &self.capteur {
            let watts = capteur.watts();
            if watts.is_none() {
                self.capteur = None;
                self.sans_capteur = 0;
            }
            return watts;
        }
        self.sans_capteur += 1;
        if self.sans_capteur >= RELEVES_AVANT_REBRANCHEMENT {
            self.sans_capteur = 0;
            self.capteur = Capteur::charger();
            // La mémoire totale de la carte est relue avec le nouveau pilote.
            if self.capteur.is_some() {
                self.vram_totale = vram_totale().or(self.vram_totale);
            }
        }
        self.capteur.as_ref().and_then(Capteur::watts)
    }
}

/// Le capteur de puissance des cartes graphiques NVIDIA, lu par la bibliothèque
/// `nvml.dll` que leur pilote installe dans le dossier système de Windows.
/// Chargée par son chemin complet, depuis ce dossier que seul un administrateur
/// peut modifier. Sans carte NVIDIA, il n'y a pas de capteur, et c'est dit.
struct Capteur {
    module: *mut c_void,
    puissance: unsafe extern "C" fn(*mut c_void, *mut u32) -> i32,
    arreter: unsafe extern "C" fn() -> i32,
    cartes: Vec<*mut c_void>,
}

impl Drop for Capteur {
    /// Rend la bibliothèque du pilote : Goulot ne la retient pas pendant une mise à jour.
    fn drop(&mut self) {
        unsafe {
            (self.arreter)();
            FreeLibrary(self.module);
        }
    }
}

impl Capteur {
    fn charger() -> Option<Capteur> {
        let mut tampon = [0u16; 300];
        let n = unsafe { GetSystemDirectoryW(tampon.as_mut_ptr(), tampon.len() as u32) } as usize;
        if n == 0 || n >= tampon.len() {
            return None;
        }
        let chemin = PathBuf::from(String::from_utf16_lossy(&tampon[..n])).join("nvml.dll");
        if !chemin.is_file() {
            return None;
        }
        unsafe {
            let module = LoadLibraryExW(large(&chemin.to_string_lossy()).as_ptr(), null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH);
            if module.is_null() {
                return None;
            }
            let symbole = |nom: &CStr| GetProcAddress(module, nom.as_ptr().cast()).map(|f| f as usize);
            // Une bibliothèque incomplète ou qui refuse de démarrer est rendue aussitôt.
            let rendre = || {
                FreeLibrary(module);
                None::<Capteur>
            };
            type Demarrer = unsafe extern "C" fn() -> i32;
            type Compter = unsafe extern "C" fn(*mut u32) -> i32;
            type Designer = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
            type Puissance = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
            let (Some(demarrer), Some(arreter), Some(compter), Some(designer), Some(puissance)) = (
                symbole(c"nvmlInit_v2"),
                symbole(c"nvmlShutdown"),
                symbole(c"nvmlDeviceGetCount_v2"),
                symbole(c"nvmlDeviceGetHandleByIndex_v2"),
                symbole(c"nvmlDeviceGetPowerUsage"),
            ) else {
                return rendre();
            };
            let demarrer = std::mem::transmute::<usize, Demarrer>(demarrer);
            let arreter = std::mem::transmute::<usize, Demarrer>(arreter);
            let compter = std::mem::transmute::<usize, Compter>(compter);
            let designer = std::mem::transmute::<usize, Designer>(designer);
            let puissance = std::mem::transmute::<usize, Puissance>(puissance);
            if demarrer() != 0 {
                return rendre();
            }
            // À partir d'ici, le capteur se range tout seul (arrêt puis bibliothèque rendue).
            let mut capteur = Capteur { module, puissance, arreter, cartes: Vec::new() };
            let mut nombre = 0u32;
            if compter(&mut nombre) != 0 {
                return None;
            }
            capteur.cartes = (0..nombre.min(8))
                .filter_map(|i| {
                    let mut carte = null_mut();
                    (designer(i, &mut carte) == 0 && !carte.is_null()).then_some(carte)
                })
                .collect();
            (!capteur.cartes.is_empty()).then_some(capteur)
        }
    }

    /// Puissance tirée par toutes les cartes, en watts. `None` : aucune ne répond.
    fn watts(&self) -> Option<f64> {
        let lues: Vec<f64> = self
            .cartes
            .iter()
            .filter_map(|carte| {
                let mut milliwatts = 0u32;
                // Une carte de plus de 2 kW n'existe pas : valeur écartée.
                (unsafe { (self.puissance)(*carte, &mut milliwatts) } == 0 && milliwatts <= 2_000_000)
                    .then_some(milliwatts as f64 / 1000.0)
            })
            .collect();
        (!lues.is_empty()).then(|| lues.iter().sum())
    }
}

/// Lit toutes les instances du compteur (une par processus et par carte) et les additionne par processus.
/// `decimal` : le compteur est un taux, lu en nombre à virgule ; sinon une quantité entière.
unsafe fn lire_compteur(compteur: isize, decimal: bool, resultat: &mut HashMap<u32, f64>) {
    let forme = if decimal { PDH_FMT_DOUBLE } else { PDH_FMT_LARGE };
    let (mut taille, mut nombre) = (0u32, 0u32);
    let code = PdhGetFormattedCounterArrayW(compteur, forme, &mut taille, &mut nombre, null_mut());
    if code != PDH_MORE_DATA || taille == 0 || taille > 8 << 20 {
        return;
    }
    // Tableau de u64 : les structures que Windows y écrit sont correctement alignées.
    let mut tampon = vec![0u64; (taille as usize).div_ceil(8)];
    let octets = tampon.len() * 8;
    let elements = tampon.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    if PdhGetFormattedCounterArrayW(compteur, forme, &mut taille, &mut nombre, elements) != 0 {
        return;
    }
    let debut = tampon.as_ptr() as usize;
    let fin = debut + octets;
    // On ne lit jamais au-delà du tampon, quoi qu'annonce Windows.
    let maxi = octets / std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    for i in 0..(nombre as usize).min(maxi) {
        let element = &*elements.add(i);
        let etat = element.FmtValue.CStatus;
        if etat != PDH_CSTATUS_VALID_DATA && etat != PDH_CSTATUS_NEW_DATA {
            continue;
        }
        // Le nom de l'instance est rangé dans le même tampon, après le tableau.
        let adresse = element.szName as usize;
        if adresse < debut || adresse >= fin {
            continue;
        }
        let place = (fin - adresse) / 2;
        let lettres = std::slice::from_raw_parts(element.szName.cast_const(), place.min(200));
        let longueur = lettres.iter().position(|c| *c == 0).unwrap_or(lettres.len());
        let Some(pid) = pid_d_instance(&String::from_utf16_lossy(&lettres[..longueur])) else { continue };
        let valeur = if decimal {
            element.FmtValue.Anonymous.doubleValue
        } else {
            element.FmtValue.Anonymous.largeValue as f64
        };
        if valeur.is_finite() && valeur > 0.0 {
            *resultat.entry(pid).or_insert(0.0) += valeur;
        }
    }
}

/// Mémoire dédiée de la carte graphique, en octets, telle que son pilote l'a
/// inscrite dans le registre. Avec plusieurs cartes, la plus grande.
fn vram_totale() -> Option<u64> {
    let valeur = large("HardwareInformation.qwMemorySize");
    (0..8)
        .filter_map(|numero| {
            let cle = large(&format!(
                r"SYSTEM\CurrentControlSet\Control\Class\{{4d36e968-e325-11ce-bfc1-08002be10318}}\{numero:04}"
            ));
            let mut octets = 0u64;
            let mut taille = std::mem::size_of::<u64>() as u32;
            let code = unsafe {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    cle.as_ptr(),
                    valeur.as_ptr(),
                    RRF_RT_REG_QWORD,
                    null_mut(),
                    (&mut octets as *mut u64).cast(),
                    &mut taille,
                )
            };
            (code == 0 && octets > 0).then_some(octets)
        })
        .max()
}
