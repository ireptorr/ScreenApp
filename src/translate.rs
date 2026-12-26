//! Traduction d'une zone : le texte est lu par Windows (rien ne quitte le PC à cette étape),
//! traduit par Google Traduction (MyMemory s'il ne répond pas), puis redessiné à sa place.
//! Seul le texte lu part en ligne, jamais l'image.

use crate::annotate::make_font;
use crate::capture::{bitmap_info, Image};
use crate::json::{self, Json};
use crate::ocr::{self, Line};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;

pub const NO_TEXT: &str = "Aucun texte trouvé dans cette zone";
const OFFLINE: &str = "La traduction ne répond pas (connexion internet ?)";
const REFUSED: &str = "La traduction est saturée, réessaie dans quelques minutes";

/// Langues proposées : code, nom français, nom anglais.
pub const LANGS: [(&str, &str, &str); 13] = [
    ("fr", "Français", "French"),
    ("en", "Anglais", "English"),
    ("es", "Espagnol", "Spanish"),
    ("de", "Allemand", "German"),
    ("it", "Italien", "Italian"),
    ("pt", "Portugais", "Portuguese"),
    ("nl", "Néerlandais", "Dutch"),
    ("pl", "Polonais", "Polish"),
    ("tr", "Turc", "Turkish"),
    ("ru", "Russe", "Russian"),
    ("ja", "Japonais", "Japanese"),
    ("ko", "Coréen", "Korean"),
    ("zh-CN", "Chinois", "Chinese"),
];

/// Nom d'une langue dans celle de l'interface (code en capitales si elle n'est pas dans la liste).
pub fn lang_name(code: &str) -> String {
    match LANGS.iter().find(|l| base(l.0) == base(code)) {
        Some(l) if crate::i18n::is_en() => l.2.into(),
        Some(l) => l.1.into(),
        None => code.to_uppercase(),
    }
}

fn base(code: &str) -> &str {
    code.split('-').next().unwrap_or(code)
}

/// Langue de traduction : le réglage, sinon celle de l'app, sinon celle de Windows.
pub fn target() -> &'static str {
    let c = crate::config::get();
    let known = |code: &str| LANGS.iter().find(|l| l.0 == code).map(|l| l.0);
    known(&c.translate_to).or_else(|| known(&c.lang)).unwrap_or_else(|| {
        match unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3FF {
            0x0C => "fr",
            0x0A => "es",
            0x07 => "de",
            0x10 => "it",
            0x16 => "pt",
            0x13 => "nl",
            0x15 => "pl",
            0x1F => "tr",
            0x19 => "ru",
            0x11 => "ja",
            0x12 => "ko",
            0x04 => "zh-CN",
            _ => "en",
        }
    })
}

/// Zone traduite.
pub struct Translated {
    pub image: Image, // la zone, texte remplacé
    pub text: String, // la traduction seule, un paragraphe par ligne
    pub from: String,
    pub to: String,
}

/// Paragraphe lu : son texte et la place de chacune de ses lignes.
struct Block {
    text: String,
    lines: Vec<RECT>,
}

