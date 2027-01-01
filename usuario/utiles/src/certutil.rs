//! `certutil`: computing hashes, converting to and from Base64 or hexadecimal and, in
//! `certificates`, showing, checking and keeping certificates.

use crate::certificates::{self, Options};
use ordenes::line::{explain, function, wide};
use ordenes::{Failure, Result, failure, say};
use std::ffi::{CStr, c_void};
use std::fmt::Write;
use std::fs::{self, File};
use std::io::Read;
use std::ptr;

const ALGORITHMS: [(&str, usize); 5] = [
    ("MD5", 16),
    ("SHA1", 20),
    ("SHA256", 32),
    ("SHA384", 48),
    ("SHA512", 64),
];
const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

type Handle = *mut c_void;

/// What fails, as `certutil` says it.
pub fn wrong(order: &str, code: u32, text: &str) -> Failure {
    if let Some((name, usual)) = certificates::explained(code) {
        let text = if text.is_empty() { usual } else { text };
        return failure(
            1,
            format!("CertUtil: -{order} command FAILED: {code:#x} ({name})\r\nCertUtil: {text}"),
        );
    }
    let name = match code {
        0x8007_0002 => " (WIN32: 2 ERROR_FILE_NOT_FOUND)",
        0x8007_0050 => " (WIN32: 80 ERROR_FILE_EXISTS)",
        0x8007_0057 => " (WIN32: 87 ERROR_INVALID_PARAMETER)",
        _ => "",
    };
    failure(
        1,
        format!("CertUtil: -{order} command FAILED: {code:#x}{name}\r\nCertUtil: {text}"),
    )
}

pub fn not_read(order: &str, error: std::io::Error) -> Failure {
    let code = 0x8007_0000 | error.raw_os_error().unwrap_or(1) as u32 & 0xFFFF;
    wrong(order, code, &explain(&error))
}

/// The hash of a file, which is read in pieces. `None` if Windows' functions fail.
fn hash(file: &mut File, algorithm: &str, size: usize) -> std::io::Result<Option<Vec<u8>>> {
    type Open = unsafe extern "system" fn(*mut Handle, *const u16, *const u16, u32) -> i32;
    type Create =
        unsafe extern "system" fn(Handle, *mut Handle, *mut u8, u32, *const u8, u32, u32) -> i32;
    type Add = unsafe extern "system" fn(Handle, *const u8, u32, u32) -> i32;
    type Finish = unsafe extern "system" fn(Handle, *mut u8, u32, u32) -> i32;
    let find = |name: &CStr| function(c"bcrypt.dll", name);
    let (Some(open), Some(create), Some(add), Some(finish)) = (
        find(c"BCryptOpenAlgorithmProvider"),
        find(c"BCryptCreateHash"),
        find(c"BCryptHashData"),
        find(c"BCryptFinishHash"),
    ) else {
        return Ok(None);
    };
    // SAFETY: they are the signatures of those functions, and the pointers are valid during the
    // calls. The handles are closed when the program ends, which is right after.
    unsafe {
        let open = std::mem::transmute::<*const c_void, Open>(open);
        let create = std::mem::transmute::<*const c_void, Create>(create);
        let add = std::mem::transmute::<*const c_void, Add>(add);
        let finish = std::mem::transmute::<*const c_void, Finish>(finish);
        let (mut provider, mut state) = (ptr::null_mut(), ptr::null_mut());
        if open(&mut provider, wide(algorithm).as_ptr(), ptr::null(), 0) < 0
            || create(provider, &mut state, ptr::null_mut(), 0, ptr::null(), 0, 0) < 0
        {
            return Ok(None);
        }
        let mut piece = vec![0; 1 << 18];
        loop {
            let length = file.read(&mut piece)?;
            if length == 0 {
                break;
            }
            if add(state, piece.as_ptr(), length as u32, 0) < 0 {
                return Ok(None);
            }
        }
        let mut result = vec![0; size];
        let done = finish(state, result.as_mut_ptr(), size as u32, 0);
        Ok((done >= 0).then_some(result))
    }
}

pub fn to_hex(data: &[u8]) -> String {
    data.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub fn sha256(file: &mut File) -> std::io::Result<Option<Vec<u8>>> {
    hash(file, "SHA256", 32)
}

/// With the position before and the letters after.
pub fn hex_line(position: usize, data: &[u8]) -> String {
    let mut text = String::new();
    for (index, byte) in data.iter().enumerate() {
        let space = ["", " ", "  "][(index > 0) as usize + (index == 8) as usize];
        let _ = write!(text, "{space}{byte:02x}");
    }
    let letters: String = data
        .iter()
        .map(|&byte| match byte {
            b' '..=b'~' => byte as char,
            _ => '.',
        })
        .collect();
    format!("{position:04x}\t{text:<48}   {letters}\r\n")
}

fn to_base64(data: &[u8]) -> String {
    let mut text = String::new();
    for piece in data.chunks(3) {
        let bits =
            piece.iter().fold(0, |bits, &byte| bits << 8 | byte as u32) << (8 * (3 - piece.len()));
        for index in 0..4 {
            match index <= piece.len() {
                true => text.push(LETTERS[(bits >> (18 - 6 * index)) as usize & 63] as char),
                false => text.push('='),
            }
        }
    }
    text
}

/// With or without the lines of a certificate at the start and at the end.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let (mut bits, mut count) = (0_u32, 0);
    let lines = text.lines().filter(|line| !line.starts_with("-----"));
    let letters = lines
        .flat_map(str::bytes)
        .filter(|byte| !byte.is_ascii_whitespace());
    for letter in letters {
        if letter == b'=' {
            continue;
        }
        let value = LETTERS.iter().position(|&other| other == letter)?;
        bits = bits << 6 | value as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            data.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(data)
}

/// Only the numbers or, if the position goes first, each line without it nor the letters.
fn from_hex(text: &str) -> Option<Vec<u8>> {
    let numbers = text.lines().map(|line| match line.split_once('\t') {
        Some((_, rest)) => rest.get(..48).unwrap_or(rest),
        None => line,
    });
    let text = numbers.collect::<Vec<_>>().join(" ");
    let digits: Vec<u8> = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| Some(c.to_digit(16)? as u8))
        .collect::<Option<_>>()?;
    let (pairs, rest) = digits.as_chunks::<2>();
    rest.is_empty()
        .then(|| pairs.iter().map(|[high, low]| high << 4 | low).collect())
}

