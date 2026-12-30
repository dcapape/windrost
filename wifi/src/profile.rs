//! What is known of a network to come into it again, in the XML that Windows uses (`WLANProfile`).
//! Only the parts that make a difference are read.

use crate::security::{Kind, Method};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write;

/// Why a profile is not valid, with the numbers of Windows (`WLAN_REASON_CODE_*`).
pub mod wrong {
    pub const NOT_COMPATIBLE: u32 = 131_074;
    pub const WAY: u32 = 262_153;
    pub const SIZE: u32 = 262_148;
    pub const CHARACTER: u32 = 262_166;
    pub const KIND_OF_KEY: u32 = 262_168;
    pub const XML: u32 = 524_289;
    pub const NAME: u32 = 524_291;
    pub const KIND: u32 = 524_292;
    pub const WITHOUT_SECURITY: u32 = 524_294;
    pub const NETWORK_NAME: u32 = 524_307;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Security {
    Open,
    /// WPA2 with a password. It also goes into the WPA3 of the same network.
    Password,
    /// WPA3 with a password. It only accepts a WPA2 one if the profile says that it can.
    Sae {
        accepts_older: bool,
    },
}

impl Security {
    /// Whether it can come into a network of that kind.
    pub fn accepts(self, kind: Kind) -> bool {
        match (self, kind) {
            (Self::Open, Kind::Open) | (Self::Password, Kind::Password(_)) => true,
            (Self::Sae { accepts_older }, Kind::Password(method)) => {
                accepts_older || method == Method::Sae
            }
            _ => false,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Secret {
    None,
    Plain(String),
    /// As `CryptProtectData` leaves it.
    Protected(Vec<u8>),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Profile {
    /// How the user calls it: usually like the network.
    pub name: String,
    pub network: Vec<u8>,
    /// The network does not say its name.
    pub is_hidden: bool,
    pub is_automatic: bool,
    pub security: Security,
    pub secret: Secret,
}

const NAMESPACE: &str = "http://www.microsoft.com/networking/WLAN/profile/v1";
const NEW_NAMESPACE: &str = "http://www.microsoft.com/networking/WLAN/profile/v4";

/// The password of WPA2 and WPA3 is between 8 and 63 characters. With 64, it is the key itself.
pub fn check_password(password: &str) -> Result<(), u32> {
    match password.len() {
        8..=63 if password.bytes().all(|byte| (32..127).contains(&byte)) => Ok(()),
        8..=63 => Err(wrong::CHARACTER),
        64 if password.bytes().all(|byte| byte.is_ascii_hexdigit()) => Ok(()),
        64 => Err(wrong::CHARACTER),
        _ => Err(wrong::SIZE),
    }
}

fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match c {
            '&' => escaped += "&amp;",
            '<' => escaped += "&lt;",
            '>' => escaped += "&gt;",
            '"' => escaped += "&quot;",
            c => escaped.push(c),
        }
    }
    escaped
}

fn unescape(text: &str) -> Option<String> {
    let mut pieces = text.split('&');
    let mut plain = String::from(pieces.next()?);
    for piece in pieces {
        let (name, rest) = piece.split_once(';')?;
        plain.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = name.strip_prefix('#')?;
                let number = match number.strip_prefix(['x', 'X']) {
                    Some(number) => u32::from_str_radix(number, 16),
                    None => number.parse(),
                };
                char::from_u32(number.ok()?)?
            }
        });
        plain += rest;
    }
    Some(plain)
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing in a string does not fail.
        _ = write!(text, "{byte:02X}");
        text
    })
}

pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let pairs = text.as_bytes().as_chunks::<2>().0.iter();
    pairs
        .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

