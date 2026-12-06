//! Option "Lancer au démarrage" via HKCU\...\Run (aucun droit admin requis).

use crate::util::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Registry::*;

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const NAME: &str = "ScreenApp";

unsafe fn open(access: REG_SAM_FLAGS) -> Option<HKEY> {
    let mut key: HKEY = null_mut();
    (RegOpenKeyExW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), 0, access, &mut key) == ERROR_SUCCESS)
        .then_some(key)
}

pub fn is_enabled() -> bool {
    unsafe {
        let Some(key) = open(KEY_QUERY_VALUE) else { return false };
        let found = RegQueryValueExW(key, wide(NAME).as_ptr(), null(), null_mut(), null_mut(), null_mut())
            == ERROR_SUCCESS;
        RegCloseKey(key);
        found
    }
}

pub fn set_enabled(on: bool) {
    unsafe {
        let Some(key) = open(KEY_SET_VALUE) else { return };
        if on {
            let mut buf = [0u16; 1024];
            let n = GetModuleFileNameW(null_mut(), buf.as_mut_ptr(), buf.len() as u32) as usize;
            let exe = String::from_utf16_lossy(&buf[..n]);
            let val = wide(&format!("\"{exe}\" --tray"));
            RegSetValueExW(key, wide(NAME).as_ptr(), 0, REG_SZ, val.as_ptr() as *const u8, (val.len() * 2) as u32);
        } else {
            RegDeleteValueW(key, wide(NAME).as_ptr());
        }
        RegDeleteValueW(key, wide("Capt").as_ptr()); // ancienne version
        RegCloseKey(key);
    }
}

/// Réglage Windows 11 « Utiliser Impr. écran pour ouvrir l'Outil Capture ».
/// Absent = activé par défaut sur 24H2.
pub fn snipping_on_printscreen() -> bool {
    unsafe {
        let mut key: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide("Control Panel\\Keyboard").as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != ERROR_SUCCESS {
            return true;
        }
        let mut v: u32 = 1;
        let mut len = 4u32;
        let r = RegQueryValueExW(key, wide("PrintScreenKeyForSnippingEnabled").as_ptr(), null(), null_mut(), &mut v as *mut u32 as *mut u8, &mut len);
        RegCloseKey(key);
        r != ERROR_SUCCESS || v != 0
    }
}

pub fn set_snipping_on_printscreen(on: bool) {
    unsafe {
        let mut key: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide("Control Panel\\Keyboard").as_ptr(), 0, KEY_SET_VALUE, &mut key) != ERROR_SUCCESS {
            return;
        }
        let v: u32 = on as u32;
        RegSetValueExW(key, wide("PrintScreenKeyForSnippingEnabled").as_ptr(), 0, REG_DWORD, &v as *const u32 as *const u8, 4);
        RegCloseKey(key);
    }
}
