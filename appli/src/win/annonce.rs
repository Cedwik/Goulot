//! Notification de Windows, pour prévenir quand la fenêtre de Goulot est rangée :
//! une icône passagère près de l'horloge porte le message, puis disparaît.

use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, LoadIconW, HWND_MESSAGE};

use super::large;

/// Numéro de l'icône du programme dans goulot.exe, et de l'icône ordinaire de Windows.
const ICONE: *const u16 = 32512 as *const u16;
/// Temps pendant lequel la notification reste portée par son icône.
const DUREE: Duration = Duration::from_secs(12);

/// Recopie un texte dans un champ de taille fixe, coupé au besoin, toujours terminé par zéro.
fn copier(champ: &mut [u16], texte: &str) {
    let place = champ.len() - 1;
    for (case, lettre) in champ.iter_mut().zip(texte.encode_utf16().take(place)) {
        *case = lettre;
    }
}

/// Montre la notification, attend, puis la retire. Bloque le fil appelant pendant ce temps.
pub fn montrer(titre: &str, texte: &str) {
    unsafe {
        // Fenêtre invisible, hors de l'écran : Windows en exige une pour porter l'icône.
        let fenetre = CreateWindowExW(
            0,
            large("STATIC").as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            null_mut(),
            null(),
        );
        if fenetre.is_null() {
            return;
        }
        let mut icone = LoadIconW(GetModuleHandleW(null()), ICONE);
        if icone.is_null() {
            icone = LoadIconW(null_mut(), ICONE);
        }
        let mut donnees: NOTIFYICONDATAW = std::mem::zeroed();
        donnees.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        donnees.hWnd = fenetre;
        donnees.uID = 1;
        donnees.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
        donnees.hIcon = icone;
        donnees.dwInfoFlags = NIIF_WARNING;
        copier(&mut donnees.szTip, "Goulot");
        copier(&mut donnees.szInfoTitle, titre);
        copier(&mut donnees.szInfo, texte);
        if Shell_NotifyIconW(NIM_ADD, &donnees) != 0 {
            std::thread::sleep(DUREE);
            Shell_NotifyIconW(NIM_DELETE, &donnees);
        }
        DestroyWindow(fenetre);
    }
}
