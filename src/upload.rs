//! Envoi vers des hébergeurs via WinHTTP (fourni par Windows : rien à embarquer).
//! Hébergeurs intégrés + hébergeurs personnalisés au format .sxcu (comme ShareX).

use crate::json::{self, Json};
use crate::util::wide;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Networking::WinHttp::*;

/// Type de contenu envoyé.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Image = 0,
    File = 1,
    Text = 2,
}

/// Contenu d'un envoi : en mémoire (capture, texte) ou lu sur le disque au fil de l'envoi,
/// par morceaux de 64 Ko : un fichier de 2 Go ne prend pas 2 Go de mémoire.
#[derive(Clone)]
pub enum Data {
    Mem(Vec<u8>),
    File(PathBuf, u64),
}

impl Data {
    /// Fichier sur le disque, avec sa taille actuelle.
    pub fn file(path: &std::path::Path) -> Option<Data> {
        std::fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| Data::File(path.to_path_buf(), m.len()))
    }

    pub fn len(&self) -> u64 {
        match self {
            Data::Mem(v) => v.len() as u64,
            Data::File(_, n) => *n,
        }
    }

    /// Contenu complet en mémoire (pour le texte, qui part dans un formulaire).
    fn load(&self) -> Result<std::borrow::Cow<'_, [u8]>, String> {
        match self {
            Data::Mem(v) => Ok(std::borrow::Cow::Borrowed(v)),
            Data::File(p, _) => std::fs::read(p).map(std::borrow::Cow::Owned).map_err(|_| "lecture du fichier impossible".to_string()),
        }
    }
}

/// Morceau du corps d'une requête : octets prêts, ou contenu à lire au moment de l'envoi.
enum Part<'a> {
    Bytes(std::borrow::Cow<'a, [u8]>),
    Data(&'a Data),
}

impl Part<'_> {
    fn len(&self) -> u64 {
        match self {
            Part::Bytes(b) => b.len() as u64,
            Part::Data(d) => d.len(),
        }
    }
}

/// Une destination : intégrée ou personnalisée (nom du .sxcu).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Dest {
    None,
    Imgur,
    Imgbb,
    Catbox,
    Litterbox,
    PasteRs,
    Dpaste,
    Gofile,
    Custom(String),
}

impl Dest {
    pub fn key(&self) -> String {
        match self {
            Dest::None => "none".into(),
            Dest::Imgur => "imgur".into(),
            Dest::Imgbb => "imgbb".into(),
            Dest::Catbox => "catbox".into(),
            Dest::Litterbox => "litterbox".into(),
            Dest::PasteRs => "pasters".into(),
            Dest::Dpaste => "dpaste".into(),
            Dest::Gofile => "gofile".into(),
            Dest::Custom(n) => format!("custom:{n}"),
        }
    }
    pub fn from_key(k: &str) -> Dest {
        match k {
            "imgur" => Dest::Imgur,
            "imgbb" => Dest::Imgbb,
            "catbox" => Dest::Catbox,
            "litterbox" => Dest::Litterbox,
            "pasters" => Dest::PasteRs,
            "dpaste" => Dest::Dpaste,
            "gofile" => Dest::Gofile,
            _ => match k.strip_prefix("custom:") {
                Some(n) => Dest::Custom(n.to_string()),
                None => Dest::None,
            },
        }
    }
    pub fn name(&self) -> String {
        match self {
            Dest::None => "Aucun".into(),
            Dest::Imgur => "Imgur".into(),
            Dest::Imgbb => "ImgBB".into(),
            Dest::Catbox => "Catbox".into(),
            Dest::Litterbox => "Litterbox (72 h)".into(),
            Dest::PasteRs => "paste.rs".into(),
            Dest::Dpaste => "dpaste.com".into(),
            Dest::Gofile => "Gofile".into(),
            Dest::Custom(n) => n.clone(),
        }
    }
    /// Destinations intégrées possibles pour un type.
    pub fn builtins(kind: Kind) -> Vec<Dest> {
        match kind {
            Kind::Image => vec![Dest::None, Dest::Catbox, Dest::Litterbox, Dest::Imgbb, Dest::Imgur],
            Kind::File => vec![Dest::Gofile, Dest::Catbox, Dest::Litterbox],
            Kind::Text => vec![Dest::Dpaste, Dest::PasteRs, Dest::Catbox],
        }
    }
}

// ---------- HTTP ----------

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

struct Url<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    path: String,
}

