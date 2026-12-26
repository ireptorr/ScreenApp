//! ScreenApp : outil de capture d'écran ultra léger pour Windows.
//! Une icône dans la zone de notification, des raccourcis globaux, une fenêtre
//! de réglages qui n'existe que lorsqu'elle est ouverte.

#![windows_subsystem = "windows"]

mod annotate;
mod autostart;
mod capture;
mod i18n;
mod shellmenu;
mod config;
mod dxgi;
mod history;
mod hotkeys;
mod json;
mod log;
mod ocr;
mod ocrlab;
mod output;
mod overlay;
mod recorder;
mod scroller;
mod selftest;
mod stitch;
mod toolbar;
mod translate;
mod ui;
mod update;
mod upload;
mod util;

use config::Config;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::ptr::{null, null_mut};
use upload::{Dest, Kind};
use util::{copy_wide, loword, wide};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CreateMutexW, Sleep};
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_SNAPSHOT;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const WM_UPLOAD_DONE: u32 = WM_APP + 3; // lParam = Box<UploadDone>

struct UploadDone {
    result: Result<String, String>,
    test: bool,
    name: String,
}

pub const CMD_REGION: usize = 10;
pub const CMD_FULL: usize = 11;
pub const CMD_FOLDER: usize = 12;
pub const CMD_OPEN: usize = 13;
pub const CMD_QUIT: usize = 14;
pub const CMD_SETTINGS: usize = 15;
pub const CMD_GIF: usize = 16;
pub const CMD_HISTORY: usize = 17;
pub const ID_SEND_LAST: usize = 20;
pub const CMD_SEND_FILE: usize = 23;
pub const CMD_UPLOAD_PAGE: usize = 24;
pub const CMD_SEND_TEXT: usize = 25;
pub const CMD_TEXT: usize = 26;

static MAIN: AtomicIsize = AtomicIsize::new(0);

/// Dernière capture, gardée pour « Envoyer vers… » : son fichier si elle est enregistrée
/// (rien en mémoire), sinon l'image encodée.
struct Last {
    name: String,
    data: upload::Data,
}

thread_local! {
    /// Écran lu pendant qu'un menu était ouvert, utilisé par la capture qui suit.
    static PRE_GRAB: std::cell::RefCell<Option<(capture::Image, Option<RECT>)>> = const { std::cell::RefCell::new(None) };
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
    i18n::apply(&cfg().lang);
    ui::apply_theme();
    shellmenu::install();
    unsafe { refresh_tip(MAIN.load(Relaxed) as HWND) };
    ui::refresh();
}

/// Passe la demande de ce lancement à l'instance déjà ouverte : fichier à envoyer
/// (clic droit de l'Explorateur) ou fenêtre à rouvrir.
unsafe fn forward(other: HWND, upload_arg: &Option<(String, String)>, background: bool) {
    if other.is_null() {
        return;
    }
    if let Some((dest, path)) = upload_arg {
        // Clic droit « Envoyer avec ScreenApp » : on passe le fichier à l'instance déjà lancée.
        let text: Vec<u16> = format!("{dest}\n{path}").encode_utf16().collect();
        let cds = windows_sys::Win32::System::DataExchange::COPYDATASTRUCT {
            dwData: COPYDATA_UPLOAD,
            cbData: (text.len() * 2) as u32,
            lpData: text.as_ptr() as _,
        };
        SendMessageW(other, WM_COPYDATA, 0, &cds as *const _ as isize);
    } else if !background {
        AllowSetForegroundWindow(u32::MAX); // ASFW_ANY
        PostMessageW(other, WM_COMMAND, CMD_OPEN, 0);
    }
}

