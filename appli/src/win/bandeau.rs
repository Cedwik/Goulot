//! Le bandeau : une petite fenêtre toujours visible, au-dessus de la barre des
//! tâches, avec les valeurs choisies une à une.
//!
//! Elle est dessinée directement par Windows (GDI), sans page web : aucun
//! processus de navigateur ne tourne pour elle. Elle vit dans son propre fil,
//! relit ses valeurs toutes les deux secondes et ne redessine que ce qui change.

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use goulot_coeur::bandeau::{cases, Teinte};
use goulot_coeur::liaison::Demande;
use tauri::{AppHandle, Manager};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, EndPaint, FillRect, FrameRect, GetDC,
    GetMonitorInfoW, GetTextExtentPoint32W, InvalidateRect, LineTo, MonitorFromWindow, MoveToEx, ReleaseDC,
    SelectObject, SetBkMode, SetTextColor, TextOutW, CLEARTYPE_QUALITY, DEFAULT_CHARSET, FW_NORMAL, FW_SEMIBOLD, HDC,
    HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetMessageW, GetWindowRect, IsWindowVisible, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassExW, SetTimer, SetWindowPos, ShowWindow, TranslateMessage, HTCAPTION,
    HTCLIENT, HWND_TOPMOST, IDC_ARROW, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WM_APP,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_LBUTTONUP, WM_NCHITTEST,
    WM_NCLBUTTONDBLCLK, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP, WM_PAINT, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use super::{large, Lien};

/// Titre de la fenêtre : il sert aussi à la retrouver lors des essais.
const TITRE: &str = "Goulot, bandeau";
const CLASSE: &str = "Albatapp.Goulot.Bandeau";
/// Messages que les autres fils envoient au bandeau.
const MSG_AFFICHER: u32 = WM_APP + 1;
const MSG_REPLACER: u32 = WM_APP + 2;
const MSG_OUVRIR: u32 = WM_APP + 3;
/// Relecture des valeurs, en millisecondes.
const CADENCE: u32 = 2000;

// Couleurs de Goulot, écrites à la façon de Windows : 0x00BBVVRR.
const FOND: u32 = 0x0025_1910;
const BORD: u32 = 0x004B_3A2C;
const TEXTE: u32 = 0x00F5_EEE8;
const DISCRET: u32 = 0x00C3_B09F;
const PALE: u32 = 0x00AB_9684;
const VERT: u32 = 0x008A_D05F;
const VIOLET: u32 = 0x00F5_9CB7;
const ORANGE: u32 = 0x005A_A6F2;

/// La fenêtre du bandeau (0 : pas encore créée) et ce qu'elle montre.
static FENETRE: AtomicIsize = AtomicIsize::new(0);
static VISIBLE: AtomicBool = AtomicBool::new(false);

/// Un morceau de texte posé dans le bandeau.
#[derive(Clone, PartialEq)]
struct Morceau {
    x: i32,
    texte: Vec<u16>,
    gras: bool,
    couleur: u32,
}

struct Etat {
    app: AppHandle,
    morceaux: Vec<Morceau>,
    /// Ce qui est écrit, pour ne redessiner que lorsque cela change.
    ecrit: Vec<(String, bool, u32)>,
    largeur: i32,
    hauteur: i32,
    ppp: u32,
    normale: HFONT,
    grasse: HFONT,
    /// La croix qui masque le bandeau, dans les coordonnées de la fenêtre.
    croix: RECT,
    /// Tours de suite sans réponse du moteur.
    pannes: u32,
    /// La place de départ reste à choisir, une fois la largeur connue.
    a_placer: bool,
}

thread_local! {
    static ETAT: RefCell<Option<Etat>> = const { RefCell::new(None) };
}

/// Crée le bandeau dans son propre fil. `place` : là où l'utilisateur l'a laissé.
pub fn lancer(app: AppHandle, visible: bool, place: Option<(i32, i32)>) {
    std::thread::spawn(move || unsafe { fil(app, visible, place) });
}

/// Affiche ou masque le bandeau.
pub fn afficher(actif: bool) {
    VISIBLE.store(actif, Ordering::SeqCst);
    envoyer(MSG_AFFICHER, usize::from(actif));
}

/// Remet le bandeau à sa place de départ et l'affiche.
pub fn replacer() {
    VISIBLE.store(true, Ordering::SeqCst);
    envoyer(MSG_REPLACER, 0);
}

/// Goulot lancé une seconde fois : demande au premier d'ouvrir sa fenêtre.
/// `false` : le premier n'a pas (encore) de bandeau à qui le demander.
pub fn demander_ouverture() -> bool {
    unsafe {
        let fenetre = FindWindowW(large(CLASSE).as_ptr(), null());
        !fenetre.is_null() && PostMessageW(fenetre, MSG_OUVRIR, 0, 0) != 0
    }
}

