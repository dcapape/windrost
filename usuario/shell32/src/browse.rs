//! `SHBrowseForFolderW`: choosing a folder. It opens the same dialog as today's programs, and does
//! with it what the program asks for with the messages of the old one.

use crate::item::SHCreateItemFromParsingName;
use crate::items::{SHGetPathFromIDListW, SHSimpleIDListFromPath};
use crate::object::{method, release};
use crate::text::{BACKSLASH, MAX_PATH, put, same, terminated, units, wide};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ptr::null_mut;

#[link(name = "combase")]
unsafe extern "system" {
    fn CoCreateInstance(
        class: *const u8,
        outer: u64,
        context: u32,
        interface: *const u8,
        target: *mut u64,
    ) -> i32;
    fn CoInitialize(reserved: u64) -> i32;
    fn CoTaskMemFree(block: *mut u8);
    fn CoUninitialize();
}

#[link(name = "user32")]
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
        module: u64,
        extra: u64,
    ) -> u64;
    fn DefWindowProcW(window: u64, message: u32, first: u64, second: u64) -> i64;
    fn DestroyWindow(window: u64) -> i32;
    fn GetWindowLongPtrW(window: u64, index: i32) -> i64;
    fn SetWindowLongPtrW(window: u64, index: i32, value: i64) -> i64;
}

/// `BROWSEINFOW`.
#[repr(C)]
pub struct Asked {
    owner: u64,
    root: *const u8,
    name: *mut u16,
    title: *const u16,
    flags: u32,
    callback: Option<Callback>,
    data: u64,
    image: i32,
}

/// `BFFCALLBACK`: the dialog, what happens, its data and the program's.
type Callback = unsafe extern "system" fn(u64, u32, u64, u64) -> i32;

/// `CLSID_FileOpenDialog` and `IID_IFileOpenDialog`, as they are in memory.
const OPEN_DIALOG: [u8; 16] = *b"\x9C\x5A\x1C\xDC\x8A\xE8\xDE\x4D\xA5\xA1\x60\xF8\x2A\x20\xAE\xF7";
const OPEN: [u8; 16] = *b"\x88\x72\x7C\xD5\xAD\xD4\x68\x47\xBE\x02\x9D\x96\x95\x32\xD9\x60";

/// `GWLP_USERDATA` and `GWLP_WNDPROC`.
const OWN_DATA: i32 = -21;
const PROCEDURE: i32 = -4;

/// What the program has asked the dialog for with messages.
#[derive(Default)]
struct Wanted {
    /// The folder to start in, with its null.
    folder: Vec<u16>,
    /// The text of the button.
    accept: Vec<u16>,
    /// The chosen folder is not valid.
    is_refused: bool,
}

/// The window the program believes is the dialog: it only listens to its messages. The real dialog
/// cannot be given, because it does not understand them.
struct Listener {
    window: u64,
    wanted: Box<RefCell<Wanted>>,
}

impl Listener {
    fn new() -> Self {
        /// `HWND_MESSAGE`.
        const ONLY_MESSAGES: u64 = -3i64 as u64;
        let wanted = Box::new(RefCell::new(Wanted::default()));
        let (class, none) = (terminated(&wide("Static")), core::ptr::null());
        // SAFETY: the data lives as long as the window.
        let window = unsafe {
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                none,
                0,
                0,
                0,
                0,
                0,
                ONLY_MESSAGES,
                0,
                0,
                0,
            );
            SetWindowLongPtrW(window, OWN_DATA, &raw const *wanted as i64);
            SetWindowLongPtrW(window, PROCEDURE, listen as *const () as i64);
            window
        };
        Self { window, wanted }
    }

    /// Tells the program what happens.
    unsafe fn tell(&self, asked: &Asked, what: u32, data: u64) {
        if let Some(callback) = asked.callback {
            // SAFETY: the function is the program's.
            unsafe { callback(self.window, what, data, asked.data) };
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: the window is ours.
        unsafe { DestroyWindow(self.window) };
    }
}

