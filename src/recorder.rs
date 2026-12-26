//! Enregistrement d'une zone en GIF animé.
//! Un thread capture la zone ~15 fois par seconde, un autre encode au fil de l'eau :
//! la mémoire reste faible même pour un enregistrement de plusieurs secondes.
//! Un cadre rouge (fenêtre transparente aux clics) montre la zone enregistrée.

use crate::capture::bitmap_info;
use crate::util::wide;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::Arc;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_GIF_DONE: u32 = WM_APP + 6; // lParam = Box<Result<(Vec<u8>, f32 secondes), String>>
const FPS: u64 = 15;
const MAX_SECONDS: u64 = 30;

static STOP: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
static FRAME_WND: AtomicIsize = AtomicIsize::new(0);

pub fn is_running() -> bool {
    RUNNING.load(Relaxed)
}

pub fn stop() {
    STOP.store(true, Relaxed);
}

/// Démarre l'enregistrement du rectangle `r` (coordonnées écran).
pub fn start(main: HWND, r: RECT) {
    if RUNNING.swap(true, Relaxed) {
        return;
    }
    STOP.store(false, Relaxed);
    FRAME_WND.store(unsafe { frame_window(r, "ScreenAppRecFrame", 0x004444EF) } as isize, Relaxed);
    let main = main as isize;
    let (w, h) = ((r.right - r.left).max(2) & !1, (r.bottom - r.top).max(2) & !1);
    let (tx, rx) = std::sync::mpsc::sync_channel::<(Vec<u8>, u16)>(8);
    let failed = Arc::new(AtomicBool::new(false));

    // Encodeur.
    let enc = std::thread::spawn(move || -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        {
            let mut e = gif::Encoder::new(&mut out, w as u16, h as u16, &[]).map_err(|e| e.to_string())?;
            let _ = e.set_repeat(gif::Repeat::Infinite);
            for (mut rgba, delay) in rx {
                let mut f = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut rgba, 10);
                f.delay = delay;
                e.write_frame(&f).map_err(|e| e.to_string())?;
            }
        }
        Ok(out)
    });

    // Capture.
    let failed2 = failed.clone();
    std::thread::spawn(move || unsafe {
        let start = std::time::Instant::now();
        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let bi = bitmap_info(w, -h);
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let old = SelectObject(mem, bmp);
        let period = std::time::Duration::from_millis(1000 / FPS);
        let mut last = std::time::Instant::now();
        let mut pending: Option<Vec<u8>> = None;
        while !STOP.load(Relaxed) && start.elapsed().as_secs() < MAX_SECONDS && !bits.is_null() {
            let t = std::time::Instant::now();
            if BitBlt(mem, 0, 0, w, h, screen, r.left, r.top, SRCCOPY) == 0 {
                failed2.store(true, Relaxed);
                break;
            }
            let src = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
            let mut rgba = Vec::with_capacity(src.len());
            for p in src.chunks_exact(4) {
                rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
            }
            // La durée réelle de chaque image sert de délai (en centièmes de seconde).
            if let Some(prev) = pending.take() {
                let d = ((t - last).as_millis() / 10).max(2) as u16;
                if tx.send((prev, d)).is_err() {
                    break;
                }
            }
            last = t;
            pending = Some(rgba);
            let spent = t.elapsed();
            if spent < period {
                std::thread::sleep(period - spent);
            }
        }
        if let Some(prev) = pending.take() {
            let d = ((std::time::Instant::now() - last).as_millis() / 10).max(2) as u16;
            let _ = tx.send((prev, d));
        }
        drop(tx);
        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
        let secs = start.elapsed().as_secs_f32();
        let result = match enc.join() {
            Ok(Ok(data)) if !failed2.load(Relaxed) => Ok((data, secs)),
            Ok(Err(e)) => Err(e),
            _ => Err("capture de la zone impossible".into()),
        };
        RUNNING.store(false, Relaxed);
        let p = Box::into_raw(Box::new(result));
        if PostMessageW(main as HWND, WM_GIF_DONE, 0, p as isize) == 0 {
            drop(Box::from_raw(p));
        }
    });
    let _ = failed;
}

/// Cadre autour de la zone : fenêtre colorée dont le centre est découpé (et ignorée par la souris).
/// Une classe par couleur : Windows garde celle de la première fenêtre.
pub unsafe fn frame_window(r: RECT, class: &str, color: u32) -> HWND {
    let hinst = GetModuleHandleW(null());
    let class = wide(class);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(DefWindowProcW),
        hInstance: hinst,
        hbrBackground: CreateSolidBrush(color),
        lpszClassName: class.as_ptr(),
        ..std::mem::zeroed()
    };
    RegisterClassExW(&wc);
    let b = 3;
    let (x, y, w, h) = (r.left - b, r.top - b, r.right - r.left + 2 * b, r.bottom - r.top + 2 * b);
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE,
        class.as_ptr(),
        wide("ScreenApp").as_ptr(),
        WS_POPUP,
        x, y, w, h,
        null_mut(), null_mut(), hinst, null(),
    );
    if hwnd.is_null() {
        return hwnd;
    }
    SetLayeredWindowAttributes(hwnd, 0, 230, LWA_ALPHA);
    let outer = CreateRectRgn(0, 0, w, h);
    let inner = CreateRectRgn(b, b, w - b, h - b);
    CombineRgn(outer, outer, inner, RGN_DIFF);
    DeleteObject(inner);
    SetWindowRgn(hwnd, outer, 1); // la fenêtre devient propriétaire de la région
    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    hwnd
}

/// Retire le cadre (appelé sur le thread principal à la fin).
pub fn hide_frame() {
    let h = FRAME_WND.swap(0, Relaxed);
    if h != 0 {
        unsafe { DestroyWindow(h as HWND) };
    }
}
