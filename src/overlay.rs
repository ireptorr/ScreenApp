//! Sélection d'une zone sur l'écran figé.
//! Fenêtre plein écran (tous moniteurs) : image assombrie, zone sélectionnée en clair.
//! Clic-glisser pour sélectionner, Échap ou clic droit pour annuler.

use crate::capture::{bitmap_info, Image};
use crate::util::{point_from_lparam, wide};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

struct State {
    w: i32,
    h: i32,
    bright_dc: HDC,
    dim_dc: HDC,
    back_dc: HDC,
    objs: Vec<(HDC, HGDIOBJ, HGDIOBJ)>, // (dc, ancien objet, bitmap créé)
    anchor: Option<(i32, i32)>,
    cur: (i32, i32),
    done: bool,
    result: Option<RECT>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

const CLASS: &str = "CaptOverlay";

fn norm(a: (i32, i32), b: (i32, i32)) -> RECT {
    RECT { left: a.0.min(b.0), top: a.1.min(b.1), right: a.0.max(b.0) + 1, bottom: a.1.max(b.1) + 1 }
}

unsafe fn make_dc(screen: HDC, w: i32, h: i32, src: Option<&[u8]>) -> (HDC, HGDIOBJ, HGDIOBJ) {
    let dc = CreateCompatibleDC(screen);
    let bi = bitmap_info(w, -h);
    let mut bits: *mut core::ffi::c_void = null_mut();
    let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if let (Some(src), false) = (src, bits.is_null()) {
        std::ptr::copy_nonoverlapping(src.as_ptr(), bits as *mut u8, src.len());
    }
    let old = SelectObject(dc, bmp);
    (dc, old, bmp)
}

/// Affiche le sélecteur et renvoie la zone choisie (coordonnées de l'image), ou None.
pub fn select_region(img: &Image) -> Option<RECT> {
    unsafe {
        let hinst = GetModuleHandleW(null());
        let class = wide(CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_CROSS),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc); // échoue sans conséquence si déjà enregistrée

        let screen = GetDC(null_mut());
        let dim: Vec<u8> = img
            .px
            .chunks_exact(4)
            .flat_map(|p| [p[0] / 5 * 2, p[1] / 5 * 2, p[2] / 5 * 2, 255])
            .collect();
        let bright = make_dc(screen, img.w, img.h, Some(&img.px));
        let dimmed = make_dc(screen, img.w, img.h, Some(&dim));
        let back = make_dc(screen, img.w, img.h, None);
        ReleaseDC(null_mut(), screen);
        drop(dim);

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                w: img.w,
                h: img.h,
                bright_dc: bright.0,
                dim_dc: dimmed.0,
                back_dc: back.0,
                objs: vec![bright, dimmed, back],
                anchor: None,
                cur: (pt.x - img.x, pt.y - img.y),
                done: false,
                result: None,
            })
        });

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("Capt").as_ptr(),
            WS_POPUP,
            img.x,
            img.y,
            img.w,
            img.h,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            let mut msg: MSG = std::mem::zeroed();
            while !STATE.with(|s| s.borrow().as_ref().map_or(true, |st| st.done)) {
                if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                    // WM_QUIT : on le remet pour la boucle principale.
                    PostQuitMessage(msg.wParam as i32);
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            DestroyWindow(hwnd);
        }

        let st = STATE.with(|s| s.borrow_mut().take())?;
        for (dc, old, bmp) in st.objs {
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
        }
        st.result
    }
}

unsafe fn finish(result: Option<RECT>) {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.done = true;
            st.result = result;
        }
    });
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    STATE.with(|s| {
        let s = s.borrow();
        let Some(st) = s.as_ref() else { return };
        let b = st.back_dc;
        BitBlt(b, 0, 0, st.w, st.h, st.dim_dc, 0, 0, SRCCOPY);

        let accent = CreateSolidBrush(0x00EB6325); // bleu (BGR)
        if let Some(a) = st.anchor {
            let r = norm(a, st.cur);
            BitBlt(b, r.left, r.top, r.right - r.left, r.bottom - r.top, st.bright_dc, r.left, r.top, SRCCOPY);
            let mut f = r;
            FrameRect(b, &f, accent);
            f.left -= 1;
            f.top -= 1;
            f.right += 1;
            f.bottom += 1;
            FrameRect(b, &f, accent);

            // Étiquette "L × H" au-dessus (ou dans) la sélection.
            let label: Vec<u16> =
                format!(" {} × {} ", r.right - r.left, r.bottom - r.top).encode_utf16().collect();
            let font = SelectObject(b, GetStockObject(DEFAULT_GUI_FONT));
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(b, label.as_ptr(), label.len() as i32, &mut sz);
            let ly = if r.top - sz.cy - 4 >= 0 { r.top - sz.cy - 4 } else { r.top + 4 };
            let lx = r.left.min(st.w - sz.cx).max(0);
            let bg = RECT { left: lx, top: ly, right: lx + sz.cx, bottom: ly + sz.cy };
            FillRect(b, &bg, accent);
            SetBkMode(b, TRANSPARENT as _);
            SetTextColor(b, 0x00FFFFFF);
            TextOutW(b, lx, ly, label.as_ptr(), label.len() as i32);
            SelectObject(b, font);
        } else {
            // Avant le clic : réticule sur toute la largeur/hauteur.
            let (x, y) = st.cur;
            let h = RECT { left: 0, top: y, right: st.w, bottom: y + 1 };
            let v = RECT { left: x, top: 0, right: x + 1, bottom: st.h };
            FillRect(b, &h, accent);
            FillRect(b, &v, accent);
        }
        DeleteObject(accent);

        let p = ps.rcPaint;
        BitBlt(hdc, p.left, p.top, p.right - p.left, p.bottom - p.top, b, p.left, p.top, SRCCOPY);
    });
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let p = point_from_lparam(lp);
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.cur = (p.0.clamp(0, st.w - 1), p.1.clamp(0, st.h - 1));
                }
            });
            // Tout redessiner reste simple et rapide (simples BitBlt en mémoire).
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            let p = point_from_lparam(lp);
            SetCapture(hwnd);
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.anchor = Some(p);
                    st.cur = p;
                }
            });
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            let r = STATE.with(|s| {
                let s = s.borrow();
                let st = s.as_ref()?;
                Some(norm(st.anchor?, st.cur))
            });
            match r {
                // Un simple clic sans glisser : on laisse l'utilisateur recommencer.
                Some(r) if r.right - r.left > 2 && r.bottom - r.top > 2 => finish(Some(r)),
                _ => {
                    STATE.with(|s| {
                        if let Some(st) = s.borrow_mut().as_mut() {
                            st.anchor = None;
                        }
                    });
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_RBUTTONUP => {
            finish(None);
            0
        }
        WM_KEYDOWN if wp as u16 == VK_ESCAPE => {
            finish(None);
            0
        }
        WM_KILLFOCUS | WM_CLOSE => {
            finish(None);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
