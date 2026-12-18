//! La petite fenêtre à curseur : choisir la limite d'un programme, de 1 à 50 Mo/s.
//! Elle s'ouvre au-dessus de l'horloge et bloque le menu tant qu'elle est là.

use std::cell::Cell;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateFontIndirectW, DeleteObject, GetSysColorBrush};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, IsDialogMessageW, LoadCursorW, PostQuitMessage, RegisterClassW, SendMessageW,
    SetForegroundWindow, SetWindowTextW, ShowWindow, SystemParametersInfoW, TranslateMessage,
    HMENU, IDC_ARROW, MSG, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SPI_GETWORKAREA, SW_SHOW,
    WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_HSCROLL, WM_SETFONT, WM_USER, WNDCLASSW, WS_CAPTION,
    WS_CHILD, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use super::large;

pub const MINI: u64 = 1;
pub const MAXI: u64 = 50;
const DEPART: u64 = 10;

// Messages et styles du curseur (« trackbar ») et des autres contrôles.
const LIRE_POSITION: u32 = WM_USER;
const POSER_POSITION: u32 = WM_USER + 5;
const POSER_BORNES: u32 = WM_USER + 6;
const ECART_GRADUATIONS: u32 = WM_USER + 20;
const PAS_DE_PAGE: u32 = WM_USER + 21;
const GRADUATIONS: u32 = 1;
const CENTRE: u32 = 1;
const A_DROITE: u32 = 2;
const BOUTON_PAR_DEFAUT: u32 = 1;
const COULEUR_FOND_BOUTON: i32 = 15;
const APPLIQUER: isize = 1;
const ANNULER: isize = 2;

thread_local! {
    static BARRE: Cell<isize> = const { Cell::new(0) };
    static VALEUR: Cell<isize> = const { Cell::new(0) };
    static DETAIL: Cell<isize> = const { Cell::new(0) };
    static CHOIX: Cell<Option<u64>> = const { Cell::new(None) };
    static FINI: Cell<bool> = const { Cell::new(false) };
    static OUVERT: Cell<bool> = const { Cell::new(false) };
}

/// Limite existante (Ko/s) → position du curseur (Mo/s).
pub fn position_depart(actuel_ko: Option<u64>) -> u64 {
    actuel_ko.map_or(DEPART, |ko| ((ko + 500) / 1000).clamp(MINI, MAXI))
}

/// Ouvre la fenêtre et attend. Rend le débit choisi en Mo/s, ou `None` si annulé.
pub unsafe fn demander(nom: &str, actuel_ko: Option<u64>) -> Option<u64> {
    // Un seul curseur à la fois (on peut le demander depuis le menu ou depuis la liste).
    if OUVERT.replace(true) {
        return None;
    }
    let choix = ouvrir(nom, actuel_ko);
    OUVERT.set(false);
    choix
}

