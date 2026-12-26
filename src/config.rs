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
    pub lang: String,  // auto, fr, en
    pub theme: String, // auto, dark, light
    pub translate_to: String, // langue des traductions : auto, ou un code de translate::LANGS
    pub capture_toolbar: bool, // barre d'outils dès l'appui (sinon : capture directe)
    pub recent_colors: Vec<u32>, // couleurs personnalisées récentes (COLORREF)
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
    pub imgbb_key: String,
    pub welcome_done: bool,
    pub tray_hint_shown: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            save: true,
            folder: crate::output::default_dir().to_string_lossy().into_owned(),
            lang: "auto".into(),
            theme: "auto".into(),
            translate_to: "auto".into(),
            capture_toolbar: true,
            recent_colors: Vec::new(),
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
            image_dest: default_image_dest(),
            auto_upload: false,
            file_dest: Dest::Gofile,
            text_dest: Dest::Dpaste,
            imgur_id: String::new(),
            imgbb_key: String::new(),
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
        let mut dest_v2 = false;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "image_dest_v2" => dest_v2 = true,
                "save" => c.save = v == "1",
                "folder" if !v.is_empty() => c.folder = v.to_string(),
                "annotate_always" => c.annotate = v == "1",
                "capture_toolbar" => c.capture_toolbar = v == "1",
                "lang" => c.lang = v.to_string(),
                "theme" => c.theme = v.to_string(),
                "translate_to" => c.translate_to = v.to_string(),
                "recent_colors" => c.recent_colors = v.split(',').filter_map(|x| u32::from_str_radix(x.trim(), 16).ok()).take(6).collect(),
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
                // Catbox renomme les fichiers : on passe à Gofile, qui garde le nom.
                "file_dest" => c.file_dest = if v == "catbox" { Dest::Gofile } else { Dest::from_key(v) },
                // paste.rs refuse désormais les envois : on passe à dpaste.com.
                "text_dest" => c.text_dest = if v == "pasters" { Dest::Dpaste } else { Dest::from_key(v) },
                "imgur_client_id" => c.imgur_id = v.to_string(),
                "imgbb_key" => c.imgbb_key = v.to_string(),
                "welcome_done" => c.welcome_done = v == "1",
                "tray_hint_shown" => c.tray_hint_shown = v == "1",
                _ => {}
            }
        }
        // 0.9.1 : Imgur (aperçu sur Discord) remplace Catbox, l'ancien choix par défaut.
        if !dest_v2 && c.image_dest == Dest::Catbox && c.image_dest != default_image_dest() {
            c.image_dest = default_image_dest();
        }
        Some(c)
    }

    pub fn save(&self) {
        let b = |v: bool| if v { "1" } else { "0" };
        let text = format!(
            "# Réglages de ScreenApp (modifiables dans l'app)\r\n\
             save={}\r\nfolder={}\r\nannotate_always={}\r\nnotify={}\r\n\
             sound={}\r\nformat={}\r\njpeg_quality={}\r\ncursor={}\r\nhide_icons={}\r\n\
             hotkey_region={},{}\r\nhotkey_full={},{}\r\nhotkey_gif={},{}\r\nhotkey_window={},{}\r\nimage_dest={}\r\nauto_upload={}\r\nfile_dest={}\r\ntext_dest={}\r\nimgur_client_id={}\r\nwelcome_done={}\r\ntray_hint_shown={}\r\ncapture_toolbar={}\r\nlang={}\r\ntheme={}\r\nrecent_colors={}\r\nimage_dest_v2=1\r\nimgbb_key={}\r\ntranslate_to={}\r\n",
            b(self.save), self.folder, b(self.annotate), b(self.notify),
            b(self.sound), self.format.ext(), self.jpeg_quality, b(self.cursor), b(self.hide_icons),
            self.hk_region.mods, self.hk_region.vk, self.hk_full.mods, self.hk_full.vk,
            self.hk_gif.mods, self.hk_gif.vk, self.hk_window.mods, self.hk_window.vk,
            self.image_dest.key(), b(self.auto_upload), self.file_dest.key(), self.text_dest.key(), self.imgur_id, b(self.welcome_done), b(self.tray_hint_shown), b(self.capture_toolbar), self.lang, self.theme,
            self.recent_colors.iter().map(|c| format!("{c:06X}")).collect::<Vec<_>>().join(","),
            self.imgbb_key, self.translate_to,
        );
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, text);
    }
}

/// Hébergeur d'images par défaut : celui dont l'app a une clé (aperçu sur Discord), sinon Catbox.
pub fn default_image_dest() -> Dest {
    if !crate::upload::BUILTIN_IMGBB_KEY.is_empty() {
        Dest::Imgbb
    } else if !crate::upload::BUILTIN_IMGUR_ID.is_empty() {
        Dest::Imgur
    } else {
        Dest::Catbox
    }
}

impl Config {
    /// Clé de l'utilisateur pour un hébergeur qui en demande une.
    pub fn key_for(&self, d: &Dest) -> String {
        match d {
            Dest::Imgur => self.imgur_id.clone(),
            Dest::Imgbb => self.imgbb_key.clone(),
            _ => String::new(),
        }
    }
}

/// Touches proposées pour les raccourcis.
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
    s + &key_name(h.vk)
}

/// Nom lisible d'une touche, en français, pour n'importe quelle touche du clavier.
pub fn key_name(vk: u32) -> String {
    let fixed = match vk {
        0x2C => "Impr. écran",
        0x2D => "Inser",
        0x2E => "Suppr",
        0x24 => "Début",
        0x23 => "Fin",
        0x21 => "Page préc.",
        0x22 => "Page suiv.",
        0x13 => "Pause",
        0x91 => "Arrêt défil.",
        0x90 => "Verr. num.",
        0x14 => "Verr. maj.",
        0x20 => "Espace",
        0x0D => "Entrée",
        0x09 => "Tab",
        0x08 => "Retour arr.",
        0x1B => "Échap",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x5D => "Menu",
        0x6A => "Pavé *",
        0x6B => "Pavé +",
        0x6D => "Pavé -",
        0x6E => "Pavé ,",
        0x6F => "Pavé /",
        0xAD => "Muet",
        0xAE => "Volume -",
        0xAF => "Volume +",
        0xB0 => "Piste suiv.",
        0xB1 => "Piste préc.",
        0xB3 => "Lecture/Pause",
        _ => "",
    };
    if !fixed.is_empty() {
        return fixed.to_string();
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => return (vk as u8 as char).to_string(),
        0x60..=0x69 => return format!("Pavé {}", vk - 0x60),
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        _ => {}
    }
    // Autres touches (ponctuation selon la disposition du clavier…) : nom donné par Windows.
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyNameTextW, MapVirtualKeyW, MAPVK_VK_TO_VSC};
        let sc = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
        if sc != 0 {
            let mut buf = [0u16; 64];
            let n = GetKeyNameTextW((sc << 16) as i32, buf.as_mut_ptr(), 64);
            if n > 0 {
                let t = String::from_utf16_lossy(&buf[..n as usize]);
                let mut c = t.chars();
                return match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => t,
                };
            }
        }
    }
    format!("Touche {vk}")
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
