//! Window classes.

use crate::native::{GetModuleHandleW, LoadLibraryW, MiosAsksForNewControls, SetLastError, error};
use crate::text::{self, is_number, lower, units, wide};
use crate::{Bool, FALSE, Procedure, TRUE};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};

pub mod style {
    pub const VERTICAL_REDRAW: u32 = 1;
    pub const HORIZONTAL_REDRAW: u32 = 2;
    pub const DOUBLE_CLICKS: u32 = 8;
    pub const OWN_CONTEXT: u32 = 0x20;
    pub const NO_CLOSE: u32 = 0x200;
    pub const GLOBAL: u32 = 0x4000;
}

pub struct Class {
    pub atom: u16,
    pub name: Vec<u16>,
    pub style: u32,
    pub procedure: AtomicU64,
    pub class_extra: Vec<AtomicI64>,
    pub window_extra: usize,
    pub instance: u64,
    pub icon: AtomicU64,
    pub small_icon: AtomicU64,
    pub cursor: AtomicU64,
    pub background: AtomicU64,
    /// It was registered with a function ending in `A`.
    pub narrow: bool,
    pub menu: u64,
}

impl Class {
    /// Its function expects the texts of the functions ending in `A`.
    pub fn is_narrow(&self) -> bool {
        self.narrow && !crate::narrow::is_ours(self.procedure.load(Relaxed))
    }
}

struct Classes {
    list: Vec<Arc<Class>>,
    next: u16,
}

static CLASSES: Lock<Classes> = Lock::new(Classes {
    list: Vec::new(),
    next: 0xC010,
});

/// `WNDCLASSEXW`. The short one is the same, without the first field or the last.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClassEx {
    pub size: u32,
    pub style: u32,
    pub procedure: Option<Procedure>,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: u64,
    pub icon: u64,
    pub cursor: u64,
    pub background: u64,
    pub menu: u64,
    pub name: u64,
    pub small_icon: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ShortClass {
    style: u32,
    procedure: Option<Procedure>,
    class_extra: i32,
    window_extra: i32,
    instance: u64,
    icon: u64,
    cursor: u64,
    background: u64,
    menu: u64,
    pub name: u64,
}

impl ShortClass {
    fn long(&self) -> ClassEx {
        ClassEx {
            size: size_of::<ClassEx>() as u32,
            style: self.style,
            procedure: self.procedure,
            class_extra: self.class_extra,
            window_extra: self.window_extra,
            instance: self.instance,
            icon: self.icon,
            cursor: self.cursor,
            background: self.background,
            menu: self.menu,
            name: self.name,
            small_icon: 0,
        }
    }
}

/// The classes that `comctl32.dll` registers when it is loaded.
const CONTROLS: [&str; 19] = [
    "ComboBoxEx32",
    "ReBarWindow32",
    "SysAnimate32",
    "SysDateTimePick32",
    "SysHeader32",
    "SysIPAddress32",
    "SysLink",
    "SysListView32",
    "SysMonthCal32",
    "SysPager",
    "SysTabControl32",
    "SysTreeView32",
    "ToolbarWindow32",
    "msctls_hotkey32",
    "msctls_progress32",
    "msctls_statusbar32",
    "msctls_trackbar32",
    "msctls_updown32",
    "tooltips_class32",
];

/// If the program asks for the new controls in its manifest, Windows loads `comctl32.dll` the first
/// time that it uses one, although the program never mentions the DLL.
unsafe fn load_controls(name: u64) -> bool {
    if is_number(name) {
        return false;
    }
    let name = lower(unsafe { units(name as *const u16) });
    let is_control = |control: &str| {
        let control: Vec<u16> = control.encode_utf16().collect();
        lower(&control) == name
    };
    if !CONTROLS.into_iter().any(is_control) {
        return false;
    }
    let library: Vec<u16> = "comctl32.dll\0".encode_utf16().collect();
    // SAFETY: the name ends in a null, and the classes are not locked.
    unsafe {
        GetModuleHandleW(library.as_ptr()) == 0
            && MiosAsksForNewControls() != 0
            && LoadLibraryW(library.as_ptr()) != 0
    }
}

