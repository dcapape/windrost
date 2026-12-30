//! An HTTP request (RFC 9112) and its response.

use super::channel::{Channel, host_header};
use super::handles::{Thing, event};
use super::{Result, cookies, error};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::sync::atomic::Ordering::Relaxed;

const MAX_REDIRECTS: u32 = 10;
const MAX_HEADERS: usize = 256 * 1024;

/// Request options (`INTERNET_FLAG_*`).
pub mod flag {
    pub const SECURE: u32 = 0x0080_0000;
    pub const NO_REDIRECT: u32 = 0x0020_0000;
    pub const NO_COOKIES: u32 = 0x0008_0000;
    pub const RELOAD: u32 = 0x8000_0000;
    pub const PRAGMA_NO_CACHE: u32 = 0x0000_0100;
    /// They are written the same as the certificate errors they forgive.
    pub const IGNORE_CERTIFICATE: u32 = 0x3000;
}

/// What is left to read of the body.
enum Body {
    /// The amount is known.
    Counted(u64),
    /// In chunks, and what is left of the one being read.
    Chunks(u64),
    /// Until the server closes the connection.
    ToEnd,
    Finished,
}

/// What to do after a response.
pub enum Next {
    /// It is the good one.
    Stay,
    /// The same request, to another address.
    Again,
    /// And without its body.
    AgainEmpty,
}

pub struct Exchange {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub verb: String,
    pub path: String,
    /// The program's.
    pub headers: Vec<(String, String)>,
    pub user: Option<(String, String)>,
    /// The one for the proxy.
    pub proxy_user: Option<(String, String)>,
    /// Whose cookies it uses.
    pub jar: u64,
    channel: Option<Channel>,
    /// The proxy did not want to connect to the server, and the response is its own.
    is_refused: bool,
    /// The response: its first line and the others.
    pub status: u16,
    pub status_line: String,
    pub answer: Vec<(String, String)>,
    /// What has been received and not yet read.
    raw: Vec<u8>,
    body: Body,
    /// With the chunk markers already removed.
    ready: Vec<u8>,
}

pub fn split_headers(text: &str) -> Vec<(String, String)> {
    let lines = text.split(['\r', '\n']).filter(|line| !line.is_empty());
    let pairs = lines.filter_map(|line| line.split_once(':'));
    pairs
        .map(|(name, value)| (name.trim().into(), value.trim().into()))
        .collect()
}

pub fn find<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let same = |(key, _): &&(String, String)| key.eq_ignore_ascii_case(name);
    headers.iter().find(same).map(|(_, value)| value.as_str())
}

/// Three bytes in every four characters (RFC 4648), for the user and their password.
fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in data.chunks(3) {
        let byte = |at: usize| group.get(at).copied().unwrap_or(0) as u32;
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for at in 0..4 {
            text.push(match at <= group.len() {
                true => LETTERS[(bits >> (18 - at * 6)) as usize & 63] as char,
                false => '=',
            });
        }
    }
    text
}

impl Exchange {
    pub fn new(secure: bool, host: String, port: u16, verb: String, path: String) -> Self {
        Self {
            secure,
            host,
            port,
            verb,
            path,
            headers: Vec::new(),
            user: None,
            proxy_user: None,
            jar: cookies::COMMON,
            channel: None,
            is_refused: false,
            status: 0,
            status_line: String::new(),
            answer: Vec::new(),
            raw: Vec::new(),
            body: Body::Finished,
            ready: Vec::new(),
        }
    }

    pub fn url(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        let host = host_header(&self.host, self.port, self.secure);
        alloc::format!("{scheme}://{host}{}", self.path)
    }