fn parse_url(url: &str) -> Result<Url<'_>, String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("adresse invalide : {url}"));
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h, p.parse().unwrap_or(443)),
        _ => (hostport, if secure { 443 } else { 80 }),
    };
    Ok(Url { secure, host, port, path })
}

thread_local! {
    /// Suivi d'envoi du fil courant : appelé avec (octets envoyés, total).
    static PROGRESS: std::cell::RefCell<Option<Box<dyn Fn(u64, u64)>>> = const { std::cell::RefCell::new(None) };
}

/// Active le suivi de progression pour les requêtes de ce fil.
pub fn set_progress(f: Option<Box<dyn Fn(u64, u64)>>) {
    PROGRESS.with(|p| *p.borrow_mut() = f);
}

/// Requête HTTP(S) ; renvoie (code, corps). Les redirections sont suivies.
pub fn request(method: &str, url: &str, headers: &str, body: &[u8]) -> Result<(u32, Vec<u8>), String> {
    request_parts(method, url, headers, &[Part::Bytes(std::borrow::Cow::Borrowed(body))])
}

fn request_parts(method: &str, url: &str, headers: &str, parts: &[Part]) -> Result<(u32, Vec<u8>), String> {
    let u = parse_url(url)?;
    let total: u64 = parts.iter().map(|p| p.len()).sum();
    if total > u32::MAX as u64 {
        return Err("fichier trop gros".into());
    }
    unsafe {
        let session = Handle(WinHttpOpen(
            wide(concat!("ScreenApp/", env!("CARGO_PKG_VERSION"))).as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ));
        if session.0.is_null() {
            return Err("WinHTTP indisponible".into());
        }
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 60_000, 120_000);
        let conn = Handle(WinHttpConnect(session.0, wide(u.host).as_ptr(), u.port, 0));
        if conn.0.is_null() {
            return Err(format!("connexion à {} impossible", u.host));
        }
        let req = Handle(WinHttpOpenRequest(
            conn.0,
            wide(method).as_ptr(),
            wide(&u.path).as_ptr(),
            null(),
            null(),
            null(),
            if u.secure { WINHTTP_FLAG_SECURE } else { 0 },
        ));
        if req.0.is_null() {
            return Err("requête impossible".into());
        }
        let h = wide(headers);
        let (hp, hl) = if headers.is_empty() { (null(), 0) } else { (h.as_ptr(), u32::MAX) };
        let small = total <= 256 * 1024 && !parts.iter().any(|p| matches!(p, Part::Data(Data::File(..))));
        if small {
            // Petit corps : envoyé d'un bloc (WinHTTP peut alors le renvoyer s'il suit une redirection).
            let body: Vec<u8> = parts
                .iter()
                .flat_map(|p| match p {
                    Part::Bytes(b) => b.iter().copied().collect::<Vec<u8>>(),
                    Part::Data(Data::Mem(v)) => v.clone(),
                    Part::Data(Data::File(..)) => Vec::new(),
                })
                .collect();
            let ok = WinHttpSendRequest(req.0, hp, hl, body.as_ptr() as _, body.len() as u32, body.len() as u32, 0) != 0
                && WinHttpReceiveResponse(req.0, null_mut()) != 0;
            return read_response(&req, ok, u.host);
        }
        // Gros corps : envoyé par morceaux de 64 Ko. Rien n'est recopié en entier en mémoire,
        // les fichiers sont lus au fur et à mesure, et la progression est suivie.
        let mut ok = WinHttpSendRequest(req.0, hp, hl, null(), 0, total as u32, 0) != 0;
        let mut sent = 0u64;
        let mut read_failed = false;
        let mut write = |chunk: &[u8]| -> bool {
            let mut off = 0usize;
            while off < chunk.len() {
                let mut written = 0u32;
                if WinHttpWriteData(req.0, chunk[off..].as_ptr() as _, (chunk.len() - off) as u32, &mut written) == 0 || written == 0 {
                    return false;
                }
                off += written as usize;
            }
            sent += chunk.len() as u64;
            PROGRESS.with(|p| {
                if let Some(f) = p.borrow().as_ref() {
                    f(sent, total);
                }
            });
            true
        };
        const CHUNK: usize = 64 * 1024;
        let mut buf: Vec<u8> = Vec::new();
        for part in parts {
            if !ok {
                break;
            }
            match part {
                Part::Bytes(b) => ok = b.chunks(CHUNK).all(&mut write),
                Part::Data(Data::Mem(v)) => ok = v.chunks(CHUNK).all(&mut write),
                Part::Data(Data::File(path, len)) => {
                    use std::io::Read;
                    let Ok(mut f) = std::fs::File::open(path) else {
                        read_failed = true;
                        break;
                    };
                    buf.resize(CHUNK, 0);
                    let mut left = *len;
                    while ok && left > 0 {
                        let want = (left as usize).min(CHUNK);
                        match f.read(&mut buf[..want]) {
                            Ok(n) if n > 0 => {
                                ok = write(&buf[..n]);
                                left -= n as u64;
                            }
                            _ => {
                                read_failed = true;
                                break;
                            }
                        }
                    }
                    if read_failed {
                        break;
                    }
                }
            }
        }
        drop(buf);
        if read_failed {
            return Err("le fichier a changé ou n'est plus lisible pendant l'envoi".into());
        }
        let ok = ok && WinHttpReceiveResponse(req.0, null_mut()) != 0;
        read_response(&req, ok, u.host)
    }
}