unsafe extern "system" fn listen(window: u64, message: u32, first: u64, second: u64) -> i64 {
    /// `BFFM_ENABLEOK`, `BFFM_SETSELECTIONA`, `BFFM_SETSELECTIONW` and `BFFM_SETOKTEXT`.
    const ENABLE: u32 = 0x465;
    const SELECT_A: u32 = 0x466;
    const SELECT_W: u32 = 0x467;
    const ACCEPT_TEXT: u32 = 0x469;
    // SAFETY: the data is ours, and the messages carry what they say.
    unsafe {
        let wanted = GetWindowLongPtrW(window, OWN_DATA) as *const RefCell<Wanted>;
        let Some(Ok(mut wanted)) = wanted.as_ref().map(RefCell::try_borrow_mut) else {
            return DefWindowProcW(window, message, first, second);
        };
        match message {
            ENABLE => wanted.is_refused = second == 0,
            // With a path or with an identifier list.
            SELECT_A | SELECT_W if second == 0 => {}
            SELECT_A | SELECT_W if first == 0 => wanted.folder = path_of(second as *const u8),
            SELECT_A => {
                let text = core::ffi::CStr::from_ptr(second as *const _).to_string_lossy();
                wanted.folder = terminated(&wide(&text));
            }
            SELECT_W => wanted.folder = terminated(units(second as *const u16)),
            ACCEPT_TEXT if second != 0 => {
                wanted.accept = terminated(units(second as *const u16));
            }
            _ => {
                drop(wanted);
                return DefWindowProcW(window, message, first, second);
            }
        }
        0
    }
}

/// The path of an identifier list, with its null, or nothing if it has none.
unsafe fn path_of(list: *const u8) -> Vec<u16> {
    let mut path = [0u16; MAX_PATH];
    // SAFETY: the caller guarantees it.
    match unsafe { SHGetPathFromIDListW(list, path.as_mut_ptr()) } {
        0 => Vec::new(),
        _ => terminated(unsafe { units(path.as_ptr()) }),
    }
}

/// Is a folder the root, or inside it?
fn is_inside(path: &[u16], root: &[u16]) -> bool {
    let root = match root {
        [start @ .., BACKSLASH] => start,
        _ => root,
    };
    path.len() >= root.len()
        && same(&path[..root.len()], root)
        && path.get(root.len()).is_none_or(|&next| next == BACKSLASH)
}

type Get = unsafe extern "system" fn(u64, *mut u64) -> i32;
type SetText = unsafe extern "system" fn(u64, *const u16) -> i32;

/// Puts the dialog in a folder, if it exists.
unsafe fn start_in(dialog: u64, folder: &[u16]) {
    type SetFolder = unsafe extern "system" fn(u64, u64) -> i32;
    /// `IID_IShellItem`.
    const ITEM: [u8; 16] = *b"\x1E\x6D\x82\x43\x18\xE7\xEE\x42\xBC\x55\xA1\xE2\x61\xC3\x7B\xFE";
    if folder.len() <= 1 {
        return;
    }
    let mut item = 0u64;
    // SAFETY: the text ends in a null.
    unsafe {
        let target = (&raw mut item).cast();
        if SHCreateItemFromParsingName(folder.as_ptr(), 0, ITEM.as_ptr().cast(), target) >= 0 {
            method::<SetFolder>(dialog, 12)(dialog, item);
            release(item);
        }
    }
}