    /// What is sent, without the body.
    pub fn request_text(&self, thing: &Thing, flags: u32, size: Option<u64>) -> String {
        let mut text = alloc::format!("{} {} HTTP/1.1\r\n", self.verb, self.path);
        let mut add = |name: &str, value: &str| {
            text.push_str(&alloc::format!("{name}: {value}\r\n"));
        };
        for (name, value) in &self.headers {
            add(name, value);
        }
        let missing = |name: &str| find(&self.headers, name).is_none();
        if missing("Host") {
            add("Host", &host_header(&self.host, self.port, self.secure));
        }
        if missing("User-Agent") && !thing.agent.is_empty() {
            add("User-Agent", &thing.agent);
        }
        if missing("Accept") {
            add("Accept", "*/*");
        }
        if let Some(size) = size
            && missing("Content-Length")
            && missing("Transfer-Encoding")
        {
            add("Content-Length", &size.to_string());
        }
        if flags & flag::NO_COOKIES == 0
            && missing("Cookie")
            && let Some(cookies) =
                cookies::matching(self.jar, &self.host, &self.path, self.secure, false)
        {
            add("Cookie", &cookies);
        }
        if let Some((user, password)) = &self.user
            && missing("Authorization")
        {
            let both = base64(alloc::format!("{user}:{password}").as_bytes());
            add("Authorization", &alloc::format!("Basic {both}"));
        }
        if flags & (flag::RELOAD | flag::PRAGMA_NO_CACHE) != 0 && missing("Cache-Control") {
            add("Cache-Control", "no-cache");
        }
        if missing("Connection") {
            add("Connection", "close");
        }
        text.push_str("\r\n");
        text
    }

    /// The header that says who asks the proxy, if it has to be said.
    fn proxy_header(&self) -> String {
        match &self.proxy_user {
            Some((user, password)) if find(&self.headers, "Proxy-Authorization").is_none() => {
                let both = base64(alloc::format!("{user}:{password}").as_bytes());
                alloc::format!("Proxy-Authorization: Basic {both}\r\n")
            }
            _ => String::new(),
        }
    }

    /// How the proxy is asked to connect to the server. The port always goes.
    fn tunnel_text(&self, thing: &Thing) -> String {
        let place = alloc::format!("{}:{}", self.host, self.port);
        let mut text = alloc::format!("CONNECT {place} HTTP/1.1\r\nHost: {place}\r\n");
        if !thing.agent.is_empty() {
            text.push_str(&alloc::format!("User-Agent: {}\r\n", thing.agent));
        }
        let own = find(&self.headers, "Proxy-Authorization");
        if let Some(own) = own {
            text.push_str(&alloc::format!("Proxy-Authorization: {own}\r\n"));
        }
        text + &self.proxy_header() + "\r\n"
    }

    /// Connects and sends the request, with whatever there already is of the body.
    pub fn start(
        &mut self,
        handle: u64,
        thing: &Thing,
        flags: u32,
        data: &[u8],
        total: u64,
    ) -> Result {
        let ignored = thing.ignored.load(Relaxed) | flags & flag::IGNORE_CERTIFICATE;
        let timeouts = [0, 1, 2].map(|at| thing.timeouts[at].load(Relaxed));
        let way = thing.proxy().way(self.secure, &self.host, self.port);
        let (host, port) = match &way {
            Some((host, port)) => (host, *port),
            None => (&self.host, self.port),
        };
        let mut channel = Channel::open(host, port, timeouts)?;
        self.is_refused = false;
        self.raw.clear();
        self.ready.clear();
        self.answer.clear();
        if self.secure {
            if way.is_some()
                && let Some(answer) = channel.tunnel(&self.tunnel_text(thing))?
            {
                (self.raw, self.is_refused) = (answer, true);
                self.channel = Some(channel);
                return Ok(());
            }
            channel.encrypt(&self.host, ignored, thing.checks_revocation.load(Relaxed))?;
        }
        let sends_body = total > 0 || !matches!(self.verb.as_str(), "GET" | "HEAD" | "DELETE");
        let mut head = self.request_text(thing, flags, sends_body.then_some(total));
        if way.is_some() && !self.secure {
            // A proxy has to be told the whole address, and who asks.
            let start = self.verb.len() + 1;
            head.replace_range(start..start + self.path.len(), &self.url());
            head.insert_str(head.len() - 2, &self.proxy_header());
        }
        thing.notify(handle, event::SENDING_REQUEST, &[]);
        channel.send(&[head.as_bytes(), data].concat())?;
        let sent = (head.len() + data.len()) as u32;
        thing.notify(handle, event::REQUEST_SENT, &sent.to_le_bytes());
        self.channel = Some(channel);
        Ok(())
    }

