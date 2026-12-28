//! What is called from each DLL. It is looked up at run time because Rust does not come with the
//! import library of `shlwapi`.

#![allow(non_snake_case)]

use crate::lazy::lazy;

pub type Guid = [u8; 16];

lazy! { c"shlwapi.dll":
    fn AssocQueryStringW(flags: u32, kind: u32, name: *const u16, extra: *const u16, target: *mut u16, size: *mut u32) -> i32;
    fn ColorAdjustLuma(color: u32, amount: i32, scale: i32) -> u32;
    fn ColorHLSToRGB(hue: u16, luminance: u16, saturation: u16) -> u32;
    fn ColorRGBToHLS(color: u32, hue: *mut u16, luminance: *mut u16, saturation: *mut u16);
    fn PathAddExtensionW(path: *mut u16, extension: *const u16) -> i32;
    fn PathAppendW(path: *mut u16, more: *const u16) -> i32;
    fn PathCombineW(target: *mut u16, folder: *const u16, file: *const u16) -> *mut u16;
    fn PathCompactPathExW(target: *mut u16, path: *const u16, size: u32, flags: u32) -> i32;
    fn PathCreateFromUrlAlloc(url: *const u16, target: *mut *mut u16, reserved: u32) -> i32;
    fn PathFileExistsW(path: *const u16) -> i32;
    fn PathFindExtensionW(path: *const u16) -> *const u16;
    fn PathFindFileNameW(path: *const u16) -> *const u16;
    fn PathGetDriveNumberW(path: *const u16) -> i32;
    fn PathIsDirectoryW(path: *const u16) -> i32;
    fn PathIsRelativeW(path: *const u16) -> i32;
    fn PathMatchSpecW(path: *const u16, pattern: *const u16) -> i32;
    fn PathRemoveExtensionW(path: *mut u16);
    fn PathRemoveFileSpecW(path: *mut u16) -> i32;
    fn PathStripPathW(path: *mut u16);
    fn SHCreateMemStream(data: *const u8, size: u32) -> u64;
    fn StrCmpLogicalW(a: *const u16, b: *const u16) -> i32;
    fn StrRetToStrW(value: *mut StrRet, item: u64, target: *mut *mut u16) -> i32;
    fn UrlCreateFromPathW(path: *const u16, target: *mut u16, size: *mut u32, reserved: u32) -> i32;
}

lazy! { c"shell32.dll":
    fn DragFinish(drop: u64);
    fn DragQueryFileW(drop: u64, index: u32, target: *mut u16, size: u32) -> u32;
    fn DragQueryPoint(drop: u64, point: *mut [i32; 2]) -> i32;
    fn GetCurrentProcessExplicitAppUserModelID(target: *mut *mut u16) -> i32;
    fn ILClone(list: u64) -> u64;
    fn ILCombine(a: u64, b: u64) -> u64;
    fn ILFindLastID(list: u64) -> u64;
    fn ILFree(list: u64);
    fn ILGetSize(list: u64) -> u32;
    fn ILIsEqual(a: u64, b: u64) -> i32;
    fn ILIsParent(parent: u64, child: u64, immediate: i32) -> i32;
    fn SHAddToRecentDocs(flags: u32, item: u64);
    fn SHChangeNotify(event: i32, flags: u32, a: u64, b: u64);
    fn SHFileOperationW(operation: *mut FileOperation) -> i32;
    fn SHGetFileInfoW(path: u64, attributes: u32, target: *mut FileInfo, size: u32, flags: u32) -> u64;
    fn SHGetIconOverlayIndexW(path: *const u16, index: i32) -> i32;
    fn SHGetKnownFolderIDList(id: *const Guid, flags: u32, token: u64, target: *mut u64) -> i32;
    fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: u64, target: *mut *mut u16) -> i32;
    fn SHGetMalloc(target: *mut u64) -> i32;
    fn SHGetPathFromIDListW(list: u64, target: *mut u16) -> i32;
    fn SHGetSpecialFolderLocation(window: u64, folder: i32, target: *mut u64) -> i32;
    fn SHGetStockIconInfo(icon: u32, flags: u32, target: *mut StockIcon) -> i32;
    fn SHParseDisplayName(name: *const u16, context: u64, target: *mut u64, wanted: u32, attributes: *mut u32) -> i32;
    fn SetCurrentProcessExplicitAppUserModelID(name: *const u16) -> i32;
    fn Shell_NotifyIconW(message: u32, data: *const NotifyIcon) -> i32;
}