fn main() {
    log::install_panic_hook();
    // Relance en administrateur demandée par ScreenApp elle-même (une fenêtre UAC) pour créer
    // ou retirer la tâche de démarrage.
    if let Some(mode) = std::env::args().skip_while(|a| a != "--admin-task").nth(1) {
        std::process::exit(autostart::admin_task(&mode));
    }
    if let Some(d) = std::env::args().skip_while(|a| a != "--lab").nth(1) {
        ocrlab::run(&d);
        return;
    }
    let upload_arg = shellmenu::args();
    let background = std::env::args().any(|a| a == "--tray") || upload_arg.is_some();
    unsafe {
        // Une seule instance : relancer l'app rouvre simplement sa fenêtre.
        let mutex = CreateMutexW(null(), 1, wide("Local\\ScreenAppSingleInstance").as_ptr());
        let shooting = std::env::args().any(|a| a == "--shots" || a == "--selftest");
        if !shooting && (mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS) {
            let other = FindWindowW(wide("ScreenAppMain").as_ptr(), null());
            forward(other, &upload_arg, background);
            return;
        }
        // Démarrage avec Windows en administrateur : si la tâche planifiée existe, c'est elle qui
        // lance ScreenApp (en admin, sans UAC) et ce processus lui passe simplement la demande.
        let mut mutex = mutex;
        if !shooting {
            if let autostart::Launch::ViaTask = autostart::on_launch() {
                CloseHandle(mutex);
                if autostart::run_task() {
                    for _ in 0..100 {
                        let other = FindWindowW(wide("ScreenAppMain").as_ptr(), null());
                        if !other.is_null() {
                            Sleep(300); // le temps qu'elle accepte les messages de ce processus
                            forward(other, &upload_arg, background);
                            return;
                        }
                        Sleep(100);
                    }
                    log::line("ScreenApp n'a pas démarré via la tâche planifiée : lancement normal");
                }
                mutex = CreateMutexW(null(), 1, wide("Local\\ScreenAppSingleInstance").as_ptr());
                if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
                    forward(FindWindowW(wide("ScreenAppMain").as_ptr(), null()), &upload_arg, background);
                    return;
                }
            }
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
        // Fenêtre cachée de type « outil » : elle reçoit les messages (icône, raccourcis) sans faire
        // apparaître ScreenApp comme une app à déplier dans le Gestionnaire des tâches.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW, class.as_ptr(), wide("ScreenApp").as_ptr(), WS_POPUP,
            0, 0, 0, 0, null_mut(), null_mut(), hinst, null(),
        );
        if hwnd.is_null() {
            log::line("Impossible de créer la fenêtre principale");
            return;
        }
        MAIN.store(hwnd as isize, Relaxed);
        // En administrateur, Windows bloque les messages des processus normaux (UIPI) : on laisse
        // passer ceux d'un second lancement, de l'icône, de l'Explorateur et de l'installateur.
        for m in [WM_COPYDATA, WM_COMMAND, WM_TRAY, TASKBAR_CREATED.with(|t| t.get())] {
            ChangeWindowMessageFilterEx(hwnd, m, MSGFLT_ALLOW, null_mut());
        }

        let shots = std::env::args().skip_while(|a| a != "--shots").nth(1);
        let selftest = std::env::args().skip_while(|a| a != "--selftest").nth(1);
        let shots = shots.or_else(|| selftest.clone().map(|_| String::new()));
        let first_run = Config::load().is_none() && shots.is_none();
        let mut config = Config::load().unwrap_or_default();
        if shots.is_some() {
            config.welcome_done = true;
        } else {
            config.save();
        }
        hotkeys::set(config.hotkeys());
        config::set_current(config.clone());
        i18n::apply(&config.lang);
        ui::apply_theme();
        log::line(&format!(
            "Démarrage v{} ; zone={} ; écran={} ; Outil Capture Windows sur Impr. écran={}",
            env!("CARGO_PKG_VERSION"),
            config::hotkey_text(config.hk_region),
            config::hotkey_text(config.hk_full),
            autostart::snipping_on_printscreen()
        ));

        if let Some(dir) = selftest {
            selftest::run(hwnd, std::path::Path::new(&dir));
            CloseHandle(mutex);
            return;
        }
        if let Some(dir) = shots {
            ui::shots(hwnd, std::path::Path::new(&dir));
            CloseHandle(mutex);
            return;
        }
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
        if shots.is_none() {
            shellmenu::install();
        }
        if let Some((dest, path)) = &upload_arg {
            send_path(hwnd, dest, path);
        }
        if !ui::is_visible() {
            trim_memory(); // démarrage en arrière-plan : l'app retombe tout de suite au minimum
        }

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

/// Mémoire utilisée par l'app, en Mo : la même mesure que la colonne « Mémoire » du Gestionnaire
/// des tâches (pages privées en mémoire vive), ou l'ensemble de travail sur les anciens Windows.
pub fn memory_mb() -> f32 {
    mem_counters().0 as f32 / 1_048_576.0
}

/// (privé en mémoire vive, ensemble de travail, mémoire réservée), en octets.
pub fn mem_counters() -> (usize, usize, usize) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, pmc.cb) != 0 {
            let private = if pmc.PrivateWorkingSetSize > 0 { pmc.PrivateWorkingSetSize } else { pmc.WorkingSetSize };
            return (private, pmc.WorkingSetSize, pmc.PrivateUsage);
        }
        let mut old: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        old.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut old, old.cb) != 0 {
            return (old.WorkingSetSize, old.WorkingSetSize, old.PagefileUsage);
        }
        (0, 0, 0)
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
            "ScreenApp\nClic : capturer une zone\n{} : zone · {} : écran",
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

const WM_UPLOAD_PROGRESS: u32 = WM_APP + 8;
const WM_OCR_DONE: u32 = WM_APP + 9; // lParam = Box<Result<String, String>>

/// Lit le texte de la zone sur un fil à part (le moteur de Windows y est chargé puis libéré).
fn start_ocr(hwnd: HWND, img: capture::Image) {
    log::line(&format!("Lecture du texte d'une zone {}x{}", img.w, img.h));
    let h = hwnd as isize;
    std::thread::spawn(move || {
        let r = ocr::run(img);
        let boxed = Box::into_raw(Box::new(r));
        unsafe {
            if PostMessageW(h as HWND, WM_OCR_DONE, 0, boxed as LPARAM) == 0 {
                drop(Box::from_raw(boxed));
            }
        }
    });
}

/// Début d'un texte pour une notification (Windows coupe au-delà d'environ 200 caractères).
fn excerpt(text: &str) -> String {
    let mut s: String = text.chars().take(180).collect();
    if s.len() < text.len() {
        s.push('…');
    }
    s
}

/// Fin de lecture : le texte part dans le presse-papiers.
unsafe fn ocr_done(hwnd: HWND, r: Result<String, String>) {
    match r {
        Ok(text) if !text.trim().is_empty() => {
            output::copy_text(hwnd, &text);
            let lines = text.lines().count();
            log::line(&format!("Texte copié : {} caractères, {lines} ligne(s)", text.chars().count()));
            notify(hwnd, "Texte copié", &excerpt(&text), None);
        }
        Ok(_) => notify_always(hwnd, "Aucun texte trouvé", "Essaie une zone plus grande ou un texte plus net."),
        Err(e) => {
            log::line(&format!("Lecture du texte : {e}"));
            notify_always(hwnd, "Texte non lu", &e);
        }
    }
    trim_memory();
}

thread_local! {
    static UPLOAD_NAME: RefCell<String> = const { RefCell::new(String::new()) };
}