unsafe fn ouvrir(nom: &str, actuel_ko: Option<u64>) -> Option<u64> {
    let instance = GetModuleHandleW(null());
    let classe = large("GoulotCurseur");
    let mut wc: WNDCLASSW = std::mem::zeroed();
    wc.lpfnWndProc = Some(procedure);
    wc.hInstance = instance;
    wc.lpszClassName = classe.as_ptr();
    wc.hbrBackground = GetSysColorBrush(COULEUR_FOND_BOUTON);
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    // Dès la deuxième ouverture, la classe existe déjà : l'échec est sans effet.
    RegisterClassW(&wc);
    let controles = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_BAR_CLASSES,
    };
    InitCommonControlsEx(&controles);

    // Toutes les mesures sont données pour un écran à 100 % puis mises à l'échelle.
    let ppp = GetDpiForSystem() as i32;
    let e = |v: i32| v * ppp / 96;

    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let mut cadre = RECT { left: 0, top: 0, right: e(400), bottom: e(204) };
    AdjustWindowRectEx(&mut cadre, style, 0, WS_EX_TOPMOST);
    let (largeur, hauteur) = (cadre.right - cadre.left, cadre.bottom - cadre.top);
    // En bas à droite de l'écran, juste au-dessus de l'horloge.
    let mut zone: RECT = std::mem::zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut zone as *mut RECT).cast(), 0);
    let fenetre = CreateWindowExW(
        WS_EX_TOPMOST,
        classe.as_ptr(),
        large(&format!("Goulot : {nom}")).as_ptr(),
        style,
        zone.right - largeur - e(16),
        zone.bottom - hauteur - e(16),
        largeur,
        hauteur,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if fenetre.is_null() {
        return None;
    }

    // Police des messages de Windows, et la même en grand pour la valeur.
    let mut mesures: NONCLIENTMETRICSW = std::mem::zeroed();
    mesures.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
    SystemParametersInfoW(
        SPI_GETNONCLIENTMETRICS,
        mesures.cbSize,
        (&mut mesures as *mut NONCLIENTMETRICSW).cast(),
        0,
    );
    let police = CreateFontIndirectW(&mesures.lfMessageFont);
    let mut grand = mesures.lfMessageFont;
    grand.lfHeight = grand.lfHeight * 9 / 4;
    grand.lfWeight = 600;
    let grande_police = CreateFontIndirectW(&grand);

    let enfant = |classe: &str, texte: &str, style: u32, x: i32, y: i32, l: i32, h: i32, id: isize, grande: bool| -> HWND {
        let controle = CreateWindowExW(
            0,
            large(classe).as_ptr(),
            large(texte).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            e(x),
            e(y),
            e(l),
            e(h),
            fenetre,
            id as HMENU,
            instance,
            null(),
        );
        let p = if grande { grande_police } else { police };
        SendMessageW(controle, WM_SETFONT, p as usize, 1);
        controle
    };

    enfant("STATIC", "Débit maximal de téléchargement", CENTRE, 16, 14, 368, 20, 0, false);
    VALEUR.set(enfant("STATIC", "", CENTRE, 16, 38, 368, 40, 0, true) as isize);
    DETAIL.set(enfant("STATIC", "", CENTRE, 16, 80, 368, 20, 0, false) as isize);
    let barre = enfant("msctls_trackbar32", "", WS_TABSTOP | GRADUATIONS, 10, 106, 380, 34, 0, false);
    BARRE.set(barre as isize);
    enfant("STATIC", "1 Mo/s", 0, 20, 140, 100, 18, 0, false);
    enfant("STATIC", "50 Mo/s", A_DROITE, 280, 140, 100, 18, 0, false);
    enfant("BUTTON", "Appliquer", WS_TABSTOP | BOUTON_PAR_DEFAUT, 184, 166, 96, 28, APPLIQUER, false);
    enfant("BUTTON", "Annuler", WS_TABSTOP, 288, 166, 96, 28, ANNULER, false);

    SendMessageW(barre, POSER_BORNES, 1, ((MAXI << 16) | MINI) as isize);
    SendMessageW(barre, ECART_GRADUATIONS, 7, 0);
    SendMessageW(barre, PAS_DE_PAGE, 0, 5);
    SendMessageW(barre, POSER_POSITION, 1, position_depart(actuel_ko) as isize);
    afficher();

    CHOIX.set(None);
    FINI.set(false);
    ShowWindow(fenetre, SW_SHOW);
    SetForegroundWindow(fenetre);
    // Le curseur a le clavier : flèches pour régler, Entrée pour appliquer, Échap pour annuler.
    SetFocus(barre);
    let mut message: MSG = std::mem::zeroed();
    while !FINI.get() {
        let recu = GetMessageW(&mut message, null_mut(), 0, 0);
        if recu <= 0 {
            // Demande d'arrêt du programme : on la laisse à la boucle principale.
            if recu == 0 {
                PostQuitMessage(message.wParam as i32);
            }
            DestroyWindow(fenetre);
            break;
        }
        if IsDialogMessageW(fenetre, &message) == 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    DeleteObject(police);
    DeleteObject(grande_police);
    CHOIX.take()
}

unsafe fn position() -> u64 {
    (SendMessageW(BARRE.get() as HWND, LIRE_POSITION, 0, 0) as u64).clamp(MINI, MAXI)
}

unsafe fn afficher() {
    let mo = position();
    SetWindowTextW(VALEUR.get() as HWND, large(&format!("{mo} Mo/s")).as_ptr());
    SetWindowTextW(DETAIL.get() as HWND, large(&format!("soit {} Mbit/s", mo * 8)).as_ptr());
}

unsafe extern "system" fn procedure(
    fenetre: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_HSCROLL => {
            afficher();
            0
        }
        WM_COMMAND => {
            match (wparam & 0xffff) as isize {
                APPLIQUER => {
                    CHOIX.set(Some(position()));
                    DestroyWindow(fenetre);
                }
                ANNULER => {
                    DestroyWindow(fenetre);
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(fenetre);
            0
        }
        WM_DESTROY => {
            FINI.set(true);
            0
        }
        _ => DefWindowProcW(fenetre, message, wparam, lparam),
    }
}
