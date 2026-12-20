//! Le canal local entre la fenêtre (sans droits) et le moteur (administrateur) :
//! un tuyau nommé de Windows, qui ne sort jamais du PC.
//!
//! - Le moteur le crée en un seul exemplaire et n'y laisse entrer que le compte
//!   qui l'a lancé.
//! - Chaque bout vérifie que l'autre est bien `goulot.exe`, le même fichier que
//!   lui : le moteur éconduit tout autre programme, la fenêtre refuse de parler
//!   à un faux moteur.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use goulot_coeur::liaison;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, OpenProcessToken};

use super::{large, ports};

const NOM: &str = r"\\.\pipe\Albatapp.Goulot";
const TAMPON: u32 = 65_536;

/// Un bout du canal, une fois l'autre bout reconnu.
pub struct Canal(BufReader<File>);

impl Canal {
    /// La ligne suivante, d'au plus `maxi` octets. `None` : l'autre bout est parti.
    pub fn lire(&mut self, maxi: usize) -> io::Result<Option<String>> {
        liaison::lire_ligne(&mut self.0, maxi)
    }

    pub fn ecrire(&mut self, ligne: &str) -> io::Result<()> {
        self.0.get_mut().write_all(format!("{ligne}\n").as_bytes())
    }
}

/// Le programme `pid` est-il le même fichier `goulot.exe` que celui-ci ?
fn est_goulot(pid: u32) -> bool {
    let chemin = |pid| ports::nom_processus(pid).map(|(_, chemin)| chemin.to_lowercase());
    match (chemin(pid), chemin(unsafe { GetCurrentProcessId() })) {
        (Some(autre), Some(moi)) => autre == moi,
        _ => false,
    }
}

// ---------- côté moteur ----------

/// Identifiant Windows (« S-1-5-21-… ») du compte qui fait tourner ce programme.
fn compte() -> Option<String> {
    unsafe {
        let mut jeton: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut jeton) == 0 {
            return None;
        }
        // Tableau de u64 : la structure rendue par Windows y est correctement alignée.
        let mut tampon = [0u64; 32];
        let mut taille = 0u32;
        let lu = GetTokenInformation(
            jeton,
            TokenUser,
            tampon.as_mut_ptr().cast(),
            std::mem::size_of_val(&tampon) as u32,
            &mut taille,
        );
        CloseHandle(jeton);
        if lu == 0 {
            return None;
        }
        let utilisateur = &*tampon.as_ptr().cast::<TOKEN_USER>();
        let mut texte: *mut u16 = null_mut();
        if ConvertSidToStringSidW(utilisateur.User.Sid, &mut texte) == 0 || texte.is_null() {
            return None;
        }
        let mut longueur = 0;
        while longueur < 200 && *texte.add(longueur) != 0 {
            longueur += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(texte, longueur));
        LocalFree(texte.cast());
        // Ce texte est recopié dans une règle d'accès : rien d'autre qu'un identifiant n'y entre.
        let correct = sid.starts_with("S-1-") && sid.chars().all(|c| c == 'S' || c == '-' || c.is_ascii_digit());
        correct.then_some(sid)
    }
}

/// Le bout du moteur, avant l'arrivée de la fenêtre.
pub struct Serveur(File);

impl Serveur {
    /// Crée le tuyau. Échoue s'il existe déjà : un seul moteur à la fois, et
    /// personne ne peut avoir pris sa place d'avance. Un moteur qui finit de
    /// s'arrêter le libère en quelques instants : on patiente un peu.
    pub fn creer() -> Result<Serveur, String> {
        let compte = compte().ok_or("Compte Windows illisible.")?;
        // Qui peut ouvrir le tuyau : Windows et les administrateurs, et, en lecture et
        // écriture seulement, le compte qui a lancé le moteur. Personne d'autre.
        // « ML…ME » : un programme sans droits administrateur de ce compte peut y écrire.
        let regle = format!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{compte})S:(ML;;NW;;;ME)");
        let fin = Instant::now() + Duration::from_secs(5);
        loop {
            let (poignee, code) = unsafe {
                let mut descripteur: PSECURITY_DESCRIPTOR = null_mut();
                if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    large(&regle).as_ptr(),
                    SDDL_REVISION_1,
                    &mut descripteur,
                    null_mut(),
                ) == 0
                {
                    return Err(format!("Règle d'accès du canal refusée (erreur {}).", GetLastError()));
                }
                let securite = SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: descripteur,
                    bInheritHandle: 0,
                };
                // Un seul exemplaire (le « 1 »), jamais joignable depuis un autre ordinateur.
                let poignee = CreateNamedPipeW(
                    large(NOM).as_ptr(),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    TAMPON,
                    TAMPON,
                    0,
                    &securite,
                );
                let code = GetLastError();
                LocalFree(descripteur);
                (poignee, code)
            };
            if poignee != INVALID_HANDLE_VALUE {
                return Ok(Serveur(unsafe { File::from_raw_handle(poignee) }));
            }
            if Instant::now() >= fin {
                return Err(format!("Canal du moteur indisponible (erreur {code})."));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Attend la fenêtre de Goulot. Tout autre programme qui se présente est éconduit.
    pub fn attendre(self) -> io::Result<Canal> {
        let poignee = self.0.as_raw_handle();
        loop {
            let connecte = unsafe {
                ConnectNamedPipe(poignee, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
            };
            if !connecte {
                return Err(io::Error::last_os_error());
            }
            let mut pid = 0u32;
            if unsafe { GetNamedPipeClientProcessId(poignee, &mut pid) } != 0 && est_goulot(pid) {
                return Ok(Canal(BufReader::new(self.0)));
            }
            unsafe { DisconnectNamedPipe(poignee) };
        }
    }
}

// ---------- côté fenêtre ----------

/// Ouvre le canal vers le moteur, s'il tourne et si c'est bien lui.
pub fn joindre() -> io::Result<Canal> {
    let fichier = OpenOptions::new()
        .read(true)
        .write(true)
        // Le moteur peut savoir qui l'appelle, pas agir à la place de l'appelant.
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(NOM)?;
    let mut pid = 0u32;
    if unsafe { GetNamedPipeServerProcessId(fichier.as_raw_handle(), &mut pid) } == 0 || !est_goulot(pid) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "le canal est tenu par un autre programme que Goulot",
        ));
    }
    Ok(Canal(BufReader::new(fichier)))
}

/// Ouvre le canal en réessayant pendant `duree` (le moteur met un instant à démarrer).
pub fn joindre_pendant(duree: Duration) -> io::Result<Canal> {
    let fin = Instant::now() + duree;
    loop {
        match joindre() {
            Err(_) if Instant::now() < fin => std::thread::sleep(Duration::from_millis(250)),
            resultat => return resultat,
        }
    }
}
