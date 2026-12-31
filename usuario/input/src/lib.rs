//! `input.dll` of windrost: which keyboards can be typed with. In Windows it also handles the input
//! methods of other languages, which are not here: only the keyboards count.
//!
//! A keyboard is written as its language and its layout, such as `0C0A:0000040A`, and several go
//! with `;` in between.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

use comun::keyboard::{Chosen, usual_language};
use core::ptr;

comun::runtime!();

type Bool = i32;
const FALSE: Bool = 0;

#[link(name = "user32")]
unsafe extern "system" {
    fn MiosGetKeyboards(target: *mut Chosen, count: u32, used: *mut u32) -> u32;
    fn MiosSetKeyboards(all: *const Chosen, count: u32, used: u32) -> Bool;
    fn MiosListKeyboards(target: *mut Described, count: u32) -> u32;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_input(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// What `user32` says of each layout there is.
#[repr(C)]
#[derive(Clone, Copy)]
struct Described {
    id: u32,
    handle: u32,
    title: [u16; 96],
    english: [u16; 96],
}

const MOST: usize = 32;

/// Those that can be typed with. It has no memory of its own.
struct Keyboards {
    all: [Chosen; MOST],
    count: usize,
    used: Chosen,
}

impl Keyboards {
    fn get() -> Self {
        let mut all = [Chosen::default(); MOST];
        let mut used = 0;
        // SAFETY: it says how many fit.
        let count = unsafe { MiosGetKeyboards(all.as_mut_ptr(), MOST as u32, &mut used) };
        Self {
            count: (count as usize).min(MOST),
            used: all[used as usize % MOST],
            all,
        }
    }

    fn all(&self) -> &[Chosen] {
        &self.all[..self.count]
    }

    /// Where there is one with that language and that layout.
    fn find(&self, wanted: &Chosen) -> Option<usize> {
        let is_it = |one: &Chosen| (one.id, one.language()) == (wanted.id, wanted.language());
        self.all().iter().position(is_it)
    }

    fn remove(&mut self, at: usize) {
        self.all.copy_within(at + 1..self.count, at);
        self.count -= 1;
    }

    fn insert(&mut self, at: usize, one: Chosen) -> bool {
        if self.count == MOST {
            return false;
        }
        self.all.copy_within(at..self.count, at + 1);
        self.all[at] = one;
        self.count += 1;
        true
    }

    /// The one in use stays, if it is still there.
    fn set(&self) -> bool {
        let used = self.find(&self.used).unwrap_or(0);
        // SAFETY: that many are given.
        unsafe { MiosSetKeyboards(self.all.as_ptr(), self.count as u32, used as u32) != FALSE }
    }
}

/// The number of some digits in base 16, with `0x` in front or without it.
fn number(units: &[u16]) -> Option<u32> {
    let is_prefixed =
        matches!(units, [zero, x, ..] if *zero == b'0' as u16 && *x | 0x20 == b'x' as u16);
    let units = if is_prefixed { &units[2..] } else { units };
    if !(1..=8).contains(&units.len()) {
        return None;
    }
    units.iter().try_fold(0, |all, &unit| {
        let digit = char::from_u32(unit as u32)?.to_digit(16)?;
        Some(all << 4 | digit)
    })
}

/// Gives each keyboard of a list. Those that are not one, such as an input method, are `None`.
unsafe fn each(list: *const u16, mut action: impl FnMut(Option<Chosen>) -> bool) -> bool {
    if list.is_null() {
        return false;
    }
    // SAFETY: the caller gives a text that ends in a null.
    let size = (0..)
        .take_while(|&at| unsafe { *list.add(at) } != 0)
        .count();
    let list = unsafe { core::slice::from_raw_parts(list, size) };
    let mut parts = list
        .split(|&unit| unit == b';' as u16)
        .filter(|part| !part.is_empty());
    parts.all(|part| {
        let mut halves = part.splitn(2, |&unit| unit == b':' as u16);
        let language = halves.next().and_then(number);
        let id = halves.next().and_then(number);
        let chosen = language.zip(id).map(|(language, id)| Chosen {
            id,
            handle: match language & 0xFFFF {
                0 => usual_language(id) as u32,
                language => language,
            },
            is_temporary: 0,
        });
        action(chosen)
    })
}

/// Adds keyboards or removes them. The last one cannot be removed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InstallLayoutOrTip(list: *const u16, flags: u32) -> Bool {
    const REMOVE: u32 = 0x01;
    const CLEAN: u32 = 0x40;
    let mut keyboards = Keyboards::get();
    if flags & CLEAN != 0 {
        keyboards.count = 0;
    }
    // SAFETY: the caller guarantees it.
    let is_done = unsafe {
        each(list, |one| {
            let Some(one) = one else { return false };
            match keyboards.find(&one) {
                Some(at) if flags & REMOVE != 0 => {
                    keyboards.remove(at);
                    true
                }
                None if flags & REMOVE != 0 => true,
                // One that a program added becomes one of the usual ones.
                Some(at) => {
                    keyboards.all[at].is_temporary = 0;
                    true
                }
                None => keyboards.insert(keyboards.count, one),
            }
        })
    };
    (is_done && keyboards.count > 0 && keyboards.set()) as Bool
}

/// It goes first, and is the one in use.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDefaultLayoutOrTip(one: *const u16, flags: u32) -> Bool {
    const NOT_NOW: u32 = 1;
    let mut keyboards = Keyboards::get();
    // SAFETY: the caller guarantees it.
    let is_done = unsafe {
        each(one, |one| {
            let Some(at) = one.and_then(|one| keyboards.find(&one)) else {
                return false;
            };
            let one = keyboards.all[at];
            keyboards.remove(at);
            keyboards.insert(0, one);
            if flags & NOT_NOW == 0 {
                keyboards.used = one;
            }
            true
        })
    };
    (is_done && keyboards.set()) as Bool
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

const NO_GUID: Guid = Guid(0, 0, 0, [0; 8]);
/// `GUID_TFCAT_TIP_KEYBOARD`
const KEYBOARDS: Guid = Guid(
    0x3474_5C63,
    0xB2F0,
    0x4784,
    [0x8B, 0x67, 0x5E, 0x12, 0xC8, 0x70, 0x1A, 0x31],
);

const PATH: usize = 260;
const DEFAULT: u32 = 1;

/// `LAYOUTORTIPPROFILE`
#[repr(C)]
pub struct Profile {
    kind: u32,
    language: u16,
    class: Guid,
    profile: Guid,
    category: Guid,
    substitute: u32,
    flags: u32,
    id: [u16; PATH],
}

/// `LAYOUTORTIP`
#[repr(C)]
pub struct Offered {
    flags: u32,
    id: [u16; PATH],
    name: [u16; PATH],
}

/// How a keyboard is written.
fn written(language: u16, id: u32) -> [u16; PATH] {
    let digit = |value: u32, at: u32| {
        let digit = char::from_digit(value >> (at * 4) & 0xF, 16).unwrap_or('0');
        digit.to_ascii_uppercase() as u16
    };
    let mut text = [0; PATH];
    for at in 0..4 {
        text[at] = digit(language as u32, 3 - at as u32);
    }
    text[4] = b':' as u16;
    for at in 0..8 {
        text[5 + at] = digit(id, 7 - at as u32);
    }
    text
}

/// Those that can be typed with. Without room it says how many there are.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumEnabledLayoutOrTip(
    _user: *const u16,
    _system: *const u16,
    _software: *const u16,
    target: *mut Profile,
    count: u32,
) -> u32 {
    const KEYBOARD: u32 = 2;
    let keyboards = Keyboards::get();
    if target.is_null() {
        return keyboards.count as u32;
    }
    let given = keyboards.all().iter().take(count as usize).enumerate();
    let given = given.map(|(at, one)| {
        let profile = Profile {
            kind: KEYBOARD,
            language: one.language(),
            class: NO_GUID,
            profile: NO_GUID,
            category: KEYBOARDS,
            substitute: 0,
            flags: if at == 0 { DEFAULT } else { 0 },
            id: written(one.language(), one.id),
        };
        // SAFETY: that many fit.
        unsafe { target.add(at).write(profile) };
    });
    given.count() as u32
}

