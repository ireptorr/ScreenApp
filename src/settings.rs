//! Fenêtre de paramètres (boîte de dialogue définie dans res/capt.rc).
//! Sert aussi d'assistant au premier lancement.

use crate::config::{key_choices, Config, Hotkey, Upload};
use crate::util::wide;
use std::ptr::null;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const IDD_SETTINGS: usize = 100;
const IDC_HEADER: i32 = 1000;
const IDC_SAVE: i32 = 1001;
const IDC_FOLDER: i32 = 1002;
const IDC_BROWSE: i32 = 1003;
const IDC_R: i32 = 1010; // +0 Ctrl, +1 Alt, +2 Maj, +3 touche
const IDC_F: i32 = 1020;
const IDC_ANNOTATE: i32 = 1030;
const IDC_NOTIFY: i32 = 1031;
const IDC_UPLOAD: i32 = 1032;
const IDC_IMGUR: i32 = 1033;
const IDC_AUTOSTART: i32 = 1034;
const IDC_IMGUR_LBL: i32 = 1035;

const CB_ADDSTRING: u32 = 0x0143;
const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;
const BST_CHECKED: usize = 1;

struct Ctx {
    cfg: Config,
    first_run: bool,
    autostart: bool,
}

/// Affiche la fenêtre. Renvoie les nouveaux réglages si l'utilisateur a validé.
pub fn show(owner: HWND, cfg: &Config, first_run: bool) -> Option<Config> {
    let mut ctx = Ctx { cfg: cfg.clone(), first_run, autostart: crate::autostart::is_enabled() };
    let r = unsafe {
        DialogBoxParamW(
            GetModuleHandleW(null()),
            IDD_SETTINGS as _,
            owner,
            Some(dlg_proc),
            &mut ctx as *mut Ctx as LPARAM,
        )
    };
    if r == 1 {
        if ctx.autostart != crate::autostart::is_enabled() {
            crate::autostart::set_enabled(ctx.autostart);
        }
        Some(ctx.cfg)
    } else {
        None
    }
}

unsafe fn item(dlg: HWND, id: i32) -> HWND {
    GetDlgItem(dlg, id)
}

unsafe fn set_check(dlg: HWND, id: i32, on: bool) {
    SendMessageW(item(dlg, id), BM_SETCHECK, if on { BST_CHECKED } else { 0 }, 0);
}

unsafe fn checked(dlg: HWND, id: i32) -> bool {
    SendMessageW(item(dlg, id), BM_GETCHECK, 0, 0) as usize == BST_CHECKED
}

unsafe fn set_text(dlg: HWND, id: i32, s: &str) {
    SetWindowTextW(item(dlg, id), wide(s).as_ptr());
}

unsafe fn get_text(dlg: HWND, id: i32) -> String {
    let h = item(dlg, id);
    let n = GetWindowTextLengthW(h);
    let mut buf = vec![0u16; n as usize + 1];
    GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n as usize]).trim().to_string()
}

unsafe fn fill_combo(dlg: HWND, id: i32, items: &[&str], sel: usize) {
    let h = item(dlg, id);
    for s in items {
        SendMessageW(h, CB_ADDSTRING, 0, wide(s).as_ptr() as LPARAM);
    }
    SendMessageW(h, CB_SETCURSEL, sel, 0);
}

unsafe fn combo_sel(dlg: HWND, id: i32) -> usize {
    let r = SendMessageW(item(dlg, id), CB_GETCURSEL, 0, 0);
    if r < 0 { 0 } else { r as usize }
}

unsafe fn put_hotkey(dlg: HWND, base: i32, h: Hotkey) {
    set_check(dlg, base, h.mods & MOD_CONTROL != 0);
    set_check(dlg, base + 1, h.mods & MOD_ALT != 0);
    set_check(dlg, base + 2, h.mods & MOD_SHIFT != 0);
    let keys = key_choices();
    let names: Vec<&str> = keys.iter().map(|(n, _)| n.as_str()).collect();
    let sel = keys.iter().position(|(_, vk)| *vk == h.vk).unwrap_or(0);
    fill_combo(dlg, base + 3, &names, sel);
}

unsafe fn get_hotkey(dlg: HWND, base: i32) -> Hotkey {
    let mut mods = 0;
    if checked(dlg, base) {
        mods |= MOD_CONTROL;
    }
    if checked(dlg, base + 1) {
        mods |= MOD_ALT;
    }
    if checked(dlg, base + 2) {
        mods |= MOD_SHIFT;
    }
    let keys = key_choices();
    Hotkey { mods, vk: keys[combo_sel(dlg, base + 3).min(keys.len() - 1)].1 }
}

