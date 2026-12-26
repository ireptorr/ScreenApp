//! Sélection d'une zone sur l'écran figé, puis annotation avant validation.
//!
//! 1. Sélection : écran assombri, clic-glisser pour choisir la zone (affichée en clair).
//! 2. Édition : barre d'outils sous la zone (rectangle, flèche, crayon, texte,
//!    surligneur, flou), puis Entrée / double-clic / ✓ pour valider.
//! Échap annule tout ; clic droit en édition revient à la sélection.

use crate::annotate::{self, make_font, Shape, Tool};
use crate::capture::{bitmap_info, Image};
use crate::toolbar::{self, Btn, Pick};
use crate::translate::{self, Translated};
use crate::util::{loword, point_from_lparam, wide};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const ACCENT: u32 = 0x0042A9FC;

const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    (b << 16) | (g << 8) | r
}

/// Pastilles de la palette (COLORREF).
const SWATCHES: [u32; 12] = [
    rgb(0xE8, 0x3C, 0x3C), rgb(0xF5, 0x9B, 0x27), rgb(0xFF, 0xD4, 0x3B), rgb(0x28, 0xBE, 0x5A),
    rgb(0x22, 0xC3, 0xD6), rgb(0x25, 0x63, 0xEB), rgb(0x8B, 0x5C, 0xF6), rgb(0xEC, 0x48, 0x99),
    rgb(0xFF, 0xFF, 0xFF), rgb(0x9C, 0xA3, 0xAF), rgb(0x37, 0x41, 0x51), rgb(0x00, 0x00, 0x00),
];

// Couleurs de la palette (tokens DESIGN.md en COLORREF 0x00BBGGRR).
const PAL_BG: u32 = 0x00141719; // CARD #191714
const PAL_STROKE: u32 = 0x0025292D; // STROKE #2D2925
const PAL_FIELD: u32 = 0x001A1D21; // CARD_HOVER #211D1A
const PAL_TEXT: u32 = 0x00EAEEF1; // TEXT
const PAL_MUTED: u32 = 0x007E858A; // SUBTLE

/// Ce qu'on peut cliquer dans la palette.
#[derive(Clone, Copy, PartialEq)]
enum PalHit {
    Swatch(u32),
    Recent(Option<u32>),
    Sv,
    Hue,
    Hex,
    Pipette,
}

thread_local! {
    /// Couleurs personnalisées récentes (les plus récentes d'abord), gardées dans les réglages.
    static RECENT: RefCell<Option<Vec<u32>>> = const { RefCell::new(None) };
}

fn recent() -> Vec<u32> {
    RECENT.with(|r| r.borrow_mut().get_or_insert_with(|| crate::config::get().recent_colors.clone()).clone())
}

