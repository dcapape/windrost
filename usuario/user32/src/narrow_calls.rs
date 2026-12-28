//! Functions ending in `A` that only convert the texts and call the others.

use crate::class::{ClassEx, GetClassInfoExW, GetClassInfoW, ShortClass, long_as};
use crate::desktop::wide_name;
use crate::input;
use crate::menu::{self, ItemInfo};
use crate::message::{SendMessageA, SendMessageTimeoutW, SendNotifyMessageW};
use crate::native::*;
use crate::text::{give_narrow, wide};
use crate::window::{self, GetPropW, RemovePropW, SetPropW};
use crate::{Bool, FALSE, clipboard, icon, message_box, system};
use alloc::vec::Vec;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassInfoExA(
    instance: u64,
    name: u64,
    target: *mut ClassEx,
) -> Bool {
    unsafe {
        let (_text, wide) = wide_name(name);
        let found = GetClassInfoExW(instance, wide, target);
        if found != FALSE {
            (*target).name = name;
        }
        found
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassInfoA(
    instance: u64,
    name: u64,
    target: *mut ShortClass,
) -> Bool {
    unsafe {
        let (_text, wide) = wide_name(name);
        let found = GetClassInfoW(instance, wide, target);
        if found != FALSE {
            (*target).name = name;
        }
        found
    }
}

/// The same as those ending in `W`: the texts do not come out through here.
macro_rules! class_longs {
    ($($get:ident, $set:ident, $type:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $get(window: u64, index: i32) -> $type {
            long_as(window, index, None) as $type
        }

        #[unsafe(no_mangle)]
        pub extern "system" fn $set(window: u64, index: i32, new: $type) -> $type {
            long_as(window, index, Some(new as u64)) as $type
        }
    )* };
}

class_longs! {
    GetClassLongPtrA, SetClassLongPtrA, u64;
    GetClassLongA, SetClassLongA, u32;
    GetClassWord, SetClassWord, u16;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RealGetWindowClassW(window: u64, target: *mut u16, size: u32) -> u32 {
    unsafe { crate::class::GetClassNameW(window, target, size as i32) as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RealGetWindowClassA(window: u64, target: *mut u8, size: u32) -> u32 {
    unsafe { crate::class::GetClassNameA(window, target, size as i32) as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPropA(window: u64, name: u64) -> u64 {
    unsafe {
        let (_text, name) = wide_name(name);
        GetPropW(window, name)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetPropA(window: u64, name: u64, value: u64) -> Bool {
    unsafe {
        let (_text, name) = wide_name(name);
        SetPropW(window, name, value)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemovePropA(window: u64, name: u64) -> u64 {
    unsafe {
        let (_text, name) = wide_name(name);
        RemovePropW(window, name)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindWindowExA(
    parent: u64,
    after: u64,
    class: u64,
    title: *const u8,
) -> u64 {
    unsafe {
        let (_text, class) = wide_name(class);
        let title_text = wide(title);
        let title = match title.is_null() {
            true => core::ptr::null(),
            false => title_text.as_ptr(),
        };
        window::FindWindowExW(parent, after, class, title)
    }
}

/// The usual messages that carry texts are converted by `SendMessageA`; here it only waits if the
/// window belongs to another thread, and those do not carry them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageTimeoutA(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    flags: u32,
    ms: u32,
    result: *mut u64,
) -> u64 {
    let is_own = window::with(window, |window| window.thread) == Some(thread_id());
    if !is_own {
        return unsafe { SendMessageTimeoutW(window, message, wparam, lparam, flags, ms, result) };
    }
    let answer = SendMessageA(window, message, wparam, lparam);
    // SAFETY: the caller guarantees it.
    if let Some(result) = unsafe { result.as_mut() } {
        *result = answer;
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SendNotifyMessageA(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> Bool {
    SendNotifyMessageW(window, message, wparam, lparam)
}

// Recursos.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadAcceleratorsA(module: u64, name: u64) -> u64 {
    unsafe {
        let (_text, name) = wide_name(name);
        menu::LoadAcceleratorsW(module, name)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadMenuA(module: u64, name: u64) -> u64 {
    unsafe {
        let (_text, name) = wide_name(name);
        menu::LoadMenuW(module, name)
    }
}

/// The texts of a resource are always wide.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadMenuIndirectA(template: *const u8) -> u64 {
    unsafe { menu::LoadMenuIndirectW(template) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadBitmapA(module: u64, name: u64) -> u64 {
    unsafe {
        let (_text, name) = wide_name(name);
        icon::LoadBitmapW(module, name)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadCursorFromFileW(name: *const u16) -> u64 {
    const CURSOR: u32 = 2;
    const FROM_FILE_AT_USUAL_SIZE: u32 = 0x50;
    unsafe { icon::LoadImageW(0, name as u64, CURSOR, 0, 0, FROM_FILE_AT_USUAL_SIZE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadCursorFromFileA(name: *const u8) -> u64 {
    unsafe { LoadCursorFromFileW(wide(name).as_ptr()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyAcceleratorTableA(
    table: u64,
    target: *mut menu::Accelerator,
    count: i32,
) -> i32 {
    unsafe { menu::CopyAcceleratorTableW(table, target, count) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAcceleratorTableA(
    source: *const menu::Accelerator,
    count: i32,
) -> u64 {
    unsafe { menu::CreateAcceleratorTableW(source, count) }
}

// Menus.

/// The text of an item, if what is given is a text.
unsafe fn item_text(flags: u32, text: u64) -> (Vec<u16>, u64) {
    /// A bitmap, one drawn by the program or a separator.
    const NOT_TEXT: u32 = 0x4 | 0x100 | 0x800;
    if flags & NOT_TEXT != 0 || text == 0 {
        return (Vec::new(), text);
    }
    let text = unsafe { wide(text as *const u8) };
    let address = text.as_ptr() as u64;
    (text, address)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InsertMenuA(
    menu: u64,
    before: u32,
    flags: u32,
    id: u64,
    text: u64,
) -> Bool {
    unsafe {
        let (_text, text) = item_text(flags, text);
        menu::InsertMenuW(menu, before, flags, id, text)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ModifyMenuA(
    menu: u64,
    item: u32,
    flags: u32,
    id: u64,
    text: u64,
) -> Bool {
    unsafe {
        let (_text, text) = item_text(flags, text);
        menu::ModifyMenuW(menu, item, flags, id, text)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuStringA(
    menu: u64,
    item: u32,
    target: *mut u8,
    capacity: i32,
    flags: u32,
) -> i32 {
    unsafe {
        let none = core::ptr::null_mut();
        let length = menu::GetMenuStringW(menu, item, none, 0, flags);
        let mut text = alloc::vec![0u16; length as usize + 1];
        let room = text.len() as i32;
        let count = menu::GetMenuStringW(menu, item, text.as_mut_ptr(), room, flags);
        let text = &text[..count.max(0) as usize];
        match target.is_null() || capacity == 0 {
            true => alloc::string::String::from_utf16_lossy(text).len() as i32,
            false => give_narrow(text, target, capacity),
        }
    }
}

/// A `MENUITEMINFOA`, which has the same size, with its text converted if it carries one.
unsafe fn widened(info: *const ItemInfo) -> (ItemInfo, Vec<u16>) {
    unsafe {
        let mut info = info.read_unaligned();
        let text = match info.carries_text() {
            true => wide(info.text as *const u8),
            false => Vec::new(),
        };
        if !text.is_empty() {
            info.text = text.as_ptr() as u64;
        }
        (info, text)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InsertMenuItemA(
    menu: u64,
    before: u32,
    by_position: Bool,
    info: *const ItemInfo,
) -> Bool {
    unsafe {
        let (info, _text) = widened(info);
        menu::InsertMenuItemW(menu, before, by_position, &info)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetMenuItemInfoA(
    menu: u64,
    item: u32,
    by_position: Bool,
    info: *const ItemInfo,
) -> Bool {
    unsafe {
        let (info, _text) = widened(info);
        menu::SetMenuItemInfoW(menu, item, by_position, &info)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuItemInfoA(
    menu: u64,
    item: u32,
    by_position: Bool,
    info: *mut ItemInfo,
) -> Bool {
    unsafe {
        let (target, room) = ((*info).text, (*info).count);
        let mut text = [0u16; 512];
        if target != 0 {
            ((*info).text, (*info).count) = (text.as_mut_ptr() as u64, text.len() as u32);
        }
        let done = menu::GetMenuItemInfoW(menu, item, by_position, info);
        (*info).text = target;
        if target != 0 {
            let length = text.iter().position(|&unit| unit == 0).unwrap_or(0);
            let count = match (*info).asks_text() {
                true => give_narrow(&text[..length], target as *mut u8, room as i32) as u32,
                false => room,
            };
            (*info).count = count;
        }
        done
    }
}

// Teclado.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyNameTextA(lparam: i32, target: *mut u8, size: i32) -> i32 {
    let mut name = [0u16; 64];
    unsafe {
        let count = input::GetKeyNameTextW(lparam, name.as_mut_ptr(), 64);
        give_narrow(&name[..count as usize], target, size)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyExA(code: u32, kind: u32, _: u64) -> u32 {
    input::MapVirtualKeyW(code, kind)
}

/// A byte is only a letter if it is ASCII: the system code page is UTF-8.
#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanA(letter: u8) -> i16 {
    match letter.is_ascii() {
        true => input::VkKeyScanW(letter as u16),
        false => -1,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanExA(letter: u8, _: u64) -> i16 {
    VkKeyScanA(letter)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToAsciiEx(
    key: u32,
    scan: u32,
    state: *const [u8; 256],
    target: *mut u16,
    flags: u32,
    _: u64,
) -> i32 {
    unsafe { input::ToAscii(key, scan, state, target, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardLayoutNameA(target: *mut [u8; 9]) -> Bool {
    let mut name = [0u16; 9];
    unsafe {
        let done = input::GetKeyboardLayoutNameW(name.as_mut_ptr());
        *target = name.map(|unit| unit as u8);
        done
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadKeyboardLayoutA(name: *const u8, flags: u32) -> u64 {
    unsafe { crate::other::LoadKeyboardLayoutW(wide(name).as_ptr(), flags) }
}

// The rest.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClipboardFormatNameA(
    format: u32,
    target: *mut u8,
    size: i32,
) -> i32 {
    let mut name = [0u16; 256];
    unsafe {
        let count = clipboard::GetClipboardFormatNameW(format, name.as_mut_ptr(), 256);
        give_narrow(&name[..count as usize], target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxExA(
    owner: u64,
    text: *const u8,
    title: *const u8,
    kind: u32,
    _: u16,
) -> i32 {
    unsafe { message_box::MessageBoxA(owner, text, title, kind) }
}

/// `MSGBOXPARAMSW`.
#[repr(C)]
pub struct BoxParameters {
    size: u32,
    owner: u64,
    instance: u64,
    text: u64,
    title: u64,
    style: u32,
    icon: u64,
    help: u64,
    callback: u64,
    language: u32,
}

/// A text that can also be the number of one of the resources.
unsafe fn resource_text(instance: u64, text: u64) -> Option<Vec<u16>> {
    if text == 0 || !crate::text::is_number(text) {
        return None;
    }
    let mut found = alloc::vec![0u16; 1024];
    unsafe { crate::text::LoadStringW(instance, text as u32, found.as_mut_ptr(), 1024) };
    Some(found)
}

/// Without its own icon or a help button.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxIndirectW(parameters: *const BoxParameters) -> i32 {
    unsafe {
        let given = &*parameters;
        let texts = [given.text, given.title].map(|text| resource_text(given.instance, text));
        let start = |own: &Option<Vec<u16>>, given: u64| match own {
            Some(own) => own.as_ptr(),
            None => given as *const u16,
        };
        let (text, title) = (start(&texts[0], given.text), start(&texts[1], given.title));
        message_box::MessageBoxW(given.owner, text, title, given.style)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxIndirectA(parameters: *const BoxParameters) -> i32 {
    unsafe {
        let mut given = parameters.read_unaligned();
        let (_text, text) = wide_name(given.text);
        let (_title, title) = wide_name(given.title);
        (given.text, given.title) = (text, title);
        MessageBoxIndirectW(&given)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn ChangeDisplaySettingsA(mode: u64, flags: u32) -> i32 {
    system::ChangeDisplaySettingsW(mode, flags)
}

#[unsafe(no_mangle)]
pub extern "system" fn ChangeDisplaySettingsExA(
    device: u64,
    mode: u64,
    window: u64,
    flags: u32,
    parameter: u64,
) -> i32 {
    system::ChangeDisplaySettingsExW(device, mode, window, flags, parameter)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsExA(
    device: u64,
    mode: u32,
    target: *mut u8,
    _: u32,
) -> Bool {
    unsafe { system::EnumDisplaySettingsA(device, mode, target) }
}
