//! Fenêtre principale de ScreenApp : thème sombre, menu latéral, dessin Direct2D.
//!
//! Interface "immédiate" : à chaque dessin on recalcule la mise en page et on
//! note les zones cliquables. Rien n'existe tant que la fenêtre est fermée :
//! Direct2D et ses ressources sont libérés à la fermeture (l'app reste dans
//! la zone de notification).

use crate::config::{self, Format};
use crate::upload::{Dest, Kind};
use crate::util::wide;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---------- Direction artistique ----------

const fn rgb(hex: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}
// Direction « chambre noire » : graphite chaud, une seule couleur d'accent ambre
// (la lampe inactinique), aucun dégradé. Valeurs OKLCH et contrastes : DESIGN.md.
struct Pal {
    bg: D2D1_COLOR_F,
    sidebar: D2D1_COLOR_F,
    card: D2D1_COLOR_F,
    card_hover: D2D1_COLOR_F,
    stroke: D2D1_COLOR_F,
    field: D2D1_COLOR_F,
    off: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    subtle: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    accent_hover: D2D1_COLOR_F,
    on_accent: D2D1_COLOR_F,
    accent_soft: D2D1_COLOR_F,
    good: D2D1_COLOR_F,
    danger: D2D1_COLOR_F,
    nav_hover: D2D1_COLOR_F,
    soft_hover: D2D1_COLOR_F,
    key_bg: D2D1_COLOR_F,
    key_stroke: D2D1_COLOR_F,
    key_shadow: D2D1_COLOR_F,
    bg_ref: u32, // COLORREF (0x00BBGGRR) : barre de titre, champ texte natif
    field_ref: u32,
    text_ref: u32,
    dark: bool,
}

const DARK: Pal = Pal {
    bg: rgb(0x110F0D),
    sidebar: rgb(0x0D0B09),
    card: rgb(0x191714),
    card_hover: rgb(0x211D1A),
    stroke: rgb(0x2D2925),
    field: rgb(0x090806),
    off: rgb(0x393530),
    text: rgb(0xF1EEEA),
    muted: rgb(0xAFAAA3),
    subtle: rgb(0x8A857E),
    accent: rgb(0xFCA942),
    accent_hover: rgb(0xFEC077),
    on_accent: rgb(0x1D140D),
    accent_soft: rgb(0x35220C),
    good: rgb(0x67D283),
    danger: rgb(0xF66D67),
    nav_hover: rgb(0x15130F),
    soft_hover: rgb(0x422A0F),
    key_bg: rgb(0x26221E),
    key_stroke: rgb(0x3A342D),
    key_shadow: rgb(0x050403),
    bg_ref: 0x000D0F11,
    field_ref: 0x00060809,
    text_ref: 0x00EAEEF1,
    dark: true,
};

// Thème clair : mêmes rôles, papier chaud ; l'ambre est assombri pour rester lisible.
const LIGHT: Pal = Pal {
    bg: rgb(0xF7F5F2),
    sidebar: rgb(0xEFECE7),
    card: rgb(0xFFFFFF),
    card_hover: rgb(0xF3F0EC),
    stroke: rgb(0xDCD7D0),
    field: rgb(0xF7F5F2),
    off: rgb(0xBFB8AF),
    text: rgb(0x1F1B17),
    muted: rgb(0x5E5850),
    subtle: rgb(0x6B645C),
    accent: rgb(0x9C5708),
    accent_hover: rgb(0x8E4F06),
    on_accent: rgb(0xFFFFFF),
    accent_soft: rgb(0xFCEFDD),
    good: rgb(0x18733C),
    danger: rgb(0xB9342E),
    nav_hover: rgb(0xE8E4DE),
    soft_hover: rgb(0xF8E3C6),
    key_bg: rgb(0xFFFFFF),
    key_stroke: rgb(0xCFC9C1),
    key_shadow: rgb(0xD9D3CB),
    bg_ref: 0x00F2F5F7,
    field_ref: 0x00F2F5F7,
    text_ref: 0x00171B1F,
    dark: false,
};

static LIGHT_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[allow(non_snake_case)]
fn P() -> &'static Pal {
    if LIGHT_ON.load(std::sync::atomic::Ordering::Relaxed) { &LIGHT } else { &DARK }
}

/// Thème choisi (auto = mode des applications de Windows) ; redessine la fenêtre ouverte.
pub fn apply_theme() {
    let light = match config::get().theme.as_str() {
        "light" => true,
        "dark" => false,
        _ => windows_light_mode(),
    };
    LIGHT_ON.store(light, std::sync::atomic::Ordering::Relaxed);
    if let Some(h) = with(|u| u.hwnd) {
        unsafe {
            let dark: i32 = if light { 0 } else { 1 };
            DwmSetWindowAttribute(h, 20, &dark as *const i32 as _, 4);
            DwmSetWindowAttribute(h, 35, &P().bg_ref as *const u32 as _, 4);
            with(|u| {
                if !u.edit_brush.is_null() {
                    DeleteObject(u.edit_brush);
                }
                u.edit_brush = CreateSolidBrush(P().field_ref);
            });
        }
    }
}

fn windows_light_mode() -> bool {
    use windows_sys::Win32::System::Registry::*;
    unsafe {
        let mut v: u32 = 0;
        let mut n = 4u32;
        let ok = RegGetValueW(
            HKEY_CURRENT_USER,
            wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize").as_ptr(),
            wide("AppsUseLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut v as *mut u32 as _,
            &mut n,
        );
        ok == 0 && v == 1
    }
}

const R_CTRL: f32 = 6.0; // rayon des contrôles
const R_CARD: f32 = 8.0; // rayon des cartes

const WIN_W: f32 = 900.0;
const WIN_H: f32 = 600.0;
const SIDE_W: f32 = 228.0;

// Glyphes des polices d'icônes Windows (Segoe Fluent Icons / Segoe MDL2 Assets).
const IC_HOME: &str = "\u{E80F}";
const IC_CROP: &str = "\u{E7A8}";
const IC_FULL: &str = "\u{E740}";
const IC_FOLDER: &str = "\u{E8B7}";
const IC_KEYBOARD: &str = "\u{E765}";
const IC_UPLOAD: &str = "\u{E898}";
const IC_INFO: &str = "\u{E946}";
const IC_CAMERA: &str = "\u{E722}";
const IC_LINK: &str = "\u{E71B}";
const IC_PASTE: &str = "\u{E77F}";
const IC_VIDEO: &str = "\u{E714}";
const IC_HISTORY: &str = "\u{E81C}";
const IC_GIF: &str = "\u{E7C8}"; // enregistrement
const IC_WINDOW: &str = "\u{E737}";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Capture,
    Keys,
    Upload,
    History,
    About,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Nav(Page),
    TourNext,
    TourPrev,
    TourFinish,
    TourSkip,
    TourBlock,
    CaptureRegion,
    CaptureFull,
    CaptureGif,
    HistOpen(usize),
    HistCopy(usize),
    HistFolder(usize),
    HistDelete(usize),
    ViewDelete,
    HistClear,
    OpenFolder,
    ToggleSave,
    ChangeFolder,
    ToggleAnnotate,
    ToggleNotify,
    ToggleAutostart,
    ToggleSnip,
    Record(u8),
    ResetKeys,
    ImgurHelp,
    SendFile,
    PickDest(u8),
    Test(u8),
    ToggleAutoUpload,
    ImportSxcu,
    RemoveCustom(usize),
    SetFormat(u8),
    SetQuality(u8),
    ToggleSound,
    ToggleCursor,
    ToggleHideIcons,
    GitHub,
    OpenLog,
    CheckUpdate,
    InstallUpdate,
    Quit,
    SetLang(u8),
    SetTheme(u8),
    MenuPick(u8),
    MenuClose,
    ViewBack,
    ViewZoom(u8), // 0 : -, 1 : +, 2 : ajuster, 3 : 100 %
    ViewEdit,
    ViewCopy,
    ViewExternal,
    ViewFolder,
    LogBack,
    LogCopy,
    LogFolder,
    LogClear,
}

fn log_path() -> std::path::PathBuf {
    config::data_dir().join("screenapp.log")
}

fn read_log() -> Vec<String> {
    std::fs::read_to_string(log_path()).unwrap_or_default().lines().map(|l| l.to_string()).collect()
}

