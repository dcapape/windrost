//! `oleacc.dll` of windrost: describing windows to screen readers (`IAccessible`). There are none, but
//! the objects are real: programs create the one of their window at startup, and some do not go on
//! without it.

#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

comun::runtime!();

mod names;
mod standard;

use alloc::collections::BTreeMap;
use comun::user::Lock;
use core::mem::transmute;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub use standard::CreateStdAccessibleObject;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

type Id = [u8; 16];

/// As it is written, with the first numbers reversed.
const fn id(whole: u128) -> Id {
    let b = whole.to_be_bytes();
    [
        b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15],
    ]
}

const UNKNOWN: Id = id(0x00000000_0000_0000_C000_000000000046);
const DISPATCH: Id = id(0x00020400_0000_0000_C000_000000000046);
const ENUMERATOR: Id = id(0x00020404_0000_0000_C000_000000000046);
const OLE_WINDOW: Id = id(0x00000114_0000_0000_C000_000000000046);
const ACCESSIBLE: Id = id(0x618736E0_3C3D_11CF_810C_00AA00389B71);

/// `VARIANT`, with only what is used here.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Variant {
    kind: u16,
    reserved: [u16; 3],
    value: u64,
    more: u64,
}

const EMPTY: u16 = 0;
const NUMBER: u16 = 3;
const OBJECT: u16 = 9;

impl Variant {
    const NONE: Self = Self {
        kind: EMPTY,
        reserved: [0; 3],
        value: 0,
        more: 0,
    };

    const fn number(value: i32) -> Self {
        Self {
            kind: NUMBER,
            value: value as u32 as u64,
            ..Self::NONE
        }
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SendMessageTimeoutW(
        window: u64,
        message: u32,
        first: u64,
        second: i64,
        flags: u32,
        time: u32,
        result: *mut i64,
    ) -> i64;
    fn WindowFromPoint(point: Point) -> u64;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    x: i32,
    y: i32,
}

// --- Any object ---

/// A function of a COM object, by its place in the table.
unsafe fn method(object: u64, index: usize) -> u64 {
    // SAFETY: the caller guarantees that it is an object.
    unsafe {
        let table = *ptr::with_exposed_provenance::<*const u64>(object as usize);
        *table.add(index)
    }
}

unsafe fn query(object: u64, interface: *const Id, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const Id, *mut u64) -> i32;
    // SAFETY: the caller guarantees it.
    unsafe { transmute::<u64, Query>(method(object, 0))(object, interface, target) }
}

unsafe fn add_reference(object: u64) {
    type Add = unsafe extern "system" fn(u64) -> u32;
    // SAFETY: the caller guarantees it.
    unsafe { transmute::<u64, Add>(method(object, 1))(object) };
}

unsafe fn release(object: u64) {
    type Release = unsafe extern "system" fn(u64) -> u32;
    // SAFETY: the caller guarantees it.
    unsafe { transmute::<u64, Release>(method(object, 2))(object) };
}

// --- From the window's program to the one that asks ---

/// The objects given in answer to `WM_GETOBJECT` that have not been picked up yet. No call leaves
/// the program, so only the program itself can pick them up.
static GIVEN: Lock<BTreeMap<u32, u64>> = Lock::new(BTreeMap::new());

/// The answer carries the number of the program, so that another one does not take it for its own.
fn ticket(number: u32) -> i64 {
    const NUMBERS: u32 = 0x7FFF_FFFF;
    // SAFETY: it has no requirements.
    let program = unsafe { GetCurrentProcessId() };
    ((program & NUMBERS) as i64) << 32 | number as i64
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LresultFromObject(
    _interface: *const Id,
    _wparam: u64,
    object: u64,
) -> i64 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if object == 0 {
        return E_INVALIDARG as i64;
    }
    // SAFETY: the caller guarantees it.
    unsafe { add_reference(object) };
    let number = NEXT.fetch_add(1, Relaxed);
    GIVEN.lock().insert(number, object);
    ticket(number)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ObjectFromLresult(
    answer: i64,
    interface: *const Id,
    _wparam: u64,
    target: *mut u64,
) -> i32 {
    if target.is_null() || interface.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    let number = answer as u32;
    if answer <= 0 || ticket(number) != answer {
        return E_FAIL;
    }
    let object = GIVEN.lock().remove(&number);
    let Some(object) = object else {
        return E_FAIL;
    };
    // SAFETY: the object had a reference of its own, which is released here.
    unsafe {
        let status = query(object, interface, target);
        release(object);
        status
    }
}

/// The one that the window gives or, if it gives none, the standard one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AccessibleObjectFromWindow(
    window: u64,
    which: u32,
    interface: *const Id,
    target: *mut u64,
) -> i32 {
    const GET_OBJECT: u32 = 0x3D;
    const ABORT_IF_HUNG: u32 = 2;
    const WAIT: u32 = 1000;
    if target.is_null() || interface.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        let mut answer = 0;
        let which_long = which as i32 as i64;
        let done = SendMessageTimeoutW(
            window,
            GET_OBJECT,
            0,
            which_long,
            ABORT_IF_HUNG,
            WAIT,
            &mut answer,
        );
        if done != 0 && answer > 0 && ObjectFromLresult(answer, interface, 0, target) >= 0 {
            return S_OK;
        }
        CreateStdAccessibleObject(window, which as i32, interface, target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AccessibleObjectFromPoint(
    point: Point,
    target: *mut u64,
    child: *mut Variant,
) -> i32 {
    if target.is_null() || child.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        (*target, *child) = (0, Variant::NONE);
        let window = WindowFromPoint(point);
        if window == 0 {
            return E_FAIL;
        }
        let status = AccessibleObjectFromWindow(window, 0, &ACCESSIBLE, target);
        if status >= 0 {
            *child = Variant::number(0);
        }
        status
    }
}

/// The one of a notification (`SetWinEventHook`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AccessibleObjectFromEvent(
    window: u64,
    which: u32,
    child: u32,
    target: *mut u64,
    found: *mut Variant,
) -> i32 {
    if target.is_null() || found.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *found = Variant::NONE;
        let status = AccessibleObjectFromWindow(window, which, &ACCESSIBLE, target);
        if status >= 0 {
            *found = Variant::number(child as i32);
        }
        status
    }
}

