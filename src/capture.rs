//! Capture de l'écran virtuel (tous les moniteurs) dans un tampon BGRA.

use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Image en mémoire, pixels BGRA de haut en bas.
pub struct Image {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub px: Vec<u8>,
}

impl Image {
    /// Extrait un rectangle (coordonnées relatives à l'image).
    pub fn crop(&self, x: i32, y: i32, w: i32, h: i32) -> Image {
        let x = x.clamp(0, self.w);
        let y = y.clamp(0, self.h);
        let w = w.min(self.w - x).max(0);
        let h = h.min(self.h - y).max(0);
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let start = ((row * self.w + x) * 4) as usize;
            px.extend_from_slice(&self.px[start..start + (w * 4) as usize]);
        }
        Image { x: self.x + x, y: self.y + y, w, h, px }
    }
}

pub fn bitmap_info(w: i32, h: i32) -> BITMAPINFO {
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = h; // négatif = de haut en bas
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    bi
}

/// Capture l'ensemble des écrans tel qu'affiché.
pub fn grab_virtual_screen() -> Option<Image> {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let bi = bitmap_info(w, -h);
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut result = None;
        if !bmp.is_null() && !bits.is_null() {
            let old = SelectObject(mem, bmp);
            // CAPTUREBLT inclut les fenêtres en couches (menus, infobulles...).
            if BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT) != 0 {
                let len = (w as usize) * (h as usize) * 4;
                let mut px = std::slice::from_raw_parts(bits as *const u8, len).to_vec();
                // GDI laisse l'alpha à 0 : on rend l'image opaque.
                for a in px.iter_mut().skip(3).step_by(4) {
                    *a = 255;
                }
                result = Some(Image { x, y, w, h, px });
            }
            SelectObject(mem, old);
            DeleteObject(bmp);
        }
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
        result
    }
}
