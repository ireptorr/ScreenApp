//! Texte d'une zone : reconnaissance de caractères intégrée à Windows (Windows.Media.Ocr).
//! Rien à embarquer : le moteur n'est chargé qu'au moment de la lecture, sur un fil à part,
//! puis libéré avec lui.

use crate::capture::Image;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// Message quand Windows n'a aucune langue de reconnaissance installée.
pub const NO_LANGUAGE: &str =
    "La reconnaissance de texte de Windows n'est pas installée. Ajoute-la dans Paramètres > Heure et langue > Langue et région > options de ta langue.";
/// Message quand le moteur refuse de lire l'image.
pub const FAILED: &str = "Windows n'a pas pu lire le texte de cette zone.";

/// Moteur de la langue de l'utilisateur, sinon la première langue installée.
fn engine() -> Result<OcrEngine, String> {
    if let Ok(e) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(e);
    }
    let langs = OcrEngine::AvailableRecognizerLanguages().map_err(|_| NO_LANGUAGE.to_string())?;
    if langs.Size().unwrap_or(0) == 0 {
        return Err(NO_LANGUAGE.into());
    }
    let lang = langs.GetAt(0).map_err(|_| NO_LANGUAGE.to_string())?;
    OcrEngine::TryCreateFromLanguage(&lang).map_err(|_| NO_LANGUAGE.to_string())
}

/// Un mot lu et sa place dans l'image d'origine (x, y, largeur, hauteur).
pub struct Word {
    pub text: String,
    pub at: (f32, f32, f32, f32),
}

/// Une ligne lue, telle que Windows l'écrit, et ses mots.
pub struct Line {
    pub text: String,
    pub words: Vec<Word>,
}

/// Lignes de l'image avec ce moteur.
fn read(engine: &OcrEngine, img: &Image) -> Result<Vec<Line>, String> {
    if img.w <= 0 || img.h <= 0 {
        return Ok(Vec::new());
    }
    let max = OcrEngine::MaxImageDimension().unwrap_or(2600) as i32;
    let fitted;
    let img_in: &Image = if img.w > max || img.h > max {
        fitted = img.fit(max, max);
        &fitted
    } else {
        img
    };
    // Petit texte d'écran : agrandi autant que la taille de la zone le permet sans ralentir.
    let area = img_in.w as i64 * img_in.h as i64;
    let k = [(3, 600_000), (2, 2_100_000)].into_iter().find(|(k, most)| area <= *most && img_in.w.max(img_in.h) * k <= max).map_or(1, |z| z.0);
    let src = Image {
        x: 0,
        y: 0,
        w: img_in.w * k,
        h: img_in.h * k,
        px: crate::sharpen::prepare(&img_in.px, img_in.w as usize, img_in.h as usize, k as usize),
    };
    let (kx, ky) = (img.w as f32 / src.w as f32, img.h as f32 / src.h as f32);
    let lines = || -> windows::core::Result<Vec<Line>> {
        let bitmap = {
            let writer = DataWriter::new()?;
            writer.WriteBytes(&src.px)?;
            SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, src.w, src.h)?
        };
        let result = engine.RecognizeAsync(&bitmap)?.get()?;
        let mut out = Vec::new();
        for line in result.Lines()? {
            let mut words = Vec::new();
            for w in line.Words()? {
                let r = w.BoundingRect()?;
                words.push(Word { text: w.Text()?.to_string_lossy(), at: (r.X * kx, r.Y * ky, r.Width * kx, r.Height * ky) });
            }
            out.push(Line { text: line.Text()?.to_string_lossy(), words });
        }
        Ok(out)
    };
    lines().map_err(|e| {
        crate::log::line(&format!("OCR : {e}"));
        FAILED.to_string()
    })
}

