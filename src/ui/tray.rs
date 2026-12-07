//! Menu de l'icône (clic droit dans la zone de notification), dessiné dans la DA de l'app
//! au lieu du menu de Windows. Fenêtre éphémère : Direct2D et polices sont créés à
//! l'ouverture et tout est libéré à la fermeture (rien ne reste en mémoire).

use super::*;
use crate::upload::Kind;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

const ROW: f32 = 34.0;
const SEP: f32 = 9.0;
const HEAD: f32 = 50.0;
const PAD: f32 = 6.0;

const IC_TEXT: &str = "\u{E8D2}";
const IC_DOC: &str = "\u{E8A5}";
const IC_POWER: &str = "\u{E7E8}";

enum Right {
    None,
    Keys(String),
    Dest(String),
}

enum Row {
    Item { icon: &'static str, label: &'static str, right: Right, cmd: usize, enabled: bool },
    Sep,
}

struct Tray {
    hwnd: HWND,
    main: HWND,
    _factory: ID2D1Factory,
    _dwrite: IDWriteFactory,
    fonts: Fonts,
    rt: Option<ID2D1HwndRenderTarget>,
    w: f32,
    h: f32,
    rows: Vec<Row>,
    hover: Option<usize>,
    hits: Vec<(R, Act)>,
    own_border: bool,
    opened: std::time::Instant,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

fn with_tray<T>(f: impl FnOnce(&mut Tray) -> T) -> Option<T> {
    TRAY.with(|t| t.try_borrow_mut().ok().and_then(|mut t| t.as_mut().map(f)))
}

fn rows() -> Vec<Row> {
    let c = config::get();
    let gif = crate::recorder::is_running();
    let item = |icon, label, right, cmd, enabled| Row::Item { icon, label, right, cmd, enabled };
    vec![
        item(IC_CROP, "Capturer une zone", Right::Keys(config::hotkey_text(c.hk_region)), crate::CMD_REGION, true),
        item(IC_FULL, "Capturer l'écran entier", Right::Keys(config::hotkey_text(c.hk_full)), crate::CMD_FULL, true),
        item(IC_TEXT, "Copier le texte d'une zone", Right::None, crate::CMD_TEXT, true),
        item(IC_GIF, if gif { "Arrêter le GIF" } else { "Enregistrer un GIF" }, Right::Keys(config::hotkey_text(c.hk_gif)), crate::CMD_GIF, true),
        Row::Sep,
        item(IC_UPLOAD, "Envoyer la dernière capture", Right::Dest(crate::dest_for(Kind::Image).name()), crate::ID_SEND_LAST, crate::has_last()),
        item(IC_DOC, "Envoyer un fichier…", Right::Dest(crate::dest_for(Kind::File).name()), crate::CMD_SEND_FILE, true),
        item(IC_PASTE, "Envoyer le texte copié", Right::Dest(crate::dest_for(Kind::Text).name()), crate::CMD_SEND_TEXT, true),
        Row::Sep,
        item(IC_FOLDER, "Ouvrir le dossier des captures", Right::None, crate::CMD_FOLDER, c.save),
        item(IC_HISTORY, "Historique", Right::None, crate::CMD_HISTORY, true),
        item(IC_HOME, "Ouvrir ScreenApp", Right::None, crate::CMD_OPEN, true),
        Row::Sep,
        item(IC_POWER, "Quitter ScreenApp", Right::None, crate::CMD_QUIT, true),
    ]
}

/// Largeur des touches dessinées (même calcul que `Painter::keycaps`).
unsafe fn keys_width(f: &Fonts, text: &str) -> f32 {
    let parts: Vec<&str> = text.split('+').filter(|p| !p.is_empty()).collect();
    parts.iter().map(|p| measure_text(p, &f.key) + 16.0).sum::<f32>() + 6.0 * parts.len().saturating_sub(1) as f32
}

/// Taille du menu (DIP) : assez large pour le plus long libellé, jamais coupé.
unsafe fn menu_size(f: &Fonts, rows: &[Row]) -> (f32, f32) {
    let mut w = 300.0f32;
    let mut h = PAD + HEAD + SEP + PAD;
    for row in rows {
        match row {
            Row::Sep => h += SEP,
            Row::Item { label, right, .. } => {
                h += ROW;
                let rw = match right {
                    Right::None => 0.0,
                    Right::Keys(k) => 32.0 + keys_width(f, k),
                    Right::Dest(d) => 32.0 + measure_text(d, &f.small_line),
                };
                w = w.max(PAD + 40.0 + measure_text(label, &f.body) + rw + 12.0 + PAD);
            }
        }
    }
    (w.min(560.0).ceil(), h)
}

/// Ouvre le menu près du curseur. Faux si Direct2D est indisponible (le menu de Windows prend le relais).
pub fn tray_menu(main: HWND) -> bool {
    let mut pt = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut pt) };
    open_at(main, pt)
}

