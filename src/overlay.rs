//! Sélection d'une zone sur l'écran figé, puis annotation avant validation.
//!
//! 1. Sélection : écran assombri, clic-glisser pour choisir la zone (affichée en clair).
//! 2. Édition : barre d'outils sous la zone (rectangle, flèche, crayon, texte,
//!    surligneur, flou), puis Entrée / double-clic / ✓ pour valider.
//! Échap annule tout ; clic droit en édition revient à la sélection.

use crate::annotate::{self, make_font, Shape, Tool};
use crate::capture::{bitmap_info, Image};
use crate::toolbar::{self, Btn};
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

/// Ce qu'on peut cliquer dans la palette.
#[derive(Clone, Copy)]
enum PalHit {
    Swatch(u32),
    Custom,
}

/// Disposition de la palette : sous le bouton couleur de la barre.
fn palette_layout(st: &State) -> Option<(RECT, Vec<(PalHit, RECT)>)> {
    if !st.palette_open {
        return None;
    }
    let l = toolbar_layout(st)?;
    let (_, btn) = l.buttons.iter().find(|(b, _)| *b == Btn::Color)?;
    let s = |v: f32| (v * st.scale).round() as i32;
    let (sw, gap, pad) = (s(26.0), s(6.0), s(8.0));
    let cols = 6;
    let w = pad * 2 + cols * sw + (cols - 1) * gap;
    let h = pad * 2 + 2 * sw + gap + gap + s(28.0);
    let x = (btn.left - w / 2 + (btn.right - btn.left) / 2).clamp(0, (st.w - w).max(0));
    let below = l.bar.bottom + s(6.0);
    let y = if below + h <= st.h { below } else { (l.bar.top - s(6.0) - h).max(0) };
    let mut items = Vec::new();
    for (i, c) in SWATCHES.iter().enumerate() {
        let (cx, cy) = ((i as i32) % cols, (i as i32) / cols);
        let left = x + pad + cx * (sw + gap);
        let top = y + pad + cy * (sw + gap);
        items.push((PalHit::Swatch(*c), RECT { left, top, right: left + sw, bottom: top + sw }));
    }
    let ct = y + pad + 2 * (sw + gap);
    items.push((PalHit::Custom, RECT { left: x + pad, top: ct, right: x + w - pad, bottom: ct + s(28.0) }));
    Some((RECT { left: x, top: y, right: x + w, bottom: y + h }, items))
}