thread_local! {
    static PROGRESS_ICON: std::cell::Cell<HICON> = const { std::cell::Cell::new(null_mut()) };
}

/// Icône de la zone de notification avec une barre de progression ambre (None = icône normale).
unsafe fn tray_progress(hwnd: HWND, pct: Option<u32>, name: &str) {
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC, SelectObject, DIB_RGB_COLORS};
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_ICON | NIF_TIP;
    let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
    let base = LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, w, h, 0) as HICON;
    let old = PROGRESS_ICON.with(|c| c.replace(null_mut()));
    match pct {
        None => {
            nid.hIcon = base;
            update_tip(&mut nid);
        }
        Some(p) => {
            // Icône de l'app, puis une barre en bas : piste sombre, remplissage ambre.
            let screen = GetDC(null_mut());
            let dc = CreateCompatibleDC(screen);
            let bi = capture::bitmap_info(w, -h);
            let mut bits: *mut core::ffi::c_void = null_mut();
            let color = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let mask = CreateBitmap(w, h, 1, 1, null());
            ReleaseDC(null_mut(), screen);
            let o = SelectObject(dc, color);
            DrawIconEx(dc, 0, 0, base, w, h, 0, null_mut(), DI_NORMAL);
            GdiFlush();
            let px = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
            let bar_h = (h / 4).max(3);
            let fill = (w * p as i32 / 100).clamp(1, w);
            for y in h - bar_h..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    let c: [u8; 4] = if x < fill { [0x42, 0xA9, 0xFC, 255] } else { [0x14, 0x17, 0x19, 255] };
                    px[i..i + 4].copy_from_slice(&c);
                }
            }
            SelectObject(dc, o);
            DeleteDC(dc);
            let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
            nid.hIcon = CreateIconIndirect(&info);
            DeleteObject(color);
            DeleteObject(mask);
            DestroyIcon(base);
            PROGRESS_ICON.with(|c| c.set(nid.hIcon));
            copy_wide(&mut nid.szTip, &format!("ScreenApp\nEnvoi en cours : {p} %\n{name}"));
        }
    }
    Shell_NotifyIconW(NIM_MODIFY, &nid);
    if !old.is_null() {
        DestroyIcon(old);
    }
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
    } else {
        set_note_image(None); // aperçu préparé mais inutile : libéré tout de suite
    }
}

/// Notification affichée même si désactivée (erreurs).
unsafe fn notify_always(hwnd: HWND, title: &str, text: &str) {
    CLICK_OPENS.with(|c| *c.borrow_mut() = None);
    show_balloon(hwnd, title, text, NIIF_WARNING);
}

/// Taille maximale (pixels) des aperçus gardés pour les notifications.
const NOTE_PX: i32 = 256;

thread_local! {
    /// Image de la prochaine notification (aperçu de la capture, miniature du fichier).
    static NOTE_IMG: RefCell<Option<capture::Image>> = const { RefCell::new(None) };
    /// Miniatures des envois en cours, pour la notification de fin.
    static UPLOAD_THUMBS: RefCell<std::collections::HashMap<String, capture::Image>> = RefCell::new(std::collections::HashMap::new());
}

fn set_note_image(img: Option<capture::Image>) {
    NOTE_IMG.with(|n| *n.borrow_mut() = img);
}

fn remember_upload_thumb(name: &str, img: Option<capture::Image>) {
    if let Some(i) = img {
        UPLOAD_THUMBS.with(|m| m.borrow_mut().insert(name.to_string(), i));
    }
}

/// Icône carrée (fond transparent) contenant l'image réduite, pour la notification.
unsafe fn icon_from_image(img: &capture::Image, size: i32) -> HICON {
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, DIB_RGB_COLORS};
    let k = (size as f32 / img.w as f32).min(size as f32 / img.h as f32);
    let (dw, dh) = (((img.w as f32 * k) as i32).max(1), ((img.h as f32 * k) as i32).max(1));
    let (ox, oy) = ((size - dw) / 2, (size - dh) / 2);
    let screen = GetDC(null_mut());
    let bi = capture::bitmap_info(size, -size);
    let mut bits: *mut core::ffi::c_void = null_mut();
    let color = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    ReleaseDC(null_mut(), screen);
    if color.is_null() {
        return null_mut();
    }
    let px = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
    px.fill(0);
    for y in 0..dh {
        let sy = ((y as f32 / k) as i32).min(img.h - 1);
        for x in 0..dw {
            let sx = ((x as f32 / k) as i32).min(img.w - 1);
            let si = ((sy * img.w + sx) * 4) as usize;
            let di = (((y + oy) * size + x + ox) * 4) as usize;
            px[di..di + 3].copy_from_slice(&img.px[si..si + 3]);
            px[di + 3] = 255;
        }
    }
    let mask = CreateBitmap(size, size, 1, 1, null());
    let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let icon = CreateIconIndirect(&info);
    DeleteObject(color);
    DeleteObject(mask);
    icon
}

thread_local! {
    /// Icône de la dernière notification : gardée vivante tant que Windows peut l'afficher.
    static BALLOON_ICON: Cell<isize> = const { Cell::new(0) };
}

unsafe fn show_balloon(hwnd: HWND, title: &str, text: &str, icon: u32) {
    balloon(hwnd, title, text, icon, 2);
}