/// Journal d'erreurs affiché dans l'app ; le fichier reste dans %APPDATA%\ScreenApp.
unsafe fn draw_log(p: &mut Painter, r: R, lines: &[String], scroll: usize) {
    p.button(R::new(r.x, 26.0, 104.0, 34.0), "Retour", Some(IC_BACK), false, Act::LogBack);
    p.left("Journal d'erreurs", &p.f.title, R::new(r.x + 120.0, 20.0, r.w - 120.0, 32.0), P().text);
    p.left(&log_path().to_string_lossy(), &p.f.small_line, R::new(r.x + 120.0, 52.0, r.w - 120.0, 18.0), P().muted);
    let card = R::new(r.x, 84.0, r.w, WIN_H - 84.0 - 72.0);
    p.fill(card, R_CARD, P().sidebar);
    p.stroke(card, R_CARD, P().stroke, 1.0);
    let inner = card.inset(16.0, 12.0);
    if lines.is_empty() {
        p.center("Rien à signaler : aucune erreur enregistrée.", &p.f.body, card, P().muted);
    } else {
        let end = lines.len().saturating_sub(scroll);
        let start = end.saturating_sub(200);
        let text: String = lines[start..end].join("\n");
        if let Some(b) = p.brush(P().text) {
            p.rt.PushAxisAlignedClip(&inner.d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
            p.rt.DrawText(&w(&text), &p.f.mono, &inner.d2d(), &b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
            p.rt.PopAxisAlignedClip();
        }
    }
    let by = WIN_H - 56.0;
    p.button(R::new(r.x, by, 112.0, 36.0), "Copier", Some(IC_COPY), true, Act::LogCopy);
    p.button(R::new(r.x + 120.0, by, 170.0, 36.0), "Ouvrir le dossier", Some(IC_FOLDER), false, Act::LogFolder);
    p.button(R::new(r.x + 298.0, by, 100.0, 36.0), "Effacer", None, false, Act::LogClear);
    let info = if scroll > 0 { format!("{} lignes · molette pour remonter", lines.len()) } else { format!("{} lignes · les plus récentes en bas", lines.len()) };
    p.text(&info, &p.f.small_line, R::new(r.x + 410.0, by, r.w - 410.0, 36.0), P().subtle, DWRITE_TEXT_ALIGNMENT_TRAILING);
}

/// Visionneuse intégrée : une image de l'historique affichée dans la fenêtre.
struct Viewer {
    entry: crate::history::Entry,
    img: crate::capture::Image,
    format: Format,
    zoom: f32,        // 0 : ajusté à la zone, sinon facteur en pixels réels (1 = 100 %)
    pan: (f32, f32),  // décalage du centre de l'image (DIP)
    drag: Option<(f32, f32, f32, f32)>,
    bmp: Option<ID2D1Bitmap>,
    canvas: R,        // zone d'affichage au dernier dessin
    k: f32,           // échelle DIP par pixel au dernier dessin
    s: f32,           // pixels réels par DIP
}

const IC_DELETE: &str = "\u{E74D}";
const IC_BACK: &str = "\u{E72B}";
const IC_EDIT: &str = "\u{E70F}";
const IC_COPY: &str = "\u{E8C8}";
const IC_OPEN: &str = "\u{E8A7}";
const ZOOMS: [f32; 12] = [0.1, 0.25, 0.33, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];

impl Viewer {
    fn fit(&self) -> f32 {
        let c = self.canvas;
        (c.w / self.img.w as f32).min(c.h / self.img.h as f32).min(1.0 / self.s)
    }
    fn scale(&self) -> f32 {
        if self.zoom <= 0.0 { self.fit() } else { self.zoom / self.s }
    }
    /// Change le zoom (facteur réel) en gardant fixe le point (mx, my) de la fenêtre.
    fn zoom_at(&mut self, z: f32, mx: f32, my: f32) {
        let z = z.clamp(0.05, 16.0);
        let k0 = self.scale();
        let (ccx, ccy) = (self.canvas.x + self.canvas.w / 2.0, self.canvas.y + self.canvas.h / 2.0);
        let (ix, iy) = ((mx - ccx - self.pan.0) / k0, (my - ccy - self.pan.1) / k0);
        self.zoom = z;
        let k1 = self.scale();
        self.pan = (mx - ccx - ix * k1, my - ccy - iy * k1);
    }
    fn movable(&self) -> bool {
        let k = self.scale();
        self.img.w as f32 * k > self.canvas.w + 0.5 || self.img.h as f32 * k > self.canvas.h + 0.5
    }
}

unsafe fn draw_viewer(p: &mut Painter, v: &mut Viewer, dpi: f32) {
    v.s = dpi / 96.0;
    let x0 = SIDE_W + 24.0;
    let wdt = WIN_W - SIDE_W - 48.0;
    // En-tête : retour, nom, zoom.
    p.button(R::new(x0, 20.0, 104.0, 34.0), "Retour", Some(IC_BACK), false, Act::ViewBack);
    let name = std::path::Path::new(&v.entry.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tx = x0 + 120.0;
    let tw = wdt - 120.0;
    p.left(&name, &p.f.body_bold, R::new(tx, 18.0, tw, 20.0), P().text);
    p.left(&format!("{} × {} · {} · {}", v.img.w, v.img.h, v.format.ext().to_uppercase(), v.entry.when), &p.f.small_line, R::new(tx, 38.0, tw, 18.0), P().muted);
    v.canvas = R::new(x0, 70.0, wdt, WIN_H - 70.0 - 56.0 - 50.0);
    let k = v.scale();
    // Zoom sous l'image, à droite ; l'aide à gauche.
    let zy = v.canvas.y + v.canvas.h + 8.0;
    let zx = x0 + wdt - 324.0;
    p.button(R::new(zx, zy, 34.0, 32.0), "\u{2212}", None, false, Act::ViewZoom(0));
    p.center(&format!("{:.0} %", k * v.s * 100.0), &p.f.body_bold, R::new(zx + 34.0, zy, 60.0, 32.0), P().text);
    p.button(R::new(zx + 94.0, zy, 34.0, 32.0), "+", None, false, Act::ViewZoom(1));
    p.chip(R::new(zx + 136.0, zy, 96.0, 32.0), "Ajuster", v.zoom <= 0.0, Act::ViewZoom(2));
    p.chip(R::new(zx + 240.0, zy, 84.0, 32.0), "100 %", v.zoom == 1.0, Act::ViewZoom(3));
    p.left("Molette : zoom · Glisser : déplacer", &p.f.small_line, R::new(x0, zy, wdt - 336.0, 32.0), P().subtle);

    // Zone d'image.
    let c = v.canvas;
    p.fill(c, R_CARD, P().sidebar);
    p.stroke(c, R_CARD, P().stroke, 1.0);
    if v.bmp.is_none() {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        if v.img.px.is_empty() {
            if let Some(i) = crate::output::load_image(std::path::Path::new(&v.entry.path)) {
                v.img = i;
            }
        }
        if !v.img.px.is_empty() {
            let size = D2D_SIZE_U { width: v.img.w as u32, height: v.img.h as u32 };
            v.bmp = p.rt.CreateBitmap(size, Some(v.img.px.as_ptr() as _), v.img.w as u32 * 4, &props).ok();
        }
        if v.bmp.is_some() {
            // L'image est maintenant dans le bitmap : les pixels ne sont pas gardés en double,
            // ils sont relus depuis le fichier pour Modifier ou Copier.
            v.img.px = Vec::new();
        }
    }
    let (dw, dh) = (v.img.w as f32 * k, v.img.h as f32 * k);
    let (mx, my) = (((dw - c.w) / 2.0).max(0.0), ((dh - c.h) / 2.0).max(0.0));
    v.pan = (v.pan.0.clamp(-mx, mx), v.pan.1.clamp(-my, my));
    let d = R::new(c.x + (c.w - dw) / 2.0 + v.pan.0, c.y + (c.h - dh) / 2.0 + v.pan.1, dw, dh);
    if let Some(bmp) = &v.bmp {
        p.rt.PushAxisAlignedClip(&c.inset(1.0, 1.0).d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
        let mode = if k * v.s >= 2.0 { D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_BITMAP_INTERPOLATION_MODE_LINEAR };
        p.rt.DrawBitmap(bmp, Some(&d.d2d()), 1.0, mode, None);
        p.rt.PopAxisAlignedClip();
    }
    v.k = k;

    // Actions.
    let by = WIN_H - 56.0;
    p.button(R::new(x0, by, 124.0, 36.0), "Modifier", Some(IC_EDIT), true, Act::ViewEdit);
    p.button(R::new(x0 + 132.0, by, 112.0, 36.0), "Copier", Some(IC_COPY), false, Act::ViewCopy);
    p.button(R::new(x0 + 252.0, by, 112.0, 36.0), "Dossier", Some(IC_FOLDER), false, Act::ViewFolder);
    p.button(R::new(x0 + 372.0, by, 112.0, 36.0), "Windows", Some(IC_OPEN), false, Act::ViewExternal);
    p.button(R::new(x0 + wdt - 124.0, by, 124.0, 36.0), "Supprimer", Some(IC_DELETE), false, Act::ViewDelete);
}

/// Supprime une capture : fichier à la corbeille (récupérable) et entrée retirée de l'historique.
unsafe fn delete_entry(i: Option<usize>, e: &crate::history::Entry) {
    if !crate::history::recycle(&e.path) {
        crate::notify_always_info("Suppression impossible", &e.path);
        return;
    }
    if let Some(i) = i {
        crate::history::remove(i);
    }
    with(|u| {
        u.thumbs.remove(&e.thumb);
        u.history = crate::history::load();
    });
}

/// Ouvre une entrée de l'historique dans la visionneuse intégrée (ou l'app de Windows si ce n'est pas une image).
unsafe fn open_viewer(e: &crate::history::Entry) {
    let path = std::path::Path::new(&e.path);
    let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    let format = match ext.as_str() {
        "png" => Some(Format::Png),
        "jpg" | "jpeg" => Some(Format::Jpg),
        "bmp" => Some(Format::Bmp),
        _ => None,
    };
    let img = if format.is_some() { crate::output::load_image(path) } else { None };
    let (Some(format), Some(img)) = (format, img) else {
        crate::open_url(&e.path);
        return;
    };
    with(|u| {
        u.menu = None;
        u.viewer = Some(Viewer {
            entry: e.clone(),
            img,
            format,
            zoom: 0.0,
            pan: (0.0, 0.0),
            drag: None,
            bmp: None,
            canvas: R::new(0.0, 0.0, 1.0, 1.0),
            k: 1.0,
            s: u.dpi / 96.0,
        })
    });
}

/// Pixels de l'image affichée (relus depuis le fichier s'ils ont été libérés après l'affichage).
fn viewer_pixels(v: &Viewer) -> Option<crate::capture::Image> {
    if v.img.px.is_empty() {
        crate::output::load_image(std::path::Path::new(&v.entry.path))
    } else {
        Some(v.img.clone())
    }
}

/// Modifier : l'éditeur s'ouvre par-dessus la zone de contenu de la fenêtre, sur le fond de l'app.
unsafe fn edit_in_viewer(hwnd: HWND, main: HWND) {
    let Some(Some((img, entry, format, dpi))) = with(|u| u.viewer.as_ref().and_then(|v| viewer_pixels(v).map(|i| (i, v.entry.clone(), v.format, u.dpi)))) else { return };
    let s = dpi / 96.0;
    let mut tl = POINT { x: (SIDE_W * s) as i32, y: 0 };
    ClientToScreen(hwnd, &mut tl);
    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    GetClientRect(hwnd, &mut rc);
    let area = RECT { left: tl.x, top: tl.y, right: tl.x + rc.right - (SIDE_W * s) as i32, bottom: tl.y + rc.bottom };
    let bg = P().bg;
    let bgr = [(bg.b * 255.0) as u8, (bg.g * 255.0) as u8, (bg.r * 255.0) as u8];
    let Some(edited) = crate::overlay::view_and_edit(img, area, bgr, s) else {
        SetForegroundWindow(hwnd);
        redraw();
        return;
    };
    let path = std::path::Path::new(&entry.path);
    let q = config::get().jpeg_quality;
    match crate::output::encode(&edited, format, q).map(|d| std::fs::write(path, d)) {
        Some(Ok(())) => {
            crate::output::copy_image(main, &edited);
            if !entry.thumb.is_empty() {
                crate::history::refresh_thumb(&entry.thumb, &edited);
                with(|u| u.thumbs.remove(&entry.thumb));
            }
            with(|u| {
                if let Some(v) = &mut u.viewer {
                    v.img = edited;
                    v.bmp = None;
                }
            });
            crate::notify_always_info("Capture modifiée", "Enregistrée et copiée dans le presse-papiers.");
        }
        _ => crate::notify_always_info("Enregistrement impossible", &entry.path),
    }
    SetForegroundWindow(hwnd);
    redraw();
}

/// Liste déroulante dessinée dans la fenêtre (à la place du menu de Windows).
struct Menu {
    kind: u8,
    anchor: R,
    items: Vec<(String, bool)>, // libellé, coché ; le dernier est « Importer… »
}

const MENU_ROW: f32 = 34.0;
const IC_CHECK: &str = "\u{E73E}";
const IC_IMPORT: &str = "\u{E8E5}";

fn menu_rect(m: &Menu) -> R {
    let wdt = 290.0f32.max(m.anchor.w);
    let h = m.items.len() as f32 * MENU_ROW + 8.0 + 9.0;
    let x = (m.anchor.x + m.anchor.w - wdt).max(SIDE_W + 8.0);
    let below = m.anchor.y + m.anchor.h + 6.0;
    let y = if below + h <= WIN_H - 8.0 { below } else { (m.anchor.y - 6.0 - h).max(8.0) };
    R::new(x, y, wdt, h)
}

unsafe fn draw_menu(p: &mut Painter, m: &Menu) {
    // Tout clic hors de la liste la referme.
    p.hit(R::new(0.0, 0.0, WIN_W, WIN_H), Act::MenuClose);
    let r = menu_rect(m);
    p.fill(R::new(r.x, r.y + 4.0, r.w, r.h), R_CARD, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.28 });
    p.fill(r, R_CARD, P().card);
    p.stroke(r, R_CARD, P().stroke, 1.0);
    let mut y = r.y + 4.0;
    let n = m.items.len();
    for (i, (label, checked)) in m.items.iter().enumerate() {
        if i + 1 == n {
            p.separator(r.x + 8.0, y + 4.0, r.w - 16.0);
            y += 9.0;
        }
        let row = R::new(r.x + 4.0, y, r.w - 8.0, MENU_ROW);
        let a = Act::MenuPick(i as u8);
        if p.hit(row, a) {
            p.fill(row, R_CTRL, P().card_hover);
        }
        let ic = R::new(row.x + 6.0, row.y, 22.0, row.h);
        if i + 1 == n {
            p.center(IC_IMPORT, &p.f.icon, ic, P().muted);
        } else if *checked {
            p.center(IC_CHECK, &p.f.icon, ic, P().accent);
        }
        p.left(label, if *checked { &p.f.body_bold } else { &p.f.body }, R::new(row.x + 36.0, row.y, row.w - 44.0, row.h), P().text);
        y += MENU_ROW;
    }
}


#[derive(Clone, Copy)]
struct R {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl R {
    fn new(x: f32, y: f32, w: f32, h: f32) -> R {
        R { x, y, w, h }
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    fn inset(&self, dx: f32, dy: f32) -> R {
        R::new(self.x + dx, self.y + dy, self.w - 2.0 * dx, self.h - 2.0 * dy)
    }
}

struct Fonts {
    title: IDWriteTextFormat,
    h2: IDWriteTextFormat,
    body: IDWriteTextFormat,
    body_bold: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_line: IDWriteTextFormat,
    label: IDWriteTextFormat,
    key: IDWriteTextFormat,
    #[allow(dead_code)]
    body_wrap: IDWriteTextFormat,
    small_wrap: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    icon_big: IDWriteTextFormat,
    brand: IDWriteTextFormat,
    mono: IDWriteTextFormat,
}

struct Ui {
    hwnd: HWND,
    main: HWND,
    factory: ID2D1Factory,
    _dwrite: IDWriteFactory,
    fonts: Fonts,
    rt: Option<ID2D1HwndRenderTarget>,
    dpi: f32,
    page: Page,
    hover: Option<Act>,
    hits: Vec<(R, Act)>,
    recording: Option<u8>,
    edit: HWND,
    edit_font: HFONT,
    edit_brush: HBRUSH,
    edit_rect: Option<R>,
    tests: [Option<(String, bool)>; 3],
    customs: Vec<String>,
    history: Vec<crate::history::Entry>,
    thumbs: std::collections::HashMap<String, Option<(u32, u32, Vec<u8>)>>,
    menu: Option<Menu>,
    viewer: Option<Viewer>,
    log: Option<(Vec<String>, usize)>,
    tour: usize, // étape de la visite guidée (premier lancement) // journal affiché : lignes, lignes masquées en bas
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    static LAST_TEST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn with<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|u| u.try_borrow_mut().ok().and_then(|mut u| u.as_mut().map(f)))
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

// ---------- Ouverture / fermeture ----------

/// Ouvre la fenêtre (ou la ramène devant si elle est déjà ouverte).
pub fn open(main: HWND, page: Option<Page>) {
    if let Some(h) = with(|u| u.hwnd) {
        unsafe {
            if let Some(p) = page {
                with(|u| u.page = p);
            }
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
            InvalidateRect(h, null(), 0);
        }
        return;
    }
    unsafe {
        let hinst = GetModuleHandleW(null());
        let class = wide("ScreenAppWindow");
        let icon = LoadImageW(hinst, 1 as _, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE) as HICON;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hIcon: icon,
            hIconSm: LoadImageW(hinst, 1 as _, IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), 0) as HICON,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);

        let Ok(factory) = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) else {
            crate::log::line("UI : Direct2D indisponible");
            return;
        };
        let Ok(dwrite) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else {
            crate::log::line("UI : DirectWrite indisponible");
            return;
        };
        let Some(fonts) = make_fonts(&dwrite) else {
            crate::log::line("UI : polices indisponibles");
            return;
        };

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("ScreenApp").as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            100,
            100,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        // Barre de titre sombre, assortie au fond (Windows 10 20H1+ / 11).
        let dark: i32 = P().dark as i32;
        DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as _, 4);
        DwmSetWindowAttribute(hwnd, 35, &P().bg_ref as *const u32 as _, 4);

        windows_sys::Win32::UI::Shell::DragAcceptFiles(hwnd, 1);
        let dpi = GetDpiForWindow(hwnd).max(96) as f32;
        let welcome = !config::get().welcome_done;
        UI.with(|u| {
            *u.borrow_mut() = Some(Ui {
                hwnd,
                main,
                factory,
                _dwrite: dwrite,
                fonts,
                rt: None,
                dpi,
                page: page.unwrap_or(Page::Home),
                hover: None,
                hits: Vec::new(),
                recording: None,
                edit: null_mut(),
                edit_font: null_mut(),
                edit_brush: CreateSolidBrush(P().field_ref),
                edit_rect: None,
                tests: [None, None, None],
                customs: Vec::new(),
                history: Vec::new(),
                thumbs: std::collections::HashMap::new(),
                menu: None,
                viewer: None,
                log: None,
                tour: 0,
            })
        });
        let _ = welcome;
        size_window(hwnd, dpi, true);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        sync_edit();
    }
}

unsafe fn size_window(hwnd: HWND, dpi: f32, center: bool) {
    let s = dpi / 96.0;
    let mut r = RECT { left: 0, top: 0, right: (WIN_W * s) as i32, bottom: (WIN_H * s) as i32 };
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    AdjustWindowRectExForDpi(&mut r, style, 0, 0, dpi as u32);
    let (ww, wh) = (r.right - r.left, r.bottom - r.top);
    if center {
        let mut wa = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as _, 0);
        let x = wa.left + ((wa.right - wa.left) - ww) / 2;
        let y = wa.top + ((wa.bottom - wa.top) - wh) / 2;
        SetWindowPos(hwnd, null_mut(), x, y, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
    } else {
        SetWindowPos(hwnd, null_mut(), 0, 0, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE);
    }
}

unsafe fn make_fonts(dw: &IDWriteFactory) -> Option<Fonts> {
    let loc = PCWSTR(wide("fr-fr").leak().as_ptr());
    let mut coll = None;
    let _ = dw.GetSystemFontCollection(&mut coll, false);
    let has = |name: &str| -> bool {
        let Some(c) = &coll else { return false };
        let mut idx = 0u32;
        let mut exists = windows::Win32::Foundation::BOOL(0);
        let n = wide(name);
        c.FindFamilyName(PCWSTR(n.as_ptr()), &mut idx, &mut exists).is_ok() && exists.as_bool()
    };
    // Segoe UI Variable (Windows 11) : texte et titres optiquement ajustés ; sinon Segoe UI.
    let (text_name, disp_name) = if has("Segoe UI Variable Text") {
        ("Segoe UI Variable Text", "Segoe UI Variable Display")
    } else {
        ("Segoe UI", "Segoe UI")
    };
    // Segoe Fluent Icons (Windows 11), sinon Segoe MDL2 Assets (Windows 10).
    let icon_name = if has("Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" };
    let ui = PCWSTR(wide(text_name).leak().as_ptr());
    let disp = PCWSTR(wide(disp_name).leak().as_ptr());
    let icon = PCWSTR(wide(icon_name).leak().as_ptr());
    // Une ligne : jamais de retour à la ligne, « … » si le texte ne tient pas.
    let mk = |fam: PCWSTR, weight: DWRITE_FONT_WEIGHT, size: f32| -> Option<IDWriteTextFormat> {
        let f = dw.CreateTextFormat(fam, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, loc).ok()?;
        let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        if let Ok(sign) = dw.CreateEllipsisTrimmingSign(&f) {
            let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            let _ = f.SetTrimming(&t, &sign);
        }
        Some(f)
    };
    // Description : texte complet sur plusieurs lignes, aligné en haut (« … » seulement en dernier recours).
    let mk_desc = |fam: PCWSTR, size: f32| -> Option<IDWriteTextFormat> {
        let f = dw.CreateTextFormat(fam, None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, loc).ok()?;
        let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        Some(f)
    };
    // Paragraphe : retour à la ligne, aligné en haut.
    let mk_wrap = |fam: PCWSTR, size: f32| -> Option<IDWriteTextFormat> {
        let f = dw.CreateTextFormat(fam, None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, loc).ok()?;
        let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        Some(f)
    };
    Some(Fonts {
        title: mk(disp, DWRITE_FONT_WEIGHT_SEMI_BOLD, 24.0)?,
        h2: mk(ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.5)?,
        body: mk(ui, DWRITE_FONT_WEIGHT_NORMAL, 13.5)?,
        body_bold: mk(ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, 13.5)?,
        small: mk_desc(ui, 12.0)?,
        small_line: mk(ui, DWRITE_FONT_WEIGHT_NORMAL, 12.0)?,
        label: mk(ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, 11.0)?,
        key: mk(ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.0)?,
        body_wrap: mk_wrap(ui, 13.5)?,
        small_wrap: mk_wrap(ui, 12.0)?,
        icon: mk(icon, DWRITE_FONT_WEIGHT_NORMAL, 16.0)?,
        icon_big: mk(icon, DWRITE_FONT_WEIGHT_NORMAL, 20.0)?,
        brand: mk(disp, DWRITE_FONT_WEIGHT_SEMI_BOLD, 17.0)?,
        mono: {
            // Journal : police à chasse fixe, lignes longues repliées, les plus récentes collées en bas.
            let fam = PCWSTR(wide(if has("Cascadia Mono") { "Cascadia Mono" } else { "Consolas" }).leak().as_ptr());
            let f = dw.CreateTextFormat(fam, None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 12.0, loc).ok()?;
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_FAR);
            f
        },
    })
}