pub unsafe fn find(name: u64) -> Option<Arc<Class>> {
    unsafe {
        let mut found = find_registered(name);
        if found.is_none() && load_controls(name) {
            found = find_registered(name);
        }
        if found.is_none() {
            SetLastError(error::CLASS_NOT_FOUND);
        }
        found
    }
}

unsafe fn find_registered(name: u64) -> Option<Arc<Class>> {
    let classes = CLASSES.lock();
    let found = if is_number(name) {
        classes.list.iter().find(|class| class.atom as u64 == name)
    } else {
        let name = lower(unsafe { units(name as *const u16) });
        classes.list.iter().find(|class| lower(&class.name) == name)
    };
    found.cloned()
}

/// Adds a class with the name already converted.
pub fn add(class: &ClassEx, name: Vec<u16>, narrow: bool) -> u16 {
    let mut classes = CLASSES.lock();
    let lowered = lower(&name);
    // A program may have a class with the name of a control: its own is used.
    let same = |old: &Arc<Class>| {
        let replaces =
            old.instance != class.instance && crate::narrow::is_ours(old.procedure.load(Relaxed));
        lower(&old.name) == lowered && !replaces
    };
    if classes.list.iter().any(same) {
        // SAFETY: it only stores a number.
        unsafe { SetLastError(error::CLASS_EXISTS) };
        return 0;
    }
    let atom = classes.next;
    classes.next += 1;
    let extra = (class.class_extra.max(0) as usize).div_ceil(8);
    let new = Arc::new(Class {
        atom,
        name,
        style: class.style,
        procedure: AtomicU64::new(class.procedure.map_or(0, |p| p as usize as u64)),
        class_extra: (0..extra).map(|_| AtomicI64::new(0)).collect(),
        window_extra: class.window_extra.max(0) as usize,
        instance: class.instance,
        icon: AtomicU64::new(class.icon),
        small_icon: AtomicU64::new(class.small_icon),
        cursor: AtomicU64::new(class.cursor),
        background: AtomicU64::new(class.background),
        narrow,
        menu: class.menu,
    });
    // At the front, so that it is found before ours.
    classes.list.insert(0, new);
    atom
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClassExW(class: *const ClassEx) -> u16 {
    let class = unsafe { *class };
    if is_number(class.name) {
        return 0;
    }
    add(
        &class,
        unsafe { units(class.name as *const u16) }.into(),
        false,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClassExA(class: *const ClassEx) -> u16 {
    let class = unsafe { *class };
    let mut name = unsafe { wide(class.name as *const u8) };
    name.pop();
    add(&class, name, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClassW(class: *const ShortClass) -> u16 {
    unsafe { RegisterClassExW(&(*class).long()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClassA(class: *const ShortClass) -> u16 {
    unsafe { RegisterClassExA(&(*class).long()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnregisterClassW(name: u64, _: u64) -> Bool {
    let Some(class) = (unsafe { find(name) }) else {
        return FALSE;
    };
    let mut classes = CLASSES.lock();
    // The list, this variable and the windows that use it.
    if Arc::strong_count(&class) > 2 {
        unsafe { SetLastError(error::CLASS_IN_USE) };
        return FALSE;
    }
    classes.list.retain(|other| !Arc::ptr_eq(other, &class));
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnregisterClassA(name: u64, instance: u64) -> Bool {
    if is_number(name) {
        return unsafe { UnregisterClassW(name, instance) };
    }
    let name = unsafe { wide(name as *const u8) };
    unsafe { UnregisterClassW(name.as_ptr() as u64, instance) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassInfoExW(_: u64, name: u64, target: *mut ClassEx) -> Bool {
    let Some(class) = (unsafe { find(name) }) else {
        return FALSE;
    };
    let procedure = class.procedure.load(Relaxed);
    let target = unsafe { &mut *target };
    *target = ClassEx {
        size: target.size,
        style: class.style,
        // SAFETY: it is the function it was registered with, or none.
        procedure: unsafe { core::mem::transmute::<u64, Option<Procedure>>(procedure) },
        class_extra: class.class_extra.len() as i32 * 8,
        window_extra: class.window_extra as i32,
        instance: class.instance,
        icon: class.icon.load(Relaxed),
        cursor: class.cursor.load(Relaxed),
        background: class.background.load(Relaxed),
        menu: class.menu,
        name,
        small_icon: class.small_icon.load(Relaxed),
    };
    class.atom as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassInfoW(
    instance: u64,
    name: u64,
    target: *mut ShortClass,
) -> Bool {
    let mut long = core::mem::MaybeUninit::<ClassEx>::zeroed();
    let found = unsafe { GetClassInfoExW(instance, name, long.as_mut_ptr()) };
    if found != 0 {
        let long = unsafe { long.assume_init() };
        unsafe {
            *target = ShortClass {
                style: long.style,
                procedure: long.procedure,
                class_extra: long.class_extra,
                window_extra: long.window_extra,
                instance: long.instance,
                icon: long.icon,
                cursor: long.cursor,
                background: long.background,
                menu: long.menu,
                name: long.name,
            }
        };
    }
    found
}

/// Reads and, if requested, changes a value of a window's class.
pub fn long_as(window: u64, index: i32, new: Option<u64>) -> u64 {
    let Some(class) = crate::window::with(window, |window| window.class.clone()) else {
        return 0;
    };
    let field = match index {
        -10 => &class.background,
        -12 => &class.cursor,
        -14 => &class.icon,
        -24 => &class.procedure,
        -34 => &class.small_icon,
        -16 => return class.instance,
        -18 => return class.window_extra as u64,
        -20 => return class.class_extra.len() as u64 * 8,
        -26 => return class.style as u64,
        -32 => return class.atom as u64,
        index => {
            let Some(cell) = class.class_extra.get(index as usize / 8) else {
                return 0;
            };
            return match new {
                Some(new) => cell.swap(new as i64, Relaxed) as u64,
                None => cell.load(Relaxed) as u64,
            };
        }
    };
    match new {
        Some(new) => field.swap(new, Relaxed),
        None => field.load(Relaxed),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClassLongPtrW(window: u64, index: i32) -> u64 {
    long_as(window, index, None)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClassLongPtrW(window: u64, index: i32, new: u64) -> u64 {
    long_as(window, index, Some(new))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClassLongW(window: u64, index: i32) -> u32 {
    long_as(window, index, None) as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClassLongW(window: u64, index: i32, new: u32) -> u32 {
    long_as(window, index, Some(new as u64)) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassNameW(window: u64, target: *mut u16, capacity: i32) -> i32 {
    match crate::window::kernel_text(window, true) {
        Some(name) => unsafe { text::give(&name, target, capacity) },
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassNameA(window: u64, target: *mut u8, capacity: i32) -> i32 {
    match crate::window::kernel_text(window, true) {
        Some(name) => unsafe { text::give_narrow(&name, target, capacity) },
        None => 0,
    }
}

/// Number common to all programs for a name. It is derived from the name itself, so nobody needs to
/// store them.
pub fn registered(name: &[u16]) -> u32 {
    let hash = lower(name).iter().fold(0x811C_9DC5u32, |hash, &unit| {
        (hash ^ unit as u32).wrapping_mul(0x0100_0193)
    });
    0xC000 + hash % 0x3FFF
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterWindowMessageW(name: *const u16) -> u32 {
    registered(unsafe { units(name) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterWindowMessageA(name: *const u8) -> u32 {
    let name = unsafe { wide(name) };
    registered(name.strip_suffix(&[0]).unwrap_or(&name))
}
