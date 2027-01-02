//! Resources: data that programs carry inside (icons, menus, texts...).

use crate::file::GetFileAttributesW;
use crate::module::{GetModuleFileNameW, GetModuleHandleW, LoadLibraryW};
use crate::text::wide;
use crate::{Bool, FALSE, error, fail};
use alloc::vec::Vec;
use comun::user::Lock;

/// Reads from the module, which is entirely in memory.
unsafe fn read<T: Copy>(at: u64) -> T {
    unsafe { (at as *const T).read_unaligned() }
}

/// Start and size of the resource directory.
unsafe fn directory(module: u64) -> Option<u64> {
    const NEW_HEADER: u64 = 0x3C;
    const OPTIONAL: u64 = 24;
    const MAGIC_32: u16 = 0x10B;
    unsafe {
        let header = module + read::<u32>(module + NEW_HEADER) as u64;
        // Where the directories start; the one of resources is the third one.
        let directories = match read::<u16>(header + OPTIONAL) {
            MAGIC_32 => 96,
            _ => 112,
        };
        match read::<u32>(header + OPTIONAL + directories + 2 * 8) {
            0 => None,
            at => Some(module + at as u64),
        }
    }
}

/// Looks up a name or a number in one level of the tree. Zero stands for the first one.
unsafe fn entry(root: u64, level: u64, name: u64) -> Option<u32> {
    const HEADER: u64 = 16;
    const IS_NAME: u32 = 0x8000_0000;
    unsafe {
        let count = read::<u16>(level + 12) as u64 + read::<u16>(level + 14) as u64;
        // "#12" is another way of saying the number 12.
        let mut text: &[u16] = &[];
        let mut number = name;
        if name >> 16 != 0 {
            text = wide(name as *const u16);
            if let [first, digits @ ..] = text
                && *first == b'#' as u16
            {
                number = digits
                    .iter()
                    .fold(0, |n, &d| n * 10 + (d as u64).wrapping_sub(48));
                text = &[];
            }
        }
        for index in 0..count {
            let at = level + HEADER + index * 8;
            let (id, target) = (read::<u32>(at), read::<u32>(at + 4));
            let found = if name == 0 {
                true
            } else if id & IS_NAME == 0 {
                text.is_empty() && id as u64 == number
            } else {
                let string = root + (id & !IS_NAME) as u64;
                let length = read::<u16>(string) as usize;
                let same = |at: usize, unit: u16| {
                    let upper = |unit: u16| match unit {
                        0x61..=0x7A => unit - 0x20,
                        _ => unit,
                    };
                    upper(read::<u16>(string + 2 + at as u64 * 2)) == upper(unit)
                };
                length == text.len()
                    && !text.is_empty()
                    && text.iter().enumerate().all(|(at, &unit)| same(at, unit))
            };
            if found {
                return Some(target);
            }
        }
    }
    None
}

/// The names or numbers of one level of the tree.
unsafe fn each(root: u64, level: u64) -> Vec<(Label, u32)> {
    const HEADER: u64 = 16;
    const IS_NAME: u32 = 0x8000_0000;
    // SAFETY: the caller guarantees it.
    unsafe {
        let count = read::<u16>(level + 12) as u64 + read::<u16>(level + 14) as u64;
        let entry = |index| {
            let at = level + HEADER + index * 8;
            let (id, target) = (read::<u32>(at), read::<u32>(at + 4));
            if id & IS_NAME == 0 {
                return (Label::Number(id as u16), target);
            }
            let string = root + (id & !IS_NAME) as u64;
            let length = read::<u16>(string) as u64;
            let units = (0..length).map(|index| read::<u16>(string + 2 + index * 2));
            (Label::Name(units.chain([0]).collect()), target)
        };
        (0..count).map(entry).collect()
    }
}

/// What a resource or a type is called. The name includes its null.
enum Label {
    Number(u16),
    Name(Vec<u16>),
}

