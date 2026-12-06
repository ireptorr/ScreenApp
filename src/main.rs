//! ScreenApp : outil de capture d'écran ultra léger pour Windows.
//! Une icône dans la zone de notification, des raccourcis globaux, une fenêtre
//! de réglages qui n'existe que lorsqu'elle est ouverte.

#![windows_subsystem = "windows"]

mod annotate;
mod autostart;
mod capture;
mod config;
mod dxgi;
mod hotkeys;
mod log;
mod output;
mod overlay;
mod toolbar;
mod ui;
mod update;
mod upload;
mod util;

use config::{Config, Upload};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::ptr::{null, null_mut};
use upload::Target;
use util::{copy_wide, loword, wide};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_SNAPSHOT;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const WM_UPLOAD_DONE: u32 = WM_APP + 3; // lParam = Box<Result<String, String>>

pub const CMD_REGION: usize = 10;
pub const CMD_FULL: usize = 11;
pub const CMD_FOLDER: usize = 12;
pub const CMD_OPEN: usize = 13;
pub const CMD_QUIT: usize = 14;
pub const CMD_SETTINGS: usize = 15;
const ID_SEND_LAST_IMGUR: usize = 20;
const ID_SEND_LAST_CATBOX: usize = 21;
const ID_SEND_LAST_LITTER: usize = 22;
pub const CMD_SEND_FILE_CATBOX: usize = 23;
pub const CMD_SEND_FILE_LITTER: usize = 24;
pub const CMD_SEND_TEXT: usize = 25;

static MAIN: AtomicIsize = AtomicIsize::new(0);

/// Dernière capture, gardée pour « Envoyer vers… ».
struct Last {
    name: String,
    png: Vec<u8>,
}

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static LAST: RefCell<Option<Last>> = const { RefCell::new(None) };
    static CLICK_OPENS: RefCell<Option<String>> = const { RefCell::new(None) }; // clic sur la notif
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static UPDATE: RefCell<update::Status> = const { RefCell::new(update::Status::Idle) };
}

fn cfg() -> Config {
    config::get()
}

/// Appelé après chaque changement de réglages.
pub fn on_config_changed() {
    unsafe { refresh_tip(MAIN.load(Relaxed) as HWND) };
    ui::refresh();
}

fn main() {
    log::install_panic_hook();
    let background = std::env::args().any(|a| a == "--tray");
    unsafe {
        // Une seule instance : relancer l'app rouvre simplement sa fenêtre.
        let mutex = CreateMutexW(null(), 1, wide("Local\\ScreenAppSingleInstance").as_ptr());
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(wide("ScreenAppMain").as_ptr(), null());
            if !other.is_null() && !background {
                AllowSetForegroundWindow(u32::MAX); // ASFW_ANY
                PostMessageW(other, WM_COMMAND, CMD_OPEN, 0);
            }
            return;
        }
        enable_dark_menus();

        let hinst = GetModuleHandleW(null());
        let class = wide("ScreenAppMain");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);
        TASKBAR_CREATED.with(|t| t.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())));

        // Fenêtre invisible qui reçoit les raccourcis et les clics sur l'icône.
        let hwnd = CreateWindowExW(
            0, class.as_ptr(), wide("ScreenApp").as_ptr(), 0,
            0, 0, 0, 0, null_mut(), null_mut(), hinst, null(),
        );
        if hwnd.is_null() {
            log::line("Impossible de créer la fenêtre principale");
            return;
        }
        MAIN.store(hwnd as isize, Relaxed);

        let first_run = Config::load().is_none();
        let config = Config::load().unwrap_or_default();
        config.save();
        hotkeys::set(config.hk_region, config.hk_full);
        config::set_current(config.clone());
        log::line(&format!(
            "Démarrage v{} ; zone={} ; écran={} ; Outil Capture Windows sur Impr. écran={}",
            env!("CARGO_PKG_VERSION"),
            config::hotkey_text(config.hk_region),
            config::hotkey_text(config.hk_full),
            autostart::snipping_on_printscreen()
        ));

        add_tray_icon(hwnd);
        if hotkeys::start(hwnd) {
            log::line("Hook clavier installé");
        } else {
            log::line(&format!("ÉCHEC du hook clavier (erreur {})", GetLastError()));
            notify_always(hwnd, "Raccourcis indisponibles", "Les captures restent accessibles depuis l'icône.");
        }
        if first_run {
            // Impr. écran doit revenir à ScreenApp et pas à l'Outil Capture de Windows.
            if config.hk_region.vk == VK_SNAPSHOT as u32 && autostart::snipping_on_printscreen() {
                autostart::set_snipping_on_printscreen(false);
                log::line("Outil Capture Windows désactivé sur Impr. écran (premier lancement)");
            }
        }
        if !background {
            ui::open(hwnd, None);
        }
        update::check(hwnd, true);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        remove_tray_icon(hwnd);
        CloseHandle(mutex);
    }
}

