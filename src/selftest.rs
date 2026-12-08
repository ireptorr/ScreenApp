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

/// Zone tracée par le test de sélection (coordonnées de l'image).
const PICK: windows_sys::Win32::Foundation::RECT = windows_sys::Win32::Foundation::RECT { left: 40, top: 30, right: 360, bottom: 230 };

/// Sélection classique (sans barre dès l'appui) : la zone est tracée tout de suite.
unsafe extern "system" fn pick_timer(_: HWND, _: u32, id: usize, _: u32) {
    windows_sys::Win32::UI::WindowsAndMessaging::KillTimer(std::ptr::null_mut(), id);
    crate::overlay::test_pick(PICK);
}

/// La capture rendue est-elle exactement la zone tracée de l'écran d'origine ?
fn same_as_source(res: &Option<Image>, src: &Image) -> String {
    let want = src.crop(PICK.left, PICK.top, PICK.right - PICK.left, PICK.bottom - PICK.top);
    match res {
        None => "aucune image rendue".into(),
        Some(i) if i.w != want.w || i.h != want.h => format!("taille {}x{} au lieu de {}x{}", i.w, i.h, want.w, want.h),
        Some(i) if i.px != want.px => "pixels différents de l'écran".into(),
        Some(i) => format!("{}x{}, pixels identiques à l'écran", i.w, i.h),
    }
}

/// Pendant la sélection : photo de la barre, puis de la palette, puis une zone tracée.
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
        4 => crate::overlay::test_type_text((480, 420), "Bonjour ScreenApp 123"),
        5 => save_screen("overlay-texte-saisie.png"),
        6 => crate::overlay::test_commit_text(),
        7 => save_screen("overlay-texte-valide.png"),
        8 => {
            // Arrêté tout de suite : un tic de plus fermerait la sélection du test suivant.
            windows_sys::Win32::UI::WindowsAndMessaging::KillTimer(std::ptr::null_mut(), id);
            crate::overlay::test_pick(PICK);
        }
        _ => {
            windows_sys::Win32::UI::WindowsAndMessaging::KillTimer(std::ptr::null_mut(), id);
            crate::overlay::cancel();
        }
    }
}