/// Texte de l'image, une ligne par ligne lue. À appeler sur un fil initialisé en COM (MTA).
pub fn recognize(img: &Image) -> Result<String, String> {
    let lines = read(&engine()?, img)?;
    Ok(lines.into_iter().map(|l| l.text).collect::<Vec<_>>().join("\r\n"))
}

/// Écriture lue par un moteur, d'après l'étiquette de sa langue.
#[derive(Clone, Copy, PartialEq)]
enum Script {
    Latin,
    Japanese,
    Chinese,
    Korean,
    Cyrillic,
    Greek,
    Arabic,
}

fn script(tag: &str) -> Script {
    match tag.split('-').next().unwrap_or("") {
        "ja" => Script::Japanese,
        "zh" => Script::Chinese,
        "ko" => Script::Korean,
        "ru" | "uk" | "bg" | "mk" | "be" => Script::Cyrillic,
        "sr" if tag.contains("Cyrl") => Script::Cyrillic,
        "el" => Script::Greek,
        "ar" | "fa" => Script::Arabic,
        _ => Script::Latin,
    }
}

impl Script {
    fn owns(self, c: char) -> bool {
        let han = ('\u{4E00}'..='\u{9FFF}').contains(&c);
        match self {
            Script::Latin => false,
            Script::Japanese => han || ('\u{3040}'..='\u{30FF}').contains(&c),
            Script::Chinese => han,
            Script::Korean => ('\u{AC00}'..='\u{D7AF}').contains(&c),
            Script::Cyrillic => ('\u{0400}'..='\u{04FF}').contains(&c),
            Script::Greek => ('\u{0370}'..='\u{03FF}').contains(&c),
            Script::Arabic => ('\u{0600}'..='\u{06FF}').contains(&c),
        }
    }

    /// Part des lettres lues qui sont bien de cette écriture. L'alphabet latin sert de repli :
    /// un moteur latin invente des lettres devant du japonais, un moteur japonais lit aussi le latin.
    fn trust(self, lines: &[Line]) -> f32 {
        if self == Script::Latin {
            return if lines.is_empty() { 0.0 } else { 0.4 };
        }
        let letters = || lines.iter().flat_map(|l| l.text.chars()).filter(|c| c.is_alphabetic());
        letters().filter(|c| self.owns(*c)).count() as f32 / letters().count().max(1) as f32
    }
}

/// Lignes d'un texte dans une langue inconnue : chaque écriture installée dans Windows est
/// essayée (une seule langue le plus souvent), la plus crédible est gardée.
///
/// Un mot en gras ou coloré est parfois sauté : le trou qu'il laisse est relu seul.
pub fn lines_any_language(img: &Image) -> Result<Vec<Line>, String> {
    let main = engine()?;
    let tag = |e: &OcrEngine| e.RecognizerLanguage().and_then(|l| l.LanguageTag()).map(|t| t.to_string_lossy()).unwrap_or_default();
    let mut tried = vec![script(&tag(&main))];
    let mut best = read(&main, img)?;
    let mut trust = tried[0].trust(&best);
    let mut used = main;
    if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
        for lang in langs {
            let s = script(&lang.LanguageTag().map(|t| t.to_string_lossy()).unwrap_or_default());
            if tried.contains(&s) {
                continue;
            }
            tried.push(s);
            let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) else { continue };
            let Ok(lines) = read(&engine, img) else { continue };
            let t = s.trust(&lines);
            if t > trust {
                (best, trust, used) = (lines, t, engine);
            }
        }
    }
    Ok(repair(&used, img, best))
}

