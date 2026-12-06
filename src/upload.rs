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
    let u = parse_url(url)?;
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
        let tracked = body.len() > 256 * 1024 && PROGRESS.with(|p| p.borrow().is_some());
        let ok = if tracked {
            // Gros fichier : envoi par morceaux pour suivre la progression.
            let mut ok = WinHttpSendRequest(
                req.0,
                if headers.is_empty() { null() } else { h.as_ptr() },
                if headers.is_empty() { 0 } else { u32::MAX },
                null(),
                0,
                body.len() as u32,
                0,
            ) != 0;
            let total = body.len() as u64;
            let mut sent = 0usize;
            while ok && sent < body.len() {
                let n = (body.len() - sent).min(64 * 1024);
                let mut written = 0u32;
                ok = WinHttpWriteData(req.0, body[sent..].as_ptr() as _, n as u32, &mut written) != 0 && written > 0;
                sent += written as usize;
                PROGRESS.with(|p| {
                    if let Some(f) = p.borrow().as_ref() {
                        f(sent as u64, total);
                    }
                });
            }
            ok && WinHttpReceiveResponse(req.0, null_mut()) != 0
        } else {
            WinHttpSendRequest(
                req.0,
                if headers.is_empty() { null() } else { h.as_ptr() },
                if headers.is_empty() { 0 } else { u32::MAX },
                body.as_ptr() as _,
                body.len() as u32,
                body.len() as u32,
                0,
            ) != 0
                && WinHttpReceiveResponse(req.0, null_mut()) != 0
        };
        if !ok {
            return Err(format!("pas de réponse de {} (connexion internet ?)", u.host));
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
}

pub fn get(url: &str, headers: &str) -> Result<(u32, Vec<u8>), String> {
    request("GET", url, headers, &[])
}

const BOUNDARY: &str = "----ScreenAppBoundary7d1f3b2a9c";

fn multipart(fields: &[(String, String)], file: Option<(&str, &str, &[u8])>) -> (String, Vec<u8>) {
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend_from_slice(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    if let Some((field, name, data)) = file {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: {}\r\n\r\n",
                mime(name)
            )
            .as_bytes(),
        );
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    (format!("Content-Type: multipart/form-data; boundary={BOUNDARY}\r\n"), body)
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

fn urlencode(s: &str) -> String {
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
pub fn send(dest: &Dest, kind: Kind, file_name: &str, data: &[u8], user_key: &str) -> Result<String, String> {
    let id = if user_key.is_empty() { builtin_key(dest) } else { user_key };
    match send_to(dest, kind, file_name, data, id) {
        Err(e) if matches!(dest, Dest::Imgur | Dest::Imgbb) && kind == Kind::Image && !id.is_empty() => {
            crate::log::line(&format!("{} indisponible ({e}), envoi sur Catbox", dest.name()));
            send_to(&Dest::Catbox, kind, file_name, data, id).map_err(|e2| format!("{e} Catbox : {e2}"))
        }
        r => r,
    }
}

fn send_to(dest: &Dest, kind: Kind, file_name: &str, data: &[u8], imgur_id: &str) -> Result<String, String> {
    let ok_link = |status: u32, body: Vec<u8>, who: &str| {
        let text = String::from_utf8_lossy(&body);
        let link = text.trim();
        if (200..300).contains(&status) && link.starts_with("http") {
            Ok(link.to_string())
        } else {
            Err(format!("{who} a refusé l'envoi (code {status})."))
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
            let (st, body) = request("POST", url, &h, &b)?;
            ok_link(st, body, &dest.name())
        }
        Dest::PasteRs => {
            let (st, body) = request("POST", "https://paste.rs/", "Content-Type: text/plain; charset=utf-8\r\n", data)?;
            ok_link(st, body, "paste.rs")
        }
        Dest::Gofile => {
            // Gofile garde le nom d'origine du fichier, sans compte ni limite de taille.
            let (h, b) = multipart(&[], Some(("file", file_name, data)));
            let (st, body) = request("POST", "https://upload.gofile.io/uploadfile", &h, &b)?;
            let text = String::from_utf8_lossy(&body);
            let link = json::parse(&text).and_then(|j| j.path("data.downloadPage").and_then(|l| l.str().map(String::from)));
            match link {
                Some(l) if (200..300).contains(&st) => Ok(l),
                _ => Err(format!("Gofile a refusé l'envoi (code {st}).")),
            }
        }
        Dest::Dpaste => {
            // API publique de dpaste.com, sans compte : formulaire, réponse = lien. Gardé 30 jours.
            let text = String::from_utf8_lossy(data);
            let body = format!("content={}&syntax=text&expiry_days=30", urlencode(&text));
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
            let (st, body) = request("POST", &url, &h, &b)?;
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
            let (st, body) = request("POST", "https://api.imgur.com/3/image", &h, &b)?;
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

    fn send(&self, kind: Kind, file_name: &str, data: &[u8]) -> Result<String, String> {
        let input = if kind == Kind::Text { String::from_utf8_lossy(data).into_owned() } else { String::new() };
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

        let (h, body): (String, Vec<u8>) = match body_type.as_str() {
            "None" => (String::new(), Vec::new()),
            "FormURLEncoded" => (
                "Content-Type: application/x-www-form-urlencoded\r\n".into(),
                args.iter().map(|(k, v)| format!("{}={}", urlencode(k), urlencode(v))).collect::<Vec<_>>().join("&").into_bytes(),
            ),
            "JSON" => ("Content-Type: application/json\r\n".into(), fill(&self.s("Data")).into_bytes()),
            "Binary" => (format!("Content-Type: {}\r\n", mime(file_name)), data.to_vec()),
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
        let (status, resp) = request(&method, &url, &format!("{headers}{h}"), &body)?;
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