/// Ajoute une couleur hors pastilles aux récentes (6 au plus) et l'enregistre.
fn push_recent(c: u32) {
    if SWATCHES.contains(&c) {
        return;
    }
    let mut v = recent();
    v.retain(|x| *x != c);
    v.insert(0, c);
    v.truncate(6);
    RECENT.with(|r| *r.borrow_mut() = Some(v.clone()));
    crate::config::update(|cfg| cfg.recent_colors = v);
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = (h.rem_euclid(360.0)) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let f = |t: f32| ((t + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (f(r), f(g), f(b))
}

fn colorref_to_hsv(c: u32) -> (f32, f32, f32) {
    let (r, g, b) = ((c & 0xFF) as f32 / 255.0, ((c >> 8) & 0xFF) as f32 / 255.0, ((c >> 16) & 0xFF) as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

fn hex_of(c: u32) -> String {
    format!("{:02X}{:02X}{:02X}", c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF)
}

fn parse_hex(t: &str) -> Option<u32> {
    let t = t.trim().trim_start_matches('#');
    let full: String = match t.len() {
        3 => t.chars().flat_map(|c| [c, c]).collect(),
        6 => t.to_string(),
        _ => return None,
    };
    let v = u32::from_str_radix(&full, 16).ok()?;
    Some(rgb((v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF))
}

/// Disposition de la palette : sous le bouton couleur de la barre.
fn palette_layout(st: &State) -> Option<(RECT, Vec<(PalHit, RECT)>)> {
    if !st.palette_open {
        return None;
    }
    let l = toolbar_layout(st)?;
    let (_, btn) = l.buttons.iter().find(|(b, _)| *b == Btn::Color)?;
    let s = |v: f32| (v * st.scale).round() as i32;
    let (sw, gap, pad) = (s(26.0), s(6.0), s(10.0));
    let cols = 6;
    let inner = cols * sw + (cols - 1) * gap;
    let w = pad * 2 + inner;
    let (sv_h, hue_h, row_h, label_h) = (s(120.0), s(14.0), s(30.0), s(18.0));
    let h = pad + 2 * sw + gap + s(10.0) + label_h + sw + s(12.0) + sv_h + s(10.0) + hue_h + s(12.0) + row_h + pad;
    let x = (btn.left - w / 2 + (btn.right - btn.left) / 2).clamp(0, (st.w - w).max(0));
    let below = l.bar.bottom + s(6.0);
    let y = if below + h <= st.h { below } else { (l.bar.top - s(6.0) - h).max(0) };
    let rc = |l: i32, t: i32, w: i32, h: i32| RECT { left: l, top: t, right: l + w, bottom: t + h };
    let mut items = Vec::new();
    let x0 = x + pad;
    let mut yy = y + pad;
    for (i, c) in SWATCHES.iter().enumerate() {
        let (cx, cy) = ((i as i32) % cols, (i as i32) / cols);
        items.push((PalHit::Swatch(*c), rc(x0 + cx * (sw + gap), yy + cy * (sw + gap), sw, sw)));
    }
    yy += 2 * sw + gap + s(10.0) + label_h;
    let rec = recent();
    for i in 0..cols as usize {
        items.push((PalHit::Recent(rec.get(i).copied()), rc(x0 + i as i32 * (sw + gap), yy, sw, sw)));
    }
    yy += sw + s(12.0);
    items.push((PalHit::Sv, rc(x0, yy, inner, sv_h)));
    yy += sv_h + s(10.0);
    items.push((PalHit::Hue, rc(x0, yy, inner, hue_h)));
    yy += hue_h + s(12.0);
    // Aperçu + champ hexadécimal + pipette.
    items.push((PalHit::Hex, rc(x0 + row_h + gap, yy, inner - 2 * (row_h + gap), row_h)));
    items.push((PalHit::Pipette, rc(x0 + inner - row_h, yy, row_h, row_h)));
    Some((rc(x, y, w, h), items))
}

unsafe fn fill(b: HDC, r: &RECT, c: u32) {
    let br = CreateSolidBrush(c);
    FillRect(b, r, br);
    DeleteObject(br);
}

unsafe fn frame(b: HDC, r: &RECT, c: u32) {
    let br = CreateSolidBrush(c);
    FrameRect(b, r, br);
    DeleteObject(br);
}

unsafe fn grow(r: &RECT, d: i32) -> RECT {
    RECT { left: r.left - d, top: r.top - d, right: r.right + d, bottom: r.bottom + d }
}

/// Anneau blanc cerclé de noir (repère lisible sur toutes les couleurs).
unsafe fn ring(b: HDC, cx: i32, cy: i32, rad: i32) {
    let old_brush = SelectObject(b, GetStockObject(NULL_BRUSH));
    for (w, c, r) in [(3, 0x00000000u32, rad), (1, 0x00FFFFFF, rad)] {
        let pen = CreatePen(PS_SOLID, w, c);
        let op = SelectObject(b, pen);
        Ellipse(b, cx - r, cy - r, cx + r + 1, cy + r + 1);
        SelectObject(b, op);
        DeleteObject(pen);
    }
    SelectObject(b, old_brush);
}

unsafe fn pal_text(b: HDC, st: &State, r: RECT, t: &str, c: u32, size: f32, flags: u32) {
    let font = make_font((size * st.scale) as i32 + 1, FW_NORMAL as i32, "Segoe UI");
    let of = SelectObject(b, font);
    SetBkMode(b, TRANSPARENT as _);
    SetTextColor(b, c);
    let mut w = wide(t);
    let mut rr = r;
    DrawTextW(b, w.as_mut_ptr(), -1, &mut rr, flags | DT_VCENTER | DT_SINGLELINE);
    SelectObject(b, of);
    DeleteObject(font);
}

unsafe fn draw_palette(st: &State, b: HDC) {
    let Some((area, items)) = palette_layout(st) else { return };
    fill(b, &area, PAL_BG);
    frame(b, &area, PAL_STROKE);
    let (h, sat, val) = st.hsv;
    for (hit, r) in items {
        match hit {
            PalHit::Swatch(c) | PalHit::Recent(Some(c)) => {
                fill(b, &r, c);
                frame(b, &r, if c == st.color { ACCENT } else { PAL_STROKE });
                if c == st.color {
                    frame(b, &grow(&r, 2), ACCENT);
                }
                if let PalHit::Recent(_) = hit {
                    if r.left - area.left < (20.0 * st.scale) as i32 {
                        let lr = RECT { left: r.left, top: r.top - (20.0 * st.scale) as i32, right: area.right - 10, bottom: r.top - (2.0 * st.scale) as i32 };
                        pal_text(b, st, lr, &crate::i18n::tr("Récentes"), PAL_MUTED, 11.0, DT_LEFT);
                    }
                }
            }
            PalHit::Recent(None) => {
                frame(b, &r, PAL_STROKE);
                if r.left - area.left < (20.0 * st.scale) as i32 {
                    let lr = RECT { left: r.left, top: r.top - (20.0 * st.scale) as i32, right: area.right - 10, bottom: r.top - (2.0 * st.scale) as i32 };
                    pal_text(b, st, lr, &crate::i18n::tr("Récentes"), PAL_MUTED, 11.0, DT_LEFT);
                }
            }
            PalHit::Sv => {
                let (w, hh) = (r.right - r.left, r.bottom - r.top);
                let mut px = vec![255u8; (w * hh * 4) as usize];
                for y in 0..hh {
                    let v = 1.0 - y as f32 / (hh - 1).max(1) as f32;
                    for x in 0..w {
                        let s = x as f32 / (w - 1).max(1) as f32;
                        let (rr, gg, bb) = hsv_to_rgb(h, s, v);
                        let i = ((y * w + x) * 4) as usize;
                        px[i] = bb;
                        px[i + 1] = gg;
                        px[i + 2] = rr;
                    }
                }
                let surf = Surface::new(w, hh, Some(&px));
                BitBlt(b, r.left, r.top, w, hh, surf.dc, 0, 0, SRCCOPY);
                frame(b, &r, PAL_STROKE);
                let cx = r.left + (sat * (w - 1) as f32) as i32;
                let cy = r.top + ((1.0 - val) * (hh - 1) as f32) as i32;
                ring(b, cx, cy, (6.0 * st.scale) as i32);
            }
            PalHit::Hue => {
                let (w, hh) = (r.right - r.left, r.bottom - r.top);
                let mut px = vec![255u8; (w * hh * 4) as usize];
                for x in 0..w {
                    let (rr, gg, bb) = hsv_to_rgb(x as f32 / (w - 1).max(1) as f32 * 360.0, 1.0, 1.0);
                    for y in 0..hh {
                        let i = ((y * w + x) * 4) as usize;
                        px[i] = bb;
                        px[i + 1] = gg;
                        px[i + 2] = rr;
                    }
                }
                let surf = Surface::new(w, hh, Some(&px));
                BitBlt(b, r.left, r.top, w, hh, surf.dc, 0, 0, SRCCOPY);
                let mx = r.left + (h / 360.0 * (w - 1) as f32) as i32;
                let m = RECT { left: mx - 3, top: r.top - 3, right: mx + 4, bottom: r.bottom + 3 };
                frame(b, &m, 0x00000000);
                frame(b, &grow(&m, -1), 0x00FFFFFF);
            }
            PalHit::Hex => {
                // Aperçu de la couleur à gauche du champ.
                let side = r.bottom - r.top;
                let gap = r.left - (area.left + (10.0 * st.scale).round() as i32) - side;
                let pv = RECT { left: r.left - gap - side, top: r.top, right: r.left - gap, bottom: r.bottom };
                fill(b, &pv, st.color);
                frame(b, &pv, PAL_STROKE);
                fill(b, &r, PAL_FIELD);
                let editing = st.hex_edit.is_some();
                frame(b, &r, if editing { ACCENT } else { PAL_STROKE });
                let t = match &st.hex_edit {
                    Some(e) => format!("#{e}|"),
                    None => format!("#{}", hex_of(st.color)),
                };
                let tr = RECT { left: r.left + (10.0 * st.scale) as i32, ..r };
                pal_text(b, st, tr, &t, PAL_TEXT, 13.0, DT_LEFT);
            }
            PalHit::Pipette => {
                fill(b, &r, PAL_FIELD);
                frame(b, &r, PAL_STROKE);
                // Pictogramme pipette (police d'icônes de Windows).
                let font = make_font((16.0 * st.scale) as i32, FW_NORMAL as i32, "Segoe MDL2 Assets");
                let of = SelectObject(b, font);
                SetBkMode(b, TRANSPARENT as _);
                SetTextColor(b, PAL_TEXT);
                let mut w = wide("\u{EF3C}");
                let mut rr = r;
                DrawTextW(b, w.as_mut_ptr(), -1, &mut rr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(b, of);
                DeleteObject(font);
            }
        }
    }
}

/// Zone à repeindre quand la palette change (palette + barre, pour la pastille du bouton).
unsafe fn redraw_palette(hwnd: HWND) {
    let r = with(|st| {
        let a = palette_layout(st).map(|(a, _)| a).unwrap_or(RECT { left: 0, top: 0, right: 0, bottom: 0 });
        let bar = toolbar_layout(st).map(|l| l.bar).unwrap_or(a);
        union(grow(&a, 4), grow(&bar, 4))
    });
    match r {
        Some(r) => {
            InvalidateRect(hwnd, &r, 0);
        }
        None => redraw(hwnd),
    }
}

/// Ouvre ou ferme la palette ; à la fermeture, une couleur personnalisée rejoint les récentes.
fn set_palette(st: &mut State, open: bool) {
    if open && !st.palette_open {
        st.hsv = colorref_to_hsv(st.color);
    }
    if !open && st.palette_open && st.custom_used {
        push_recent(st.color);
    }
    if !open {
        st.hex_edit = None;
        st.pal_drag = 0;
        st.custom_used = false;
    }
    st.palette_open = open;
}

/// Glisser dans le carré teinte/saturation ou la barre de teinte.
unsafe fn palette_drag(hwnd: HWND, p: (i32, i32)) {
    with(|st| {
        let Some((_, items)) = palette_layout(st) else { return };
        let want = match st.pal_drag {
            1 => PalHit::Sv,
            2 => PalHit::Hue,
            _ => return,
        };
        let Some((_, r)) = items.into_iter().find(|(h, _)| *h == want) else { return };
        let fx = ((p.0 - r.left) as f32 / (r.right - r.left - 1).max(1) as f32).clamp(0.0, 1.0);
        let fy = ((p.1 - r.top) as f32 / (r.bottom - r.top - 1).max(1) as f32).clamp(0.0, 1.0);
        if want == PalHit::Sv {
            st.hsv.1 = fx;
            st.hsv.2 = 1.0 - fy;
        } else {
            st.hsv.0 = fx * 360.0;
            if st.hsv.1 < 0.05 && st.hsv.2 < 0.05 {
                // Noir : choisir une teinte doit montrer une couleur.
                st.hsv = (st.hsv.0, 1.0, 1.0);
            }
        }
        let (r, g, b) = hsv_to_rgb(st.hsv.0, st.hsv.1, st.hsv.2);
        st.color = rgb(r as u32, g as u32, b as u32);
        st.custom_used = true;
        st.hex_edit = None;
    });
    redraw_palette(hwnd);
}

/// Clic dans la palette : renvoie true s'il a été traité.
unsafe fn palette_click(hwnd: HWND, p: (i32, i32)) -> bool {
    let Some((area, items)) = with(|st| palette_layout(st)).flatten() else { return false };
    if !inside(&area, p) {
        // Clic ailleurs : on referme la palette sans dessiner.
        with(|st| set_palette(st, false));
        redraw(hwnd);
        return true;
    }
    let mut close = false;
    for (hit, r) in items {
        if !inside(&r, p) {
            continue;
        }
        match hit {
            PalHit::Swatch(c) | PalHit::Recent(Some(c)) => {
                with(|st| {
                    st.color = c;
                    st.custom_used = false;
                });
                close = true;
            }
            PalHit::Recent(None) => {}
            PalHit::Sv | PalHit::Hue => {
                with(|st| st.pal_drag = if hit == PalHit::Sv { 1 } else { 2 });
                SetCapture(hwnd);
                palette_drag(hwnd, p);
                return true;
            }
            PalHit::Hex => {
                with(|st| st.hex_edit = Some(String::new()));
            }
            PalHit::Pipette => {
                with(|st| {
                    set_palette(st, false);
                    st.eyedrop = true;
                });
                redraw(hwnd);
                return true;
            }
        }
        break;
    }
    if close {
        with(|st| set_palette(st, false));
        redraw(hwnd);
    } else {
        redraw_palette(hwnd);
    }
    true
}

/// Saisie dans le champ hexadécimal : renvoie true si la touche a été prise.
unsafe fn palette_key(hwnd: HWND, key: u16) -> bool {
    if !with(|st| st.hex_edit.is_some()).unwrap_or(false) {
        return false;
    }
    let ch = match key {
        0x30..=0x39 => Some((b'0' + (key - 0x30) as u8) as char),
        0x41..=0x46 => Some((b'A' + (key - 0x41) as u8) as char),
        k if (VK_NUMPAD0..=VK_NUMPAD9).contains(&k) => Some((b'0' + (k - VK_NUMPAD0) as u8) as char),
        _ => None,
    };
    with(|st| {
        let Some(e) = st.hex_edit.as_mut() else { return };
        if let Some(c) = ch {
            if e.len() < 6 {
                e.push(c);
            }
        } else if key == VK_BACK {
            e.pop();
        } else if key == VK_RETURN {
            if let Some(c) = parse_hex(e) {
                st.color = c;
                st.hsv = colorref_to_hsv(c);
                st.custom_used = true;
            }
            st.hex_edit = None;
        } else if key == VK_ESCAPE {
            st.hex_edit = None;
        }
        // Six chiffres saisis : appliqués tout de suite.
        if let Some(e) = &st.hex_edit {
            if e.len() == 6 {
                if let Some(c) = parse_hex(e) {
                    st.color = c;
                    st.hsv = colorref_to_hsv(c);
                    st.custom_used = true;
                }
            }
        }
    });
    redraw_palette(hwnd);
    true
}

/// Assombrit des pixels BGRA (×0,4) de `src` dans `out` (même taille) : aucune mémoire en plus.
fn darken_into(out: &mut [u8], src: &[u8]) {
    for (o, p) in out.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        o[0] = p[0] / 5 * 2;
        o[1] = p[1] / 5 * 2;
        o[2] = p[2] / 5 * 2;
        o[3] = 255;
    }
}

/// L'écran capturé, lu directement dans le bitmap `bright` : il n'existe qu'une fois en mémoire.
struct Src {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bits: *const u8,
}

impl Src {
    fn px(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize) }
    }

    fn crop(&self, x: i32, y: i32, w: i32, h: i32) -> Image {
        crate::capture::crop_px(self.px(), (self.x, self.y, self.w, self.h), x, y, w, h)
    }
}

fn union(a: RECT, b: RECT) -> RECT {
    if a.right <= a.left || a.bottom <= a.top {
        return b;
    }
    if b.right <= b.left || b.bottom <= b.top {
        return a;
    }
    RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }
}

/// DC mémoire + DIB section, libérés au drop.
struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
}

impl Surface {
    unsafe fn new(w: i32, h: i32, src: Option<&[u8]>) -> Surface {
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let bi = bitmap_info(w, -h);
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        ReleaseDC(null_mut(), screen);
        if let (Some(src), false) = (src, bits.is_null()) {
            std::ptr::copy_nonoverlapping(src.as_ptr(), bits as *mut u8, src.len());
        }
        let old = SelectObject(dc, bmp);
        Surface { dc, bmp, old, bits: bits as *mut u8 }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

/// Texte en cours de saisie, dessiné directement sur la capture (pas de champ Windows).
struct TextEdit {
    at: (i32, i32),
    height: i32,
    buf: Vec<u16>,
}

struct Edit {
    sel: RECT,
    base: Image,   // pixels de la zone, sans annotation (vide : tout l'écran, lu dans `Src`)
    comp: Surface, // zone + annotations
    shapes: Vec<Shape>,
    drawing: Option<Shape>,
    text: Option<TextEdit>,
    dim: Option<Surface>, // version assombrie de comp (mode barre dès l'appui)
}

enum Mode {
    Select { anchor: Option<(i32, i32)> },
    Edit(Box<Edit>),
}

struct State {
    full: Src,
    w: i32,
    h: i32,
    bright: Surface,
    dim: Option<Surface>, // passé à l'édition en mode barre dès l'appui (même image)
    back: Surface,
    mode: Mode,
    cur: (i32, i32),
    tool: Tool,
    color: u32,        // couleur de dessin (COLORREF)
    palette_open: bool, // palette ouverte sous la barre
    hsv: (f32, f32, f32), // couleur en teinte / saturation / valeur, pour le sélecteur
    hex_edit: Option<String>, // saisie en cours dans le champ hexadécimal
    pal_drag: u8,         // 1 : carré saturation/valeur, 2 : barre de teinte
    custom_used: bool,    // couleur choisie hors pastilles pendant que la palette est ouverte
    eyedrop: bool,        // pipette : le prochain clic prend la couleur sous le curseur
    size: i32,
    scale: f32,
    hover: Option<Btn>,
    done: bool,
    result: Option<Image>,
    annotate: bool,
    rect_only: bool,
    out_rect: Option<RECT>,
    picked: Option<u32>,
    studio: bool,               // barre d'outils dès l'appui, dessin sur tout l'écran
    picking: bool,              // outil « Sélection » actif
    pick: Pick,                 // à quoi sert la zone tracée
    note: Option<Note>,         // traduction de la zone : en cours, faite ou impossible
    scroll: Option<RECT>,       // zone à faire défiler, en coordonnées écran
    copy: Option<String>,       // traduction à copier
    text_out: bool,             // le résultat est à lire en texte
    anchor: Option<(i32, i32)>, // début de la zone en mode studio
    bar_at: (i32, i32, i32),    // origine x, y et largeur du moniteur de la barre
    dirty: RECT,                // zone touchée par le dernier dessin des éléments mobiles
    view: Option<View>,         // visionneuse : image ouverte depuis l'historique
}

/// État de la traduction, affiché au-dessus de la zone.
enum Note {
    Busy(usize), // numéro de la demande : une réponse arrivée trop tard est ignorée
    Done { label: String, text: String },
    Failed(String),
}

/// wParam = numéro de la demande, lParam = Box<Result<Translated, String>>.
const WM_TRANSLATED: u32 = WM_APP + 1;
static REQUEST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Visionneuse : l'image d'origine et sa place (réduite si besoin) sur l'écran.
struct View {
    orig: Image,
    at: (i32, i32),
    k: f32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

fn norm(a: (i32, i32), b: (i32, i32)) -> RECT {
    RECT { left: a.0.min(b.0), top: a.1.min(b.1), right: a.0.max(b.0) + 1, bottom: a.1.max(b.1) + 1 }
}

fn inside(r: &RECT, p: (i32, i32)) -> bool {
    p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom
}

/// Affiche le sélecteur ; renvoie la zone choisie, annotations comprises.
pub fn select_region(img: Image, annotate: bool) -> Option<Image> {
    select(img, annotate, false, None, Pick::Image).0
}

/// Sélection d'une zone dont on veut le texte : l'image renvoyée est à lire, pas à enregistrer.
pub fn select_text(img: Image) -> Option<Image> {
    select(img, false, false, None, Pick::Text).0
}

/// La dernière sélection demandait-elle le texte de la zone (bouton Texte, touche O) ?
pub fn take_text_request() -> bool {
    TEXT_WANTED.with(|t| t.replace(false))
}

/// Zone à faire défiler choisie pendant la dernière sélection (coordonnées écran).
pub fn take_scroll_rect() -> Option<RECT> {
    SCROLL.with(|s| s.take())
}

/// Traduction que la dernière sélection demande de copier.
pub fn take_translation() -> Option<String> {
    COPY.with(|c| c.take())
}

/// Visionneuse et retouche : affiche `orig` sur le moniteur `mon` (coordonnées écran)
/// avec les outils de dessin ; renvoie l'image modifiée (pleine résolution) si on valide.
/// Retouche d'une image affichée dans `mon` (zone de la fenêtre de l'app, en pixels écran),
/// sur le fond `bg` (B, G, R) : on reste visuellement dans l'app.
pub fn view_and_edit(orig: Image, mon: RECT, bg: [u8; 3], scale: f32) -> Option<Image> {
    let (mw, mh) = (mon.right - mon.left, mon.bottom - mon.top);
    let margin = (24.0 * scale) as i32;
    let bar = (64.0 * scale) as i32; // place pour la barre d'outils sous l'image
    let k = ((mw - 2 * margin) as f32 / orig.w as f32).min((mh - 2 * margin - bar) as f32 / orig.h as f32).min(1.0);
    let (dw, dh) = (((orig.w as f32 * k) as i32).max(1), ((orig.h as f32 * k) as i32).max(1));
    let at = ((mw - dw) / 2, margin + (mh - 2 * margin - bar - dh) / 2);
    // Fond de l'app + image (réduite avec lissage si elle ne tient pas).
    let mut px = vec![0u8; (mw * mh * 4) as usize];
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&[bg[0], bg[1], bg[2], 255]);
    }
    unsafe {
        let canvas = Surface::new(mw, mh, Some(&px));
        let src = Surface::new(orig.w, orig.h, Some(&orig.px));
        SetStretchBltMode(canvas.dc, HALFTONE);
        StretchBlt(canvas.dc, at.0, at.1, dw, dh, src.dc, 0, 0, orig.w, orig.h, SRCCOPY);
        GdiFlush();
        let n = px.len();
        px.copy_from_slice(std::slice::from_raw_parts(canvas.bits, n));
    }
    let img = Image { x: mon.left, y: mon.top, w: mw, h: mh, px };
    select(img, true, false, Some(View { orig, at, k }), Pick::Image).0
}

/// Sélection seule (pour le GIF) : renvoie le rectangle en coordonnées écran.
pub fn select_rect(img: Image) -> Option<RECT> {
    let (ox, oy) = (img.x, img.y);
    select(img, false, true, None, Pick::Image).1.map(|r| RECT { left: r.left + ox, top: r.top + oy, right: r.right + ox, bottom: r.bottom + oy })
}

/// Couleur copiée avec la touche C pendant la sélection (0x00RRGGBB), le cas échéant.
pub fn take_picked_color() -> Option<u32> {
    PICKED.with(|p| p.take())
}

thread_local! {
    static PICKED: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    static TEXT_WANTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SCROLL: std::cell::Cell<Option<RECT>> = const { std::cell::Cell::new(None) };
    static COPY: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
}

fn select(img: Image, annotate: bool, rect_only: bool, view: Option<View>, pick: Pick) -> (Option<Image>, Option<RECT>) {
    unsafe {
        let hinst = GetModuleHandleW(null());
        let class = wide("ScreenAppOverlay");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_CROSS),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc); // échoue sans conséquence si déjà enregistrée

        // L'image passe dans les bitmaps affichés, puis sa copie est libérée : pendant la sélection,
        // l'écran n'est en mémoire que 3 fois (clair, assombri, tampon de dessin).
        let (ix, iy, iw, ih) = (img.x, img.y, img.w, img.h);
        let bright = Surface::new(iw, ih, Some(&img.px));
        let dim = Surface::new(iw, ih, Some(&img.px));
        drop(img);
        let back = Surface::new(iw, ih, None);
        if bright.bits.is_null() || dim.bits.is_null() || back.bits.is_null() {
            crate::log::line("Sélection : mémoire insuffisante pour afficher l'écran");
            return (None, None);
        }
        // Visionneuse : pas d'assombrissement, le fond reste celui de l'app.
        if view.is_none() {
            let len = (iw * ih * 4) as usize;
            let d = std::slice::from_raw_parts_mut(dim.bits, len);
            darken_into(d, std::slice::from_raw_parts(bright.bits, len));
        }
        let full = Src { x: ix, y: iy, w: iw, h: ih, bits: bright.bits };
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let state = State {
            full,
            w: iw,
            h: ih,
            bright,
            dim: Some(dim),
            back,
            mode: Mode::Select { anchor: None },
            cur: (pt.x - ix, pt.y - iy),
            tool: Tool::Rect,
            color: SWATCHES[0],
            palette_open: false,
            hsv: (0.0, 0.0, 0.0),
            hex_edit: None,
            pal_drag: 0,
            custom_used: false,
            eyedrop: false,
            size: 3,
            scale: 1.0,
            hover: None,
            done: false,
            result: None,
            annotate,
            rect_only,
            out_rect: None,
            picked: None,
            studio: !rect_only && view.is_none() && crate::config::get().capture_toolbar,
            picking: true,
            pick,
            note: None,
            scroll: None,
            copy: None,
            text_out: false,
            anchor: None,
            bar_at: monitor_at(pt, (ix, iy, iw)),
            dirty: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            view,
        };
        STATE.with(|s| *s.borrow_mut() = Some(state));

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("ScreenApp").as_ptr(),
            WS_POPUP,
            ix, iy, iw, ih,
            null_mut(), null_mut(), hinst, null(),
        );
        if !hwnd.is_null() {
            let dpi = GetDpiForWindow(hwnd);
            with(|st| st.scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 });
            // Visionneuse : directement en retouche sur l'image.
            let shown = with(|st| st.view.as_ref().map(|v| (v.at, ((v.orig.w as f32 * v.k) as i32).max(1), ((v.orig.h as f32 * v.k) as i32).max(1)))).flatten();
            if let Some((at, dw, dh)) = shown {
                begin_edit(RECT { left: at.0, top: at.1, right: at.0 + dw, bottom: at.1 + dh });
            }
            if with(|st| st.studio).unwrap_or(false) {
                begin_edit(RECT { left: 0, top: 0, right: iw, bottom: ih });
                with(|st| {
                    if let Mode::Edit(e) = &mut st.mode {
                        // Sans dessin, l'écran assombri de l'édition est celui de la sélection : on le reprend.
                        e.dim = st.dim.take();
                        if e.dim.is_none() {
                            refresh_dim(e);
                        }
                    }
                });
            }
            // Masquée par DWM le temps du premier dessin : jamais de carré blanc à l'ouverture.
            let on: i32 = 1;
            windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(hwnd, 13 /* DWMWA_CLOAK */, &on as *const i32 as _, 4);
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
            let off: i32 = 0;
            windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(hwnd, 13, &off as *const i32 as _, 4);
            force_foreground(hwnd);
            // Filet de sécurité : Échap ferme toujours, même si un autre programme a gardé la souris ou le clavier.
            let esc_timer = SetTimer(null_mut(), 0, 120, None);
            let mut msg: MSG = std::mem::zeroed();
            while !with(|st| st.done).unwrap_or(true) {
                if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                    PostQuitMessage(msg.wParam as i32); // rendu à la boucle principale
                    break;
                }
                if msg.message == WM_TIMER && msg.hwnd.is_null() && msg.wParam == esc_timer {
                    if GetForegroundWindow() != hwnd && GetAsyncKeyState(VK_ESCAPE as i32) as u16 & 0x8000 != 0 {
                        finish(None);
                    }
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            KillTimer(null_mut(), esc_timer);
            end_text(hwnd, false);
            DestroyWindow(hwnd);
        }
        let st = STATE.with(|s| s.borrow_mut().take());
        match st {
            Some(st) => {
                PICKED.with(|p| p.set(st.picked));
                SCROLL.with(|s| s.set(st.scroll));
                COPY.with(|c| c.set(st.copy));
                TEXT_WANTED.with(|t| t.set(st.text_out && st.result.is_some()));
                (st.result, st.out_rect)
            }
            None => (None, None),
        }
    }
}

