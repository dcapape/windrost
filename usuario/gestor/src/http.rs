//! HTTPS requests (RFC 9112), only to the GitHub servers and, for what is not there, to the
//! author's one given by the catalog.

use crate::tls::Tls;
use crate::{Result, print, say};
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use rustls::ClientConfig;

const GET: &str = "GET";
const HEAD: &str = "HEAD";
const MAX_REDIRECTS: u32 = 5;
const MAX_HEADERS: usize = 64 * 1024;
/// Without anyone's name: saying which program it is is enough.
const AGENT: &str = "gestor/1.0";

pub struct Client(Arc<ClientConfig>);

struct Response {
    status: u16,
    headers: String,
    body: Vec<u8>,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }

    /// Where it redirects, if what was requested at `url` is somewhere else.
    fn redirection(&self, url: &str, domain: Option<&str>) -> Result<Option<String>> {
        if !matches!(self.status, 301 | 302 | 303 | 307 | 308) {
            return Ok(None);
        }
        let next = self.header("location").ok_or("redirección sin destino")?;
        Ok(Some(match next.starts_with('/') {
            true => alloc::format!("https://{}{next}", split_url(url, domain)?.0),
            false => next.to_string(),
        }))
    }
}

fn find_header<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = headers.lines().filter_map(|line| line.split_once(':'));
    let (_, value) = lines.find(|(key, _)| key.trim().eq_ignore_ascii_case(name))?;
    Some(value.trim())
}

/// A redirect to anywhere else does not belong to the official repositories. `domain` is that of
/// the author, if they do not publish on GitHub.
fn is_allowed(host: &str, domain: Option<&str>) -> bool {
    let is_author = |domain: &str| match host.strip_suffix(domain) {
        Some(rest) => rest.is_empty() || rest.ends_with('.'),
        None => false,
    };
    matches!(host, "github.com" | "api.github.com")
        || host.ends_with(".githubusercontent.com")
        || domain.is_some_and(is_author)
}

fn split_url<'a>(url: &'a str, domain: Option<&str>) -> Result<(&'a str, &'a str)> {
    let rest = url.strip_prefix("https://");
    let rest = rest.ok_or_else(|| alloc::format!("la dirección no es HTTPS: {url}"))?;
    let slash = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(slash);
    if !is_allowed(host, domain) {
        let text = "no es un servidor de GitHub ni del autor: no se baja nada";
        return Err(alloc::format!("{host} {text}").into());
    }
    let valid = path.bytes().all(|c| c.is_ascii_graphic());
    if !valid {
        return Err("la dirección lleva caracteres no válidos".into());
    }
    Ok((host, if path.is_empty() { "/" } else { path }))
}

impl Client {
    pub fn new() -> Result<Self> {
        crate::net::start()?;
        Ok(Self(crate::tls::config()?))
    }

    /// Query to the GitHub API.
    pub fn query(&self, path: &str) -> Result<String> {
        const LIMIT: usize = 8 << 20;
        let url = alloc::format!("https://api.github.com/{path}");
        let response = self.follow(&url, "application/vnd.github+json", LIMIT, None, None)?;
        match response.status {
            200 => Ok(String::from_utf8(response.body).map_err(|_| "respuesta no válida")?),
            404 => Err("GitHub no tiene ninguna versión publicada con ese nombre".into()),
            403 | 429 => {
                let wait = response.header("x-ratelimit-reset").and_then(|time| {
                    let time: u64 = time.parse().ok()?;
                    Some(time.saturating_sub(crate::system::unix_time()) / 60 + 1)
                });
                Err(match wait {
                    Some(minutes) => alloc::format!(
                        "GitHub admite 60 consultas por hora y se han gastado: \
                         prueba dentro de {minutes} minutos"
                    ),
                    None => "GitHub rechaza la consulta: prueba más tarde".to_string(),
                }
                .into())
            }
            status => Err(alloc::format!("GitHub responde con el error {status}").into()),
        }
    }

    /// The list of apps of Rustyard.
    pub fn list(&self, url: &str) -> Result<Vec<u8>> {
        let response = self.follow(url, "application/octet-stream", 8 << 20, None, None)?;
        match response.status {
            200 => Ok(response.body),
            status => Err(alloc::format!("GitHub responde con el error {status}").into()),
        }
    }

    /// Latest release of a project, without spending API queries: the `releases/latest` page
    /// redirects to its own.
    pub fn latest(&self, repository: &str) -> Result<String> {
        let url = alloc::format!("https://github.com/{repository}/releases/latest");
        let response = self.get(GET, &url, "text/html", 1 << 20, None, None)?;
        let next = response.header("location").unwrap_or_default();
        let (_, version) = next
            .split_once("/releases/tag/")
            .ok_or("no se puede saber cuál es su última versión")?;
        Ok(version.replace("%2B", "+"))
    }

    /// The manifest of a version in the winget repository.
    pub fn manifest(&self, package: &str, version: &str) -> Result<String> {
        let letter = package[..1].to_ascii_lowercase();
        let folder = package.replace('.', "/");
        let url = alloc::format!(
            "https://raw.githubusercontent.com/microsoft/winget-pkgs/master/manifests/\
             {letter}/{folder}/{version}/{package}.installer.yaml"
        );
        let response = self.follow(&url, "text/plain", 1 << 20, None, None)?;
        match response.status {
            200 => Ok(String::from_utf8(response.body).map_err(|_| "ficha no válida")?),
            404 => Err(alloc::format!("winget no tiene la ficha de la versión {version}").into()),
            status => Err(alloc::format!("GitHub responde con el error {status}").into()),
        }
    }