    /// More body of the request.
    pub fn write(&mut self, data: &[u8]) -> Result {
        if self.is_refused {
            // The one that has answered does not want it.
            return Ok(());
        }
        let channel = self.channel.as_mut();
        channel.ok_or(error::INCORRECT_HANDLE_STATE)?.send(data)
    }

    fn fill(&mut self) -> Result<bool> {
        match &mut self.channel {
            Some(channel) => channel.receive(&mut self.raw),
            None => Ok(false),
        }
    }

    /// Waits for the response and reads its headers.
    pub fn finish(&mut self, handle: u64, thing: &Thing, flags: u32) -> Result {
        thing.notify(handle, event::RECEIVING_RESPONSE, &[]);
        loop {
            let end = loop {
                if thing.is_closed() {
                    return Err(error::OPERATION_CANCELLED);
                }
                if let Some(at) = self.raw.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    break at;
                }
                if self.raw.len() > MAX_HEADERS {
                    return Err(error::INVALID_RESPONSE);
                }
                if !self.fill()? {
                    return Err(match self.raw.is_empty() {
                        true => error::CONNECTION_ABORTED,
                        false => error::INVALID_RESPONSE,
                    });
                }
            };
            let text = String::from_utf8_lossy(&self.raw[..end]).into_owned();
            self.raw.drain(..end + 4);
            let (line, rest) = text.split_once("\r\n").unwrap_or((&text, ""));
            let status = line.split(' ').nth(1).and_then(|code| code.parse().ok());
            self.status = match status {
                Some(status) if line.starts_with("HTTP/") => status,
                _ => return Err(error::INVALID_RESPONSE),
            };
            (self.status_line, self.answer) = (line.into(), split_headers(rest));
            // The "keep sending" ones are not the response.
            if self.status >= 200 || self.status == 101 {
                break;
            }
        }
        let received = text_size(&self.answer) + self.status_line.len() as u32;
        thing.notify(handle, event::RESPONSE_RECEIVED, &received.to_le_bytes());
        let is_chunked = find(&self.answer, "Transfer-Encoding")
            .is_some_and(|how| how.to_ascii_lowercase().contains("chunked"));
        let length = find(&self.answer, "Content-Length").and_then(|text| text.parse().ok());
        self.body = match () {
            _ if self.verb == "HEAD" || matches!(self.status, 204 | 304) => Body::Finished,
            _ if is_chunked => Body::Chunks(0),
            _ => length.map_or(Body::ToEnd, Body::Counted),
        };
        if flags & flag::NO_COOKIES == 0 && !self.is_refused {
            let given = self.answer.iter();
            for (_, value) in given.filter(|(name, _)| name.eq_ignore_ascii_case("Set-Cookie")) {
                cookies::store(self.jar, &self.host, &self.path, value);
            }
        }
        Ok(())
    }

    /// Sends the whole request and waits for the response, following redirections.
    pub fn send(&mut self, handle: u64, thing: &Thing, flags: u32, data: &[u8]) -> Result {
        let mut data = data;
        for _ in 0..=MAX_REDIRECTS {
            self.start(handle, thing, flags, data, data.len() as u64)?;
            self.finish(handle, thing, flags)?;
            if flags & flag::NO_REDIRECT != 0 {
                return Ok(());
            }
            // An encrypted connection does not move on to one that is not.
            match self.follow(false)? {
                Next::Stay => return Ok(()),
                Next::Again => {}
                Next::AgainEmpty => data = &[],
            }
            let url = self.url();
            let bytes: Vec<u8> = match thing.narrow_callback.load(Relaxed) {
                true => url.bytes().chain([0]).collect(),
                false => {
                    let units = url.encode_utf16().chain([0]);
                    units.flat_map(u16::to_le_bytes).collect()
                }
            };
            thing.notify(handle, event::REDIRECT, &bytes);
        }
        Err(error::REDIRECT_FAILED)
    }

    /// If the response sends it to another address, prepares the request for it. It fails if it
    /// would stop being encrypted, unless that is allowed.
    pub fn follow(&mut self, allows_plain: bool) -> Result<Next> {
        let is_redirect = matches!(self.status, 301 | 302 | 303 | 307 | 308) && !self.is_refused;
        let Some(next) = find(&self.answer, "Location").filter(|_| is_redirect) else {
            return Ok(Next::Stay);
        };
        let whole = crate::address::combine(
            &crate::text::wide(&self.url()),
            &crate::text::wide(next),
            0x2000_0000,
        );
        let Ok(place) = crate::crack::Place::parse(&whole) else {
            return Ok(Next::Stay);
        };
        if self.secure && !place.secure && !allows_plain {
            return Err(error::REDIRECT_FAILED);
        }
        let mut result = Next::Again;
        if matches!(self.status, 301..=303) && !matches!(&self.verb[..], "GET" | "HEAD") {
            self.verb = "GET".into();
            result = Next::AgainEmpty;
            self.headers
                .retain(|(name, _)| !name.to_ascii_lowercase().starts_with("content-"));
        }
        let is_exposed = self.secure && !place.secure;
        if is_exposed || !place.host.eq_ignore_ascii_case(&self.host) {
            // The credentials were for the other server, and not to be seen on the way.
            self.user = None;
            self.headers.retain(|(name, _)| {
                !["host", "authorization", "cookie"].contains(&name.to_ascii_lowercase().as_str())
            });
        }
        (self.secure, self.host) = (place.secure, place.host);
        (self.port, self.path) = (place.port, place.path);
        Ok(result)
    }

    /// Brings more body into `ready`. `false` if there is no more.
    fn more(&mut self) -> Result<bool> {
        loop {
            match self.body {
                Body::Finished | Body::Counted(0) => {
                    self.body = Body::Finished;
                    self.channel = None;
                    return Ok(false);
                }
                Body::Counted(left) | Body::Chunks(left) if left > 0 => {
                    if self.raw.is_empty() && !self.fill()? {
                        // The server closed the connection before finishing.
                        return Err(error::CONNECTION_ABORTED);
                    }
                    let count = left.min(self.raw.len() as u64);
                    self.ready.extend(self.raw.drain(..count as usize));
                    let left = left - count;
                    self.body = match self.body {
                        Body::Counted(_) => Body::Counted(left),
                        // Each chunk is followed by a line break.
                        _ if left == 0 => {
                            while self.raw.len() < 2 {
                                if !self.fill()? {
                                    return Err(error::CONNECTION_ABORTED);
                                }
                            }
                            self.raw.drain(..2);
                            Body::Chunks(0)
                        }
                        _ => Body::Chunks(left),
                    };
                    return Ok(true);
                }
                Body::ToEnd => {
                    if self.raw.is_empty() && !self.fill()? {
                        self.body = Body::Finished;
                        continue;
                    }
                    self.ready.append(&mut self.raw);
                    return Ok(true);
                }
                _ => {
                    let end = loop {
                        if let Some(at) = self.raw.windows(2).position(|bytes| bytes == b"\r\n") {
                            break at;
                        }
                        if !self.fill()? {
                            return Err(error::CONNECTION_ABORTED);
                        }
                    };
                    let line = String::from_utf8_lossy(&self.raw[..end]).into_owned();
                    self.raw.drain(..end + 2);
                    let size = line.split(';').next().unwrap_or("").trim();
                    let size = u64::from_str_radix(size, 16);
                    self.body = match size.map_err(|_| error::INVALID_RESPONSE)? {
                        0 => Body::Finished,
                        size => Body::Chunks(size),
                    };
                }
            }
        }
    }

    /// What can be read without waiting, after having waited for something to arrive.
    pub fn available(&mut self) -> Result<usize> {
        while self.ready.is_empty() && self.more()? {}
        Ok(self.ready.len())
    }

    /// Fills `size` bytes, unless it ends earlier.
    pub fn read(&mut self, size: usize) -> Result<Vec<u8>> {
        while self.ready.len() < size && self.more()? {}
        let count = size.min(self.ready.len());
        Ok(self.ready.drain(..count).collect())
    }

    /// The response just as it arrived, with `end` after each line.
    pub fn answer_text(&self, end: &str) -> String {
        let mut text = alloc::format!("{}{end}", self.status_line);
        for (name, value) in &self.answer {
            text.push_str(&alloc::format!("{name}: {value}{end}"));
        }
        text
    }
}

fn text_size(headers: &[(String, String)]) -> u32 {
    let sizes = headers
        .iter()
        .map(|(name, value)| name.len() + value.len() + 4);
    sizes.sum::<usize>() as u32
}