/// Notification. `scale` : taille de l'aperçu en multiples de SM_CXICON (0 : icône standard).
/// Si Windows refuse l'icône personnalisée, on renvoie la même notification avec l'icône standard.
unsafe fn balloon(hwnd: HWND, title: &str, text: &str, icon: u32, scale: i32) -> bool {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = icon | NIIF_NOSOUND;
    copy_wide(&mut nid.szInfoTitle, &i18n::tr(title));
    copy_wide(&mut nid.szInfo, &i18n::tr(text));
    // Aperçu de la capture si on en a un, sinon le logo de l'app (jamais l'icône « info » de Windows).
    let note = NOTE_IMG.with(|n| n.borrow_mut().take());
    if icon == NIIF_INFO && scale > 0 {
        let size = GetSystemMetrics(SM_CXICON) * scale;
        let made = match &note {
            Some(img) => icon_from_image(img, size),
            None => LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, size, size, 0) as HICON,
        };
        if !made.is_null() {
            let old = BALLOON_ICON.with(|b| b.replace(made as isize));
            if old != 0 {
                DestroyIcon(old as HICON);
            }
            let mut custom = nid;
            custom.hBalloonIcon = made;
            custom.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND;
            if Shell_NotifyIconW(NIM_MODIFY, &custom) != 0 {
                return true;
            }
            log::line(&format!("Notification avec aperçu refusée (erreur {}), icône standard", GetLastError()));
        }
    }
    let ok = Shell_NotifyIconW(NIM_MODIFY, &nid) != 0;
    if !ok {
        log::line(&format!("Notification refusée (erreur {})", GetLastError()));
    }
    ok
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Region,
    Full,
    Window,
    Text, // zone dont on copie le texte (OCR)
}

/// Vrai si ce fil est dans la boucle d'un menu (ou d'un déplacement de fenêtre), qui garde la souris.
unsafe fn in_menu_mode() -> bool {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    let mut gi: GUITHREADINFO = std::mem::zeroed();
    gi.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
    GetGUIThreadInfo(GetCurrentThreadId(), &mut gi) != 0 && gi.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE | GUI_INMOVESIZE | GUI_SYSTEMMENUMODE) != 0
}

unsafe fn do_capture(hwnd: HWND, mode: Mode) {
    // Capture défilante en cours : le raccourci la termine.
    if scroller::is_running() {
        scroller::finish();
        return;
    }
    if BUSY.with(|b| b.replace(true)) {
        return;
    }
    let c = cfg();
    // Fenêtre active : mémorisée avant que quoi que ce soit ne change le focus.
    let pre = PRE_GRAB.with(|g| g.borrow_mut().take());
    let window_rect = match (&pre, mode) {
        (Some((_, r)), Mode::Window) => *r,
        (None, Mode::Window) => foreground_rect(),
        _ => None,
    };
    log::line(match mode {
        Mode::Region => "Capture zone demandée",
        Mode::Full => "Capture écran entier demandée",
        Mode::Window => "Capture fenêtre active demandée",
        Mode::Text => "Texte d'une zone demandé",
    });
    let t0 = std::time::Instant::now();
    let grabbed = match pre {
        Some((img, _)) => Some(img),
        // Lecture du texte : jamais de curseur par-dessus les lettres.
        None => capture::grab_virtual_screen(c.cursor && mode != Mode::Text, c.hide_icons),
    };
    log::line(&format!(
        "Écran lu en {} ms : {}",
        t0.elapsed().as_millis(),
        grabbed.as_ref().map(|i| format!("{}x{}", i.w, i.h)).unwrap_or_else(|| "ÉCHEC".into())
    ));
    if let Some(full) = grabbed {
        let img = match mode {
            Mode::Region => overlay::select_region(full, c.annotate), // l'écran passe à la sélection, sans copie
            Mode::Text => overlay::select_text(full),
            Mode::Full => Some(full),
            Mode::Window => match window_rect {
                Some(r) => {
                    let win = full.crop(r.left - full.x, r.top - full.y, r.right - r.left, r.bottom - r.top);
                    drop(full); // l'écran entier n'est plus utile
                    Some(win)
                }
                None => Some(full),
            },
        };
        let wants_text = overlay::take_text_request();
        if wants_text {
            if let Some(img) = img.filter(|i| i.w > 0 && i.h > 0) {
                start_ocr(hwnd, img);
            } else {
                log::line("Sélection annulée");
            }
            BUSY.with(|b| b.set(false));
            trim_memory();
            return;
        }
        if let Some(r) = overlay::take_scroll_rect() {
            log::line(&format!("Capture défilante de {}x{}", r.right - r.left, r.bottom - r.top));
            BUSY.with(|b| b.set(false));
            trim_memory();
            scroller::start(hwnd, r);
            return;
        }
        if let Some(text) = overlay::take_translation() {
            output::copy_text(hwnd, &text);
            log::line(&format!("Traduction copiée : {} caractères", text.chars().count()));
            notify(hwnd, "Traduction copiée", &excerpt(&text), None);
            BUSY.with(|b| b.set(false));
            trim_memory();
            return;
        }
        if let Some(col) = overlay::take_picked_color() {
            let hex = format!("#{col:06X}");
            output::copy_text(hwnd, &hex);
            notify(hwnd, "Couleur copiée", &hex, None);
            log::line(&format!("Couleur copiée {hex}"));
        } else if img.is_none() {
            log::line("Sélection annulée");
        }
        if let Some(img) = img.filter(|i| i.w > 0 && i.h > 0) {
            let kind = match mode {
                Mode::Region => "Zone",
                Mode::Full => "Écran",
                Mode::Window => "Fenêtre",
                Mode::Text => "Zone",
            };
            deliver(hwnd, img, kind, None);
        }
    }
    BUSY.with(|b| b.set(false));
    trim_memory();
}