unsafe fn pump(ms: u64) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    let mut msg: MSG = std::mem::zeroed();
    while std::time::Instant::now() < end {
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

/// Mémoire à cet instant : la colonne « Mémoire » du Gestionnaire des tâches, puis le détail.
fn mem(report: &mut String, label: &str) {
    let (private, ws, commit) = crate::mem_counters();
    let mb = |b: usize| b as f32 / 1_048_576.0;
    let _ = writeln!(
        report,
        "MÉMOIRE {label} : {:.1} Mo (ensemble de travail {:.1} Mo, mémoire réservée {:.1} Mo)",
        mb(private),
        mb(ws),
        mb(commit)
    );
}

/// Au repos : on rend la mémoire comme l'app le fait après chaque action, puis on attend.
unsafe fn idle(report: &mut String, label: &str) {
    crate::trim_memory();
    pump(2000);
    mem(report, label);
}

/// Bibliothèques graphiques chargées dans l'app (pilote de la carte graphique compris).
fn gpu_modules() -> String {
    use windows_sys::Win32::System::ProcessStatus::{K32EnumProcessModules, K32GetModuleBaseNameW};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let keys = ["d3d11", "d3d12", "d3d10warp", "dxgi", "d2d1", "dwrite", "nvwgf", "nvd3d", "nvldumd", "igd", "igc", "amdxx", "atidxx", "aticfx", "wintypes", "windows.media.ocr", "windows.globalization", "mrmcorer", "windows.graphics"];
    let mut found = Vec::new();
    unsafe {
        let mut mods = vec![std::ptr::null_mut(); 512];
        let mut need = 0u32;
        if K32EnumProcessModules(GetCurrentProcess(), mods.as_mut_ptr(), (mods.len() * std::mem::size_of::<usize>()) as u32, &mut need) != 0 {
            let n = (need as usize / std::mem::size_of::<usize>()).min(mods.len());
            for &m in &mods[..n] {
                let mut name = [0u16; 260];
                let len = K32GetModuleBaseNameW(GetCurrentProcess(), m, name.as_mut_ptr(), 260) as usize;
                let name = String::from_utf16_lossy(&name[..len]).to_lowercase();
                if keys.iter().any(|k| name.starts_with(k)) {
                    found.push(name);
                }
            }
        }
    }
    if found.is_empty() { "aucune".into() } else { found.join(", ") }
}

/// Petit serveur local qui reçoit un envoi et le jette : mesure de l'envoi d'un gros fichier
/// sans rien mettre en ligne. Renvoie le port et le nombre d'octets reçus à la fin.
fn sink_server() -> Option<(u16, std::thread::JoinHandle<u64>)> {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let port = l.local_addr().ok()?.port();
    let h = std::thread::spawn(move || {
        let Ok((mut s, _)) = l.accept() else { return 0 };
        let mut buf = vec![0u8; 64 * 1024];
        let mut head = Vec::new();
        let body_start = loop {
            let n = s.read(&mut buf).unwrap_or(0);
            if n == 0 {
                return 0;
            }
            head.extend_from_slice(&buf[..n]);
            if let Some(i) = head.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
        };
        let text = String::from_utf8_lossy(&head[..body_start]).to_lowercase();
        let len: u64 = text.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let mut got = (head.len() - body_start) as u64;
        while got < len {
            match s.read(&mut buf) {
                Ok(n) if n > 0 => got += n as u64,
                _ => break,
            }
        }
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        got
    });
    Some((port, h))
}

/// Image blanche avec deux lignes de texte noir (Segoe UI), comme une capture d'interface.
unsafe fn text_sample() -> Image {
    use windows_sys::Win32::Graphics::Gdi::*;
    let (w, h) = (640, 170);
    let dc = CreateCompatibleDC(std::ptr::null_mut());
    let bi = crate::capture::bitmap_info(w, -h);
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    let old = SelectObject(dc, bmp);
    let white = CreateSolidBrush(0x00FFFFFF);
    FillRect(dc, &windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: w, bottom: h }, white);
    DeleteObject(white);
    let font = crate::annotate::make_font(44, FW_NORMAL as i32, "Segoe UI");
    let of = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, 0);
    for (y, t) in [(20, "ScreenApp lit ce texte"), (90, "Capture 2026 : OK")] {
        let s: Vec<u16> = t.encode_utf16().collect();
        TextOutW(dc, 24, y, s.as_ptr(), s.len() as i32);
    }
    GdiFlush();
    let mut px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
    for p in px.chunks_exact_mut(4) {
        p[3] = 255;
    }
    SelectObject(dc, of);
    DeleteObject(font);
    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
    Image { x: 0, y: 0, w, h, px }
}

unsafe fn ocr_steps(r: &mut String) {
    let sample = text_sample();
    if let Some(png) = crate::output::encode_png(&sample) {
        OUT.with(|o| {
            let _ = std::fs::write(o.borrow().join("ocr-exemple.png"), png);
        });
    }
    idle(r, "avant la lecture du texte");
    let t = std::time::Instant::now();
    let res = std::thread::spawn(move || crate::ocr::run(sample)).join().unwrap_or_else(|_| Err("fil arrêté".into()));
    let ms = t.elapsed().as_millis();
    mem(r, "juste après la lecture du texte");
    let _ = writeln!(r, "MODULES après la lecture du texte : {}", gpu_modules());
    idle(r, "au repos après la lecture du texte");
    match res {
        Ok(text) => {
            let ok = text.contains("ScreenApp") && text.contains("2026");
            line(r, ok, "Lecture du texte (OCR de Windows)", &format!("« {} » en {ms} ms", text.replace("\r\n", " / ")));
        }
        Err(e) => line(r, false, "Lecture du texte (OCR de Windows)", &e),
    }
    let _ = writeln!(r);
}