/// Libère tout à la fermeture : l'app retombe à quelques Mo.
unsafe fn destroy(hwnd: HWND) {
    crate::hotkeys::record_to(null_mut());
    let ui = UI.with(|u| u.borrow_mut().take());
    if let Some(ui) = ui {
        if !ui.edit_font.is_null() {
            DeleteObject(ui.edit_font);
        }
        DeleteObject(ui.edit_brush);
    }
    let _ = hwnd;
    crate::trim_memory();
    if !config::get().tray_hint_shown {
        config::update(|c| c.tray_hint_shown = true);
        crate::notify_always_info(
            "ScreenApp tourne toujours",
            "Elle reste dans la zone de notification, en bas à droite (flèche ^). Clic sur l'icône : capture. Clic droit > Ouvrir ScreenApp pour revenir ici.",
        );
    }
}

// ---------- Dessin ----------

struct Painter<'a> {
    rt: &'a ID2D1HwndRenderTarget,
    f: &'a Fonts,
    hits: &'a mut Vec<(R, Act)>,
    hover: Option<Act>,
}

impl Painter<'_> {
    unsafe fn brush(&self, c: D2D1_COLOR_F) -> Option<ID2D1SolidColorBrush> {
        self.rt.CreateSolidColorBrush(&c, None).ok()
    }

    unsafe fn fill(&self, r: R, radius: f32, c: D2D1_COLOR_F) {
        if let Some(b) = self.brush(c) {
            let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
            self.rt.FillRoundedRectangle(&rr, &b);
        }
    }

    unsafe fn stroke(&self, r: R, radius: f32, c: D2D1_COLOR_F, width: f32) {
        if let Some(b) = self.brush(c) {
            let rr = D2D1_ROUNDED_RECT { rect: r.inset(width / 2.0, width / 2.0).d2d(), radiusX: radius, radiusY: radius };
            self.rt.DrawRoundedRectangle(&rr, &b, width, None);
        }
    }

    unsafe fn text(&self, s: &str, fmt: &IDWriteTextFormat, r: R, c: D2D1_COLOR_F, align: DWRITE_TEXT_ALIGNMENT) {
        if let Some(b) = self.brush(c) {
            let _ = fmt.SetTextAlignment(align);
            self.rt.DrawText(&w(&crate::i18n::tr(s)), fmt, &r.d2d(), &b, D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    unsafe fn left(&self, s: &str, fmt: &IDWriteTextFormat, r: R, c: D2D1_COLOR_F) {
        self.text(s, fmt, r, c, DWRITE_TEXT_ALIGNMENT_LEADING);
    }

    unsafe fn center(&self, s: &str, fmt: &IDWriteTextFormat, r: R, c: D2D1_COLOR_F) {
        self.text(s, fmt, r, c, DWRITE_TEXT_ALIGNMENT_CENTER);
    }

    /// Survol sans enregistrer de zone cliquable.
    fn hovering(&self, _r: R, a: Act) -> bool {
        self.hover == Some(a)
    }

    fn hit(&mut self, r: R, a: Act) -> bool {
        self.hits.push((r, a));
        self.hover == Some(a)
    }

    /// Logo : carré graphite, viseur ambre (mêmes formes que l'icône de l'app).
    unsafe fn logo(&self, r: R) {
        self.fill(r, r.w * 0.22, rgb(0x24201C));
        self.stroke(r, r.w * 0.22, rgb(0x3A342D), 1.0);
        let Some(amber) = self.brush(P().accent) else { return };
        let s = r.w;
        let m = s * 0.24;
        let l = s * 0.17;
        let t = (s * 0.062).max(2.0);
        let style = self.rt.GetFactory().ok().and_then(|f| {
            let p = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_SQUARE,
                endCap: D2D1_CAP_STYLE_SQUARE,
                lineJoin: D2D1_LINE_JOIN_MITER,
                ..Default::default()
            };
            f.CreateStrokeStyle(&p, None).ok()
        });
        let pt = |x: f32, y: f32| D2D_POINT_2F { x: r.x + x, y: r.y + y };
        for (x, y, dx, dy) in [(m, m, 1.0, 1.0), (s - m, m, -1.0, 1.0), (m, s - m, 1.0, -1.0), (s - m, s - m, -1.0, -1.0)] {
            self.rt.DrawLine(pt(x, y), pt(x + dx * l, y), &amber, t, style.as_ref());
            self.rt.DrawLine(pt(x, y), pt(x, y + dy * l), &amber, t, style.as_ref());
        }
        if let Some(light) = self.brush(P().text) {
            let e = D2D1_ELLIPSE { point: pt(s / 2.0, s / 2.0), radiusX: s * 0.075, radiusY: s * 0.075 };
            self.rt.FillEllipse(&e, &light);
        }
    }

    unsafe fn toggle(&mut self, r: R, on: bool, a: Act) {
        let hov = self.hit(r, a);
        let track = R::new(r.x + r.w - 40.0, r.y + (r.h - 22.0) / 2.0, 40.0, 22.0);
        if on {
            self.fill(track, 11.0, if hov { P().accent_hover } else { P().accent });
        } else {
            self.fill(track, 11.0, P().field);
            self.stroke(track, 11.0, if hov { P().subtle } else { P().off }, 1.0);
        }
        let kx = if on { track.x + track.w - 11.0 } else { track.x + 11.0 };
        if let Some(b) = self.brush(if on { P().on_accent } else { P().muted }) {
            let rad = if on { 7.0 } else { 6.0 };
            let e = D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: track.y + 11.0 }, radiusX: rad, radiusY: rad };
            self.rt.FillEllipse(&e, &b);
        }
    }

    unsafe fn button(&mut self, r: R, label: &str, icon: Option<&str>, primary: bool, a: Act) {
        let hov = self.hit(r, a);
        let fg = if primary { P().on_accent } else { P().text };
        if primary {
            self.fill(r, R_CTRL, if hov { P().accent_hover } else { P().accent });
        } else {
            self.fill(r, R_CTRL, if hov { P().card_hover } else { P().card });
            self.stroke(r, R_CTRL, if hov { P().off } else { P().stroke }, 1.0);
        }
        match icon {
            Some(ic) if label.is_empty() => self.center(ic, &self.f.icon, r, fg),
            Some(ic) => {
                let iw = 16.0;
                let tw = self.measure(label, &self.f.body_bold);
                let total = iw + 8.0 + tw;
                let x0 = r.x + ((r.w - total) / 2.0).max(8.0);
                self.center(ic, &self.f.icon, R::new(x0, r.y, iw, r.h), fg);
                self.left(label, &self.f.body_bold, R::new(x0 + iw + 8.0, r.y, r.w - (x0 - r.x) - iw - 12.0, r.h), fg);
            }
            None => self.center(label, &self.f.body_bold, r.inset(8.0, 0.0), fg),
        }
    }

    /// Largeur réelle d'un texte (DirectWrite), pour centrer et ajuster.
    unsafe fn measure(&self, s: &str, fmt: &IDWriteTextFormat) -> f32 {
        let Ok(fac) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else {
            return s.chars().count() as f32 * 7.0;
        };
        match fac.CreateTextLayout(&w(&crate::i18n::tr(s)), fmt, 10000.0, 100.0) {
            Ok(l) => {
                let mut m = DWRITE_TEXT_METRICS::default();
                if l.GetMetrics(&mut m).is_ok() {
                    m.widthIncludingTrailingWhitespace
                } else {
                    s.chars().count() as f32 * 7.0
                }
            }
            Err(_) => s.chars().count() as f32 * 7.0,
        }
    }

    /// Image BGRA ajustée dans r (proportions gardées, centrée).
    unsafe fn image(&self, r: R, w: u32, h: u32, px: &[u8]) {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U { width: w, height: h };
        let Ok(bmp) = self.rt.CreateBitmap(size, Some(px.as_ptr() as _), w * 4, &props) else { return };
        let k = (r.w / w as f32).min(r.h / h as f32);
        let (dw, dh) = (w as f32 * k, h as f32 * k);
        let d = R::new(r.x + (r.w - dw) / 2.0, r.y + (r.h - dh) / 2.0, dw, dh);
        self.rt.DrawBitmap(&bmp, Some(&d.d2d()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
    }

    unsafe fn card(&self, r: R) {
        self.fill(r, R_CARD, P().card);
        self.stroke(r, R_CARD, P().stroke, 1.0);
    }

    /// Ligne de réglage : titre + description à gauche, contrôle à droite.
    unsafe fn row_text(&self, r: R, title: &str, desc: &str) {
        self.left(title, &self.f.body_bold, R::new(r.x, r.y + 10.0, r.w - 70.0, 20.0), P().text);
        self.left(desc, &self.f.small_wrap, R::new(r.x, r.y + 31.0, r.w - 70.0, 34.0), P().muted);
    }

    unsafe fn separator(&self, x: f32, y: f32, wdt: f32) {
        self.fill(R::new(x, y, wdt, 1.0), 0.0, P().stroke);
    }

    /// Libellé de section en petites capitales.
    unsafe fn section(&self, label: &str, r: R) {
        self.left(&crate::i18n::tr(label).to_uppercase(), &self.f.label, r, P().subtle);
    }

    unsafe fn chip(&mut self, r: R, label: &str, active: bool, a: Act) {
        let hov = self.hit(r, a);
        if active {
            self.fill(r, R_CTRL, P().accent_soft);
            self.stroke(r, R_CTRL, P().accent, 1.0);
        } else {
            self.fill(r, R_CTRL, if hov { P().card_hover } else { P().field });
            self.stroke(r, R_CTRL, if hov { P().off } else { P().stroke }, 1.0);
        }
        self.center(label, &self.f.body_bold, r.inset(8.0, 0.0), if active { P().accent } else { P().text });
    }

    /// Touches dessinées comme sur un clavier (« Ctrl » « Impr. écran »), alignées à droite de r.
    unsafe fn keycaps(&self, r: R, text: &str) {
        let parts: Vec<&str> = text.split('+').filter(|p| !p.is_empty()).collect();
        let h = 24.0;
        let y = r.y + (r.h - h) / 2.0;
        let widths: Vec<f32> = parts.iter().map(|p| self.measure(p, &self.f.key) + 16.0).collect();
        let total: f32 = widths.iter().sum::<f32>() + 6.0 * (parts.len().saturating_sub(1)) as f32;
        if total > r.w {
            // Pas la place : texte simple aligné à droite.
            self.text(text, &self.f.key, r, P().muted, DWRITE_TEXT_ALIGNMENT_TRAILING);
            return;
        }
        let mut x = r.x + r.w - total;
        for (p, wd) in parts.iter().zip(widths) {
            let k = R::new(x, y, wd, h);
            self.fill(R::new(k.x, k.y + 2.0, k.w, k.h), 5.0, P().key_shadow); // ombre basse de la touche
            self.fill(k, 5.0, P().key_bg);
            self.stroke(k, 5.0, P().key_stroke, 1.0);
            self.center(p, &self.f.key, k, P().text);
            x += wd + 6.0;
        }
    }
}

/// Rendu par la carte graphique (test automatique seulement, pour comparer la mémoire).
static GPU_RT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn test_use_gpu(on: bool) {
    GPU_RT.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Test automatique : ouvre une page, et la visionneuse sur la première entrée de l'historique.
pub fn test_open(main: HWND, page: Page, viewer: bool) {
    open(main, Some(page));
    if viewer {
        if let Some(e) = crate::history::load().first().cloned() {
            unsafe { open_viewer(&e) };
        }
    }
    if let Some(h) = with(|u| u.hwnd) {
        unsafe { InvalidateRect(h, null(), 0) };
    }
}

/// Test automatique : ferme la fenêtre (tout est libéré).
pub fn test_close() {
    if let Some(h) = with(|u| u.hwnd) {
        unsafe { DestroyWindow(h) };
    }
}

unsafe fn ensure_target(u: &mut Ui) -> Option<ID2D1HwndRenderTarget> {
    if u.rt.is_none() {
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(u.hwnd, &mut rc);
        // Rendu logiciel : la fenêtre ne charge pas le pilote de la carte graphique, qui à lui seul
        // occupe des dizaines de Mo (NVIDIA, AMD). Une fenêtre de réglages se dessine vite sans lui.
        let gpu = GPU_RT.load(std::sync::atomic::Ordering::Relaxed);
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: if gpu { D2D1_RENDER_TARGET_TYPE_DEFAULT } else { D2D1_RENDER_TARGET_TYPE_SOFTWARE },
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_UNKNOWN, alphaMode: D2D1_ALPHA_MODE_UNKNOWN },
            dpiX: u.dpi,
            dpiY: u.dpi,
            ..Default::default()
        };
        let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: windows::Win32::Foundation::HWND(u.hwnd as _),
            pixelSize: D2D_SIZE_U { width: (rc.right - rc.left) as u32, height: (rc.bottom - rc.top) as u32 },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        u.rt = u.factory.CreateHwndRenderTarget(&props, &hprops).ok();
        if let Some(v) = &mut u.viewer {
            v.bmp = None; // lié à l'ancienne cible
        }
        if let Some(rt) = &u.rt {
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
        }
    }
    u.rt.clone()
}