/// Livre une image capturée : presse-papiers, fichier, historique, notification et envoi automatique.
/// `note` remplace le texte habituel de la notification.
unsafe fn deliver(hwnd: HWND, img: capture::Image, kind: &str, note: Option<&str>) {
    let c = cfg();
    if c.sound {
        play_shutter();
    }
    let d = output::deliver(hwnd, &img, c.save.then_some(c.folder.as_str()), c.format, c.jpeg_quality);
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
            _ if note.is_some() => note.unwrap_or_default().to_string(),
            Some(_) => format!("{} enregistrée.\nCliquer pour l'ouvrir.", d.name),
            None => "Prête à coller avec Ctrl+V.".to_string(),
        };
        // Envoi automatique : une seule notification, celle du lien.
        if !(c.auto_upload && c.image_dest != Dest::None) {
            set_note_image(Some(img.fit(NOTE_PX, NOTE_PX)));
            notify(hwnd, "Capture copiée", &text, opens);
        }
    }
    history::add(kind, &d.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(), "", Some(&img));
    if let Some(png) = d.data {
        // Enregistrée : l'envoi relit le fichier, l'image encodée est libérée tout de suite.
        let data = match d.path.as_deref().and_then(upload::Data::file) {
            Some(f) => f,
            None => upload::Data::Mem(png),
        };
        if c.auto_upload && c.image_dest != Dest::None {
            remember_upload_thumb(&d.name, Some(img.fit(NOTE_PX, NOTE_PX)));
            start_upload(hwnd, c.image_dest.clone(), Kind::Image, d.name.clone(), data.clone(), false);
        }
        LAST.with(|l| *l.borrow_mut() = Some(Last { name: d.name, data }));
    }
}

/// Rectangle visible de la fenêtre au premier plan (sans l'ombre de Windows).
unsafe fn foreground_rect() -> Option<RECT> {
    use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
    let w = GetForegroundWindow();
    if w.is_null() || w == GetDesktopWindow() || w == GetShellWindow() {
        return None;
    }
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if DwmGetWindowAttribute(w, 9 /* DWMWA_EXTENDED_FRAME_BOUNDS */, &mut r as *mut RECT as _, std::mem::size_of::<RECT>() as u32) != 0 {
        GetWindowRect(w, &mut r);
    }
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

/// Raccourci GIF : sélection d'une zone puis enregistrement ; un second appui l'arrête.
unsafe fn toggle_gif(hwnd: HWND) {
    if recorder::is_running() {
        recorder::stop();
        return;
    }
    if scroller::is_running() {
        scroller::finish();
        return;
    }
    if BUSY.with(|b| b.replace(true)) {
        return;
    }
    let rect = capture::grab_virtual_screen(false, false).and_then(overlay::select_rect);
    BUSY.with(|b| b.set(false));
    trim_memory();
    if let Some(r) = rect {
        log::line(&format!("GIF : enregistrement de {}x{}", r.right - r.left, r.bottom - r.top));
        recorder::start(hwnd, r);
        notify_always_info(
            "Enregistrement du GIF…",
            &format!("Appuie à nouveau sur {} pour arrêter (30 s maximum).", config::hotkey_text(cfg().hk_gif)),
        );
        ui::refresh();
    }
}

/// Fin du GIF : enregistrement, presse-papiers (fichier), envoi éventuel.
unsafe fn gif_done(hwnd: HWND, r: Result<(Vec<u8>, f32), String>) {
    recorder::hide_frame();
    ui::refresh();
    let c = cfg();
    match r {
        Ok((data, secs)) => {
            let name = format!("{}.gif", output::file_name().replacen("Capture", "GIF", 1));
            let dir = if c.save { output::month_dir(std::path::Path::new(&c.folder)) } else { std::env::temp_dir().join("ScreenApp") };
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(&name);
            if std::fs::write(&path, &data).is_err() {
                notify_always(hwnd, "GIF non enregistré", "Impossible d'écrire le fichier.");
                return;
            }
            if c.sound {
                play_shutter();
            }
            output::copy_file(hwnd, &path);
            let size = data.len() as f32 / 1_048_576.0;
            log::line(&format!("GIF prêt : {} ({:.1} s, {:.1} Mo)", path.display(), secs, size));
            history::add("GIF", &path.to_string_lossy(), "", history::gif_first_frame(&data).as_ref());
            notify(
                hwnd,
                "GIF prêt",
                &format!("{secs:.1} s · {size:.1} Mo. Copié : colle-le avec Ctrl+V.\nCliquer pour l'ouvrir."),
                Some(path.to_string_lossy().into_owned()),
            );
            if c.auto_upload && c.image_dest != Dest::None {
                let data = upload::Data::file(&path).unwrap_or(upload::Data::Mem(data));
                start_upload(hwnd, c.image_dest.clone(), Kind::Image, name, data, false);
            }
        }
        Err(e) => notify_always(hwnd, "GIF raté", &e),
    }
    trim_memory();
}

/// Petit son d'obturateur (ressource WAV intégrée, joué en asynchrone).
fn play_shutter() {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_NODEFAULT, SND_RESOURCE};
    unsafe {
        PlaySoundW(2 as _, GetModuleHandleW(null()), SND_RESOURCE | SND_ASYNC | SND_NODEFAULT);
    }
}