/// Moniteur sous le curseur, en coordonnées de l'overlay : (x, y, largeur).
unsafe fn monitor_at(pt: POINT, img: (i32, i32, i32)) -> (i32, i32, i32) {
    let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(mon, &mut mi) != 0 {
        let r = mi.rcMonitor;
        (r.left - img.0, r.top - img.1, r.right - r.left)
    } else {
        (0, 0, img.2)
    }
}

/// Image assombrie (fond hors sélection) à partir des pixels composés.
/// Met à jour la version assombrie de l'image composée, dans son propre bitmap (créé une fois).
unsafe fn refresh_dim(e: &mut Edit) {
    let len = (e.base.w * e.base.h * 4) as usize;
    if e.dim.is_none() {
        e.dim = Some(Surface::new(e.base.w, e.base.h, None));
    }
    if let Some(d) = &e.dim {
        if !d.bits.is_null() && !e.comp.bits.is_null() {
            darken_into(std::slice::from_raw_parts_mut(d.bits, len), std::slice::from_raw_parts(e.comp.bits, len));
        }
    }
}

/// Découpe la zone `r` dans l'image composée (annotations comprises), sans la recopier en entier.
unsafe fn crop_comp(e: &Edit, r: RECT) -> Image {
    let len = (e.base.w * e.base.h * 4) as usize;
    let all = std::slice::from_raw_parts(e.comp.bits, len);
    crate::capture::crop_px(all, (e.base.x, e.base.y, e.base.w, e.base.h), r.left - e.sel.left, r.top - e.sel.top, r.right - r.left, r.bottom - r.top)
}

