//! Mises à jour : lit la dernière version publiée sur GitHub (dépôt public),
//! télécharge l'installateur et le lance en mode silencieux.

use crate::upload;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

/// Dépôt public où sont publiés les installateurs.
pub const REPO: &str = "ireptorr/screenapp-releases";

/// Réponse postée à la fenêtre principale (lParam = Box<Status>).
pub const WM_UPDATE_STATUS: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 5;

#[derive(Clone)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Available { version: String, url: String },
    Downloading { version: String },
    Failed(String),
}

static TARGET: AtomicIsize = AtomicIsize::new(0);

fn post(s: Status) {
    let p = Box::into_raw(Box::new(s));
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
        if PostMessageW(TARGET.load(Relaxed) as _, WM_UPDATE_STATUS, 0, p as isize) == 0 {
            drop(Box::from_raw(p));
        }
    }
}

fn parse_version(v: &str) -> Vec<u32> {
    v.trim_start_matches(['v', 'V']).split(['.', '-']).filter_map(|x| x.parse().ok()).collect()
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    parse_version(remote) > parse_version(local)
}

/// Valeur d'une clé texte dans un objet JSON simple ("clé":"valeur").
fn json_str<'a>(s: &'a str, key: &str, from: usize) -> Option<(&'a str, usize)> {
    let pat = format!("\"{key}\"");
    let i = s[from..].find(&pat)? + from + pat.len();
    let colon = s[i..].find(':')? + i + 1;
    let q1 = s[colon..].find('"')? + colon + 1;
    let q2 = s[q1..].find('"')? + q1;
    Some((&s[q1..q2], q2))
}

/// Vérifie en arrière-plan ; le résultat arrive par WM_UPDATE_STATUS.
pub fn check(hwnd: windows_sys::Win32::Foundation::HWND, quiet: bool) {
    TARGET.store(hwnd as isize, Relaxed);
    if !quiet {
        post(Status::Checking);
    }
    std::thread::spawn(move || {
        let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
        let r = upload::get(&url, "Accept: application/vnd.github+json\r\n");
        let status = match r {
            Ok((200, body)) => {
                let body = String::from_utf8_lossy(&body);
                let tag = json_str(&body, "tag_name", 0).map(|(t, _)| t.to_string());
                // Premier fichier .exe parmi les pièces jointes.
                let mut asset = None;
                let mut pos = 0;
                while let Some((u, end)) = json_str(&body, "browser_download_url", pos) {
                    if u.to_ascii_lowercase().ends_with(".exe") {
                        asset = Some(u.to_string());
                        break;
                    }
                    pos = end;
                }
                match (tag, asset) {
                    (Some(t), Some(u)) if is_newer(&t, env!("CARGO_PKG_VERSION")) => {
                        Status::Available { version: t.trim_start_matches('v').to_string(), url: u }
                    }
                    (Some(_), _) => Status::UpToDate,
                    _ => Status::Failed("réponse inattendue de GitHub".into()),
                }
            }
            Ok((404, _)) => Status::Failed("aucune version publiée pour l'instant".into()),
            Ok((code, _)) => Status::Failed(format!("GitHub a répondu {code}")),
            Err(e) => Status::Failed(e),
        };
        if !quiet || matches!(status, Status::Available { .. }) {
            post(status);
        }
    });
}

/// Télécharge l'installateur puis le lance en silencieux ; ScreenApp sera relancée par lui.
pub fn install(hwnd: windows_sys::Win32::Foundation::HWND, version: String, url: String) {
    TARGET.store(hwnd as isize, Relaxed);
    post(Status::Downloading { version: version.clone() });
    std::thread::spawn(move || {
        let path = std::env::temp_dir().join(format!("ScreenApp-Setup-{version}.exe"));
        let r = upload::get(&url, "Accept: application/octet-stream\r\n");
        match r {
            Ok((200, data)) if data.len() > 50_000 && data.starts_with(b"MZ") => {
                if std::fs::write(&path, &data).is_err() {
                    post(Status::Failed("impossible d'écrire le fichier temporaire".into()));
                    return;
                }
                crate::log::line(&format!("Mise à jour {version} téléchargée, lancement de l'installateur"));
                unsafe {
                    use crate::util::wide;
                    use windows_sys::Win32::UI::Shell::ShellExecuteW;
                    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
                    let p = wide(&path.to_string_lossy());
                    ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), p.as_ptr(), wide("/S /update").as_ptr(), std::ptr::null(), SW_SHOWNORMAL);
                }
                // L'installateur ferme cette instance puis relance la nouvelle version.
            }
            Ok((code, _)) => post(Status::Failed(format!("téléchargement refusé ({code})"))),
            Err(e) => post(Status::Failed(e)),
        }
    });
}
