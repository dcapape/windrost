//! Las galletas que mandan los servidores, mientras dure el programa: no se guardan en el
//! disco, así que se olvidan como las de sesión.

use super::dates;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::user::Lock;

struct Cookie {
    name: String,
    value: String,
    domain: String,
    /// Vale también para los servidores de dentro del dominio.
    inside: bool,
    path: String,
    secure: bool,
    only_http: bool,
    /// En unidades de `FILETIME`.
    expires: Option<u64>,
}

static JAR: Lock<Vec<Cookie>> = Lock::new(Vec::new());

fn in_domain(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

fn in_path(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || folder.ends_with('/') || rest.starts_with('/'))
}

/// Apunta una, escrita como en la cabecera `Set-Cookie` (RFC 6265).
pub fn store(host: &str, path: &str, text: &str) -> bool {
    let mut parts = text.split(';');
    let first = parts.next().unwrap_or("");
    let (name, value) = first.split_once('=').unwrap_or(("", first));
    let (name, value) = (name.trim(), value.trim());
    if name.is_empty() && value.is_empty() {
        return false;
    }
    let host = host.to_ascii_lowercase();
    let folder = path.rfind('/').unwrap_or(0);
    let now = dates::now();
    let mut cookie = Cookie {
        name: name.into(),
        value: value.into(),
        domain: host.clone(),
        inside: false,
        path: if folder == 0 {
            "/".into()
        } else {
            path[..folder].into()
        },
        secure: false,
        only_http: false,
        expires: None,
    };
    let mut has_age = false;
    for part in parts {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "domain" if !value.is_empty() => {
                let domain = value.trim_start_matches('.').to_ascii_lowercase();
                // Nadie las pone para otros, ni para todo un `.com`.
                if !in_domain(&host, &domain) || !domain.contains('.') && domain != host {
                    return false;
                }
                (cookie.domain, cookie.inside) = (domain, true);
            }
            "path" if value.starts_with('/') => cookie.path = value.into(),
            "secure" => cookie.secure = true,
            "httponly" => cookie.only_http = true,
            "max-age" => {
                if let Ok(seconds) = value.parse::<i64>() {
                    has_age = true;
                    let units = seconds.max(0) as u64;
                    cookie.expires = Some(now.saturating_add(units.saturating_mul(10_000_000)));
                }
            }
            "expires" if !has_age => cookie.expires = dates::parse(value),
            _ => {}
        }
    }
    let mut jar = JAR.lock();
    jar.retain(|old| {
        let is_same =
            old.name == cookie.name && old.domain == cookie.domain && old.path == cookie.path;
        !is_same && old.expires.is_none_or(|end| end > now)
    });
    if cookie.expires.is_none_or(|end| end > now) {
        jar.push(cookie);
    }
    true
}

/// Las que van a esa dirección, como en la cabecera `Cookie`. A los programas no se les
/// enseñan las que son solo de HTTP.
pub fn matching(host: &str, path: &str, secure: bool, for_program: bool) -> Option<String> {
    let host = host.to_ascii_lowercase();
    let now = dates::now();
    let jar = JAR.lock();
    let mut found: Vec<&Cookie> = jar
        .iter()
        .filter(|cookie| {
            let same_place = match cookie.inside {
                true => in_domain(&host, &cookie.domain),
                false => host == cookie.domain,
            };
            same_place
                && in_path(path, &cookie.path)
                && (secure || !cookie.secure)
                && !(for_program && cookie.only_http)
                && cookie.expires.is_none_or(|end| end > now)
        })
        .collect();
    // Primero las de carpetas más concretas.
    found.sort_by_key(|cookie| core::cmp::Reverse(cookie.path.len()));
    let texts: Vec<String> = found
        .iter()
        .map(|cookie| match cookie.name.is_empty() {
            true => cookie.value.to_string(),
            false => alloc::format!("{}={}", cookie.name, cookie.value),
        })
        .collect();
    (!texts.is_empty()).then(|| texts.join("; "))
}