impl Label {
    /// As it is given to a function: the number or the address of the text.
    fn wide(&self) -> u64 {
        match self {
            Self::Number(number) => *number as u64,
            Self::Name(name) => name.as_ptr() as u64,
        }
    }
}

/// An argument of a function ending in `A`, which has to be converted if it is a text.
unsafe fn widened(name: u64) -> Label {
    match name >> 16 {
        0 => Label::Number(name as u16),
        _ => Label::Name(unsafe { crate::text::to_wide(name as *const u8) }),
    }
}

/// A name for a function ending in `A`. The text has to be kept while it is in use.
fn narrowed(label: &Label) -> (Vec<u8>, u64) {
    match label {
        Label::Number(number) => (Vec::new(), *number as u64),
        Label::Name(name) => {
            let text = alloc::string::String::from_utf16_lossy(name).into_bytes();
            let address = text.as_ptr() as u64;
            (text, address)
        }
    }
}

const RESOURCE_DATA_NOT_FOUND: u32 = 1812;
const RESOURCE_TYPE_NOT_FOUND: u32 = 1813;
const RESOURCE_NAME_NOT_FOUND: u32 = 1814;
const RESOURCE_LANG_NOT_FOUND: u32 = 1815;
const IS_DIRECTORY: u32 = 0x8000_0000;

/// Goes down the tree: the type and, if given, the name. Returns what hangs from there.
unsafe fn children(module: u64, path: &[u64]) -> Result<Vec<(Label, u32)>, u32> {
    const MISSING: [u32; 2] = [RESOURCE_TYPE_NOT_FOUND, RESOURCE_NAME_NOT_FOUND];
    unsafe {
        let module = match module & !3 {
            0 => GetModuleHandleW(core::ptr::null()),
            module => module,
        };
        let root = directory(module).ok_or(RESOURCE_DATA_NOT_FOUND)?;
        let mut level = root;
        for (&wanted, missing) in path.iter().zip(MISSING) {
            let target = entry(root, level, wanted.max(1)).ok_or(missing)?;
            level = root + (target & !IS_DIRECTORY) as u64;
        }
        Ok(each(root, level))
    }
}

