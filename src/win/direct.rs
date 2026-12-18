//! La fenêtre « Débits en direct » : téléchargement et envoi de chaque
//! programme, rafraîchis chaque seconde. Un double-clic sur une ligne ouvre
//! le curseur pour limiter ce programme. Le comptage ne tourne que tant que
//! la fenêtre est ouverte.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::time::Instant;

use goulot::debits::{self, Cumuls};
use goulot::reglages::{libelle_debit, libelle_octets};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DeleteObject, GetSysColor, GetSysColorBrush,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_LISTVIEW_CLASSES, INITCOMMONCONTROLSEX, LVCOLUMNW, LVITEMW, NMHDR,
    NMITEMACTIVATE, NMLVCUSTOMDRAW,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, KillTimer, LoadCursorW, RegisterClassW,
    SendMessageW, SetForegroundWindow, SetTimer, ShowWindow, SystemParametersInfoW, HMENU,
    IDC_ARROW, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SPI_GETWORKAREA, SW_SHOWNORMAL,
    WM_DESTROY, WM_NOTIFY, WM_SETFONT, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CHILD,
    WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};

use super::icone::{avec_appli, regler};
use super::{boite, large};

// Messages, styles et codes de la liste (« list view »).
const LISTE_BASE: u32 = 0x1000;
const COMPTER_LIGNES: u32 = LISTE_BASE + 4;
const RETIRER_LIGNE: u32 = LISTE_BASE + 8;
const STYLE_ETENDU: u32 = LISTE_BASE + 54;
const AJOUTER_LIGNE: u32 = LISTE_BASE + 77;
const AJOUTER_COLONNE: u32 = LISTE_BASE + 97;
const POSER_TEXTE: u32 = LISTE_BASE + 116;
const EN_COLONNES: u32 = 0x0001;
const UNE_SELECTION: u32 = 0x0004;
const SELECTION_VISIBLE: u32 = 0x0008;
const ENTETES_FIXES: u32 = 0x8000;
const LIGNE_ENTIERE: isize = 0x20;
const SANS_SCINTILLEMENT: isize = 0x1_0000;
const DOUBLE_CLIC: i32 = -3;
const DESSIN_PERSONNALISE: i32 = -12;
const AVANT_DESSIN: u32 = 0x1;
const AVANT_LIGNE: u32 = 0x1_0001;
const PREVENIR_PAR_LIGNE: LRESULT = 0x20;
const COULEURS_CHANGEES: LRESULT = 0x2;
const COULEUR_FENETRE: i32 = 5;
const COULEUR_FOND_BOUTON: i32 = 15;
const MINUTERIE: usize = 1;