/// The texts of a document, each with the names of the elements that it is inside of. `None` if the
/// elements do not close as they should.
fn texts(xml: &str) -> Option<Vec<(String, String)>> {
    let mut all: Vec<(String, String)> = Vec::new();
    let mut path: Vec<&str> = Vec::new();
    // The text of each open element, and whether it has others inside.
    let mut open: Vec<(String, bool)> = Vec::new();
    let mut rest = xml.trim_start_matches('\u{FEFF}');
    let mut has_root = false;
    while let Some(start) = rest.find('<') {
        let (before, tag) = rest.split_at(start);
        match open.last_mut() {
            Some((text, _)) => *text += &unescape(before)?,
            None if before.trim().is_empty() => {}
            None => return None,
        }
        if let Some(comment) = tag.strip_prefix("<!--") {
            rest = comment.split_once("-->")?.1;
            continue;
        }
        let (tag, after) = tag[1..].split_once('>')?;
        rest = after;
        if tag.starts_with('?') {
            continue;
        }
        // Neither definitions nor blocks without escaping: these documents do not have them.
        if tag.starts_with('!') {
            return None;
        }
        let local = |tag: &'_ str| -> usize { tag.find(':').map_or(0, |colon| colon + 1) };
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim_end();
            if path.last() != Some(&&name[local(name)..]) {
                return None;
            }
            let (text, has_others) = open.pop()?;
            if !has_others {
                all.push((path.join("/"), text));
            }
            path.pop();
            continue;
        }
        let is_empty = tag.ends_with('/');
        let name = tag.trim_end_matches('/').split_ascii_whitespace().next()?;
        if path.is_empty() && core::mem::replace(&mut has_root, true) {
            return None;
        }
        if let Some((_, has_others)) = open.last_mut() {
            *has_others = true;
        }
        path.push(&name[local(name)..]);
        if is_empty {
            all.push((path.join("/"), String::new()));
            path.pop();
        } else {
            open.push((String::new(), false));
        }
    }
    (has_root && path.is_empty() && rest.trim().is_empty()).then_some(all)
}

impl Profile {
    /// From its XML. If it is not valid, why.
    pub fn read(xml: &str) -> Result<Self, u32> {
        let all = texts(xml).ok_or(wrong::XML)?;
        // The spaces of a password count.
        let whole = |path: &str| {
            let mut all = all.iter();
            let found = all.find(|(at, _)| at.strip_prefix("WLANProfile/") == Some(path));
            found.map(|(_, text)| text.as_str())
        };
        let value = |path| whole(path).map(str::trim);
        let flag = |path| match value(path) {
            None => Ok(None),
            Some("true" | "1") => Ok(Some(true)),
            Some("false" | "0") => Ok(Some(false)),
            Some(_) => Err(wrong::XML),
        };
        if !all.iter().all(|(path, _)| path.starts_with("WLANProfile/")) {
            return Err(wrong::XML);
        }
        let name = value("name").filter(|name| (1..=255).contains(&name.encode_utf16().count()));
        let name = name.ok_or(wrong::NAME)?;
        // If both are there, the numbers are the ones that count.
        let network = match value("SSIDConfig/SSID/hex") {
            Some(hex) => from_hex(hex),
            None => whole("SSIDConfig/SSID/name").map(|name| name.as_bytes().into()),
        };
        let network = network.filter(|network: &Vec<u8>| (1..=32).contains(&network.len()));
        let network = network.ok_or(wrong::NETWORK_NAME)?;
        if value("connectionType").ok_or(wrong::XML)? != "ESS" {
            return Err(wrong::KIND);
        }
        let is_automatic = match value("connectionMode") {
            None | Some("auto") => true,
            Some("manual") => false,
            Some(_) => return Err(wrong::XML),
        };

        let authentication =
            value("MSM/security/authEncryption/authentication").ok_or(wrong::WITHOUT_SECURITY)?;
        let encryption =
            value("MSM/security/authEncryption/encryption").ok_or(wrong::WITHOUT_SECURITY)?;
        if flag("MSM/security/authEncryption/useOneX")? == Some(true) {
            return Err(wrong::NOT_COMPATIBLE);
        }
        let transition = flag("MSM/security/authEncryption/transitionMode")?;
        let security = match (authentication, encryption) {
            ("open", "none") => Security::Open,
            ("WPA2PSK", "AES") => Security::Password,
            ("WPA3SAE", "AES") => Security::Sae {
                accepts_older: transition == Some(true),
            },
            // They exist, but this does not know how to come in with them.
            ("open" | "shared" | "WPA" | "WPAPSK" | "WPA2" | "WPA2PSK", _)
            | ("WPA3" | "WPA3ENT192" | "WPA3ENT" | "OWE" | "WPA3SAE", _) => {
                return Err(wrong::NOT_COMPATIBLE);
            }
            _ => return Err(wrong::WAY),
        };
        let secret = match (security, whole("MSM/security/sharedKey/keyMaterial")) {
            (Security::Open, _) => Secret::None,
            (_, None) => return Err(wrong::SIZE),
            (_, Some(key)) => {
                let kind = value("MSM/security/sharedKey/keyType");
                if !matches!(kind, Some("passPhrase" | "networkKey")) {
                    return Err(wrong::KIND_OF_KEY);
                }
                if flag("MSM/security/sharedKey/protected")?.ok_or(wrong::XML)? {
                    Secret::Protected(from_hex(key.trim()).ok_or(wrong::CHARACTER)?)
                } else {
                    check_password(key)?;
                    // Only WPA2 has keys that are not a password.
                    if key.len() == 64 && security != Security::Password {
                        return Err(wrong::SIZE);
                    }
                    Secret::Plain(key.into())
                }
            }
        };
        Ok(Self {
            name: name.into(),
            network,
            is_hidden: flag("SSIDConfig/nonBroadcast")?.unwrap_or_default(),
            is_automatic,
            security,
            secret,
        })
    }

