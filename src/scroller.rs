//! Capture défilante : fait défiler la zone choisie à la molette et assemble les images en une
//! seule, jusqu'à ce qu'on arrête (Échap, ✓, raccourci de capture) ou que la page soit finie.
//! Un cadre ambre entoure la zone, une petite barre montre la hauteur déjà capturée.

use crate::annotate::make_font;
use crate::capture::{bitmap_info, Image};
use crate::stitch::{Sig, Step, Stitcher};
use crate::util::{point_from_lparam, wide};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// lParam = Box<Option<Done>> (None : abandonnée ou impossible).
pub const WM_SCROLL_DONE: u32 = WM_APP + 10;

pub struct Done {
    pub image: Image,
    /// Rien n'a bougé : l'image est la seule partie visible.
    pub still: bool,
}

/// Limites : au-delà, l'image devient trop lourde à ouvrir et à envoyer.
const MAX_ROWS: usize = 30_000;
const MAX_BYTES: usize = 240 << 20;
/// Un cran de molette.
const NOTCH: i32 = WHEEL_DELTA as i32;

const ACCENT: u32 = 0x0042A9FC;
const ON_ACCENT: u32 = 0x000D141D;
const BG: u32 = 0x00141719; // CARD
const STROKE: u32 = 0x0025292D;
const HOVER: u32 = 0x00262B30;
const FG: u32 = 0x00EAEEF1; // TEXT
const MUTED: u32 = 0x00A3AAAF;

const RUN: u8 = 0;
const FINISH: u8 = 1;
const ABANDON: u8 = 2;

static RUNNING: AtomicBool = AtomicBool::new(false);
static ORDER: AtomicU8 = AtomicU8::new(RUN);
static PAUSED: AtomicBool = AtomicBool::new(false);
static ROWS: AtomicI32 = AtomicI32::new(0);
static BAR: AtomicIsize = AtomicIsize::new(0);
static FRAME: AtomicIsize = AtomicIsize::new(0);
static HOVERED: AtomicU8 = AtomicU8::new(RUN);

pub fn is_running() -> bool {
    RUNNING.load(Relaxed)
}

/// Arrête le défilement et garde ce qui est capturé.
pub fn finish() {
    let _ = ORDER.compare_exchange(RUN, FINISH, Relaxed, Relaxed);
}

/// Démarre sur le rectangle `r` (coordonnées écran). À appeler sur le fil principal.
pub fn start(main: HWND, r: RECT) {
    if RUNNING.swap(true, Relaxed) {
        return;
    }
    ORDER.store(RUN, Relaxed);
    PAUSED.store(false, Relaxed);
    HOVERED.store(RUN, Relaxed);
    ROWS.store(r.bottom - r.top, Relaxed);
    let center = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    unsafe {
        // La fenêtre visée passe devant : certaines apps ignorent la molette sans le focus.
        let root = GetAncestor(WindowFromPoint(center), GA_ROOT);
        if !root.is_null() {
            SetForegroundWindow(root);
        }
        SetCursorPos(center.x, center.y);
        FRAME.store(crate::recorder::frame_window(r, "ScreenAppScrollFrame", ACCENT) as isize, Relaxed);
        show_bar(r);
    }
    let main = main as isize;
    std::thread::spawn(move || {
        // Le temps que la sélection disparaisse de l'écran.
        std::thread::sleep(Duration::from_millis(200));
        let done = unsafe { run(r) }.filter(|_| ORDER.load(Relaxed) != ABANDON);
        let p = Box::into_raw(Box::new(done));
        unsafe {
            if PostMessageW(main as HWND, WM_SCROLL_DONE, 0, p as isize) == 0 {
                drop(Box::from_raw(p));
            }
        }
    });
}

/// Retire le cadre et la barre (fil principal, à la réception de WM_SCROLL_DONE).
pub fn close() {
    for w in [&FRAME, &BAR] {
        let h = w.swap(0, Relaxed);
        if h != 0 {
            unsafe { DestroyWindow(h as HWND) };
        }
    }
    RUNNING.store(false, Relaxed);
}

