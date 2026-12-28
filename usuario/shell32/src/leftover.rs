//! What was left of `shlwapi`: characters, texts, paths, addresses, objects and the memory that two
//! programs share.

use crate::narrow::{given, in_place, place, pointer, sized, write};
use crate::object::{method, release};
use crate::paths::*;
use crate::routes::*;
use crate::text::*;
use crate::words::*;
use crate::{E_FAIL, E_INVALIDARG, S_FALSE, S_OK, lazy::lazy};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

type Bool = i32;

const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

answers! {
    // Neither low memory, nor the enhanced security configuration of Internet Explorer, nor access
    // to slow network folders, nor junctions with objects inside.
    0 => i32 { SHIsLowMemoryMachine IsInternetESCEnabled SHSkipJunction PathIsSlowA PathIsSlowW }
    1 => i32 { IsLFNDriveA IsLFNDriveW }
    // `PLATFORM_INTEGRATED`
    2 => u32 { WhichPlatform }
    S_OK => i32 { SHReleaseThreadRef }
}

// --- Letras ---

/// Zero if they are the same, ignoring case.
#[unsafe(no_mangle)]
pub extern "system" fn ChrCmpIW(a: u16, b: u16) -> Bool {
    !same(&[a], &[b]) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn ChrCmpIA(a: u16, b: u16) -> Bool {
    !(a as u8).eq_ignore_ascii_case(&(b as u8)) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharSpaceW(unit: u16) -> Bool {
    char::from_u32(unit as u32).is_some_and(char::is_whitespace) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharSpaceA(byte: u8) -> Bool {
    matches!(byte, b' ' | 9..=13) as Bool
}

/// How many there are before one from the set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCSpnIW(text: *const u16, set: *const u16) -> i32 {
    // SAFETY: the caller guarantees it, here and in the others.
    let (text, set) = unsafe { (units(text), units(set)) };
    let is_in = |c: &u16| set.iter().any(|other| same(&[*c], &[*other]));
    text.iter().position(is_in).unwrap_or(text.len()) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCSpnIA(text: *const u8, set: *const u8) -> i32 {
    // SAFETY: igual.
    let (text, set) = unsafe { (bytes(text), bytes(set)) };
    let is_in = |c: &u8| set.iter().any(|other| c.eq_ignore_ascii_case(other));
    text.iter().position(is_in).unwrap_or(text.len()) as i32
}

unsafe fn bytes<'a>(text: *const u8) -> &'a [u8] {
    match text.is_null() {
        true => &[],
        // SAFETY: the caller guarantees it.
        false => unsafe { core::ffi::CStr::from_ptr(text.cast()) }.to_bytes(),
    }
}

/// The first one among the first `count`, or null.
unsafe fn among(text: *const u16, count: u32, is_it: impl Fn(u16) -> bool) -> *const u16 {
    if text.is_null() {
        return ptr::null();
    }
    // SAFETY: it does not go past the null or the given limit.
    unsafe {
        for at in 0..count as usize {
            match *text.add(at) {
                0 => break,
                unit if is_it(unit) => return text.add(at),
                _ => {}
            }
        }
    }
    ptr::null()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrChrNW(text: *const u16, wanted: u16, count: u32) -> *const u16 {
    // SAFETY: igual.
    unsafe { among(text, count, |unit| unit == wanted) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrChrNIW(text: *const u16, wanted: u16, count: u32) -> *const u16 {
    // SAFETY: igual.
    unsafe { among(text, count, |unit| same(&[unit], &[wanted])) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRChrIA(text: *const u8, end: *const u8, wanted: u16) -> *const u8 {
    // SAFETY: same as above. The end belongs to the same text.
    let all = unsafe {
        match end.is_null() || text.is_null() {
            true => bytes(text),
            false => core::slice::from_raw_parts(text, end.offset_from(text).max(0) as usize),
        }
    };
    let found = all
        .iter()
        .rposition(|c| c.eq_ignore_ascii_case(&(wanted as u8)));
    found.map_or(ptr::null(), |at| text.wrapping_add(at))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRStrIA(
    text: *const u8,
    end: *const u8,
    wanted: *const u8,
) -> *const u8 {
    // SAFETY: igual.
    let (all, wanted) = unsafe { (bytes(text), bytes(wanted)) };
    if wanted.is_empty() {
        return ptr::null();
    }
    let limit = match end.is_null() {
        true => all.len(),
        false => (end as usize).saturating_sub(text as usize).min(all.len()),
    };
    let is_it = |at: &usize| {
        let part = all.get(*at..at + wanted.len());
        part.is_some_and(|part| part.eq_ignore_ascii_case(wanted))
    };
    let found = (0..limit).rev().find(is_it);
    found.map_or(ptr::null(), |at| text.wrapping_add(at))
}

macro_rules! appends {
    ($($name:ident $unit:ty, $read:ident;)*) => { $(
        /// Appends at most `count`, including the null.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            target: *mut $unit,
            source: *const $unit,
            count: i32,
        ) -> *mut $unit {
            // SAFETY: the caller guarantees it.
            unsafe {
                if !target.is_null() && count > 0 {
                    let start = $read(target).len();
                    let source = $read(source);
                    let source = &source[..source.len().min(count as usize - 1)];
                    target.add(start).copy_from(source.as_ptr(), source.len());
                    *target.add(start + source.len()) = 0;
                }
            }
            target
        }
    )* };
}

appends! {
    StrNCatW u16, units;
    StrNCatA u8, bytes;
}

/// Puts a text starting at a given place and says where it ends. `size` is what fits in total.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCatChainW(
    target: *mut u16,
    size: u32,
    at: u32,
    source: *const u16,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let at = match at {
            u32::MAX => units(target).len() as u32,
            at => at,
        };
        if at >= size {
            return at;
        }
        let source = units(source);
        let count = source.len().min((size - at) as usize - 1);
        put(target.add(at as usize), &source[..count]);
        at + count as u32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrIsIntlEqualA(
    sensitive: Bool,
    a: *const u8,
    b: *const u8,
    count: i32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let (a, b) = unsafe { (bytes(a), bytes(b)) };
    let first = |text: &[u8]| {
        let count = usize::try_from(count).unwrap_or(text.len()).min(text.len());
        wide(&String::from_utf8_lossy(&text[..count]))
    };
    let (a, b) = (first(a), first(b));
    let is_equal = if sensitive != 0 { a == b } else { same(&a, &b) };
    is_equal as Bool
}

macro_rules! same_as {
    ($($name:ident = $own:ident($unit:ty);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            sensitive: Bool,
            a: *const $unit,
            b: *const $unit,
            count: i32,
        ) -> Bool {
            // SAFETY: the caller guarantees it.
            unsafe { $own(sensitive, a, b, count) }
        }
    )* };
}

same_as! {
    IntlStrEqWorkerW = StrIsIntlEqualW(u16);
    IntlStrEqWorkerA = StrIsIntlEqualA(u8);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFromTimeIntervalA(
    target: *mut u8,
    size: u32,
    ms: u32,
    digits: i32,
) -> i32 {
    let mut text = [0u16; 128];
    // SAFETY: the available room is given; the caller guarantees the rest.
    unsafe {
        StrFromTimeIntervalW(text.as_mut_ptr(), text.len() as u32, ms, digits);
        let text = String::from_utf16_lossy(units(text.as_ptr()));
        if target.is_null() || size == 0 {
            return text.len() as i32;
        }
        let count = text.floor_char_boundary(size as usize - 1);
        target.copy_from(text.as_ptr(), count);
        *target.add(count) = 0;
        count as i32
    }
}

// --- Copying from one form to another ---

/// Copies what fits, always with its null. Says how much it has written, including it.
unsafe fn copy<T: Copy + Default>(text: &[T], target: *mut T, size: i32) -> i32 {
    if target.is_null() || size <= 0 {
        return 0;
    }
    let count = text.len().min(size as usize - 1);
    // SAFETY: the caller guarantees it.
    unsafe {
        target.copy_from(text.as_ptr(), count);
        *target.add(count) = T::default();
    }
    count as i32 + 1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHAnsiToAnsi(source: *const u8, target: *mut u8, size: i32) -> i32 {
    // SAFETY: the caller guarantees it, here and in the other three. If it does not fit, zero.
    unsafe {
        let text = bytes(source);
        let count = copy(text, target, size);
        if text.len() as i32 >= size { 0 } else { count }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHUnicodeToUnicode(
    source: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let text = units(source);
        let count = copy(text, target, size);
        if text.len() as i32 >= size { 0 } else { count }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHAnsiToUnicode(
    source: *const u8,
    target: *mut u16,
    size: i32,
) -> i32 {
    // SAFETY: igual.
    unsafe { copy(&from_narrow(source), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHUnicodeToAnsi(
    source: *const u16,
    target: *mut u8,
    size: i32,
) -> i32 {
    // SAFETY: same as above. A character is never split in half.
    unsafe {
        let text = String::from_utf16_lossy(units(source));
        let end = text.floor_char_boundary(size.max(1) as usize - 1);
        copy(&text.as_bytes()[..end], target, size)
    }
}

/// Removes the mark of the underlined letter, and says which one it was. Also the one that goes
/// separately, in parentheses, as in Japanese.
fn without_mark(text: &[u16]) -> (Vec<u16>, u16) {
    const MARK: u16 = b'&' as u16;
    const OPEN: u16 = b'(' as u16;
    const CLOSE: u16 = b')' as u16;
    let (mut result, mut letter, mut at) = (Vec::new(), 0, 0);
    while at < text.len() {
        match text[at..] {
            [MARK, MARK, ..] => {
                result.push(MARK);
                at += 2;
            }
            [OPEN, MARK, shown, CLOSE, ..] if letter == 0 => {
                letter = shown;
                at += 4;
            }
            [MARK, shown, ..] => {
                letter = shown;
                at += 1;
            }
            _ => {
                result.push(text[at]);
                at += 1;
            }
        }
    }
    (result, letter)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHStripMneumonicW(text: *mut u16) -> u16 {
    // SAFETY: the caller guarantees it. The result is never longer.
    unsafe {
        let (result, letter) = without_mark(units(text));
        if !text.is_null() {
            put(text, &result);
        }
        letter
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHStripMneumonicA(text: *mut u8) -> u8 {
    // SAFETY: igual.
    unsafe {
        let (result, letter) = without_mark(&from_narrow(text));
        write(text, usize::MAX, &result);
        letter as u8
    }
}

// --- What a folder returns ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRetToBufA(
    value: *mut crate::items::StrRet,
    item: *const u8,
    target: *mut u8,
    size: u32,
) -> i32 {
    let mut text = [0u16; 1024];
    // SAFETY: the caller guarantees it.
    unsafe {
        let status = StrRetToBufW(value, item, text.as_mut_ptr(), text.len() as u32);
        if status >= 0 && copy_narrow(units(text.as_ptr()), target, size) {
            return status;
        }
        status.min(E_FAIL)
    }
}

/// What fits. `false` if nothing fits.
unsafe fn copy_narrow(text: &[u16], target: *mut u8, size: u32) -> bool {
    let text = String::from_utf16_lossy(text);
    let end = text.floor_char_boundary((size.max(1) - 1) as usize);
    // SAFETY: the caller guarantees it.
    unsafe { copy(&text.as_bytes()[..end], target, size as i32) != 0 }
}

lazy! { c"oleaut32.dll":
    fn SysAllocString(text: *const u16) -> u64;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRetToBSTR(
    value: *mut crate::items::StrRet,
    item: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut text = ptr::null_mut();
        *target = 0;
        let status = crate::items::StrRetToStrW(value, item, &mut text);
        if status >= 0 {
            *target = SysAllocString(text);
            free(text.cast());
            if *target == 0 {
                return E_OUTOFMEMORY;
            }
        }
        status
    }
}

// --- Rutas ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathBuildRootW(target: *mut u16, drive: i32) -> *mut u16 {
    if (0..26).contains(&drive) && !target.is_null() {
        // SAFETY: caben cuatro.
        unsafe { put(target, &[b'A' as u16 + drive as u16, COLON, BACKSLASH]) };
    }
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathBuildRootA(target: *mut u8, drive: i32) -> *mut u8 {
    if (0..26).contains(&drive) && !target.is_null() {
        // SAFETY: igual.
        unsafe { target.copy_from([b'A' + drive as u8, b':', b'\\', 0].as_ptr(), 4) };
    }
    target
}

/// The one with the same ending, in the same case.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFindSuffixArrayW(
    path: *const u16,
    endings: *const *const u16,
    count: i32,
) -> *const u16 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let text = units(path);
        let mut all = (0..count.max(0) as usize).map(|at| *endings.add(at));
        let found = all.find(|&end| !path.is_null() && text.ends_with(units(end)));
        found.unwrap_or(ptr::null())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFindSuffixArrayA(
    path: *const u8,
    endings: *const *const u8,
    count: i32,
) -> *const u8 {
    // SAFETY: igual.
    unsafe {
        let text = bytes(path);
        let mut all = (0..count.max(0) as usize).map(|at| *endings.add(at));
        let found = all.find(|&end| !path.is_null() && text.ends_with(bytes(end)));
        found.unwrap_or(ptr::null())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFindOnPathA(name: *mut u8, folders: *const *const u8) -> Bool {
    // SAFETY: the caller guarantees it. The list ends in a null.
    unsafe {
        let mut texts = Vec::new();
        if !folders.is_null() {
            let all = (0..).map(|at| *folders.add(at));
            texts.extend(all.map_while(|folder| given(folder)));
        }
        let mut list: Vec<*const u16> = texts.iter().map(|text| text.as_ptr()).collect();
        list.push(ptr::null());
        let list = if folders.is_null() {
            ptr::null()
        } else {
            list.as_ptr()
        };
        in_place(name, |name| PathFindOnPathW(name, list))
    }
}

macro_rules! narrow_questions {
    ($($name:ident = $own:path;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(path: *const u8) -> Bool {
            // SAFETY: the caller guarantees it.
            unsafe {
                let path = given(path);
                $own(pointer(&path))
            }
        }
    )* };
}

narrow_questions! {
    PathIsLFNFileSpecA = PathIsLFNFileSpecW;
    PathIsNetworkPathA = crate::PathIsNetworkPathW;
    PathMakeSystemFolderA = PathMakeSystemFolderW;
    PathUnmakeSystemFolderA = PathUnmakeSystemFolderW;
    UrlIsOpaqueA = crate::address::UrlIsOpaqueW;
    UrlIsNoHistoryA = crate::address::UrlIsNoHistoryW;
}

const SYSTEM: u32 = 4;
const READ_ONLY: u32 = 1;

/// It is no longer one of those whose `desktop.ini` is read.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathUnmakeSystemFolderW(path: *const u16) -> Bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        match attributes(path) {
            Some(own) if own & 0x10 != 0 => SetFileAttributesW(path, own & !(SYSTEM | READ_ONLY)),
            _ => 0,
        }
    }
}

unsafe fn attributes(path: *const u16) -> Option<u32> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileAttributesW(path: *const u16) -> u32;
    }
    // SAFETY: the caller guarantees it.
    let found = if path.is_null() {
        u32::MAX
    } else {
        unsafe { GetFileAttributesW(path) }
    };
    (found != u32::MAX).then_some(found)
}

/// With the given attributes or, if none are given, with its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsSystemFolderW(path: *const u16, known: u32) -> Bool {
    const FOLDER: u32 = 0x10;
    let known = match path.is_null() {
        true => known,
        // SAFETY: the caller guarantees it.
        false => unsafe { attributes(path) }.unwrap_or(0),
    };
    (known & FOLDER != 0 && known & (SYSTEM | READ_ONLY) != 0) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsSystemFolderA(path: *const u8, known: u32) -> Bool {
    // SAFETY: igual.
    unsafe {
        let path = given(path);
        PathIsSystemFolderW(pointer(&path), known)
    }
}

/// With several patterns separated by semicolons, or with one that may contain them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathMatchSpecExW(
    path: *const u16,
    patterns: *const u16,
    flags: u32,
) -> i32 {
    const MULTIPLE: u32 = 1;
    const KEEP_SPACES: u32 = 0x1_0000;
    if path.is_null() || patterns.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    let fits = unsafe {
        match flags & !KEEP_SPACES {
            0 | MULTIPLE => PathMatchSpecW(path, patterns) != 0,
            _ => return E_INVALIDARG,
        }
    };
    if fits { S_OK } else { S_FALSE }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathMatchSpecExA(
    path: *const u8,
    patterns: *const u8,
    flags: u32,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let (path, patterns) = (given(path), given(patterns));
        PathMatchSpecExW(pointer(&path), pointer(&patterns), flags)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathParseIconLocationA(path: *mut u8) -> i32 {
    match path.is_null() {
        true => 0,
        // SAFETY: igual.
        false => unsafe { in_place(path, |path| PathParseIconLocationW(path)) },
    }
}

macro_rules! narrow_copies {
    ($($name:ident = $own:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(path: *const u8, target: *mut u8, size: u32) -> Bool {
            let mut buffer = [0u16; MAX_PATH];
            // SAFETY: the caller guarantees it.
            unsafe {
                let path = given(path);
                let done = $own(pointer(&path), buffer.as_mut_ptr(), buffer.len() as u32);
                (done != 0 && write(target, size as usize, units(buffer.as_ptr()))) as Bool
            }
        }
    )* };
}

narrow_copies! {
    PathSearchAndQualifyA = PathSearchAndQualifyW;
    PathUnExpandEnvStringsA = PathUnExpandEnvStringsW;
}

/// Removes the number in brackets that browsers add: `foto[1].png` is `foto.png`.
fn undecorated(path: &[u16]) -> Option<Vec<u16>> {
    let name = name_start(path);
    let extension = name + extension_start(&path[name..]);
    let before = path[..extension].strip_suffix(&[b']' as u16])?;
    let open = before.iter().rposition(|&c| c == b'[' as u16)?;
    let digits = &before[open + 1..];
    let is_number = digits
        .iter()
        .all(|&c| u8::try_from(c).is_ok_and(|c| c.is_ascii_digit()));
    (open > name && is_number).then(|| [&path[..open], &path[extension..]].concat())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathUndecorateW(path: *mut u16) {
    // SAFETY: the caller guarantees it. The result is shorter.
    unsafe {
        if let Some(short) = undecorated(units(path)) {
            put(path, &short);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathUndecorateA(path: *mut u8) {
    if !path.is_null() {
        // SAFETY: igual.
        unsafe { in_place(path, |path| PathUndecorateW(path)) };
    }
}

/// Whether the type of a file, by its extension, is that one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsContentTypeW(path: *const u16, kind: *const u16) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let extension = units(PathFindExtensionW(path));
        let known = crate::mime::of_extension(extension);
        known.is_some_and(|known| same(&known, units(kind))) as Bool
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsContentTypeA(path: *const u8, kind: *const u8) -> Bool {
    // SAFETY: igual.
    unsafe {
        let (path, kind) = (given(path), given(kind));
        PathIsContentTypeW(pointer(&path), pointer(&kind))
    }
}

/// A path in a control, shortened so that it fits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathSetDlgItemPathW(dialog: u64, id: i32, path: *const u16) {
    const GET_FONT: u32 = 0x31;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetClientRect(window: u64, area: *mut [i32; 4]) -> i32;
        fn GetDC(window: u64) -> u64;
        fn GetDlgItem(dialog: u64, id: i32) -> u64;
        fn ReleaseDC(window: u64, context: u64) -> i32;
        fn SendMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
        fn SetWindowTextW(window: u64, text: *const u16) -> i32;
    }
    lazy! { c"gdi32.dll":
        fn SelectObject(context: u64, object: u64) -> u64;
    }
    // SAFETY: the caller guarantees it. The font is left as it was.
    unsafe {
        let control = GetDlgItem(dialog, id);
        if control == 0 {
            return;
        }
        let mut text = [0u16; MAX_PATH];
        let given = units(path);
        put(text.as_mut_ptr(), &given[..given.len().min(MAX_PATH - 1)]);
        let (mut area, context) = ([0; 4], GetDC(control));
        GetClientRect(control, &mut area);
        let font = SendMessageW(control, GET_FONT, 0, 0);
        let old = if font != 0 {
            SelectObject(context, font)
        } else {
            0
        };
        PathCompactPathW(context, text.as_mut_ptr(), area[2] as u32);
        if old != 0 {
            SelectObject(context, old);
        }
        ReleaseDC(control, context);
        SetWindowTextW(control, text.as_ptr());
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathSetDlgItemPathA(dialog: u64, id: i32, path: *const u8) {
    // SAFETY: igual.
    unsafe {
        let path = given(path);
        PathSetDlgItemPathW(dialog, id, pointer(&path));
    }
}

// --- Direcciones ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlCompareA(a: *const u8, b: *const u8, ignore: i32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let (a, b) = (given(a), given(b));
        crate::address::UrlCompareW(pointer(&a), pointer(&b), ignore)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlEscapeA(
    url: *const u8,
    target: *mut u8,
    size: *mut u32,
    flags: u32,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let url = given(url);
        sized(target, size, |target, size| {
            crate::escape::UrlEscapeW(pointer(&url), target, size, flags)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlGetLocationA(url: *const u8) -> *const u8 {
    // SAFETY: igual.
    unsafe {
        let Some(text) = given(url) else {
            return ptr::null();
        };
        place(url, &text, crate::address::UrlGetLocationW(text.as_ptr()))
    }
}

/// `PARSEDURL`, the same in both forms.
#[repr(C)]
pub struct Parsed<T> {
    size: u32,
    protocol: *const T,
    protocol_length: u32,
    rest: *const T,
    rest_length: u32,
    scheme: u32,
}

/// The protocols with a number of their own (`URL_SCHEME_*`), starting from one.
const SCHEMES: [&str; 25] = [
    "ftp",
    "http",
    "gopher",
    "mailto",
    "news",
    "nntp",
    "telnet",
    "wais",
    "file",
    "mk",
    "https",
    "shell",
    "snews",
    "local",
    "javascript",
    "vbscript",
    "about",
    "res",
    "ms-shell-rooted",
    "ms-shell-idlist",
    "hcp",
    "search-ms",
    "search",
    "knownfolder",
    "wildcard",
];

macro_rules! parses {
    ($($name:ident $unit:ty, $read:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(url: *const $unit, target: *mut Parsed<$unit>) -> i32 {
            const UNKNOWN_PROTOCOL: i32 = 0x8004_1001_u32 as i32;
            if url.is_null() || target.is_null() {
                return E_INVALIDARG;
            }
            // SAFETY: the caller guarantees it.
            unsafe {
                if (*target).size as usize != size_of::<Parsed<$unit>>() {
                    return E_INVALIDARG;
                }
                let text = $read(url);
                let is_part = |unit: &$unit| {
                    let byte = u8::try_from(*unit).unwrap_or(0);
                    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
                };
                let end = text.iter().position(|unit| !is_part(unit)).unwrap_or(0);
                // A single letter is a drive.
                if end < 2 || text[end] != b':' as $unit {
                    return UNKNOWN_PROTOCOL;
                }
                let name: String = text[..end].iter().map(|&unit| unit as u8 as char).collect();
                let known = SCHEMES.iter().position(|known| known.eq_ignore_ascii_case(&name));
                *target = Parsed {
                    size: (*target).size,
                    protocol: url,
                    protocol_length: end as u32,
                    rest: url.add(end + 1),
                    rest_length: (text.len() - end - 1) as u32,
                    scheme: known.map_or(0, |at| at as u32 + 1),
                };
            }
            S_OK
        }
    )* };
}

parses! {
    ParseURLW u16, units;
    ParseURLA u8, bytes;
}

/// Fixes a protocol that is misspelled by one letter: `htttp://` or `http;//`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlFixupW(url: *const u16, target: *mut u16, size: u32) -> i32 {
    const FIXED: [&str; 5] = ["http", "https", "ftp", "file", "mailto"];
    // SAFETY: the caller guarantees it.
    unsafe {
        let text = units(url);
        let is_end = |&c: &u16| c == COLON || c == b';' as u16;
        let Some(end) = text.iter().position(is_end).filter(|&end| end > 1) else {
            return S_FALSE;
        };
        let written = String::from_utf16_lossy(&text[..end]).to_ascii_lowercase();
        let is_known = SCHEMES.contains(&written.as_str());
        if is_known && text[end] == COLON {
            return S_FALSE;
        }
        let near = FIXED.iter().find(|known| is_near(&written, known));
        let scheme = match near {
            _ if is_known => &written[..],
            Some(known) => known,
            None => return S_FALSE,
        };
        let fixed = [&wide(scheme)[..], &[COLON], &text[end + 1..]].concat();
        if fixed.len() >= size as usize {
            return E_FAIL;
        }
        put(target, &fixed);
    }
    S_OK
}

/// Whether one turns into the other by adding, removing, changing or swapping one letter.
fn is_near(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let start = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[start..], &b[start..]);
    let skip = |text: &[u8], count: usize| text.get(count..).unwrap_or(&[]).to_vec();
    let is_crossed = a.len() > 1 && b.len() > 1 && a[0] == b[1] && a[1] == b[0];
    skip(a, 1) == skip(b, 1) && a.len() == b.len()
        || a.len() == b.len() + 1 && skip(a, 1) == b
        || b.len() == a.len() + 1 && skip(b, 1) == a
        || is_crossed && skip(a, 2) == skip(b, 2)
}

// --- Languages and dates ---

/// The languages requested from a server.
const LANGUAGES: &str = "es-ES,es;q=0.8,en-US;q=0.5,en;q=0.3";

/// `size` is what fits, and on return the length.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAcceptLanguagesW(target: *mut u16, size: *mut u32) -> i32 {
    let text = wide(LANGUAGES);
    // SAFETY: the caller guarantees it.
    unsafe {
        if target.is_null() || size.is_null() || *size == 0 {
            return E_FAIL;
        }
        let fits = *size as usize > text.len();
        let count = copy(&text, target, *size as i32);
        *size = count as u32 - 1;
        if fits { S_OK } else { 0x8007_007A_u32 as i32 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAcceptLanguagesA(target: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: igual.
    unsafe {
        if target.is_null() || size.is_null() || *size == 0 {
            return E_FAIL;
        }
        let fits = *size as usize > LANGUAGES.len();
        let count = copy(LANGUAGES.as_bytes(), target, *size as i32);
        *size = count as u32 - 1;
        if fits { S_OK } else { 0x8007_007A_u32 as i32 }
    }
}

mod dates {
    pub const SHORT_TIME: u32 = 1;
    pub const SHORT_DATE: u32 = 2;
    pub const LONG_DATE: u32 = 4;
    pub const LONG_TIME: u32 = 8;
    pub const RELATIVE: u32 = 0x10;
}

/// The local date and time, as written in the user's language.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHFormatDateTimeW(
    time: *const u64,
    flags: *mut u32,
    target: *mut u16,
    size: u32,
) -> i32 {
    use crate::wininet::dates::SystemTime as Broken;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToLocalFileTime(from: *const u64, to: *mut u64) -> i32;
        fn FileTimeToSystemTime(from: *const u64, to: *mut Broken) -> i32;
        fn GetSystemTimeAsFileTime(time: *mut u64);
        fn GetDateFormatW(
            locale: u32,
            flags: u32,
            date: *const Broken,
            format: *const u16,
            target: *mut u16,
            size: i32,
        ) -> i32;
        fn GetTimeFormatW(
            locale: u32,
            flags: u32,
            time: *const Broken,
            format: *const u16,
            target: *mut u16,
            size: i32,
        ) -> i32;
    }
    const USER: u32 = 0x400;
    const DAY: u64 = 864_000_000_000;
    const DATE_LONG: u32 = 2;
    const DATE_SHORT: u32 = 1;
    const WITHOUT_SECONDS: u32 = 2;
    // SAFETY: the caller guarantees it. The texts carry their size.
    unsafe {
        let wanted = match flags.is_null() {
            true => dates::SHORT_DATE | dates::SHORT_TIME,
            false => *flags,
        };
        let (mut local, mut now, mut here) = (0, 0, 0);
        let mut broken = Broken::default();
        GetSystemTimeAsFileTime(&mut now);
        if FileTimeToLocalFileTime(&time.read_unaligned(), &mut local) == 0
            || FileTimeToLocalFileTime(&now, &mut here) == 0
            || FileTimeToSystemTime(&local, &mut broken) == 0
        {
            return 0;
        }
        let mut buffer = [0u16; 128];
        let (text, room) = (buffer.as_mut_ptr(), buffer.len() as i32);
        let mut parts = Vec::new();
        let day = match (here / DAY).checked_sub(local / DAY) {
            Some(0) if wanted & dates::RELATIVE != 0 => Some("Hoy"),
            Some(1) if wanted & dates::RELATIVE != 0 => Some("Ayer"),
            _ => None,
        };
        let is_long = wanted & dates::LONG_DATE != 0;
        if let Some(day) = day {
            parts.push(wide(day));
        } else if is_long || wanted & dates::SHORT_DATE != 0 {
            let how = if is_long { DATE_LONG } else { DATE_SHORT };
            GetDateFormatW(USER, how, &broken, ptr::null(), text, room);
            parts.push(units(text).to_vec());
        }
        let has_seconds = wanted & dates::LONG_TIME != 0;
        if has_seconds || wanted & dates::SHORT_TIME != 0 {
            let how = if has_seconds { 0 } else { WITHOUT_SECONDS };
            GetTimeFormatW(USER, how, &broken, ptr::null(), text, room);
            parts.push(units(text).to_vec());
        }
        let between = if is_long || day.is_some() { ", " } else { " " };
        copy(&parts.join(&wide(between)[..]), target, size as i32)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHFormatDateTimeA(
    time: *const u64,
    flags: *mut u32,
    target: *mut u8,
    size: u32,
) -> i32 {
    let mut buffer = [0u16; 256];
    // SAFETY: igual.
    unsafe {
        SHFormatDateTimeW(time, flags, buffer.as_mut_ptr(), buffer.len() as u32);
        SHUnicodeToAnsi(buffer.as_ptr(), target, size as i32)
    }
}

// --- Objetos ---

/// Replaces the one in a given place with another, along with its references.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IUnknown_Set(place: *mut u64, new: u64) {
    // SAFETY: the caller guarantees it.
    unsafe {
        let old = place.replace(new);
        if new != 0 {
            crate::object::add_reference(new);
        }
        release(old);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IUnknown_GetSite(
    object: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Get = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    // `IObjectWithSite`
    const WITH_SITE: [u8; 16] = [
        0xA3, 0x01, 0x48, 0xFC, 0xA9, 0x2B, 0xCF, 0x11, 0xA2, 0x29, 0x00, 0xAA, 0x00, 0x3D, 0x73,
        0x52,
    ];
    if object == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it. `GetSite` is the fifth.
    unsafe {
        *target = 0;
        let mut with_site = 0;
        let status = method::<Get>(object, 0)(object, WITH_SITE.as_ptr(), &mut with_site);
        if status < 0 {
            return status;
        }
        let status = method::<Get>(with_site, 4)(with_site, id, target);
        release(with_site);
        status
    }
}

type Transfer = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;

/// Lee (3) o escribe (4) entero.
unsafe fn transfer(stream: u64, which: usize, data: *mut u8, size: usize) -> i32 {
    let mut done = 0;
    // SAFETY: it is an `IStream`.
    let status = unsafe { method::<Transfer>(stream, which)(stream, data, size as u32, &mut done) };
    if status >= 0 && done as usize != size {
        E_FAIL
    } else {
        status.min(S_OK)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_Copy(from: u64, to: u64, size: u32) -> i32 {
    let mut left = size as usize;
    let mut block = alloc::vec![0u8; left.min(0x1_0000)];
    while left > 0 {
        let part = left.min(block.len());
        // SAFETY: the requested ones fit.
        let status = unsafe {
            match transfer(from, 3, block.as_mut_ptr(), part) {
                S_OK => transfer(to, 4, block.as_mut_ptr(), part),
                error => error,
            }
        };
        if status != S_OK {
            return status;
        }
        left -= part;
    }
    S_OK
}

/// An Explorer block that starts with its own size.
unsafe fn read_block(stream: u64, unit: usize, extra: usize) -> Result<(*mut u8, usize), i32> {
    #[link(name = "combase")]
    unsafe extern "system" {
        fn CoTaskMemAlloc(size: usize) -> *mut u8;
    }
    const MOST: usize = 16 << 20;
    let mut count = 0u32;
    // SAFETY: the requested ones fit.
    unsafe {
        let status = transfer(stream, 3, (&raw mut count).cast(), 4);
        if status != S_OK {
            return Err(status);
        }
        let size = count as usize * unit;
        if size > MOST {
            return Err(E_FAIL);
        }
        let block = CoTaskMemAlloc(size + extra);
        if block.is_null() {
            return Err(E_OUTOFMEMORY);
        }
        block.write_bytes(0, size + extra);
        match transfer(stream, 3, block, size) {
            S_OK => Ok((block, size)),
            error => {
                free(block);
                Err(error)
            }
        }
    }
}

unsafe fn write_block(stream: u64, count: u32, data: &[u8]) -> i32 {
    // SAFETY: it is not changed when writing.
    unsafe {
        match transfer(stream, 4, (&raw const count).cast_mut().cast(), 4) {
            S_OK => transfer(stream, 4, data.as_ptr().cast_mut(), data.len()),
            error => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_ReadStr(stream: u64, target: *mut *mut u16) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = ptr::null_mut();
        match read_block(stream, 2, 2) {
            Ok((block, _)) => *target = block.cast(),
            Err(error) => return error,
        }
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_WriteStr(stream: u64, text: *const u16) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let text = units(text);
        let bytes: Vec<u8> = text.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        write_block(stream, text.len() as u32, &bytes)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_ReadPidl(stream: u64, target: *mut *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = ptr::null_mut();
        let (block, size) = match read_block(stream, 1, 2) {
            Ok(read) => read,
            Err(error) => return error,
        };
        // The sizes it holds must not go out of bounds.
        let list = core::slice::from_raw_parts(block, size);
        let mut at = 0;
        while let Some(part) = list.get(at..at + 2) {
            match u16::from_le_bytes([part[0], part[1]]) {
                0 => break,
                1 => at = size,
                length => at += length as usize,
            }
        }
        if at + 2 > size {
            free(block);
            return E_FAIL;
        }
        *target = block;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_WritePidl(stream: u64, list: *const u8) -> i32 {
    if list.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let size = crate::items::ILGetSize(list);
        write_block(
            stream,
            size,
            core::slice::from_raw_parts(list, size as usize),
        )
    }
}

/// How a folder is displayed: a place in memory is given, which lasts as long as the object.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetViewStatePropertyBag(
    _list: *const u8,
    _name: *const u16,
    _flags: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    lazy! { c"propsys.dll":
        fn PSCreateMemoryPropertyStore(id: *const u8, target: *mut u64) -> i32;
    }
    // SAFETY: the caller guarantees it.
    unsafe { PSCreateMemoryPropertyStore(id, target) }
}

// --- Menus, palettes and messages ---

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuPosFromID(menu: u64, id: u32) -> i32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetMenuItemCount(menu: u64) -> i32;
        fn GetMenuItemID(menu: u64, at: i32) -> u32;
    }
    // SAFETY: no tienen requisitos.
    unsafe {
        let mut all = 0..GetMenuItemCount(menu).max(0);
        all.find(|&at| GetMenuItemID(menu, at) == id).unwrap_or(-1)
    }
}

lazy! { c"gdi32.dll":
    fn CreateHalftonePalette(context: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn GetNearestPaletteIndex(palette: u64, color: u32) -> u32;
}

/// The halftone one: the screen does not need it.
#[unsafe(no_mangle)]
pub extern "system" fn SHCreateShellPalette(context: u64) -> u64 {
    // SAFETY: it has no requirements.
    unsafe { CreateHalftonePalette(context) }
}

/// Which color of that palette each fifteen-bit color maps to.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetInverseCMAP(target: *mut u8, size: u32) -> i32 {
    const ALL: usize = 1 << 15;
    if target.is_null() || size as usize != ALL {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it. The palette belongs to this function.
    unsafe {
        let palette = CreateHalftonePalette(0);
        for color in 0..ALL as u32 {
            let part = |shift: u32| (color >> shift & 31) * 255 / 31;
            let color_ref = part(10) | part(5) << 8 | part(0) << 16;
            *target.add(color as usize) = GetNearestPaletteIndex(palette, color_ref) as u8;
        }
        DeleteObject(palette);
    }
    S_OK
}

macro_rules! broadcasts {
    ($($name:ident)*) => { $(
        /// To all top-level windows, without always waiting for those that do not answer.
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(message: u32, wparam: u64, lparam: u64) -> u64 {
            #[link(name = "user32")]
            unsafe extern "system" {
                fn SendMessageTimeoutW(
                    window: u64,
                    message: u32,
                    wparam: u64,
                    lparam: u64,
                    how: u32,
                    ms: u32,
                    result: *mut u64,
                ) -> u64;
            }
            const EVERY_ONE: u64 = 0xFFFF;
            const SKIP_HUNG: u32 = 2;
            const WAIT_MS: u32 = 30_000;
            let mut result = 0;
            // SAFETY: the result outlives the call.
            unsafe {
                let to = EVERY_ONE;
                SendMessageTimeoutW(to, message, wparam, lparam, SKIP_HUNG, WAIT_MS, &mut result)
            }
        }
    )* };
}

broadcasts! { SHSendMessageBroadcastA SHSendMessageBroadcastW }

/// The notifications that Explorer keeps count of: what has changed, to avoid checking it every
/// time.
mod counters {
    use super::*;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CloseHandle(handle: u64) -> i32;
        fn CreateFileMappingW(
            file: u64,
            security: u64,
            protection: u32,
            high: u32,
            low: u32,
            name: *const u16,
        ) -> u64;
        fn MapViewOfFile(mapping: u64, access: u32, high: u32, low: u32, size: usize) -> *mut u8;
    }

    const COUNT: usize = 256;

    /// The address of the counter, which is the same one in all programs. It is never released.
    pub fn at(id: i32) -> Option<&'static core::sync::atomic::AtomicI32> {
        const READ_WRITE: u32 = 4;
        const ALL: u32 = 0xF001F;
        static BASE: comun::user::Lock<usize> = comun::user::Lock::new(0);
        let at = usize::try_from(id).ok().filter(|&at| at < COUNT)?;
        let mut base = BASE.lock();
        if *base == 0 {
            let name = terminated(&wide("Local\\SHGlobalCounters"));
            // SAFETY: the name ends in a null. While the view is open, the object stays alive.
            *base = unsafe {
                let mapping = CreateFileMappingW(u64::MAX, 0, READ_WRITE, 0, 4096, name.as_ptr());
                let view = MapViewOfFile(mapping, ALL, 0, 0, 0) as usize;
                if view == 0 {
                    CloseHandle(mapping);
                }
                view
            };
        }
        let first = *base as *const core::sync::atomic::AtomicI32;
        // SAFETY: it fits, it is aligned and it is never released.
        (!first.is_null()).then(|| unsafe { &*first.add(at) })
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SHGlobalCounterGetValue(id: i32) -> i32 {
    counters::at(id).map_or(0, |count| count.load(core::sync::atomic::Ordering::SeqCst))
}

#[unsafe(no_mangle)]
pub extern "system" fn SHGlobalCounterIncrement(id: i32) -> i32 {
    let add = |count: &core::sync::atomic::AtomicI32| {
        count.fetch_add(1, core::sync::atomic::Ordering::SeqCst) + 1
    };
    counters::at(id).map_or(0, add)
}

#[unsafe(no_mangle)]
pub extern "system" fn SHGlobalCounterDecrement(id: i32) -> i32 {
    let take = |count: &core::sync::atomic::AtomicI32| {
        count.fetch_sub(1, core::sync::atomic::Ordering::SeqCst) - 1
    };
    counters::at(id).map_or(0, take)
}

// --- Memory of another program ---

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileMappingW(
        file: u64,
        security: u64,
        protection: u32,
        high: u32,
        low: u32,
        name: *const u16,
    ) -> u64;
    fn DuplicateHandle(
        from: u64,
        handle: u64,
        to: u64,
        new: *mut u64,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    fn GetCurrentProcess() -> u64;
    fn GetCurrentProcessId() -> u32;
    fn MapViewOfFile(mapping: u64, access: u32, high: u32, low: u32, size: usize) -> *mut u8;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> u64;
    fn UnmapViewOfFile(view: *const u8) -> i32;
}

/// The data is preceded by its size.
const SHARED_HEADER: usize = 16;
const SAME_ACCESS: u32 = 2;
const CLOSE_SOURCE: u32 = 1;

/// Passes a handle from one program to another, and closes it in the first one if requested.
unsafe fn pass(handle: u64, from: u32, to: u32, options: u32) -> u64 {
    const DUPLICATE: u32 = 0x40;
    // SAFETY: the process handles belong to this function, and are closed.
    unsafe {
        let own = GetCurrentProcessId();
        let open = |id: u32| match id == own {
            true => GetCurrentProcess(),
            false => OpenProcess(DUPLICATE, 0, id),
        };
        let (source, target) = (open(from), open(to));
        let mut new = 0;
        if source != 0 && target != 0 {
            DuplicateHandle(
                source,
                handle,
                target,
                &mut new,
                0,
                0,
                SAME_ACCESS | options,
            );
        }
        for (process, id) in [(source, from), (target, to)] {
            if process != 0 && id != own {
                CloseHandle(process);
            }
        }
        new
    }
}

/// Memory that another program opens with `SHLockShared`. The handle belongs to that program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHAllocShared(data: *const u8, size: u32, process: u32) -> u64 {
    const READ_WRITE: u32 = 4;
    const ALL: u32 = 0xF001F;
    let whole = size as usize + SHARED_HEADER;
    // SAFETY: the caller guarantees it. The view has that size.
    unsafe {
        let mapping = CreateFileMappingW(u64::MAX, 0, READ_WRITE, 0, whole as u32, ptr::null());
        let view = MapViewOfFile(mapping, ALL, 0, 0, 0);
        if view.is_null() {
            if mapping != 0 {
                CloseHandle(mapping);
            }
            return 0;
        }
        view.cast::<u32>().write(size);
        if !data.is_null() {
            view.add(SHARED_HEADER).copy_from(data, size as usize);
        }
        UnmapViewOfFile(view);
        match GetCurrentProcessId() == process {
            true => mapping,
            false => pass(mapping, GetCurrentProcessId(), process, CLOSE_SOURCE),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SHLockShared(handle: u64, process: u32) -> *mut u8 {
    const ALL: u32 = 0xF001F;
    // SAFETY: the new handle belongs to this function. While the view is open, the memory stays
    // alive.
    unsafe {
        let own = pass(handle, process, GetCurrentProcessId(), 0);
        if own == 0 {
            return ptr::null_mut();
        }
        let view = MapViewOfFile(own, ALL, 0, 0, 0);
        CloseHandle(own);
        if view.is_null() {
            view
        } else {
            view.add(SHARED_HEADER)
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SHUnlockShared(data: *const u8) -> Bool {
    // SAFETY: it was returned by the function above, or this fails.
    unsafe { UnmapViewOfFile(data.wrapping_sub(SHARED_HEADER)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SHFreeShared(handle: u64, process: u32) -> Bool {
    if handle == 0 {
        return 1;
    }
    // SAFETY: it is closed in its program, and the copy is closed here.
    unsafe {
        let own = pass(handle, process, GetCurrentProcessId(), CLOSE_SOURCE);
        if own != 0 { CloseHandle(own) } else { 0 }
    }
}

// --- Cuadros ---

#[link(name = "user32")]
unsafe extern "system" {
    fn LoadStringW(module: u64, id: u32, target: *mut u16, size: i32) -> i32;
    fn MessageBoxW(owner: u64, text: *const u16, title: *const u16, kind: u32) -> i32;
}

fn window_title(window: u64) -> Vec<u16> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowTextW(window: u64, target: *mut u16, size: i32) -> i32;
    }
    let mut title = [0u16; 256];
    // SAFETY: the available room is stated.
    let count = unsafe { GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) };
    terminated(&title[..count.max(0) as usize])
}

/// A text, or the number of one of the program's.
unsafe fn message_text(module: u64, text: *const u16) -> Vec<u16> {
    let id = text as u64;
    // SAFETY: the caller guarantees it.
    unsafe {
        if id >> 16 != 0 || id == 0 {
            return terminated(units(text));
        }
        let mut buffer = [0u16; 1024];
        let count = LoadStringW(module, id as u32, buffer.as_mut_ptr(), buffer.len() as i32);
        terminated(&buffer[..count.max(0) as usize])
    }
}

/// A box whose text contains `%1`, `%2`… The data comes after it, and the six possible values are
/// read here from their places: those not given are never looked at, because the text does not
/// mention them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ShellMessageBoxW(
    module: u64,
    owner: u64,
    text: *const u16,
    title: *const u16,
    kind: u32,
    a: u64,
    b: u64,
    c: u64,
    d: u64,
    e: u64,
    f: u64,
) -> i32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FormatMessageW(
            flags: u32,
            source: *const u16,
            message: u32,
            language: u32,
            target: *mut u16,
            size: u32,
            arguments: *const u64,
        ) -> u32;
    }
    const FROM_STRING: u32 = 0x400;
    const AS_ARRAY: u32 = 0x2000;
    // SAFETY: the caller guarantees it.
    unsafe {
        let source = message_text(module, text);
        let title = match title.is_null() {
            true => window_title(owner),
            false => message_text(module, title),
        };
        let mut shown = alloc::vec![0u16; 0x4000];
        let (arguments, target) = ([a, b, c, d, e, f], shown.as_mut_ptr());
        let (flags, size) = (FROM_STRING | AS_ARRAY, shown.len() as u32);
        let source = source.as_ptr();
        if FormatMessageW(flags, source, 0, 0, target, size, arguments.as_ptr()) == 0 {
            put(target, units(source));
        }
        MessageBoxW(owner, shown.as_ptr(), title.as_ptr(), kind)
    }
}

/// The same with byte texts, including the ones that are inserted.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ShellMessageBoxA(
    module: u64,
    owner: u64,
    text: *const u8,
    title: *const u8,
    kind: u32,
    a: u64,
    b: u64,
    c: u64,
    d: u64,
    e: u64,
    f: u64,
) -> i32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FormatMessageA(
            flags: u32,
            source: *const u8,
            message: u32,
            language: u32,
            target: *mut u8,
            size: u32,
            arguments: *const u64,
        ) -> u32;
    }
    const FROM_STRING: u32 = 0x400;
    const AS_ARRAY: u32 = 0x2000;
    let loaded = |text: *const u8| -> Option<Vec<u16>> {
        match text as u64 {
            0 => None,
            // SAFETY: the caller guarantees it.
            id if id >> 16 == 0 => Some(unsafe { message_text(module, text.cast()) }),
            _ => unsafe { given(text) },
        }
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        let source = loaded(text).unwrap_or(alloc::vec![0]);
        let source = String::from_utf16_lossy(&source);
        let title = loaded(title).unwrap_or_else(|| window_title(owner));
        let mut shown = alloc::vec![0u8; 0x4000];
        let (arguments, target) = ([a, b, c, d, e, f], shown.as_mut_ptr());
        let (flags, size) = (FROM_STRING | AS_ARRAY, shown.len() as u32);
        let from = source.as_ptr();
        let done = FormatMessageA(flags, from, 0, 0, target, size, arguments.as_ptr());
        let shown = given(if done == 0 { from } else { target });
        MessageBoxW(owner, pointer(&shown), title.as_ptr(), kind)
    }
}

/// A box that the user can choose not to see again. The choice is stored where Windows does it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHMessageBoxCheckW(
    owner: u64,
    text: *const u16,
    title: *const u16,
    kind: u32,
    default: i32,
    value: *const u16,
) -> i32 {
    /// `TASKDIALOGCONFIG`, which has no padding.
    #[repr(C, packed)]
    struct Asked {
        size: u32,
        owner: u64,
        module: u64,
        flags: u32,
        buttons: u32,
        title: *const u16,
        icon: u64,
        heading: *const u16,
        text: *const u16,
        own_buttons: [u32; 4],
        choices: [u32; 4],
        check: *const u16,
        rest: [u8; 60],
    }
    const _: () = assert!(size_of::<Asked>() == 160);
    lazy! { c"comctl32.dll":
        fn TaskDialogIndirect(asked: *const Asked, button: *mut i32, choice: *mut i32, checked: *mut i32) -> i32;
    }
    const PLACE: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\DontShowMeThisDialogAgain";
    const USER: u64 = 0xFFFF_FFFF_8000_0001;
    const TEXT: u32 = 1;
    let place = terminated(&wide(PLACE));
    // SAFETY: the caller guarantees it. Everything lives until the box is closed.
    unsafe {
        let mut saved = [0u16; 8];
        let mut size = size_of_val(&saved) as u32 - 2;
        let (none, target) = (ptr::null_mut(), saved.as_mut_ptr().cast());
        let error = crate::keys::SHGetValueW(USER, place.as_ptr(), value, none, target, &mut size);
        if error == 0 && same(units(saved.as_ptr()), &wide("no")) {
            return default;
        }
        // The usual buttons, one per bit: OK, yes, no, cancel, retry.
        let buttons = match kind & 0xF {
            1 => 1 | 8,
            3 => 2 | 4 | 8,
            4 => 2 | 4,
            5 => 0x10 | 8,
            _ => 1,
        };
        // Error, warning and information; the question has no image.
        let icon = match kind >> 4 & 0xF {
            1 => 0xFFFE,
            3 => 0xFFFF,
            4 => 0xFFFD,
            _ => 0,
        };
        let check = terminated(&wide("No volver a mostrar este mensaje"));
        let asked = Asked {
            size: size_of::<Asked>() as u32,
            owner,
            module: 0,
            flags: 0,
            buttons,
            title,
            icon,
            heading: ptr::null(),
            text,
            own_buttons: [0; 4],
            choices: [0; 4],
            check: check.as_ptr(),
            rest: [0; 60],
        };
        let (mut button, mut checked) = (0, 0);
        if TaskDialogIndirect(&asked, &mut button, ptr::null_mut(), &mut checked) != S_OK {
            return MessageBoxW(owner, text, title, kind);
        }
        if checked != 0 {
            let no = terminated(&wide("no"));
            let size = size_of_val(&no[..]) as u32;
            crate::keys::SHSetValueW(USER, place.as_ptr(), value, TEXT, no.as_ptr().cast(), size);
        }
        button
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHMessageBoxCheckA(
    owner: u64,
    text: *const u8,
    title: *const u8,
    kind: u32,
    default: i32,
    value: *const u8,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let (text, title, value) = (given(text), given(title), given(value));
        let (text, title, value) = (pointer(&text), pointer(&title), pointer(&value));
        SHMessageBoxCheckW(owner, text, title, kind, default, value)
    }
}