unsafe fn render(u: &mut Ui) {
    let Some(rt) = ensure_target(u) else { return };
    let c = config::get();
    let mut hits = Vec::new();
    rt.BeginDraw();
    rt.Clear(Some(&P().bg));
    {
        MARKS.with(|m| m.borrow_mut().clear());
        let mut p = Painter { rt: &rt, f: &u.fonts, hits: &mut hits, hover: u.hover };
        draw_sidebar(&mut p, u.page, &c);
        let content = R::new(SIDE_W + 40.0, 0.0, WIN_W - SIDE_W - 80.0, WIN_H);
        u.edit_rect = None;
        match u.page {
            Page::Home => draw_home(&mut p, content, &c),
            Page::Capture => draw_capture(&mut p, content, &c),
            Page::Keys => draw_keys(&mut p, content, &c, u.recording),
            Page::Upload => {
                let customs = crate::upload::customs();
                u.customs = customs.iter().map(|c| c.name.clone()).collect();
                u.edit_rect = draw_upload(&mut p, content, &c, &u.tests, &customs)
            }
            Page::History if u.viewer.is_some() => {
                let dpi = u.dpi;
                if let Some(v) = &mut u.viewer {
                    draw_viewer(&mut p, v, dpi);
                }
            }
            Page::History => {
                u.history = crate::history::load();
                for e in &u.history {
                    if !e.thumb.is_empty() && !u.thumbs.contains_key(&e.thumb) {
                        u.thumbs.insert(e.thumb.clone(), crate::history::load_thumb(&e.thumb));
                    }
                }
                draw_history(&mut p, content, &u.history, &u.thumbs)
            }
            Page::About if u.log.is_some() => {
                if let Some((lines, scroll)) = &u.log {
                    draw_log(&mut p, content, lines, *scroll);
                }
            }
            Page::About => draw_about(&mut p, content),
        }
        if let Some(m) = &u.menu {
            draw_menu(&mut p, m);
            u.edit_rect = None; // le champ natif passerait par-dessus la liste
        }
        if !c.welcome_done && u.menu.is_none() {
            draw_tour(&mut p, u.tour);
            if TOUR.get(u.tour).is_some_and(|t| t.0 != Page::Upload) {
                u.edit_rect = None;
            }
        }
    }
    if rt.EndDraw(None, None).is_err() {
        u.rt = None; // périphérique perdu : on recrée au prochain dessin
    }
    u.hits = hits;
}

unsafe fn page_header(p: &Painter, r: R, title: &str, subtitle: &str) {
    p.left(title, &p.f.title, R::new(r.x, 28.0, r.w, 36.0), P().text);
    p.left(subtitle, &p.f.body, R::new(r.x, 64.0, r.w, 22.0), P().muted);
}

unsafe fn draw_sidebar(p: &mut Painter, page: Page, c: &config::Config) {
    p.fill(R::new(0.0, 0.0, SIDE_W, WIN_H), 0.0, P().sidebar);
    p.fill(R::new(SIDE_W - 1.0, 0.0, 1.0, WIN_H), 0.0, P().stroke);
    p.logo(R::new(20.0, 24.0, 34.0, 34.0));
    p.left("ScreenApp", &p.f.brand, R::new(66.0, 22.0, 150.0, 22.0), P().text);
    p.left(concat!("v", env!("CARGO_PKG_VERSION")), &p.f.small_line, R::new(66.0, 42.0, 150.0, 18.0), P().subtle);

    let items = [
        (Page::Home, IC_HOME, "Accueil"),
        (Page::Capture, IC_CAMERA, "Capture"),
        (Page::Keys, IC_KEYBOARD, "Raccourcis"),
        (Page::Upload, IC_UPLOAD, "Envoi en ligne"),
        (Page::History, IC_HISTORY, "Historique"),
        (Page::About, IC_INFO, "À propos"),
    ];
    let mut y = 88.0;
    for (pg, ic, label) in items {
        let r = R::new(10.0, y, SIDE_W - 20.0, 36.0);
        let hov = p.hit(r, Act::Nav(pg));
        let sel = pg == page;
        if sel {
            p.fill(r, R_CTRL, P().card);
            p.fill(R::new(r.x, r.y + 9.0, 2.0, 18.0), 1.0, P().accent);
        } else if hov {
            p.fill(r, R_CTRL, P().nav_hover);
        }
        let col = if sel { P().text } else if hov { P().text } else { P().muted };
        p.center(ic, &p.f.icon, R::new(r.x + 12.0, r.y, 20.0, r.h), if sel { P().accent } else { col });
        p.left(label, if sel { &p.f.body_bold } else { &p.f.body }, R::new(r.x + 42.0, r.y, r.w - 48.0, r.h), col);
        y += 40.0;
    }

    mark(0, R::new(8.0, 84.0, SIDE_W - 16.0, 6.0 * 40.0 + 4.0));

    // Mise à jour disponible : ligne cliquable au-dessus de l'état.
    if let crate::update::Status::Available { version, .. } = crate::update_status() {
        let ur = R::new(10.0, WIN_H - 112.0, SIDE_W - 20.0, 44.0);
        let hov = p.hit(ur, Act::Nav(Page::About));
        p.fill(ur, R_CTRL, if hov { P().soft_hover } else { P().accent_soft });
        p.stroke(ur, R_CTRL, P().accent, 1.0);
        p.center(IC_UPLOAD, &p.f.icon, R::new(ur.x + 10.0, ur.y, 22.0, ur.h), P().accent);
        p.left("Mise à jour", &p.f.body_bold, R::new(ur.x + 40.0, ur.y + 4.0, ur.w - 44.0, 20.0), P().text);
        p.left(&format!("Version {version} prête"), &p.f.small_line, R::new(ur.x + 40.0, ur.y + 22.0, ur.w - 44.0, 18.0), P().accent);
    }

    // État en bas du menu.
    let r = R::new(10.0, WIN_H - 58.0, SIDE_W - 20.0, 40.0);
    p.separator(r.x, r.y - 8.0, r.w);
    if let Some(b) = p.brush(P().good) {
        let e = D2D1_ELLIPSE { point: D2D_POINT_2F { x: r.x + 14.0, y: r.y + 20.0 }, radiusX: 3.5, radiusY: 3.5 };
        p.rt.FillEllipse(&e, &b);
    }
    p.left("Prête", &p.f.body_bold, R::new(r.x + 28.0, r.y, 60.0, r.h), P().text);
    p.keycaps(R::new(r.x + 80.0, r.y, r.w - 84.0, r.h), &config::hotkey_text(c.hk_region));
}

/// Type affiché dans l'historique (les anciens envois s'affichaient « Envoi » même terminés).
fn kind_label(e: &crate::history::Entry) -> String {
    match e.kind.as_str() {
        "Envoi" if !e.link.is_empty() => "Envoyé".into(),
        "Envoi" => "Envoi en cours".into(),
        k => k.into(),
    }
}

/// Étapes de la visite guidée : page, titre, explication.
/// Visite guidée : page, zone mise en avant (voir `mark`), titre, explication.
const TOUR: [(Page, u8, &str, &str); 5] = [
    (Page::Home, 1, "Capturer en un clic", "Lance une capture d'ici ou avec tes touches. Un clic sur l'icône de ScreenApp, près de l'horloge, fait pareil."),
    (Page::Capture, 2, "Où vont tes captures", "Enregistrées dans un dossier, rangées par mois, ou seulement copiées dans le presse-papiers."),
    (Page::Keys, 3, "Tes touches", "Clique sur un raccourci puis appuie sur la combinaison voulue."),
    (Page::Upload, 4, "Tes envois", "Choisis où partent images, fichiers et textes, puis vérifie avec Tester."),
    (Page::Home, 0, "Tout est ici", "Ferme la fenêtre quand tu veux : ScreenApp reste près de l'horloge. Clic droit sur son icône pour la rouvrir."),
];

thread_local! {
    /// Zones repérées au dernier dessin, pour la visite guidée.
    static MARKS: RefCell<Vec<(u8, R)>> = const { RefCell::new(Vec::new()) };
}

fn mark(id: u8, r: R) {
    MARKS.with(|m| m.borrow_mut().push((id, r)));
}

/// Visite guidée : tout est assombri sauf la zone à régler, entourée d'ambre, avec une bulle d'explication.
unsafe fn draw_tour(p: &mut Painter, step: usize) {
    let Some(&(_, id, title, text)) = TOUR.get(step) else { return };
    let Some(t) = MARKS.with(|m| m.borrow().iter().find(|(i, _)| *i == id).map(|(_, r)| *r)) else { return };
    let t = t.inset(-6.0, -6.0);
    let shade = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.62 };
    let around = [
        R::new(0.0, 0.0, WIN_W, t.y.max(0.0)),
        R::new(0.0, t.y + t.h, WIN_W, (WIN_H - t.y - t.h).max(0.0)),
        R::new(0.0, t.y, t.x.max(0.0), t.h),
        R::new(t.x + t.w, t.y, (WIN_W - t.x - t.w).max(0.0), t.h),
    ];
    for r in around {
        p.fill(r, 0.0, shade);
        p.hit(r, Act::TourBlock); // le reste de la fenêtre ne réagit pas pendant la visite
    }
    p.stroke(t, R_CARD + 2.0, P().accent, 2.0);

    // Bulle : sous la zone si possible, sinon au-dessus, sinon à droite, sinon dedans.
    let (bw, bh) = (372.0, 168.0);
    let x = (t.x + t.w / 2.0 - bw / 2.0).clamp(12.0, WIN_W - bw - 12.0);
    let (bx, by) = if t.y + t.h + 12.0 + bh <= WIN_H - 8.0 {
        (x, t.y + t.h + 12.0)
    } else if t.y - 12.0 - bh >= 8.0 {
        (x, t.y - 12.0 - bh)
    } else if t.x + t.w + 12.0 + bw <= WIN_W - 8.0 {
        (t.x + t.w + 12.0, (t.y + 16.0).min(WIN_H - bh - 12.0))
    } else {
        (t.x + t.w - bw - 16.0, t.y + t.h - bh - 16.0)
    };
    let b = R::new(bx, by, bw, bh);
    p.hit(b, Act::TourBlock);
    p.fill(R::new(b.x, b.y + 4.0, b.w, b.h), R_CARD, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.3 });
    p.fill(b, R_CARD, P().card);
    p.stroke(b, R_CARD, P().accent, 1.0);
    let label = format!("{} {} / {}", crate::i18n::tr("Visite guidée"), step + 1, TOUR.len());
    p.left(&label.to_uppercase(), &p.f.label, R::new(b.x + 16.0, b.y + 12.0, b.w - 32.0, 16.0), P().accent);
    p.left(title, &p.f.body_bold, R::new(b.x + 16.0, b.y + 32.0, b.w - 32.0, 20.0), P().text);
    p.left(text, &p.f.small_wrap, R::new(b.x + 16.0, b.y + 56.0, b.w - 32.0, 54.0), P().muted);
    let last = step + 1 == TOUR.len();
    let yb = b.y + b.h - 44.0;
    if !last {
        p.button(R::new(b.x + 16.0, yb, 84.0, 30.0), "Passer", None, false, Act::TourSkip);
    }
    if step > 0 {
        p.button(R::new(b.x + b.w - 16.0 - 112.0 - 8.0 - 112.0, yb, 112.0, 30.0), "Précédent", None, false, Act::TourPrev);
    }
    p.button(
        R::new(b.x + b.w - 16.0 - 112.0, yb, 112.0, 30.0),
        if last { "Terminer" } else { "Suivant" },
        None,
        true,
        if last { Act::TourFinish } else { Act::TourNext },
    );
}