/// Lecture répétée d'une zone de l'écran, dans un seul bitmap réutilisé.
struct Grab {
    screen: HDC,
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    r: RECT,
}

impl Grab {
    unsafe fn new(r: RECT) -> Option<Grab> {
        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let bi = bitmap_info(r.right - r.left, r.top - r.bottom);
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let old = SelectObject(mem, bmp);
        let g = Grab { screen, mem, bmp, old, bits: bits as *mut u8, r };
        (!bits.is_null()).then_some(g)
    }

    unsafe fn read(&mut self) -> Option<(&[u8], Sig)> {
        let (w, h) = (self.r.right - self.r.left, self.r.bottom - self.r.top);
        if BitBlt(self.mem, 0, 0, w, h, self.screen, self.r.left, self.r.top, SRCCOPY) == 0 {
            return None;
        }
        GdiFlush();
        let px = std::slice::from_raw_parts(self.bits, (w * h * 4) as usize);
        Some((px, Sig::of(px, w as usize, h as usize)))
    }
}

impl Drop for Grab {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.mem);
            ReleaseDC(null_mut(), self.screen);
        }
    }
}

unsafe fn wheel(delta: i32) {
    let mut i: INPUT = std::mem::zeroed();
    i.r#type = INPUT_MOUSE;
    i.Anonymous.mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: delta as _, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: 0 };
    SendInput(1, &i, std::mem::size_of::<INPUT>() as i32);
}

/// Arrêt demandé ? Échap est lu ici aussi, au cas où le hook clavier n'a pas pu s'installer.
unsafe fn stopping() -> bool {
    if GetAsyncKeyState(VK_ESCAPE as i32) < 0 {
        finish();
    }
    ORDER.load(Relaxed) != RUN
}

/// La souris est-elle partie de la zone (vers la barre, par exemple) ? La molette irait ailleurs.
unsafe fn mouse_away(r: &RECT) -> bool {
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    let inside = p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom;
    !inside || WindowFromPoint(p) as isize == BAR.load(Relaxed)
}

fn refresh_bar() {
    let h = BAR.load(Relaxed);
    if h != 0 {
        unsafe { InvalidateRect(h as HWND, null(), 0) };
    }
}

/// Attend la fin de l'animation de défilement : la page a bougé, puis ne bouge plus.
unsafe fn settle(g: &mut Grab, before: &Sig) -> Option<()> {
    let t = Instant::now();
    let mut last = before.clone();
    let mut moved = false;
    loop {
        std::thread::sleep(Duration::from_millis(30));
        let (_, sig) = g.read()?;
        moved |= !sig.same(before);
        let quiet = sig.same(&last);
        let ms = t.elapsed().as_millis();
        if (moved && quiet) || (!moved && ms > 350) || ms > 1000 {
            return Some(());
        }
        last = sig;
    }
}

