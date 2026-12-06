//! Réglages, stockés en texte simple dans %APPDATA%\Capt\config.ini.

use crate::upload::Dest;
use std::path::PathBuf;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: u32, // MOD_CONTROL | MOD_ALT | MOD_SHIFT
    pub vk: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Png,
    Jpg,
    Bmp,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Png, Format::Jpg, Format::Bmp];
    pub fn ext(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpg => "jpg",
            Format::Bmp => "bmp",
        }
    }
}

#[derive(Clone)]
pub struct Config {
    pub save: bool,
    pub folder: String,
    pub annotate: bool, // toujours ouvrir les outils de dessin (sinon : Maj au relâchement)
    pub sound: bool,
    pub format: Format,
    pub jpeg_quality: u8,
    pub cursor: bool,
    pub hide_icons: bool,
    pub notify: bool,
    pub hk_region: Hotkey,
    pub hk_full: Hotkey,
    pub hk_gif: Hotkey,
    pub hk_window: Hotkey,
    pub image_dest: Dest,
    pub auto_upload: bool,
    pub file_dest: Dest,
    pub text_dest: Dest,
    pub imgur_id: String,
    pub welcome_done: bool,
    pub tray_hint_shown: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            save: true,
            folder: crate::output::default_dir().to_string_lossy().into_owned(),
            annotate: false,
            sound: true,
            format: Format::Png,
            jpeg_quality: 90,
            cursor: false,
            hide_icons: false,
            notify: true,
            hk_region: Hotkey { mods: 0, vk: VK_SNAPSHOT as u32 },
            hk_full: Hotkey { mods: MOD_CONTROL, vk: VK_SNAPSHOT as u32 },
            hk_gif: Hotkey { mods: MOD_SHIFT, vk: VK_SNAPSHOT as u32 },
            hk_window: Hotkey { mods: MOD_ALT, vk: VK_SNAPSHOT as u32 },
            image_dest: Dest::Catbox,
            auto_upload: false,
            file_dest: Dest::Catbox,
            text_dest: Dest::PasteRs,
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
    pub fn hotkeys(&self) -> [Hotkey; 4] {
        [self.hk_region, self.hk_full, self.hk_gif, self.hk_window]
    }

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
                "annotate_always" => c.annotate = v == "1",
                "sound" => c.sound = v == "1",
                "format" => c.format = Format::ALL.into_iter().find(|f| f.ext() == v).unwrap_or(Format::Png),
                "jpeg_quality" => c.jpeg_quality = v.parse::<u8>().unwrap_or(90).clamp(40, 100),
                "cursor" => c.cursor = v == "1",
                "hide_icons" => c.hide_icons = v == "1",
                "notify" => c.notify = v == "1",
                "hotkey_region" => c.hk_region = parse_hotkey(v).unwrap_or(c.hk_region),
                "hotkey_full" => c.hk_full = parse_hotkey(v).unwrap_or(c.hk_full),
                "hotkey_gif" => c.hk_gif = parse_hotkey(v).unwrap_or(c.hk_gif),
                "hotkey_window" => c.hk_window = parse_hotkey(v).unwrap_or(c.hk_window),
                "upload" => {
                    // Ancienne version : un seul réglage d'envoi automatique.
                    let d = Dest::from_key(v);
                    c.auto_upload = d != Dest::None;
                    if c.auto_upload {
                        c.image_dest = d;
                    }
                }
                "image_dest" => c.image_dest = Dest::from_key(v),
                "auto_upload" => c.auto_upload = v == "1",
                "file_dest" => c.file_dest = Dest::from_key(v),
                "text_dest" => c.text_dest = Dest::from_key(v),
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
             save={}\r\nfolder={}\r\nannotate_always={}\r\nnotify={}\r\n\
             sound={}\r\nformat={}\r\njpeg_quality={}\r\ncursor={}\r\nhide_icons={}\r\n\
             hotkey_region={},{}\r\nhotkey_full={},{}\r\nhotkey_gif={},{}\r\nhotkey_window={},{}\r\nimage_dest={}\r\nauto_upload={}\r\nfile_dest={}\r\ntext_dest={}\r\nimgur_client_id={}\r\nwelcome_done={}\r\ntray_hint_shown={}\r\n",
            b(self.save), self.folder, b(self.annotate), b(self.notify),
            b(self.sound), self.format.ext(), self.jpeg_quality, b(self.cursor), b(self.hide_icons),
            self.hk_region.mods, self.hk_region.vk, self.hk_full.mods, self.hk_full.vk,
            self.hk_gif.mods, self.hk_gif.vk, self.hk_window.mods, self.hk_window.vk,
            self.image_dest.key(), b(self.auto_upload), self.file_dest.key(), self.text_dest.key(), self.imgur_id, b(self.welcome_done), b(self.tray_hint_shown),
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
    crate::hotkeys::set(c.hotkeys());
    set_current(c);
    crate::on_config_changed();
}
