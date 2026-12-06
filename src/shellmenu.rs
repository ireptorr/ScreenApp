//! Clic droit sur un fichier dans l'Explorateur : « Envoyer avec ScreenApp » et un
//! sous-menu par hébergeur (HKCU\Software\Classes\*\shell, sans droits admin).
//! Sous Windows 11, il apparaît dans « Afficher plus d'options » (Maj + clic droit).

use crate::upload::{self, Dest, Kind};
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

/// Destinations proposées dans le sous-menu.
fn entries(imgur: bool) -> Vec<Dest> {
    let mut v = vec![Dest::Catbox, Dest::Litterbox];
    if imgur {
        v.push(Dest::Imgur);
    }
    v.push(Dest::PasteRs);
    for c in upload::customs() {
        if c.kinds.iter().any(|k| matches!(k, Kind::File | Kind::Image)) {
            v.push(Dest::Custom(c.name.clone()));
        }
    }
    v
}

/// (Ré)écrit le menu ; appelé au démarrage et quand les hébergeurs changent.
pub fn install() {
    let c = crate::config::get();
    let exe = exe();
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, wide(ROOT).as_ptr());
        set(ROOT, Some("MUIVerb"), "Envoyer avec ScreenApp");
        set(ROOT, Some("Icon"), &format!("\"{exe}\",0"));
        set(ROOT, Some("SubCommands"), "");
        let items = std::iter::once(("default".to_string(), "Destination habituelle".to_string()))
            .chain(entries(!c.imgur_id.trim().is_empty()).into_iter().map(|d| (d.key(), d.name())));
        for (i, (key, name)) in items.enumerate() {
            let sub = format!("{ROOT}\\shell\\{i:02}");
            set(&sub, Some("MUIVerb"), &name);
            set(&format!("{sub}\\command"), None, &format!("\"{exe}\" --upload \"{key}\" \"%1\""));
        }
    }
}

/// Arguments `--upload <destination> <fichier>` de la ligne de commande.
pub fn args() -> Option<(String, String)> {
    let a: Vec<String> = std::env::args().collect();
    let i = a.iter().position(|x| x == "--upload")?;
    Some((a.get(i + 1)?.clone(), a.get(i + 2)?.clone()))
}
