//! Historique des dernières captures et liens (%APPDATA%\ScreenApp\history.txt).
//! Une ligne par élément : date \t type \t chemin \t lien \t miniature. Les 60 plus récents sont gardés.
//! Les miniatures (PNG de 160 × 100 max.) sont dans %APPDATA%\ScreenApp\thumbs.

#[derive(Clone)]
pub struct Entry {
    pub when: String,
    pub kind: String,
    pub path: String,
    pub link: String,
    pub thumb: String, // nom du fichier dans thumbs\ (vide s'il n'y en a pas)
}

fn file() -> std::path::PathBuf {
    crate::config::data_dir().join("history.txt")
}

pub fn load() -> Vec<Entry> {
    let text = std::fs::read_to_string(file()).unwrap_or_default();
    let mut v: Vec<Entry> = text
        .lines()
        .filter_map(|l| {
            let mut it = l.split('\t');
            Some(Entry {
                when: it.next()?.to_string(),
                kind: it.next()?.to_string(),
                path: it.next().unwrap_or("").to_string(),
                link: it.next().unwrap_or("").to_string(),
                thumb: it.next().unwrap_or("").to_string(),
            })
        })
        .collect();
    v.reverse(); // plus récent d'abord
    v
}

pub fn thumbs_dir() -> std::path::PathBuf {
    crate::config::data_dir().join("thumbs")
}

fn save(mut v: Vec<Entry>) {
    for old in v.iter().skip(60) {
        if !old.thumb.is_empty() {
            let _ = std::fs::remove_file(thumbs_dir().join(&old.thumb));
        }
    }
    v.truncate(60);
    v.reverse();
    let text: String = v.iter().map(|e| format!("{}\t{}\t{}\t{}\t{}\n", e.when, e.kind, e.path, e.link, e.thumb)).collect();
    let _ = std::fs::create_dir_all(crate::config::data_dir());
    let _ = std::fs::write(file(), text);
}

fn now() -> String {
    let n = crate::output::file_name(); // Capture_AAAA-MM-JJ_HH-MM-SS
    let d = &n[8..];
    format!("{}/{}/{} {}:{}", &d[8..10], &d[5..7], &d[0..4], &d[11..13], &d[14..16])
}

/// Ajoute un élément ; `kind` : « Zone », « Écran », « Fenêtre », « GIF », « Fichier », « Texte ».
pub fn add(kind: &str, path: &str, link: &str, img: Option<&crate::capture::Image>) {
    let thumb = img.and_then(make_thumb).unwrap_or_default();
    let mut v = load();
    v.insert(0, Entry { when: now(), kind: kind.into(), path: path.into(), link: link.into(), thumb });
    save(v);
}

/// Réduit l'image (moyenne par blocs) et l'enregistre ; renvoie le nom du fichier.
/// Après une retouche : remplace la miniature existante.
pub fn refresh_thumb(name: &str, img: &crate::capture::Image) {
    if let Some(new) = make_thumb(img) {
        let _ = std::fs::rename(thumbs_dir().join(&new), thumbs_dir().join(name));
    }
}