/// Passe au premier plan même si un jeu plein écran a le focus
/// (Windows bloque normalement SetForegroundWindow dans ce cas).
unsafe fn force_foreground(hwnd: HWND) {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    let fg = GetForegroundWindow();
    let fg_thread = if fg.is_null() { 0 } else { GetWindowThreadProcessId(fg, null_mut()) };
    let me = GetCurrentThreadId();
    let attached = fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, 1) != 0;
    SetForegroundWindow(hwnd);
    BringWindowToTop(hwnd);
    SetFocus(hwnd);
    if attached {
        AttachThreadInput(me, fg_thread, 0);
    }
}

unsafe fn redraw(hwnd: HWND) {
    with(|st| st.dirty = RECT { left: 0, top: 0, right: st.w, bottom: st.h });
    InvalidateRect(hwnd, null(), 0);
}

/// Rectangle qui contient tout ce qui bouge avec la souris : sélection et sa taille,
/// loupe, rappel des touches, barre d'outils, trait en cours (tout l'écran dans ce cas).
fn moving_bounds(st: &State) -> RECT {
    let s = st.scale;
    let (x, y) = st.cur;
    let full = RECT { left: 0, top: 0, right: st.w, bottom: st.h };
    if matches!(&st.mode, Mode::Edit(e) if e.drawing.is_some()) {
        return full;
    }
    // Loupe (dans n'importe quel coin autour du curseur) + rappel des touches.
    let reach = (24.0 * s + 15.0 * (8.0 * s).round() + 30.0 * s) as i32 + 4;
    let hint_w = (900.0 * s) as i32;
    let mut r = RECT { left: x - reach.max(hint_w), top: y - reach, right: x + reach.max(hint_w), bottom: y + reach };
    let sel = match &st.mode {
        Mode::Select { anchor: Some(a) } => Some(norm(*a, st.cur)),
        Mode::Edit(_) if st.studio && st.picking => st.anchor.map(|a| norm(a, st.cur)),
        _ => None,
    };
    if let Some(z) = sel {
        let pad = (34.0 * s) as i32;
        r = union(r, RECT { left: z.left - pad, top: z.top - pad, right: z.right + pad, bottom: z.bottom + pad });
    }
    if let Some((a, _)) = palette_layout(st) {
        r = union(r, a);
    }
    if let Some(l) = toolbar_layout(st) {
        let b = l.bar;
        r = union(r, RECT { left: b.left, top: b.top, right: b.right.max(b.left + (420.0 * s) as i32), bottom: b.bottom + (40.0 * s) as i32 });
    }
    RECT { left: r.left.max(0), top: r.top.max(0), right: r.right.min(st.w), bottom: r.bottom.min(st.h) }
}

/// Sortie de secours : ferme la sélection en cours sans rien capturer (raccourci pressé une 2e fois…).
pub fn cancel() -> bool {
    with(|st| {
        let was = !st.done;
        st.done = true;
        st.result = None;
        was
    })
    .unwrap_or(false)
}

fn finish(result: Option<Image>) {
    with(|st| {
        st.done = true;
        st.result = result;
    });
}

/// Passe en mode édition sur la zone `sel`.
unsafe fn begin_edit(sel: RECT) {
    with(|st| {
        let full = &st.full;
        // Tout l'écran (mode barre dès l'appui) : pas de copie, les pixels d'origine restent dans `Src`.
        let whole = sel.left == 0 && sel.top == 0 && sel.right == full.w && sel.bottom == full.h;
        let base = if whole {
            Image { x: full.x, y: full.y, w: full.w, h: full.h, px: Vec::new() }
        } else {
            full.crop(sel.left, sel.top, sel.right - sel.left, sel.bottom - sel.top)
        };
        let comp = Surface::new(base.w, base.h, Some(if whole { full.px() } else { &base.px }));
        st.mode = Mode::Edit(Box::new(Edit { sel, base, comp, shapes: Vec::new(), drawing: None, text: None, dim: None }));
    });
}

unsafe fn rerender(e: &mut Edit, full: &Src) {
    let base: &[u8] = if e.base.px.is_empty() { full.px() } else { &e.base.px };
    annotate::render(e.comp.dc, e.comp.bits, base, e.base.w, e.base.h, (e.sel.left, e.sel.top), &e.shapes);
    if e.dim.is_some() {
        refresh_dim(e);
    }
}