unsafe fn draw_home(p: &mut Painter, r: R, c: &config::Config) {
    page_header(p, r, "Accueil", "Une touche, une zone, c'est copié.");
    let mut y = 108.0;

    // Quatre actions, en liste : icône, nom, description, touche.
    p.section("Capturer", R::new(r.x, y, r.w, 16.0));
    y += 22.0;
    let rh = 56.0;
    let gif_running = crate::recorder::is_running();
    let rows = [
        (IC_CROP, "Une zone", "Copiée dès que tu relâches la souris", config::hotkey_text(c.hk_region), Act::CaptureRegion),
        (IC_FULL, "L'écran entier", "Tous les moniteurs d'un coup", config::hotkey_text(c.hk_full), Act::CaptureFull),
        (
            IC_GIF,
            if gif_running { "Arrêter le GIF" } else { "Un GIF animé" },
            if gif_running { "Enregistrement en cours" } else { "Choisis la zone, rappuie pour arrêter" },
            config::hotkey_text(c.hk_gif),
            Act::CaptureGif,
        ),
        (IC_WINDOW, "La fenêtre active", "Celle au premier plan, sans son ombre", config::hotkey_text(c.hk_window), Act::Nav(Page::Keys)),
    ];
    let list = R::new(r.x, y, r.w, rows.len() as f32 * rh);
    mark(1, list);
    p.card(list);
    for (i, (ic, title, desc, key, act)) in rows.into_iter().enumerate() {
        let row = R::new(list.x, y, list.w, rh);
        let hov = p.hit(row, act);
        if hov {
            let rr = if i == 0 { row.inset(1.0, 1.0) } else { R::new(row.x + 1.0, row.y, row.w - 2.0, row.h - 1.0) };
            p.fill(rr, R_CARD - 1.0, P().card_hover);
        }
        p.center(ic, &p.f.icon_big, R::new(row.x + 16.0, row.y, 28.0, rh), if hov { P().accent } else { P().muted });
        p.left(title, &p.f.body_bold, R::new(row.x + 58.0, row.y + 9.0, row.w - 300.0, 20.0), P().text);
        p.left(desc, &p.f.small, R::new(row.x + 58.0, row.y + 29.0, row.w - 300.0, 26.0), P().muted);
        p.keycaps(R::new(row.x + row.w - 236.0, row.y, 220.0, rh), &key);
        if i < 3 {
            p.separator(row.x + 16.0, y + rh, row.w - 32.0);
        }
        y += rh;
    }
    y += 22.0;

    // Destination.
    p.section("Destination", R::new(r.x, y, r.w, 16.0));
    y += 22.0;
    let dr = R::new(r.x, y, r.w, 60.0);
    p.card(dr);
    p.center(if c.save { IC_FOLDER } else { IC_PASTE }, &p.f.icon_big, R::new(dr.x + 16.0, dr.y, 28.0, dr.h), P().muted);
    if c.save {
        p.left("Presse-papiers et dossier", &p.f.body_bold, R::new(dr.x + 58.0, dr.y + 10.0, dr.w - 200.0, 20.0), P().text);
        p.left(&c.folder, &p.f.small_line, R::new(dr.x + 58.0, dr.y + 30.0, dr.w - 200.0, 18.0), P().muted);
        p.button(R::new(dr.x + dr.w - 124.0, dr.y + 14.0, 108.0, 32.0), "Ouvrir", Some(IC_FOLDER), false, Act::OpenFolder);
    } else {
        p.left("Presse-papiers uniquement", &p.f.body_bold, R::new(dr.x + 58.0, dr.y + 10.0, dr.w - 200.0, 20.0), P().text);
        p.left("Aucun fichier créé, colle avec Ctrl+V", &p.f.small, R::new(dr.x + 58.0, dr.y + 30.0, dr.w - 200.0, 18.0), P().muted);
        p.button(R::new(dr.x + dr.w - 124.0, dr.y + 14.0, 108.0, 32.0), "Modifier", None, false, Act::Nav(Page::Capture));
    }
    y += 60.0 + 16.0;

    if y + 20.0 < WIN_H {
        p.left("Pendant la capture : 1 à 6 pour dessiner, S pour sélectionner, O pour copier le texte, C pour copier une couleur.", &p.f.small, R::new(r.x, y, r.w, 36.0), P().subtle);
    }
}

unsafe fn draw_capture(p: &mut Painter, r: R, c: &config::Config) {
    page_header(p, r, "Capture", "Où vont tes captures, dans quel format, et comment.");
    // Carte « destination ».
    let card = R::new(r.x, 108.0, r.w, 3.0 * 60.0 + 8.0);
    mark(2, card);
    p.card(card);
    let row_h = 60.0;
    let mut y = card.y + 4.0;
    let row = |y: f32| R::new(card.x + 20.0, y, card.w - 40.0, row_h);

    let r1 = row(y);
    p.left("Enregistrer les captures sur ce PC", &p.f.body_bold, R::new(r1.x, r1.y + 8.0, r1.w - 80.0, 20.0), P().text);
    p.left("Désactivé : presse-papiers seulement, aucun fichier créé.", &p.f.small, R::new(r1.x, r1.y + 28.0, r1.w - 80.0, 30.0), P().muted);
    p.toggle(R::new(r1.x + r1.w - 60.0, r1.y, 60.0, row_h), c.save, Act::ToggleSave);
    p.separator(r1.x, y + row_h, r1.w);
    y += row_h;

    let r2 = row(y);
    p.left("Dossier (un sous-dossier par mois)", &p.f.body_bold, R::new(r2.x, r2.y + 8.0, r2.w - 140.0, 20.0), if c.save { P().text } else { P().muted });
    p.left(&c.folder, &p.f.small_line, R::new(r2.x, r2.y + 28.0, r2.w - 140.0, 20.0), P().muted);
    if c.save {
        p.button(R::new(r2.x + r2.w - 112.0, r2.y + 14.0, 112.0, 32.0), "Changer…", Some(IC_FOLDER), false, Act::ChangeFolder);
    }
    p.separator(r2.x, y + row_h, r2.w);
    y += row_h;

    let r3 = row(y);
    p.left("Format de l'image", &p.f.body_bold, R::new(r3.x, r3.y + 8.0, 200.0, 20.0), P().text);
    let desc = match c.format {
        Format::Png => "Net, idéal pour texte et interfaces.",
        Format::Jpg => "Léger, pour photos et jeux.",
        Format::Bmp => "Sans compression, très lourd.",
    };
    let ctl_w = 3.0 * 54.0 + if c.format == Format::Jpg { 3.0 * 44.0 + 14.0 } else { 0.0 };
    p.left(desc, &p.f.small, R::new(r3.x, r3.y + 28.0, r3.w - ctl_w - 24.0, 30.0), P().muted);
    // Contrôle segmenté.
    let seg_w = 54.0;
    let mut sx = r3.x + r3.w - 3.0 * seg_w;
    let qual_w = 44.0;
    if c.format == Format::Jpg {
        sx -= 3.0 * qual_w + 14.0;
    }
    let seg = R::new(sx - 4.0, r3.y + 12.0, 3.0 * seg_w + 8.0, 36.0);
    p.fill(seg, R_CTRL + 2.0, P().field);
    p.stroke(seg, R_CTRL + 2.0, P().stroke, 1.0);
    for (i, (f, label)) in [(Format::Png, "PNG"), (Format::Jpg, "JPG"), (Format::Bmp, "BMP")].into_iter().enumerate() {
        let b = R::new(sx + i as f32 * seg_w, r3.y + 16.0, seg_w, 28.0);
        let hov = p.hit(b, Act::SetFormat(i as u8));
        if c.format == f {
            p.fill(b, R_CTRL, P().accent);
        } else if hov {
            p.fill(b, R_CTRL, P().card_hover);
        }
        p.center(label, &p.f.body_bold, b, if c.format == f { P().on_accent } else { P().muted });
    }
    if c.format == Format::Jpg {
        let qx = r3.x + r3.w - 3.0 * qual_w;
        for (i, q) in [70u8, 85, 95].into_iter().enumerate() {
            let b = R::new(qx + i as f32 * qual_w, r3.y + 16.0, qual_w - 4.0, 28.0);
            let hov = p.hit(b, Act::SetQuality(q));
            let sel = c.jpeg_quality == q;
            p.fill(b, R_CTRL, if sel { P().accent_soft } else if hov { P().card_hover } else { P().field });
            p.stroke(b, R_CTRL, if sel { P().accent } else { P().stroke }, 1.0);
            p.center(&format!("{q} %"), &p.f.small_line, b, if sel { P().accent } else { P().muted });
        }
    }

    // Tuiles d'options.
    let tiles: [(&str, &str, bool, Act); 6] = [
        ("Barre de dessin dès l'appui", "Sinon, Maj pour dessiner.", c.capture_toolbar, Act::ToggleAnnotate),
        ("Son de capture", "Un petit déclic à chaque capture.", c.sound, Act::ToggleSound),
        ("Afficher le curseur", "La souris apparaît sur l'image.", c.cursor, Act::ToggleCursor),
        ("Masquer les icônes du bureau", "Le temps de la capture seulement.", c.hide_icons, Act::ToggleHideIcons),
        ("Notifications", "Confirme captures et liens copiés.", c.notify, Act::ToggleNotify),
        ("Démarrer avec Windows", "En silence, prête à capturer.", crate::autostart::is_enabled(), Act::ToggleAutostart),
    ];
    let gap = 12.0;
    let tw = (r.w - gap) / 2.0;
    let th = 64.0;
    let ty = card.y + card.h + 16.0;
    for (i, (title, desc, on, a)) in tiles.into_iter().enumerate() {
        let t = R::new(r.x + (i % 2) as f32 * (tw + gap), ty + (i / 2) as f32 * (th + gap), tw, th);
        let hov = p.hovering(t, a);
        p.fill(t, R_CARD, if hov { P().card_hover } else { P().card });
        p.stroke(t, R_CARD, P().stroke, 1.0);
        p.left(title, &p.f.body_bold, R::new(t.x + 16.0, t.y + 12.0, t.w - 84.0, 20.0), P().text);
        p.left(desc, &p.f.small, R::new(t.x + 16.0, t.y + 31.0, t.w - 84.0, 30.0), P().muted);
        p.toggle(R::new(t.x + t.w - 76.0, t.y, 60.0, th), on, a);
        // Toute la tuile est cliquable.
        p.hits.insert(0, (t, a));
    }
}

unsafe fn draw_keys(p: &mut Painter, r: R, c: &config::Config, recording: Option<u8>) {
    page_header(p, r, "Raccourcis", "Clique sur une touche puis appuie sur la combinaison de ton choix.");
    let rh = 60.0;
    let card = R::new(r.x, 104.0, r.w, 5.0 * rh + 12.0);
    mark(3, card);
    p.card(card);
    let mut y = card.y + 4.0;
    for (i, title, desc, hk) in [
        (1u8, "Capturer une zone", "Copiée dès la sélection. Maj en relâchant pour dessiner.", c.hk_region),
        (2u8, "Capturer l'écran entier", "Tous les moniteurs, sans rien demander.", c.hk_full),
        (3u8, "Enregistrer un GIF", "Choisis la zone ; rappuie pour arrêter (30 s max).", c.hk_gif),
        (4u8, "Capturer la fenêtre active", "La fenêtre au premier plan, sans son ombre.", c.hk_window),
    ] {
        let row = R::new(card.x + 20.0, y, card.w - 40.0, rh);
        p.left(title, &p.f.body_bold, R::new(row.x, row.y + 8.0, row.w - 210.0, 20.0), P().text);
        p.left(desc, &p.f.small, R::new(row.x, row.y + 28.0, row.w - 210.0, 30.0), P().muted);
        let rec = recording == Some(i);
        let slot = R::new(row.x + row.w - 190.0, row.y + 12.0, 190.0, 36.0);
        if rec {
            p.chip(slot, "Appuie sur une touche…", true, Act::Record(i));
        } else {
            let hov = p.hit(slot, Act::Record(i));
            if hov {
                p.fill(slot, R_CTRL, P().card_hover);
                p.stroke(slot, R_CTRL, P().off, 1.0);
            }
            p.keycaps(slot.inset(8.0, 0.0), &config::hotkey_text(hk));
        }
        p.separator(row.x, y + rh, row.w);
        y += rh;
    }
    let row = R::new(card.x + 20.0, y, card.w - 40.0, rh + 4.0);
    p.row_text(row, "Remplacer l'Outil Capture de Windows", "Impr. écran ouvre l'outil de Windows 11 par défaut. Activé, la touche revient à ScreenApp.");
    p.toggle(R::new(row.x + row.w - 60.0, row.y, 60.0, row.h), !crate::autostart::snipping_on_printscreen(), Act::ToggleSnip);

    let by = card.y + card.h + 14.0;
    p.button(R::new(r.x, by, 180.0, 34.0), "Rétablir par défaut", None, false, Act::ResetKeys);
    p.left(
        "Touches interceptées avant les jeux, même en plein écran. Échap annule.",
        &p.f.small_wrap,
        R::new(r.x + 196.0, by, r.w - 196.0, 34.0),
        P().muted,
    );
}

