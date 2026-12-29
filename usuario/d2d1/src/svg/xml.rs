//! The XML of a drawing: only what SVG needs, which is little.

use super::spec;
use super::tree::Tree;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const SVG: &str = "http://www.w3.org/2000/svg";
const LINKS: &str = "http://www.w3.org/1999/xlink";

/// More elements inside others than any drawing has.
const DEEPEST: usize = 256;
/// What the entities of a document can come to be.
const LONGEST: usize = 1 << 20;

/// The text of a file, whatever its letters are.
pub fn decoded(bytes: &[u8]) -> String {
    let wide = |make: fn([u8; 2]) -> u16| {
        let (units, _) = bytes[2..].as_chunks();
        let units: Vec<u16> = units.iter().map(|&pair| make(pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => return wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => return wide(u16::from_be_bytes),
        _ => {}
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(100)]).to_ascii_lowercase();
    let is_old = start.starts_with("<?xml")
        && ["iso-8859-1", "windows-1252"]
            .iter()
            .any(|name| start.contains(name));
    match is_old {
        true => bytes.iter().map(|&byte| byte as char).collect(),
        false => String::from_utf8_lossy(bytes).into(),
    }
}

/// The entities that the document itself declares.
type Entities<'a> = Vec<(&'a str, &'a str)>;

/// A text with its entities resolved.
fn resolved(text: &str, entities: &Entities, depth: u32, target: &mut String) -> Option<()> {
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        *target += before;
        let (name, after) = after.split_once(';')?;
        rest = after;
        let code = match name.strip_prefix('#') {
            Some(number) => Some(match number.strip_prefix(['x', 'X']) {
                Some(number) => u32::from_str_radix(number, 16).ok()?,
                None => number.parse().ok()?,
            }),
            None => match name {
                "lt" => Some('<' as u32),
                "gt" => Some('>' as u32),
                "amp" => Some('&' as u32),
                "quot" => Some('"' as u32),
                "apos" => Some('\'' as u32),
                _ => None,
            },
        };
        if let Some(code) = code {
            target.push(char::from_u32(code)?);
            continue;
        }
        let (_, value) = entities.iter().find(|(own, _)| *own == name)?;
        if depth == 0 || target.len() > LONGEST {
            return None;
        }
        resolved(value, entities, depth - 1, target)?;
    }
    *target += rest;
    (target.len() <= LONGEST).then_some(())
}

fn whole(text: &str, entities: &Entities) -> Option<String> {
    let mut target = String::new();
    resolved(text, entities, 8, &mut target)?;
    Some(target)
}

/// What a `<!DOCTYPE …>` takes up, noting its entities.
fn document_type<'a>(text: &'a str, entities: &mut Entities<'a>) -> Option<&'a str> {
    let end = text.find('>')?;
    let Some(start) = text[..end].find('[') else {
        return Some(&text[end + 1..]);
    };
    let (inside, rest) = text[start + 1..].split_once(']')?;
    for piece in inside.split("<!ENTITY").skip(1) {
        let piece = piece.trim_start();
        let (name, value) = piece.split_once(|c: char| c.is_ascii_whitespace())?;
        let value = value.trim_start();
        let quote = value.chars().next()?;
        // Those in other files are not read.
        if matches!(quote, '"' | '\'') {
            entities.push((name, value[1..].split_once(quote)?.0));
        }
    }
    Some(rest.split_once('>')?.1)
}

/// The attributes of a tag, still with their entities.
fn attributes(mut text: &str) -> Option<Vec<(&str, &str)>> {
    let mut all = Vec::new();
    loop {
        text = text.trim_start();
        if text.is_empty() {
            return Some(all);
        }
        let (name, rest) = text.split_once('=')?;
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, rest) = rest[1..].split_once(quote)?;
        all.push((name.trim_end(), value));
        text = rest;
    }
}

/// Where a tag ends: an attribute can have a «>» inside.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    text.bytes().position(|byte| {
        match quote {
            Some(own) if own == byte => quote = None,
            None if matches!(byte, b'"' | b'\'') => quote = Some(byte),
            _ => {}
        }
        byte == b'>' && quote.is_none()
    })
}

/// An element that has not been closed yet.
struct Open {
    /// As it is written, to compare it with its end.
    name: String,
    /// `None` if it is not SVG and is left out, with everything it has inside.
    node: Option<usize>,
    /// How many namespaces there were before.
    spaces: usize,
}