/// Those that are usual with a language.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumLayoutOrTipForSetup(
    language: u16,
    target: *mut Offered,
    count: u32,
    _flags: u32,
) -> u32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcessHeap() -> u64;
        fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut Described;
        fn HeapFree(heap: u64, flags: u32, block: *mut Described) -> Bool;
    }
    let mut found = 0;
    // SAFETY: there is room for as many as it says there are.
    unsafe {
        let all = MiosListKeyboards(ptr::null_mut(), 0);
        let block = HeapAlloc(GetProcessHeap(), 0, all as usize * size_of::<Described>());
        if block.is_null() {
            return 0;
        }
        let all = MiosListKeyboards(block, all).min(all) as usize;
        for one in core::slice::from_raw_parts(block, all) {
            if usual_language(language as u32) != one.handle as u16 {
                continue;
            }
            if !target.is_null() {
                if found == count {
                    break;
                }
                let mut name = [0; PATH];
                name[..one.title.len()].copy_from_slice(&one.title);
                target.add(found as usize).write(Offered {
                    // The plain one is that of the language.
                    flags: if one.id >> 16 == 0 { DEFAULT } else { 0 },
                    id: written(language, one.id),
                    name,
                });
            }
            found += 1;
        }
        HeapFree(GetProcessHeap(), 0, block);
    }
    found
}
