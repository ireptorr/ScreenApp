//! `ScreenApp.exe --selftest <dossier>` : vérification automatique sur un vrai Windows
//! (GitHub Actions). Écrit selftest.txt (une ligne OK / ÉCHEC par point) et quelques images.

use crate::capture::Image;
use crate::upload::{Dest, Kind};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::HWND;

thread_local! {
    static OUT: std::cell::RefCell<PathBuf> = std::cell::RefCell::new(PathBuf::new());
    static STEP: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn line(report: &mut String, ok: bool, what: &str, detail: &str) {
    let _ = writeln!(report, "{} {what} : {detail}", if ok { "OK   " } else { "ÉCHEC" });
}

fn sample(w: i32, h: i32) -> Image {
    let mut px = vec![255u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            px[i] = (x * 255 / w) as u8;
            px[i + 1] = 0xA9;
            px[i + 2] = (y * 255 / h) as u8;
        }
    }
    Image { x: 0, y: 0, w, h, px }
}

fn save_screen(name: &str) {
    if let Some(img) = crate::capture::grab_virtual_screen(false, false) {
        if let Some(png) = crate::output::encode_png(&img) {
            OUT.with(|o| {
                let _ = std::fs::write(o.borrow().join(name), png);
            });
        }
    }
}

/// Pendant la sélection : photo de la barre, puis de la palette, puis on ferme.
unsafe extern "system" fn overlay_timer(_: HWND, _: u32, id: usize, _: u32) {
    let step = STEP.with(|s| {
        let v = s.get() + 1;
        s.set(v);
        v
    });
    match step {
        1 => save_screen("overlay-toolbar.png"),
        2 => crate::overlay::test_open_palette(),
        3 => save_screen("overlay-palette.png"),
        _ => {
            windows_sys::Win32::UI::WindowsAndMessaging::KillTimer(std::ptr::null_mut(), id);
            crate::overlay::cancel();
        }
    }
}

pub fn run(hwnd: HWND, dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    OUT.with(|o| *o.borrow_mut() = dir.to_path_buf());
    let mut r = String::new();
    let _ = writeln!(r, "ScreenApp {} : test automatique\n", env!("CARGO_PKG_VERSION"));

    // Lecture de l'écran.
    let t = std::time::Instant::now();
    let full = crate::capture::grab_virtual_screen(false, false);
    match &full {
        Some(i) => line(&mut r, true, "Lecture de l'écran", &format!("{}x{} en {} ms", i.w, i.h, t.elapsed().as_millis())),
        None => line(&mut r, false, "Lecture de l'écran", "aucune image"),
    }

    // Enregistrement dans le dossier du mois.
    if let Some(img) = &full {
        let d = crate::output::deliver(hwnd, img, Some(&dir.to_string_lossy()), crate::config::Format::Png, 90);
        let ok = d.path.as_ref().is_some_and(|p| p.exists() && p.parent() == Some(&crate::output::month_dir(dir)));
        line(&mut r, ok, "Enregistrement (sous-dossier du mois)", &d.path.map(|p| p.display().to_string()).unwrap_or_default());
    }

    // Raccourcis clavier.
    let hk = crate::hotkeys::start(hwnd);
    line(&mut r, hk, "Hook clavier", if hk { "installé" } else { "refusé" });

    // Menu de l'Explorateur.
    crate::shellmenu::install();
    let reg = crate::shellmenu::installed();
    line(&mut r, reg, "Clic droit « Envoyer avec ScreenApp »", if reg { "clé présente" } else { "clé absente" });

    // Corbeille.
    let tmp = std::env::temp_dir().join("screenapp-selftest.txt");
    let _ = std::fs::write(&tmp, "test");
    let rec = crate::history::recycle(&tmp.to_string_lossy()) && !tmp.exists();
    line(&mut r, rec, "Suppression vers la corbeille", if rec { "fichier envoyé à la corbeille" } else { "le fichier est resté" });

    // Envois.
    let png = crate::output::encode_png(&sample(64, 40)).unwrap_or_default();
    for (dest, kind, name, data) in [
        (Dest::Catbox, Kind::Image, "selftest.png", png.clone()),
        (Dest::Litterbox, Kind::Image, "selftest.png", png.clone()),
        (Dest::Gofile, Kind::File, "selftest.png", png.clone()),
        (Dest::Dpaste, Kind::Text, "texte.txt", b"ScreenApp selftest".to_vec()),
    ] {
        let t = std::time::Instant::now();
        let res = crate::upload::send(&dest, kind, name, &data, "");
        let ms = t.elapsed().as_millis();
        match res {
            Ok(link) => line(&mut r, true, &format!("Envoi {}", dest.name()), &format!("{link} ({ms} ms)")),
            Err(e) => line(&mut r, false, &format!("Envoi {}", dest.name()), &e),
        }
    }
    for dest in [Dest::Imgbb, Dest::Imgur] {
        let res = crate::upload::send(&dest, Kind::Image, "selftest.png", &png, "");
        line(&mut r, res.is_err(), &format!("{} sans clé (doit refuser proprement)", dest.name()), &res.err().unwrap_or_else(|| "accepté ?".into()));
    }

    // Sélection de zone avec la barre, puis la palette.
    if let Some(img) = &full {
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetTimer(std::ptr::null_mut(), 0, 1200, Some(overlay_timer)) };
        let t = std::time::Instant::now();
        let res = crate::overlay::select_region(img, false);
        let ok = res.is_none() && STEP.with(|s| s.get()) >= 4;
        line(&mut r, ok, "Sélection de zone (barre, palette, fermeture)", &format!("fermée en {} ms", t.elapsed().as_millis()));
    }

    let _ = std::fs::write(dir.join("selftest.txt"), &r);
    let log = crate::config::data_dir().join("screenapp.log");
    let _ = std::fs::copy(&log, dir.join("screenapp.log"));
}