/// Menus contextuels en thème sombre (API non documentée mais stable d'uxtheme).
unsafe fn enable_dark_menus() {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let lib = LoadLibraryW(wide("uxtheme.dll").as_ptr());
    if lib.is_null() {
        return;
    }
    if let Some(f) = GetProcAddress(lib, 135 as _) {
        let set_preferred_app_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
        set_preferred_app_mode(1); // AllowDark
    }
    if let Some(f) = GetProcAddress(lib, 136 as _) {
        let flush: unsafe extern "system" fn() = std::mem::transmute(f);
        flush();
    }
}

/// Mémoire physique utilisée par l'app, en Mo.
pub fn memory_mb() -> f32 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) != 0 {
            pmc.WorkingSetSize as f32 / 1_048_576.0
        } else {
            0.0
        }
    }
}

pub fn open_url(url: &str) {
    unsafe { open_path(url) };
}

/// Sélecteur de dossier Windows.
pub fn pick_folder(owner: HWND) -> Option<String> {
    use windows_sys::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let title = wide("Dossier où enregistrer les captures");
        let mut bi: BROWSEINFOW = std::mem::zeroed();
        bi.hwndOwner = owner;
        bi.lpszTitle = title.as_ptr();
        bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) != 0;
        CoTaskMemFree(pidl as _);
        if !ok {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

pub fn update_status() -> update::Status {
    UPDATE.with(|u| u.borrow().clone())
}

pub fn check_update() {
    update::check(MAIN.load(Relaxed) as HWND, false);
}

pub fn install_update() {
    if let update::Status::Available { version, url } = update_status() {
        update::install(MAIN.load(Relaxed) as HWND, version, url);
    }
}

/// Notification d'information affichée même si les notifications sont coupées.
pub fn notify_always_info(title: &str, text: &str) {
    unsafe {
        CLICK_OPENS.with(|c| *c.borrow_mut() = None);
        show_balloon(MAIN.load(Relaxed) as HWND, title, text, NIIF_INFO);
    }
}

unsafe fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

unsafe fn update_tip(nid: &mut NOTIFYICONDATAW) {
    let c = cfg();
    copy_wide(
        &mut nid.szTip,
        &format!(
            "ScreenApp\n{} : zone\n{} : écran entier",
            config::hotkey_text(c.hk_region),
            config::hotkey_text(c.hk_full)
        ),
    );
}

unsafe fn add_tray_icon(hwnd: HWND) {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = LoadImageW(
        GetModuleHandleW(null()),
        1 as _, // icône n°1 des ressources
        IMAGE_ICON,
        GetSystemMetrics(SM_CXSMICON),
        GetSystemMetrics(SM_CYSMICON),
        0,
    ) as HICON;
    if nid.hIcon.is_null() {
        nid.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
    }
    update_tip(&mut nid);
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn refresh_tip(hwnd: HWND) {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_TIP;
    update_tip(&mut nid);
    Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let nid = tray_data(hwnd);
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

/// Notification Windows (ignorée si désactivée dans les paramètres).
unsafe fn notify(hwnd: HWND, title: &str, text: &str, opens: Option<String>) {
    if cfg().notify {
        CLICK_OPENS.with(|c| *c.borrow_mut() = opens);
        show_balloon(hwnd, title, text, NIIF_INFO);
    }
}

/// Notification affichée même si désactivée (erreurs).
unsafe fn notify_always(hwnd: HWND, title: &str, text: &str) {
    CLICK_OPENS.with(|c| *c.borrow_mut() = None);
    show_balloon(hwnd, title, text, NIIF_WARNING);
}

unsafe fn show_balloon(hwnd: HWND, title: &str, text: &str, icon: u32) {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = icon | NIIF_NOSOUND;
    copy_wide(&mut nid.szInfoTitle, title);
    copy_wide(&mut nid.szInfo, text);
    Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn do_capture(hwnd: HWND, region: bool) {
    if BUSY.with(|b| b.replace(true)) {
        return;
    }
    let c = cfg();
    log::line(if region { "Capture zone demandée" } else { "Capture écran entier demandée" });
    let t0 = std::time::Instant::now();
    let grabbed = capture::grab_virtual_screen();
    log::line(&format!(
        "Écran lu en {} ms : {}",
        t0.elapsed().as_millis(),
        grabbed.as_ref().map(|i| format!("{}x{}", i.w, i.h)).unwrap_or_else(|| "ÉCHEC".into())
    ));
    if let Some(full) = grabbed {
        let img = if region { overlay::select_region(&full, c.annotate) } else { Some(full) };
        if img.is_none() {
            log::line("Sélection annulée");
        }
        if let Some(img) = img.filter(|i| i.w > 0 && i.h > 0) {
            let d = output::deliver(hwnd, &img, c.save.then_some(c.folder.as_str()));
            log::line(&format!(
                "Capture {}x{} livrée ; fichier : {}",
                img.w,
                img.h,
                d.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "aucun".into())
            ));
            if d.save_error {
                notify_always(hwnd, "Capture copiée", "Mais impossible d'enregistrer le fichier dans le dossier choisi.");
            } else {
                let opens = d.path.as_ref().map(|p| p.to_string_lossy().into_owned());
                let text = match &d.path {
                    Some(_) => format!("{}.png enregistrée.\nCliquer pour l'ouvrir.", d.name),
                    None => "Prête à coller avec Ctrl+V.".to_string(),
                };
                notify(hwnd, "Capture copiée", &text, opens);
            }
            if let Some(png) = d.png {
                let auto = match c.upload {
                    Upload::None => None,
                    Upload::Imgur => Some(Target::Imgur(c.imgur_id.clone())),
                    Upload::Catbox => Some(Target::Catbox),
                    Upload::Litterbox => Some(Target::Litterbox),
                };
                if let Some(t) = auto {
                    start_upload(hwnd, t, format!("{}.png", d.name), png.clone());
                }
                LAST.with(|l| *l.borrow_mut() = Some(Last { name: d.name, png }));
            }
        }
    }
    BUSY.with(|b| b.set(false));
}

/// Envoi en arrière-plan ; le résultat revient par WM_UPLOAD_DONE.
fn start_upload(hwnd: HWND, target: Target, name: String, data: Vec<u8>) {
    let h = hwnd as isize;
    std::thread::spawn(move || {
        let r: Result<String, String> = upload::send(&target, &name, &data);
        let boxed = Box::into_raw(Box::new(r));
        unsafe {
            if PostMessageW(h as HWND, WM_UPLOAD_DONE, 0, boxed as LPARAM) == 0 {
                drop(Box::from_raw(boxed));
            }
        }
    });
}

unsafe fn open_path(path: &str) {
    let p = wide(path);
    ShellExecuteW(null_mut(), wide("open").as_ptr(), p.as_ptr(), null(), null(), SW_SHOWNORMAL);
}

unsafe fn pick_file(hwnd: HWND) -> Option<String> {
    let mut buf = vec![0u16; 2048];
    let filter: Vec<u16> = "Tous les fichiers\0*.*\0Images\0*.png;*.jpg;*.jpeg;*.gif;*.webp\0Vidéos\0*.mp4;*.webm;*.mkv;*.mov\0\0"
        .encode_utf16()
        .collect();
    let title = wide("Fichier à envoyer");
    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER;
    if GetOpenFileNameW(&mut ofn) == 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&buf[..n]))
}

unsafe fn send_last(hwnd: HWND, target: Target) {
    match LAST.with(|l| l.borrow().as_ref().map(|l| (format!("{}.png", l.name), l.png.clone()))) {
        Some((name, png)) => {
            notify(hwnd, &format!("Envoi vers {}…", target.name()), &name, None);
            start_upload(hwnd, target, name, png);
        }
        None => notify_always(hwnd, "Aucune capture", "Fais d'abord une capture."),
    }
}

unsafe fn send_file(hwnd: HWND, target: Target) {
    let Some(path) = pick_file(hwnd) else { return };
    let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let limit: u64 = match target {
        Target::Litterbox => 1000 << 20,
        _ => 200 << 20,
    };
    match std::fs::metadata(&path) {
        Ok(m) if m.len() > limit => {
            notify_always(hwnd, "Fichier trop gros", &format!("{} accepte {} Mo maximum.", target.name(), limit >> 20));
        }
        Ok(_) => match std::fs::read(&path) {
            Ok(data) => {
                notify(hwnd, &format!("Envoi vers {}…", target.name()), &name, None);
                start_upload(hwnd, target, name, data);
            }
            Err(_) => notify_always(hwnd, "Lecture impossible", &name),
        },
        Err(_) => notify_always(hwnd, "Fichier introuvable", &name),
    }
}

unsafe fn send_text(hwnd: HWND) {
    match output::clipboard_text(hwnd).filter(|t| !t.trim().is_empty()) {
        Some(t) => {
            notify(hwnd, "Envoi vers paste.rs…", "Texte du presse-papiers", None);
            start_upload(hwnd, Target::PasteRs, "texte.txt".into(), t.into_bytes());
        }
        None => notify_always(hwnd, "Rien à envoyer", "Le presse-papiers ne contient pas de texte."),
    }
}

unsafe fn show_menu(hwnd: HWND) {
    let c = cfg();
    let add = |menu: HMENU, id: usize, text: &str, flags: u32| {
        AppendMenuW(menu, MF_STRING | flags, id, wide(text).as_ptr());
    };
    let has_last = LAST.with(|l| l.borrow().is_some());
    let last_flag = if has_last { 0 } else { MF_GRAYED };

    let send = CreatePopupMenu();
    if !c.imgur_id.is_empty() {
        add(send, ID_SEND_LAST_IMGUR, "Dernière capture → Imgur", last_flag);
    }
    add(send, ID_SEND_LAST_CATBOX, "Dernière capture → Catbox", last_flag);
    add(send, ID_SEND_LAST_LITTER, "Dernière capture → Litterbox (72 h)", last_flag);
    AppendMenuW(send, MF_SEPARATOR, 0, null());
    add(send, CMD_SEND_FILE_CATBOX, "Un fichier ou une vidéo → Catbox…", 0);
    add(send, CMD_SEND_FILE_LITTER, "Un fichier ou une vidéo → Litterbox (72 h)…", 0);
    AppendMenuW(send, MF_SEPARATOR, 0, null());
    add(send, CMD_SEND_TEXT, "Texte du presse-papiers → paste.rs", 0);

    let menu = CreatePopupMenu();
    add(menu, CMD_REGION, &format!("Capturer une zone\t{}", config::hotkey_text(c.hk_region)), 0);
    add(menu, CMD_FULL, &format!("Capturer l'écran entier\t{}", config::hotkey_text(c.hk_full)), 0);
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_POPUP, send as usize, wide("Envoyer vers…").as_ptr());
    add(menu, CMD_FOLDER, "Ouvrir le dossier des captures", if c.save { 0 } else { MF_GRAYED });
    add(menu, CMD_OPEN, "Ouvrir ScreenApp", 0);
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    add(menu, CMD_QUIT, "Quitter", 0);
    SetMenuDefaultItem(menu, CMD_OPEN as u32, 0);

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd); // sinon le menu ne se ferme pas en cliquant ailleurs
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, 0, hwnd, null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu); // détruit aussi le sous-menu
    if cmd != 0 {
        on_command(hwnd, cmd as usize);
    }
}