/// Adds the elements of a document to the tree, on their own, and gives the outermost one.
/// `None` if it is badly written.
pub fn read(text: &str, tree: &mut Tree) -> Option<usize> {
    let mut entities = Entities::new();
    let mut spaces: Vec<(String, String)> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut root = None;
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        if let Some(node) = open.last().and_then(|parent| parent.node) {
            add_text(tree, node, &whole(before, &entities)?);
        } else if open.is_empty() && !before.trim().is_empty() {
            return None;
        }
        if let Some(after) = after.strip_prefix("!--") {
            rest = after.split_once("-->")?.1;
        } else if let Some(after) = after.strip_prefix('?') {
            rest = after.split_once("?>")?.1;
        } else if let Some(after) = after.strip_prefix("![CDATA[") {
            let (inside, after) = after.split_once("]]>")?;
            if let Some(node) = open.last()?.node {
                add_text(tree, node, inside);
            }
            rest = after;
        } else if let Some(after) = after.strip_prefix("!DOCTYPE") {
            rest = document_type(after, &mut entities)?;
        } else if let Some(after) = after.strip_prefix('/') {
            let (name, after) = after.split_once('>')?;
            let last = open.pop().filter(|last| last.name == name.trim_end())?;
            spaces.truncate(last.spaces);
            rest = after;
        } else {
            let end = tag_end(after)?;
            let inside = &after[..end];
            rest = &after[end + 1..];
            let (inside, is_closed) = match inside.strip_suffix('/') {
                Some(inside) => (inside, true),
                None => (inside, false),
            };
            let place = inside.find(|c: char| c.is_ascii_whitespace());
            let (name, own) = inside.split_at(place.unwrap_or(inside.len()));
            if name.is_empty() || open.len() >= DEEPEST || (open.is_empty() && root.is_some()) {
                return None;
            }
            let own = attributes(own)?;
            let before = spaces.len();
            for (name, value) in &own {
                let prefix = match name.strip_prefix("xmlns") {
                    Some("") => "",
                    Some(prefix) => prefix.strip_prefix(':').unwrap_or(""),
                    None => continue,
                };
                spaces.push((prefix.into(), whole(value, &entities)?));
            }
            let space = |name: &str| {
                let mut found = spaces.iter().rev();
                found
                    .find(|(prefix, _)| prefix == name)
                    .map(|(_, space)| space.as_str())
            };
            let (prefix, tag) = name.split_once(':').unwrap_or(("", name));
            // Without saying which language it is, it is also accepted.
            let is_svg = match space(prefix) {
                Some(space) => space == SVG,
                None => prefix.is_empty(),
            };
            let parent = open.last().map(|parent| parent.node);
            // Those that are not known, or are where they cannot be, are left out.
            let fits = match parent {
                Some(Some(parent)) => spec::accepts(&tree.nodes[parent].tag, tag),
                Some(None) => false,
                None => spec::is_known(tag),
            };
            let node = (is_svg && fits).then(|| tree.add(tag));
            if let Some(node) = node {
                let mut style = None;
                for (name, value) in own {
                    let value = whole(value, &entities)?;
                    match name.split_once(':') {
                        None if name == "style" => style = Some(value),
                        None => set(tree, node, name, &value),
                        Some((prefix, "href")) if space(prefix) == Some(LINKS) => {
                            set(tree, node, "xlink:href", &value);
                        }
                        _ => {}
                    }
                }
                // What the style says has the last word.
                for part in style.iter().flat_map(|style| style.split(';')) {
                    if let Some((name, value)) = part.split_once(':') {
                        let value = value.trim();
                        let value = value.strip_suffix("!important").unwrap_or(value);
                        set(tree, node, name.trim(), value);
                    }
                }
                match parent.flatten() {
                    Some(parent) => tree.insert(parent, node, None),
                    None => root = Some(node),
                }
            }
            match is_closed {
                true => spaces.truncate(before),
                false => open.push(Open {
                    name: name.into(),
                    node,
                    spaces: before,
                }),
            }
        }
    }
    (open.is_empty() && rest.trim().is_empty()).then_some(root)?
}

/// Badly written values are as if they were not there.
fn set(tree: &mut Tree, node: usize, name: &str, value: &str) {
    let kind = spec::kind(&tree.nodes[node].tag, name);
    if let Some(value) = kind.and_then(|kind| kind.tidy(value, false)) {
        tree.set(node, name, value);
    }
}

/// Only the texts of the titles and descriptions are kept.
fn add_text(tree: &mut Tree, node: usize, text: &str) {
    if text.trim().is_empty() || !matches!(tree.nodes[node].tag.as_str(), "title" | "desc") {
        return;
    }
    let child = tree.add("");
    tree.nodes[child].text = text.into();
    tree.insert(node, child, None);
}

fn escaped(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

/// An element with everything it has inside, as a document.
pub fn write(tree: &Tree, node: usize) -> String {
    let mut text = String::new();
    write_one(tree, node, 0, &mut text);
    text
}

/// One per line, with its attributes in order.
fn write_one(tree: &Tree, node: usize, depth: usize, target: &mut String) {
    let own = &tree.nodes[node];
    if own.tag.is_empty() {
        *target += &escaped(&own.text);
        return;
    }
    let margin = "  ".repeat(depth);
    let mut said: Vec<(&str, String)> = Vec::new();
    // With those of the namespace at the end, they are in order.
    for (name, value) in &own.attributes {
        let kind = spec::kind(&own.tag, name);
        let shown = kind.and_then(|kind| kind.tidy(value, true));
        said.push((name, shown.unwrap_or_else(|| value.clone())));
    }
    if depth == 0 {
        said.push(("xmlns", SVG.into()));
        said.push(("xmlns:xlink", LINKS.into()));
    }
    *target += &format!("{margin}<{}", own.tag);
    for (name, value) in said {
        *target += &format!(" {name}=\"{}\"", escaped(&value));
    }
    target.push('>');
    let has_texts = matches!(own.tag.as_str(), "title" | "desc");
    if !has_texts {
        *target += "\r\n";
    }
    for &child in &own.children {
        write_one(tree, child, depth + 1, target);
    }
    if !has_texts {
        *target += &margin;
    }
    *target += &format!("</{}>", own.tag);
    if depth != 0 {
        *target += "\r\n";
    }
}
