//! Clic droit sur un fichier dans l'Explorateur : « Envoyer avec ScreenApp »
//! (HKCU\Software\Classes\*\shell, sans droits admin).
//! Sous Windows 11, il apparaît dans « Afficher plus d'options » (Maj + clic droit).

use crate::util::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Registry::*;

const ROOT: &str = "Software\\Classes\\*\\shell\\ScreenApp";

fn exe() -> String {
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(null_mut(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

unsafe fn set(path: &str, name: Option<&str>, value: &str) {
    let mut key: HKEY = null_mut();
    if RegCreateKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, null(), 0, KEY_SET_VALUE, null(), &mut key, null_mut()) != ERROR_SUCCESS {
        return;
    }
    let v = wide(value);
    let n = name.map(wide);
    RegSetValueExW(key, n.as_ref().map_or(null(), |n| n.as_ptr()), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
    RegCloseKey(key);
}

/// (Ré)écrit l'entrée ; appelé au démarrage et quand les réglages changent.
/// Une seule ligne : le fichier part vers la destination choisie dans l'app pour son type.
pub fn install() {
    let exe = exe();
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, wide(ROOT).as_ptr());
        set(ROOT, None, &crate::i18n::tr("Envoyer avec ScreenApp"));
        set(ROOT, Some("Icon"), &format!("\"{exe}\",0"));
        set(&format!("{ROOT}\\command"), None, &format!("\"{exe}\" --upload \"default\" \"%1\""));
    }
}

/// Vrai si l'entrée existe dans le registre (test automatique).
pub fn installed() -> bool {
    unsafe {
        let mut key: HKEY = null_mut();
        let ok = RegOpenKeyExW(HKEY_CURRENT_USER, wide(&format!("{ROOT}\\command")).as_ptr(), 0, KEY_READ, &mut key) == ERROR_SUCCESS;
        if ok {
            RegCloseKey(key);
        }
        ok
    }
}

/// Arguments `--upload <destination> <fichier>` de la ligne de commande.
pub fn args() -> Option<(String, String)> {
    let a: Vec<String> = std::env::args().collect();
    let i = a.iter().position(|x| x == "--upload")?;
    Some((a.get(i + 1)?.clone(), a.get(i + 2)?.clone()))
}