/// Code et corps de la réponse.
unsafe fn read_response(req: &Handle, ok: bool, host: &str) -> Result<(u32, Vec<u8>), String> {
    if !ok {
        return Err(format!("pas de réponse de {host} (connexion internet ?)"));
    }
    let mut status: u32 = 0;
    let mut len = 4u32;
    WinHttpQueryHeaders(
        req.0,
        WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
        null(),
        &mut status as *mut u32 as _,
        &mut len,
        null_mut(),
    );
    let mut out = Vec::new();
    loop {
        let mut avail = 0u32;
        if WinHttpQueryDataAvailable(req.0, &mut avail) == 0 || avail == 0 {
            break;
        }
        let start = out.len();
        out.resize(start + avail as usize, 0);
        let mut read = 0u32;
        if WinHttpReadData(req.0, out[start..].as_mut_ptr() as _, avail, &mut read) == 0 {
            break;
        }
        out.truncate(start + read as usize);
        if read == 0 {
            break;
        }
    }
    Ok((status, out))
}

/// Test automatique : envoie `data` tel quel (POST brut) et renvoie (code, corps).
pub fn post_raw(url: &str, data: &Data) -> Result<(u32, Vec<u8>), String> {
    request_parts("POST", url, "Content-Type: application/octet-stream\r\n", &[Part::Data(data)])
}

pub fn get(url: &str, headers: &str) -> Result<(u32, Vec<u8>), String> {
    request("GET", url, headers, &[])
}

const BOUNDARY: &str = "----ScreenAppBoundary7d1f3b2a9c";