/// Menu de l'icône : ouverture, photo, clavier, choix d'un élément, Échap, mémoire après fermeture.
unsafe fn tray_steps(r: &mut String, hwnd: HWND, dir: &Path) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    // Comme depuis la zone de notification : en bas à droite, le menu s'ouvre au-dessus, à gauche.
    let Some(rc) = crate::ui::test_tray_at(hwnd, sw - 60, sh - 10) else {
        line(r, false, "Menu de l'icône", "non ouvert");
        return;
    };
    pump(500);
    let inside = rc.left >= 0 && rc.top >= 0 && rc.right <= sw && rc.bottom <= sh;
    line(r, crate::ui::test_tray_open() && inside, "Menu de l'icône (DA de l'app)", &format!("{}x{} à ({}, {}), dans l'écran : {}", rc.right - rc.left, rc.bottom - rc.top, rc.left, rc.top, if inside { "oui" } else { "non" }));
    if let Some(png) = crate::ui::test_tray_snap().and_then(|i| crate::output::encode_png(&i)) {
        let _ = std::fs::write(dir.join("menu-icone.png"), png);
    }
    crate::ui::test_tray_key(VK_DOWN);
    let first = crate::ui::test_tray_hover();
    crate::ui::test_tray_key(VK_UP);
    let last = crate::ui::test_tray_hover();
    line(
        r,
        first.is_some_and(|f| f.1 == "Capturer une zone") && last.is_some_and(|l| l.1 == "Quitter ScreenApp"),
        "Menu de l'icône au clavier (flèches)",
        &format!("bas : {:?}, haut : {:?}", first.map(|f| f.1), last.map(|l| l.1)),
    );
    pump(300);
    if let Some(png) = crate::ui::test_tray_snap().and_then(|i| crate::output::encode_png(&i)) {
        let _ = std::fs::write(dir.join("menu-icone-quitter.png"), png);
    }
    crate::ui::test_tray_key(VK_UP);
    crate::ui::test_tray_key(VK_UP);
    let pick = crate::ui::test_tray_hover();
    crate::ui::test_tray_key(VK_RETURN);
    pump(1200);
    let page = crate::ui::test_page();
    line(
        r,
        !crate::ui::test_tray_open() && page == Some(crate::ui::Page::History),
        "Menu de l'icône : Entrée sur « Historique »",
        &format!("élément : {:?}, menu fermé : {}, page ouverte : {:?}", pick.map(|p| p.1), !crate::ui::test_tray_open(), page),
    );
    crate::ui::test_close();
    pump(300);
    crate::ui::test_tray_at(hwnd, sw / 2, sh / 2);
    pump(300);
    crate::ui::test_tray_key(VK_ESCAPE);
    pump(200);
    line(r, !crate::ui::test_tray_open(), "Menu de l'icône : Échap le ferme", if crate::ui::test_tray_open() { "toujours ouvert" } else { "fermé" });
    // Ouvert puis fermé plusieurs fois : la mémoire ne doit pas grimper (rien ne reste après fermeture).
    let mb = |b: usize| b as f32 / 1_048_576.0;
    let mut commits = Vec::new();
    for _ in 0..6 {
        crate::ui::test_tray_at(hwnd, sw - 60, sh - 10);
        pump(250);
        crate::ui::close_tray_menu();
        crate::trim_memory();
        pump(150);
        let (private, _, commit) = crate::mem_counters();
        commits.push((mb(private), mb(commit)));
    }
    let grow = commits[5].1 - commits[1].1;
    line(
        r,
        grow < 1.0,
        "Menu de l'icône ouvert et fermé 6 fois",
        &format!("mémoire réservée {}", commits.iter().map(|(p, c)| format!("{c:.1} Mo ({p:.1})")).collect::<Vec<_>>().join(" → ")),
    );
    idle(r, "au repos après le menu de l'icône");
    let _ = writeln!(r, "MODULES après le menu de l'icône : {}", gpu_modules());
    let _ = writeln!(r);
}