unsafe fn validate(hwnd: HWND) {
    end_text(hwnd, true);
    // Entrée avant d'avoir tracé la zone : tout l'écran (un seul moniteur pour le défilement).
    let whole = with(|st| {
        if st.pick == Pick::Image || !((st.studio && st.picking) || matches!(st.mode, Mode::Select { .. })) {
            return None;
        }
        Some(if st.pick == Pick::Scroll { monitor_rect(st) } else { RECT { left: 0, top: 0, right: st.w, bottom: st.h } })
    })
    .flatten();
    if let Some(r) = whole {
        use_zone(hwnd, r);
        return;
    }
    // Visionneuse : on redessine les annotations sur l'image d'origine, en pleine résolution.
    let viewed = with(|st| {
        let v = st.view.as_ref()?;
        let Mode::Edit(e) = &st.mode else { return None };
        if e.shapes.is_empty() {
            return Some(None); // rien de modifié
        }
        let shapes: Vec<Shape> = e.shapes.iter().map(|s| s.mapped(v.at, v.k)).collect();
        let out = Surface::new(v.orig.w, v.orig.h, None);
        annotate::render(out.dc, out.bits, &v.orig.px, v.orig.w, v.orig.h, (0, 0), &shapes);
        GdiFlush();
        let px = std::slice::from_raw_parts(out.bits, v.orig.px.len()).to_vec();
        Some(Some(Image { x: 0, y: 0, w: v.orig.w, h: v.orig.h, px }))
    })
    .flatten();
    if let Some(r) = viewed {
        finish(r);
        return;
    }
    let img = with(|st| match &mut st.mode {
        Mode::Edit(e) => {
            rerender(e, &st.full);
            let len = (e.base.w * e.base.h * 4) as usize;
            let px = std::slice::from_raw_parts(e.comp.bits, len).to_vec();
            Some(Image { x: e.base.x, y: e.base.y, w: e.base.w, h: e.base.h, px })
        }
        _ => None,
    })
    .flatten();
    if img.is_some() {
        finish(img);
    }
}

/// Zone tracée pour autre chose qu'une image : lue, traduite ou à faire défiler.
/// Renvoie false si la zone est à capturer normalement.
unsafe fn use_zone(hwnd: HWND, r: RECT) -> bool {
    let pick = with(|st| st.pick).unwrap_or(Pick::Image);
    match pick {
        Pick::Image => return false,
        Pick::Text => {
            // Pixels d'origine, sans les dessins.
            with(|st| {
                st.result = Some(st.full.crop(r.left, r.top, r.right - r.left, r.bottom - r.top));
                st.text_out = true;
                st.done = true;
            });
        }
        Pick::Scroll => {
            with(|st| {
                let (x, y) = (st.full.x, st.full.y);
                st.scroll = Some(RECT { left: r.left + x, top: r.top + y, right: r.right + x, bottom: r.bottom + y });
                st.done = true;
            });
        }
        Pick::Translate => translate_zone(hwnd, r),
    }
    true
}

/// Moniteur sous le curseur, en coordonnées de l'image.
fn monitor_rect(st: &State) -> RECT {
    let (x, y) = (st.full.x, st.full.y);
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    unsafe { GetMonitorInfoW(MonitorFromPoint(POINT { x: st.cur.0 + x, y: st.cur.1 + y }, MONITOR_DEFAULTTOPRIMARY), &mut mi) };
    let r = mi.rcMonitor;
    RECT { left: r.left - x, top: r.top - y, right: r.right - x, bottom: r.bottom - y }
}

/// Garde la zone affichée et lance sa traduction ; le texte traduit la remplacera sur place.
unsafe fn translate_zone(hwnd: HWND, r: RECT) {
    with(|st| {
        // On quitte la barre du haut pour l'édition de la zone, avec ses propres boutons.
        if let Mode::Edit(e) = &mut st.mode {
            if !e.shapes.is_empty() {
                e.shapes.clear();
                rerender(e, &st.full);
            }
            if let Some(d) = e.dim.take() {
                st.dim = Some(d);
            }
        }
        st.studio = false;
        st.picking = false;
        st.anchor = None;
        st.pick = Pick::Translate;
    });
    begin_edit(r);
    let id = REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let img = with(|st| {
        st.note = Some(Note::Busy(id));
        st.full.crop(r.left, r.top, r.right - r.left, r.bottom - r.top)
    });
    redraw(hwnd);
    let Some(img) = img else { return };
    crate::log::line(&format!("Traduction d'une zone {}x{}", img.w, img.h));
    let to = translate::target();
    let h = hwnd as isize;
    std::thread::spawn(move || {
        let p = Box::into_raw(Box::new(translate::run(img, to)));
        if PostMessageW(h as HWND, WM_TRANSLATED, id, p as LPARAM) == 0 {
            drop(Box::from_raw(p));
        }
    });
}

/// Réponse de la traduction : l'image traduite prend la place de la zone, dessins conservés.
unsafe fn translated(hwnd: HWND, id: usize, r: Result<Translated, String>) {
    with(|st| {
        if !matches!(st.note, Some(Note::Busy(n)) if n == id) {
            return;
        }
        st.note = Some(match r {
            Ok(t) => {
                if let Mode::Edit(e) = &mut st.mode {
                    e.base.px = t.image.px;
                    rerender(e, &st.full);
                }
                Note::Done { label: format!("{} → {}", translate::lang_name(&t.from), translate::lang_name(&t.to)).trim_start().to_string(), text: t.text }
            }
            Err(e) => {
                crate::log::line(&format!("Traduction : {e}"));
                Note::Failed(e)
            }
        });
    });
    redraw(hwnd);
}

unsafe fn undo(hwnd: HWND) {
    with(|st| {
        if let Mode::Edit(e) = &mut st.mode {
            if e.shapes.pop().is_some() {
                rerender(e, &st.full);
            }
        }
    });
    redraw(hwnd);
}

fn current_color(st: &State) -> u32 {
    st.color
}

/// Commence un texte à l'endroit cliqué (outil Texte) : la saisie s'affiche directement sur
/// la capture, telle qu'elle sera enregistrée, avec un curseur et un cadre ambre.
unsafe fn start_text(hwnd: HWND, p: (i32, i32)) {
    let started = with(|st| {
        let height = annotate::text_height(st.size);
        match &mut st.mode {
            Mode::Edit(e) => {
                e.text = Some(TextEdit { at: (p.0, p.1 - height / 2), height, buf: Vec::new() });
                true
            }
            _ => false,
        }
    })
    .unwrap_or(false);
    if started {
        SetFocus(hwnd);
        text_changed(hwnd, None);
    }
}

/// Largeur du texte saisi et hauteur d'une ligne, avec la police de l'annotation.
unsafe fn text_extent(t: &TextEdit) -> (i32, i32) {
    let dc = CreateCompatibleDC(null_mut());
    let font = make_font(t.height, FW_SEMIBOLD as i32, "Segoe UI");
    let of = SelectObject(dc, font);
    let mut sz = SIZE { cx: 0, cy: 0 };
    if !t.buf.is_empty() {
        GetTextExtentPoint32W(dc, t.buf.as_ptr(), t.buf.len() as i32, &mut sz);
    }
    let mut tm: TEXTMETRICW = std::mem::zeroed();
    GetTextMetricsW(dc, &mut tm);
    SelectObject(dc, of);
    DeleteObject(font);
    DeleteDC(dc);
    (sz.cx, tm.tmHeight.max(t.height))
}

/// Cadre autour du texte en cours de saisie.
unsafe fn text_box(t: &TextEdit, scale: f32) -> RECT {
    let (w, h) = text_extent(t);
    let pad = (6.0 * scale) as i32;
    RECT { left: t.at.0 - pad, top: t.at.1 - pad, right: t.at.0 + w.max(t.height / 2) + pad + 3, bottom: t.at.1 + h + pad }
}