unsafe fn run(r: RECT) -> Option<Done> {
    let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
    let mut g = Grab::new(r)?;
    let mut st = Stitcher::new(g.read()?.0.to_vec(), w, h);
    let max_rows = MAX_ROWS.min(MAX_BYTES / (w * 4)).max(h);
    let mut delta = NOTCH; // rotation de la molette à chaque pas
    let mut idle = (0, 0); // pas sans mouvement, rotation totale pendant ce temps
    let mut lost = 0;
    let why = loop {
        if stopping() {
            break "arrêtée";
        }
        let away = mouse_away(&r);
        if PAUSED.swap(away, Relaxed) != away {
            refresh_bar();
        }
        if away {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        wheel(-delta);
        settle(&mut g, st.sig())?;
        let (px, sig) = g.read()?;
        match st.push(px, sig) {
            Step::Added(d) => {
                (idle, lost) = ((0, 0), 0);
                ROWS.store(st.height() as i32, Relaxed);
                refresh_bar();
                if st.height() >= max_rows {
                    break "hauteur maximale";
                }
                // Un peu moins d'une demi-zone par pas : rapide, avec assez de recouvrement.
                let want = (h as f32 * 0.45 * delta as f32 / d as f32) as i32;
                delta = if want >= NOTCH { (want / NOTCH).min(4) * NOTCH } else { want.max(NOTCH / 4) };
            }
            Step::Same => {
                idle = (idle.0 + 1, idle.1 + delta);
                if idle.0 >= 4 && idle.1 >= 3 * NOTCH {
                    break "fin de la page";
                }
            }
            Step::Lost => {
                // Trop loin, ou page encore en train de se dessiner : une nouvelle lecture,
                // puis retour en arrière et pas plus petit.
                std::thread::sleep(Duration::from_millis(300));
                let (px, sig) = g.read()?;
                if let Step::Added(_) = st.push(px, sig) {
                    ROWS.store(st.height() as i32, Relaxed);
                    refresh_bar();
                    continue;
                }
                lost += 1;
                if lost > 4 {
                    break "images sans recouvrement";
                }
                let far = g.read()?.1;
                wheel(delta);
                settle(&mut g, &far)?;
                delta = (delta / 2).max(NOTCH / 4);
            }
        }
    };
    let rows = st.height();
    crate::log::line(&format!("Capture défilante {why} : {w}x{rows}"));
    drop(g);
    Some(Done { still: rows == h, image: Image { x: r.left, y: r.top, w: w as i32, h: rows as i32, px: opaque(st.finish()) } })
}

/// GDI laisse l'alpha à 0.
fn opaque(mut px: Vec<u8>) -> Vec<u8> {
    for a in px.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    px
}

// ---------- Barre ----------

const BAR_W: f32 = 300.0;
const BAR_H: f32 = 50.0;

/// Place de la barre : sous la zone, sinon au-dessus, sinon dedans en bas.
unsafe fn show_bar(r: RECT) {
    let hinst = GetModuleHandleW(null());
    let class = wide("ScreenAppScrollBar");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(bar_proc),
        hInstance: hinst,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..std::mem::zeroed()
    };
    RegisterClassExW(&wc);
    // Créée sur le moniteur de la zone pour en prendre l'échelle.
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        class.as_ptr(),
        wide("ScreenApp").as_ptr(),
        WS_POPUP,
        r.left, r.top, 10, 10,
        null_mut(), null_mut(), hinst, null(),
    );
    if hwnd.is_null() {
        return;
    }
    let k = scale(hwnd);
    let (w, h, gap) = ((BAR_W * k) as i32, (BAR_H * k) as i32, (10.0 * k) as i32);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut mi);
    let m = mi.rcWork;
    let x = ((r.left + r.right - w) / 2).min(m.right - w).max(m.left);
    let y = if r.bottom + gap + h <= m.bottom {
        r.bottom + gap
    } else if r.top - gap - h >= m.top {
        r.top - gap - h
    } else {
        r.bottom.min(m.bottom) - gap - h
    };
    // Dans la zone, elle ne doit pas se retrouver sur l'image (Windows 10 2004 et plus récent).
    SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    let round = (8.0 * k) as i32;
    SetWindowRgn(hwnd, CreateRoundRectRgn(0, 0, w + 1, h + 1, round, round), 0);
    BAR.store(hwnd as isize, Relaxed);
    SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
}

unsafe fn scale(hwnd: HWND) -> f32 {
    GetDpiForWindow(hwnd).max(96) as f32 / 96.0
}

/// Boutons : ✓ garde l'image, ✕ abandonne.
fn buttons(k: f32) -> [(u8, RECT); 2] {
    let s = |v: f32| (v * k).round() as i32;
    let at = |x: f32| RECT { left: s(x), top: s(8.0), right: s(x + 34.0), bottom: s(42.0) };
    [(ABANDON, at(BAR_W - 80.0)), (FINISH, at(BAR_W - 42.0))]
}

fn hit(k: f32, p: (i32, i32)) -> u8 {
    buttons(k).iter().find(|(_, r)| p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom).map_or(RUN, |b| b.0)
}