/// Mémoire étape par étape : repos, capture, fenêtre (rendu logiciel puis carte graphique), gros envoi.
unsafe fn memory_steps(r: &mut String, hwnd: HWND, dir: &Path) {
    idle(r, "au repos, au démarrage");
    if let Some(img) = crate::capture::grab_virtual_screen(false, false) {
        mem(r, &format!("capture {}x{} en mémoire", img.w, img.h));
        let _ = writeln!(r, "MODULES après la capture : {}", gpu_modules());
        let path = dir.join("memoire-capture.png");
        if let Some(png) = crate::output::encode_png(&img) {
            let _ = std::fs::write(&path, png);
            crate::history::add("Écran", &path.to_string_lossy(), "", Some(&img));
        }
    }
    idle(r, "au repos après une capture");

    for (gpu, how) in [(false, "rendu logiciel"), (true, "carte graphique")] {
        crate::ui::test_use_gpu(gpu);
        crate::ui::test_open(hwnd, crate::ui::Page::Home, false);
        pump(1500);
        mem(r, &format!("fenêtre ouverte, accueil ({how})"));
        let _ = writeln!(r, "MODULES fenêtre ouverte ({how}) : {}", gpu_modules());
        crate::ui::test_open(hwnd, crate::ui::Page::History, false);
        pump(1000);
        mem(r, &format!("fenêtre ouverte, historique ({how})"));
        crate::ui::test_open(hwnd, crate::ui::Page::History, true);
        pump(1000);
        mem(r, &format!("visionneuse ouverte sur la capture ({how})"));
        crate::ui::test_close();
        pump(300);
        idle(r, &format!("au repos après fermeture de la fenêtre ({how})"));
        let _ = writeln!(r, "MODULES après fermeture ({how}) : {}", gpu_modules());
    }
    crate::ui::test_use_gpu(false);

    // Gros fichier : lu par morceaux, la mémoire ne doit presque pas bouger.
    let big = std::env::temp_dir().join("screenapp-memtest.bin");
    let size: usize = 200 << 20;
    let written = std::fs::File::create(&big).and_then(|f| f.set_len(size as u64)).is_ok();
    if let (true, Some((port, server))) = (written, sink_server()) {
        crate::trim_memory();
        let before = crate::mem_counters().2;
        let peak = std::rc::Rc::new(std::cell::Cell::new(before));
        let p2 = peak.clone();
        crate::upload::set_progress(Some(Box::new(move |_, _| p2.set(p2.get().max(crate::mem_counters().2)))));
        let t = std::time::Instant::now();
        let res = crate::upload::Data::file(&big).map(|d| crate::upload::post_raw(&format!("http://127.0.0.1:{port}/"), &d));
        crate::upload::set_progress(None);
        let got = server.join().unwrap_or(0);
        let extra = (peak.get().saturating_sub(before)) as f32 / 1_048_576.0;
        let ok = matches!(res, Some(Ok((200, _)))) && got == size as u64 && extra < 16.0;
        line(
            r,
            ok,
            "Envoi d'un fichier de 200 Mo (serveur local)",
            &format!("{} Mo reçus en {} ms, mémoire en plus pendant l'envoi : {extra:.1} Mo", got >> 20, t.elapsed().as_millis()),
        );
    } else {
        line(r, false, "Envoi d'un fichier de 200 Mo (serveur local)", "préparation impossible");
    }
    let _ = std::fs::remove_file(&big);
    idle(r, "au repos après le gros envoi");
    let _ = writeln!(r);
}