fn text_of(data: &[u8]) -> String {
    String::from_utf8_lossy(data)
        .trim_start_matches('\u{feff}')
        .to_owned()
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let mut options = Vec::new();
    let mut password = None;
    let mut rest = arguments;
    while let Some((one, after)) = rest.split_first()
        && let Some(name) = one.strip_prefix(['-', '/'])
    {
        rest = after;
        match name.to_lowercase() {
            name if name == "p" => match rest.split_first() {
                Some((value, after)) => {
                    password = Some(value.clone());
                    rest = after;
                }
                None => return Err(wrong("p", 0x8007_0057, "The password is missing.")),
            },
            name => options.push(name),
        }
    }
    let paths = rest;
    let has = |name: &str| options.iter().any(|one| one == name);
    let force = has("f");
    let order = options
        .iter()
        .find(|one| !["f", "user", "v"].contains(&one.as_str()));
    // Alone, a file is shown.
    let default = if paths.is_empty() { "" } else { "dump" };
    let order = order.map_or(default, String::as_str);
    let choices = Options {
        force,
        user: has("user"),
        verbose: has("v"),
        password,
    };
    if let Some(result) = certificates::run(order, paths, &choices) {
        result?;
        say!("CertUtil: -{order} command completed successfully.");
        return Ok(0);
    }
    let expected = |least: usize, most: usize| {
        let fine = (least..=most).contains(&paths.len());
        let text = format!("Expected {least} args, received {}", paths.len());
        if fine {
            Ok(())
        } else {
            Err(wrong(order, 0x8007_0057, &text))
        }
    };
    match order {
        "hashfile" => {
            expected(1, 2)?;
            let name = paths.get(1).map_or("SHA1", String::as_str);
            let algorithm = ALGORITHMS
                .iter()
                .find(|(one, _)| one.eq_ignore_ascii_case(name));
            let &(name, size) =
                algorithm.ok_or_else(|| wrong(order, 0xd000_0225, "The object was not found."))?;
            let path = &paths[0];
            let mut file = File::open(path).map_err(|error| not_read(order, error))?;
            let found = hash(&mut file, name, size).map_err(|error| not_read(order, error))?;
            let found = found.ok_or_else(|| wrong(order, 0x8000_4005, "Unspecified error"))?;
            say!("{name} hash of {path}:");
            say!("{}", to_hex(&found));
        }
        "encode" | "encodehex" | "decode" | "decodehex" => {
            expected(2, 2)?;
            let data = fs::read(&paths[0]).map_err(|error| not_read(order, error))?;
            let result = match order {
                "encode" => {
                    let text = to_base64(&data);
                    let mut result = "-----BEGIN CERTIFICATE-----\r\n".to_owned();
                    // It is all ASCII.
                    for line in text.as_bytes().chunks(64) {
                        result += &String::from_utf8_lossy(line);
                        result += "\r\n";
                    }
                    result += "-----END CERTIFICATE-----\r\n";
                    Some(result.into_bytes())
                }
                "encodehex" => {
                    let lines = data.chunks(16).enumerate();
                    let lines = lines.map(|(index, line)| hex_line(index * 16, line));
                    Some(lines.collect::<String>().into_bytes())
                }
                "decode" => from_base64(&text_of(&data)),
                _ => from_hex(&text_of(&data)),
            };
            let result = result.ok_or_else(|| {
                wrong(
                    order,
                    0x8007_000d,
                    "The data is invalid. (WIN32: 13 ERROR_INVALID_DATA)",
                )
            })?;
            if fs::exists(&paths[1]).unwrap_or(false) && !force {
                return Err(wrong(order, 0x8007_0050, "The file exists."));
            }
            fs::write(&paths[1], &result).map_err(|error| not_read(order, error))?;
            say!("Input Length = {}", data.len());
            say!("Output Length = {}", result.len());
        }
        "" => {
            return Err(failure(
                1,
                "CertUtil: use CERTUTIL /? to see what windrost supports.",
            ));
        }
        _ => {
            return Err(wrong(
                order,
                0x8007_0032,
                "windrost does not support this verb.",
            ));
        }
    }
    say!("CertUtil: -{order} command completed successfully.");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for (data, text) in [
            ("", ""),
            ("a", "YQ=="),
            ("ab", "YWI="),
            ("abc", "YWJj"),
            ("abcd", "YWJjZA=="),
        ] {
            assert_eq!(to_base64(data.as_bytes()), text);
            assert_eq!(from_base64(text).as_deref(), Some(data.as_bytes()));
        }
        assert_eq!(from_base64("!"), None);
        assert_eq!(from_hex("61 6\r\n2"), Some(b"ab".to_vec()));
        assert_eq!(from_hex("616"), None);
        let line = hex_line(16, b"one two\r\n3");
        assert_eq!(
            line,
            format!(
                "0010\t{:<48}   one two..3\r\n",
                "6f 6e 65 20 74 77 6f 0d  0a 33"
            )
        );
        assert_eq!(from_hex(&line).as_deref(), Some(&b"one two\r\n3"[..]));
    }
}
