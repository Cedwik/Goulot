//! L'icône près de l'horloge et son menu. Tout Goulot se règle depuis ce menu.

use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};

use goulot::dessin;
use goulot::reglages::libelle_debit;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, TranslateMessage,
    HICON, HMENU, ICONINFO, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CONTEXTMENU, WM_DESTROY,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

use super::{boite, curseur, direct, large, Appli, VERSION};

const MESSAGE_ICONE: u32 = WM_APP + 1;

enum Action {
    /// Ouvre la fenêtre à curseur pour ce programme.
    Regler(String),
    Liberer(String),
    /// Ouvre la fenêtre « Débits en direct ».
    Direct,
    Quitter,
}

struct Fenetre {
    appli: Appli,
    icone_active: HICON,
    icone_repos: HICON,
}

thread_local! {
    static FENETRE: RefCell<Option<Fenetre>> = const { RefCell::new(None) };
    static MENU_OUVERT: Cell<bool> = const { Cell::new(false) };
    static BARRE_RECREEE: Cell<u32> = const { Cell::new(0) };
    static PRINCIPALE: Cell<isize> = const { Cell::new(0) };
}

/// Donne accès à l'application aux autres fenêtres. Ne jamais afficher de
/// fenêtre ni de message depuis `f` : l'accès est exclusif pendant son exécution.
pub fn avec_appli<R>(f: impl FnOnce(&mut Appli) -> R) -> Option<R> {
    FENETRE.with_borrow_mut(|fenetre| fenetre.as_mut().map(|fenetre| f(&mut fenetre.appli)))
}

/// Ouvre le curseur pour un programme et applique le débit choisi.
pub unsafe fn regler(nom: &str) {
    let actuel = FENETRE
        .with_borrow(|f| f.as_ref().and_then(|f| f.appli.reglages.limites.get(nom).copied()));
    // Aucun emprunt n'est tenu pendant que la fenêtre à curseur est ouverte.
    if let Some(mo) = curseur::demander(nom, actuel) {
        changer(PRINCIPALE.get() as HWND, nom, Some(mo * 1000));
    }
}