unsafe fn update_enabled(dlg: HWND) {
    let save = checked(dlg, IDC_SAVE) as i32;
    EnableWindow(item(dlg, IDC_FOLDER), save);
    EnableWindow(item(dlg, IDC_BROWSE), save);
    let imgur = (Upload::ALL[combo_sel(dlg, IDC_UPLOAD)] == Upload::Imgur) as i32;
    EnableWindow(item(dlg, IDC_IMGUR), imgur);
    EnableWindow(item(dlg, IDC_IMGUR_LBL), imgur);
}

unsafe fn browse(dlg: HWND) {
    CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
    let title = wide("Dossier où enregistrer les captures");
    let mut bi: BROWSEINFOW = std::mem::zeroed();
    bi.hwndOwner = dlg;
    bi.lpszTitle = title.as_ptr();
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    let pidl = SHBrowseForFolderW(&bi);
    if !pidl.is_null() {
        let mut buf = [0u16; 1024];
        if SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) != 0 {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
            SetWindowTextW(item(dlg, IDC_FOLDER), wide(&String::from_utf16_lossy(&buf[..n])).as_ptr());
        }
        CoTaskMemFree(pidl as _);
    }
}

unsafe fn message(dlg: HWND, text: &str) {
    MessageBoxW(dlg, wide(text).as_ptr(), wide("Capt").as_ptr(), MB_OK | MB_ICONWARNING);
}

unsafe extern "system" fn dlg_proc(dlg: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            SetWindowLongPtrW(dlg, GWLP_USERDATA, lp);
            let ctx = &*(lp as *const Ctx);
            let c = &ctx.cfg;
            if ctx.first_run {
                SetWindowTextW(dlg, wide("Bienvenue dans Capt").as_ptr());
                set_text(dlg, IDC_HEADER, "Choisis tes réglages. Tu pourras les changer à tout moment : clic droit sur l'icône Capt > Paramètres.");
            } else {
                set_text(dlg, IDC_HEADER, "Les changements s'appliquent dès que tu cliques sur Enregistrer.");
            }
            set_check(dlg, IDC_SAVE, c.save);
            set_text(dlg, IDC_FOLDER, &c.folder);
            put_hotkey(dlg, IDC_R, c.hk_region);
            put_hotkey(dlg, IDC_F, c.hk_full);
            set_check(dlg, IDC_ANNOTATE, c.annotate);
            set_check(dlg, IDC_NOTIFY, c.notify);
            let labels: Vec<&str> = Upload::ALL.iter().map(|u| u.label()).collect();
            let sel = Upload::ALL.iter().position(|u| *u == c.upload).unwrap_or(0);
            fill_combo(dlg, IDC_UPLOAD, &labels, sel);
            set_text(dlg, IDC_IMGUR, &c.imgur_id);
            set_check(dlg, IDC_AUTOSTART, ctx.autostart);
            update_enabled(dlg);
            SetForegroundWindow(dlg);
            1
        }
        WM_COMMAND => {
            let id = (wp & 0xFFFF) as i32;
            let ctx = &mut *(GetWindowLongPtrW(dlg, GWLP_USERDATA) as *mut Ctx);
            match id {
                IDC_SAVE | IDC_UPLOAD => update_enabled(dlg),
                IDC_BROWSE => browse(dlg),
                1 /* IDOK */ => {
                    let mut c = ctx.cfg.clone();
                    c.save = checked(dlg, IDC_SAVE);
                    c.folder = get_text(dlg, IDC_FOLDER);
                    c.hk_region = get_hotkey(dlg, IDC_R);
                    c.hk_full = get_hotkey(dlg, IDC_F);
                    c.annotate = checked(dlg, IDC_ANNOTATE);
                    c.notify = checked(dlg, IDC_NOTIFY);
                    c.upload = Upload::ALL[combo_sel(dlg, IDC_UPLOAD)];
                    c.imgur_id = get_text(dlg, IDC_IMGUR);
                    if c.save && c.folder.is_empty() {
                        message(dlg, "Choisis un dossier pour enregistrer les captures.");
                        return 1;
                    }
                    if c.save && std::fs::create_dir_all(&c.folder).is_err() {
                        message(dlg, "Impossible de créer ce dossier. Choisis-en un autre.");
                        return 1;
                    }
                    if c.hk_region == c.hk_full {
                        message(dlg, "Les deux raccourcis doivent être différents.");
                        return 1;
                    }
                    if c.upload == Upload::Imgur && c.imgur_id.is_empty() {
                        message(dlg, "Imgur demande un « Client ID » gratuit.\n\nCrée-le sur https://api.imgur.com/oauth2/addclient (type : anonyme, sans callback), puis colle-le ici.");
                        return 1;
                    }
                    ctx.cfg = c;
                    ctx.autostart = checked(dlg, IDC_AUTOSTART);
                    EndDialog(dlg, 1);
                }
                2 /* IDCANCEL */ => {
                    EndDialog(dlg, 0);
                }
                _ => {}
            }
            1
        }
        _ => 0,
    }
}