/// Calls the function with each one, until it says to stop.
unsafe fn enumerate(module: u64, path: &[u64], mut callback: impl FnMut(&Label) -> Bool) -> Bool {
    match unsafe { children(module, path) } {
        Ok(found) => {
            // What is answered if it is the program that wants no more.
            let go_on = found.iter().all(|(label, _)| callback(label) != FALSE);
            go_on as Bool
        }
        Err(code) => fail(code),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceTypesW(
    module: u64,
    callback: extern "system" fn(u64, u64, u64) -> Bool,
    context: u64,
) -> Bool {
    unsafe { enumerate(module, &[], |kind| callback(module, kind.wide(), context)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceTypesA(
    module: u64,
    callback: extern "system" fn(u64, u64, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |kind: &Label| {
        let (_text, kind) = narrowed(kind);
        callback(module, kind, context)
    };
    unsafe { enumerate(module, &[], call) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceNamesW(
    module: u64,
    kind: u64,
    callback: extern "system" fn(u64, u64, u64, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |name: &Label| callback(module, kind, name.wide(), context);
    unsafe { enumerate(module, &[kind], call) }
}

/// The languages and options only choose where to look, and here there is only one place.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceNamesExW(
    module: u64,
    kind: u64,
    callback: extern "system" fn(u64, u64, u64, u64) -> Bool,
    context: u64,
    _flags: u32,
    _language: u16,
) -> Bool {
    unsafe { EnumResourceNamesW(module, kind, callback, context) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceNamesA(
    module: u64,
    kind: u64,
    callback: extern "system" fn(u64, u64, u64, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |name: &Label| {
        let (_text, name) = narrowed(name);
        callback(module, kind, name, context)
    };
    unsafe {
        let wanted = widened(kind);
        enumerate(module, &[wanted.wide()], call)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceLanguagesW(
    module: u64,
    kind: u64,
    name: u64,
    callback: extern "system" fn(u64, u64, u64, u16, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |language: &Label| callback(module, kind, name, language.wide() as u16, context);
    unsafe { enumerate(module, &[kind, name], call) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceLanguagesA(
    module: u64,
    kind: u64,
    name: u64,
    callback: extern "system" fn(u64, u64, u64, u16, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |language: &Label| callback(module, kind, name, language.wide() as u16, context);
    unsafe {
        let (wanted_kind, wanted_name) = (widened(kind), widened(name));
        enumerate(module, &[wanted_kind.wide(), wanted_name.wide()], call)
    }
}

/// A text from the resources. With size zero it leaves in `target` the address of the original,
/// which does not end in a null. They come in groups of sixteen.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadStringW(
    module: u64,
    id: u32,
    target: *mut u16,
    size: i32,
) -> i32 {
    const STRINGS: u64 = 6;
    let id = id as u16;
    unsafe {
        let group = FindResourceW(module, (id / 16 + 1) as u64, STRINGS);
        if group == 0 {
            return 0;
        }
        let mut at = LoadResource(module, group);
        for _ in 0..id % 16 {
            at += 2 + read::<u16>(at) as u64 * 2;
        }
        let length = read::<u16>(at) as usize;
        let text = (at + 2) as *const u16;
        if size == 0 {
            *target.cast::<*const u16>() = text;
            return length as i32;
        }
        let count = length.min(size.max(1) as usize - 1);
        target.copy_from_nonoverlapping(text, count);
        *target.add(count) = 0;
        count as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadStringA(module: u64, id: u32, target: *mut u8, size: i32) -> i32 {
    if size <= 0 {
        return 0;
    }
    let mut start: *const u16 = core::ptr::null();
    unsafe {
        let length = LoadStringW(module, id, (&raw mut start).cast(), 0);
        if length == 0 {
            return 0;
        }
        let text = core::slice::from_raw_parts(start, length as usize);
        let text = alloc::string::String::from_utf16_lossy(text);
        // Without splitting a character in half.
        let end = text.floor_char_boundary(size as usize - 1);
        crate::text::copy_text(&text.as_bytes()[..end], target, size as u32) as i32
    }
}

macro_rules! no_updates {
    ($($name:ident -> $result:ty;)*) => { $(
        /// Changing the resources of a program on disk is not possible yet.
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            fail(error::NOT_SUPPORTED) as $result
        }
    )* };
}

no_updates! {
    BeginUpdateResourceW -> u64;
    BeginUpdateResourceA -> u64;
    UpdateResourceW -> Bool;
    UpdateResourceA -> Bool;
    EndUpdateResourceW -> Bool;
    EndUpdateResourceA -> Bool;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindResourceExA(
    module: u64,
    kind: u64,
    name: u64,
    language: u16,
) -> u64 {
    unsafe {
        let (kind, name) = (widened(kind), widened(name));
        FindResourceExW(module, kind.wide(), name.wide(), language)
    }
}

/// Returns the address of the description: where it is and how big it is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindResourceExW(
    module: u64,
    kind: u64,
    name: u64,
    language: u16,
) -> u64 {
    let module = match module & !3 {
        0 => unsafe { GetModuleHandleW(core::ptr::null()) },
        module => module,
    };
    // The texts that are apart go before those inside.
    let apart = unsafe { satellites(module) };
    let mut failure = RESOURCE_DATA_NOT_FOUND;
    for module in apart.iter().map(|one| one.base).chain([module]) {
        match unsafe { look_up(module, kind.max(1), name.max(1), language) } {
            Ok(found) => return found,
            Err(code) => failure = code,
        }
    }
    fail(failure) as u64
}

/// In a single file.
unsafe fn look_up(module: u64, kind: u64, name: u64, language: u16) -> Result<u64, u32> {
    unsafe {
        let root = directory(module).ok_or(RESOURCE_DATA_NOT_FOUND)?;
        let mut level = root;
        for wanted in [kind, name] {
            let target = entry(root, level, wanted).ok_or(RESOURCE_NAME_NOT_FOUND)?;
            level = root + (target & !IS_DIRECTORY) as u64;
        }
        let target = in_language(level, language).ok_or(RESOURCE_LANG_NOT_FOUND)?;
        Ok(root + (target & !IS_DIRECTORY) as u64)
    }
}

/// Of the languages something is in, the requested one. If any will do, that of the user.
unsafe fn in_language(level: u64, wanted: u16) -> Option<u32> {
    const HEADER: u64 = 16;
    /// Neither the language nor the country, that of the user and that of the system.
    const ANY: [u16; 3] = [0, 0x400, 0x800];
    const ENGLISH: u16 = 0x409;
    let primary = |language: u16| language & 0x3FF;
    let count = unsafe { read::<u16>(level + 12) as u64 + read::<u16>(level + 14) as u64 };
    let entry = |index: u64| unsafe {
        let at = level + HEADER + index * 8;
        (read::<u32>(at) as u16, read::<u32>(at + 4))
    };
    let all = || (0..count).map(entry);
    let exact = |wanted: u16| all().find(|(language, _)| *language == wanted);
    // Without the country, or, if that one has no country either, that of any.
    let similar = |wanted: u16| {
        let same = move |(language, _): &(u16, u32)| primary(*language) == primary(wanted);
        exact(primary(wanted)).or_else(|| all().find(same))
    };
    let found = if !ANY.contains(&wanted) {
        let has_no_country = wanted == primary(wanted);
        exact(wanted)
            .or_else(|| exact(primary(wanted)))
            .or_else(|| has_no_country.then(|| similar(wanted)).flatten())
            .or_else(|| exact(0))
    } else if count == 1 {
        all().next()
    } else {
        exact(0)
            .or_else(|| {
                let mut wanted = crate::ui_languages::numbers().into_iter();
                wanted.find_map(|wanted| exact(wanted).or_else(|| similar(wanted)))
            })
            .or_else(|| exact(ENGLISH))
            .or_else(|| similar(ENGLISH))
            .or_else(|| all().next())
    };
    found.map(|(_, target)| target)
}

/// A file with the texts of another one in a language: `es-ES\\program.exe.mui`.
#[derive(Clone, Copy)]
struct Satellite {
    base: u64,
    size: u64,
}

/// The files that have their texts apart, with those that have been found of each one. The date goes
/// too, in case another one takes its place in memory.
static APART: Lock<Vec<(u64, u32, Vec<Satellite>)>> = Lock::new(Vec::new());

/// The date and the size of a loaded file.
unsafe fn date_and_size(module: u64) -> (u32, u64) {
    unsafe {
        let header = module + read::<u32>(module + 0x3C) as u64;
        (read(header + 8), read::<u32>(header + 24 + 56) as u64)
    }
}

/// Those of a file, in the order of the languages of the user. Only a file that says so has them.
unsafe fn satellites(module: u64) -> Vec<Satellite> {
    const MARK: [u16; 4] = [b'M' as u16, b'U' as u16, b'I' as u16, 0];
    unsafe {
        let mark = MARK.as_ptr() as u64;
        let is_apart = directory(module).is_some_and(|root| entry(root, root, mark).is_some());
        if !is_apart {
            return Vec::new();
        }
        let (date, _) = date_and_size(module);
        let known = |all: &Vec<(u64, u32, Vec<Satellite>)>| {
            let found = all.iter().find(|one| (one.0, one.1) == (module, date));
            found.map(|(.., satellites)| satellites.clone())
        };
        if let Some(known) = known(&APART.lock()) {
            return known;
        }
        // Loading looks up things of its own: without the lock.
        let found = load_satellites(module);
        let mut all = APART.lock();
        if known(&all).is_none() {
            all.push((module, date, found.clone()));
        }
        found
    }
}

unsafe fn load_satellites(module: u64) -> Vec<Satellite> {
    const LONGEST: usize = 1024;
    const NOT_FOUND: u32 = u32::MAX;
    let mut path = alloc::vec![0; LONGEST];
    unsafe {
        let size = GetModuleFileNameW(module, path.as_mut_ptr(), LONGEST as u32) as usize;
        path.truncate(size);
        let Some(end) = path.iter().rposition(|&unit| unit == b'\\' as u16) else {
            return Vec::new();
        };
        let (folder, file) = path.split_at(end + 1);
        let mut found = Vec::new();
        for language in crate::ui_languages::folders() {
            let mut path = folder.to_vec();
            path.extend(language.encode_utf16().chain([b'\\' as u16]));
            path.extend(file.iter().copied().chain(".mui\0".encode_utf16()));
            if GetFileAttributesW(path.as_ptr()) == NOT_FOUND {
                continue;
            }
            let base = LoadLibraryW(path.as_ptr());
            if base != 0 {
                let (_, size) = date_and_size(base);
                found.push(Satellite { base, size });
            }
        }
        found
    }
}

/// For `ntdll`: one of those files, or zero after the last one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindrostTextsOf(module: u64, index: u32) -> u64 {
    let all = unsafe { satellites(module) };
    all.get(index as usize).map_or(0, |one| one.base)
}

/// Unloads those of a module, or all of them. Whether there were any.
#[unsafe(no_mangle)]
pub extern "system" fn WindrostForgetTexts(module: u64) -> Bool {
    let mut old = Vec::new();
    let mut all = APART.lock();
    for index in (0..all.len()).rev() {
        if module == 0 || all[index].0 == module {
            old.push(all.swap_remove(index));
        }
    }
    drop(all);
    let loaded = old.iter().flat_map(|(.., satellites)| satellites);
    let mut count = 0;
    for one in loaded {
        crate::module::FreeLibrary(one.base);
        count += 1;
    }
    (count > 0) as Bool
}

/// What the address of a resource is counted from: its file, or that of its texts.
unsafe fn base_of(module: u64, resource: u64) -> u64 {
    let (_, size) = unsafe { date_and_size(module) };
    if (module..module + size).contains(&resource) {
        return module;
    }
    let all = APART.lock();
    let mut satellites = all.iter().flat_map(|(.., satellites)| satellites);
    let found = satellites.find(|one| (one.base..one.base + one.size).contains(&resource));
    found.map_or(module, |one| one.base)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindResourceW(module: u64, name: u64, kind: u64) -> u64 {
    unsafe { FindResourceExW(module, kind, name, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindResourceA(module: u64, name: u64, kind: u64) -> u64 {
    let convert = |text: u64| match text >> 16 {
        0 => None,
        _ => Some(unsafe { crate::text::to_wide(text as *const u8) }),
    };
    let (name_text, kind_text) = (convert(name), convert(kind));
    let choose = |text: &Option<alloc::vec::Vec<u16>>, number: u64| match text {
        Some(text) => crate::text::pointer(text) as u64,
        None => number,
    };
    unsafe {
        let (name, kind) = (choose(&name_text, name), choose(&kind_text, kind));
        FindResourceW(module, name, kind)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadResource(module: u64, resource: u64) -> u64 {
    if resource == 0 {
        fail(error::INVALID_HANDLE);
        return 0;
    }
    let module = match module & !3 {
        0 => unsafe { GetModuleHandleW(core::ptr::null()) },
        module => module,
    };
    unsafe { base_of(module, resource) + read::<u32>(resource) as u64 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SizeofResource(_: u64, resource: u64) -> u32 {
    if resource == 0 {
        fail(error::INVALID_HANDLE);
        return 0;
    }
    unsafe { read(resource + 4) }
}

#[unsafe(no_mangle)]
pub extern "system" fn LockResource(data: u64) -> u64 {
    data
}

#[unsafe(no_mangle)]
pub extern "system" fn FreeResource(_: u64) -> Bool {
    FALSE
}
