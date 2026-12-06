//! Journal minimal (%APPDATA%\ScreenApp\screenapp.log) pour diagnostiquer les problèmes.

use std::io::Write;

pub fn line(msg: &str) {
    let dir = crate::config::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("screenapp.log");
    // Le journal ne grossit pas indéfiniment.
    if std::fs::metadata(&path).map(|m| m.len() > 256 * 1024).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let t = crate::output::file_name();
        let _ = writeln!(f, "{} {}", &t[8..], msg);
    }
}

/// En cas de plantage, la cause est écrite dans le journal avant la fermeture.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        line(&format!("PLANTAGE : {info}"));
    }));
}