    /// The size of a file on its author's website.
    pub fn size(&self, url: &str, domain: &str) -> Result<usize> {
        let mut url = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let response = self.get(
                HEAD,
                &url,
                "application/octet-stream",
                0,
                None,
                Some(domain),
            )?;
            if let Some(next) = response.redirection(&url, Some(domain))? {
                url = next;
                continue;
            }
            let size = response.header("content-length");
            let size = size.and_then(|size| size.parse().ok());
            return match (response.status, size) {
                (200, Some(size)) => Ok(size),
                (200, None) => Err("el servidor no dice cuánto ocupa la descarga".into()),
                (status, _) => {
                    Err(alloc::format!("la descarga falla con el error {status}").into())
                }
            };
        }
        Err("demasiadas redirecciones".into())
    }

    /// The last change to a file in the code of a project, also without spending queries.
    pub fn latest_change(&self, repository: &str, path: &str) -> Result<String> {
        const LENGTH: usize = 12;
        let url = alloc::format!("https://github.com/{repository}/commits/HEAD/{path}.atom");
        let response = self.follow(&url, "application/atom+xml", 1 << 20, None, None)?;
        let text = String::from_utf8(response.body).unwrap_or_default();
        let change = text.split_once("Commit/").map(|(_, rest)| rest);
        let change = change.and_then(|rest| rest.get(..LENGTH));
        let is_hash = |change: &&str| change.bytes().all(|c| c.is_ascii_hexdigit());
        let change = change.filter(is_hash);
        Ok(change
            .ok_or("no se puede saber cuál es su último cambio")?
            .to_string())
    }

    /// Downloads a file of that exact size, showing the progress.
    pub fn download(&self, url: &str, size: usize, domain: Option<&str>) -> Result<Vec<u8>> {
        let response = self.follow(url, "application/octet-stream", size, Some(size), domain)?;
        match response.status {
            200 if response.body.len() == size => Ok(response.body),
            200 => Err("la descarga no tiene el tamaño anunciado".into()),
            status => Err(alloc::format!("la descarga falla con el error {status}").into()),
        }
    }

    fn follow(
        &self,
        url: &str,
        accept: &str,
        limit: usize,
        progress: Option<usize>,
        domain: Option<&str>,
    ) -> Result<Response> {
        let mut url = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let response = self.get(GET, &url, accept, limit, progress, domain)?;
            match response.redirection(&url, domain)? {
                Some(next) => url = next,
                None => return Ok(response),
            }
        }
        Err("demasiadas redirecciones".into())
    }

    fn get(
        &self,
        method: &str,
        url: &str,
        accept: &str,
        limit: usize,
        progress: Option<usize>,
        domain: Option<&str>,
    ) -> Result<Response> {
        let (host, path) = split_url(url, domain)?;
        let request = alloc::format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {AGENT}\r\n\
             Accept: {accept}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
        );
        let mut tls = Tls::open(self.0.clone(), host, request.as_bytes())?;

        let mut data = Vec::new();
        let end = loop {
            if let Some(at) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                break at;
            }
            if data.len() > MAX_HEADERS || !tls.receive(&mut data)? {
                return Err("respuesta HTTP no válida".into());
            }
        };
        let headers = core::str::from_utf8(&data[..end]).map_err(|_| "respuesta HTTP no válida")?;
        let headers = headers.to_string();
        let status = headers
            .strip_prefix("HTTP/1.1 ")
            .and_then(|rest| rest.get(..3));
        let status: u16 = status
            .and_then(|status| status.parse().ok())
            .ok_or("respuesta HTTP no válida")?;
        data.drain(..end + 4);

        // Only the headers were requested.
        if method == HEAD {
            return Ok(Response {
                status,
                headers,
                body: Vec::new(),
            });
        }
        let chunked = find_header(&headers, "transfer-encoding")
            .is_some_and(|value| value.eq_ignore_ascii_case("chunked"));
        let length = find_header(&headers, "content-length");
        let length: Option<usize> = length.and_then(|length| length.parse().ok());
        if length.is_some_and(|length| length > limit && status == 200) {
            return Err("la respuesta es mayor de lo esperado".into());
        }
        let progress = progress.filter(|_| status == 200);
        let mut body = crate::reserve(progress.unwrap_or(0) + 16 * 1024)?;
        body.append(&mut data);
        let mut shown = 0;
        loop {
            if let Some(total) = progress {
                while shown < 10 && body.len() * 10 >= total * (shown + 1) {
                    shown += 1;
                    print!(" {}%", shown * 10);
                }
            }
            let complete = match length {
                Some(length) => body.len() >= length,
                None => chunked && body.ends_with(b"0\r\n\r\n") && unchunk(&body).is_some(),
            };
            if complete {
                break;
            }
            // The margin is for the chunk markers.
            if body.len() > limit + limit / 8 + 1024 {
                return Err("la respuesta es mayor de lo esperado".into());
            }
            if !tls.receive(&mut body)? {
                // Without an announced size there is no way to know whether it is complete.
                return Err("la conexión se ha cortado a medias".into());
            }
        }
        if progress.is_some() {
            say!("");
        }
        match length {
            Some(length) => body.truncate(length),
            None => body = unchunk(&body).ok_or("respuesta HTTP no válida")?,
        }
        Ok(Response {
            status,
            headers,
            body,
        })
    }
}

/// Joins a body sent in chunks. `None` if it is not complete.
fn unchunk(mut data: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let end = data.windows(2).position(|bytes| bytes == b"\r\n")?;
        let size = core::str::from_utf8(&data[..end]).ok()?;
        let size = size.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        data = &data[end + 2..];
        if size == 0 {
            return Some(body);
        }
        body.extend_from_slice(data.get(..size)?);
        data = data.get(size..)?.strip_prefix(b"\r\n")?;
    }
}
