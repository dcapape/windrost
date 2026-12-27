//! Peticiones HTTPS (RFC 9112), solo a los servidores de GitHub.

use crate::tls::Tls;
use crate::{Result, print, say};
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use rustls::ClientConfig;

const MAX_REDIRECTS: u32 = 5;
const MAX_HEADERS: usize = 64 * 1024;
/// Sin el nombre de nadie: basta con decir qué programa es.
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
}

fn find_header<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = headers.lines().filter_map(|line| line.split_once(':'));
    let (_, value) = lines.find(|(key, _)| key.trim().eq_ignore_ascii_case(name))?;
    Some(value.trim())
}

/// Una redirección a cualquier otro sitio no es de los repositorios oficiales.
fn is_allowed(host: &str) -> bool {
    matches!(host, "github.com" | "api.github.com") || host.ends_with(".githubusercontent.com")
}

fn split_url(url: &str) -> Result<(&str, &str)> {
    let rest = url.strip_prefix("https://");
    let rest = rest.ok_or_else(|| alloc::format!("la dirección no es HTTPS: {url}"))?;
    let slash = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(slash);
    if !is_allowed(host) {
        return Err(alloc::format!("{host} no es un servidor de GitHub: no se baja nada").into());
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

    /// Consulta de la API de GitHub.
    pub fn query(&self, path: &str) -> Result<String> {
        const LIMIT: usize = 8 << 20;
        let url = alloc::format!("https://api.github.com/{path}");
        let response = self.follow(&url, "application/vnd.github+json", LIMIT, None)?;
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

    /// Última versión de un proyecto, sin gastar consultas de la API: la página
    /// `releases/latest` redirige a la suya.
    pub fn latest(&self, repository: &str) -> Result<String> {
        let url = alloc::format!("https://github.com/{repository}/releases/latest");
        let response = self.get(&url, "text/html", 1 << 20, None)?;
        let next = response.header("location").unwrap_or_default();
        let (_, version) = next
            .split_once("/releases/tag/")
            .ok_or("no se puede saber cuál es su última versión")?;
        Ok(version.replace("%2B", "+"))
    }

    /// El último cambio de un archivo del código de un proyecto, también sin gastar consultas.
    pub fn latest_change(&self, repository: &str, path: &str) -> Result<String> {
        const LENGTH: usize = 12;
        let url = alloc::format!("https://github.com/{repository}/commits/HEAD/{path}.atom");
        let response = self.follow(&url, "application/atom+xml", 1 << 20, None)?;
        let text = String::from_utf8(response.body).unwrap_or_default();
        let change = text.split_once("Commit/").map(|(_, rest)| rest);
        let change = change.and_then(|rest| rest.get(..LENGTH));
        let is_hash = |change: &&str| change.bytes().all(|c| c.is_ascii_hexdigit());
        let change = change.filter(is_hash);
        Ok(change
            .ok_or("no se puede saber cuál es su último cambio")?
            .to_string())
    }

    /// Baja un archivo de ese tamaño exacto, mostrando el progreso.
    pub fn download(&self, url: &str, size: usize) -> Result<Vec<u8>> {
        let response = self.follow(url, "application/octet-stream", size, Some(size))?;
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
    ) -> Result<Response> {
        let mut url = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let response = self.get(&url, accept, limit, progress)?;
            if !matches!(response.status, 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            let next = response
                .header("location")
                .ok_or("redirección sin destino")?;
            url = match next.starts_with('/') {
                true => alloc::format!("https://{}{next}", split_url(&url)?.0),
                false => next.to_string(),
            };
        }
        Err("demasiadas redirecciones".into())
    }

    fn get(
        &self,
        url: &str,
        accept: &str,
        limit: usize,
        progress: Option<usize>,
    ) -> Result<Response> {
        let (host, path) = split_url(url)?;
        let request = alloc::format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {AGENT}\r\n\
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
            // El margen es para las marcas de los trozos.
            if body.len() > limit + limit / 8 + 1024 {
                return Err("la respuesta es mayor de lo esperado".into());
            }
            if !tls.receive(&mut body)? {
                // Sin tamaño anunciado no se puede saber si está entera.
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

/// Junta un cuerpo enviado a trozos. `None` si no está completo.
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
