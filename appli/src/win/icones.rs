//! Icône d'un programme, lue dans son .exe, pour l'afficher dans la liste.

use std::ffi::c_void;
use std::ptr::null_mut;

use goulot_coeur::icone::{vers_rvba, COTE};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows_sys::Win32::UI::Shell::ExtractIconExW;
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL, HICON};

use super::large;

/// Image de 32 × 32 points, 4 octets par point (rouge, vert, bleu, transparence).
/// `None` si le fichier n'a pas d'icône.
pub fn extraire(chemin: &str) -> Option<Vec<u8>> {
    unsafe {
        // Lecture directe de la ressource du fichier : aucune extension de l'Explorateur n'est chargée.
        let mut icone: HICON = null_mut();
        let trouvees = ExtractIconExW(large(chemin).as_ptr(), 0, &mut icone, null_mut(), 1);
        if trouvees == 0 || trouvees == u32::MAX || icone.is_null() {
            return None;
        }
        let image = dessiner(icone);
        DestroyIcon(icone);
        image
    }
}

unsafe fn dessiner(icone: HICON) -> Option<Vec<u8>> {
    let cote = COTE as i32;
    let toile = CreateCompatibleDC(null_mut());
    if toile.is_null() {
        return None;
    }
    let mut forme: BITMAPINFO = std::mem::zeroed();
    forme.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    forme.bmiHeader.biWidth = cote;
    forme.bmiHeader.biHeight = -cote; // première ligne en haut
    forme.bmiHeader.biPlanes = 1;
    forme.bmiHeader.biBitCount = 32;
    let mut points: *mut c_void = null_mut();
    let surface = CreateDIBSection(toile, &forme, DIB_RGB_COLORS, &mut points, null_mut(), 0);
    let mut image = None;
    if !surface.is_null() && !points.is_null() {
        let ancienne = SelectObject(toile, surface);
        if DrawIconEx(toile, 0, 0, icone, cote, cote, 0, null_mut(), DI_NORMAL) != 0 {
            GdiFlush();
            let mut copie = std::slice::from_raw_parts(points.cast::<u8>(), COTE * COTE * 4).to_vec();
            if vers_rvba(&mut copie) {
                image = Some(copie);
            }
        }
        SelectObject(toile, ancienne);
    }
    if !surface.is_null() {
        DeleteObject(surface);
    }
    DeleteDC(toile);
    image
}