unsafe fn text(dc: HDC, t: &str, r: RECT, size: i32, weight: u32, face: &str, color: u32, flags: u32) {
    let font = make_font(size, weight as i32, face);
    let of = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, color);
    let mut w = wide(t);
    let mut r = r;
    DrawTextW(dc, w.as_mut_ptr(), -1, &mut r, flags | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    SelectObject(dc, of);
    DeleteObject(font);
}

unsafe fn draw_bar(dc: HDC, k: f32) {
    let s = |v: f32| (v * k).round() as i32;
    let fill = |r: &RECT, c: u32| {
        let b = CreateSolidBrush(c);
        FillRect(dc, r, b);
        DeleteObject(b);
    };
    let (w, h) = (s(BAR_W), s(BAR_H));
    fill(&RECT { left: 0, top: 0, right: w, bottom: h }, BG);
    let pen = CreatePen(PS_SOLID, 1, STROKE);
    let (op, ob) = (SelectObject(dc, pen), SelectObject(dc, GetStockObject(NULL_BRUSH)));
    RoundRect(dc, 0, 0, w, h, s(8.0), s(8.0));
    SelectObject(dc, ob);
    SelectObject(dc, op);
    DeleteObject(pen);

    let paused = PAUSED.load(Relaxed);
    let title = crate::i18n::tr(if paused { "Défilement en pause" } else { "Défilement en cours" });
    let hint = crate::i18n::tr(if paused { "Remets la souris sur la zone" } else { "Échap ou ✓ pour terminer" });
    let right = s(BAR_W - 88.0);
    let px = format!("{} · {} px", title, ROWS.load(Relaxed));
    text(dc, &px, RECT { left: s(14.0), top: s(6.0), right, bottom: s(26.0) }, s(13.0), FW_SEMIBOLD, "Segoe UI", FG, DT_LEFT);
    text(dc, &hint, RECT { left: s(14.0), top: s(25.0), right, bottom: s(43.0) }, s(12.0), FW_NORMAL, "Segoe UI", MUTED, DT_LEFT);
    let hovered = HOVERED.load(Relaxed);
    for (id, r) in buttons(k) {
        if id == FINISH {
            fill(&r, ACCENT);
            text(dc, "\u{2713}", r, s(18.0), FW_NORMAL, "Segoe UI Symbol", ON_ACCENT, DT_CENTER);
        } else {
            if hovered == id {
                fill(&r, HOVER);
            }
            text(dc, "\u{2715}", r, s(16.0), FW_NORMAL, "Segoe UI Symbol", FG, DT_CENTER);
        }
    }
}

unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            // Dessin hors écran puis copie : le compteur change souvent, sans clignoter.
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetClientRect(hwnd, &mut r);
            let mem = CreateCompatibleDC(dc);
            let bmp = CreateCompatibleBitmap(dc, r.right, r.bottom);
            let old = SelectObject(mem, bmp);
            draw_bar(mem, scale(hwnd));
            BitBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            DeleteObject(bmp);
            DeleteDC(mem);
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            let over = hit(scale(hwnd), point_from_lparam(lp));
            if HOVERED.swap(over, Relaxed) != over {
                InvalidateRect(hwnd, null(), 0);
            }
            let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
            0
        }
        WM_MOUSELEAVE => {
            HOVERED.store(RUN, Relaxed);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONUP => {
            let order = hit(scale(hwnd), point_from_lparam(lp));
            if order != RUN {
                let _ = ORDER.compare_exchange(RUN, order, Relaxed, Relaxed);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Test automatique : la barre, dessinée dans une image (l'écran ne la montre pas aux captures).
pub fn test_bar(rows: i32, paused: bool) -> Option<Image> {
    let k = 2.0;
    let (w, h) = ((BAR_W * k) as i32, (BAR_H * k) as i32);
    ROWS.store(rows, Relaxed);
    PAUSED.store(paused, Relaxed);
    unsafe {
        let g = Grab::new(RECT { left: 0, top: 0, right: w, bottom: h })?;
        draw_bar(g.mem, k);
        GdiFlush();
        let px = std::slice::from_raw_parts(g.bits, (w * h * 4) as usize).to_vec();
        Some(Image { x: 0, y: 0, w, h, px: opaque(px) })
    }
}