/// Renvoie l'emplacement du champ « Client ID » s'il doit être affiché.
unsafe fn draw_upload(
    p: &mut Painter,
    r: R,
    c: &config::Config,
    tests: &[Option<(String, bool)>; 3],
    customs: &[crate::upload::Custom],
) -> Option<R> {
    page_header(p, r, "Envoi en ligne", "Choisis où partent tes images, fichiers et textes. Le lien est copié tout seul.");
    p.button(R::new(r.x + r.w - 190.0, 30.0, 190.0, 34.0), "Envoyer un fichier…", Some(IC_UPLOAD), true, Act::SendFile);

    let row_h = 62.0;
    let card = R::new(r.x, 112.0, r.w, 3.0 * row_h + 8.0);
    mark(4, card);
    p.card(card);
    let rows = [
        (0u8, IC_CAMERA, "Images", "Captures d'écran", &c.image_dest),
        (1u8, IC_VIDEO, "Fichiers et vidéos", "Envoyer un fichier…", &c.file_dest),
        (2u8, IC_PASTE, "Texte", "Texte du presse-papiers", &c.text_dest),
    ];
    let mut y = card.y + 4.0;
    for (i, ic, title, desc, dest) in rows {
        let row = R::new(card.x + 18.0, y, card.w - 36.0, row_h);
        let ib = R::new(row.x, row.y + 12.0, 38.0, 38.0);
        p.center(ic, &p.f.icon_big, ib, P().muted);
        p.left(title, &p.f.body_bold, R::new(row.x + 52.0, row.y + 10.0, 200.0, 20.0), P().text);
        let (status, col) = match &tests[i as usize] {
            Some((t, ok)) => (t.clone(), if *ok { P().good } else { P().danger }),
            None => (desc.to_string(), P().muted),
        };
        p.left(&status, &p.f.small, R::new(row.x + 52.0, row.y + 30.0, row.w - 52.0 - 290.0, 30.0), col);
        let label = if i == 0 && *dest == Dest::None { "Aucun".to_string() } else { dest.name() };
        p.chip(R::new(row.x + row.w - 280.0, row.y + 14.0, 186.0, 34.0), &format!("{label}  ▾"), false, Act::PickDest(i));
        p.button(R::new(row.x + row.w - 84.0, row.y + 14.0, 84.0, 34.0), "Tester", None, false, Act::Test(i));
        if i < 2 {
            p.separator(row.x, y + row_h, row.w);
        }
        y += row_h;
    }

    // Envoi automatique.
    let mut y = card.y + card.h + 14.0;
    let t = R::new(r.x, y, r.w, 56.0);
    let hov = p.hovering(t, Act::ToggleAutoUpload);
    p.fill(t, R_CARD, if hov { P().card_hover } else { P().card });
    p.stroke(t, R_CARD, P().stroke, 1.0);
    p.left("Envoyer chaque capture automatiquement", &p.f.body_bold, R::new(t.x + 18.0, t.y + 8.0, t.w - 100.0, 20.0), P().text);
    p.left("Vers la destination « Images », le lien remplace l'image copiée.", &p.f.small, R::new(t.x + 18.0, t.y + 28.0, t.w - 100.0, 30.0), P().muted);
    p.toggle(R::new(t.x + t.w - 76.0, t.y, 60.0, t.h), c.auto_upload, Act::ToggleAutoUpload);
    p.hits.insert(0, (t, Act::ToggleAutoUpload));
    y += 56.0 + 14.0;

    let mut edit = None;
    if matches!(c.image_dest, Dest::Imgur | Dest::Imgbb) {
        let imgbb = c.image_dest == Dest::Imgbb;
        let label = if imgbb { "Clé API ImgBB" } else { "Client ID Imgur" };
        p.left(label, &p.f.body_bold, R::new(r.x, y, 130.0, 34.0), P().text);
        let field = R::new(r.x + 130.0, y, r.w - 130.0 - 160.0, 34.0);
        p.fill(field, R_CTRL, P().field);
        p.stroke(field, R_CTRL, P().stroke, 1.0);
        edit = Some(field.inset(12.0, 8.0));
        p.button(R::new(r.x + r.w - 150.0, y, 150.0, 34.0), if imgbb { "Créer une clé" } else { "Créer un Client ID" }, Some(IC_LINK), false, Act::ImgurHelp);
        y += 40.0;
        let help = if imgbb {
            "Gratuit : crée un compte sur imgbb.com, puis « Get API key » sur la page qui s'ouvre, et colle la clé ici. Tes images restent dans ton compte et s'affichent en aperçu sur Discord. Si ImgBB refuse un envoi, l'image part sur Catbox."
        } else {
            "Sur la page Imgur : connecte-toi, donne un nom (ex. ScreenApp), choisis « Anonymous usage without user authorization », mets https://imgur.com en callback et ton e-mail, valide, puis colle ici le Client ID affiché."
        };
        p.left(help, &p.f.small, R::new(r.x, y, r.w, 34.0), P().muted);
        y += 40.0;
    }

    // Hébergeurs personnalisés.
    p.left("Hébergeurs personnalisés", &p.f.h2, R::new(r.x, y, 300.0, 30.0), P().text);
    p.button(R::new(r.x + r.w - 170.0, y - 2.0, 170.0, 32.0), "Importer un .sxcu…", None, false, Act::ImportSxcu);
    y += 38.0;
    if customs.is_empty() {
        p.left(
            "Ton hébergeur propose un fichier .sxcu (souvent « config ShareX ») ? Glisse-le dans cette fenêtre ou importe-le : il sera prêt à l'emploi.",
            &p.f.small_wrap,
            R::new(r.x, y, r.w, 36.0),
            P().muted,
        );
    } else {
        let mut x = r.x;
        for (i, cu) in customs.iter().enumerate() {
            let kinds: Vec<&str> = cu.kinds.iter().map(|k| match k {
                Kind::Image => "images",
                Kind::File => "fichiers",
                Kind::Text => "texte",
            }).collect();
            let label = format!("{}  ·  {}", cu.name, kinds.join(", "));
            let wdt = (label.chars().count() as f32 * 6.6 + 54.0).min(r.w);
            if x + wdt > r.x + r.w {
                x = r.x;
                y += 40.0;
            }
            if y + 34.0 > WIN_H - 8.0 {
                break;
            }
            let chip = R::new(x, y, wdt, 32.0);
            p.fill(chip, R_CTRL, P().field);
            p.stroke(chip, R_CTRL, P().stroke, 1.0);
            p.left(&label, &p.f.small_line, R::new(chip.x + 12.0, chip.y, chip.w - 40.0, chip.h), P().text);
            let xr = R::new(chip.x + chip.w - 30.0, chip.y + 4.0, 24.0, 24.0);
            let hov = p.hit(xr, Act::RemoveCustom(i));
            if hov {
                p.fill(xr, 4.0, P().card_hover);
            }
            p.center("✕", &p.f.small_line, xr, if hov { P().danger } else { P().muted });
            x += wdt + 8.0;
        }
    }
    edit
}

unsafe fn draw_history(
    p: &mut Painter,
    r: R,
    items: &[crate::history::Entry],
    thumbs: &std::collections::HashMap<String, Option<(u32, u32, Vec<u8>)>>,
) {
    page_header(p, r, "Historique", "Tes dernières captures, GIF et liens envoyés.");
    if !items.is_empty() {
        p.button(R::new(r.x + r.w - 110.0, 30.0, 110.0, 32.0), "Effacer", None, false, Act::HistClear);
    }
    if items.is_empty() {
        let card = R::new(r.x, 108.0, r.w, 120.0);
        p.card(card);
        p.center("Rien pour l'instant : tes prochaines captures apparaîtront ici.", &p.f.body, card, P().muted);
        return;
    }
    let rh = 64.0;
    let mut y = 104.0;
    for (i, e) in items.iter().enumerate() {
        if y + rh > WIN_H - 12.0 {
            break;
        }
        let row = R::new(r.x, y, r.w, rh - 8.0);
        p.card(row);
        // Miniature (ou type du contenu s'il n'y en a pas).
        let th = R::new(row.x + 8.0, row.y + 6.0, 72.0, row.h - 12.0);
        let exists = !e.path.is_empty() && std::path::Path::new(&e.path).exists();
        let th_hov = exists && p.hit(th, Act::HistOpen(i));
        p.fill(th, 4.0, P().field);
        match thumbs.get(&e.thumb).and_then(|t| t.as_ref()) {
            Some((w, h, px)) => p.image(th.inset(1.0, 1.0), *w, *h, px),
            None => p.center(&kind_label(e).to_uppercase(), &p.f.label, th, P().subtle),
        }
        p.stroke(th, 4.0, if th_hov { P().accent } else { P().stroke }, 1.0);
        let name = if !e.path.is_empty() {
            std::path::Path::new(&e.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| e.path.clone())
        } else if !e.link.is_empty() {
            e.link.clone()
        } else {
            "Presse-papiers seulement".to_string()
        };
        // Boutons à droite d'abord : le nom prend toute la place qui reste.
        let mut bx = row.x + row.w - 12.0;
        let by = row.y + (row.h - 32.0) / 2.0;
        bx -= 32.0;
        p.button(R::new(bx, by, 32.0, 32.0), "", Some(IC_DELETE), false, Act::HistDelete(i));
        if exists {
            bx -= 40.0;
            p.button(R::new(bx, by, 32.0, 32.0), "", Some(IC_FOLDER), false, Act::HistFolder(i));
        }
        if !e.link.is_empty() {
            bx -= 40.0;
            p.button(R::new(bx, by, 32.0, 32.0), "", Some(IC_LINK), false, Act::HistCopy(i));
        }
        if exists {
            bx -= 80.0;
            p.button(R::new(bx, by, 72.0, 32.0), "Ouvrir", None, false, Act::HistOpen(i));
        }
        let tx = row.x + 94.0;
        let tw = bx - tx - 12.0;
        p.left(&name, &p.f.body_bold, R::new(tx, row.y + 8.0, tw, 20.0), P().text);
        let sub = format!("{} · {}", kind_label(e), e.when);
        p.left(&sub, &p.f.small_line, R::new(tx, row.y + 28.0, tw, 18.0), if e.kind == "GIF" { P().accent } else { P().muted });
        y += rh;
    }
}

unsafe fn draw_about(p: &mut Painter, r: R) {
    page_header(p, r, "À propos", "Un outil de capture qui ne se fait pas remarquer.");
    let card = R::new(r.x, 108.0, r.w, 170.0);
    p.card(card);
    p.logo(R::new(card.x + 24.0, card.y + 24.0, 64.0, 64.0));
    p.left("ScreenApp", &p.f.title, R::new(card.x + 116.0, card.y + 24.0, 300.0, 36.0), P().text);
    p.left(concat!("Version ", env!("CARGO_PKG_VERSION")), &p.f.body, R::new(card.x + 116.0, card.y + 60.0, 300.0, 20.0), P().muted);
    let mem = crate::memory_mb();
    p.left(
        &format!("Mémoire utilisée en ce moment : {mem:.1} Mo (moins quand cette fenêtre est fermée)."),
        &p.f.small,
        R::new(card.x + 116.0, card.y + 84.0, card.w - 140.0, 32.0),
        P().muted,
    );
    // Mises à jour.
    let uc = R::new(r.x, card.y + card.h + 16.0, r.w, 76.0);
    p.card(uc);
    let ib = R::new(uc.x + 18.0, uc.y + 18.0, 40.0, 40.0);
    p.center(IC_UPLOAD, &p.f.icon_big, ib, P().muted);
    use crate::update::Status;
    let (title, desc, button): (String, String, Option<(&str, Act, bool)>) = match crate::update_status() {
        Status::Idle => ("Mises à jour".into(), "ScreenApp vérifie à chaque démarrage.".into(), Some(("Vérifier", Act::CheckUpdate, false))),
        Status::Checking => ("Recherche en cours…".into(), "Connexion à GitHub.".into(), None),
        Status::UpToDate => ("Tu as la dernière version".into(), concat!("Version ", env!("CARGO_PKG_VERSION"), " à jour.").into(), Some(("Vérifier", Act::CheckUpdate, false))),
        Status::Available { version, .. } => (
            format!("Version {version} disponible"),
            "Téléchargement et installation en un clic, ScreenApp redémarre toute seule.".into(),
            Some(("Mettre à jour", Act::InstallUpdate, true)),
        ),
        Status::Downloading { version } => (format!("Installation de la version {version}…"), "ScreenApp va se fermer puis se relancer.".into(), None),
        Status::Failed(e) => ("Vérification impossible".into(), e, Some(("Réessayer", Act::CheckUpdate, false))),
    };
    p.left(&title, &p.f.body_bold, R::new(uc.x + 72.0, uc.y + 16.0, uc.w - 240.0, 20.0), P().text);
    p.left(&desc, &p.f.small, R::new(uc.x + 72.0, uc.y + 36.0, uc.w - 240.0, 32.0), P().muted);
    if let Some((label, a, primary)) = button {
        p.button(R::new(uc.x + uc.w - 158.0, uc.y + 22.0, 140.0, 32.0), label, None, primary, a);
    }

    let by = card.y + 120.0;
    p.button(R::new(card.x + 24.0, by, 150.0, 34.0), "Code source", Some(IC_LINK), false, Act::GitHub);
    p.button(R::new(card.x + 186.0, by, 170.0, 34.0), "Journal d'erreurs", None, false, Act::OpenLog);
    p.button(R::new(card.x + card.w - 174.0, by, 150.0, 34.0), "Quitter ScreenApp", None, false, Act::Quit);

    // Apparence : langue et thème.
    let c = config::get();
    let ac = R::new(r.x, uc.y + uc.h + 16.0, r.w, 112.0);
    p.card(ac);
    for (row, (title, desc, cur, opts, mk)) in [
        ("Langue", "Langue du système par défaut.", c.lang.as_str(), [("auto", "Auto"), ("fr", "Français"), ("en", "English")], Act::SetLang as fn(u8) -> Act),
        ("Thème", "Suit le mode de Windows par défaut.", c.theme.as_str(), [("auto", "Auto"), ("dark", "Sombre"), ("light", "Clair")], Act::SetTheme as fn(u8) -> Act),
    ]
    .into_iter()
    .enumerate()
    {
        let y = ac.y + 8.0 + row as f32 * 50.0;
        p.left(title, &p.f.body_bold, R::new(ac.x + 20.0, y + 4.0, 200.0, 20.0), P().text);
        p.left(desc, &p.f.small_line, R::new(ac.x + 20.0, y + 24.0, ac.w - 360.0, 18.0), P().muted);
        for (i, (key, label)) in opts.into_iter().enumerate() {
            let b = R::new(ac.x + ac.w - 20.0 - (3 - i) as f32 * 104.0, y + 6.0, 98.0, 32.0);
            p.chip(b, label, cur == key, mk(i as u8));
        }
    }
}

// ---------- Champ texte natif (Client ID Imgur) ----------

