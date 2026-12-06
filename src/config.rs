//! Réglages, stockés en texte simple dans %APPDATA%\Capt\config.ini.

use std::path::PathBuf;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: u32, // MOD_CONTROL | MOD_ALT | MOD_SHIFT
    pub vk: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Upload {
    None,
    Imgur,
    Catbox,
    Litterbox,
}

impl Upload {
    pub const ALL: [Upload; 4] = [Upload::None, Upload::Imgur, Upload::Catbox, Upload::Litterbox];
    pub fn key(self) -> &'static str {
        match self {
            Upload::None => "none",
            Upload::Imgur => "imgur",
            Upload::Catbox => "catbox",
            Upload::Litterbox => "litterbox",
        }
    }
}

#[derive(Clone)]
pub struct Config {
    pub save: bool,
    pub folder: String,
    pub annotate: bool,
    pub notify: bool,
    pub hk_region: Hotkey,
    pub hk_full: Hotkey,
    pub upload: Upload,
    pub imgur_id: String,
    pub welcome_done: bool,
    pub tray_hint_shown: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            save: true,
            folder: crate::output::default_dir().to_string_lossy().into_owned(),
            annotate: true,
            notify: true,
            hk_region: Hotkey { mods: 0, vk: VK_SNAPSHOT as u32 },
            hk_full: Hotkey { mods: MOD_CONTROL, vk: VK_SNAPSHOT as u32 },
            upload: Upload::None,
            imgur_id: String::new(),
            welcome_done: false,
            tray_hint_shown: false,
        }
    }
}

/// Dossier des données de l'app : %APPDATA%\ScreenApp.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("ScreenApp")
}

fn path() -> PathBuf {
    data_dir().join("config.ini")
}

fn parse_hotkey(v: &str) -> Option<Hotkey> {
    let (m, k) = v.split_once(',')?;
    Some(Hotkey { mods: m.trim().parse().ok()?, vk: k.trim().parse().ok()? })
}

impl Config {
    /// Charge les réglages ; `None` au tout premier lancement.
    pub fn load() -> Option<Config> {
        let text = std::fs::read_to_string(path())
            .or_else(|_| {
                // Reprise des réglages de l'ancienne version (Capt).
                let old = data_dir().with_file_name("Capt").join("config.ini");
                std::fs::read_to_string(old)
            })
            .ok()?;
        let mut c = Config::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "save" => c.save = v == "1",
                "folder" if !v.is_empty() => c.folder = v.to_string(),
                "annotate" => c.annotate = v == "1",
                "notify" => c.notify = v == "1",
                "hotkey_region" => c.hk_region = parse_hotkey(v).unwrap_or(c.hk_region),
                "hotkey_full" => c.hk_full = parse_hotkey(v).unwrap_or(c.hk_full),
                "upload" => c.upload = Upload::ALL.into_iter().find(|u| u.key() == v).unwrap_or(Upload::None),
                "imgur_client_id" => c.imgur_id = v.to_string(),
                "welcome_done" => c.welcome_done = v == "1",
                "tray_hint_shown" => c.tray_hint_shown = v == "1",
                _ => {}
            }
        }
        Some(c)
    }

    pub fn save(&self) {
        let b = |v: bool| if v { "1" } else { "0" };
        let text = format!(
            "# Réglages de ScreenApp (modifiables dans l'app)\r\n\
             save={}\r\nfolder={}\r\nannotate={}\r\nnotify={}\r\n\
             hotkey_region={},{}\r\nhotkey_full={},{}\r\nupload={}\r\nimgur_client_id={}\r\nwelcome_done={}\r\ntray_hint_shown={}\r\n",
            b(self.save), self.folder, b(self.annotate), b(self.notify),
            self.hk_region.mods, self.hk_region.vk, self.hk_full.mods, self.hk_full.vk,
            self.upload.key(), self.imgur_id, b(self.welcome_done), b(self.tray_hint_shown),
        );
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, text);
    }
}

/// Touches proposées pour les raccourcis.
pub fn key_choices() -> Vec<(String, u32)> {
    let mut v = vec![("Impr. écran".to_string(), VK_SNAPSHOT as u32)];
    v.extend((1..=12).map(|i| (format!("F{i}"), VK_F1 as u32 + i - 1)));
    v.extend((b'A'..=b'Z').map(|c| ((c as char).to_string(), c as u32)));
    v.extend((b'0'..=b'9').map(|c| ((c as char).to_string(), c as u32)));
    v
}

pub fn hotkey_text(h: Hotkey) -> String {
    let mut s = String::new();
    if h.mods & MOD_CONTROL != 0 {
        s += "Ctrl+";
    }
    if h.mods & MOD_ALT != 0 {
        s += "Alt+";
    }
    if h.mods & MOD_SHIFT != 0 {
        s += "Maj+";
    }
    let name = key_choices().into_iter().find(|(_, vk)| *vk == h.vk).map(|(n, _)| n).unwrap_or_else(|| "?".into());
    s + &name
}

// ---- Réglages courants, partagés par toute l'app (thread UI unique) ----

thread_local! {
    static CURRENT: std::cell::RefCell<Config> = std::cell::RefCell::new(Config::default());
}

pub fn get() -> Config {
    CURRENT.with(|c| c.borrow().clone())
}

pub fn set_current(c: Config) {
    CURRENT.with(|cur| *cur.borrow_mut() = c);
}

/// Modifie les réglages, les enregistre et les applique tout de suite.
pub fn update(f: impl FnOnce(&mut Config)) {
    let mut c = get();
    f(&mut c);
    c.save();
    crate::hotkeys::set(c.hk_region, c.hk_full);
    set_current(c);
    crate::on_config_changed();
}
