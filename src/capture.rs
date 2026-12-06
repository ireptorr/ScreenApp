//! Capture de l'écran virtuel (tous les moniteurs) dans un tampon BGRA.

use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Image en mémoire, pixels BGRA de haut en bas.
#[derive(Clone)]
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
        crop_px(&self.px, (self.x, self.y, self.w, self.h), x, y, w, h)
    }

    /// Copie réduite qui tient dans `max_w` × `max_h` (jamais agrandie), moyenne de quelques échantillons
    /// par pixel : rapide même sur une capture de plusieurs écrans.
    pub fn fit(&self, max_w: i32, max_h: i32) -> Image {
        let k = (max_w as f32 / self.w.max(1) as f32).min(max_h as f32 / self.h.max(1) as f32).min(1.0);
        let (tw, th) = (((self.w as f32 * k).round() as i32).max(1), ((self.h as f32 * k).round() as i32).max(1));
        if self.w <= 0 || self.h <= 0 || (tw == self.w && th == self.h) {
            return self.clone();
        }
        let mut px = vec![0u8; (tw * th * 4) as usize];
        for ty in 0..th {
            let (y0, y1) = (ty * self.h / th, ((ty + 1) * self.h / th).max(ty * self.h / th + 1));
            for tx in 0..tw {
                let (x0, x1) = (tx * self.w / tw, ((tx + 1) * self.w / tw).max(tx * self.w / tw + 1));
                // Au plus 4 × 4 échantillons par pixel.
                let (sy, sx) = (((y1 - y0) / 4).max(1), ((x1 - x0) / 4).max(1));
                let mut acc = [0u32; 3];
                let mut n = 0u32;
                let mut y = y0;
                while y < y1 {
                    let mut x = x0;
                    while x < x1 {
                        let i = ((y * self.w + x) * 4) as usize;
                        acc[0] += self.px[i] as u32;
                        acc[1] += self.px[i + 1] as u32;
                        acc[2] += self.px[i + 2] as u32;
                        n += 1;
                        x += sx;
                    }
                    y += sy;
                }
                let o = ((ty * tw + tx) * 4) as usize;
                px[o] = (acc[0] / n) as u8;
                px[o + 1] = (acc[1] / n) as u8;
                px[o + 2] = (acc[2] / n) as u8;
                px[o + 3] = 255;
            }
        }
        Image { x: 0, y: 0, w: tw, h: th, px }
    }
}

/// Extrait un rectangle de pixels BGRA `px` (image placée en `at` = x, y, largeur, hauteur).
pub fn crop_px(px: &[u8], at: (i32, i32, i32, i32), x: i32, y: i32, w: i32, h: i32) -> Image {
    let (ox, oy, iw, ih) = at;
    let x = x.clamp(0, iw);
    let y = y.clamp(0, ih);
    let w = w.min(iw - x).max(0);
    let h = h.min(ih - y).max(0);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y + h {
        let start = ((row * iw + x) * 4) as usize;
        out.extend_from_slice(&px[start..start + (w * 4) as usize]);
    }
    Image { x: ox + x, y: oy + y, w, h, px: out }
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
pub fn grab_virtual_screen(with_cursor: bool, hide_icons: bool) -> Option<Image> {
    let icons = if hide_icons { desktop_icons() } else { null_mut() };
    if !icons.is_null() {
        unsafe {
            ShowWindow(icons, SW_HIDE);
            // Laisser le temps au bureau d'être recomposé sans les icônes.
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
    }
    let img = grab_inner();
    if !icons.is_null() {
        unsafe { ShowWindow(icons, SW_SHOW) };
    }
    let mut img = img?;
    if with_cursor {
        draw_cursor(&mut img);
    }
    Some(img)
}

/// Fenêtre de la liste des icônes du bureau (sous Progman ou un WorkerW).
fn desktop_icons() -> HWND {
    use crate::util::wide;
    unsafe {
        let defview_class = wide("SHELLDLL_DefView");
        let list_class = wide("SysListView32");
        let mut defview = FindWindowExW(FindWindowW(wide("Progman").as_ptr(), null()), null_mut(), defview_class.as_ptr(), null());
        if defview.is_null() {
            // Avec un fond d'écran animé / diaporama, la vue est sous un WorkerW.
            let mut w = FindWindowExW(null_mut(), null_mut(), wide("WorkerW").as_ptr(), null());
            while !w.is_null() && defview.is_null() {
                defview = FindWindowExW(w, null_mut(), defview_class.as_ptr(), null());
                w = FindWindowExW(null_mut(), w, wide("WorkerW").as_ptr(), null());
            }
        }
        if defview.is_null() {
            return null_mut();
        }
        let list = FindWindowExW(defview, null_mut(), list_class.as_ptr(), null());
        if list.is_null() || IsWindowVisible(list) == 0 {
            null_mut()
        } else {
            list
        }
    }
}

/// Dessine le curseur de la souris sur l'image, à sa position actuelle.
fn draw_cursor(img: &mut Image) {
    unsafe {
        let mut ci: CURSORINFO = std::mem::zeroed();
        ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
        if GetCursorInfo(&mut ci) == 0 || ci.flags & CURSOR_SHOWING == 0 || ci.hCursor.is_null() {
            return;
        }
        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(ci.hCursor as HICON, &mut ii) == 0 {
            return;
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor);
        }
        let size = 64;
        let x = ci.ptScreenPos.x - ii.xHotspot as i32 - img.x;
        let y = ci.ptScreenPos.y - ii.yHotspot as i32 - img.y;
        // On dessine sur une petite copie de la zone, puis on la recolle.
        let patch = img.crop(x, y, size, size);
        if patch.w <= 0 || patch.h <= 0 {
            return;
        }
        let (px0, py0) = (patch.x - img.x, patch.y - img.y);
        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let bi = bitmap_info(patch.w, -patch.h);
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !bmp.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(patch.px.as_ptr(), bits as *mut u8, patch.px.len());
            let old = SelectObject(mem, bmp);
            DrawIconEx(mem, x - px0, y - py0, ci.hCursor as HICON, 0, 0, 0, null_mut(), DI_NORMAL);
            GdiFlush();
            let mut out = std::slice::from_raw_parts(bits as *const u8, patch.px.len()).to_vec();
            for a in out.iter_mut().skip(3).step_by(4) {
                *a = 255;
            }
            paste(img, px0, py0, patch.w, patch.h, &out);
            SelectObject(mem, old);
            DeleteObject(bmp);
        }
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
    }
}

fn grab_inner() -> Option<Image> {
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