unsafe fn on_command(hwnd: HWND, id: usize) {
    let c = cfg();
    match id {
        CMD_REGION => do_capture(hwnd, true),
        CMD_FULL => do_capture(hwnd, false),
        CMD_FOLDER => {
            let _ = std::fs::create_dir_all(&c.folder);
            open_path(&c.folder);
        }
        CMD_OPEN | CMD_SETTINGS => ui::open(hwnd, None),
        ID_SEND_LAST_IMGUR => send_last(hwnd, Target::Imgur(c.imgur_id)),
        ID_SEND_LAST_CATBOX => send_last(hwnd, Target::Catbox),
        ID_SEND_LAST_LITTER => send_last(hwnd, Target::Litterbox),
        CMD_SEND_FILE_CATBOX => send_file(hwnd, Target::Catbox),
        CMD_SEND_FILE_LITTER => send_file(hwnd, Target::Litterbox),
        CMD_SEND_TEXT => send_text(hwnd),
        CMD_QUIT => {
            log::line("Fermeture demandée");
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        hotkeys::WM_HOTKEY_HIT => {
            log::line(&format!("Raccourci {} reçu ({})", wp, if lp == 1 { "relâchement" } else { "appui" }));
            match wp {
                1 => do_capture(hwnd, true),
                2 => do_capture(hwnd, false),
                _ => {}
            }
            0
        }
        update::WM_UPDATE_STATUS => {
            let st = *Box::from_raw(lp as *mut update::Status);
            match &st {
                update::Status::Available { version, .. } if !ui::is_visible() => {
                    notify(hwnd, &format!("ScreenApp {version} est disponible"), "Ouvre l'app (onglet À propos) pour l'installer en un clic.", None);
                }
                update::Status::Failed(e) => log::line(&format!("Mise à jour : {e}")),
                _ => {}
            }
            UPDATE.with(|u| *u.borrow_mut() = st);
            ui::refresh();
            0
        }
        WM_UPLOAD_DONE => {
            let r = *Box::from_raw(lp as *mut Result<String, String>);
            match r {
                Ok(link) => {
                    output::copy_text(hwnd, &link);
                    notify(hwnd, "Lien copié", &format!("{link}\nCliquer pour l'ouvrir."), Some(link.clone()));
                }
                Err(e) => notify_always(hwnd, "Échec de l'envoi", &e),
            }
            0
        }
        WM_TRAY => {
            match loword(lp as usize) {
                WM_LBUTTONUP => ui::open(hwnd, None),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                NIN_BALLOONUSERCLICK => {
                    if let Some(p) = CLICK_OPENS.with(|f| f.borrow().clone()) {
                        open_path(&p);
                    }
                }
                _ => {}
            }
            0
        }
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            if lp == 1 && (id == CMD_REGION || id == CMD_FULL) {
                // Lancée depuis la fenêtre : on attend qu'elle ait disparu de l'écran.
                std::thread::sleep(std::time::Duration::from_millis(250));
                on_command(hwnd, id);
                ui::show_again();
            } else {
                on_command(hwnd, id);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ if msg != 0 && msg == TASKBAR_CREATED.with(|t| t.get()) => {
            // L'explorateur a redémarré : on remet l'icône.
            add_tray_icon(hwnd);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