thread_local! {
    static FENETRE: Cell<isize> = const { Cell::new(0) };
    static LISTE: Cell<isize> = const { Cell::new(0) };
    static POLICE: Cell<isize> = const { Cell::new(0) };
    static AVANT: RefCell<Option<(Cumuls, Instant)>> = const { RefCell::new(None) };
    /// Nom du programme de chaque ligne affichée, pour le double-clic.
    static NOMS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Ouvre la fenêtre, ou la ramène devant si elle existe déjà.
pub unsafe fn ouvrir() {
    if FENETRE.get() != 0 {
        ShowWindow(FENETRE.get() as HWND, SW_SHOWNORMAL);
        SetForegroundWindow(FENETRE.get() as HWND);
        return;
    }
    if let Some(Err(message)) = avec_appli(|a| a.moteur.surveiller(true)) {
        boite(&message);
        return;
    }
    let instance = GetModuleHandleW(null());
    let classe = large("GoulotDirect");
    let mut wc: WNDCLASSW = std::mem::zeroed();
    wc.lpfnWndProc = Some(procedure);
    wc.hInstance = instance;
    wc.lpszClassName = classe.as_ptr();
    wc.hbrBackground = GetSysColorBrush(COULEUR_FOND_BOUTON);
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    RegisterClassW(&wc);
    let controles = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES,
    };
    InitCommonControlsEx(&controles);

    let ppp = GetDpiForSystem() as i32;
    let e = |v: i32| v * ppp / 96;
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let mut cadre = RECT { left: 0, top: 0, right: e(500), bottom: e(446) };
    AdjustWindowRectEx(&mut cadre, style, 0, 0);
    let (largeur, hauteur) = (cadre.right - cadre.left, cadre.bottom - cadre.top);
    let mut zone: RECT = std::mem::zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut zone as *mut RECT).cast(), 0);
    let fenetre = CreateWindowExW(
        0,
        classe.as_ptr(),
        large("Goulot : débits en direct").as_ptr(),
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
        let _ = avec_appli(|a| a.moteur.surveiller(false));
        return;
    }

    let mut mesures: NONCLIENTMETRICSW = std::mem::zeroed();
    mesures.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
    SystemParametersInfoW(
        SPI_GETNONCLIENTMETRICS,
        mesures.cbSize,
        (&mut mesures as *mut NONCLIENTMETRICSW).cast(),
        0,
    );
    let police = CreateFontIndirectW(&mesures.lfMessageFont);
    POLICE.set(police as isize);

    let liste = CreateWindowExW(
        0,
        large("SysListView32").as_ptr(),
        null(),
        WS_CHILD | WS_VISIBLE | EN_COLONNES | UNE_SELECTION | SELECTION_VISIBLE | ENTETES_FIXES,
        0,
        0,
        e(500),
        e(418),
        fenetre,
        null_mut::<core::ffi::c_void>() as HMENU,
        instance,
        null(),
    );
    SendMessageW(liste, WM_SETFONT, police as usize, 1);
    SendMessageW(liste, STYLE_ETENDU, 0, LIGNE_ENTIERE | SANS_SCINTILLEMENT);
    // (titre, largeur, aligné à droite)
    let colonnes = [
        ("Application", 190, false),
        ("Téléchargement", 110, true),
        ("Envoi", 95, true),
        ("Limite", 80, true),
    ];
    for (i, (titre, taille, a_droite)) in colonnes.iter().enumerate() {
        let mut texte = large(titre);
        let mut colonne: LVCOLUMNW = std::mem::zeroed();
        colonne.mask = 0x1 | 0x2 | 0x4 | 0x8; // alignement, largeur, texte, numéro
        colonne.fmt = if *a_droite { 1 } else { 0 };
        colonne.cx = e(*taille);
        colonne.pszText = texte.as_mut_ptr();
        colonne.iSubItem = i as i32;
        SendMessageW(liste, AJOUTER_COLONNE, i, &colonne as *const LVCOLUMNW as isize);
    }
    let aide = CreateWindowExW(
        0,
        large("STATIC").as_ptr(),
        large("Double-clic sur une ligne pour régler sa limite.").as_ptr(),
        WS_CHILD | WS_VISIBLE,
        e(8),
        e(423),
        e(484),
        e(18),
        fenetre,
        null_mut::<core::ffi::c_void>() as HMENU,
        instance,
        null(),
    );
    SendMessageW(aide, WM_SETFONT, police as usize, 1);

    FENETRE.set(fenetre as isize);
    LISTE.set(liste as isize);
    AVANT.set(None);
    rafraichir();
    SetTimer(fenetre, MINUTERIE, 1000, None);
    ShowWindow(fenetre, SW_SHOWNORMAL);
    SetForegroundWindow(fenetre);
}