pub fn visible() -> bool {
    VISIBLE.load(Ordering::SeqCst)
}

fn envoyer(message: u32, valeur: usize) {
    let fenetre = FENETRE.load(Ordering::SeqCst);
    if fenetre != 0 {
        unsafe { PostMessageW(fenetre as HWND, message, valeur, 0) };
    }
}

unsafe fn fil(app: AppHandle, visible: bool, place: Option<(i32, i32)>) {
    let module = GetModuleHandleW(null());
    let classe = large(CLASSE);
    let description = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(procedure),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: module,
        hIcon: null_mut(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        // Le fond est peint avec le reste : pas de clignotement.
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: classe.as_ptr(),
        hIconSm: null_mut(),
    };
    if RegisterClassExW(&description) == 0 {
        return;
    }
    ETAT.with(|etat| {
        *etat.borrow_mut() = Some(Etat {
            app,
            morceaux: Vec::new(),
            ecrit: Vec::new(),
            largeur: 0,
            hauteur: 0,
            ppp: 0,
            normale: null_mut(),
            grasse: null_mut(),
            croix: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            pannes: 0,
            a_placer: place.is_none(),
        });
    });
    // Toujours devant, absente de la barre des tâches et du changement de fenêtre (Alt+Tab).
    let (x, y) = place.unwrap_or((0, 0));
    let fenetre = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        classe.as_ptr(),
        large(TITRE).as_ptr(),
        WS_POPUP,
        x,
        y,
        200,
        30,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    if fenetre.is_null() {
        return;
    }
    FENETRE.store(fenetre as isize, Ordering::SeqCst);
    VISIBLE.store(visible, Ordering::SeqCst);
    relire(fenetre);
    if visible {
        ShowWindow(fenetre, SW_SHOWNOACTIVATE);
    }
    SetTimer(fenetre, 1, CADENCE, None);
    let mut message: MSG = std::mem::zeroed();
    while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
}

/// Demande ses valeurs au moteur, puis remet le bandeau à leur mesure.
unsafe fn relire(fenetre: HWND) {
    let Some(app) = ETAT.with(|etat| etat.try_borrow().ok().and_then(|e| e.as_ref().map(|e| e.app.clone()))) else {
        return;
    };
    // L'échange avec le moteur se fait sans tenir l'état du bandeau.
    let reponse = app.state::<Lien>().demander(Demande::Bandeau);
    ETAT.with(|etat| {
        let Ok(mut etat) = etat.try_borrow_mut() else { return };
        let Some(etat) = etat.as_mut() else { return };
        let ecrit: Vec<(String, bool, u32)> = match &reponse {
            Ok(valeurs) => {
                etat.pannes = 0;
                let cases = cases(valeurs);
                if cases.is_empty() {
                    vec![("Bandeau vide : choisissez des valeurs dans Goulot".to_string(), false, DISCRET)]
                } else {
                    cases
                        .into_iter()
                        .flat_map(|case| {
                            let couleur = match case.teinte {
                                Teinte::Vert => VERT,
                                Teinte::Violet => VIOLET,
                                Teinte::Orange => ORANGE,
                                Teinte::Neutre => TEXTE,
                            };
                            [(case.qui, false, DISCRET), (case.quoi.to_string(), false, PALE), (case.chiffre, true, couleur)]
                        })
                        .collect()
                }
            }
            // Moteur absent : il est relancé tout seul. Après trois tours sans
            // réponse, on le dit plutôt que de laisser des valeurs figées.
            Err(_) => {
                etat.pannes += 1;
                if etat.pannes < 3 {
                    return;
                }
                vec![("Moteur arrêté : ouvrez Goulot".to_string(), false, DISCRET)]
            }
        };
        let ppp = GetDpiForWindow(fenetre).max(96);
        if ecrit == etat.ecrit && ppp == etat.ppp {
            return;
        }
        if ppp != etat.ppp {
            etat.polices(ppp);
        }
        etat.ecrit = ecrit;
        etat.disposer(fenetre);
    });
}

impl Etat {
    /// Longueur à l'échelle de l'écran : 96 points par pouce valent 100 %.
    fn px(&self, longueur: i32) -> i32 {
        (longueur * self.ppp as i32 + 48) / 96
    }

    unsafe fn polices(&mut self, ppp: u32) {
        self.ppp = ppp;
        for police in [self.normale, self.grasse] {
            if !police.is_null() {
                DeleteObject(police);
            }
        }
        let nom = large("Segoe UI");
        let hauteur = -self.px(12);
        let creer = |graisse: i32| {
            CreateFontW(hauteur, 0, 0, 0, graisse, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, nom.as_ptr())
        };
        self.normale = creer(FW_NORMAL as i32);
        self.grasse = creer(FW_SEMIBOLD as i32);
    }