/// Rend au système la mémoire utilisée pendant la capture : l'app retombe à quelques Mo.
pub fn trim_memory() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Envoi en arrière-plan ; le résultat revient par WM_UPLOAD_DONE.
fn start_upload(hwnd: HWND, dest: Dest, kind: Kind, name: String, data: upload::Data, test: bool) {
    let h = hwnd as isize;
    let imgur = cfg().key_for(&dest);
    log::line(&format!("Envoi de {name} vers {}", dest.name()));
    UPLOAD_NAME.with(|n| *n.borrow_mut() = format!("{name} → {}", dest.name()));
    std::thread::spawn(move || {
        // Progression (gros fichiers) : un message à chaque pourcent gagné.
        let last = std::cell::Cell::new(u32::MAX);
        upload::set_progress(Some(Box::new(move |sent, total| {
            let pct = (sent * 100 / total.max(1)) as u32;
            if pct != last.get() {
                last.set(pct);
                unsafe { PostMessageW(h as HWND, WM_UPLOAD_PROGRESS, pct as usize, 0) };
            }
        })));
        let result = upload::send(&dest, kind, &name, &data, &imgur);
        drop(data);
        upload::set_progress(None);
        let boxed = Box::into_raw(Box::new(UploadDone { result, test, name }));
        unsafe {
            if PostMessageW(h as HWND, WM_UPLOAD_DONE, 0, boxed as LPARAM) == 0 {
                drop(Box::from_raw(boxed));
            }
        }
    });
}

/// Destination effective pour un type (une image sans destination part sur Catbox).
pub fn dest_for(kind: Kind) -> Dest {
    let c = cfg();
    match kind {
        Kind::Image if c.image_dest == Dest::None => Dest::Catbox,
        Kind::Image => c.image_dest,
        Kind::File => c.file_dest,
        Kind::Text => c.text_dest,
    }
}

/// Bouton « Tester » : envoie une petite image ou un petit texte.
pub fn test_upload(kind: Kind) {
    let hwnd = MAIN.load(Relaxed) as HWND;
    let dest = dest_for(kind);
    let (name, data) = match kind {
        Kind::Text => ("test.txt".to_string(), "Test d'envoi depuis ScreenApp".as_bytes().to_vec()),
        _ => {
            // Petite image dégradée aux couleurs de l'app.
            let (w, h) = (64, 64);
            let mut px = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                for x in 0..w {
                    let t = (x + y) as f32 / (w + h) as f32;
                    px.extend_from_slice(&[(246.0 - 0.0 * t) as u8, (92.0 + 38.0 * t) as u8, (139.0 - 80.0 * t) as u8, 255]);
                }
            }
            let img = capture::Image { x: 0, y: 0, w: w as i32, h: h as i32, px };
            ("screenapp-test.png".to_string(), output::encode_png(&img).unwrap_or_default())
        }
    };
    ui::set_test_status(kind, format!("Envoi vers {}…", dest.name()));
    start_upload(hwnd, dest, kind, name, upload::Data::Mem(data), true);
}

unsafe fn open_path(path: &str) {
    if autostart::is_elevated() {
        // En administrateur, le navigateur ou la visionneuse s'ouvriraient eux aussi en admin :
        // l'Explorateur (sans droits) les lance à notre place.
        let arg = wide(&format!("\"{path}\""));
        ShellExecuteW(null_mut(), wide("open").as_ptr(), wide("explorer.exe").as_ptr(), arg.as_ptr(), null(), SW_SHOWNORMAL);
        return;
    }
    let p = wide(path);
    ShellExecuteW(null_mut(), wide("open").as_ptr(), p.as_ptr(), null(), null(), SW_SHOWNORMAL);
}

/// Choix d'un fichier .sxcu à importer.
pub fn pick_sxcu(hwnd: HWND) -> Option<std::path::PathBuf> {
    unsafe {
        let mut buf = vec![0u16; 2048];
        let filter: Vec<u16> = "Hébergeur personnalisé (*.sxcu)\0*.sxcu\0Tous les fichiers\0*.*\0\0".encode_utf16().collect();
        let title = wide("Importer un hébergeur");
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
        Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n])))
    }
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

unsafe fn send_last(hwnd: HWND) {
    let dest = dest_for(Kind::Image);
    match LAST.with(|l| l.borrow().as_ref().map(|l| (l.name.clone(), l.data.clone()))) {
        Some((name, data)) => {
            start_upload(hwnd, dest, Kind::Image, name, data, false);
        }
        None => notify_always(hwnd, "Aucune capture", "Fais d'abord une capture."),
    }
}