fn open_at(main: HWND, pt: POINT) -> bool {
    unsafe {
        // Un même clic peut arriver deux fois (WM_RBUTTONUP puis WM_CONTEXTMENU) : on garde le premier.
        if with_tray(|t| t.opened.elapsed() < std::time::Duration::from_millis(400)).unwrap_or(false) {
            return true;
        }
        close_tray(false);

        let hinst = GetModuleHandleW(null());
        let class = wide("ScreenAppTrayMenu");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(tray_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);
        let Ok(factory) = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) else { return false };
        let Ok(dwrite) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else { return false };
        let Some(fonts) = make_fonts(&dwrite) else { return false };
        let rows = rows();
        let (w, h) = menu_size(&fonts, &rows);

        // Moniteur du curseur : échelle et zone de travail (hors barre des tâches).
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let s = dx.max(96) as f32 / 96.0;
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let (pw, ph) = ((w * s).ceil() as i32, (h * s).ceil() as i32);
        // À droite du curseur s'il y a la place, sinon à gauche ; au-dessus près de la barre des tâches.
        let x = if pt.x + pw <= wa.right { pt.x } else { pt.x - pw };
        let y = if pt.y + ph <= wa.bottom { pt.y } else { pt.y - ph };
        let x = x.clamp(wa.left, (wa.right - pw).max(wa.left));
        let y = y.clamp(wa.top, (wa.bottom - ph).max(wa.top));

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.as_ptr(),
            wide("ScreenApp").as_ptr(),
            WS_POPUP,
            x,
            y,
            pw,
            ph,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return false;
        }
        // Windows 11 : coins arrondis et bordure du système, à la couleur des bordures de l'app.
        let round: i32 = 2; // DWMWCP_ROUND
        let rounded = DwmSetWindowAttribute(hwnd, 33, &round as *const i32 as _, 4) == 0;
        if rounded {
            let st = P().stroke;
            let border = ((st.b * 255.0) as u32) << 16 | ((st.g * 255.0) as u32) << 8 | (st.r * 255.0) as u32;
            DwmSetWindowAttribute(hwnd, 34, &border as *const u32 as _, 4);
        }
        TRAY.with(|t| {
            *t.borrow_mut() = Some(Tray {
                hwnd,
                main,
                _factory: factory,
                _dwrite: dwrite,
                fonts,
                rt: None,
                w,
                h,
                rows,
                hover: None,
                hits: Vec::new(),
                own_border: !rounded,
                opened: std::time::Instant::now(),
            })
        });
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        // Filet de sécurité si Windows refuse le premier plan : un clic ailleurs ferme le menu.
        SetTimer(hwnd, 1, 150, None);
        true
    }
}

/// Ferme le menu s'il est ouvert. `flush` : attend que l'écran ne le montre plus (avant une capture).
unsafe fn close_tray(flush: bool) -> bool {
    let Some(t) = TRAY.with(|t| t.try_borrow_mut().ok().and_then(|mut t| t.take())) else { return false };
    KillTimer(t.hwnd, 1);
    ShowWindow(t.hwnd, SW_HIDE);
    if flush {
        DwmFlush();
        DwmFlush();
    }
    DestroyWindow(t.hwnd);
    drop(t);
    crate::trim_memory();
    true
}

/// Raccourci de capture pressé menu ouvert : le menu disparaît avant la photo de l'écran.
pub fn close_tray_menu() -> bool {
    unsafe { close_tray(true) }
}

unsafe fn pick(i: usize) {
    let Some(Some((main, cmd))) = with_tray(|t| match t.rows.get(i) {
        Some(Row::Item { cmd, enabled: true, .. }) => Some((t.main, *cmd)),
        _ => None,
    }) else {
        return;
    };
    close_tray(true);
    PostMessageW(main, WM_COMMAND, cmd, 0);
}