pub fn run(hwnd: HWND, dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    OUT.with(|o| *o.borrow_mut() = dir.to_path_buf());
    let mut r = String::new();
    let _ = writeln!(r, "ScreenApp {} : test automatique\n", env!("CARGO_PKG_VERSION"));
    unsafe { memory_steps(&mut r, hwnd, dir) };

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

    // Démarrage avec Windows en administrateur (tâche planifiée).
    let (ok, detail) = crate::autostart::selftest();
    line(&mut r, ok, "Tâche « démarrer en administrateur »", &detail);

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
        let res = crate::upload::send(&dest, kind, name, &crate::upload::Data::Mem(data), "");
        let ms = t.elapsed().as_millis();
        match res {
            Ok(link) => line(&mut r, true, &format!("Envoi {}", dest.name()), &format!("{link} ({ms} ms)")),
            Err(e) => line(&mut r, false, &format!("Envoi {}", dest.name()), &e),
        }
    }
    for dest in [Dest::Imgbb, Dest::Imgur] {
        let res = crate::upload::send(&dest, Kind::Image, "selftest.png", &crate::upload::Data::Mem(png.clone()), "");
        line(&mut r, res.is_err(), &format!("{} sans clé (doit refuser proprement)", dest.name()), &res.err().unwrap_or_else(|| "accepté ?".into()));
    }

    // Sélection de zone avec la barre, puis la palette.
    if let Some(img) = &full {
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetTimer(std::ptr::null_mut(), 0, 1200, Some(overlay_timer)) };
        let t = std::time::Instant::now();
        let res = crate::overlay::select_region(img.clone(), false);
        let detail = same_as_source(&res, img);
        let ok = detail.ends_with("identiques à l'écran") && STEP.with(|s| s.get()) >= 8;
        line(&mut r, ok, "Sélection avec la barre (barre, palette, texte saisi, zone tracée)", &format!("{detail} ; fermée en {} ms", t.elapsed().as_millis()));
        // Sélection classique : capture directe de la zone, sans la barre.
        let mut c = crate::config::get();
        c.capture_toolbar = false;
        crate::config::set_current(c.clone());
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetTimer(std::ptr::null_mut(), 0, 800, Some(pick_timer)) };
        let res = crate::overlay::select_region(img.clone(), false);
        let detail = same_as_source(&res, img);
        line(&mut r, detail.ends_with("identiques à l'écran"), "Sélection classique (zone tracée)", &detail);
        c.capture_toolbar = true;
        crate::config::set_current(c);
        // Texte d'une zone : la zone tracée est rendue pour être lue, pas enregistrée.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetTimer(std::ptr::null_mut(), 0, 800, Some(pick_timer)) };
        let res = crate::overlay::select_text(img.clone());
        let asked = crate::overlay::take_text_request();
        let detail = same_as_source(&res, img);
        line(&mut r, asked && detail.ends_with("identiques à l'écran"), "Sélection en mode texte", &format!("{detail} ; lecture demandée : {}", if asked { "oui" } else { "non" }));
    }

    // Lecture du texte (OCR de Windows) sur une image d'exemple, et mémoire autour.
    unsafe { ocr_steps(&mut r) };

    // Barre de titre intégrée, puis menu de l'icône dessiné par l'app.
    unsafe { idle(&mut r, "au repos avant le test de la barre de titre") };
    for (ok, what, detail) in crate::ui::test_titlebar(hwnd, dir) {
        line(&mut r, ok, &what, &detail);
    }
    unsafe { idle(&mut r, "au repos après le test de la barre de titre") };
    unsafe { tray_steps(&mut r, hwnd, dir) };

    // Notifications : aperçu (2 tailles), icône standard, avertissement. Photo de l'écran après chacune.
    unsafe {
        crate::add_tray_icon(hwnd);
        pump(800);
        for (label, scale) in [("apercu-x2", 2), ("apercu-x1", 1), ("standard", 0)] {
            crate::set_note_image(Some(sample(200, 120)));
            let ok = crate::balloon(hwnd, &format!("Test {label}"), "ScreenApp", windows_sys::Win32::UI::Shell::NIIF_INFO, scale);
            line(&mut r, ok, &format!("Notification {label}"), if ok { "acceptée par Windows" } else { "refusée" });
            pump(3000);
            save_screen(&format!("notification-{label}.png"));
        }
        crate::notify_always(hwnd, "Test avertissement", "ScreenApp");
        pump(3000);
        save_screen("notification-warning.png");
    }

    let _ = std::fs::write(dir.join("selftest.txt"), &r);
    let log = crate::config::data_dir().join("screenapp.log");
    let _ = std::fs::copy(&log, dir.join("screenapp.log"));
}