/// Repeint seulement le cadre du texte (avant et après la modification).
unsafe fn text_changed(hwnd: HWND, before: Option<RECT>) {
    let now = with(|st| match &st.mode {
        Mode::Edit(e) => e.text.as_ref().map(|t| text_box(t, st.scale)),
        _ => None,
    })
    .flatten();
    let r = match (before, now) {
        (Some(a), Some(b)) => union(a, b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => return,
    };
    InvalidateRect(hwnd, &grow(&r, 4), 0);
}

/// Texte en cours : aperçu exact de l'annotation, curseur et cadre ambre (aucune fenêtre Windows).
unsafe fn draw_text_input(b: HDC, t: &TextEdit, color: u32, scale: f32, clip: Option<RECT>) {
    let accent = CreateSolidBrush(ACCENT);
    FrameRect(b, &text_box(t, scale), accent);
    let saved = SaveDC(b);
    if let Some(c) = clip {
        IntersectClipRect(b, c.left, c.top, c.right, c.bottom);
    }
    if !t.buf.is_empty() {
        annotate::draw_gdi(b, &Shape::Text { at: t.at, text: t.buf.clone(), color, height: t.height });
    }
    RestoreDC(b, saved);
    let (w, h) = text_extent(t);
    let cx = t.at.0 + w + 1;
    let cw = ((2.0 * scale) as i32).max(2);
    FillRect(b, &RECT { left: cx, top: t.at.1 + h / 10, right: cx + cw, bottom: t.at.1 + h - h / 10 }, accent);
    DeleteObject(accent);
}

/// Touche pendant la saisie d'un texte. Renvoie vrai si elle a été prise.
unsafe fn text_key(hwnd: HWND, key: u16) -> bool {
    let typing = with(|st| matches!(&st.mode, Mode::Edit(e) if e.text.is_some())).unwrap_or(false);
    if !typing {
        return false;
    }
    let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
    match key {
        VK_RETURN => end_text(hwnd, true),
        VK_ESCAPE => end_text(hwnd, false),
        VK_BACK => edit_text(hwnd, |buf| {
            // Un caractère, ou une paire de substitution entière (émoji).
            let n = if buf.len() >= 2 && (0xDC00..0xE000).contains(&buf[buf.len() - 1]) { 2 } else { 1 };
            buf.truncate(buf.len().saturating_sub(n));
        }),
        _ if ctrl && key == b'V' as u16 => {
            if let Some(t) = crate::output::clipboard_text(hwnd) {
                let line: String = t.split(['\r', '\n']).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
                edit_text(hwnd, |buf| buf.extend(line.encode_utf16()));
            }
        }
        _ => {} // les caractères arrivent par WM_CHAR ; les raccourcis des outils sont ignorés
    }
    true
}

/// Modifie le texte en cours et repeint son cadre.
unsafe fn edit_text(hwnd: HWND, f: impl FnOnce(&mut Vec<u16>)) {
    let before = with(|st| {
        let scale = st.scale;
        match &mut st.mode {
            Mode::Edit(e) => e.text.as_mut().map(|t| {
                let r = text_box(t, scale);
                f(&mut t.buf);
                r
            }),
            _ => None,
        }
    })
    .flatten();
    if before.is_some() {
        text_changed(hwnd, before);
    }
}

/// Termine le texte ; si `keep`, il devient une annotation.
unsafe fn end_text(hwnd: HWND, keep: bool) {
    let t = with(|st| match &mut st.mode {
        Mode::Edit(e) => e.text.take(),
        _ => None,
    })
    .flatten();
    let Some(t) = t else { return };
    let r = with(|st| text_box(&t, st.scale));
    if keep && !t.buf.is_empty() {
        with(|st| {
            let color = current_color(st);
            if let Mode::Edit(e) = &mut st.mode {
                e.shapes.push(Shape::Text { at: t.at, text: t.buf, color, height: t.height });
                rerender(e, &st.full);
            }
        });
    }
    match r {
        Some(r) if !keep => {
            InvalidateRect(hwnd, &grow(&r, 4), 0);
        }
        _ => redraw(hwnd),
    }
}

unsafe fn press(hwnd: HWND, b: Btn) {
    if b != Btn::Color {
        end_text(hwnd, true); // le texte en cours devient une annotation avant de changer d'outil
    }
    match b {
        Btn::Select => {
            with(|st| {
                st.picking = true;
                st.pick = Pick::Image;
            });
        }
        Btn::Text | Btn::Translate | Btn::Scroll => {
            let pick = match b {
                Btn::Text => Pick::Text,
                Btn::Translate => Pick::Translate,
                _ => Pick::Scroll,
            };
            let zone = with(|st| {
                if st.view.is_some() && pick != Pick::Text {
                    return None; // visionneuse : ni traduction ni défilement
                }
                if let (Some(Note::Done { text, .. }), Pick::Text) = (&st.note, pick) {
                    st.copy = Some(text.clone());
                    st.done = true;
                    return None;
                }
                if matches!(st.note, Some(Note::Busy(_) | Note::Done { .. })) && pick == Pick::Translate {
                    return None; // déjà traduite, ou presque
                }
                st.pick = pick;
                match &st.mode {
                    // Zone déjà tracée : on s'en sert tout de suite.
                    Mode::Edit(e) if !st.studio => Some(e.sel),
                    // Barre dès l'appui : c'est la prochaine zone tracée qui compte.
                    _ => {
                        st.picking = true;
                        st.anchor = None;
                        None
                    }
                }
            })
            .flatten();
            if let Some(r) = zone {
                use_zone(hwnd, r);
                return;
            }
        }
        Btn::Tool(t) => {
            with(|st| {
                st.tool = t;
                st.picking = false;
                st.pick = Pick::Image;
                st.anchor = None;
            });
        }
        Btn::Color => {
            with(|st| {
                let open = !st.palette_open;
                set_palette(st, open);
            });
        }
        Btn::Undo => undo(hwnd),
        Btn::Cancel => finish(None),
        Btn::Ok => validate(hwnd),
    }
    redraw(hwnd);
}

fn toolbar_layout(st: &State) -> Option<toolbar::Layout> {
    match &st.mode {
        Mode::Edit(_) if st.studio => Some(toolbar::layout_top((st.bar_at.0, st.bar_at.1), st.bar_at.2, st.scale)),
        Mode::Edit(e) => Some(toolbar::layout(if st.view.is_some() { toolbar::Kind::Viewer } else { toolbar::Kind::Zone }, e.sel, st.w, st.h, st.scale)),
        _ => None,
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    with(|st| {
        let b = st.back.dc;
        // On ne recompose que la zone à repeindre : le reste du tampon est déjà à jour.
        let p = ps.rcPaint;
        let saved_clip = SaveDC(b);
        IntersectClipRect(b, p.left, p.top, p.right, p.bottom);
        if let Some(d) = &st.dim {
            BitBlt(b, p.left, p.top, p.right - p.left, p.bottom - p.top, d.dc, p.left, p.top, SRCCOPY);
        }
        let accent = CreateSolidBrush(ACCENT);

        let sel = match &st.mode {
            Mode::Select { anchor: Some(a) } => {
                let r = norm(*a, st.cur);
                BitBlt(b, r.left, r.top, r.right - r.left, r.bottom - r.top, st.bright.dc, r.left, r.top, SRCCOPY);
                Some(r)
            }
            Mode::Select { anchor: None } => {
                // Avant le clic : rappel des touches près du curseur (la loupe montre la position).
                let hint = match st.pick {
                    Pick::Text => "Glisse sur le texte à copier · Échap : annuler",
                    Pick::Translate => "Glisse sur le texte à traduire · Échap : annuler",
                    Pick::Scroll => "Glisse sur la partie qui défile · Échap : annuler",
                    Pick::Image if st.annotate => "Glisse pour capturer · Échap : annuler",
                    Pick::Image => "Glisse pour capturer · Maj en relâchant : dessiner · Échap : annuler",
                };
                draw_hint(st, b, hint);
                None
            }
            Mode::Edit(e) if st.studio && st.picking => {
                // Studio, outil Sélection : écran (dessins compris) assombri, zone en clair.
                let src = e.dim.as_ref().map(|d| d.dc).unwrap_or(e.comp.dc);
                BitBlt(b, p.left, p.top, p.right - p.left, p.bottom - p.top, src, p.left, p.top, SRCCOPY);
                match st.anchor {
                    Some(a) => {
                        let r = norm(a, st.cur);
                        BitBlt(b, r.left, r.top, r.right - r.left, r.bottom - r.top, e.comp.dc, r.left, r.top, SRCCOPY);
                        Some(r)
                    }
                    None => {
                        let hint = match st.pick {
                            Pick::Text => "Glisse sur le texte à copier · Entrée : tout l'écran · Échap : annuler",
                            Pick::Translate => "Glisse sur le texte à traduire · Entrée : tout l'écran · Échap : annuler",
                            Pick::Scroll => "Glisse sur la partie qui défile · Entrée : tout l'écran · Échap : annuler",
                            Pick::Image => "Glisse pour capturer · 1 à 6 : dessiner · Entrée : tout l'écran · Échap : annuler",
                        };
                        draw_hint(st, b, hint);
                        None
                    }
                }
            }
            Mode::Edit(e) if st.studio => {
                // Studio, outil de dessin : l'écran en clair, on dessine dessus.
                BitBlt(b, p.left, p.top, p.right - p.left, p.bottom - p.top, e.comp.dc, p.left, p.top, SRCCOPY);
                if let Some(s) = &e.drawing {
                    annotate::draw_gdi(b, s);
                }
                if let Some(t) = &e.text {
                    draw_text_input(b, t, current_color(st), st.scale, None);
                }
                None
            }
            Mode::Edit(e) => {
                let r = e.sel;
                BitBlt(b, r.left, r.top, r.right - r.left, r.bottom - r.top, e.comp.dc, 0, 0, SRCCOPY);
                if let Some(s) = &e.drawing {
                    let saved = SaveDC(b);
                    IntersectClipRect(b, r.left, r.top, r.right, r.bottom);
                    annotate::draw_gdi(b, s);
                    RestoreDC(b, saved);
                }
                if let Some(t) = &e.text {
                    draw_text_input(b, t, current_color(st), st.scale, Some(r));
                }
                Some(r)
            }
        };

        // Loupe (pendant la sélection) : zoom ×8 autour du curseur + couleur du pixel.
        let loupe = matches!(st.mode, Mode::Select { .. }) || (st.studio && st.picking) || st.eyedrop;
        if loupe && !over_bar(st) {
            draw_loupe(st, b);
        }

        if let Some(r) = sel {
            let mut f = RECT { left: r.left - 1, top: r.top - 1, right: r.right + 1, bottom: r.bottom + 1 };
            FrameRect(b, &f, accent);
            f = RECT { left: f.left - 1, top: f.top - 1, right: f.right + 1, bottom: f.bottom + 1 };
            FrameRect(b, &f, accent);

            // Étiquette "L × H" au-dessus de la sélection (ou dedans si pas la place).
            // Pendant une traduction, elle en donne l'état.
            let label = match &st.note {
                None => format!(" {} × {} ", r.right - r.left, r.bottom - r.top),
                Some(Note::Busy(_)) => format!(" {} ", crate::i18n::tr("Traduction en cours…")),
                Some(Note::Done { label, .. }) => format!(" {label} · {} ", crate::i18n::tr("O : copier le texte · Entrée : capturer · Échap : fermer")),
                Some(Note::Failed(e)) => format!(" {} · {} ", crate::i18n::tr(e), crate::i18n::tr("Clic droit : autre zone · Échap : fermer")),
            };
            let label: Vec<u16> = label.encode_utf16().collect();
            let font = make_font((12.0 * st.scale) as i32 + 2, FW_NORMAL as i32, "Segoe UI");
            let of = SelectObject(b, font);
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(b, label.as_ptr(), label.len() as i32, &mut sz);
            let ly = if r.top - sz.cy - 4 >= 0 { r.top - sz.cy - 4 } else { r.top + 4 };
            let lx = r.left.min(st.w - sz.cx).max(0);
            FillRect(b, &RECT { left: lx, top: ly, right: lx + sz.cx, bottom: ly + sz.cy }, accent);
            SetBkMode(b, TRANSPARENT as _);
            SetTextColor(b, 0x000D141D);
            TextOutW(b, lx, ly, label.as_ptr(), label.len() as i32);
            SelectObject(b, of);
            DeleteObject(font);
        }
        DeleteObject(accent);

        if let Some(l) = toolbar_layout(st) {
            let can_undo = matches!(&st.mode, Mode::Edit(e) if !e.shapes.is_empty());
            let look = toolbar::Look { tool: st.tool, color: current_color(st), hover: st.hover, can_undo, picking: st.studio && st.picking, pick: st.pick, translated: matches!(st.note, Some(Note::Done { .. })) };
            toolbar::draw(b, &l, &look, st.scale);
        }
        draw_palette(st, b);
        if st.eyedrop {
            draw_hint(st, b, "Pipette : clique sur une couleur · Échap : annuler");
        }

        RestoreDC(b, saved_clip);
        BitBlt(hdc, p.left, p.top, p.right - p.left, p.bottom - p.top, b, p.left, p.top, SRCCOPY);
    });
    EndPaint(hwnd, &ps);
}

/// Petit rappel des touches à côté du curseur.
/// Souris sur la barre d'outils ou la palette (leurs info-bulles suffisent).
fn over_bar(st: &State) -> bool {
    let (x, y) = st.cur;
    toolbar_layout(st).is_some_and(|l| toolbar::contains(&l, x, y)) || (st.palette_open && palette_layout(st).is_some_and(|(a, _)| inside(&a, (x, y))))
}

unsafe fn draw_hint(st: &State, b: HDC, text: &str) {
    if over_bar(st) {
        return;
    }
    let (x, y) = st.cur;
    let hint: Vec<u16> = format!(" {} ", crate::i18n::tr(text)).encode_utf16().collect();
    let font = make_font((12.0 * st.scale) as i32 + 2, FW_NORMAL as i32, "Segoe UI");
    let of = SelectObject(b, font);
    let mut sz = SIZE { cx: 0, cy: 0 };
    GetTextExtentPoint32W(b, hint.as_ptr(), hint.len() as i32, &mut sz);
    let off = (16.0 * st.scale) as i32;
    // Sous le curseur à gauche, pour ne pas croiser la loupe (en bas à droite).
    let hx = if x - off - sz.cx >= 0 { x - off - sz.cx } else { x + off };
    let hy = if y + off + sz.cy < st.h { y + off } else { y - off - sz.cy };
    let bg = CreateSolidBrush(0x00141719);
    FillRect(b, &RECT { left: hx, top: hy, right: hx + sz.cx, bottom: hy + sz.cy + 4 }, bg);
    DeleteObject(bg);
    SetBkMode(b, TRANSPARENT as _);
    SetTextColor(b, 0x00EAEEF1);
    TextOutW(b, hx, hy + 2, hint.as_ptr(), hint.len() as i32);
    SelectObject(b, of);
    DeleteObject(font);
}

unsafe fn draw_loupe(st: &State, b: HDC) {
    let full = &st.full;
    let (cx, cy) = st.cur;
    let n = 15; // pixels source
    let z = (8.0 * st.scale).round() as i32; // facteur de zoom
    let size = n * z;
    let off = (24.0 * st.scale) as i32;
    let label_h = (22.0 * st.scale) as i32;
    let mut x = cx + off;
    let mut y = cy + off;
    if x + size > st.w {
        x = cx - off - size;
    }
    if y + size + label_h > st.h {
        y = cy - off - size - label_h;
    }
    SetStretchBltMode(b, COLORONCOLOR);
    StretchBlt(b, x, y, size, size, st.bright.dc, cx - n / 2, cy - n / 2, n, n, SRCCOPY);
    // Grille légère + pixel central.
    let grid = CreateSolidBrush(0x0025292D);
    for i in 1..n {
        FillRect(b, &RECT { left: x + i * z, top: y, right: x + i * z + 1, bottom: y + size }, grid);
        FillRect(b, &RECT { left: x, top: y + i * z, right: x + size, bottom: y + i * z + 1 }, grid);
    }
    DeleteObject(grid);
    let white = CreateSolidBrush(0x00FFFFFF);
    let c = n / 2;
    FrameRect(b, &RECT { left: x + c * z - 1, top: y + c * z - 1, right: x + (c + 1) * z + 1, bottom: y + (c + 1) * z + 1 }, white);
    DeleteObject(white);
    let accent = CreateSolidBrush(ACCENT);
    FrameRect(b, &RECT { left: x - 1, top: y - 1, right: x + size + 1, bottom: y + size + 1 }, accent);
    DeleteObject(accent);
    // Couleur + position.
    let i = ((cy * full.w + cx) * 4) as usize;
    let (pb, pg, pr) = if i + 2 < full.px().len() { (full.px()[i], full.px()[i + 1], full.px()[i + 2]) } else { (0, 0, 0) };
    let bg = CreateSolidBrush(0x00141719);
    let lr = RECT { left: x, top: y + size + 2, right: x + size, bottom: y + size + 2 + label_h };
    FillRect(b, &lr, bg);
    DeleteObject(bg);
    let sw = CreateSolidBrush(((pb as u32) << 16) | ((pg as u32) << 8) | pr as u32);
    let pad = (4.0 * st.scale) as i32;
    FillRect(b, &RECT { left: lr.left + pad, top: lr.top + pad, right: lr.left + label_h - pad, bottom: lr.bottom - pad }, sw);
    DeleteObject(sw);
    let text: Vec<u16> = format!("#{pr:02X}{pg:02X}{pb:02X}   {}, {}   C : copier", cx, cy).encode_utf16().collect();
    let font = make_font((11.0 * st.scale) as i32 + 1, FW_NORMAL as i32, "Segoe UI");
    let of = SelectObject(b, font);
    SetBkMode(b, TRANSPARENT as _);
    SetTextColor(b, 0x00EAEEF1);
    let mut tr = RECT { left: lr.left + label_h, top: lr.top, right: lr.right, bottom: lr.bottom };
    let mut t = text.clone();
    DrawTextW(b, t.as_mut_ptr(), t.len() as i32, &mut tr, DT_SINGLELINE | DT_VCENTER | DT_LEFT);
    SelectObject(b, of);
    DeleteObject(font);
}

unsafe fn on_lbutton_down(hwnd: HWND, p: (i32, i32)) {
    // Pipette : la couleur du pixel cliqué devient la couleur de dessin.
    if with(|st| st.eyedrop).unwrap_or(false) {
        with(|st| {
            st.eyedrop = false;
            let full = &st.full;
            let (x, y) = (p.0.clamp(0, full.w - 1), p.1.clamp(0, full.h - 1));
            let i = ((y * full.w + x) * 4) as usize;
            if i + 2 < full.px().len() {
                st.color = rgb(full.px()[i + 2] as u32, full.px()[i + 1] as u32, full.px()[i] as u32);
                push_recent(st.color);
            }
            set_palette(st, true);
        });
        redraw(hwnd);
        return;
    }
    // Palette ouverte : elle prend le clic (même hors de la barre).
    if with(|st| st.palette_open).unwrap_or(false) && !with(|st| toolbar_layout(st).and_then(|l| toolbar::hit(&l, p.0, p.1)).is_some_and(|b| b == Btn::Color)).unwrap_or(false) {
        palette_click(hwnd, p);
        return;
    }
    // Barre d'outils ?
    if let Some(Some(b)) = with(|st| toolbar_layout(st).and_then(|l| toolbar::hit(&l, p.0, p.1))) {
        press(hwnd, b);
        return;
    }
    if with(|st| toolbar_layout(st).is_some_and(|l| toolbar::contains(&l, p.0, p.1))).unwrap_or(false) {
        return;
    }
    let had_text = with(|st| matches!(&st.mode, Mode::Edit(e) if e.text.is_some())).unwrap_or(false);
    if had_text {
        end_text(hwnd, true);
        return;
    }
    let text_tool = with(|st| match &mut st.mode {
        Mode::Select { anchor } => {
            *anchor = Some(p);
            st.cur = p;
            false
        }
        Mode::Edit(_) if st.studio && st.picking => {
            st.anchor = Some(p);
            st.cur = p;
            false
        }
        Mode::Edit(e) => {
            if st.tool == Tool::Text {
                inside(&e.sel, p)
            } else {
                let color = st.color;
                e.drawing = Shape::start(st.tool, p, color, st.size);
                false
            }
        }
    })
    .unwrap_or(false);
    if text_tool {
        start_text(hwnd, p);
    } else {
        SetCapture(hwnd);
    }
    redraw(hwnd);
}

/// Une zone minuscule est un simple clic ; le défilement a besoin de voir un bout de page.
fn big_enough(r: &RECT, pick: Pick) -> bool {
    let min = if pick == Pick::Scroll { 48 } else { 3 };
    r.right - r.left > min && r.bottom - r.top > min
}

unsafe fn on_lbutton_up(hwnd: HWND) {
    ReleaseCapture();
    if with(|st| std::mem::take(&mut st.pal_drag) != 0).unwrap_or(false) {
        return;
    }
    // Studio : la zone tracée part tout de suite, dessins compris.
    let studio_pick = with(|st| st.studio && st.picking && matches!(st.mode, Mode::Edit(_))).unwrap_or(false);
    if studio_pick {
        end_text(hwnd, true);
        let zone = with(|st| {
            let r = norm(st.anchor.take()?, st.cur);
            big_enough(&r, st.pick).then_some(r)
        })
        .flatten();
        let Some(r) = zone else {
            redraw(hwnd);
            return;
        };
        if use_zone(hwnd, r) {
            return;
        }
        let img = with(|st| match &mut st.mode {
            Mode::Edit(e) => {
                rerender(e, &st.full);
                Some(crop_comp(e, r))
            }
            _ => None,
        })
        .flatten();
        if img.is_some() {
            finish(img);
        }
        redraw(hwnd);
        return;
    }
    let to_edit = with(|st| match &mut st.mode {
        Mode::Select { anchor } => {
            let r = anchor.map(|a| norm(a, st.cur));
            match r {
                Some(r) if big_enough(&r, st.pick) => Some(r),
                _ => {
                    *anchor = None; // simple clic : on recommence
                    None
                }
            }
        }
        Mode::Edit(e) => {
            if let Some(s) = e.drawing.take() {
                if s.is_meaningful() {
                    e.shapes.push(s);
                    rerender(e, &st.full);
                }
            }
            None
        }
    })
    .flatten();
    if let Some(r) = to_edit {
        if use_zone(hwnd, r) {
            return;
        }
        if with(|st| st.rect_only).unwrap_or(false) {
            with(|st| {
                st.out_rect = Some(r);
                st.done = true;
            });
            return;
        }
        begin_edit(r);
        // Par défaut la zone part tout de suite ; Maj (ou le réglage) ouvre les outils de dessin.
        let shift = GetKeyState(VK_SHIFT as i32) < 0;
        if !shift && !with(|st| st.annotate).unwrap_or(false) {
            validate(hwnd);
        }
    }
    redraw(hwnd);
}

unsafe fn on_key(hwnd: HWND, key: u16) {
    if palette_key(hwnd, key) {
        return;
    }
    let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
    let selecting = with(|st| matches!(st.mode, Mode::Select { .. }) || (st.studio && st.picking)).unwrap_or(false);
    if key == b'S' as u16 && !ctrl && with(|st| st.studio).unwrap_or(false) {
        press(hwnd, Btn::Select);
        return;
    }
    // O : texte de la zone, T : traduction, D : défilement. Avant le tracé, la touche dit à quoi
    // servira la zone (une deuxième fois : retour à l'image).
    let zone_key = [(b'O', Btn::Text, Pick::Text), (b'T', Btn::Translate, Pick::Translate), (b'D', Btn::Scroll, Pick::Scroll)];
    if let Some((_, btn, pick)) = zone_key.into_iter().find(|k| k.0 as u16 == key && !ctrl) {
        if with(|st| st.rect_only).unwrap_or(false) {
            return; // choix d'une zone pour le GIF
        }
        let before = with(|st| matches!(st.mode, Mode::Select { .. })).unwrap_or(false);
        if before {
            with(|st| st.pick = if st.pick == pick { Pick::Image } else { pick });
            redraw(hwnd);
        } else {
            press(hwnd, btn);
        }
        return;
    }
    if selecting && key == b'C' as u16 && !ctrl {
        // Pipette : couleur du pixel sous le curseur.
        with(|st| {
            let full = &st.full;
            let (x, y) = st.cur;
            let i = ((y * full.w + x) * 4) as usize;
            if i + 2 < full.px().len() {
                let (b, g, r) = (full.px()[i] as u32, full.px()[i + 1] as u32, full.px()[i + 2] as u32);
                st.picked = Some((r << 16) | (g << 8) | b);
                st.done = true;
            }
        });
        return;
    }
    match key {
        VK_ESCAPE if with(|st| st.eyedrop).unwrap_or(false) => {
            with(|st| st.eyedrop = false);
            redraw(hwnd);
        }
        VK_ESCAPE if with(|st| st.palette_open).unwrap_or(false) => {
            with(|st| set_palette(st, false));
            redraw(hwnd);
        }
        VK_ESCAPE => finish(None),
        VK_RETURN => validate(hwnd),
        _ if ctrl && key == b'C' as u16 => validate(hwnd),
        _ if ctrl && key == b'Z' as u16 => undo(hwnd),
        _ if key == b'C' as u16 => {
            // C : couleur suivante de la palette.
            with(|st| {
                let i = SWATCHES.iter().position(|c| *c == st.color).map_or(0, |i| (i + 1) % SWATCHES.len());
                st.color = SWATCHES[i];
            });
            redraw(hwnd);
        }
        k if (b'1' as u16..=b'6' as u16).contains(&k) => press(hwnd, Btn::Tool(Tool::ALL[(k - b'1' as u16) as usize])),
        k if (VK_NUMPAD1..=VK_NUMPAD6).contains(&k) => press(hwnd, Btn::Tool(Tool::ALL[(k - VK_NUMPAD1) as usize])),
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_SETCURSOR => {
            let over_bar = with(|st| toolbar_layout(st).is_some_and(|l| toolbar::contains(&l, st.cur.0, st.cur.1))).unwrap_or(false);
            if loword(lp as usize) == HTCLIENT as u32 {
                SetCursor(LoadCursorW(null_mut(), if over_bar { IDC_ARROW } else { IDC_CROSS }));
                return 1;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MOUSEMOVE => {
            let p = point_from_lparam(lp);
            if with(|st| st.pal_drag != 0).unwrap_or(false) {
                palette_drag(hwnd, p);
                return 0;
            }
            with(|st| {
                st.cur = (p.0.clamp(0, st.w - 1), p.1.clamp(0, st.h - 1));
                st.hover = toolbar_layout(st).and_then(|l| toolbar::hit(&l, p.0, p.1));
                if let Mode::Edit(e) = &mut st.mode {
                    if let Some(s) = &mut e.drawing {
                        s.drag_to(p);
                    }
                }
            });
            // Ne repeindre que l'ancienne et la nouvelle place des éléments mobiles.
            let area = with(|st| {
                let now = moving_bounds(st);
                let r = union(st.dirty, now);
                st.dirty = now;
                r
            });
            match area {
                Some(r) => {
                    InvalidateRect(hwnd, &r, 0);
                }
                None => redraw(hwnd),
            }
            0
        }
        WM_LBUTTONDOWN => {
            on_lbutton_down(hwnd, point_from_lparam(lp));
            0
        }
        WM_LBUTTONUP => {
            on_lbutton_up(hwnd);
            0
        }
        WM_LBUTTONDBLCLK => {
            let p = point_from_lparam(lp);
            let ok = with(|st| {
                !(st.studio && st.picking) && st.tool != Tool::Text && toolbar_layout(st).is_some_and(|l| !toolbar::contains(&l, p.0, p.1))
            })
            .unwrap_or(false);
            if ok {
                validate(hwnd);
            } else {
                on_lbutton_down(hwnd, p);
            }
            0
        }
        WM_RBUTTONUP => {
            // Clic droit : en édition on revient à la sélection, sinon on annule.
            let back = with(|st| matches!(st.mode, Mode::Edit(_)) && !st.studio && st.view.is_none()).unwrap_or(false);
            if back {
                end_text(hwnd, false);
                with(|st| {
                    st.mode = Mode::Select { anchor: None };
                    st.note = None;
                });
                redraw(hwnd);
            } else {
                finish(None);
            }
            0
        }
        WM_MOUSEWHEEL => {
            // Molette : épaisseur du trait / taille du texte / taille des blocs de flou.
            let delta = ((wp >> 16) & 0xFFFF) as u16 as i16;
            with(|st| {
                st.size = (st.size + if delta > 0 { 1 } else { -1 }).clamp(1, 20);
                let h = annotate::text_height(st.size);
                if let Mode::Edit(e) = &mut st.mode {
                    if let Some(t) = &mut e.text {
                        // Le texte garde son centre vertical en changeant de taille.
                        t.at.1 += (t.height - h) / 2;
                        t.height = h;
                    }
                }
            });
            redraw(hwnd);
            0
        }
        WM_KEYDOWN => {
            if !text_key(hwnd, wp as u16) {
                on_key(hwnd, wp as u16);
            }
            0
        }
        WM_CHAR => {
            // Saisie de l'outil Texte : caractères imprimables seulement (Entrée, Échap, etc. à part).
            let ch = wp as u16;
            if ch >= 0x20 && ch != 0x7F {
                edit_text(hwnd, |buf| buf.push(ch));
            }
            0
        }
        WM_TRANSLATED => {
            translated(hwnd, wp, *Box::from_raw(lp as *mut Result<Translated, String>));
            0
        }
        WM_CLOSE => {
            finish(None);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Test automatique (`--selftest`) : ouvre la palette de la sélection en cours.
/// Test automatique : outil Texte, clic en `p`, saisie de `s` (sans valider).
pub fn test_type_text(p: (i32, i32), s: &str) {
    unsafe {
        let h = FindWindowW(wide("ScreenAppOverlay").as_ptr(), null());
        if h.is_null() {
            return;
        }
        with(|st| set_palette(st, false));
        press(h, Btn::Tool(Tool::Text));
        start_text(h, p);
        edit_text(h, |b| b.extend(s.encode_utf16()));
        UpdateWindow(h);
    }
}

/// Test automatique : valide le texte en cours (Entrée).
pub fn test_commit_text() {
    unsafe {
        let h = FindWindowW(wide("ScreenAppOverlay").as_ptr(), null());
        if !h.is_null() {
            text_key(h, VK_RETURN);
            UpdateWindow(h);
        }
    }
}

/// Test automatique : trace la zone `r` (coordonnées de l'image) comme à la souris, puis relâche.
pub fn test_pick(r: RECT) {
    unsafe {
        let h = FindWindowW(wide("ScreenAppOverlay").as_ptr(), null());
        if h.is_null() {
            return;
        }
        with(|st| {
            set_palette(st, false);
            if st.studio {
                st.picking = true;
            }
            st.cur = (r.right - 1, r.bottom - 1);
            st.anchor = Some((r.left, r.top));
            if let Mode::Select { anchor } = &mut st.mode {
                *anchor = Some((r.left, r.top));
            }
        });
        on_lbutton_up(h);
    }
}

/// Test automatique : appuie sur T (traduire) ou D (défiler).
pub fn test_key(key: u8) {
    unsafe {
        let h = FindWindowW(wide("ScreenAppOverlay").as_ptr(), null());
        if !h.is_null() {
            on_key(h, key as u16);
        }
    }
}

/// Test automatique : la traduction affichée (texte ou erreur), une fois terminée.
pub fn test_translation() -> Option<Result<String, String>> {
    with(|st| match &st.note {
        Some(Note::Done { label, text }) => Some(Ok(format!("{label} : {text}"))),
        Some(Note::Failed(e)) => Some(Err(e.clone())),
        _ => None,
    })
    .flatten()
}

pub fn test_open_palette() {
    with(|st| set_palette(st, true));
    unsafe {
        let h = FindWindowW(wide("ScreenAppOverlay").as_ptr(), null());
        if !h.is_null() {
            InvalidateRect(h, null(), 0);
            UpdateWindow(h);
        }
    }
}