unsafe fn render_tray(t: &mut Tray) {
    if t.rt.is_none() {
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(t.hwnd, &mut rc);
        let dpi = GetDpiForWindow(t.hwnd).max(96) as f32;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_UNKNOWN, alphaMode: D2D1_ALPHA_MODE_UNKNOWN },
            dpiX: dpi,
            dpiY: dpi,
            ..Default::default()
        };
        let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: windows::Win32::Foundation::HWND(t.hwnd as _),
            pixelSize: D2D_SIZE_U { width: rc.right as u32, height: rc.bottom as u32 },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        t.rt = t._factory.CreateHwndRenderTarget(&props, &hprops).ok();
        if let Some(rt) = &t.rt {
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
        }
    }
    let Some(rt) = t.rt.clone() else { return };
    let mut hits = Vec::new();
    rt.BeginDraw();
    rt.Clear(Some(&P().card));
    {
        let mut p = Painter { rt: &rt, f: &t.fonts, hits: &mut hits, hover: t.hover.map(|i| Act::TrayPick(i as u8)) };
        let (w, h) = (t.w, t.h);
        if t.own_border {
            p.stroke(R::new(0.0, 0.0, w, h), 0.0, P().stroke, 1.0);
        }
        // En-tête : logo, nom, état.
        p.logo(R::new(14.0, PAD + 11.0, 28.0, 28.0));
        p.left("ScreenApp", &p.f.body_bold, R::new(54.0, PAD + 7.0, w - 70.0, 20.0), P().text);
        let gif = crate::recorder::is_running();
        if let Some(b) = p.brush(if gif { P().accent } else { P().good }) {
            let e = D2D1_ELLIPSE { point: D2D_POINT_2F { x: 58.0, y: PAD + 36.0 }, radiusX: 3.0, radiusY: 3.0 };
            p.rt.FillEllipse(&e, &b);
        }
        p.left(if gif { "GIF en cours" } else { "Prête" }, &p.f.small_line, R::new(67.0, PAD + 27.0, w - 80.0, 18.0), P().muted);
        let mut y = PAD + HEAD;
        p.separator(12.0, y + 4.0, w - 24.0);
        y += SEP;
        for (i, row) in t.rows.iter().enumerate() {
            match row {
                Row::Sep => {
                    p.separator(12.0, y + 4.0, w - 24.0);
                    y += SEP;
                }
                Row::Item { icon, label, right, cmd, enabled } => {
                    let r = R::new(PAD, y, w - 2.0 * PAD, ROW);
                    let hov = *enabled && p.hit(r, Act::TrayPick(i as u8));
                    if hov {
                        p.fill(r, R_CTRL, P().card_hover);
                    }
                    let quit = *cmd == crate::CMD_QUIT;
                    let ic = if !enabled {
                        P().subtle
                    } else if hov && quit {
                        P().danger
                    } else if hov {
                        P().accent
                    } else {
                        P().muted
                    };
                    p.center(icon, &p.f.icon, R::new(r.x + 8.0, r.y, 22.0, ROW), ic);
                    let lw = measure_text(label, &p.f.body);
                    p.left(label, &p.f.body, R::new(r.x + 40.0, r.y, lw + 8.0, ROW), if *enabled { P().text } else { P().subtle });
                    let rr = R::new(r.x + 40.0 + lw + 24.0, r.y, (r.w - 40.0 - lw - 24.0 - 10.0).max(0.0), ROW);
                    match right {
                        Right::None => {}
                        Right::Keys(k) => p.keycaps(rr, k),
                        Right::Dest(d) => p.text(d, &p.f.small_line, rr, P().subtle, DWRITE_TEXT_ALIGNMENT_TRAILING),
                    }
                    y += ROW;
                }
            }
        }
    }
    if rt.EndDraw(None, None).is_err() {
        t.rt = None;
    }
    t.hits = hits;
}

fn item_index(a: Act) -> Option<usize> {
    match a {
        Act::TrayPick(i) => Some(i as usize),
        _ => None,
    }
}

unsafe fn tray_redraw() {
    if let Some(h) = with_tray(|t| t.hwnd) {
        InvalidateRect(h, null(), 0);
    }
}