/// Relit les compteurs et met la liste à jour, ligne par ligne.
unsafe fn rafraichir() {
    let maintenant = Instant::now();
    let Some((cumuls, limites, mesures)) = avec_appli(|a| {
        let limites = a.reglages.limites.clone();
        let mesures: HashMap<String, u64> =
            limites.keys().map(|nom| (nom.clone(), a.moteur.mesure(nom))).collect();
        (a.moteur.cumuls(), limites, mesures)
    }) else {
        return;
    };
    let lignes = AVANT.with_borrow_mut(|avant| {
        let lignes = match avant.as_ref() {
            Some((anciens, instant)) => debits::lignes(
                anciens,
                &cumuls,
                maintenant.duration_since(*instant).as_secs_f64(),
                &limites,
                &mesures,
            ),
            None => debits::lignes(&cumuls, &cumuls, 1.0, &limites, &mesures),
        };
        *avant = Some((cumuls, maintenant));
        lignes
    });

    let liste = LISTE.get() as HWND;
    let mut presentes = SendMessageW(liste, COMPTER_LIGNES, 0, 0).max(0) as usize;
    while presentes > lignes.len() {
        presentes -= 1;
        SendMessageW(liste, RETIRER_LIGNE, presentes, 0);
    }
    for (i, l) in lignes.iter().enumerate() {
        let textes = [
            l.nom.clone(),
            libelle_octets(l.recu),
            libelle_octets(l.envoye),
            l.limite_ko.map_or(String::new(), libelle_debit),
        ];
        for (colonne, texte) in textes.iter().enumerate() {
            let mut texte = large(texte);
            let mut case: LVITEMW = std::mem::zeroed();
            case.mask = 0x1; // texte
            case.iItem = i as i32;
            case.iSubItem = colonne as i32;
            case.pszText = texte.as_mut_ptr();
            let adresse = &case as *const LVITEMW as isize;
            if colonne == 0 && i >= presentes {
                SendMessageW(liste, AJOUTER_LIGNE, 0, adresse);
            } else {
                SendMessageW(liste, POSER_TEXTE, i, adresse);
            }
        }
    }
    NOMS.set(lignes.into_iter().map(|l| l.nom).collect());
}

/// Couleur d'une ligne sur deux : celle du fond, très légèrement assombrie.
unsafe fn couleur_alternee() -> u32 {
    let fond = GetSysColor(COULEUR_FENETRE);
    let canal = |decalage: u32| ((fond >> decalage) & 0xff).saturating_sub(11) << decalage;
    canal(0) | canal(8) | canal(16)
}

unsafe extern "system" fn procedure(
    fenetre: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TIMER => {
            rafraichir();
            0
        }
        WM_NOTIFY => {
            let entete = &*(lparam as *const NMHDR);
            if entete.hwndFrom as isize == LISTE.get() {
                match entete.code as i32 {
                    DOUBLE_CLIC => {
                        let clic = &*(lparam as *const NMITEMACTIVATE);
                        let nom = usize::try_from(clic.iItem)
                            .ok()
                            .and_then(|i| NOMS.with_borrow(|noms| noms.get(i).cloned()));
                        if let Some(nom) = nom {
                            regler(&nom);
                            if FENETRE.get() != 0 {
                                rafraichir();
                            }
                        }
                        return 0;
                    }
                    DESSIN_PERSONNALISE => {
                        let dessin = &mut *(lparam as *mut NMLVCUSTOMDRAW);
                        if dessin.nmcd.dwDrawStage == AVANT_DESSIN {
                            return PREVENIR_PAR_LIGNE;
                        }
                        if dessin.nmcd.dwDrawStage == AVANT_LIGNE {
                            if dessin.nmcd.dwItemSpec % 2 == 1 {
                                dessin.clrTextBk = couleur_alternee();
                            }
                            return COULEURS_CHANGEES;
                        }
                    }
                    _ => {}
                }
            }
            DefWindowProcW(fenetre, message, wparam, lparam)
        }
        WM_DESTROY => {
            KillTimer(fenetre, MINUTERIE);
            FENETRE.set(0);
            LISTE.set(0);
            AVANT.set(None);
            // Fenêtre fermée : plus aucune copie de paquet n'est demandée au pilote.
            let _ = avec_appli(|a| a.moteur.surveiller(false));
            DeleteObject(POLICE.replace(0) as *mut core::ffi::c_void);
            0
        }
        _ => DefWindowProcW(fenetre, message, wparam, lparam),
    }
}