/// Recolle les morceaux d'une même ligne, en relisant ce que le moteur a sauté entre deux mots.
fn repair(engine: &OcrEngine, img: &Image, mut lines: Vec<Line>) -> Vec<Line> {
    lines.retain(|l| !l.words.is_empty());
    let mut tries = 0;
    // Trous à l'intérieur d'une ligne.
    for l in &mut lines {
        let mut i = 0;
        while i + 1 < l.words.len() {
            let found = hole(engine, img, l.words[i].at, l.words[i + 1].at, &mut tries);
            let n = found.len();
            l.words.splice(i + 1..i + 1, found);
            i += n + 1;
        }
    }
    // Ligne rendue en plusieurs morceaux : le voisin de droite la prolonge.
    let mut i = 0;
    while i < lines.len() {
        let end = lines[i].words[lines[i].words.len() - 1].at;
        let next = (0..lines.len())
            .filter(|j| *j != i && same_row(end, lines[*j].words[0].at) && lines[*j].words[0].at.0 >= end.0 + end.2 - 2.0)
            .min_by(|a, b| lines[*a].words[0].at.0.total_cmp(&lines[*b].words[0].at.0));
        if let Some(j) = next {
            let start = lines[j].words[0].at;
            let found = hole(engine, img, end, start, &mut tries);
            if !found.is_empty() || start.0 - end.0 - end.2 < end.3.max(start.3) {
                let more = lines.remove(j).words;
                if j < i {
                    i -= 1;
                }
                lines[i].words.extend(found);
                lines[i].words.extend(more);
                continue;
            }
        }
        i += 1;
    }
    lines
}

type Place = (f32, f32, f32, f32);

fn same_row(a: Place, b: Place) -> bool {
    let common = (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1);
    common > a.3.min(b.3) * 0.5
}

/// Mots oubliés entre `a` et `b`, s'il y a bien quelque chose de dessiné entre les deux.
fn hole(engine: &OcrEngine, img: &Image, a: Place, b: Place, tries: &mut u32) -> Vec<Word> {
    let h = a.3.max(b.3);
    let (x0, x1) = ((a.0 + a.2) as i32 + 2, b.0 as i32 - 2);
    let (y0, y1) = (a.1.min(b.1) as i32, (a.1 + a.3).max(b.1 + b.3) as i32);
    let gap = (x1 - x0) as f32;
    if !same_row(a, b) || gap < h * 0.9 || gap > h * 20.0 || *tries >= 12 {
        return Vec::new();
    }
    let part = img.crop(x0, y0, x1 - x0, y1 - y0);
    if part.w <= 0 || part.h <= 0 {
        return Vec::new();
    }
    // Fond : la couleur du premier pixel, entre deux mots. Il faut du dessin sur une bonne largeur.
    let far = |x: i32, y: i32| {
        let i = ((y * part.w + x) * 4) as usize;
        (0..3).any(|c| part.px[i + c].abs_diff(part.px[c]) > 60)
    };
    let inked = (0..part.w).filter(|&x| (0..part.h).any(|y| far(x, y))).count();
    if (inked as f32) < part.w as f32 * 0.3 {
        return Vec::new();
    }
    *tries += 1;
    let pad = 6;
    let around = img.crop(x0 - 1, y0 - pad, x1 - x0 + 2, y1 - y0 + 2 * pad);
    let (dx, dy) = ((around.x - img.x) as f32, (around.y - img.y) as f32);
    let words: Vec<Word> = read(engine, &around).unwrap_or_default().into_iter().flat_map(|l| l.words).collect();
    if words.iter().flat_map(|w| w.text.chars()).filter(|c| c.is_alphanumeric()).count() < 2 {
        return Vec::new(); // une icône, pas un mot
    }
    words.into_iter().map(|w| Word { at: (w.at.0 + dx, w.at.1 + dy, w.at.2, w.at.3), text: w.text }).collect()
}

/// À appeler sur un fil créé pour l'occasion : COM y est initialisé puis libéré, le moteur ne
/// reste pas en mémoire une fois le fil terminé.
pub fn with_com<T>(f: impl FnOnce() -> T) -> T {
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        let inited = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let r = f();
        if inited {
            CoUninitialize();
        }
        r
    }
}

/// Lecture complète du texte, sur un fil à part.
pub fn run(img: Image) -> Result<String, String> {
    with_com(move || recognize(&img))
}