/// The chosen folder, or `None` if it is canceled.
unsafe fn choose(asked: &Asked) -> Option<*mut u16> {
    type Show = unsafe extern "system" fn(u64, u64) -> i32;
    type SetOptions = unsafe extern "system" fn(u64, u32) -> i32;
    type GetName = unsafe extern "system" fn(u64, u32, *mut *mut u16) -> i32;
    const IN_PROCESS: u32 = 1;
    /// Choose folders, and only those on disk.
    const OPTIONS: u32 = 0x20 | 0x40;
    const PATH: u32 = 0x8005_8000;
    /// `BFFM_INITIALIZED` and `BFFM_SELCHANGED`.
    const READY: u32 = 1;
    const CHANGED: u32 = 2;
    let mut dialog = 0;
    // SAFETY: each function is at that position in its interface.
    unsafe {
        let (class, interface) = (OPEN_DIALOG.as_ptr(), OPEN.as_ptr());
        if CoCreateInstance(class, 0, IN_PROCESS, interface, &mut dialog) < 0 {
            return None;
        }
        method::<SetOptions>(dialog, 9)(dialog, OPTIONS);
        if !units(asked.title).is_empty() {
            method::<SetText>(dialog, 17)(dialog, asked.title);
        }
        // The desktop has all the others inside, and its list is empty.
        let has_root = !asked.root.is_null() && asked.root.cast::<u16>().read_unaligned() != 0;
        let root = if has_root {
            path_of(asked.root)
        } else {
            Vec::new()
        };
        let listener = Listener::new();
        listener.tell(asked, READY, 0);
        let mut chosen = None;
        loop {
            {
                let wanted = listener.wanted.borrow();
                let folder = match wanted.folder.is_empty() {
                    true => &root,
                    false => &wanted.folder,
                };
                start_in(dialog, folder);
                if !wanted.accept.is_empty() {
                    method::<SetText>(dialog, 18)(dialog, wanted.accept.as_ptr());
                }
            }
            let (mut item, mut path) = (0, null_mut());
            let done = method::<Show>(dialog, 3)(dialog, asked.owner) >= 0
                && method::<Get>(dialog, 20)(dialog, &mut item) >= 0
                && method::<GetName>(item, 5)(item, PATH, &mut path) >= 0;
            release(item);
            if !done || path.is_null() {
                break;
            }
            listener.wanted.borrow_mut().is_refused = false;
            let list = SHSimpleIDListFromPath(path);
            listener.tell(asked, CHANGED, list as u64);
            CoTaskMemFree(list);
            let is_refused = listener.wanted.borrow().is_refused;
            if !is_refused && (root.is_empty() || is_inside(units(path), units(root.as_ptr()))) {
                chosen = Some(path);
                break;
            }
            // It is not valid: another one has to be chosen.
            let folder = if is_refused {
                terminated(units(path))
            } else {
                root.clone()
            };
            listener.wanted.borrow_mut().folder = folder;
            CoTaskMemFree(path.cast());
        }
        release(dialog);
        chosen
    }
}

/// Gives the identifier list of the folder, which the caller deletes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHBrowseForFolderW(asked: *mut Asked) -> *mut u8 {
    if asked.is_null() {
        return null_mut();
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let is_ready = CoInitialize(0) >= 0;
        let mut list = null_mut();
        if let Some(path) = choose(&*asked) {
            list = SHSimpleIDListFromPath(path);
            let name = (*asked).name;
            if !name.is_null() {
                let path = units(path);
                let start = crate::paths::name_start(path);
                let shown = &path[start..];
                put(name, &shown[..shown.len().min(MAX_PATH - 1)]);
            }
            CoTaskMemFree(path.cast());
        }
        if is_ready {
            CoUninitialize();
        }
        list
    }
}

/// The same with the texts in one-byte letters. The structure has the same size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHBrowseForFolderA(asked: *mut Asked) -> *mut u8 {
    if asked.is_null() {
        return null_mut();
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut name = [0u16; MAX_PATH];
        let title = (*asked).title.cast::<u8>();
        let title = match title.is_null() {
            true => alloc::vec![0],
            false => {
                let text = core::ffi::CStr::from_ptr(title.cast()).to_string_lossy();
                text.encode_utf16().chain([0]).collect()
            }
        };
        let mut wide = Asked {
            name: name.as_mut_ptr(),
            title: title.as_ptr(),
            ..core::ptr::read(asked)
        };
        let list = SHBrowseForFolderW(&mut wide);
        let target = (*asked).name.cast::<u8>();
        if !list.is_null() && !target.is_null() {
            let mut text = alloc::string::String::from_utf16_lossy(units(name.as_ptr()));
            text.truncate(text.floor_char_boundary(MAX_PATH - 1));
            target.copy_from_nonoverlapping(text.as_ptr(), text.len());
            *target.add(text.len()) = 0;
        }
        list
    }
}
