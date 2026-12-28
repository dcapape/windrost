//! What type a file is (`image/png`): by its extension, by what the registry says or by how it
//! starts.

use crate::E_INVALIDARG;
use crate::text::*;
use alloc::vec::Vec;
use core::ptr::null_mut;

const KNOWN: [(&str, &str); 50] = [
    (".txt", "text/plain"),
    (".log", "text/plain"),
    (".ini", "text/plain"),
    (".htm", "text/html"),
    (".html", "text/html"),
    (".css", "text/css"),
    (".csv", "text/csv"),
    (".xml", "text/xml"),
    (".js", "application/javascript"),
    (".mjs", "application/javascript"),
    (".json", "application/json"),
    (".pdf", "application/pdf"),
    (".zip", "application/x-zip-compressed"),
    (".7z", "application/x-compressed"),
    (".rar", "application/x-compressed"),
    (".gz", "application/x-gzip"),
    (".tgz", "application/x-compressed"),
    (".tar", "application/x-tar"),
    (".exe", "application/x-msdownload"),
    (".dll", "application/x-msdownload"),
    (".rtf", "application/msword"),
    (".doc", "application/msword"),
    (
        ".docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (".xls", "application/vnd.ms-excel"),
    (
        ".xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    (".ppt", "application/vnd.ms-powerpoint"),
    (
        ".pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    (".wasm", "application/wasm"),
    (".bmp", "image/bmp"),
    (".dib", "image/bmp"),
    (".png", "image/png"),
    (".gif", "image/gif"),
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".tif", "image/tiff"),
    (".tiff", "image/tiff"),
    (".ico", "image/x-icon"),
    (".svg", "image/svg+xml"),
    (".webp", "image/webp"),
    (".wav", "audio/wav"),
    (".mp3", "audio/mpeg"),
    (".ogg", "audio/ogg"),
    (".flac", "audio/flac"),
    (".mid", "audio/mid"),
    (".avi", "video/avi"),
    (".mp4", "video/mp4"),
    (".mpeg", "video/mpeg"),
    (".mov", "video/quicktime"),
    (".webm", "video/webm"),
    (".wmv", "video/x-ms-wmv"),
];

/// What the registry says and, if it says nothing, the usual.
pub fn of_extension(extension: &[u16]) -> Option<Vec<u16>> {
    if extension.is_empty() {
        return None;
    }
    crate::associations::class_value(extension, "Content Type").or_else(|| {
        let mut known = KNOWN.iter();
        let found = known.find(|(own, _)| same(extension, &wide(own)))?;
        Some(wide(found.1))
    })
}

const TEXT: &str = "text/plain";
const ANY: &str = "application/octet-stream";

/// How the most common ones start.
fn by_content(data: &[u8]) -> Option<&'static str> {
    const STARTS: [(&[u8], &str); 20] = [
        (b"\x89PNG\r\n\x1a\n", "image/x-png"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
        (b"\xFF\xD8\xFF", "image/pjpeg"),
        (b"II*\0", "image/tiff"),
        (b"MM\0*", "image/tiff"),
        (b"\0\0\x01\0", "image/x-icon"),
        (b"%PDF-", "application/pdf"),
        (b"%!", "application/postscript"),
        (b"{\\rtf", "text/richtext"),
        (b"PK\x03\x04", "application/x-zip-compressed"),
        (b"\x1F\x8B", "application/x-gzip-compressed"),
        (b"\x1F\x9D", "application/x-compressed"),
        (b"MThd", "audio/mid"),
        (b"\0\0\x01\xBA", "video/mpeg"),
        (b"\0\0\x01\xB3", "video/mpeg"),
        (b".snd", "audio/basic"),
        (b"MZ", "application/x-msdownload"),
        (b"\x7FELF", ANY),
        (b"BM", "image/bmp"),
    ];
    let riff = |kind: &[u8]| data.starts_with(b"RIFF") && data.get(8..12) == Some(kind);
    match () {
        () if riff(b"WAVE") => return Some("audio/wav"),
        () if riff(b"AVI ") => return Some("video/avi"),
        () if riff(b"WEBP") => return Some("image/webp"),
        () => {}
    }
    if let Some(found) = STARTS.iter().find(|(start, _)| data.starts_with(start)) {
        return Some(found.1);
    }
    let start = &data[..data.len().min(256)];
    let lower = start.to_ascii_lowercase();
    let has = |text: &[u8]| lower.windows(text.len()).any(|part| part == text);
    let tags: [&[u8]; 8] = [
        b"<html",
        b"<!doctype html",
        b"<head",
        b"<body",
        b"<title",
        b"<script",
        b"<table",
        b"<a href",
    ];
    if tags.into_iter().any(has) {
        return Some("text/html");
    }
    lower.starts_with(b"<?xml").then_some("text/xml")
}

/// Whether it looks like text: no control characters, except the line ones.
fn is_text(data: &[u8]) -> bool {
    let is_control = |&byte: &u8| byte < 32 && !matches!(byte, 8..=13 | 27);
    data.starts_with(b"\xFF\xFE") || !data[..data.len().min(256)].iter().any(is_control)
}

/// Looks at the contents, and if it does not recognize them, relies on what it is told and on the
/// extension.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindMimeFromData(
    _context: u64,
    url: *const u16,
    data: *const u8,
    size: u32,
    proposed: *const u16,
    flags: u32,
    target: *mut *mut u16,
    _reserved: u32,
) -> i32 {
    const NEW_IMAGES: u32 = 0x20;
    const IS_PLAIN: u32 = 4;
    if target.is_null() || url.is_null() && data.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = null_mut();
        let content = match data.is_null() {
            true => None,
            false => Some(core::slice::from_raw_parts(data, size as usize)),
        };
        let proposed = units(proposed);
        let by_name = || {
            let path = units(url);
            let end = path
                .iter()
                .position(|&c| c == b'?' as u16 || c == b'#' as u16);
            let path = terminated(&path[..end.unwrap_or(path.len())]);
            of_extension(units(crate::paths::PathFindExtensionW(path.as_ptr())))
        };
        let is_vague =
            |kind: &[u16]| kind.is_empty() || same(kind, &wide(TEXT)) || same(kind, &wide(ANY));
        let seen = content
            .and_then(by_content)
            .map(|kind| match (kind, flags & NEW_IMAGES) {
                ("image/x-png", 1..) => "image/png",
                ("image/pjpeg", 1..) => "image/jpeg",
                (kind, _) => kind,
            });
        let keeps_text = flags & IS_PLAIN != 0 && same(proposed, &wide(TEXT));
        let found = match seen {
            Some(kind) if !keeps_text => wide(kind),
            _ if !is_vague(proposed) => proposed.to_vec(),
            _ => match (by_name(), content) {
                (Some(kind), _) if !keeps_text => kind,
                (_, Some(data)) if is_text(data) => wide(TEXT),
                (_, Some(_)) => wide(ANY),
                _ if !proposed.is_empty() => proposed.to_vec(),
                _ => return 0x8007_0216_u32 as i32,
            },
        };
        crate::SHStrDupW(terminated(&found).as_ptr(), target)
    }
}