/// Clavier : flèches pour se déplacer (éléments actifs seulement), Entrée pour choisir.
unsafe fn step(dir: i32) {
    with_tray(|t| {
        let ok: Vec<usize> = t.rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Item { enabled: true, .. })).map(|(i, _)| i).collect();
        if ok.is_empty() {
            return;
        }
        let pos = t.hover.and_then(|h| ok.iter().position(|&i| i == h));
        let next = match (pos, dir) {
            (None, d) if d > 0 => 0,
            (None, _) => ok.len() - 1,
            (Some(p), d) => (p as i32 + d).rem_euclid(ok.len() as i32) as usize,
        };
        t.hover = Some(ok[next]);
    });
    tray_redraw();
}

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            BeginPaint(hwnd, &mut ps);
            with_tray(|t| render_tray(t));
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
            let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            let (x, y) = crate::util::point_from_lparam(lp);
            let (x, y) = (x as f32 / s, y as f32 / s);
            let changed = with_tray(|t| {
                let h = t.hits.iter().rev().find(|(r, _)| r.contains(x, y)).and_then(|(_, a)| item_index(*a));
                std::mem::replace(&mut t.hover, h) != h
            })
            .unwrap_or(false);
            if changed {
                tray_redraw();
            }
            0
        }
        WM_MOUSELEAVE => {
            with_tray(|t| t.hover = None);
            tray_redraw();
            0
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            let (x, y) = crate::util::point_from_lparam(lp);
            let (x, y) = (x as f32 / s, y as f32 / s);
            if let Some(Some(i)) = with_tray(|t| t.hits.iter().rev().find(|(r, _)| r.contains(x, y)).and_then(|(_, a)| item_index(*a))) {
                pick(i);
            }
            0
        }
        WM_KEYDOWN => {
            match wp as u16 {
                VK_DOWN | VK_TAB => step(1),
                VK_UP => step(-1),
                VK_RETURN | VK_SPACE => {
                    if let Some(Some(i)) = with_tray(|t| t.hover) {
                        pick(i);
                    }
                }
                VK_ESCAPE => {
                    close_tray(false);
                }
                _ => {}
            }
            0
        }
        WM_ACTIVATE => {
            // Clic ailleurs (ou autre fenêtre au premier plan) : le menu se ferme.
            if (wp & 0xFFFF) as u32 == WA_INACTIVE {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            0
        }
        WM_TIMER => {
            if GetForegroundWindow() != hwnd && (GetAsyncKeyState(VK_LBUTTON as i32) < 0 || GetAsyncKeyState(VK_RBUTTON as i32) < 0) {
                let mut pt = POINT { x: 0, y: 0 };
                GetCursorPos(&mut pt);
                let mut wr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetWindowRect(hwnd, &mut wr);
                if pt.x < wr.left || pt.x >= wr.right || pt.y < wr.top || pt.y >= wr.bottom {
                    close_tray(false);
                }
            }
            0
        }
        WM_CLOSE => {
            if with_tray(|t| t.hwnd == hwnd).unwrap_or(false) {
                close_tray(false);
            } else {
                DestroyWindow(hwnd);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---------- Tests automatiques ----------

/// Test : ouvre le menu en un point de l'écran ; renvoie son rectangle à l'écran.
pub fn test_open_at(main: HWND, x: i32, y: i32) -> Option<RECT> {
    with_tray(|t| t.opened = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(5)).unwrap_or(t.opened));
    if !open_at(main, POINT { x, y }) {
        return None;
    }
    let h = with_tray(|t| t.hwnd)?;
    let mut wr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { GetWindowRect(h, &mut wr) };
    Some(wr)
}

/// Test : élément survolé (au clavier ou à la souris) et son libellé.
pub fn test_hover() -> Option<(usize, &'static str)> {
    with_tray(|t| {
        t.hover.and_then(|i| match t.rows.get(i) {
            Some(Row::Item { label, .. }) => Some((i, *label)),
            _ => None,
        })
    })
    .flatten()
}

/// Test : touche envoyée au menu (comme au clavier).
pub fn test_key(vk: u16) {
    if let Some(h) = with_tray(|t| t.hwnd) {
        unsafe { SendMessageW(h, WM_KEYDOWN, vk as WPARAM, 0) };
    }
}

pub fn test_is_open() -> bool {
    with_tray(|_| ()).is_some()
}

/// Test : photo du menu ouvert.
pub fn test_snap() -> Option<crate::capture::Image> {
    let h = with_tray(|t| t.hwnd)?;
    unsafe { snap_window(h) }
}
