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

/// Texte de l'image, une ligne par ligne lue. À appeler sur un fil initialisé en COM (MTA).
pub fn recognize(img: &Image) -> Result<String, String> {
    if img.w <= 0 || img.h <= 0 {
        return Ok(String::new());
    }
    let engine = engine()?;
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
    let read = || -> windows::core::Result<String> {
        let bitmap = {
            let writer = DataWriter::new()?;
            writer.WriteBytes(&src.px)?;
            SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, src.w, src.h)?
        };
        let result = engine.RecognizeAsync(&bitmap)?.get()?;
        let mut out = Vec::new();
        for line in result.Lines()? {
            out.push(line.Text()?.to_string_lossy());
        }
        Ok(out.join("\r\n"))
    };
    read().map_err(|e| {
        crate::log::line(&format!("OCR : {e}"));
        FAILED.to_string()
    })
}

/// Lecture complète, à appeler sur un fil créé pour l'occasion : COM y est initialisé puis libéré,
/// le moteur ne reste pas en mémoire une fois le fil terminé.
pub fn run(img: Image) -> Result<String, String> {
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        let inited = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let r = recognize(&img);
        drop(img);
        if inited {
            CoUninitialize();
        }
        r
    }
}