fn multipart<'a>(fields: &[(String, String)], file: Option<(&str, &str, &'a Data)>) -> (String, Vec<Part<'a>>) {
    let mut head = Vec::new();
    for (k, v) in fields {
        head.extend_from_slice(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    let mut parts = Vec::new();
    let end = format!("--{BOUNDARY}--\r\n");
    match file {
        Some((field, name, data)) => {
            head.extend_from_slice(
                format!(
                    "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: {}\r\n\r\n",
                    mime(name)
                )
                .as_bytes(),
            );
            parts.push(Part::Bytes(head.into()));
            parts.push(Part::Data(data));
            parts.push(Part::Bytes(format!("\r\n{end}").into_bytes().into()));
        }
        None => {
            head.extend_from_slice(end.as_bytes());
            parts.push(Part::Bytes(head.into()));
        }
    }
    (format!("Content-Type: multipart/form-data; boundary={BOUNDARY}\r\n"), parts)
}

fn mime(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

pub fn urlencode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

// ---------- Envoi ----------

/// Envoie `data` (nommé `file_name`) vers `dest` et renvoie le lien public.
/// Client ID Imgur de ScreenApp (envois anonymes, non listés), utilisé quand l'utilisateur n'a pas mis le sien.
/// Un Client ID n'est pas un secret : il identifie l'app, comme dans ShareX.
pub const BUILTIN_IMGUR_ID: &str = "";
/// Clé ImgBB de l'app, utilisée quand l'utilisateur n'a pas mis la sienne (vide : chacun met sa clé).
pub const BUILTIN_IMGBB_KEY: &str = "";

/// Clé intégrée de l'app pour cet hébergeur, s'il en a une.
pub fn builtin_key(dest: &Dest) -> &'static str {
    match dest {
        Dest::Imgur => BUILTIN_IMGUR_ID,
        Dest::Imgbb => BUILTIN_IMGBB_KEY,
        _ => "",
    }
}

/// Envoi ; si Imgur refuse ou est injoignable (pays bloqué, quota), l'image part sur Catbox.
/// `user_key` : Client ID Imgur ou clé ImgBB de l'utilisateur (vide : celle de l'app).
pub fn send(dest: &Dest, kind: Kind, file_name: &str, data: &Data, user_key: &str) -> Result<String, String> {
    let id = if user_key.is_empty() { builtin_key(dest) } else { user_key };
    match send_to(dest, kind, file_name, data, id) {
        Err(e) if matches!(dest, Dest::Imgur | Dest::Imgbb) && kind == Kind::Image && !id.is_empty() => {
            crate::log::line(&format!("{} indisponible ({e}), envoi sur Catbox", dest.name()));
            send_to(&Dest::Catbox, kind, file_name, data, id).map_err(|e2| format!("{e} Catbox : {e2}"))
        }
        r => r,
    }
}

fn send_to(dest: &Dest, kind: Kind, file_name: &str, data: &Data, imgur_id: &str) -> Result<String, String> {
    let ok_link = |status: u32, body: Vec<u8>, who: &str| {
        let text = String::from_utf8_lossy(&body);
        // Le lien peut être précédé d'un BOM, d'espaces ou de texte : on prend le premier « http… ».
        let link = text.find("http").map(|i| text[i..].split(|c: char| c.is_whitespace() || c == '"' || c == '<').next().unwrap_or("").to_string());
        match link {
            Some(l) if (200..300).contains(&status) && l.len() > 10 => Ok(l),
            _ => {
                let snippet: String = text.trim().chars().filter(|c| !c.is_control()).take(120).collect();
                crate::log::line(&format!("{who} : code {status}, réponse « {snippet} »"));
                let why = if snippet.is_empty() { "réponse vide".to_string() } else { snippet };
                Err(format!("{who} a refusé l'envoi (code {status}) : {why}"))
            }
        }
    };
    match dest {
        Dest::None => Err("aucune destination choisie".into()),
        Dest::Catbox | Dest::Litterbox => {
            let mut fields = vec![("reqtype".to_string(), "fileupload".to_string())];
            let url = if *dest == Dest::Litterbox {
                fields.push(("time".into(), "72h".into()));
                "https://litterbox.catbox.moe/resources/internals/api.php"
            } else {
                "https://catbox.moe/user/api.php"
            };
            let name = if kind == Kind::Text && !file_name.contains('.') { format!("{file_name}.txt") } else { file_name.to_string() };
            let (h, b) = multipart(&fields, Some(("fileToUpload", &name, data)));
            let (st, body) = request_parts("POST", url, &h, &b)?;
            ok_link(st, body, &dest.name())
        }
        Dest::PasteRs => {
            let (st, body) = request_parts("POST", "https://paste.rs/", "Content-Type: text/plain; charset=utf-8\r\n", &[Part::Data(data)])?;
            ok_link(st, body, "paste.rs")
        }
        Dest::Gofile => {
            // Gofile garde le nom d'origine du fichier, sans compte ni limite de taille.
            let (h, b) = multipart(&[], Some(("file", file_name, data)));
            let (st, body) = request_parts("POST", "https://upload.gofile.io/uploadfile", &h, &b)?;
            let text = String::from_utf8_lossy(&body);
            let link = json::parse(&text).and_then(|j| j.path("data.downloadPage").and_then(|l| l.str().map(String::from)));
            match link {
                Some(l) if (200..300).contains(&st) => Ok(l),
                _ => Err(format!("Gofile a refusé l'envoi (code {st}).")),
            }
        }
        Dest::Dpaste => {
            // API publique de dpaste.com, sans compte : formulaire, réponse = lien. Gardé 30 jours.
            let raw = data.load()?;
            let body = format!("content={}&syntax=text&expiry_days=30", urlencode(&String::from_utf8_lossy(&raw)));
            drop(raw);
            let (st, body) = request(
                "POST",
                "https://dpaste.com/api/v2/",
                "Content-Type: application/x-www-form-urlencoded\r\n",
                body.as_bytes(),
            )?;
            ok_link(st, body, "dpaste.com")
        }
        Dest::Imgbb => {
            if imgur_id.is_empty() {
                return Err("ImgBB demande une clé API gratuite (onglet Envoi en ligne).".into());
            }
            let (h, b) = multipart(&[], Some(("image", file_name, data)));
            let url = format!("https://api.imgbb.com/1/upload?key={imgur_id}");
            let (st, body) = request_parts("POST", &url, &h, &b)?;
            let link = json::parse(&String::from_utf8_lossy(&body)).and_then(|j| j.path("data.url").and_then(|l| l.str().map(String::from)));
            match (st, link) {
                (200, Some(l)) => Ok(l),
                _ => Err(format!("ImgBB a refusé l'envoi (code {st}). Vérifie ta clé.")),
            }
        }
        Dest::Imgur => {
            if imgur_id.is_empty() {
                return Err("Imgur demande un Client ID (onglet Envoi en ligne).".into());
            }
            let (h, b) = multipart(&[], Some(("image", file_name, data)));
            let h = format!("{h}Authorization: Client-ID {imgur_id}\r\n");
            let (st, body) = request_parts("POST", "https://api.imgur.com/3/image", &h, &b)?;
            let link = json::parse(&String::from_utf8_lossy(&body)).and_then(|j| j.path("data.link").and_then(|l| l.str().map(String::from)));
            match (st, link) {
                (200, Some(l)) => Ok(l),
                _ => Err(format!("Imgur a refusé l'envoi (code {st}). Vérifie ton Client ID.")),
            }
        }
        Dest::Custom(name) => {
            let up = custom_by_name(name).ok_or_else(|| format!("hébergeur « {name} » introuvable"))?;
            up.send(kind, file_name, data)
        }
    }
}

// ---------- Hébergeurs personnalisés (.sxcu) ----------

pub struct Custom {
    pub name: String,
    pub kinds: Vec<Kind>,
    j: Json,
}

pub fn custom_dir() -> PathBuf {
    crate::config::data_dir().join("uploaders")
}

fn kinds_of(j: &Json) -> Vec<Kind> {
    let t = j.get("DestinationType").map(|v| v.to_text()).unwrap_or_default();
    let mut k = Vec::new();
    if t.contains("Image") {
        k.push(Kind::Image);
    }
    if t.contains("File") {
        k.push(Kind::File);
    }
    if t.contains("Text") {
        k.push(Kind::Text);
    }
    if k.is_empty() {
        k = vec![Kind::Image, Kind::File];
    }
    k
}

fn parse_custom(text: &str, fallback: &str) -> Result<Custom, String> {
    let j = json::parse(text).ok_or("ce fichier n'est pas un .sxcu valide (JSON illisible)")?;
    if j.get("RequestURL").and_then(|u| u.str()).is_none() {
        return Err("ce .sxcu n'a pas d'adresse d'envoi (RequestURL)".into());
    }
    let name = j.get("Name").and_then(|n| n.str()).filter(|n| !n.trim().is_empty()).unwrap_or(fallback).trim().to_string();
    Ok(Custom { name, kinds: kinds_of(&j), j })
}

/// Liste des hébergeurs personnalisés installés.
pub fn customs() -> Vec<Custom> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(custom_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x.eq_ignore_ascii_case("sxcu")).unwrap_or(false) {
                if let Ok(t) = std::fs::read_to_string(&p) {
                    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    if let Ok(c) = parse_custom(&t, &stem) {
                        v.push(c);
                    }
                }
            }
        }
    }
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    v
}

