//! Sortie d'une capture : PNG sur disque + presse-papiers (formats DIB et PNG).

use crate::capture::Image;
use crate::util::wide;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Shell::*;

const CF_DIB: u32 = 8;

/// Dossier proposé par défaut : Images\Captures.
pub fn default_dir() -> PathBuf {
    let base = unsafe {
        let mut p: windows_sys::core::PWSTR = null_mut();
        let ok = SHGetKnownFolderPath(&FOLDERID_Pictures, 0, null_mut(), &mut p) == 0;
        let path = if ok && !p.is_null() {
            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
            Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))
        } else {
            None
        };
        if !p.is_null() {
            CoTaskMemFree(p as _);
        }
        path.map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
    };
    base.join("Captures")
}

pub fn file_name() -> String {
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "Capture_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn new_file_path(dir: &std::path::Path, base: &str) -> PathBuf {
    let _ = std::fs::create_dir_all(dir);
    let mut path = dir.join(format!("{base}.png"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}_{n}.png"));
        n += 1;
    }
    path
}

pub fn encode_png(img: &Image) -> Option<Vec<u8>> {
    let mut rgb = Vec::with_capacity((img.w * img.h * 3) as usize);
    for p in img.px.chunks_exact(4) {
        rgb.extend_from_slice(&[p[2], p[1], p[0]]);
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.w as u32, img.h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&rgb).ok()?;
    }
    Some(out)
}

unsafe fn global_from(bytes_len: usize, fill: impl FnOnce(&mut [u8])) -> HANDLE {
    let h = GlobalAlloc(GMEM_MOVEABLE, bytes_len);
    if h.is_null() {
        return null_mut();
    }
    let p = GlobalLock(h) as *mut u8;
    if p.is_null() {
        GlobalFree(h);
        return null_mut();
    }
    fill(std::slice::from_raw_parts_mut(p, bytes_len));
    GlobalUnlock(h);
    h
}

fn copy_to_clipboard(owner: HWND, img: &Image, png: Option<&[u8]>) -> bool {
    unsafe {
        // Le presse-papiers peut être verrouillé un instant par une autre app.
        let mut opened = false;
        for _ in 0..10 {
            if OpenClipboard(owner) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !opened {
            return false;
        }
        EmptyClipboard();

        // CF_DIB : en-tête + lignes de bas en haut (compris par toutes les apps).
        let hdr = std::mem::size_of::<BITMAPINFOHEADER>();
        let row = (img.w * 4) as usize;
        let dib = global_from(hdr + row * img.h as usize, |buf| {
            let bi = crate::capture::bitmap_info(img.w, img.h).bmiHeader;
            std::ptr::copy_nonoverlapping(&bi as *const _ as *const u8, buf.as_mut_ptr(), hdr);
            for y in 0..img.h as usize {
                let src = &img.px[y * row..(y + 1) * row];
                let dst_y = img.h as usize - 1 - y;
                buf[hdr + dst_y * row..hdr + (dst_y + 1) * row].copy_from_slice(src);
            }
        });
        let mut ok = !dib.is_null() && !SetClipboardData(CF_DIB, dib).is_null();

        // Format "PNG" : utilisé par les navigateurs, Discord, Office...
        if let Some(png) = png {
            let fmt = RegisterClipboardFormatW(wide("PNG").as_ptr());
            let h = global_from(png.len(), |buf| buf.copy_from_slice(png));
            if fmt != 0 && !h.is_null() {
                ok |= !SetClipboardData(fmt, h).is_null();
            }
        }
        CloseClipboard();
        ok
    }
}

/// Résultat d'une capture livrée.
pub struct Delivered {
    pub name: String,            // nom de base, sans extension
    pub png: Option<Vec<u8>>,    // image encodée (pour l'envoi en ligne)
    pub path: Option<PathBuf>,   // fichier enregistré, si demandé
    pub save_error: bool,
}

/// Copie la capture et l'enregistre dans `folder` si fourni.
pub fn deliver(owner: HWND, img: &Image, folder: Option<&str>) -> Delivered {
    let png = encode_png(img);
    copy_to_clipboard(owner, img, png.as_deref());
    let name = file_name();
    let mut path = None;
    let mut save_error = false;
    if let (Some(dir), Some(data)) = (folder, png.as_ref()) {
        let p = new_file_path(std::path::Path::new(dir), &name);
        if std::fs::write(&p, data).is_ok() {
            path = Some(p);
        } else {
            save_error = true;
        }
    }
    Delivered { name, png, path, save_error }
}

/// Met du texte (un lien) dans le presse-papiers.
pub fn copy_text(owner: HWND, text: &str) -> bool {
    unsafe {
        if OpenClipboard(owner) == 0 {
            return false;
        }
        EmptyClipboard();
        let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let h = global_from(w.len() * 2, |buf| {
            std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, buf.as_mut_ptr(), w.len() * 2)
        });
        let ok = !h.is_null() && !SetClipboardData(13 /* CF_UNICODETEXT */, h).is_null();
        CloseClipboard();
        ok
    }
}

/// Lit le texte du presse-papiers.
pub fn clipboard_text(owner: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(owner) == 0 {
            return None;
        }
        let h = GetClipboardData(13);
        let mut out = None;
        if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let len = (0..).take_while(|&i| *p.add(i) != 0).count();
                out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        out
    }
}