thread_local! {
    static PENDING_UPLOADS: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Envoi demandé depuis le clic droit de l'Explorateur.
/// `dest` : clé d'hébergeur, ou « default » pour la destination habituelle selon le type du fichier.
unsafe fn send_path(hwnd: HWND, dest: &str, path: &str) {
    log::line(&format!("Envoi depuis l'Explorateur : {path} -> {dest}"));
    let ext = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp");
    let is_text = matches!(ext.as_str(), "txt" | "log" | "md" | "json" | "csv" | "ini" | "xml");
    let c = config::get();
    let (dest, kind) = if dest == "default" {
        if is_image && c.image_dest != Dest::None {
            (c.image_dest.clone(), Kind::Image)
        } else if is_text {
            (c.text_dest.clone(), Kind::Text)
        } else {
            (c.file_dest.clone(), Kind::File)
        }
    } else {
        let d = Dest::from_key(dest);
        let k = match d {
            Dest::Imgur => Kind::Image,
            Dest::PasteRs | Dest::Dpaste => Kind::Text,
            _ if is_image => Kind::Image,
            _ => Kind::File,
        };
        (d, k)
    };
    if dest == Dest::None {
        notify_always(hwnd, "Aucun hébergeur choisi", "Choisis une destination dans l'onglet Envoi en ligne.");
        return;
    }
    upload_path(hwnd, dest, kind, path);
}

pub unsafe fn send_file(hwnd: HWND, dest: Option<Dest>) {
    let dest = dest.unwrap_or_else(|| dest_for(Kind::File));
    let Some(path) = pick_file(hwnd) else { return };
    upload_path(hwnd, dest, Kind::File, &path);
}

unsafe fn upload_path(hwnd: HWND, dest: Dest, kind: Kind, path: &str) {
    // Dans l'historique tout de suite, avec la miniature de l'Explorateur ; le lien s'y ajoute à la fin.
    let label = match kind {
        Kind::Image => "Image",
        Kind::Text => "Texte",
        Kind::File => "Fichier",
    };
    let thumb = history::shell_thumb(path);
    history::add(label, path, "", thumb.as_ref());
    let fname = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    remember_upload_thumb(&fname, thumb.map(|t| t.fit(NOTE_PX, NOTE_PX)));
    let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let limit: u64 = match dest {
        Dest::Litterbox => 1000 << 20,
        Dest::Catbox => 200 << 20,
        _ => 2000 << 20,
    };
    // Le fichier n'est pas chargé en mémoire : il est lu par morceaux pendant l'envoi.
    match upload::Data::file(std::path::Path::new(path)) {
        Some(d) if d.len() > limit => {
            notify_always(hwnd, "Fichier trop gros", &format!("{} accepte {} Mo maximum.", dest.name(), limit >> 20));
        }
        Some(d) => start_upload(hwnd, dest, kind, name, d, false),
        None => notify_always(hwnd, "Fichier introuvable", &name),
    }
}

unsafe fn send_text(hwnd: HWND) {
    let dest = dest_for(Kind::Text);
    match output::clipboard_text(hwnd).filter(|t| !t.trim().is_empty()) {
        Some(t) => {
            start_upload(hwnd, dest, Kind::Text, "texte.txt".into(), upload::Data::Mem(t.into_bytes()), false);
        }
        None => notify_always(hwnd, "Rien à envoyer", "Le presse-papiers ne contient pas de texte."),
    }
}

/// Importe un hébergeur personnalisé (.sxcu) et propose de l'utiliser.
pub fn import_sxcu(path: &std::path::Path) -> Result<String, String> {
    let c = upload::import_custom(path)?;
    log::line(&format!("Hébergeur importé : {}", c.name));
    let name = c.name.clone();
    config::update(|cfg| {
        // Le nouvel hébergeur devient la destination des types qu'il gère.
        if c.kinds.contains(&Kind::Image) {
            cfg.image_dest = Dest::Custom(name.clone());
        }
        if c.kinds.contains(&Kind::File) {
            cfg.file_dest = Dest::Custom(name.clone());
        }
        if c.kinds.contains(&Kind::Text) {
            cfg.text_dest = Dest::Custom(name.clone());
        }
    });
    Ok(c.name)
}

/// Une capture attend d'être envoyée (menu de l'icône).
pub fn has_last() -> bool {
    LAST.with(|l| l.borrow().is_some())
}

/// Menu de l'icône : dessiné dans la DA de l'app ; celui de Windows ne sert que si Direct2D manque.
unsafe fn show_menu(hwnd: HWND) {
    if ui::tray_menu(hwnd) {
        return;
    }
    let c = cfg();
    let add = |menu: HMENU, id: usize, text: &str, flags: u32| {
        AppendMenuW(menu, MF_STRING | flags, id, wide(&i18n::tr(text)).as_ptr());
    };
    let has_last = LAST.with(|l| l.borrow().is_some());
    let last_flag = if has_last { 0 } else { MF_GRAYED };

    let send = CreatePopupMenu();
    add(send, ID_SEND_LAST, &format!("Dernière capture → {}", dest_for(Kind::Image).name()), last_flag);
    add(send, CMD_SEND_FILE, &format!("Un fichier ou une vidéo → {}…", dest_for(Kind::File).name()), 0);
    add(send, CMD_SEND_TEXT, &format!("Texte du presse-papiers → {}", dest_for(Kind::Text).name()), 0);
    AppendMenuW(send, MF_SEPARATOR, 0, null());
    add(send, CMD_UPLOAD_PAGE, "Choisir les hébergeurs…", 0);

    let menu = CreatePopupMenu();
    add(menu, CMD_REGION, &format!("Capturer une zone\t{}", config::hotkey_text(c.hk_region)), 0);
    add(menu, CMD_FULL, &format!("Capturer l'écran entier\t{}", config::hotkey_text(c.hk_full)), 0);
    add(menu, CMD_TEXT, "Copier le texte d'une zone", 0);
    let gif_label = if recorder::is_running() { "Arrêter le GIF".to_string() } else { format!("Enregistrer un GIF\t{}", config::hotkey_text(c.hk_gif)) };
    add(menu, CMD_GIF, &gif_label, 0);
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_POPUP, send as usize, wide("Envoyer vers…").as_ptr());
    add(menu, CMD_FOLDER, "Ouvrir le dossier des captures", if c.save { 0 } else { MF_GRAYED });
    add(menu, CMD_HISTORY, "Historique…", 0);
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
        CMD_REGION => do_capture(hwnd, Mode::Region),
        CMD_FULL => do_capture(hwnd, Mode::Full),
        CMD_TEXT => do_capture(hwnd, Mode::Text),
        CMD_GIF => toggle_gif(hwnd),
        CMD_HISTORY => ui::open(hwnd, Some(ui::Page::History)),
        CMD_FOLDER => {
            let _ = std::fs::create_dir_all(&c.folder);
            open_path(&c.folder);
        }
        CMD_OPEN | CMD_SETTINGS => ui::open(hwnd, None),
        ID_SEND_LAST => send_last(hwnd),
        CMD_SEND_FILE => send_file(hwnd, None),
        CMD_SEND_TEXT => send_text(hwnd),
        CMD_UPLOAD_PAGE => ui::open(hwnd, Some(ui::Page::Upload)),
        CMD_QUIT => {
            log::line("Fermeture demandée");
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

const COPYDATA_UPLOAD: usize = 0x5341_5550; // « SAUP »

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COPYDATA => {
            let cds = &*(lp as *const windows_sys::Win32::System::DataExchange::COPYDATASTRUCT);
            if cds.dwData == COPYDATA_UPLOAD && !cds.lpData.is_null() {
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2));
                if let Some((dest, path)) = s.split_once('\n') {
                    let (dest, path) = (dest.to_string(), path.to_string());
                    // Hors de SendMessage : l'Explorateur n'attend pas la fin de l'envoi.
                    PENDING_UPLOADS.with(|p| p.borrow_mut().push((dest, path)));
                    PostMessageW(hwnd, WM_APP + 7, 0, 0);
                }
                return 1;
            }
            0
        }
        m if m == WM_APP + 7 => {
            let items = PENDING_UPLOADS.with(|p| std::mem::take(&mut *p.borrow_mut()));
            for (dest, path) in items {
                send_path(hwnd, &dest, &path);
            }
            0
        }
        hotkeys::WM_HOTKEY_HIT => {
            log::line(&format!("Raccourci {} reçu ({})", wp, if lp == 1 { "relâchement" } else { "appui" }));
            // Menu de l'icône ouvert : il disparaît de l'écran avant la capture.
            if ui::close_tray_menu() {
                log::line("Menu de l'icône fermé avant la capture");
            }
            // Raccourci pressé pendant une sélection : sortie de secours, on annule.
            if BUSY.with(|b| b.get()) && wp != 3 {
                if overlay::cancel() {
                    log::line("Sélection annulée par le raccourci");
                }
                return 0;
            }
            // Un menu (liste d'hébergeurs, menu de l'icône…) est ouvert : il garde la souris et
            // bloquerait la sélection. On photographie l'écran tel quel (menu compris), on ferme
            // le menu, puis on reprend une fois sa boucle terminée.
            if (wp == 1 || wp == 2 || wp == 4) && lp >= 2 && lp < 200 && in_menu_mode() {
                // Le menu n'a pas encore fini de se fermer : on repasse un peu plus tard.
                EndMenu();
                PostMessageW(hwnd, msg, wp, lp + 1);
                return 0;
            }
            if (wp == 1 || wp == 2 || wp == 4) && lp < 2 && in_menu_mode() {
                log::line("Menu ouvert : écran lu puis menu fermé avant la sélection");
                let c = cfg();
                let fg = if wp == 4 { foreground_rect() } else { None };
                PRE_GRAB.with(|g| *g.borrow_mut() = capture::grab_virtual_screen(c.cursor, c.hide_icons).map(|i| (i, fg)));
                EndMenu();
                windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                PostMessageW(hwnd, msg, wp, 2);
                return 0;
            }
            match wp {
                1 => do_capture(hwnd, Mode::Region),
                2 => do_capture(hwnd, Mode::Full),
                3 => toggle_gif(hwnd),
                4 => do_capture(hwnd, Mode::Window),
                _ => {}
            }
            0
        }
        recorder::WM_GIF_DONE => {
            let r = *Box::from_raw(lp as *mut Result<(Vec<u8>, f32), String>);
            gif_done(hwnd, r);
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
            if !ui::is_visible() {
                trim_memory(); // vérification finie : WinHTTP rend sa mémoire
            }
            0
        }
        scroller::WM_SCROLL_DONE => {
            let done = *Box::from_raw(lp as *mut Option<scroller::Done>);
            scroller::close();
            match done {
                Some(d) => {
                    let note = d.still.then_some("Rien n'a défilé : seule la partie visible est capturée.");
                    deliver(hwnd, d.image, "Défilante", note);
                }
                None => log::line("Capture défilante abandonnée"),
            }
            trim_memory();
            0
        }
        WM_OCR_DONE => {
            let r = *Box::from_raw(lp as *mut Result<String, String>);
            ocr_done(hwnd, r);
            0
        }
        WM_UPLOAD_PROGRESS => {
            let name = UPLOAD_NAME.with(|n| n.borrow().clone());
            tray_progress(hwnd, Some(wp as u32), &name);
            0
        }
        WM_UPLOAD_DONE => {
            let done = *Box::from_raw(lp as *mut UploadDone);
            if !PROGRESS_ICON.with(|c| c.get()).is_null() {
                tray_progress(hwnd, None, "");
            }
            match &done.result {
                Ok(link) => {
                    log::line(&format!("Envoi réussi : {link}"));
                    if !done.test {
                        history::set_link(&done.name, link);
                    }
                    output::copy_text(hwnd, link);
                    set_note_image(UPLOAD_THUMBS.with(|m| m.borrow_mut().remove(&done.name)));
                    notify(hwnd, "Lien copié", &format!("{link}\nCliquer pour l'ouvrir."), Some(link.clone()));
                }
                Err(e) => {
                    UPLOAD_THUMBS.with(|m| m.borrow_mut().remove(&done.name));
                    log::line(&format!("Envoi échoué : {e}"));
                    notify_always(hwnd, "Échec de l'envoi", e);
                }
            }
            if done.test {
                ui::test_result(done.result);
            }
            trim_memory();
            0
        }
        WM_TRAY => {
            match loword(lp as usize) {
                WM_LBUTTONUP => {
                    // Clic gauche : capture de zone directe (la fenêtre s'ouvre par le clic droit).
                    PostMessageW(hwnd, WM_COMMAND, CMD_REGION, 0);
                }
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
            if lp == 1 && (id == CMD_REGION || id == CMD_FULL || id == CMD_GIF || id == CMD_TEXT) {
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