fn custom_by_name(name: &str) -> Option<Custom> {
    customs().into_iter().find(|c| c.name == name)
}

fn safe_file_name(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).collect()
}

/// Importe un fichier .sxcu ; renvoie le nom de l'hébergeur.
pub fn import_custom(path: &std::path::Path) -> Result<Custom, String> {
    let text = std::fs::read_to_string(path).map_err(|_| "fichier illisible".to_string())?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Hébergeur".into());
    let c = parse_custom(&text, &stem)?;
    let dir = custom_dir();
    std::fs::create_dir_all(&dir).map_err(|_| "dossier des hébergeurs inaccessible".to_string())?;
    std::fs::write(dir.join(format!("{}.sxcu", safe_file_name(&c.name))), text).map_err(|_| "enregistrement impossible".to_string())?;
    Ok(c)
}

pub fn remove_custom(name: &str) {
    if let Ok(rd) = std::fs::read_dir(custom_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if let Ok(t) = std::fs::read_to_string(&p) {
                let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                if parse_custom(&t, &stem).map(|c| c.name == name).unwrap_or(false) {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
}

impl Custom {
    fn s(&self, key: &str) -> String {
        self.j.get(key).map(|v| v.to_text()).unwrap_or_default()
    }

    fn send(&self, kind: Kind, file_name: &str, data: &Data) -> Result<String, String> {
        let input = if kind == Kind::Text { String::from_utf8_lossy(&data.load()?).into_owned() } else { String::new() };
        let fill = |t: &str| t.replace("{filename}", file_name).replace("$filename$", file_name).replace("{input}", &input).replace("$input$", &input);

        let mut url = fill(&self.s("RequestURL"));
        let params: Vec<String> = self
            .j
            .get("Parameters")
            .map(|p| p.entries().iter().map(|(k, v)| format!("{}={}", urlencode(k), urlencode(&fill(&v.to_text())))).collect())
            .unwrap_or_default();
        if !params.is_empty() {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&params.join("&"));
        }
        let mut headers = String::new();
        if let Some(h) = self.j.get("Headers") {
            for (k, v) in h.entries() {
                headers.push_str(&format!("{k}: {}\r\n", fill(&v.to_text())));
            }
        }
        let args: Vec<(String, String)> = self
            .j
            .get("Arguments")
            .map(|a| a.entries().iter().map(|(k, v)| (k.clone(), fill(&v.to_text()))).collect())
            .unwrap_or_default();
        let method = {
            let mut m = self.s("RequestMethod").to_uppercase();
            if m.is_empty() {
                m = self.s("RequestType").to_uppercase(); // anciens .sxcu
            }
            if m.is_empty() { "POST".to_string() } else { m }
        };
        let body_type = {
            let b = self.s("Body");
            if b.is_empty() { "MultipartFormData".to_string() } else { b }
        };
        let file_field = {
            let f = self.s("FileFormName");
            if f.is_empty() { "file".to_string() } else { f }
        };

        let bytes = |b: Vec<u8>| vec![Part::Bytes(b.into())];
        let (h, body): (String, Vec<Part>) = match body_type.as_str() {
            "None" => (String::new(), Vec::new()),
            "FormURLEncoded" => (
                "Content-Type: application/x-www-form-urlencoded\r\n".into(),
                bytes(args.iter().map(|(k, v)| format!("{}={}", urlencode(k), urlencode(v))).collect::<Vec<_>>().join("&").into_bytes()),
            ),
            "JSON" => ("Content-Type: application/json\r\n".into(), bytes(fill(&self.s("Data")).into_bytes())),
            "Binary" => (format!("Content-Type: {}\r\n", mime(file_name)), vec![Part::Data(data)]),
            _ => {
                // MultipartFormData : le texte va dans les arguments ({input}), sinon on joint le fichier.
                let file = if kind == Kind::Text && args.iter().any(|(_, v)| v.contains(&input) && !input.is_empty()) {
                    None
                } else {
                    Some((file_field.as_str(), file_name, data))
                };
                multipart(&args, file)
            }
        };
        let (status, resp) = request_parts(&method, &url, &format!("{headers}{h}"), &body)?;
        let text = String::from_utf8_lossy(&resp).into_owned();
        if !(200..300).contains(&status) {
            let err = self.s("ErrorMessage");
            let detail = if err.is_empty() { String::new() } else { format!(" : {}", render_template(&err, &text)) };
            return Err(format!("{} a refusé l'envoi (code {status}){detail}", self.name));
        }
        let tpl = {
            let u = self.s("URL");
            if u.is_empty() { "{response}".to_string() } else { u }
        };
        let link = render_template(&tpl, &text);
        if link.trim().is_empty() {
            Err(format!("{} n'a pas renvoyé de lien", self.name))
        } else {
            Ok(link.trim().to_string())
        }
    }
}

/// Gabarit de résultat : {response}, {json:chemin}, et l'ancienne syntaxe $json:chemin$.
fn render_template(tpl: &str, response: &str) -> String {
    let parsed = json::parse(response);
    let lookup = |expr: &str| -> String {
        let expr = expr.trim();
        if expr == "response" {
            return response.to_string();
        }
        if let Some(path) = expr.strip_prefix("json:") {
            return parsed.as_ref().and_then(|j| j.path(path)).map(|v| v.to_text()).unwrap_or_default();
        }
        String::new()
    };
    let mut out = String::new();
    let mut rest = tpl;
    while let Some(i) = rest.find(['{', '$']) {
        out.push_str(&rest[..i]);
        let open = rest.as_bytes()[i];
        let close = if open == b'{' { '}' } else { '$' };
        match rest[i + 1..].find(close) {
            Some(j) => {
                let expr = &rest[i + 1..i + 1 + j];
                if expr == "response" || expr.starts_with("json:") {
                    out.push_str(&lookup(expr));
                } else {
                    out.push_str(&rest[i..i + 2 + j]);
                }
                rest = &rest[i + 2 + j..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}