impl Block {
    fn rect(&self) -> RECT {
        self.lines.iter().skip(1).fold(self.lines[0], |a, b| RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
    }

    fn line_height(&self) -> i32 {
        self.lines.iter().map(height).max().unwrap_or(1)
    }
}

fn height(r: &RECT) -> i32 {
    r.bottom - r.top
}

fn width(r: &RECT) -> i32 {
    r.right - r.left
}

/// Écritures sans espace entre les mots.
fn unspaced(c: char) -> bool {
    ('\u{3040}'..='\u{30FF}').contains(&c) || ('\u{4E00}'..='\u{9FFF}').contains(&c)
}

fn join(text: &mut String, more: &str) {
    let glued = text.chars().last().is_some_and(unspaced) && more.chars().next().is_some_and(unspaced);
    if !text.is_empty() && !glued {
        text.push(' ');
    }
    text.push_str(more);
}

/// Regroupe les lignes en paragraphes : une phrase sur trois lignes se traduit d'un bloc,
/// deux colonnes ou deux entrées de menu restent séparées.
fn blocks(lines: Vec<Line>) -> Vec<Block> {
    let mut pieces: Vec<(String, RECT)> = Vec::new();
    for line in lines {
        let mut cur: Option<(String, RECT)> = None;
        for w in line.words {
            let (x, y, ww, hh) = w.at;
            let r = RECT { left: x.floor() as i32, top: y.floor() as i32, right: (x + ww).ceil() as i32, bottom: (y + hh).ceil() as i32 };
            match &mut cur {
                // Grand vide entre deux mots : c'est une autre colonne.
                Some((t, a)) if r.left - a.right <= height(a).max(height(&r)) * 2 => {
                    join(t, &w.text);
                    *a = RECT { left: a.left.min(r.left), top: a.top.min(r.top), right: a.right.max(r.right), bottom: a.bottom.max(r.bottom) };
                }
                _ => pieces.extend(cur.replace((w.text, r))),
            }
        }
        pieces.extend(cur);
    }
    let mut out: Vec<Block> = Vec::new();
    for (text, r) in pieces {
        let follows = |b: &Block| {
            let last = b.lines[b.lines.len() - 1];
            let (hl, hr) = (height(&last), height(&r));
            let gap = r.top - last.bottom;
            hl.max(hr) * 10 <= hl.min(hr) * 16
                && gap > -hl / 2
                && gap * 10 < hl.max(hr) * 9
                && (r.left - last.left).abs() < hl * 2
                // Ligne nettement plus courte que la suivante : fin de paragraphe.
                && width(&last) * 10 >= width(&r) * 7
                && !text.starts_with(['•', '-', '–', '*', '·'])
        };
        match out.iter_mut().rev().find(|b| follows(b)) {
            Some(b) => {
                join(&mut b.text, &text);
                b.lines.push(r);
            }
            None => out.push(Block { text, lines: vec![r] }),
        }
    }
    out.retain(|b| !b.text.trim().is_empty());
    out
}

/// Traduit `text` ; renvoie la traduction et la langue reconnue.
fn google(text: &str, to: &str) -> Result<(String, String), String> {
    let url = format!("https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={to}&dt=t");
    let body = format!("q={}", crate::upload::urlencode(text));
    let (code, data) = crate::upload::request("POST", &url, "Content-Type: application/x-www-form-urlencoded;charset=utf-8\r\n", body.as_bytes())
        .map_err(|e| {
            crate::log::line(&format!("Traduction : {e}"));
            OFFLINE.to_string()
        })?;
    if code != 200 {
        crate::log::line(&format!("Traduction : réponse {code}"));
        return Err(REFUSED.into());
    }
    parse(&String::from_utf8_lossy(&data)).ok_or_else(|| {
        crate::log::line("Traduction : réponse illisible");
        REFUSED.to_string()
    })
}

/// Réponse `[[["traduit","source",…],…],null,"en",…]`.
fn parse(s: &str) -> Option<(String, String)> {
    let j = json::parse(s)?;
    let Json::Arr(parts) = j.path("[0]")? else { return None };
    let text = parts.iter().filter_map(|p| p.path("[0]")?.str()).collect();
    Some((text, j.path("[2]").and_then(|l| l.str()).unwrap_or("").to_string()))
}

/// Service de secours, gratuit et sans clé : 500 octets par demande, quelques milliers de
/// caractères par jour. Les paragraphes partent par petits groupes en parallèle.
fn mymemory(texts: &[&str], to: &str) -> Result<(Vec<String>, String), String> {
    let mut out = Vec::new();
    let mut from = String::new();
    for group in texts.chunks(6) {
        let answers: Vec<_> = std::thread::scope(|s| {
            let jobs: Vec<_> = group.iter().map(|t| s.spawn(move || mymemory_one(t, to))).collect();
            jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(REFUSED.into()))).collect()
        });
        for a in answers {
            let (text, lang) = a?;
            if from.is_empty() {
                from = lang;
            }
            out.push(text);
        }
    }
    Ok((out, from))
}