    pub fn write(&self) -> String {
        let mut xml = String::from("<?xml version=\"1.0\"?>\r\n");
        let mut line = |depth: usize, text: &str| {
            (0..depth).for_each(|_| xml.push('\t'));
            xml += text;
            xml += "\r\n";
        };
        let element = |name: &str, value: &str| ["<", name, ">", value, "</", name, ">"].concat();
        line(0, &alloc::format!("<WLANProfile xmlns=\"{NAMESPACE}\">"));
        line(1, &element("name", &escape(&self.name)));
        line(1, "<SSIDConfig>");
        line(2, "<SSID>");
        line(3, &element("hex", &to_hex(&self.network)));
        if let Ok(name) = core::str::from_utf8(&self.network)
            && !name.chars().any(char::is_control)
        {
            line(3, &element("name", &escape(name)));
        }
        line(2, "</SSID>");
        if self.is_hidden {
            line(2, &element("nonBroadcast", "true"));
        }
        line(1, "</SSIDConfig>");
        line(1, &element("connectionType", "ESS"));
        let mode = if self.is_automatic { "auto" } else { "manual" };
        line(1, &element("connectionMode", mode));
        line(1, "<MSM>");
        line(2, "<security>");
        line(3, "<authEncryption>");
        let (authentication, encryption) = match self.security {
            Security::Open => ("open", "none"),
            Security::Password => ("WPA2PSK", "AES"),
            Security::Sae { .. } => ("WPA3SAE", "AES"),
        };
        line(4, &element("authentication", authentication));
        line(4, &element("encryption", encryption));
        line(4, &element("useOneX", "false"));
        if let Security::Sae { accepts_older } = self.security {
            let value = accepts_older.to_string();
            line(
                4,
                &alloc::format!(
                    "<transitionMode xmlns=\"{NEW_NAMESPACE}\">{value}</transitionMode>"
                ),
            );
        }
        line(3, "</authEncryption>");
        let key = match &self.secret {
            Secret::None => None,
            Secret::Plain(key) => {
                let is_key = key.len() == 64;
                let kind = if is_key { "networkKey" } else { "passPhrase" };
                Some((kind, "false", escape(key)))
            }
            Secret::Protected(key) => Some(("passPhrase", "true", to_hex(key))),
        };
        if let Some((kind, is_protected, key)) = key {
            line(3, "<sharedKey>");
            line(4, &element("keyType", kind));
            line(4, &element("protected", is_protected));
            line(4, &element("keyMaterial", &key));
            line(3, "</sharedKey>");
        }
        line(2, "</security>");
        line(1, "</MSM>");
        line(0, "</WLANProfile>");
        xml
    }
}