lazy! { c"ole32.dll":
    fn CLSIDFromProgID(name: *const u16, target: *mut Guid) -> i32;
    fn CLSIDFromString(text: *const u16, target: *mut Guid) -> i32;
    fn CoAllowSetForegroundWindow(object: u64, reserved: u64) -> i32;
    fn CoFreeUnusedLibraries();
    fn CoGetApartmentType(kind: *mut i32, qualifier: *mut i32) -> i32;
    fn CoInitializeEx(reserved: u64, mode: u32) -> i32;
    fn CoTaskMemFree(block: u64);
    fn CoUninitialize();
    fn CoWaitForMultipleHandles(flags: u32, ms: u32, count: u32, handles: *const u64, index: *mut u32) -> i32;
    fn DoDragDrop(data: u64, source: u64, allowed: u32, effect: *mut u32) -> i32;
    fn OleFlushClipboard() -> i32;
    fn OleGetClipboard(target: *mut u64) -> i32;
    fn OleIsCurrentClipboard(data: u64) -> i32;
    fn OleInitialize(reserved: u64) -> i32;
    fn OleSetClipboard(data: u64) -> i32;
    fn OleUninitialize();
    fn RegisterDragDrop(window: u64, target: u64) -> i32;
    fn ReleaseStgMedium(medium: *mut Medium);
    fn RevokeDragDrop(window: u64) -> i32;
}

lazy! { c"kernel32.dll":
    fn CreateEventW(security: u64, manual: i32, set: i32, name: u64) -> u64;
    fn GetModuleHandleW(name: u64) -> u64;
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> i32;
    fn SetEvent(event: u64) -> i32;
}

lazy! { c"user32.dll":
    fn BeginPaint(window: u64, paint: *mut [u64; 9]) -> u64;
    fn CreateWindowExW(extended: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: u64, menu: u64, module: u64, extra: u64) -> u64;
    fn DefWindowProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn DestroyIcon(icon: u64) -> i32;
    fn DestroyWindow(window: u64) -> i32;
    fn DispatchMessageW(message: *const [u64; 6]) -> u64;
    fn DrawIconEx(context: u64, x: i32, y: i32, icon: u64, width: i32, height: i32, step: u32, brush: u64, flags: u32) -> i32;
    fn EndPaint(window: u64, paint: *const [u64; 9]) -> i32;
    fn GetMessageW(message: *mut [u64; 6], window: u64, first: u32, last: u32) -> i32;
    fn PostQuitMessage(code: i32);
    fn RegisterClassW(class: *const WindowClass) -> u16;
}

/// `STRRET`, with the room for the union.
#[repr(C)]
pub struct StrRet {
    pub kind: u32,
    pub value: Value,
}

#[repr(C)]
pub union Value {
    pub text: *mut u16,
    pub offset: u32,
    pub narrow: [u8; 260],
}

/// `SHFILEOPSTRUCTW`.
#[repr(C)]
pub struct FileOperation {
    pub window: u64,
    pub action: u32,
    pub from: *const u16,
    pub to: *const u16,
    pub flags: u16,
    pub aborted: i32,
    pub mappings: u64,
    pub title: u64,
}

/// `SHFILEINFOW`.
#[repr(C)]
pub struct FileInfo {
    pub icon: u64,
    pub index: i32,
    pub attributes: u32,
    pub name: [u16; 260],
    pub kind: [u16; 80],
}

/// `SHSTOCKICONINFO`.
#[repr(C)]
pub struct StockIcon {
    pub size: u32,
    pub icon: u64,
    pub system_index: i32,
    pub index: i32,
    pub path: [u16; 260],
}

/// `NOTIFYICONDATAW`.
#[repr(C)]
pub struct NotifyIcon {
    pub size: u32,
    pub window: u64,
    pub id: u32,
    pub flags: u32,
    pub rest: [u64; 119],
}

/// `STGMEDIUM`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Medium {
    pub kind: u32,
    pub value: u64,
    pub owner: u64,
}

/// `FORMATETC`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Format {
    pub format: u16,
    pub device: u64,
    pub aspect: u32,
    pub index: i32,
    pub medium: u32,
}

/// `WNDCLASSW`.
#[repr(C)]
pub struct WindowClass {
    pub style: u32,
    pub procedure: unsafe extern "system" fn(u64, u32, u64, u64) -> u64,
    pub extra: [i32; 2],
    pub module: u64,
    pub icon: u64,
    pub cursor: u64,
    pub background: u64,
    pub menu: u64,
    pub name: *const u16,
}

/// UTF-16 text with its null.
pub fn w(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The same, with room for the function to write.
pub fn room(text: &str) -> Vec<u16> {
    let mut units = w(text);
    units.resize(600, 0);
    units
}

pub fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// Text allocated by the function: copies it and frees it.
pub unsafe fn taken(block: *mut u16) -> Option<String> {
    if block.is_null() {
        return None;
    }
    unsafe {
        let length = (0..).take_while(|&at| *block.add(at) != 0).count();
        let copy = text(std::slice::from_raw_parts(block, length));
        CoTaskMemFree(block as u64);
        Some(copy)
    }
}

/// Function number `index` of a COM object.
pub unsafe fn method<F: Copy>(object: u64, index: usize) -> F {
    unsafe {
        let table = *(object as *const *const u64);
        std::mem::transmute_copy(&*table.add(index))
    }
}

pub unsafe fn release(object: u64) -> u32 {
    unsafe { method::<unsafe extern "system" fn(u64) -> u32>(object, 2)(object) }
}