fn mymemory_one(text: &str, to: &str) -> Result<(String, String), String> {
    let (mut out, mut from) = (String::new(), String::new());
    for piece in pieces(text, 480) {
        let url = format!("https://api.mymemory.translated.net/get?q={}&langpair=Autodetect%7C{to}", crate::upload::urlencode(&piece));
        let (code, data) = crate::upload::get(&url, "")?;
        let j = json::parse(&String::from_utf8_lossy(&data)).unwrap_or(Json::Null);
        let status = j.path("responseStatus").map(|s| s.to_text()).unwrap_or_default();
        let Some(t) = j.path("responseData.translatedText").and_then(|t| t.str()).filter(|_| code == 200 && status == "200") else {
            crate::log::line(&format!("Traduction (MyMemory) : réponse {code} {status}"));
            return Err(REFUSED.into());
        };
        join(&mut out, &t.replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"));
        if from.is_empty() {
            from = j.path("responseData.detectedLanguage").and_then(|l| l.str()).unwrap_or("").to_string();
        }
    }
    Ok((out, from))
}

/// Coupe un texte entre deux mots, en morceaux d'au plus `max` octets.
fn pieces(text: &str, max: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut add = |part: &str, space: bool| {
        let last = out.len() - 1;
        if !out[last].is_empty() && out[last].len() + part.len() + 1 > max {
            out.push(part.to_string());
        } else {
            if space && !out[last].is_empty() {
                out[last].push(' ');
            }
            out[last].push_str(part);
        }
    };
    for word in text.split_whitespace() {
        if word.len() <= max {
            add(word, true);
        } else {
            // Japonais, chinois : pas d'espace où couper.
            word.chars().for_each(|c| add(c.encode_utf8(&mut [0; 4]), false));
        }
    }
    out
}

/// Traduction par Google, sinon par le service de secours.
fn translate_texts(texts: &[&str], to: &str) -> Result<(Vec<String>, String), String> {
    translate_all(texts, to).or_else(|e| {
        mymemory(texts, to).map_err(|m| {
            crate::log::line(&format!("Traduction (MyMemory) : {m}"));
            e
        })
    })
}

/// Test automatique : les paragraphes tels qu'ils seraient envoyés à la traduction.
pub fn test_read(img: &Image) -> Vec<String> {
    ocr::with_com(|| ocr::lines_any_language(img)).map(|l| blocks(l).into_iter().map(|b| b.text).collect()).unwrap_or_default()
}

/// Test automatique : chaque service séparément.
pub fn test_services(text: &str, to: &str) -> [Result<(Vec<String>, String), String>; 2] {
    [translate_all(&[text], to), mymemory(&[text], to)]
}

/// Traduit chaque texte ; un par ligne dans la même requête, tant que Google rend autant de lignes.
fn translate_all(texts: &[&str], to: &str) -> Result<(Vec<String>, String), String> {
    const MAX: usize = 3500; // caractères par requête
    let (mut out, mut from) = (Vec::new(), String::new());
    let mut i = 0;
    while i < texts.len() {
        let (mut n, mut len) = (0, 0);
        while i + n < texts.len() && (n == 0 || len + texts[i + n].chars().count() < MAX) {
            len += texts[i + n].chars().count() + 1;
            n += 1;
        }
        let group = &texts[i..i + n];
        let (text, lang) = google(&group.join("\n"), to)?;
        if from.is_empty() {
            from = lang;
        }
        let lines: Vec<String> = text.split('\n').map(|l| l.trim().to_string()).collect();
        if lines.len() == n {
            out.extend(lines);
        } else {
            for t in group {
                out.push(google(t, to)?.0.replace('\n', " "));
            }
        }
        i += n;
    }
    Ok((out, from))
}

/// Lecture, traduction et dessin. À appeler sur un fil créé pour l'occasion.
pub fn run(img: Image, to: &str) -> Result<Translated, String> {
    let found = blocks(ocr::with_com(|| ocr::lines_any_language(&img))?);
    if found.is_empty() {
        return Err(NO_TEXT.into());
    }
    let texts: Vec<&str> = found.iter().map(|b| b.text.as_str()).collect();
    let mut to = to;
    let (mut lines, from) = translate_texts(&texts, to)?;
    // Texte déjà dans la langue voulue : vers l'anglais, plutôt que rien.
    if !from.is_empty() && base(&from) == base(to) && to != "en" {
        to = "en";
        lines = translate_texts(&texts, to)?.0;
    }
    let text = lines.join("\r\n");
    let image = unsafe { redraw(img, &found, &lines) }.ok_or("Mémoire insuffisante")?;
    Ok(Translated { image, text, from, to: to.into() })
}

fn luma(c: [u8; 3]) -> i32 {
    (c[0] as i32 * 29 + c[1] as i32 * 150 + c[2] as i32 * 77) >> 8
}

fn near(a: [u8; 3], b: [u8; 3], d: i32) -> bool {
    a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= d)
}

