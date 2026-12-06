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
/// DXGI d'abord (fonctionne par-dessus les jeux), GDI pour ce que DXGI n'a pas pu lire.
pub fn grab_virtual_screen() -> Option<Image> {
    let (x, y, w, h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut img = Image { x, y, w, h, px: vec![0u8; (w as usize) * (h as usize) * 4] };
    for a in img.px.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    let (shots, failed) = crate::dxgi::grab_outputs();
    if shots.is_empty() {
        gdi_blit(&mut img, x, y, w, h)?;
        return Some(img);
    }
    for s in &shots {
        paste(&mut img, s.rect.left - x, s.rect.top - y, s.w, s.h, &s.px);
    }
    drop(shots);
    for r in failed {
        let _ = gdi_blit(&mut img, r.left, r.top, r.right - r.left, r.bottom - r.top);
    }
    Some(img)
}

/// Copie un bloc BGRA dans l'image, en coupant ce qui dépasse.
fn paste(img: &mut Image, ox: i32, oy: i32, w: i32, h: i32, px: &[u8]) {
    for row in 0..h {
        let ty = oy + row;
        if ty < 0 || ty >= img.h {
            continue;
        }
        let x0 = ox.max(0);
        let x1 = (ox + w).min(img.w);
        if x0 >= x1 {
            return;
        }
        let src = ((row * w + (x0 - ox)) * 4) as usize;
        let dst = ((ty * img.w + x0) * 4) as usize;
        let n = ((x1 - x0) * 4) as usize;
        img.px[dst..dst + n].copy_from_slice(&px[src..src + n]);
    }
}

/// Capture GDI classique d'un rectangle du bureau (coordonnées écran) dans l'image.
fn gdi_blit(img: &mut Image, sx: i32, sy: i32, w: i32, h: i32) -> Option<()> {
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let bi = bitmap_info(w, -h);
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut ok = None;
        if !bmp.is_null() && !bits.is_null() {
            let old = SelectObject(mem, bmp);
            // CAPTUREBLT inclut les fenêtres en couches (menus, infobulles...).
            if BitBlt(mem, 0, 0, w, h, screen, sx, sy, SRCCOPY | CAPTUREBLT) != 0 {
                let mut px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
                for a in px.iter_mut().skip(3).step_by(4) {
                    *a = 255; // GDI laisse l'alpha à 0
                }
                paste(img, sx - img.x, sy - img.y, w, h, &px);
                ok = Some(());
            }
            SelectObject(mem, old);
            DeleteObject(bmp);
        }
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
        ok
    }
}