/// The window of an object: it is asked, and if it does not know, the one it is in.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowFromAccessibleObject(object: u64, target: *mut u64) -> i32 {
    type GetWindow = unsafe extern "system" fn(u64, *mut u64) -> i32;
    type GetParent = unsafe extern "system" fn(u64, *mut u64) -> i32;
    const GET_WINDOW: usize = 3;
    const GET_PARENT: usize = 7;
    /// In case the parents go round in circles.
    const DEEPEST: usize = 256;
    if object == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it, and each object obtained is released.
    unsafe {
        *target = 0;
        let mut current = object;
        add_reference(current);
        for _ in 0..DEEPEST {
            let mut place = 0;
            if query(current, &OLE_WINDOW, &mut place) >= 0 && place != 0 {
                let ask: GetWindow = transmute(method(place, GET_WINDOW));
                let status = ask(place, target);
                release(place);
                if status >= 0 && *target != 0 {
                    release(current);
                    return S_OK;
                }
            }
            let (mut above, mut parent) = (0, 0);
            let ask: GetParent = transmute(method(current, GET_PARENT));
            let status = ask(current, &mut above);
            release(current);
            if status != S_OK || above == 0 {
                return E_FAIL;
            }
            let status = query(above, &ACCESSIBLE, &mut parent);
            release(above);
            if status < 0 || parent == 0 {
                return E_FAIL;
            }
            current = parent;
        }
        release(current);
    }
    E_FAIL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AccessibleChildren(
    container: u64,
    start: i32,
    count: i32,
    target: *mut Variant,
    obtained: *mut i32,
) -> i32 {
    type Next = unsafe extern "system" fn(u64, u32, *mut Variant, *mut u32) -> i32;
    type Skip = unsafe extern "system" fn(u64, u32) -> i32;
    type Reset = unsafe extern "system" fn(u64) -> i32;
    type Count = unsafe extern "system" fn(u64, *mut i32) -> i32;
    type Child = unsafe extern "system" fn(u64, *const Variant, *mut u64) -> i32;
    if container == 0 || target.is_null() || obtained.is_null() || start < 0 || count < 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *obtained = 0;
        for at in 0..count as usize {
            target.add(at).write(Variant::NONE);
        }
        let mut list = 0;
        if query(container, &ENUMERATOR, &mut list) >= 0 && list != 0 {
            let mut done = 0;
            transmute::<u64, Reset>(method(list, 5))(list);
            if start > 0 {
                transmute::<u64, Skip>(method(list, 4))(list, start as u32);
            }
            let next: Next = transmute(method(list, 3));
            let status = next(list, count as u32, target, &mut done);
            release(list);
            *obtained = done as i32;
            return status;
        }
        let mut whole = 0;
        let status = transmute::<u64, Count>(method(container, 8))(container, &mut whole);
        if status < 0 {
            return status;
        }
        let wanted = count.min(whole.saturating_sub(start)).max(0);
        for at in 0..wanted {
            // The first one is 1: zero is the object itself.
            let which = Variant::number(start + at + 1);
            let mut child = 0;
            let ask: Child = transmute(method(container, 9));
            let has_object = ask(container, &which, &mut child) == S_OK && child != 0;
            target.add(at as usize).write(match has_object {
                true => Variant {
                    kind: OBJECT,
                    value: child,
                    ..Variant::NONE
                },
                // It is part of the container, which answers for it.
                false => which,
            });
        }
        *obtained = wanted;
        if wanted == count { S_OK } else { S_FALSE }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOleaccVersionInfo(version: *mut u32, build: *mut u32) {
    // SAFETY: the caller guarantees it.
    unsafe { (*version, *build) = (0x0007_0000, 0) };
}

/// Drawing a class of its own like one of the standard ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateStdAccessibleProxyW(
    window: u64,
    _class: u64,
    which: i32,
    interface: *const Id,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { CreateStdAccessibleObject(window, which, interface, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateStdAccessibleProxyA(
    window: u64,
    class: u64,
    which: i32,
    interface: *const Id,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { CreateStdAccessibleProxyW(window, class, which, interface, target) }
}

/// Telling Windows that a screen reader is running, or that it has understood a touch.
#[unsafe(no_mangle)]
pub extern "system" fn AccSetRunningUtilityState(_window: u64, _mask: u32, _state: u32) -> i32 {
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub extern "system" fn AccNotifyTouchInteraction(_app: u64, _target: u64, _point: Point) -> i32 {
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_oleacc(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
