//! What an `IMoniker` knows about another: what they have in common, how to get from one to the
//! other and what undoes it.

use crate::composite::{CreateAntiMoniker, CreateGenericComposite, parts, system_kind};
use crate::moniker::{Kind, Name, is_anti, same, text};
use crate::object::{method, release};
use crate::rest::{MonikerCommonPrefixWith, MonikerRelativePathTo};
use crate::{CoTaskMemFree, E_INVALIDARG, S_OK};
use alloc::vec::Vec;

const BACKSLASH: u16 = b'\\' as u16;
/// `MKSYS_FILEMONIKER`.
const FILE: u32 = 2;
const IS_OTHER: i32 = 0x0004_01E5;
const NO_INVERSE: i32 = 0x8004_01EC_u32 as i32;

/// The path of another name, if it is a file one.
unsafe fn path_of(name: u64) -> Option<Vec<u16>> {
    type Show = unsafe extern "system" fn(u64, u64, u64, *mut *mut u16) -> i32;
    const SHOW: usize = 20;
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut shown = core::ptr::null_mut();
        if system_kind(name) != FILE || method::<Show>(name, SHOW)(name, 0, 0, &mut shown) != S_OK {
            return None;
        }
        let path = text(shown);
        CoTaskMemFree(shown.cast());
        Some(path)
    }
}

/// The pieces of two paths and how many from the beginning are equal.
fn compared<'a>(one: &'a [u16], other: &'a [u16]) -> ([Vec<&'a [u16]>; 2], usize) {
    let split = |path: &'a [u16]| -> Vec<&'a [u16]> {
        let path = path.strip_suffix(&[BACKSLASH]).unwrap_or(path);
        path.split(|&unit| unit == BACKSLASH).collect()
    };
    let (one, other) = (split(one), split(other));
    let pairs = one.iter().zip(&other);
    let mut shared = pairs.take_while(|(one, other)| same(one, other)).count();
    // Two network paths that only share the slashes share nothing.
    if one[..shared].iter().all(|part| part.is_empty()) {
        shared = 0;
    }
    ([one, other], shared)
}

/// What they share. Says whether it is one of the two whole.
pub unsafe extern "system" fn common(this: u64, other: u64, target: *mut u64) -> i32 {
    const NO_PREFIX: i32 = 0x8004_01EE_u32 as i32;
    const IS_THIS: i32 = 0x0004_01E4;
    const IS_BOTH: i32 = 0x0004_01E6;
    if other == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it, here and in the others.
    unsafe {
        let (Some(own), Some(path)) = (path_of(this), path_of(other)) else {
            return MonikerCommonPrefixWith(this, other, target);
        };
        *target = 0;
        let ([one, two], shared) = compared(&own, &path);
        if shared == 0 {
            return NO_PREFIX;
        }
        let mut path = one[..shared].join(&BACKSLASH);
        if path.ends_with(&[b':' as u16]) {
            path.push(BACKSLASH);
        }
        *target = Name::create(Kind::File, path);
        match (shared == one.len(), shared == two.len()) {
            (true, true) => IS_BOTH,
            (true, false) => IS_THIS,
            (false, true) => IS_OTHER,
            (false, false) => S_OK,
        }
    }
}

/// What has to be added to this one to get to the other. From one file to another it is another
/// path, which starts by going up through what they do not share, and if they share nothing it is
/// the whole other one.
pub unsafe extern "system" fn relative(this: u64, other: u64, target: *mut u64) -> i32 {
    if other == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let (Some(own), Some(path)) = (path_of(this), path_of(other)) else {
            return MonikerRelativePathTo(this, other, target, 0);
        };
        let ([one, two], shared) = compared(&own, &path);
        if shared == 0 {
            *target = Name::create(Kind::File, path);
            return IS_OTHER;
        }
        let up: &[u16] = &[b'.' as u16; 2];
        let mut way = alloc::vec![up; one.len() - shared];
        way.extend_from_slice(&two[shared..]);
        *target = Name::create(Kind::File, way.join(&BACKSLASH));
    }
    S_OK
}

/// What cancels it when put behind.
pub unsafe extern "system" fn inverse(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        match is_anti(this) {
            true => NO_INVERSE,
            false => CreateAntiMoniker(target),
        }
    }
}

/// That of one made of several: those of its parts, starting with the last.
pub unsafe extern "system" fn whole_inverse(this: u64, target: *mut u64) -> i32 {
    type Inverse = unsafe extern "system" fn(u64, *mut u64) -> i32;
    const INVERSE: usize = 17;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut whole = 0;
        for &part in parts(&this).iter().rev() {
            let (mut back, mut joined) = (0, 0);
            let mut status = method::<Inverse>(part, INVERSE)(part, &mut back);
            if status >= 0 && whole != 0 {
                status = CreateGenericComposite(whole, back, &mut joined);
                release(back);
                back = joined;
            }
            release(whole);
            if status < 0 {
                return status;
            }
            whole = back;
        }
        *target = whole;
    }
    S_OK
}
