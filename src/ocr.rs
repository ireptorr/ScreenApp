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

/// Agrandit ×2 (pixels dupliqués) : le moteur lit mieux les petits textes d'interface.
fn double(img: &Image) -> Image {
    let (w, h) = (img.w * 2, img.h * 2);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let src = ((y / 2) * img.w * 4) as usize;
        let row = &img.px[src..src + (img.w * 4) as usize];
        let dst = (y * w * 4) as usize;
        for (x, p) in row.chunks_exact(4).enumerate() {
            let o = dst + x * 8;
            px[o..o + 4].copy_from_slice(p);
            px[o + 4..o + 8].copy_from_slice(p);
        }
    }
    Image { x: img.x, y: img.y, w, h, px }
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
    let small = img.w * 2 <= max && img.h * 2 <= max && (img.w as i64 * img.h as i64) <= 1_000_000;
    let scaled;
    let src: &Image = if img.w > max || img.h > max {
        scaled = img.fit(max, max);
        &scaled
    } else if small {
        scaled = double(img);
        &scaled
    } else {
        img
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
pub fn lines_any_language(img: &Image) -> Result<Vec<Line>, String> {
    let main = engine()?;
    let tag = |e: &OcrEngine| e.RecognizerLanguage().and_then(|l| l.LanguageTag()).map(|t| t.to_string_lossy()).unwrap_or_default();
    let mut tried = vec![script(&tag(&main))];
    let mut best = read(&main, img)?;
    let mut trust = tried[0].trust(&best);
    if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
        for lang in langs {
            let s = script(&lang.LanguageTag().map(|t| t.to_string_lossy()).unwrap_or_default());
            if tried.contains(&s) {
                continue;
            }
            tried.push(s);
            let Ok(lines) = OcrEngine::TryCreateFromLanguage(&lang).map_err(|e| e.to_string()).and_then(|e| read(&e, img)) else { continue };
            let t = s.trust(&lines);
            if t > trust {
                (best, trust) = (lines, t);
            }
        }
    }
    Ok(best)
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

pub fn lab(i: &Image) -> Result<Vec<String>, String> {
    let e = engine()?;
    let w = DataWriter::new().unwrap();
    w.WriteBytes(&i.px).unwrap();
    let b = SoftwareBitmap::CreateCopyFromBuffer(&w.DetachBuffer().unwrap(), BitmapPixelFormat::Bgra8, i.w, i.h).unwrap();
    let r = e.RecognizeAsync(&b).unwrap().get().unwrap();
    Ok(r.Lines().unwrap().into_iter().map(|l| l.Text().unwrap().to_string_lossy()).collect())
}