/// Couleurs (B, G, R) du fond et du texte d'un paragraphe : la plus fréquente, puis la plus
/// fréquente parmi celles qui s'en détachent vraiment.
fn colors(img: &Image, r: &RECT) -> ([u8; 3], [u8; 3]) {
    let mut count: std::collections::HashMap<[u8; 3], (u32, [u32; 3])> = std::collections::HashMap::new();
    for y in r.top.max(0)..r.bottom.min(img.h) {
        for x in r.left.max(0)..r.right.min(img.w) {
            let i = ((y * img.w + x) * 4) as usize;
            let p = [img.px[i], img.px[i + 1], img.px[i + 2]];
            let e = count.entry(p.map(|v| v >> 4)).or_default();
            e.0 += 1;
            for k in 0..3 {
                e.1[k] += p[k] as u32;
            }
        }
    }
    let mean = |e: &(u32, [u32; 3])| e.1.map(|v| (v / e.0.max(1)) as u8);
    let bg = count.values().max_by_key(|e| e.0).map(mean).unwrap_or([255; 3]);
    let far = count.values().map(|e| (luma(mean(e)) - luma(bg)).abs()).max().unwrap_or(0);
    let fg = count
        .values()
        .filter(|e| (luma(mean(e)) - luma(bg)).abs() * 10 >= far * 7)
        .max_by_key(|e| e.0)
        .map(mean)
        .filter(|c| (luma(*c) - luma(bg)).abs() >= 60)
        .unwrap_or(if luma(bg) > 128 { [0; 3] } else { [255; 3] });
    (bg, fg)
}

/// La zone `r` est-elle unie, de la couleur `bg` (rien à recouvrir par erreur) ?
fn is_plain(img: &Image, r: &RECT, bg: [u8; 3]) -> bool {
    (r.top.max(0)..r.bottom.min(img.h)).all(|y| {
        (r.left.max(0)..r.right.min(img.w)).all(|x| {
            let i = ((y * img.w + x) * 4) as usize;
            near([img.px[i], img.px[i + 1], img.px[i + 2]], bg, 12)
        })
    })
}

/// Jusqu'où le texte peut s'étendre sans rien recouvrir : une traduction est souvent plus longue.
/// `img` : la zone une fois l'ancien texte effacé ; `others` : la place des autres paragraphes.
fn room(img: &Image, r: &RECT, others: &[RECT], h: i32, bg: [u8; 3]) -> RECT {
    let taken = |n: &RECT| others.iter().any(|o| n.left < o.right && o.left < n.right && n.top < o.bottom && o.top < n.bottom);
    let mut a = *r;
    let step = (h / 2).max(4);
    let margin = 4;
    for _ in 0..60 {
        let next = RECT { left: a.right, top: r.top, right: a.right + step, bottom: r.bottom };
        if next.right + margin > img.w || taken(&next) || !is_plain(img, &RECT { right: next.right + margin, ..next }, bg) {
            break;
        }
        a.right = next.right;
    }
    for _ in 0..h * 2 {
        let next = RECT { left: r.left, top: a.bottom, right: a.right, bottom: a.bottom + 1 + margin };
        if next.bottom > img.h || taken(&next) || !is_plain(img, &next, bg) {
            break;
        }
        a.bottom += 1;
    }
    a
}

