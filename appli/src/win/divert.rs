//! Liaison avec WinDivert 2.2.2, le pilote réseau libre qui permet de retenir
//! les paquets. Les deux fichiers du pilote doivent être à côté de goulot.exe ;
//! leur empreinte est vérifiée avant tout chargement, et ils restent verrouillés
//! en écriture tant que Goulot tourne.

use std::ffi::{c_char, c_void, CStr};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH,
};

/// Empreintes SHA-256 des fichiers x64 de WinDivert-2.2.2-A.zip (publication officielle).
const EMPREINTE_DLL: &str = "c1e060ee19444a259b2162f8af0f3fe8c4428a1c6f694dce20de194ac8d7d9a2";
const EMPREINTE_SYS: &str = "8da085332782708d8767bcace5327a6ec7283c17cfb85e40b03cd2323a90ddc2";

/// Paquets entrants, hors échanges internes au PC, TCP et UDP seulement.
const FILTRE: &CStr = c"inbound and !loopback and (tcp or udp)";
/// Pour compter les débits : les deux sens.
const FILTRE_ECOUTE: &CStr = c"!loopback and (tcp or udp)";
/// Copie des paquets, sans les retenir ni pouvoir en envoyer.
const DRAPEAUX_ECOUTE: u64 = 0x0001 | 0x0004;
/// L'écoute passe avant le bridage : elle voit chaque paquet une seule fois,
/// à son arrivée, et jamais ceux que le bridage relâche ensuite.
const PRIORITE_ECOUTE: i16 = 100;

/// Plus grand paquet que WinDivert peut remettre (WINDIVERT_MTU_MAX).
pub const PAQUET_MAX: usize = 40 + 0xFFFF;

const COUCHE_RESEAU: i32 = 0;
const ARRET_RECEPTION: i32 = 1;
const PARTAGE_LECTURE: u32 = 1;

/// WINDIVERT_ADDRESS : 80 octets que l'on rend tels quels à la réinjection.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Adresse {
    horodatage: i64,
    drapeaux: u32,
    reserve: u32,
    donnees: [u8; 64],
}
const _: () = assert!(std::mem::size_of::<Adresse>() == 80);

impl Adresse {
    pub fn vide() -> Self {
        Adresse { horodatage: 0, drapeaux: 0, reserve: 0, donnees: [0; 64] }
    }

    /// Le paquet quitte le PC (champ « Outbound » de WINDIVERT_ADDRESS).
    pub fn sortant(&self) -> bool {
        self.drapeaux & (1 << 17) != 0
    }
}

/// Poignée WinDivert ouverte, utilisable depuis plusieurs fils à la fois
/// (la bibliothèque le permet).
#[derive(Clone, Copy)]
pub struct Poignee(*mut c_void);
unsafe impl Send for Poignee {}
unsafe impl Sync for Poignee {}

type FnOuvrir = unsafe extern "C" fn(*const c_char, i32, i16, u64) -> *mut c_void;
type FnRecevoir =
    unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut u32, *mut Adresse) -> i32;
type FnEnvoyer =
    unsafe extern "C" fn(*mut c_void, *const c_void, u32, *mut u32, *const Adresse) -> i32;
type FnCouper = unsafe extern "C" fn(*mut c_void, i32) -> i32;
type FnFermer = unsafe extern "C" fn(*mut c_void) -> i32;

pub struct Divert {
    // Gardés ouverts : personne ne peut remplacer les fichiers pendant l'exécution.
    _dll: File,
    _sys: File,
    ouvrir: FnOuvrir,
    recevoir: FnRecevoir,
    envoyer: FnEnvoyer,
    couper: FnCouper,
    fermer: FnFermer,
}

fn verifier(dossier: &Path, nom: &str, attendue: &str) -> Result<File, String> {
    let chemin = dossier.join(nom);
    let mut fichier = OpenOptions::new()
        .read(true)
        .share_mode(PARTAGE_LECTURE)
        .open(&chemin)
        .map_err(|_| format!("Le fichier {nom} doit se trouver dans le même dossier que goulot.exe."))?;
    let mut contenu = Vec::new();
    (&mut fichier)
        .take(4 << 20)
        .read_to_end(&mut contenu)
        .map_err(|_| format!("Lecture de {nom} impossible."))?;
    let empreinte: String = Sha256::digest(&contenu).iter().map(|o| format!("{o:02x}")).collect();
    if empreinte != attendue {
        return Err(format!(
            "{nom} n'est pas le fichier officiel de WinDivert 2.2.2 (empreinte différente). \
             Par sécurité, Goulot ne le charge pas."
        ));
    }
    Ok(fichier)
}

