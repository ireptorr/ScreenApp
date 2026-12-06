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

/// Dossier des captures : Images\Captures (créé au besoin).
pub fn captures_dir() -> PathBuf {
    let mut dir = unsafe {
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
    dir.push("Captures");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn new_file_path() -> PathBuf {
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    let base = format!(
        "Capture_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    );
    let dir = captures_dir();
    let mut path = dir.join(format!("{base}.png"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}_{n}.png"));
        n += 1;
    }
    path
}

fn encode_png(img: &Image) -> Option<Vec<u8>> {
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

/// Enregistre la capture et la copie. Renvoie le chemin du fichier si l'enregistrement a marché.
pub fn deliver(owner: HWND, img: &Image) -> Option<PathBuf> {
    let png = encode_png(img);
    copy_to_clipboard(owner, img, png.as_deref());
    let png = png?;
    let path = new_file_path();
    std::fs::write(&path, png).ok()?;
    Some(path)
}