    /// Place chaque morceau de texte, puis donne à la fenêtre la largeur du tout.
    unsafe fn disposer(&mut self, fenetre: HWND) {
        let contexte = GetDC(fenetre);
        let mut x = self.px(10);
        let mut morceaux = Vec::with_capacity(self.ecrit.len());
        for (rang, (texte, gras, couleur)) in self.ecrit.iter().enumerate() {
            // Entre deux valeurs, un espace plus large qu'entre les trois morceaux d'une valeur.
            if rang > 0 {
                x += self.px(if rang % 3 == 0 { 14 } else { 5 });
            }
            let lettres: Vec<u16> = texte.encode_utf16().collect();
            let mut taille = SIZE { cx: 0, cy: 0 };
            SelectObject(contexte, if *gras { self.grasse } else { self.normale });
            GetTextExtentPoint32W(contexte, lettres.as_ptr(), lettres.len() as i32, &mut taille);
            morceaux.push(Morceau { x, texte: lettres, gras: *gras, couleur: *couleur });
            x += taille.cx;
        }
        ReleaseDC(fenetre, contexte);
        self.morceaux = morceaux;
        self.hauteur = self.px(30);
        let cote = self.px(22);
        let gauche = x + self.px(6);
        let haut = (self.hauteur - cote) / 2;
        self.croix = RECT { left: gauche, top: haut, right: gauche + cote, bottom: haut + cote };
        let largeur = gauche + cote + self.px(4);

        let mut cadre = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        GetWindowRect(fenetre, &mut cadre);
        let ecran = ecran(fenetre, MONITOR_DEFAULTTONEAREST);
        let (mut gauche, mut haut) = (cadre.left, cadre.top);
        if self.a_placer {
            // Place de départ : en bas à droite, juste au-dessus de la barre des tâches.
            let travail = ecran_de_travail(fenetre);
            gauche = travail.right - largeur - self.px(14);
            haut = travail.bottom - self.hauteur - self.px(10);
            self.a_placer = false;
        } else if self.largeur != 0 && largeur != self.largeur && cadre.left + self.largeur / 2 > (ecran.left + ecran.right) / 2 {
            // Posé dans la moitié droite de l'écran, le bandeau grandit vers la gauche.
            gauche = cadre.right - largeur;
        }
        // Un écran débranché ne doit pas laisser le bandeau hors de vue.
        if gauche + largeur <= ecran.left || gauche >= ecran.right || haut + self.hauteur <= ecran.top || haut >= ecran.bottom {
            let travail = ecran_de_travail(fenetre);
            gauche = travail.right - largeur - self.px(14);
            haut = travail.bottom - self.hauteur - self.px(10);
        }
        self.largeur = largeur;
        SetWindowPos(fenetre, HWND_TOPMOST, gauche, haut, largeur, self.hauteur, SWP_NOACTIVATE);
        InvalidateRect(fenetre, null(), 0);
    }

    unsafe fn peindre(&self, contexte: HDC) {
        let tout = RECT { left: 0, top: 0, right: self.largeur, bottom: self.hauteur };
        let fond = CreateSolidBrush(FOND);
        FillRect(contexte, &tout, fond);
        DeleteObject(fond);
        let bord = CreateSolidBrush(BORD);
        FrameRect(contexte, &tout, bord);
        DeleteObject(bord);
        SetBkMode(contexte, TRANSPARENT as i32);
        // Le texte est centré en hauteur : une ligne fait environ 16 pour une police de 12.
        let haut = (self.hauteur - self.px(16)) / 2;
        for morceau in &self.morceaux {
            SelectObject(contexte, if morceau.gras { self.grasse } else { self.normale });
            SetTextColor(contexte, morceau.couleur);
            TextOutW(contexte, morceau.x, haut, morceau.texte.as_ptr(), morceau.texte.len() as i32);
        }
        // La croix : deux traits.
        let trait_ = CreatePen(PS_SOLID, self.px(1).max(1), PALE);
        let avant = SelectObject(contexte, trait_);
        let marge = self.px(7);
        let (g, h, d, b) = (self.croix.left + marge, self.croix.top + marge, self.croix.right - marge, self.croix.bottom - marge);
        let mut depart = POINT { x: 0, y: 0 };
        MoveToEx(contexte, g, h, &mut depart);
        LineTo(contexte, d + 1, b + 1);
        MoveToEx(contexte, d, h, &mut depart);
        LineTo(contexte, g - 1, b + 1);
        SelectObject(contexte, avant);
        DeleteObject(trait_);
    }
}

