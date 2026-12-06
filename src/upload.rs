//! Envoi vers des hébergeurs via WinHTTP (fourni par Windows : rien à embarquer).

use crate::util::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Networking::WinHttp::*;

pub enum Target {
    Imgur(String), // Client ID
    Catbox,
    Litterbox,
    PasteRs,
}

impl Target {
    pub fn name(&self) -> &'static str {
        match self {
            Target::Imgur(_) => "Imgur",
            Target::Catbox => "Catbox",
            Target::Litterbox => "Litterbox",
            Target::PasteRs => "paste.rs",
        }
    }
}

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// POST HTTPS ; renvoie (code HTTP, corps de la réponse).
fn post(host: &str, path: &str, headers: &str, body: &[u8]) -> Result<(u32, String), String> {
    request("POST", host, path, headers, body).map(|(st, b)| (st, String::from_utf8_lossy(&b).into_owned()))
}

/// GET HTTPS d'une URL complète (les redirections sont suivies).
pub fn get(url: &str, headers: &str) -> Result<(u32, Vec<u8>), String> {
    let rest = url.strip_prefix("https://").ok_or("adresse non sécurisée")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    request("GET", host, path, headers, &[])
}

fn request(method: &str, host: &str, path: &str, headers: &str, body: &[u8]) -> Result<(u32, Vec<u8>), String> {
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
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 60_000, 60_000);
        let conn = Handle(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0));
        if conn.0.is_null() {
            return Err(format!("connexion à {host} impossible"));
        }
        let req = Handle(WinHttpOpenRequest(
            conn.0,
            wide(method).as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return Err("requête impossible".into());
        }
        let h = wide(headers);
        let ok = WinHttpSendRequest(
            req.0,
            if headers.is_empty() { null() } else { h.as_ptr() },
            if headers.is_empty() { 0 } else { u32::MAX }, // longueur auto (chaîne terminée par 0)
            body.as_ptr() as _,
            body.len() as u32,
            body.len() as u32,
            0,
        ) != 0
            && WinHttpReceiveResponse(req.0, null_mut()) != 0;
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
}

fn multipart(fields: &[(&str, &str)], file_field: &str, file_name: &str, data: &[u8]) -> (String, Vec<u8>) {
    let boundary = "----ScreenAppBoundary7d1f3b2a9c";
    let mut body = Vec::with_capacity(data.len() + 512);
    for (k, v) in fields {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"{file_name}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("Content-Type: multipart/form-data; boundary={boundary}\r\n"), body)
}

/// Extrait "link":"..." d'une réponse JSON Imgur.
fn json_link(s: &str) -> Option<String> {
    let i = s.find("\"link\"")?;
    let rest = &s[i + 6..];
    let start = rest.find('"')? + 1;
    let end = rest[start..].find('"')? + start;
    Some(rest[start..end].replace("\\/", "/"))
}

/// Envoie `data` (nommé `file_name`) et renvoie le lien public.
pub fn send(target: &Target, file_name: &str, data: &[u8]) -> Result<String, String> {
    let (status, body) = match target {
        Target::Catbox => {
            let (h, b) = multipart(&[("reqtype", "fileupload")], "fileToUpload", file_name, data);
            post("catbox.moe", "/user/api.php", &h, &b)?
        }
        Target::Litterbox => {
            let (h, b) = multipart(&[("reqtype", "fileupload"), ("time", "72h")], "fileToUpload", file_name, data);
            post("litterbox.catbox.moe", "/resources/internals/api.php", &h, &b)?
        }
        Target::Imgur(id) => {
            let (h, b) = multipart(&[], "image", file_name, data);
            let h = format!("{h}Authorization: Client-ID {id}\r\n");
            let (st, body) = post("api.imgur.com", "/3/image", &h, &b)?;
            return match (st, json_link(&body)) {
                (200, Some(link)) => Ok(link),
                _ => Err(format!("Imgur a refusé l'envoi (code {st}). Vérifie ton Client ID.")),
            };
        }
        Target::PasteRs => post("paste.rs", "/", "Content-Type: text/plain; charset=utf-8\r\n", data)?,
    };
    let link = body.trim();
    if (200..300).contains(&status) && link.starts_with("http") {
        Ok(link.to_string())
    } else {
        Err(format!("{} a refusé l'envoi (code {status}).", target.name()))
    }
}
