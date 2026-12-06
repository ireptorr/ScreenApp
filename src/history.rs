//! Historique des dernières captures et liens (%APPDATA%\ScreenApp\history.txt).
//! Une ligne par élément : date \t type \t chemin \t lien. Les 60 plus récents sont gardés.

#[derive(Clone)]
pub struct Entry {
    pub when: String,
    pub kind: String,
    pub path: String,
    pub link: String,
}

fn file() -> std::path::PathBuf {
    crate::config::data_dir().join("history.txt")
}

pub fn load() -> Vec<Entry> {
    let text = std::fs::read_to_string(file()).unwrap_or_default();
    let mut v: Vec<Entry> = text
        .lines()
        .filter_map(|l| {
            let mut it = l.split('\t');
            Some(Entry {
                when: it.next()?.to_string(),
                kind: it.next()?.to_string(),
                path: it.next().unwrap_or("").to_string(),
                link: it.next().unwrap_or("").to_string(),
            })
        })
        .collect();
    v.reverse(); // plus récent d'abord
    v
}

fn save(mut v: Vec<Entry>) {
    v.truncate(60);
    v.reverse();
    let text: String = v.iter().map(|e| format!("{}\t{}\t{}\t{}\n", e.when, e.kind, e.path, e.link)).collect();
    let _ = std::fs::create_dir_all(crate::config::data_dir());
    let _ = std::fs::write(file(), text);
}

fn now() -> String {
    let n = crate::output::file_name(); // Capture_AAAA-MM-JJ_HH-MM-SS
    let d = &n[8..];
    format!("{}/{}/{} {}:{}", &d[8..10], &d[5..7], &d[0..4], &d[11..13], &d[14..16])
}

/// Ajoute un élément ; `kind` : « Zone », « Écran », « Fenêtre », « GIF », « Fichier », « Texte ».
pub fn add(kind: &str, path: &str, link: &str) {
    let mut v = load();
    v.insert(0, Entry { when: now(), kind: kind.into(), path: path.into(), link: link.into() });
    save(v);
}

/// Complète le dernier élément portant ce chemin (ou ce nom) avec le lien obtenu.
pub fn set_link(name: &str, link: &str) {
    let mut v = load();
    if let Some(e) = v.iter_mut().find(|e| e.link.is_empty() && (e.path.ends_with(name) || e.path == name)) {
        e.link = link.into();
    } else {
        v.insert(0, Entry { when: now(), kind: "Envoi".into(), path: name.into(), link: link.into() });
    }
    save(v);
}

pub fn clear() {
    let _ = std::fs::remove_file(file());
}