unsafe fn ecran(fenetre: HWND, defaut: u32) -> RECT {
    informations(fenetre, defaut).rcMonitor
}

/// La partie de l'écran principal que la barre des tâches laisse libre.
unsafe fn ecran_de_travail(fenetre: HWND) -> RECT {
    informations(fenetre, MONITOR_DEFAULTTOPRIMARY).rcWork
}

unsafe fn informations(fenetre: HWND, defaut: u32) -> MONITORINFO {
    let mut infos: MONITORINFO = std::mem::zeroed();
    infos.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    // « Écran principal » : demandé sans fenêtre, Windows le donne toujours.
    let cible = if defaut == MONITOR_DEFAULTTOPRIMARY { null_mut() } else { fenetre };
    GetMonitorInfoW(MonitorFromWindow(cible, defaut), &mut infos);
    infos
}

/// Coordonnées d'un message de souris : deux nombres signés de 16 bits.
fn point(lparam: LPARAM) -> (i32, i32) {
    ((lparam & 0xFFFF) as i16 as i32, ((lparam >> 16) & 0xFFFF) as i16 as i32)
}

fn application() -> Option<AppHandle> {
    ETAT.with(|etat| etat.try_borrow().ok().and_then(|e| e.as_ref().map(|e| e.app.clone())))
}

unsafe extern "system" fn procedure(fenetre: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => {
            if IsWindowVisible(fenetre) != 0 {
                relire(fenetre);
            }
            0
        }
        WM_PAINT => {
            let mut peinture: PAINTSTRUCT = std::mem::zeroed();
            let contexte = BeginPaint(fenetre, &mut peinture);
            ETAT.with(|etat| {
                if let Ok(etat) = etat.try_borrow() {
                    if let Some(etat) = etat.as_ref() {
                        etat.peindre(contexte);
                    }
                }
            });
            EndPaint(fenetre, &peinture);
            0
        }
        WM_ERASEBKGND => 1,
        // Tout le bandeau se glisse comme une barre de titre, sauf la croix.
        WM_NCHITTEST => {
            let (x, y) = point(lparam);
            let mut cadre = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetWindowRect(fenetre, &mut cadre);
            let (x, y) = (x - cadre.left, y - cadre.top);
            let sur_la_croix = ETAT.with(|etat| {
                etat.try_borrow()
                    .ok()
                    .and_then(|e| e.as_ref().map(|e| e.croix))
                    .is_some_and(|c| (c.left..c.right).contains(&x) && (c.top..c.bottom).contains(&y))
            });
            (if sur_la_croix { HTCLIENT } else { HTCAPTION }) as LRESULT
        }
        // La croix masque le bandeau ; le choix est retenu.
        WM_LBUTTONUP => {
            if let Some(app) = application() {
                let _ = super::regler_bandeau(&app, false);
            }
            0
        }
        // Double-clic ou clic droit : ouvre Goulot.
        WM_NCLBUTTONDBLCLK | WM_NCRBUTTONUP | MSG_OUVRIR => {
            if let Some(app) = application() {
                super::ouvrir_goulot(&app);
            }
            0
        }
        WM_NCRBUTTONDOWN => 0,
        // Fin d'un déplacement : la nouvelle place est retenue.
        WM_EXITSIZEMOVE => {
            let mut cadre = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if GetWindowRect(fenetre, &mut cadre) != 0 {
                if let Some(app) = application() {
                    let _ = app.state::<Lien>().demander(Demande::BandeauPlace { x: cadre.left, y: cadre.top });
                }
            }
            0
        }
        // Changement d'écran ou d'échelle : texte et place sont refaits.
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            ETAT.with(|etat| {
                if let Ok(mut etat) = etat.try_borrow_mut() {
                    if let Some(etat) = etat.as_mut() {
                        etat.ecrit.clear();
                    }
                }
            });
            relire(fenetre);
            0
        }
        MSG_AFFICHER => {
            if wparam != 0 {
                relire(fenetre);
                ShowWindow(fenetre, SW_SHOWNOACTIVATE);
                SetWindowPos(fenetre, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            } else {
                ShowWindow(fenetre, SW_HIDE);
            }
            0
        }
        MSG_REPLACER => {
            ETAT.with(|etat| {
                if let Ok(mut etat) = etat.try_borrow_mut() {
                    if let Some(etat) = etat.as_mut() {
                        etat.a_placer = true;
                        etat.ecrit.clear();
                    }
                }
            });
            relire(fenetre);
            ShowWindow(fenetre, SW_SHOWNOACTIVATE);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(fenetre, message, wparam, lparam),
    }
}
