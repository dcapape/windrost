//! `oleacc`: what a window says about itself to whoever reads the screen.

use crate::{check, read, wide};
use std::ptr::null_mut;

#[link(name = "oleacc", kind = "raw-dylib")]
unsafe extern "system" {
    fn AccessibleObjectFromWindow(
        window: u64,
        which: u32,
        id: *const [u8; 16],
        target: *mut u64,
    ) -> i32;
    fn WindowFromAccessibleObject(object: u64, target: *mut u64) -> i32;
    fn GetRoleTextW(role: u32, target: *mut u16, size: u32) -> u32;
    fn LresultFromObject(id: *const [u8; 16], which: u64, object: u64) -> i64;
    fn ObjectFromLresult(result: i64, id: *const [u8; 16], which: u64, target: *mut u64) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        menu: u64,
        instance: u64,
        parameter: u64,
    ) -> u64;
    fn DestroyWindow(window: u64) -> i32;
}

#[link(name = "combase", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: u64, kind: u32) -> i32;
}

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SysFreeString(text: *mut u16);
}

/// `IID_IAccessible`.
const ACCESSIBLE: [u8; 16] = [
    0xE0, 0x36, 0x87, 0x61, 0x3D, 0x3C, 0xCF, 0x11, 0x81, 0x0C, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

/// `VARIANT`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Variant {
    kind: u64,
    value: u64,
    rest: u64,
}

/// The object itself, and not one of its children.
const ITSELF: Variant = Variant {
    kind: 3,
    value: 0,
    rest: 0,
};

unsafe fn method(object: u64, index: usize) -> u64 {
    unsafe { *(*(object as *const *const u64)).add(index) }
}

unsafe fn release(object: u64) {
    type Release = unsafe extern "system" fn(u64) -> u32;
    unsafe { std::mem::transmute::<u64, Release>(method(object, 2))(object) };
}

pub unsafe fn run() {
    const WINDOW: u32 = 0;
    const CLIENT: u32 = 0xFFFF_FFFC;
    const PUSH_BUTTON: u64 = 43;
    type Name = unsafe extern "system" fn(u64, Variant, *mut *mut u16) -> i32;
    type Role = unsafe extern "system" fn(u64, Variant, *mut Variant) -> i32;
    unsafe {
        CoInitializeEx(0, 2);
        let (class, title) = (wide("BUTTON"), wide("Aceptar"));
        let button = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            80,
            24,
            0,
            0,
            0,
            0,
        );
        for (what, which) in [("ventana", WINDOW), ("interior", CLIENT)] {
            let mut object = 0;
            let status = AccessibleObjectFromWindow(button, which, &ACCESSIBLE, &mut object);
            check(what, (status, object != 0), (0, true));
            if object == 0 {
                continue;
            }
            let mut name = null_mut();
            let get: Name = std::mem::transmute(method(object, 10));
            get(object, ITSELF, &mut name);
            check("su nombre", read(name), "Aceptar".into());
            SysFreeString(name);
            let mut owner = 0;
            WindowFromAccessibleObject(object, &mut owner);
            check("de quién es", owner, button);
            if which == CLIENT {
                let mut role = ITSELF;
                let get: Role = std::mem::transmute(method(object, 13));
                get(object, ITSELF, &mut role);
                check("qué es", role.value as u32 as u64, PUSH_BUTTON);
                // As a window gives it when it is asked with a message.
                let result = LresultFromObject(&ACCESSIBLE, 0, object);
                let mut same = 0;
                let status = ObjectFromLresult(result, &ACCESSIBLE, 0, &mut same);
                check("por mensaje", (status, same != 0), (0, true));
                if same != 0 {
                    release(same);
                }
            }
            release(object);
        }
        let mut text = [0; 64];
        let size = GetRoleTextW(PUSH_BUTTON as u32, text.as_mut_ptr(), 64);
        check("cómo se llama", size > 0 && text[0] != 0, true);
        DestroyWindow(button);
    }
}