/// `apercu` : montre seulement « Débits en direct », sans icône (contrôle de l'affichage).
pub fn boucle(appli: Appli, apercu: bool) {
    unsafe {
        let instance = GetModuleHandleW(null());
        let classe = large("GoulotFenetre");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(procedure);
        wc.hInstance = instance;
        wc.lpszClassName = classe.as_ptr();
        RegisterClassW(&wc);
        // Fenêtre jamais affichée : elle sert seulement à recevoir les clics sur l'icône.
        let fenetre = CreateWindowExW(
            0,
            classe.as_ptr(),
            classe.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if fenetre.is_null() {
            boite("Goulot n'a pas pu créer son icône.");
            return;
        }
        // Envoyé par Windows quand la barre des tâches redémarre : il faut reposer l'icône.
        BARRE_RECREEE.set(RegisterWindowMessageW(large("TaskbarCreated").as_ptr()));
        FENETRE.set(Some(Fenetre {
            appli,
            icone_active: creer_icone(dessin::ORANGE),
            icone_repos: creer_icone(dessin::GRIS),
        }));
        PRINCIPALE.set(fenetre as isize);
        if apercu {
            direct::ouvrir();
        } else {
            poser_icone(fenetre, NIM_ADD);
        }

        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        poser_icone(fenetre, NIM_DELETE);
        // Libère le réseau : le pilote est fermé et les paquets retenus relâchés.
        if let Some(mut f) = FENETRE.take() {
            f.appli.moteur.fermer();
        }
    }
}

unsafe fn creer_icone(couleur: u32) -> HICON {
    let cote = dessin::COTE as i32;
    let points = dessin::icone(couleur);
    // Masque : un bit par point, 1 = transparent.
    let mut masque = [0u8; dessin::COTE * dessin::COTE / 8];
    for (i, point) in points.iter().enumerate() {
        if *point == 0 {
            masque[i / 8] |= 0x80 >> (i % 8);
        }
    }
    let image = CreateBitmap(cote, cote, 1, 32, points.as_ptr().cast());
    let image_masque = CreateBitmap(cote, cote, 1, 1, masque.as_ptr().cast());
    let mut info: ICONINFO = std::mem::zeroed();
    info.fIcon = 1;
    info.hbmColor = image;
    info.hbmMask = image_masque;
    let icone = CreateIconIndirect(&info);
    DeleteObject(image);
    DeleteObject(image_masque);
    icone
}

/// Pose, met à jour ou retire l'icône, avec la couleur et l'info-bulle du moment.
unsafe fn poser_icone(fenetre: HWND, operation: u32) {
    let mut donnees: NOTIFYICONDATAW = std::mem::zeroed();
    donnees.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    donnees.hWnd = fenetre;
    donnees.uID = 1;
    donnees.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    donnees.uCallbackMessage = MESSAGE_ICONE;
    FENETRE.with_borrow(|f| {
        let Some(f) = f else { return };
        let nombre = f.appli.reglages.limites.len();
        let en_service = nombre > 0 && f.appli.erreur.is_none();
        donnees.hIcon = if en_service { f.icone_active } else { f.icone_repos };
        let bulle = if f.appli.erreur.is_some() {
            "Goulot : le pilote réseau ne répond pas".to_string()
        } else {
            match nombre {
                0 => "Goulot : aucune limite".to_string(),
                1 => "Goulot : 1 application limitée".to_string(),
                n => format!("Goulot : {n} applications limitées"),
            }
        };
        for (case, lettre) in donnees.szTip.iter_mut().zip(bulle.encode_utf16().take(127)) {
            *case = lettre;
        }
    });
    Shell_NotifyIconW(operation, &donnees);
}

unsafe extern "system" fn procedure(
    fenetre: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        MESSAGE_ICONE => {
            if matches!(lparam as u32, WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU) {
                ouvrir_menu(fenetre);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => {
            if message != 0 && message == BARRE_RECREEE.get() {
                poser_icone(fenetre, NIM_ADD);
            }
            DefWindowProcW(fenetre, message, wparam, lparam)
        }
    }
}

unsafe fn ouvrir_menu(fenetre: HWND) {
    if MENU_OUVERT.replace(true) {
        return;
    }
    let construit = FENETRE.with_borrow(|f| f.as_ref().map(|f| construire(&f.appli)));
    if let Some((menu, actions)) = construit {
        let mut souris = POINT { x: 0, y: 0 };
        GetCursorPos(&mut souris);
        // Sans cela, le menu ne se referme pas quand on clique ailleurs.
        SetForegroundWindow(fenetre);
        let choix = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            souris.x,
            souris.y,
            0,
            fenetre,
            null(),
        );
        PostMessageW(fenetre, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match usize::try_from(choix).ok().and_then(|c| c.checked_sub(1)).and_then(|c| actions.get(c)) {
            Some(Action::Quitter) => {
                DestroyWindow(fenetre);
            }
            Some(Action::Liberer(nom)) => changer(fenetre, nom, None),
            Some(Action::Regler(nom)) => regler(nom),
            Some(Action::Direct) => direct::ouvrir(),
            None => {}
        }
    }
    MENU_OUVERT.set(false);
}

/// Pose ou retire une limite, met l'icône à jour et signale une erreur du pilote.
unsafe fn changer(fenetre: HWND, nom: &str, ko: Option<u64>) {
    // L'emprunt est rendu avant d'afficher une boîte de message.
    let erreur = FENETRE.with_borrow_mut(|f| {
        f.as_mut().and_then(|f| {
            f.appli.limiter(nom, ko);
            f.appli.erreur.clone()
        })
    });
    poser_icone(fenetre, NIM_MODIFY);
    if let Some(message) = erreur {
        boite(&message);
    }
}

unsafe fn ligne(menu: HMENU, drapeaux: u32, identifiant: usize, texte: &str) {
    // Dans un menu, « & » souligne la lettre suivante : on le double pour l'afficher.
    let texte = large(&texte.replace('&', "&&"));
    AppendMenuW(menu, drapeaux, identifiant, texte.as_ptr());
}

unsafe fn construire(appli: &Appli) -> (HMENU, Vec<Action>) {
    let mut actions = Vec::new();
    let menu = CreatePopupMenu();
    ligne(menu, MF_STRING | MF_GRAYED, 0, &titre());
    if let Some(erreur) = &appli.erreur {
        ligne(menu, MF_STRING | MF_GRAYED, 0, erreur);
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());

    let limites = &appli.reglages.limites;
    if limites.is_empty() {
        ligne(menu, MF_STRING | MF_GRAYED, 0, "Aucune application limitée");
    }
    for (nom, ko) in limites {
        let sous_menu = CreatePopupMenu();
        actions.push(Action::Regler(nom.clone()));
        ligne(sous_menu, MF_STRING, actions.len(), "Changer la limite…");
        actions.push(Action::Liberer(nom.clone()));
        ligne(sous_menu, MF_STRING, actions.len(), "Sans limite");
        let constate = libelle_debit(appli.moteur.mesure(nom) / 1000);
        let texte = format!("{nom} : {} au plus (en ce moment {constate})", libelle_debit(*ko));
        ligne(menu, MF_POPUP, sous_menu as usize, &texte);
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());

    let autres = CreatePopupMenu();
    let mut vide = true;
    for nom in appli.moteur.applications() {
        if !limites.contains_key(&nom) {
            ligne(autres, MF_STRING, actions.len() + 1, &nom);
            actions.push(Action::Regler(nom));
            vide = false;
        }
    }
    if vide {
        ligne(autres, MF_STRING | MF_GRAYED, 0, "Aucune autre application connectée");
    }
    ligne(menu, MF_POPUP, autres as usize, "Limiter une application");
    actions.push(Action::Direct);
    ligne(menu, MF_STRING, actions.len(), "Débits en direct…");
    AppendMenuW(menu, MF_SEPARATOR, 0, null());

    actions.push(Action::Quitter);
    ligne(menu, MF_STRING, actions.len(), "Quitter Goulot");
    (menu, actions)
}

/// « Goulot 0.1.0 · construction n° 12 du 18/12/2026 » (standard du projet :
/// version et date de mise à jour toujours visibles).
fn titre() -> String {
    let construction = option_env!("GOULOT_CONSTRUCTION").unwrap_or("");
    // Date attendue sous la forme AAAA-MM-JJ, donnée par GitHub à la fabrication.
    let date: Vec<&str> = option_env!("GOULOT_DATE").unwrap_or("").split('-').collect();
    match (construction, date.as_slice()) {
        ("", _) | (_, [""]) => format!("Goulot {VERSION} · version de développement"),
        (n, [annee, mois, jour]) => format!("Goulot {VERSION} · construction n° {n} du {jour}/{mois}/{annee}"),
        (n, _) => format!("Goulot {VERSION} · construction n° {n}"),
    }
}