/// Crée, place ou retire le champ texte selon la page affichée.
unsafe fn sync_edit() {
    let Some((hwnd, rect, edit, dpi)) = with(|u| (u.hwnd, u.edit_rect, u.edit, u.dpi)) else { return };
    let s = dpi / 96.0;
    match rect {
        Some(r) => {
            let (x, y, wdt, h) = ((r.x * s) as i32, (r.y * s) as i32, (r.w * s) as i32, (r.h * s) as i32);
            if edit.is_null() {
                let font = CreateFontW(
                    -((13.5 * s) as i32), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr(),
                );
                let e = CreateWindowExW(
                    0,
                    wide("EDIT").as_ptr(),
                    wide(&{
                        let c = config::get();
                        c.key_for(&c.image_dest)
                    })
                    .as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                    x, y, wdt, h,
                    hwnd, 900 as _, GetModuleHandleW(null()), null(),
                );
                SendMessageW(e, WM_SETFONT, font as usize, 1);
                SendMessageW(e, 0x1501 /* EM_SETCUEBANNER */, 1, wide(&crate::i18n::tr(if config::get().image_dest == Dest::Imgbb { "Colle ici ta clé API" } else { "Colle ici ton Client ID" })).as_ptr() as isize);
                with(|u| {
                    u.edit = e;
                    u.edit_font = font;
                });
            } else {
                SetWindowPos(edit, null_mut(), x, y, wdt, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        None => {
            if !edit.is_null() {
                DestroyWindow(edit);
                with(|u| {
                    u.edit = null_mut();
                    if !u.edit_font.is_null() {
                        DeleteObject(u.edit_font);
                    }
                    u.edit_font = null_mut();
                });
            }
        }
    }
}

// ---------- Actions ----------

unsafe fn redraw() {
    if let Some(h) = with(|u| u.hwnd) {
        InvalidateRect(h, null(), 0);
    }
}

pub fn is_visible() -> bool {
    with(|u| unsafe { IsWindowVisible(u.hwnd) != 0 }).unwrap_or(false)
}

/// Réaffiche la fenêtre cachée pendant une capture lancée depuis elle.
pub fn show_again() {
    if let Some(h) = with(|u| u.hwnd) {
        unsafe {
            ShowWindow(h, SW_SHOW);
            SetForegroundWindow(h);
        }
    }
}

/// Après un changement de réglages venu d'ailleurs (menu de l'icône…).
pub fn refresh() {
    unsafe { redraw() };
}

/// Échap : referme ce qui est ouvert par-dessus la page (liste, visionneuse, journal).
unsafe fn on_escape() {
    let closed = with(|u| u.menu.take().is_some() || u.viewer.take().is_some() || u.log.take().is_some()).unwrap_or(false);
    if closed {
        redraw();
    }
}

unsafe fn act(a: Act) {
    let Some((hwnd, main)) = with(|u| (u.hwnd, u.main)) else { return };
    // Tout clic ailleurs annule un enregistrement de touche en cours.
    if !matches!(a, Act::Record(_)) {
        if with(|u| u.recording.take()).flatten().is_some() {
            crate::hotkeys::record_to(null_mut());
        }
    }
    match a {
        Act::Nav(p) => {
            with(|u| {
                u.page = p;
                u.viewer = None;
                u.log = None;
            });
        }
        Act::ViewBack => {
            with(|u| u.viewer = None);
        }
        Act::ViewZoom(z) => {
            with(|u| {
                if let Some(v) = &mut u.viewer {
                    let cur = v.scale() * v.s;
                    let (cx, cy) = (v.canvas.x + v.canvas.w / 2.0, v.canvas.y + v.canvas.h / 2.0);
                    match z {
                        0 => {
                            let t = ZOOMS.iter().rev().find(|f| **f < cur - 0.001).copied().unwrap_or(ZOOMS[0]);
                            v.zoom_at(t, cx, cy);
                        }
                        1 => {
                            let t = ZOOMS.iter().find(|f| **f > cur + 0.001).copied().unwrap_or(ZOOMS[ZOOMS.len() - 1]);
                            v.zoom_at(t, cx, cy);
                        }
                        2 => {
                            v.zoom = 0.0;
                            v.pan = (0.0, 0.0);
                        }
                        _ => v.zoom_at(1.0, cx, cy),
                    }
                }
            });
        }
        Act::ViewEdit => edit_in_viewer(hwnd, main),
        Act::ViewDelete => {
            if let Some(Some(e)) = with(|u| u.viewer.as_ref().map(|v| v.entry.clone())) {
                let i = crate::history::load().iter().position(|x| x.when == e.when && x.path == e.path);
                delete_entry(i, &e);
                with(|u| u.viewer = None);
            }
        }
        Act::HistDelete(i) => {
            if let Some(e) = with(|u| u.history.get(i).cloned()).flatten() {
                delete_entry(Some(i), &e);
            }
        }
        Act::ViewCopy => {
            if let Some(Some(img)) = with(|u| u.viewer.as_ref().and_then(viewer_pixels)) {
                crate::output::copy_image(main, &img);
                crate::notify_always_info("Image copiée", "Colle-la où tu veux avec Ctrl+V.");
            }
        }
        Act::ViewExternal => {
            if let Some(Some(p)) = with(|u| u.viewer.as_ref().map(|v| v.entry.path.clone())) {
                crate::open_url(&p);
            }
        }
        Act::ViewFolder => {
            if let Some(Some(p)) = with(|u| u.viewer.as_ref().map(|v| v.entry.path.clone())) {
                let arg = wide(&format!("/select,\"{}\"", p));
                windows_sys::Win32::UI::Shell::ShellExecuteW(null_mut(), wide("open").as_ptr(), wide("explorer.exe").as_ptr(), arg.as_ptr(), null(), SW_SHOWNORMAL);
            }
        }
        Act::TourNext | Act::TourPrev => {
            with(|u| {
                let j = if a == Act::TourNext { (u.tour + 1).min(TOUR.len() - 1) } else { u.tour.saturating_sub(1) };
                u.tour = j;
                u.page = TOUR[j].0;
                u.menu = None;
                u.viewer = None;
                u.log = None;
            });
        }
        Act::TourSkip => {
            config::update(|c| c.welcome_done = true);
        }
        Act::TourBlock => {}
        Act::TourFinish => {
            // Configuration terminée : la fenêtre se ferme, ScreenApp reste dans la zone de notification.
            config::update(|c| c.welcome_done = true);
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        Act::CaptureRegion | Act::CaptureFull => {
            // On cache la fenêtre le temps de la capture (lParam = 1 : la réafficher après).
            ShowWindow(hwnd, SW_HIDE);
            let id = if a == Act::CaptureRegion { crate::CMD_REGION } else { crate::CMD_FULL };
            PostMessageW(main, WM_COMMAND, id, 1);
        }
        Act::CaptureGif => {
            if !crate::recorder::is_running() {
                ShowWindow(hwnd, SW_HIDE);
                PostMessageW(main, WM_COMMAND, crate::CMD_GIF, 1);
            } else {
                PostMessageW(main, WM_COMMAND, crate::CMD_GIF, 0);
            }
        }
        Act::HistOpen(i) => {
            if let Some(e) = with(|u| u.history.get(i).cloned()).flatten() {
                open_viewer(&e);
            }
        }
        Act::HistFolder(i) => {
            if let Some(e) = with(|u| u.history.get(i).cloned()).flatten() {
                let arg = wide(&format!("/select,\"{}\"", e.path));
                windows_sys::Win32::UI::Shell::ShellExecuteW(null_mut(), wide("open").as_ptr(), wide("explorer.exe").as_ptr(), arg.as_ptr(), null(), SW_SHOWNORMAL);
            }
        }
        Act::HistCopy(i) => {
            if let Some(e) = with(|u| u.history.get(i).cloned()).flatten() {
                crate::output::copy_text(main, &e.link);
                crate::notify_always_info("Lien copié", &e.link);
            }
        }
        Act::HistClear => crate::history::clear(),
        Act::OpenFolder => {
            PostMessageW(main, WM_COMMAND, crate::CMD_FOLDER, 0);
        }
        Act::ToggleSave => config::update(|c| c.save = !c.save),
        Act::ChangeFolder => {
            if let Some(dir) = crate::pick_folder(hwnd) {
                config::update(|c| c.folder = dir);
            }
        }
        Act::ToggleAnnotate => config::update(|c| c.capture_toolbar = !c.capture_toolbar),
        Act::ToggleNotify => config::update(|c| c.notify = !c.notify),
        Act::ToggleAutostart => crate::autostart::set_enabled(!crate::autostart::is_enabled()),
        Act::ToggleSnip => crate::autostart::set_snipping_on_printscreen(!crate::autostart::snipping_on_printscreen()),
        Act::Record(i) => {
            let cur = with(|u| u.recording).flatten();
            if cur == Some(i) {
                with(|u| u.recording = None);
                crate::hotkeys::record_to(null_mut());
            } else {
                with(|u| u.recording = Some(i));
                crate::hotkeys::record_to(hwnd);
            }
        }
        Act::ResetKeys => {
            let d = config::Config::default();
            config::update(|c| {
                c.hk_region = d.hk_region;
                c.hk_full = d.hk_full;
                c.hk_gif = d.hk_gif;
                c.hk_window = d.hk_window;
            });
        }
        Act::ImgurHelp => {
            if config::get().image_dest == Dest::Imgbb {
                crate::open_url("https://api.imgbb.com/");
            } else {
                crate::open_url("https://imgur.com/signin?redirect=https%3A%2F%2Fapi.imgur.com%2Foauth2%2Faddclient");
            }
        }
        Act::PickDest(i) => pick_dest(hwnd, i),
        Act::MenuPick(n) => menu_pick(hwnd, n as usize),
        Act::MenuClose => {
            with(|u| u.menu = None);
        }
        Act::Test(i) => crate::test_upload(kind_of(i)),
        Act::ToggleAutoUpload => config::update(|c| c.auto_upload = !c.auto_upload),
        Act::ImportSxcu => {
            if let Some(path) = crate::pick_sxcu(hwnd) {
                import_path(&path);
            }
        }
        Act::RemoveCustom(i) => {
            if let Some(name) = with(|u| u.customs.get(i).cloned()).flatten() {
                crate::upload::remove_custom(&name);
                let gone = Dest::Custom(name);
                config::update(|c| {
                    for (d, def) in [(&mut c.image_dest, Dest::Catbox), (&mut c.file_dest, Dest::Gofile), (&mut c.text_dest, Dest::Dpaste)] {
                        if *d == gone {
                            *d = def;
                        }
                    }
                });
            }
        }
        Act::SetFormat(i) => config::update(|c| c.format = Format::ALL[i as usize % 3]),
        Act::SetQuality(q) => config::update(|c| c.jpeg_quality = q),
        Act::ToggleSound => config::update(|c| c.sound = !c.sound),
        Act::ToggleCursor => config::update(|c| c.cursor = !c.cursor),
        Act::ToggleHideIcons => config::update(|c| c.hide_icons = !c.hide_icons),
        Act::SendFile => {
            PostMessageW(main, WM_COMMAND, crate::CMD_SEND_FILE, 0);
        }
        Act::GitHub => crate::open_url("https://github.com/ireptorr/ScreenApp"),
        Act::CheckUpdate => crate::check_update(),
        Act::InstallUpdate => crate::install_update(),
        Act::OpenLog => {
            with(|u| u.log = Some((read_log(), 0)));
        }
        Act::LogBack => {
            with(|u| u.log = None);
        }
        Act::LogCopy => {
            let text = std::fs::read_to_string(log_path()).unwrap_or_default();
            crate::output::copy_text(main, &text);
            crate::notify_always_info("Journal copié", "Colle-le dans un message pour signaler le problème.");
        }
        Act::LogFolder => {
            let arg = wide(&format!("/select,\"{}\"", log_path().to_string_lossy()));
            windows_sys::Win32::UI::Shell::ShellExecuteW(null_mut(), wide("open").as_ptr(), wide("explorer.exe").as_ptr(), arg.as_ptr(), null(), SW_SHOWNORMAL);
        }
        Act::LogClear => {
            let _ = std::fs::remove_file(log_path());
            with(|u| u.log = Some((Vec::new(), 0)));
        }
        Act::SetLang(i) => {
            let v = ["auto", "fr", "en"][i as usize % 3];
            config::update(|c| c.lang = v.into());
        }
        Act::SetTheme(i) => {
            let v = ["auto", "dark", "light"][i as usize % 3];
            config::update(|c| c.theme = v.into());
        }
        Act::Quit => {
            PostMessageW(main, WM_COMMAND, crate::CMD_QUIT, 0);
        }
    }
    redraw();
}

fn kind_of(i: u8) -> Kind {
    match i {
        0 => Kind::Image,
        1 => Kind::File,
        _ => Kind::Text,
    }
}

/// Menu des destinations possibles pour un type.
unsafe fn pick_dest(hwnd: HWND, i: u8) {
    let kind = kind_of(i);
    let c = config::get();
    let cur = match kind {
        Kind::Image => c.image_dest.clone(),
        Kind::File => c.file_dest.clone(),
        Kind::Text => c.text_dest.clone(),
    };
    let mut options = Dest::builtins(kind);
    for cu in crate::upload::customs() {
        if cu.kinds.contains(&kind) {
            options.push(Dest::Custom(cu.name));
        }
    }
    let mut items: Vec<(String, bool)> = options
        .iter()
        .map(|d| {
            let label = match d {
                Dest::None => "Aucun (pas d'envoi)".to_string(),
                Dest::Litterbox => "Litterbox (supprimé après 72 h)".to_string(),
                Dest::Imgbb => "ImgBB (clé gratuite, aperçu Discord)".to_string(),
                Dest::Imgur if crate::upload::BUILTIN_IMGUR_ID.is_empty() => "Imgur (Client ID requis)".to_string(),
                Dest::Imgur => "Imgur (aperçu sur Discord)".to_string(),
                Dest::Custom(name) => format!("{name} (personnalisé)"),
                other => other.name(),
            };
            (label, *d == cur)
        })
        .collect();
    items.push(("Importer un hébergeur (.sxcu)…".to_string(), false));
    let _ = hwnd;
    with(|u| {
        let anchor = u.hits.iter().find(|(_, a)| *a == Act::PickDest(i)).map(|(r, _)| *r).unwrap_or(R::new(WIN_W - 300.0, 100.0, 186.0, 34.0));
        u.menu = Some(Menu { kind: i, anchor, items });
    });
}

/// Choix fait dans la liste déroulante des hébergeurs.
unsafe fn menu_pick(hwnd: HWND, n: usize) {
    let Some(Some((i, count))) = with(|u| u.menu.take().map(|m| (m.kind, m.items.len()))) else { return };
    if n + 1 == count {
        if let Some(path) = crate::pick_sxcu(hwnd) {
            import_path(&path);
        }
        return;
    }
    let kind = kind_of(i);
    let mut options = Dest::builtins(kind);
    for cu in crate::upload::customs() {
        if cu.kinds.contains(&kind) {
            options.push(Dest::Custom(cu.name));
        }
    }
    if let Some(d) = options.get(n).cloned() {
        config::update(|c| match kind {
            Kind::Image => c.image_dest = d,
            Kind::File => c.file_dest = d,
            Kind::Text => c.text_dest = d,
        });
        with(|u| u.tests[i as usize] = None);
    }
}

/// Importe un .sxcu et affiche le résultat dans la page Envoi.
unsafe fn import_path(path: &std::path::Path) {
    match crate::import_sxcu(path) {
        Ok(name) => {
            with(|u| {
                u.page = Page::Upload;
                u.tests = [Some((format!("« {name} » importé et sélectionné. Clique sur Tester."), true)), None, None];
            });
        }
        Err(e) => {
            with(|u| {
                u.page = Page::Upload;
                u.tests[0] = Some((format!("Import impossible : {e}"), false));
            });
        }
    }
    redraw();
}

/// Statut affiché pendant un test d'envoi.
pub fn set_test_status(kind: Kind, text: String) {
    let i = kind as usize;
    with(|u| {
        u.tests[i] = Some((text, true));
        LAST_TEST.with(|l| l.set(i));
    });
    unsafe { redraw() };
}

/// Résultat d'un test d'envoi.
pub fn test_result(r: Result<String, String>) {
    let i = LAST_TEST.with(|l| l.get());
    with(|u| {
        u.tests[i] = Some(match r {
            Ok(link) => (format!("Réussi, lien copié : {link}"), true),
            Err(e) => (format!("Échec : {e}"), false),
        })
    });
    unsafe { redraw() };
}

unsafe fn on_key_recorded(vk: u32, mods: u32) {
    let Some(which) = with(|u| u.recording.take()).flatten() else { return };
    if vk == VK_ESCAPE as u32 && mods == 0 {
        redraw();
        return;
    }
    let hk = config::Hotkey { mods, vk };
    // Touche inconnue de la liste : on garde quand même (le nom affichera « ? »).
    config::update(|c| {
        let others: Vec<config::Hotkey> = c.hotkeys().iter().enumerate().filter(|(i, _)| *i + 1 != which as usize).map(|(_, k)| *k).collect();
        if others.contains(&hk) {
            return; // déjà utilisé par un autre raccourci
        }
        match which {
            1 => c.hk_region = hk,
            2 => c.hk_full = hk,
            3 => c.hk_gif = hk,
            _ => c.hk_window = hk,
        }
    });
    redraw();
}

// ---------- Fenêtre ----------

unsafe fn mouse_pos(lp: LPARAM, dpi: f32) -> (f32, f32) {
    let (x, y) = crate::util::point_from_lparam(lp);
    let s = dpi / 96.0;
    (x as f32 / s, y as f32 / s)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            BeginPaint(hwnd, &mut ps);
            with(|u| render(u));
            EndPaint(hwnd, &ps);
            sync_edit();
            0
        }
        WM_SIZE => {
            with(|u| {
                if let Some(rt) = &u.rt {
                    let wdt = (lp & 0xFFFF) as u32;
                    let h = ((lp >> 16) & 0xFFFF) as u32;
                    let _ = rt.Resize(&D2D_SIZE_U { width: wdt, height: h });
                }
            });
            0
        }
        WM_DPICHANGED => {
            let dpi = (wp & 0xFFFF) as f32;
            with(|u| {
                u.dpi = dpi;
                u.rt = None;
            });
            let r = &*(lp as *const RECT);
            SetWindowPos(hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            // Le champ texte est recréé à la bonne taille.
            if let Some(e) = with(|u| u.edit) {
                if !e.is_null() {
                    DestroyWindow(e);
                    with(|u| u.edit = null_mut());
                }
            }
            redraw();
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xFFFF) as u16 as i16 as f32;
            let mut pt = POINT { x: (lp & 0xFFFF) as u16 as i16 as i32, y: ((lp >> 16) & 0xFFFF) as u16 as i16 as i32 };
            ScreenToClient(hwnd, &mut pt);
            let done = with(|u| {
                let s = u.dpi / 96.0;
                let (mx, my) = (pt.x as f32 / s, pt.y as f32 / s);
                if let Some((lines, scroll)) = &mut u.log {
                    let step = (delta / 120.0 * 3.0) as i64;
                    *scroll = (*scroll as i64 + step).clamp(0, lines.len().saturating_sub(1) as i64) as usize;
                    return true;
                }
                let Some(v) = &mut u.viewer else { return false };
                if !v.canvas.contains(mx, my) {
                    return false;
                }
                let cur = v.scale() * v.s;
                v.zoom_at(cur * 1.2f32.powf(delta / 120.0), mx, my);
                true
            })
            .unwrap_or(false);
            if done {
                redraw();
            }
            0
        }
        WM_LBUTTONDOWN => {
            let start = with(|u| {
                let (x, y) = mouse_pos(lp, u.dpi);
                if u.hits.iter().any(|(r, a)| *a != Act::MenuClose && r.contains(x, y)) || u.menu.is_some() {
                    return false;
                }
                let Some(v) = &mut u.viewer else { return false };
                if !v.canvas.contains(x, y) || !v.movable() {
                    return false;
                }
                v.drag = Some((x, y, v.pan.0, v.pan.1));
                true
            })
            .unwrap_or(false);
            if start {
                SetCapture(hwnd);
            }
            0
        }
        WM_MOUSEMOVE if with(|u| u.viewer.as_ref().is_some_and(|v| v.drag.is_some())).unwrap_or(false) => {
            with(|u| {
                let (x, y) = mouse_pos(lp, u.dpi);
                if let Some(v) = &mut u.viewer {
                    if let Some((x0, y0, px, py)) = v.drag {
                        v.pan = (px + x - x0, py + y - y0);
                    }
                }
            });
            redraw();
            0
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
            let changed = with(|u| {
                let (x, y) = mouse_pos(lp, u.dpi);
                let h = u.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a);
                let changed = h != u.hover;
                u.hover = h;
                changed
            })
            .unwrap_or(false);
            if changed {
                redraw();
            }
            0
        }
        WM_KEYDOWN if wp as u16 == VK_ESCAPE => {
            on_escape();
            0
        }
        WM_MOUSELEAVE => {
            with(|u| u.hover = None);
            redraw();
            0
        }
        WM_SETCURSOR => {
            if (lp & 0xFFFF) as u32 == HTCLIENT {
                let hand = with(|u| u.hover.is_some_and(|a| a != Act::MenuClose && a != Act::TourBlock)).unwrap_or(false);
                let mut pt = POINT { x: 0, y: 0 };
                GetCursorPos(&mut pt);
                ScreenToClient(hwnd, &mut pt);
                let grab = !hand
                    && with(|u| {
                        let s = u.dpi / 96.0;
                        u.viewer.as_ref().is_some_and(|v| v.movable() && v.canvas.contains(pt.x as f32 / s, pt.y as f32 / s))
                    })
                    .unwrap_or(false);
                if grab {
                    SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
                    return 1;
                }
                SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
                return 1;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_LBUTTONUP if with(|u| u.viewer.as_ref().is_some_and(|v| v.drag.is_some())).unwrap_or(false) => {
            with(|u| {
                if let Some(v) = &mut u.viewer {
                    v.drag = None;
                }
            });
            ReleaseCapture();
            0
        }
        WM_LBUTTONUP => {
            let a = with(|u| {
                let (x, y) = mouse_pos(lp, u.dpi);
                u.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a)
            })
            .flatten();
            if let Some(a) = a {
                act(a);
            } else if with(|u| u.recording.take()).flatten().is_some() {
                crate::hotkeys::record_to(null_mut());
                redraw();
            }
            0
        }
        crate::hotkeys::WM_KEY_RECORDED => {
            on_key_recorded(wp as u32, lp as u32);
            0
        }
        WM_COMMAND => {
            // Saisie dans le champ Client ID Imgur.
            if (wp & 0xFFFF) == 900 && ((wp >> 16) & 0xFFFF) as u32 == EN_CHANGE {
                let e = lp as HWND;
                let n = GetWindowTextLengthW(e);
                let mut buf = vec![0u16; n as usize + 1];
                GetWindowTextW(e, buf.as_mut_ptr(), buf.len() as i32);
                let id = String::from_utf16_lossy(&buf[..n as usize]).trim().to_string();
                let mut c = config::get();
                if c.image_dest == Dest::Imgbb {
                    c.imgbb_key = id;
                } else {
                    c.imgur_id = id;
                }
                c.save();
                config::set_current(c);
            }
            0
        }
        WM_CTLCOLOREDIT => {
            let dc = wp as HDC;
            SetTextColor(dc, P().text_ref);
            SetBkColor(dc, P().field_ref);
            with(|u| u.edit_brush as LRESULT).unwrap_or(0)
        }
        WM_DROPFILES => {
            // Glisser-déposer : un .sxcu est importé, tout autre fichier est envoyé.
            use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
            let drop = wp as HDROP;
            let n = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
            for k in 0..n {
                let mut buf = [0u16; 1024];
                let len = DragQueryFileW(drop, k, buf.as_mut_ptr(), buf.len() as u32) as usize;
                let path = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len]));
                if path.extension().map(|e| e.eq_ignore_ascii_case("sxcu")).unwrap_or(false) {
                    import_path(&path);
                }
            }
            DragFinish(drop);
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            destroy(hwnd);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Mode `--shots <dossier>` : photographie chaque page de la fenêtre (pour les notes de version).
/// Photo de la zone client de la fenêtre.
unsafe fn snap_window(h: HWND) -> Option<crate::capture::Image> {
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let mut pt = POINT { x: 0, y: 0 };
    ClientToScreen(h, &mut pt);
    let (cw, ch) = (rc.right, rc.bottom);
    if cw <= 0 || ch <= 0 {
        return None;
    }
    let screen = GetDC(null_mut());
    let mem = CreateCompatibleDC(screen);
    let bmp = CreateCompatibleBitmap(screen, cw, ch);
    let old = SelectObject(mem, bmp);
    BitBlt(mem, 0, 0, cw, ch, screen, pt.x, pt.y, SRCCOPY | CAPTUREBLT);
    let mut bi = crate::capture::bitmap_info(cw, -ch);
    let mut px = vec![0u8; (cw * ch * 4) as usize];
    GetDIBits(mem, bmp, 0, ch as u32, px.as_mut_ptr() as _, &mut bi, DIB_RGB_COLORS);
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
    ReleaseDC(null_mut(), screen);
    for p in px.chunks_mut(4) {
        p[3] = 255;
    }
    Some(crate::capture::Image { x: 0, y: 0, w: cw, h: ch, px })
}

/// Mode `--shots <dossier>` : photographie chaque écran de l'app, en anglais et en français,
/// en thème sombre et clair (README, notes de version, et repérage des textes coupés).
/// Noms : `<écran>-<langue>-<thème>.png`, par exemple `home-en-dark.png`.
pub fn shots(main: HWND, dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    unsafe {
        // Quelques entrées d'historique, faites à partir d'une vraie photo de l'accueil.
        open(main, Some(Page::Home));
        let Some(h) = with(|u| u.hwnd) else { return };
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        SetCursorPos(0, 0);
        pump(700);
        crate::history::clear();
        if let Some(img) = snap_window(h) {
            let sample = std::env::temp_dir().join("ScreenApp-samples");
            let _ = std::fs::create_dir_all(&sample);
            for (n, (kind, link)) in [("Zone", ""), ("Fenêtre", "https://files.catbox.moe/k3x9qa.png"), ("Écran", "https://gofile.io/d/Xa12Bc")].into_iter().enumerate() {
                let path = sample.join(format!("Capture_2026-12-0{}_21-1{n}-04.png", 6 - n));
                if let Some(png) = crate::output::encode_png(&img) {
                    let _ = std::fs::write(&path, png);
                }
                crate::history::add(kind, &path.to_string_lossy(), link, Some(&img));
            }
        }
        crate::log::line("Capture de page : exemple de journal");
        for lang in ["en", "fr"] {
            for theme in ["dark", "light"] {
                crate::i18n::apply(lang);
                let mut c = config::get();
                c.theme = theme.into();
                config::set_current(c);
                apply_theme();
                let screens: [(&str, Page, u8); 10] = [
                    ("tour", Page::Capture, 4),
                    ("home", Page::Home, 0),
                    ("capture", Page::Capture, 0),
                    ("shortcuts", Page::Keys, 0),
                    ("upload", Page::Upload, 0),
                    ("hosts", Page::Upload, 1),
                    ("history", Page::History, 0),
                    ("viewer", Page::History, 2),
                    ("about", Page::About, 0),
                    ("log", Page::About, 3),
                ];
                for (name, page, extra) in screens {
                    open(main, Some(page));
                    let Some(h) = with(|u| u.hwnd) else { return };
                    with(|u| {
                        u.page = page;
                        u.menu = None;
                        u.viewer = None;
                        u.log = None;
                        u.hover = None;
                    });
                    InvalidateRect(h, null(), 0);
                    pump(250);
                    match extra {
                        1 => pick_dest(h, 0),
                        2 => {
                            if let Some(e) = crate::history::load().first().cloned() {
                                open_viewer(&e);
                            }
                        }
                        3 => {
                            with(|u| u.log = Some((read_log(), 0)));
                        }
                        4 => {
                            let mut c = config::get();
                            c.welcome_done = false;
                            config::set_current(c);
                            with(|u| u.tour = 1);
                        }
                        _ => {}
                    }
                    SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
                    SetCursorPos(0, 0);
                    with(|u| u.hover = None);
                    InvalidateRect(h, null(), 0);
                    pump(500);
                    if let Some(img) = snap_window(h) {
                        if let Some(png) = crate::output::encode_png(&img) {
                            let _ = std::fs::write(dir.join(format!("{name}-{lang}-{theme}.png")), png);
                            crate::log::line(&format!("Capture de page : {name}-{lang}-{theme} ({}x{})", img.w, img.h));
                        }
                    }
                    if extra == 4 {
                        let mut c = config::get();
                        c.welcome_done = true;
                        config::set_current(c);
                    }
                }
            }
        }
    }
}

unsafe fn pump(ms: u64) {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    let mut msg: MSG = std::mem::zeroed();
    while std::time::Instant::now() < end {
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}