unsafe fn redraw(mut img: Image, blocks: &[Block], texts: &[String]) -> Option<Image> {
    let dc = CreateCompatibleDC(null_mut());
    let bi = bitmap_info(img.w, -img.h);
    let mut bits: *mut core::ffi::c_void = null_mut();
    let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bmp.is_null() || bits.is_null() {
        DeleteDC(dc);
        return None;
    }
    let old = SelectObject(dc, bmp);
    std::ptr::copy_nonoverlapping(img.px.as_ptr(), bits as *mut u8, img.px.len());
    SetBkMode(dc, TRANSPARENT as _);
    let colorref = |c: [u8; 3]| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
    let looks: Vec<_> = blocks.iter().map(|b| colors(&img, &b.rect())).collect();
    // Tout l'ancien texte d'abord : un paragraphe ne doit pas effacer la traduction du précédent.
    for (b, (bg, _)) in blocks.iter().zip(&looks) {
        let brush = CreateSolidBrush(colorref(*bg));
        for l in &b.lines {
            let pad = (height(l) / 6).max(2);
            FillRect(dc, &RECT { left: l.left - pad, top: l.top - pad, right: l.right + pad, bottom: l.bottom + pad }, brush);
        }
        DeleteObject(brush);
    }
    GdiFlush();
    let len = img.px.len();
    img.px.copy_from_slice(std::slice::from_raw_parts(bits as *const u8, len));
    let rects: Vec<RECT> = blocks.iter().map(|b| b.rect()).collect();
    for (i, ((b, (bg, fg)), text)) in blocks.iter().zip(&looks).zip(texts).enumerate() {
        let r = rects[i];
        let h = b.line_height();
        let others: Vec<RECT> = rects.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, r)| *r).collect();
        let area = room(&img, &r, &others, h, *bg);
        let t: Vec<u16> = text.encode_utf16().collect();
        // Taille d'origine, réduite jusqu'à tenir ; au pire, le bas dépasse plutôt que de couper le texte.
        let full = (h as f32 * 1.05) as i32;
        let least = (full * 6 / 10).max(9).min(full);
        let mut size = full.max(9);
        let single = b.lines.len() == 1;
        loop {
            let font = make_font(size, FW_NORMAL as i32, "Segoe UI");
            let of = SelectObject(dc, font);
            let mut m = RECT { left: 0, top: 0, right: width(&area), bottom: 0 };
            DrawTextW(dc, t.as_ptr() as *mut u16, t.len() as i32, &mut m, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
            let fits = m.right <= width(&area) && m.bottom <= height(&area) + h / 2;
            if fits || size <= least {
                SetTextColor(dc, colorref(*fg));
                // Une seule ligne : centrée sur l'ancienne ; un paragraphe part du haut.
                let top = if single && m.bottom < h * 2 { r.top + (height(&r) - m.bottom) / 2 } else { r.top - size / 6 };
                let mut d = RECT { left: r.left, top: top.max(0), right: area.right.max(r.left + m.right), bottom: img.h };
                DrawTextW(dc, t.as_ptr() as *mut u16, t.len() as i32, &mut d, DT_WORDBREAK | DT_NOPREFIX | DT_NOCLIP);
            }
            SelectObject(dc, of);
            DeleteObject(font);
            if fits || size <= least {
                break;
            }
            size -= 1;
        }
    }
    GdiFlush();
    let mut px = std::slice::from_raw_parts(bits as *const u8, len).to_vec();
    for a in px.iter_mut().skip(3).step_by(4) {
        *a = 255; // GDI laisse l'alpha à 0
    }
    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
    Some(Image { px, ..img })
}
