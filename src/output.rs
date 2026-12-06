//! Sortie d'une capture : PNG sur disque + presse-papiers (formats DIB et PNG).

use crate::capture::Image;
use crate::config::Format;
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

/// Sous-dossier du mois en cours (« 12-2026 ») dans le dossier des captures.
pub fn month_dir(base: &std::path::Path) -> PathBuf {
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    base.join(format!("{:02}-{:04}", t.wMonth, t.wYear))
}

pub fn file_name() -> String {
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "Capture_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn new_file_path(dir: &std::path::Path, base: &str, ext: &str) -> PathBuf {
    let _ = std::fs::create_dir_all(dir);
    let mut path = dir.join(format!("{base}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}_{n}.{ext}"));
        n += 1;
    }
    path
}

fn encode_jpg(img: &Image, quality: u8) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut out, quality);
    enc.encode(&img.px, img.w as u16, img.h as u16, jpeg_encoder::ColorType::Bgra).ok()?;
    Some(out)
}

fn encode_bmp(img: &Image) -> Vec<u8> {
    let hdr = std::mem::size_of::<BITMAPINFOHEADER>();
    let row = (img.w * 4) as usize;
    let size = 14 + hdr + row * img.h as usize;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((14 + hdr) as u32).to_le_bytes());
    let bi = crate::capture::bitmap_info(img.w, img.h).bmiHeader;
    out.extend_from_slice(unsafe { std::slice::from_raw_parts(&bi as *const _ as *const u8, hdr) });
    for y in (0..img.h as usize).rev() {
        out.extend_from_slice(&img.px[y * row..(y + 1) * row]);
    }
    out
}

/// Encode l'image dans le format choisi.
pub fn encode(img: &Image, format: Format, quality: u8) -> Option<Vec<u8>> {
    match format {
        Format::Png => encode_png(img),
        Format::Jpg => encode_jpg(img, quality),
        Format::Bmp => Some(encode_bmp(img)),
    }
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
    pub name: String,            // nom du fichier, avec extension
    pub data: Option<Vec<u8>>,   // image encodée (pour l'envoi en ligne)
    pub path: Option<PathBuf>,   // fichier enregistré, si demandé
    pub save_error: bool,
}

/// Copie la capture et l'enregistre dans `folder` si fourni.
pub fn deliver(owner: HWND, img: &Image, folder: Option<&str>, format: Format, quality: u8) -> Delivered {
    let data = encode(img, format, quality);
    let png_for_clip = if format == Format::Png { data.as_deref() } else { None };
    copy_to_clipboard(owner, img, png_for_clip);
    let name = format!("{}.{}", file_name(), format.ext());
    let mut path = None;
    let mut save_error = false;
    if let (Some(dir), Some(bytes)) = (folder, data.as_ref()) {
        let stem = name.rsplit_once('.').map(|(a, _)| a).unwrap_or(&name);
        let p = new_file_path(&month_dir(std::path::Path::new(dir)), stem, format.ext());
        if std::fs::write(&p, bytes).is_ok() {
            path = Some(p);
        } else {
            save_error = true;
        }
    }
    Delivered { name, data, path, save_error }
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

/// Met un fichier dans le presse-papiers (coller dans Discord, l'Explorateur…).
pub fn copy_file(owner: HWND, path: &std::path::Path) -> bool {
    unsafe {
        if OpenClipboard(owner) == 0 {
            return false;
        }
        EmptyClipboard();
        // DROPFILES (20 octets) + chemin UTF-16 + double zéro final.
        let w: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0, 0]).collect();
        let size = 20 + w.len() * 2;
        let h = global_from(size, |buf| {
            buf[..20].fill(0);
            buf[0..4].copy_from_slice(&20u32.to_le_bytes()); // pFiles
            buf[16..20].copy_from_slice(&1u32.to_le_bytes()); // fWide
            std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, buf[20..].as_mut_ptr(), w.len() * 2);
        });
        let ok = !h.is_null() && !SetClipboardData(15 /* CF_HDROP */, h).is_null();
        CloseClipboard();
        ok
    }
}

/// Ouvre n'importe quelle image (PNG, JPG, BMP, GIF, WebP…) via WIC, en BGRA opaque.
pub fn load_image(path: &std::path::Path) -> Option<Image> {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let w = crate::util::wide(&path.to_string_lossy());
        let dec = f
            .CreateDecoderFromFilename(PCWSTR(w.as_ptr()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let (mut iw, mut ih) = (0u32, 0u32);
        conv.GetSize(&mut iw, &mut ih).ok()?;
        let mut px = vec![0u8; (iw * ih * 4) as usize];
        conv.CopyPixels(std::ptr::null(), iw * 4, &mut px).ok()?;
        // Transparence éventuelle posée sur du blanc.
        for p in px.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * a + 255 * (255 - a)) / 255) as u8;
                }
                p[3] = 255;
            }
        }
        Some(Image { x: 0, y: 0, w: iw as i32, h: ih as i32, px })
    }
}

/// Copie une image (avec sa version PNG) dans le presse-papiers.
pub fn copy_image(owner: HWND, img: &Image) -> bool {
    let png = encode_png(img);
    copy_to_clipboard(owner, img, png.as_deref())
}
