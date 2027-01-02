//! `icuuc`, the converters that Qt uses, and the rarest functions of the C library.

use crate::check;
use std::ffi::{CStr, c_void};
use std::ptr;

#[link(name = "icuuc", kind = "raw-dylib")]
unsafe extern "C" {
    fn ucnv_open(name: *const u8, error: *mut i32) -> *mut c_void;
    fn ucnv_close(converter: *mut c_void);
    fn ucnv_getName(converter: *const c_void, error: *mut i32) -> *const i8;
    fn ucnv_toUCountPending(converter: *const c_void, error: *mut i32) -> i32;
    fn ucnv_toUnicode(
        converter: *mut c_void,
        target: *mut *mut u16,
        target_limit: *const u16,
        source: *mut *const u8,
        source_limit: *const u8,
        offsets: *mut i32,
        flush: i8,
        error: *mut i32,
    );
    fn ucnv_fromUnicode(
        converter: *mut c_void,
        target: *mut *mut u8,
        target_limit: *const u8,
        source: *mut *const u16,
        source_limit: *const u16,
        offsets: *mut i32,
        flush: i8,
        error: *mut i32,
    );
}

#[link(name = "ucrtbase", kind = "raw-dylib")]
unsafe extern "C" {
    fn _fcvt(value: f64, count: i32, point: *mut i32, sign: *mut i32) -> *const i8;
    fn _ctime64_s(target: *mut u8, size: usize, time: *const i64) -> i32;
    fn _yn(order: i32, x: f64) -> f64;
}

/// Reads a text in pieces of so many bytes, with room for so many units each time.
unsafe fn read(name: &[u8], text: &[u8], piece: usize, room: usize) -> Option<String> {
    unsafe {
        let mut error = 0;
        let converter = ucnv_open(name.as_ptr(), &mut error);
        if converter.is_null() {
            return None;
        }
        const OVERFLOW: i32 = 15;
        let mut whole = Vec::new();
        for part in text.chunks(piece) {
            let mut source = part.as_ptr();
            let end = source.add(part.len());
            loop {
                let mut units = vec![0; room];
                let mut target = units.as_mut_ptr();
                let limit = target.add(room);
                error = 0;
                let offsets = ptr::null_mut();
                ucnv_toUnicode(
                    converter,
                    &mut target,
                    limit,
                    &mut source,
                    end,
                    offsets,
                    0,
                    &mut error,
                );
                let count = target.offset_from(units.as_ptr()) as usize;
                whole.extend_from_slice(&units[..count]);
                if error != OVERFLOW {
                    break;
                }
            }
        }
        error = 0;
        let waiting = ucnv_toUCountPending(converter, &mut error);
        ucnv_close(converter);
        Some(format!("{}{waiting}", String::from_utf16_lossy(&whole)))
    }
}

/// Writes a text, with what the converter puts for what it does not have.
unsafe fn write(name: &[u8], text: &str) -> Vec<u8> {
    unsafe {
        let mut error = 0;
        let converter = ucnv_open(name.as_ptr(), &mut error);
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut source = units.as_ptr();
        let end = source.add(units.len());
        let mut bytes = vec![0; 64];
        let mut target = bytes.as_mut_ptr();
        let limit = target.add(64);
        let offsets = ptr::null_mut();
        ucnv_fromUnicode(
            converter,
            &mut target,
            limit,
            &mut source,
            end,
            offsets,
            1,
            &mut error,
        );
        bytes.truncate(target.offset_from(bytes.as_ptr()) as usize);
        ucnv_close(converter);
        bytes
    }
}

pub fn run() {
    // SAFETY: the texts end in a null and the pointers are valid during each call.
    unsafe {
        let mut error = 0;
        let converter = ucnv_open(c"latin1".as_ptr().cast(), &mut error);
        let name = CStr::from_ptr(ucnv_getName(converter, &mut error).cast());
        check(
            "otro nombre de una codificación",
            name.to_bytes(),
            b"ISO-8859-1",
        );
        ucnv_close(converter);
        let none = ucnv_open(c"no-such-thing".as_ptr().cast(), &mut error);
        check(
            "codificación que no existe",
            (none.is_null(), error),
            (true, 4),
        );

        let text = "año €";
        for (piece, room) in [(1, 1), (2, 3), (64, 64)] {
            let found = read(b"UTF-8\0", text.as_bytes(), piece, room);
            check("UTF-8 a trozos", found.as_deref(), Some("año €0"));
        }
        let found = read(b"windows-1252\0", b"a\xF1o \x80", 64, 64);
        check("windows-1252", found.as_deref(), Some("año €0"));
        let found = read(b"sjis\0", b"\x93\xFA\x96\x7B\x8C", 1, 64);
        check(
            "Shift_JIS, con medio carácter al final",
            found.as_deref(),
            Some("日本1"),
        );
        let found = read(b"UTF-8\0", b"a\xFFb", 64, 64);
        check("lo que no es UTF-8", found.as_deref(), Some("a\u{FFFD}b0"));
        let found = write(b"ISO_8859-1\0", "año €");
        check("lo que no está en latin1", found, b"a\xF1o \x1A".to_vec());

        let (mut point, mut sign) = (0, 0);
        let digits = CStr::from_ptr(_fcvt(-31.4159, 2, &mut point, &mut sign).cast());
        check(
            "_fcvt",
            (digits.to_bytes(), point, sign),
            (&b"3142"[..], 2, 1),
        );
        let digits = CStr::from_ptr(_fcvt(0.00123, 5, &mut point, &mut sign).cast());
        check(
            "_fcvt menor que uno",
            (digits.to_bytes(), point, sign),
            (&b"123"[..], -2, 0),
        );
        let mut date = [0; 26];
        let status = _ctime64_s(date.as_mut_ptr(), 8, &0);
        check("_ctime64_s sin sitio", (status, date[0]), (34, 0));
        let bessel = _yn(2, 1.0);
        check("_yn", (bessel + 1.650_682_606_816_254).abs() < 1e-12, true);
    }
}