unsafe fn draw_palette(st: &State, b: HDC) {
    let Some((area, items)) = palette_layout(st) else { return };
    let bg = CreateSolidBrush(0x00141719);
    FillRect(b, &area, bg);
    DeleteObject(bg);
    let border = CreateSolidBrush(0x0025292D);
    FrameRect(b, &area, border);
    DeleteObject(border);
    for (hit, r) in items {
        match hit {
            PalHit::Swatch(c) => {
                let br = CreateSolidBrush(c);
                FillRect(b, &r, br);
                DeleteObject(br);
                let fr = CreateSolidBrush(if c == st.color { ACCENT } else { 0x0025292D });
                FrameRect(b, &r, fr);
                if c == st.color {
                    FrameRect(b, &RECT { left: r.left - 2, top: r.top - 2, right: r.right + 2, bottom: r.bottom + 2 }, fr);
                }
                DeleteObject(fr);
            }
            PalHit::Custom => {
                let br = CreateSolidBrush(0x001A1D21);
                FillRect(b, &r, br);
                DeleteObject(br);
                let font = make_font((12.0 * st.scale) as i32 + 1, FW_NORMAL as i32, "Segoe UI");
                let of = SelectObject(b, font);
                SetBkMode(b, TRANSPARENT as _);
                SetTextColor(b, 0x00EAEEF1);
                let mut t = wide(&crate::i18n::tr("Autre couleur…"));
                let mut rr = r;
                DrawTextW(b, t.as_mut_ptr(), -1, &mut rr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(b, of);
                DeleteObject(font);
            }
        }
    }
}

/// Clic dans la palette : renvoie true s'il a été traité.
unsafe fn palette_click(hwnd: HWND, p: (i32, i32)) -> bool {
    let Some((area, items)) = with(|st| palette_layout(st)).flatten() else { return false };
    if !inside(&area, p) {
        // Clic ailleurs : on referme la palette sans dessiner.
        with(|st| st.palette_open = false);
        redraw(hwnd);
        return true;
    }
    for (hit, r) in items {
        if inside(&r, p) {
            match hit {
                PalHit::Swatch(c) => {
                    with(|st| st.color = c);
                }
                PalHit::Custom => {
                    use windows_sys::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
                    static mut CUSTOM: [u32; 16] = [0x00FFFFFF; 16];
                    let mut cc: CHOOSECOLORW = std::mem::zeroed();
                    cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
                    cc.hwndOwner = hwnd;
                    cc.rgbResult = with(|st| st.color).unwrap_or(0);
                    cc.lpCustColors = std::ptr::addr_of_mut!(CUSTOM) as *mut u32;
                    cc.Flags = CC_FULLOPEN | CC_RGBINIT;
                    if ChooseColorW(&mut cc) != 0 {
                        with(|st| st.color = cc.rgbResult);
                    }
                }
            }
            with(|st| st.palette_open = false);
            break;
        }
    }
    redraw(hwnd);
    true
}

/// Assombrit des pixels BGRA (×0,4) ; boucle simple, rapide même sur deux grands écrans.
fn darken(src: &[u8]) -> Vec<u8> {
    let mut out = vec![255u8; src.len()];
    for (o, p) in out.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        o[0] = p[0] / 5 * 2;
        o[1] = p[1] / 5 * 2;
        o[2] = p[2] / 5 * 2;
    }
    out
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

struct TextEdit {
    hwnd: HWND,
    font: HFONT,
    brush: HBRUSH,
    at: (i32, i32),
    height: i32,
    color: u32,
}

struct Edit {
    sel: RECT,
    base: Image,   // pixels de la zone, sans annotation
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
    full: *const Image,
    w: i32,
    h: i32,
    bright: Surface,
    dim: Surface,
    back: Surface,
    mode: Mode,
    cur: (i32, i32),
    tool: Tool,
    color: u32,        // couleur de dessin (COLORREF)
    palette_open: bool, // palette ouverte sous la barre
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
    anchor: Option<(i32, i32)>, // début de la zone en mode studio
    bar_at: (i32, i32, i32),    // origine x, y et largeur du moniteur de la barre
    dirty: RECT,                // zone touchée par le dernier dessin des éléments mobiles
    view: Option<View>,         // visionneuse : image ouverte depuis l'historique
}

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
pub fn select_region(img: &Image, annotate: bool) -> Option<Image> {
    select(img, annotate, false, None).0
}

/// Visionneuse et retouche : affiche `orig` sur le moniteur `mon` (coordonnées écran)
/// avec les outils de dessin ; renvoie l'image modifiée (pleine résolution) si on valide.
pub fn view_and_edit(orig: Image, mon: RECT) -> Option<Image> {
    let (mw, mh) = (mon.right - mon.left, mon.bottom - mon.top);
    let margin = 80;
    let k = ((mw - 2 * margin) as f32 / orig.w as f32).min((mh - 2 * margin - 60) as f32 / orig.h as f32).min(1.0);
    let (dw, dh) = (((orig.w as f32 * k) as i32).max(1), ((orig.h as f32 * k) as i32).max(1));
    let at = ((mw - dw) / 2, (mh - 60 - dh) / 2);
    // Fond graphite + image (réduite avec lissage si elle ne tient pas).
    let mut px = vec![0u8; (mw * mh * 4) as usize];
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&[0x09, 0x0B, 0x0D, 255]);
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
    select(&img, true, false, Some(View { orig, at, k })).0
}

/// Sélection seule (pour le GIF) : renvoie le rectangle en coordonnées écran.
pub fn select_rect(img: &Image) -> Option<RECT> {
    select(img, false, true, None).1.map(|r| RECT { left: r.left + img.x, top: r.top + img.y, right: r.right + img.x, bottom: r.bottom + img.y })
}

/// Couleur copiée avec la touche C pendant la sélection (0x00RRGGBB), le cas échéant.
pub fn take_picked_color() -> Option<u32> {
    PICKED.with(|p| p.take())
}