fn make_thumb(img: &crate::capture::Image) -> Option<String> {
    if img.w <= 0 || img.h <= 0 {
        return None;
    }
    let k = (160.0 / img.w as f32).min(100.0 / img.h as f32).min(1.0);
    let (tw, th) = (((img.w as f32 * k).round() as i32).max(1), ((img.h as f32 * k).round() as i32).max(1));
    let mut px = vec![0u8; (tw * th * 4) as usize];
    for ty in 0..th {
        let (y0, y1) = (ty * img.h / th, ((ty + 1) * img.h / th).max(ty * img.h / th + 1));
        for tx in 0..tw {
            let (x0, x1) = (tx * img.w / tw, ((tx + 1) * img.w / tw).max(tx * img.w / tw + 1));
            // Au plus 4 × 4 échantillons par pixel : rapide même sur de grandes captures.
            let (sy, sx) = (((y1 - y0) / 4).max(1), ((x1 - x0) / 4).max(1));
            let mut acc = [0u32; 3];
            let mut n = 0u32;
            let mut y = y0;
            while y < y1 {
                let mut x = x0;
                while x < x1 {
                    let i = ((y * img.w + x) * 4) as usize;
                    acc[0] += img.px[i] as u32;
                    acc[1] += img.px[i + 1] as u32;
                    acc[2] += img.px[i + 2] as u32;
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
    let small = crate::capture::Image { x: 0, y: 0, w: tw, h: th, px };
    let png = crate::output::encode_png(&small)?;
    let name = format!("{}.png", crate::output::file_name().replace("Capture_", ""));
    let name = unique(&name);
    let _ = std::fs::create_dir_all(thumbs_dir());
    std::fs::write(thumbs_dir().join(&name), png).ok()?;
    Some(name)
}

fn unique(name: &str) -> String {
    let mut n = name.to_string();
    let mut i = 2;
    while thumbs_dir().join(&n).exists() {
        n = name.replace(".png", &format!("_{i}.png"));
        i += 1;
    }
    n
}

/// Miniature d'un GIF : sa première image.
pub fn gif_first_frame(data: &[u8]) -> Option<crate::capture::Image> {
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let mut dec = opts.read_info(std::io::Cursor::new(data)).ok()?;
    let (w, h) = (dec.width() as i32, dec.height() as i32);
    let f = dec.read_next_frame().ok()??;
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..f.height as i32 {
        for x in 0..f.width as i32 {
            let (dx, dy) = (x + f.left as i32, y + f.top as i32);
            if dx >= w || dy >= h {
                continue;
            }
            let s = ((y * f.width as i32 + x) * 4) as usize;
            let d = ((dy * w + dx) * 4) as usize;
            px[d] = f.buffer[s + 2];
            px[d + 1] = f.buffer[s + 1];
            px[d + 2] = f.buffer[s];
            px[d + 3] = 255;
        }
    }
    Some(crate::capture::Image { x: 0, y: 0, w, h, px })
}

/// Pixels BGRA d'une miniature, pour l'affichage.
pub fn load_thumb(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let file = std::fs::File::open(thumbs_dir().join(name)).ok()?;
    let mut r = png::Decoder::new(std::io::BufReader::new(file)).read_info().ok()?;
    let mut buf = vec![0u8; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let ch = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        _ => return None,
    };
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for p in buf[..(w * h) as usize * ch].chunks_exact(ch) {
        out.extend_from_slice(&[p[2], p[1], p[0], 255]);
    }
    Some((w, h, out))
}

/// Complète le dernier élément portant ce chemin (ou ce nom) avec le lien obtenu.
pub fn set_link(name: &str, link: &str) {
    let mut v = load();
    if let Some(e) = v.iter_mut().find(|e| e.link.is_empty() && (e.path.ends_with(name) || e.path == name)) {
        e.link = link.into();
    } else {
        v.insert(0, Entry { when: now(), kind: "Envoi".into(), path: name.into(), link: link.into(), thumb: String::new() });
    }
    save(v);
}

/// Retire l'entrée n° i (ordre de `load`, plus récente d'abord) et sa miniature.
pub fn remove(i: usize) -> Option<Entry> {
    let mut v = load();
    if i >= v.len() {
        return None;
    }
    let e = v.remove(i);
    if !e.thumb.is_empty() {
        let _ = std::fs::remove_file(thumbs_dir().join(&e.thumb));
    }
    save(v);
    Some(e)
}

/// Envoie un fichier à la corbeille (récupérable), sans fenêtre de confirmation.
pub fn recycle(path: &str) -> bool {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    if path.is_empty() || !std::path::Path::new(path).exists() {
        return true;
    }
    let mut from: Vec<u16> = path.encode_utf16().collect();
    from.push(0);
    from.push(0); // liste terminée par deux zéros
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16;
    unsafe { SHFileOperationW(&mut op) == 0 }
}

pub fn clear() {
    let _ = std::fs::remove_file(file());
    let _ = std::fs::remove_dir_all(thumbs_dir());
}

/// Miniature de n'importe quel fichier (vidéo, PDF, image…) telle que l'Explorateur l'affiche.
pub fn shell_thumb(path: &str) -> Option<crate::capture::Image> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let w = crate::util::wide(path);
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()?;
        let bmp = f.GetImage(SIZE { cx: 160, cy: 100 }, SIIGBF_RESIZETOFIT).ok()?;
        let mut bm = BITMAP::default();
        GetObjectW(bmp, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as _));
        let (bw, bh) = (bm.bmWidth, bm.bmHeight);
        if bw <= 0 || bh <= 0 {
            let _ = DeleteObject(bmp);
            return None;
        }
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = bw;
        bi.bmiHeader.biHeight = -bh;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut px = vec![0u8; (bw * bh * 4) as usize];
        let dc = GetDC(None);
        GetDIBits(dc, bmp, 0, bh as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bmp);
        // Fond graphite derrière les icônes transparentes.
        for p in px.chunks_exact_mut(4) {
            let a = p[3] as u32;
            for (i, bg) in [0x0Du32, 0x0B, 0x09].iter().enumerate() {
                p[i] = ((p[i] as u32 * a + bg * (255 - a)) / 255) as u8;
            }
            p[3] = 255;
        }
        Some(crate::capture::Image { x: 0, y: 0, w: bw, h: bh, px })
    }
}