impl Divert {
    pub fn charger(dossier: &Path) -> Result<Divert, String> {
        let dll = verifier(dossier, "WinDivert.dll", EMPREINTE_DLL)?;
        let sys = verifier(dossier, "WinDivert64.sys", EMPREINTE_SYS)?;
        // Chemin complet : Windows ne cherche la bibliothèque nulle part ailleurs.
        let chemin: Vec<u16> = dossier
            .join("WinDivert.dll")
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let module =
                LoadLibraryExW(chemin.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH);
            if module.is_null() {
                return Err(format!("Chargement de WinDivert.dll impossible (erreur {}).", GetLastError()));
            }
            let symbole = |nom: &CStr| -> Result<usize, String> {
                match GetProcAddress(module, nom.as_ptr().cast()) {
                    Some(f) => Ok(f as usize),
                    None => Err("WinDivert.dll est incomplet.".to_string()),
                }
            };
            Ok(Divert {
                _dll: dll,
                _sys: sys,
                ouvrir: std::mem::transmute::<usize, FnOuvrir>(symbole(c"WinDivertOpen")?),
                recevoir: std::mem::transmute::<usize, FnRecevoir>(symbole(c"WinDivertRecv")?),
                envoyer: std::mem::transmute::<usize, FnEnvoyer>(symbole(c"WinDivertSend")?),
                couper: std::mem::transmute::<usize, FnCouper>(symbole(c"WinDivertShutdown")?),
                fermer: std::mem::transmute::<usize, FnFermer>(symbole(c"WinDivertClose")?),
            })
        }
    }

    /// Installe le pilote si besoin et commence à retenir les paquets entrants.
    pub fn ouvrir(&self) -> Result<Poignee, String> {
        self.ouvrir_avec(FILTRE, 0, 0)
    }

    /// Installe le pilote si besoin et reçoit une copie de chaque paquet, dans les deux sens.
    pub fn ouvrir_ecoute(&self) -> Result<Poignee, String> {
        self.ouvrir_avec(FILTRE_ECOUTE, PRIORITE_ECOUTE, DRAPEAUX_ECOUTE)
    }

    fn ouvrir_avec(&self, filtre: &CStr, priorite: i16, drapeaux: u64) -> Result<Poignee, String> {
        let p = unsafe { (self.ouvrir)(filtre.as_ptr(), COUCHE_RESEAU, priorite, drapeaux) };
        if p.is_null() || p as isize == -1 {
            let code = unsafe { GetLastError() };
            let raison = match code {
                2 => "le pilote WinDivert64.sys est introuvable".to_string(),
                5 => "il faut lancer Goulot en tant qu'administrateur".to_string(),
                577 => "Windows refuse la signature du pilote WinDivert".to_string(),
                1275 => "Windows bloque le pilote WinDivert (souvent l'option « Intégrité de la mémoire » \
                         ou un antivirus)"
                    .to_string(),
                1058 | 1753 => "le service Windows « Moteur de filtrage de base » est arrêté".to_string(),
                autre => format!("erreur Windows n° {autre}"),
            };
            return Err(format!("Le pilote réseau n'a pas pu démarrer : {raison}."));
        }
        Ok(Poignee(p))
    }

    /// Attend le paquet suivant. `None` : plus rien à lire (ou erreur).
    pub fn recevoir(&self, p: Poignee, tampon: &mut [u8], adresse: &mut Adresse) -> Option<usize> {
        let mut lu: u32 = 0;
        let ok = unsafe {
            (self.recevoir)(p.0, tampon.as_mut_ptr().cast(), tampon.len() as u32, &mut lu, adresse)
        };
        // On ne fait jamais confiance à la longueur annoncée au-delà du tampon.
        (ok != 0 && lu as usize <= tampon.len()).then_some(lu as usize)
    }

    /// Remet un paquet en circulation.
    pub fn envoyer(&self, p: Poignee, paquet: &[u8], adresse: &Adresse) {
        unsafe {
            (self.envoyer)(p.0, paquet.as_ptr().cast(), paquet.len() as u32, std::ptr::null_mut(), adresse);
        }
    }

    /// Cesse de retenir de nouveaux paquets ; ceux déjà retenus restent lisibles.
    pub fn couper_reception(&self, p: Poignee) {
        unsafe {
            (self.couper)(p.0, ARRET_RECEPTION);
        }
    }

    pub fn fermer(&self, p: Poignee) {
        unsafe {
            (self.fermer)(p.0);
        }
    }
}