thread_local! {
    static PICKED: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

fn select(img: &Image, annotate: bool, rect_only: bool, view: Option<View>) -> (Option<Image>, Option<RECT>) {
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

        let dim = darken(&img.px);
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let state = State {
            full: img,
            w: img.w,
            h: img.h,
            bright: Surface::new(img.w, img.h, Some(&img.px)),
            dim: Surface::new(img.w, img.h, Some(&dim)),
            back: Surface::new(img.w, img.h, None),
            mode: Mode::Select { anchor: None },
            cur: (pt.x - img.x, pt.y - img.y),
            tool: Tool::Rect,
            color: SWATCHES[0],
            palette_open: false,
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
            anchor: None,
            bar_at: monitor_at(pt, img),
            dirty: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            view,
        };
        drop(dim);
        STATE.with(|s| *s.borrow_mut() = Some(state));

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("ScreenApp").as_ptr(),
            WS_POPUP,
            img.x, img.y, img.w, img.h,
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
                begin_edit(RECT { left: 0, top: 0, right: img.w, bottom: img.h });
                with(|st| {
                    if let Mode::Edit(e) = &mut st.mode {
                        e.dim = Some(dim_of(e));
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
            let mut msg: MSG = std::mem::zeroed();
            while !with(|st| st.done).unwrap_or(true) {
                if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                    PostQuitMessage(msg.wParam as i32); // rendu à la boucle principale
                    break;
                }
                // Entrée / Échap dans la zone de texte : valider / annuler le texte.
                if msg.message == WM_KEYDOWN {
                    let key = msg.wParam as u16;
                    let in_text = with(|st| match &st.mode {
                        Mode::Edit(e) => e.text.as_ref().is_some_and(|t| t.hwnd == msg.hwnd),
                        _ => false,
                    })
                    .unwrap_or(false);
                    if in_text && (key == VK_RETURN || key == VK_ESCAPE) {
                        end_text(hwnd, key == VK_RETURN);
                        continue;
                    }
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            end_text(hwnd, false);
            DestroyWindow(hwnd);
        }
        let st = STATE.with(|s| s.borrow_mut().take());
        match st {
            Some(st) => {
                PICKED.with(|p| p.set(st.picked));
                (st.result, st.out_rect)
            }
            None => (None, None),
        }
    }
}

/// Moniteur sous le curseur, en coordonnées de l'overlay : (x, y, largeur).
unsafe fn monitor_at(pt: POINT, img: &Image) -> (i32, i32, i32) {
    let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(mon, &mut mi) != 0 {
        let r = mi.rcMonitor;
        (r.left - img.x, r.top - img.y, r.right - r.left)
    } else {
        (0, 0, img.w)
    }
}

/// Image assombrie (fond hors sélection) à partir des pixels composés.
unsafe fn dim_of(e: &Edit) -> Surface {
    let len = (e.base.w * e.base.h * 4) as usize;
    let src = std::slice::from_raw_parts(e.comp.bits, len);
    Surface::new(e.base.w, e.base.h, Some(&darken(src)))
}

/// Découpe la zone `r` dans l'image composée (annotations comprises).
unsafe fn crop_comp(e: &Edit, r: RECT) -> Image {
    let len = (e.base.w * e.base.h * 4) as usize;
    let all = Image { x: e.base.x, y: e.base.y, w: e.base.w, h: e.base.h, px: std::slice::from_raw_parts(e.comp.bits, len).to_vec() };
    all.crop(r.left - e.sel.left, r.top - e.sel.top, r.right - r.left, r.bottom - r.top)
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
    if matches!(&st.mode, Mode::Edit(e) if e.drawing.is_some() || e.text.is_some()) {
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

fn finish(result: Option<Image>) {
    with(|st| {
        st.done = true;
        st.result = result;
    });
}

/// Passe en mode édition sur la zone `sel`.
unsafe fn begin_edit(sel: RECT) {
    with(|st| {
        let full = &*st.full;
        let base = full.crop(sel.left, sel.top, sel.right - sel.left, sel.bottom - sel.top);
        let comp = Surface::new(base.w, base.h, Some(&base.px));
        st.mode = Mode::Edit(Box::new(Edit { sel, base, comp, shapes: Vec::new(), drawing: None, text: None, dim: None }));
    });
}

unsafe fn rerender(e: &mut Edit) {
    annotate::render(e.comp.dc, e.comp.bits, &e.base.px, e.base.w, e.base.h, (e.sel.left, e.sel.top), &e.shapes);
    if e.dim.is_some() {
        e.dim = Some(dim_of(e));
    }
}

unsafe fn validate(hwnd: HWND) {
    end_text(hwnd, true);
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
            rerender(e);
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

unsafe fn undo(hwnd: HWND) {
    with(|st| {
        if let Mode::Edit(e) = &mut st.mode {
            if e.shapes.pop().is_some() {
                rerender(e);
            }
        }
    });
    redraw(hwnd);
}

fn current_color(st: &State) -> u32 {
    st.color
}

/// Ouvre une petite zone de saisie à l'endroit cliqué (outil Texte).
unsafe fn start_text(hwnd: HWND, p: (i32, i32)) {
    let info = with(|st| {
        let color = current_color(st);
        let height = annotate::text_height(st.size);
        match &st.mode {
            Mode::Edit(e) => Some((color, height, e.sel)),
            _ => None,
        }
    })
    .flatten();
    let Some((color, height, sel)) = info else { return };
    let font = make_font(height, FW_SEMIBOLD as i32, "Segoe UI");
    let width = (sel.right - p.0).max(height * 6);
    let edit = CreateWindowExW(
        0,
        wide("EDIT").as_ptr(),
        null(),
        WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
        p.0, p.1, width, height + height / 3,
        hwnd, null_mut(), GetModuleHandleW(null()), null(),
    );
    if edit.is_null() {
        DeleteObject(font);
        return;
    }
    SendMessageW(edit, WM_SETFONT, font as usize, 1);
    SendMessageW(edit, 0x00D3 /* EM_SETMARGINS */, (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize, 0);
    // Fond contrasté pour que le texte reste lisible pendant la saisie.
    let lum = (color & 0xFF) * 3 + ((color >> 8) & 0xFF) * 6 + ((color >> 16) & 0xFF);
    let bg = if lum > 1200 { 0x00202020 } else { 0x00F5F5F5 };
    let brush = CreateSolidBrush(bg);
    with(|st| {
        if let Mode::Edit(e) = &mut st.mode {
            e.text = Some(TextEdit { hwnd: edit, font, brush, at: p, height, color });
        }
    });
    SetFocus(edit);
}

/// Ferme la zone de saisie ; si `keep`, le texte devient une annotation.
unsafe fn end_text(hwnd: HWND, keep: bool) {
    let t = with(|st| match &mut st.mode {
        Mode::Edit(e) => e.text.take(),
        _ => None,
    })
    .flatten();
    let Some(t) = t else { return };
    let len = GetWindowTextLengthW(t.hwnd);
    let mut buf = vec![0u16; len as usize + 1];
    GetWindowTextW(t.hwnd, buf.as_mut_ptr(), buf.len() as i32);
    buf.truncate(len as usize);
    DestroyWindow(t.hwnd);
    DeleteObject(t.font);
    DeleteObject(t.brush);
    if keep && !buf.is_empty() {
        with(|st| {
            if let Mode::Edit(e) = &mut st.mode {
                // Petit décalage pour coller à la position du texte dans la zone de saisie.
                let shape = Shape::Text { at: (t.at.0, t.at.1 + t.height / 8), text: buf, color: t.color, height: t.height };
                e.shapes.push(shape);
                rerender(e);
            }
        });
    }
    SetFocus(hwnd);
    redraw(hwnd);
}

unsafe fn press(hwnd: HWND, b: Btn) {
    match b {
        Btn::Select => {
            with(|st| st.picking = true);
        }
        Btn::Tool(t) => {
            with(|st| {
                st.tool = t;
                st.picking = false;
                st.anchor = None;
            });
        }
        Btn::Color => {
            with(|st| st.palette_open = !st.palette_open);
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
        Mode::Edit(e) => Some(toolbar::layout(e.sel, st.w, st.h, st.scale)),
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
        BitBlt(b, p.left, p.top, p.right - p.left, p.bottom - p.top, st.dim.dc, p.left, p.top, SRCCOPY);
        let accent = CreateSolidBrush(ACCENT);

        let sel = match &st.mode {
            Mode::Select { anchor: Some(a) } => {
                let r = norm(*a, st.cur);
                BitBlt(b, r.left, r.top, r.right - r.left, r.bottom - r.top, st.bright.dc, r.left, r.top, SRCCOPY);
                Some(r)
            }
            Mode::Select { anchor: None } => {
                // Avant le clic : rappel des touches près du curseur (la loupe montre la position).
                let hint = if st.annotate {
                    "Glisse pour capturer · Échap : annuler"
                } else {
                    "Glisse pour capturer · Maj en relâchant : dessiner · Échap : annuler"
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
                        draw_hint(st, b, "Glisse pour capturer · 1 à 6 : dessiner · Entrée : tout l'écran · Échap : annuler");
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
                Some(r)
            }
        };

        // Loupe (pendant la sélection) : zoom ×8 autour du curseur + couleur du pixel.
        let loupe = matches!(st.mode, Mode::Select { .. }) || (st.studio && st.picking);
        if loupe && !toolbar_layout(st).is_some_and(|l| toolbar::contains(&l, st.cur.0, st.cur.1)) {
            draw_loupe(st, b);
        }

        if let Some(r) = sel {
            let mut f = RECT { left: r.left - 1, top: r.top - 1, right: r.right + 1, bottom: r.bottom + 1 };
            FrameRect(b, &f, accent);
            f = RECT { left: f.left - 1, top: f.top - 1, right: f.right + 1, bottom: f.bottom + 1 };
            FrameRect(b, &f, accent);

            // Étiquette "L × H" au-dessus de la sélection (ou dedans si pas la place).
            let label: Vec<u16> = format!(" {} × {} ", r.right - r.left, r.bottom - r.top).encode_utf16().collect();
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
            let look = toolbar::Look { tool: st.tool, color: current_color(st), hover: st.hover, can_undo, picking: st.studio && st.picking };
            toolbar::draw(b, &l, &look, st.scale);
        }
        draw_palette(st, b);

        RestoreDC(b, saved_clip);
        BitBlt(hdc, p.left, p.top, p.right - p.left, p.bottom - p.top, b, p.left, p.top, SRCCOPY);
    });
    EndPaint(hwnd, &ps);
}

/// Petit rappel des touches à côté du curseur.
unsafe fn draw_hint(st: &State, b: HDC, text: &str) {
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
    let full = &*st.full;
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
    let (pb, pg, pr) = if i + 2 < full.px.len() { (full.px[i], full.px[i + 1], full.px[i + 2]) } else { (0, 0, 0) };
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

unsafe fn on_lbutton_up(hwnd: HWND) {
    ReleaseCapture();
    // Studio : la zone tracée part tout de suite, dessins compris.
    let studio_pick = with(|st| st.studio && st.picking && matches!(st.mode, Mode::Edit(_))).unwrap_or(false);
    if studio_pick {
        end_text(hwnd, true);
        let img = with(|st| {
            let a = st.anchor.take()?;
            let r = norm(a, st.cur);
            if r.right - r.left <= 3 || r.bottom - r.top <= 3 {
                return None;
            }
            match &mut st.mode {
                Mode::Edit(e) => {
                    rerender(e);
                    Some(crop_comp(e, r))
                }
                _ => None,
            }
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
                Some(r) if r.right - r.left > 3 && r.bottom - r.top > 3 => Some(r),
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
                    rerender(e);
                }
            }
            None
        }
    })
    .flatten();
    if let Some(r) = to_edit {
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
    let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
    let selecting = with(|st| matches!(st.mode, Mode::Select { .. }) || (st.studio && st.picking)).unwrap_or(false);
    if key == b'S' as u16 && !ctrl && with(|st| st.studio).unwrap_or(false) {
        press(hwnd, Btn::Select);
        return;
    }
    if selecting && key == b'C' as u16 && !ctrl {
        // Pipette : couleur du pixel sous le curseur.
        with(|st| {
            let full = &*st.full;
            let (x, y) = st.cur;
            let i = ((y * full.w + x) * 4) as usize;
            if i + 2 < full.px.len() {
                let (b, g, r) = (full.px[i] as u32, full.px[i + 1] as u32, full.px[i + 2] as u32);
                st.picked = Some((r << 16) | (g << 8) | b);
                st.done = true;
            }
        });
        return;
    }
    match key {
        VK_ESCAPE if with(|st| st.palette_open).unwrap_or(false) => {
            with(|st| st.palette_open = false);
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
                with(|st| st.mode = Mode::Select { anchor: None });
                redraw(hwnd);
            } else {
                finish(None);
            }
            0
        }
        WM_MOUSEWHEEL => {
            // Molette : épaisseur du trait / taille du texte / taille des blocs de flou.
            let delta = ((wp >> 16) & 0xFFFF) as u16 as i16;
            with(|st| st.size = (st.size + if delta > 0 { 1 } else { -1 }).clamp(1, 20));
            redraw(hwnd);
            0
        }
        WM_KEYDOWN => {
            on_key(hwnd, wp as u16);
            0
        }
        WM_CTLCOLOREDIT => {
            let info = with(|st| match &st.mode {
                Mode::Edit(e) => e.text.as_ref().map(|t| (t.color, t.brush)),
                _ => None,
            })
            .flatten();
            if let Some((color, brush)) = info {
                let dc = wp as HDC;
                SetTextColor(dc, color);
                let mut lb: LOGBRUSH = std::mem::zeroed();
                GetObjectW(brush, std::mem::size_of::<LOGBRUSH>() as i32, &mut lb as *mut _ as _);
                SetBkColor(dc, lb.lbColor);
                return brush as LRESULT;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_CLOSE => {
            finish(None);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
