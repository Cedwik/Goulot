//! Quel programme possède quel port ? Windows tient ces tables à jour.

use std::ffi::c_void;

use goulot_coeur::paquet::Proto;
use goulot_coeur::{reglages, tables};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

const IPV4: u32 = 2;
const IPV6: u32 = 23;

/// Tous les ports locaux ouverts : (protocole, port, n° de processus).
pub fn relever() -> Vec<(Proto, u16, u32)> {
    let mut v = Vec::new();
    for (famille, forme) in [(IPV4, tables::TCP4), (IPV6, tables::TCP6)] {
        table(
            |tampon, taille| unsafe {
                GetExtendedTcpTable(tampon, taille, 0, famille, TCP_TABLE_OWNER_PID_ALL, 0)
            },
            forme,
            Proto::Tcp,
            &mut v,
        );
    }
    for (famille, forme) in [(IPV4, tables::UDP4), (IPV6, tables::UDP6)] {
        table(
            |tampon, taille| unsafe {
                GetExtendedUdpTable(tampon, taille, 0, famille, UDP_TABLE_OWNER_PID, 0)
            },
            forme,
            Proto::Udp,
            &mut v,
        );
    }
    v
}

fn table(
    appel: impl Fn(*mut c_void, *mut u32) -> u32,
    forme: (usize, usize, usize),
    proto: Proto,
    sortie: &mut Vec<(Proto, u16, u32)>,
) {
    let mut taille: u32 = 0;
    appel(std::ptr::null_mut(), &mut taille);
    // La table peut grossir entre deux appels : quelques essais, avec de la marge.
    for _ in 0..4 {
        if taille == 0 || taille > (16 << 20) {
            return;
        }
        let mut tampon = vec![0u32; taille as usize / 4 + 256];
        let mut donnee = (tampon.len() * 4) as u32;
        let resultat = appel(tampon.as_mut_ptr().cast(), &mut donnee);
        if resultat == 0 {
            let octets =
                unsafe { std::slice::from_raw_parts(tampon.as_ptr().cast::<u8>(), tampon.len() * 4) };
            tables::lire(octets, forme, |port, pid| sortie.push((proto, port, pid)));
            return;
        }
        if resultat != ERROR_INSUFFICIENT_BUFFER {
            return;
        }
        taille = donnee;
    }
}

/// Nom du fichier du programme (« steam.exe », en minuscules) et son chemin complet.
pub fn nom_processus(pid: u32) -> Option<(String, String)> {
    if pid == 0 {
        return None;
    }
    let mut chemin = [0u16; 1024];
    let mut longueur = chemin.len() as u32;
    let ok = unsafe {
        let processus = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if processus.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(
            processus,
            PROCESS_NAME_WIN32,
            chemin.as_mut_ptr(),
            &mut longueur,
        );
        CloseHandle(processus);
        ok
    };
    if ok == 0 || longueur as usize > chemin.len() {
        return None;
    }
    let chemin = String::from_utf16_lossy(&chemin[..longueur as usize]);
    let nom = reglages::normaliser(chemin.rsplit('\\').next()?)?;
    Some((nom, chemin))
}
