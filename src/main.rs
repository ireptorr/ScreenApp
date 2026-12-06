//! Capt : outil de capture d'écran ultra léger pour Windows.
//! Une icône dans la zone de notification, deux raccourcis globaux, rien d'autre.

#![windows_subsystem = "windows"]

mod autostart;
mod capture;
mod output;
mod overlay;
mod util;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use util::{copy_wide, loword, wide};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const HK_REGION: i32 = 1;
const HK_FULL: i32 = 2;

const ID_REGION: usize = 10;
const ID_FULL: usize = 11;
const ID_FOLDER: usize = 12;
const ID_AUTOSTART: usize = 13;
const ID_QUIT: usize = 14;

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static LAST_FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

fn main() {
    unsafe {
        // Une seule instance à la fois.
        let mutex = CreateMutexW(null(), 1, wide("Local\\CaptScreenshotTool").as_ptr());
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        let hinst = GetModuleHandleW(null());
        let class = wide("CaptMain");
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
            0, class.as_ptr(), wide("Capt").as_ptr(), 0,
            0, 0, 0, 0, null_mut(), null_mut(), hinst, null(),
        );
        if hwnd.is_null() {
            return;
        }

        add_tray_icon(hwnd);
        register_hotkeys(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        remove_tray_icon(hwnd);
        CloseHandle(mutex);
    }
}

unsafe fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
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
    copy_wide(&mut nid.szTip, "Capt\nImpr. écran : zone\nCtrl+Impr. écran : écran entier");
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let nid = tray_data(hwnd);
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn notify(hwnd: HWND, title: &str, text: &str) {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
    copy_wide(&mut nid.szInfoTitle, title);
    copy_wide(&mut nid.szInfo, text);
    Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn register_hotkeys(hwnd: HWND) {
    let a = RegisterHotKey(hwnd, HK_REGION, MOD_NOREPEAT, VK_SNAPSHOT as u32) != 0;
    let b = RegisterHotKey(hwnd, HK_FULL, MOD_CONTROL | MOD_NOREPEAT, VK_SNAPSHOT as u32) != 0;
    if !a || !b {
        notify(
            hwnd,
            "Raccourci Impr. écran indisponible",
            "Une autre app l'utilise déjà. Les captures restent accessibles par clic sur l'icône.",
        );
    }
}

unsafe fn do_capture(hwnd: HWND, region: bool) {
    if BUSY.with(|b| b.replace(true)) {
        return;
    }
    if let Some(full) = capture::grab_virtual_screen() {
        let img = if region {
            overlay::select_region(&full)
                .map(|r| full.crop(r.left, r.top, r.right - r.left, r.bottom - r.top))
        } else {
            Some(full)
        };
        if let Some(img) = img.filter(|i| i.w > 0 && i.h > 0) {
            match output::deliver(hwnd, &img) {
                Some(path) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    LAST_FILE.with(|f| *f.borrow_mut() = Some(path));
                    notify(hwnd, "Capture copiée", &format!("{name}\nCliquer pour ouvrir"));
                }
                None => notify(hwnd, "Capture copiée", "Impossible d'enregistrer le fichier PNG."),
            }
        }
    }
    BUSY.with(|b| b.set(false));
}

unsafe fn open_path(path: &std::path::Path) {
    let p = wide(&path.to_string_lossy());
    ShellExecuteW(null_mut(), wide("open").as_ptr(), p.as_ptr(), null(), null(), SW_SHOWNORMAL);
}

unsafe fn show_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    let item = |id: usize, text: &str, flags: u32| {
        AppendMenuW(menu, MF_STRING | flags, id, wide(text).as_ptr());
    };
    item(ID_REGION, "Capturer une zone\tImpr. écran", 0);
    item(ID_FULL, "Capturer l'écran entier\tCtrl+Impr. écran", 0);
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    item(ID_FOLDER, "Ouvrir le dossier des captures", 0);
    item(ID_AUTOSTART, "Lancer au démarrage de Windows", if autostart::is_enabled() { MF_CHECKED } else { 0 });
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    item(ID_QUIT, "Quitter", 0);
    SetMenuDefaultItem(menu, ID_REGION as u32, 0);

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd); // sinon le menu ne se ferme pas en cliquant ailleurs
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, 0, hwnd, null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    if cmd != 0 {
        on_command(hwnd, cmd as usize);
    }
}

unsafe fn on_command(hwnd: HWND, id: usize) {
    match id {
        ID_REGION => do_capture(hwnd, true),
        ID_FULL => do_capture(hwnd, false),
        ID_FOLDER => open_path(&output::captures_dir()),
        ID_AUTOSTART => autostart::set_enabled(!autostart::is_enabled()),
        ID_QUIT => DestroyWindow(hwnd).into_unit(),
        _ => {}
    }
}

trait IntoUnit {
    fn into_unit(self);
}
impl IntoUnit for BOOL {
    fn into_unit(self) {}
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            match wp as i32 {
                HK_REGION => do_capture(hwnd, true),
                HK_FULL => do_capture(hwnd, false),
                _ => {}
            }
            0
        }
        WM_TRAY => {
            match loword(lp as usize) {
                WM_LBUTTONUP => do_capture(hwnd, true),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                NIN_BALLOONUSERCLICK => {
                    if let Some(p) = LAST_FILE.with(|f| f.borrow().clone()) {
                        open_path(&p);
                    }
                }
                _ => {}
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
