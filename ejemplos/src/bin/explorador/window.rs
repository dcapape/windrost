//! What is tested with a window: dragging with the mouse, the clipboard and the icons.

use crate::api::*;
use crate::com::{add_reference, create, drop_reference, query};
use crate::files::{Folder, many};
use std::ffi::c_void;
use std::fs;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const DV_E_FORMATETC: i32 = 0x8004_0064_u32 as i32;
const DRAG_DROP: i32 = 0x0004_0100;
const DRAG_CANCEL: i32 = 0x0004_0101;
const DEFAULT_CURSORS: i32 = 0x0004_0102;

const UNICODE_TEXT: u16 = 13;
/// One of our own, which is given in an `IStream`.
const OWN_FORMAT: u16 = 0xC123;
const MEMORY: u32 = 1;
const STREAM: u32 = 4;
const COPY: u32 = 1;

// --- The data ---

const FORMATS: [Format; 2] = [format(UNICODE_TEXT, MEMORY), format(OWN_FORMAT, STREAM)];

const fn format(format: u16, medium: u32) -> Format {
    Format {
        format,
        device: 0,
        aspect: 1,
        index: -1,
        medium,
    }
}

unsafe extern "system" fn get(_: u64, format: *const Format, medium: *mut Medium) -> i32 {
    unsafe {
        let (kind, value) = match (*format).format {
            UNICODE_TEXT => {
                let text = w("texto arrastrado");
                let block = GlobalAlloc(2, text.len() * 2);
                let target = GlobalLock(block).cast::<u16>();
                target.copy_from(text.as_ptr(), text.len());
                GlobalUnlock(block);
                (MEMORY, block)
            }
            OWN_FORMAT => (STREAM, SHCreateMemStream(b"de un flujo".as_ptr(), 11)),
            _ => return DV_E_FORMATETC,
        };
        *medium = Medium {
            kind,
            value,
            owner: 0,
        };
    }
    S_OK
}

extern "system" fn missing() -> i32 {
    E_NOTIMPL
}

/// How far the list of formats has got. Only one is used at a time.
static NEXT: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn list(_: u64, _: u32, target: *mut u64) -> i32 {
    NEXT.store(0, Relaxed);
    let missing = missing as *const c_void;
    let object = create([
        query as *const c_void,
        add_reference as *const c_void,
        drop_reference as *const c_void,
        next as *const c_void,
        missing,
        missing,
        missing,
    ]);
    unsafe { *target = &raw const *object as u64 };
    S_OK
}

unsafe extern "system" fn next(_: u64, _: u32, target: *mut Format, done: *mut u32) -> i32 {
    let Some(format) = FORMATS.get(NEXT.fetch_add(1, Relaxed) as usize) else {
        return S_FALSE;
    };
    unsafe {
        *target = *format;
        if !done.is_null() {
            *done = 1;
        }
    }
    S_OK
}

fn data() -> u64 {
    let missing = missing as *const c_void;
    let mut table = [missing; 12];
    table[0] = query as *const c_void;
    table[1] = add_reference as *const c_void;
    table[2] = drop_reference as *const c_void;
    table[3] = get as *const c_void;
    table[8] = list as *const c_void;
    &raw const *create(table) as u64
}

unsafe fn read(data: u64, wanted: u16) -> String {
    type Get = unsafe extern "system" fn(u64, *const Format, *mut Medium) -> i32;
    unsafe {
        let mut medium = Medium {
            kind: 0,
            value: 0,
            owner: 0,
        };
        let status = method::<Get>(data, 3)(data, &format(wanted, MEMORY), &mut medium);
        if status != S_OK {
            return format!("{status:#x}");
        }
        let size = GlobalSize(medium.value);
        let bytes = std::slice::from_raw_parts(GlobalLock(medium.value), size).to_vec();
        GlobalUnlock(medium.value);
        ReleaseStgMedium(&mut medium);
        match wanted {
            UNICODE_TEXT => {
                let units = bytes.as_chunks::<2>().0.iter();
                text(
                    &units
                        .map(|&unit| u16::from_le_bytes(unit))
                        .collect::<Vec<_>>(),
                )
            }
            _ => String::from_utf8_lossy(&bytes)
                .trim_end_matches('\0')
                .to_owned(),
        }
    }
}

// --- The clipboard ---

unsafe fn clipboard() {
    type List = unsafe extern "system" fn(u64, u32, *mut u64) -> i32;
    type Next = unsafe extern "system" fn(u64, u32, *mut Format, *mut u32) -> i32;
    unsafe {
        let own = data();
        println!("poner: {:#x}", OleSetClipboard(own));
        println!("es el actual: {}", OleIsCurrentClipboard(own));
        for when in ["puesto", "suelto"] {
            let mut pasted = 0;
            let status = OleGetClipboard(&mut pasted);
            let (first, second) = (read(pasted, UNICODE_TEXT), read(pasted, OWN_FORMAT));
            println!(
                "{when}: {status:#x}, «{first}», «{second}», {}",
                read(pasted, 0x300)
            );
            let mut formats = 0;
            method::<List>(pasted, 8)(pasted, 1, &mut formats);
            let (mut one, mut found) = (FORMATS[0], [false; 2]);
            let none = std::ptr::null_mut();
            while method::<Next>(formats, 3)(formats, 1, &mut one, none) == S_OK {
                found[0] |= one.format == UNICODE_TEXT;
                found[1] |= one.format == OWN_FORMAT;
            }
            println!("  ofrece los dos: {found:?}, suelta {}", release(formats));
            release(pasted);
            println!("  vaciar: {:#x}", OleFlushClipboard());
        }
        println!("es el actual: {}", OleIsCurrentClipboard(own));
        println!("quitar: {:#x}", OleSetClipboard(0));
        let mut pasted = 0;
        OleGetClipboard(&mut pasted);
        println!("vacío: {}", read(pasted, UNICODE_TEXT));
        release(pasted);
        println!("referencias: {}", release(own));
    }
}

// --- Arrastrar ---

/// Drags started. The third one is canceled by the source.
static COUNT: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn keep_going(_: u64, escape: i32, keys: u32) -> i32 {
    const LEFT: u32 = 1;
    if escape != 0 || COUNT.load(Relaxed) == 3 {
        DRAG_CANCEL
    } else if keys & LEFT == 0 {
        DRAG_DROP
    } else {
        S_OK
    }
}

extern "system" fn feedback(_: u64, _: u32) -> i32 {
    DEFAULT_CURSORS
}

unsafe extern "system" fn enter(_: u64, data: u64, _: u32, _: u64, effect: *mut u32) -> i32 {
    unsafe {
        println!(
            "entra: «{}», se permite {}",
            read(data, UNICODE_TEXT),
            *effect
        );
        *effect = COPY;
    }
    S_OK
}

unsafe extern "system" fn over(_: u64, _: u32, _: u64, effect: *mut u32) -> i32 {
    unsafe { *effect = COPY };
    S_OK
}

extern "system" fn leave(_: u64) -> i32 {
    println!("sale");
    S_OK
}

unsafe extern "system" fn dropped(_: u64, data: u64, _: u32, point: u64, effect: *mut u32) -> i32 {
    unsafe {
        // The two coordinates arrive together.
        let (x, y) = (point as u32, point >> 32);
        println!("suelta: «{}» en [{x}, {y}]", read(data, UNICODE_TEXT));
        *effect = COPY;
    }
    S_OK
}

unsafe fn drag() {
    let source = create([
        query as *const c_void,
        add_reference as *const c_void,
        drop_reference as *const c_void,
        keep_going as *const c_void,
        feedback as *const c_void,
    ]);
    let source = &raw const *source as u64;
    let (data, mut effect) = (data(), 77);
    let count = COUNT.fetch_add(1, Relaxed) + 1;
    unsafe {
        let status = DoDragDrop(data, source, COPY | 2, &mut effect);
        let left = (release(data), release(source));
        println!("arrastre {count}: {status:#x}, efecto {effect}, quedan {left:?}");
    }
}

// --- Preguntas ---

/// Copy over another file and delete, without saying not to ask.
unsafe fn questions() {
    const COPY_FILES: u32 = 2;
    const DELETE: u32 = 3;
    let folder = Folder::new("preguntas");
    let root = &folder.0;
    for name in ["uno.txt", "dos.txt"] {
        fs::write(root.join(name), name).expect("escribir");
    }
    let (from, to) = (many(root, &["uno.txt"]), many(root, &["dos.txt"]));
    for (number, action) in [COPY_FILES, COPY_FILES, DELETE, DELETE]
        .into_iter()
        .enumerate()
    {
        let mut operation = FileOperation {
            window: 0,
            action,
            from: from.as_ptr(),
            to: to.as_ptr(),
            flags: 0,
            aborted: 7,
            mappings: 0,
            title: 0,
        };
        println!("pregunta {number}");
        let result = unsafe { SHFileOperationW(&mut operation) };
        let [first, second] = ["uno.txt", "dos.txt"]
            .map(|name| fs::read_to_string(root.join(name)).unwrap_or_default());
        let aborted = operation.aborted;
        println!("respuesta {number}: {result}, cancelado {aborted}, «{first}» «{second}»");
    }
}

// --- The window ---

static RIGHT: AtomicU64 = AtomicU64::new(0);

unsafe fn paint(window: u64) {
    const ICON: u32 = 0x100;
    const SMALL: u32 = 1;
    const NORMAL: u32 = 3;
    unsafe {
        let mut area = [0; 9];
        let context = BeginPaint(window, &mut area);
        for (row, flags, side) in [(0, ICON, 32), (1, ICON | SMALL, 16)] {
            for (column, id) in [0, 2, 3, 8].into_iter().chain([23, 78, 79, 80]).enumerate() {
                let mut icon = StockIcon {
                    size: size_of::<StockIcon>() as u32,
                    icon: 0,
                    system_index: 0,
                    index: 0,
                    path: [0; 260],
                };
                SHGetStockIconInfo(id, flags, &mut icon);
                let (x, y) = (
                    column as i32 % 4 * 40 + 10,
                    column as i32 / 4 * 40 + 10 + row * 90,
                );
                DrawIconEx(context, x, y, icon.icon, side, side, 0, 0, NORMAL);
                DestroyIcon(icon.icon);
            }
        }
        EndPaint(window, &area);
    }
}

unsafe extern "system" fn procedure(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const DESTROY: u32 = 2;
    const PAINT: u32 = 0xF;
    const LEFT_DOWN: u32 = 0x201;
    let main = window != RIGHT.load(Relaxed);
    unsafe {
        match message {
            PAINT if main => paint(window),
            LEFT_DOWN if main => drag(),
            DESTROY if main => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, wparam, lparam),
        }
    }
    0
}

pub fn run() {
    const VISIBLE_WINDOW: u32 = 0x10CF_0000;
    const VISIBLE_CHILD: u32 = 0x5080_0000;
    const WINDOW_COLOR: u64 = 6;
    // SAFETY: the pointers last for the whole call, and the objects, for the whole program.
    unsafe {
        println!("iniciar: {:#x}", OleInitialize(0));
        clipboard();
        // There is no list of recent documents. On Windows it would change it.
        SHAddToRecentDocs(3, w(r"C:\no existe").as_ptr() as u64);

        let (module, name, title) = (GetModuleHandleW(0), w("Explorador"), w("Arrastrar"));
        RegisterClassW(&WindowClass {
            style: 0,
            procedure,
            extra: [0; 2],
            module,
            icon: 0,
            cursor: 0,
            background: WINDOW_COLOR,
            menu: 0,
            name: name.as_ptr(),
        });
        let (class, title) = (name.as_ptr(), title.as_ptr());
        let window = CreateWindowExW(
            0,
            class,
            title,
            VISIBLE_WINDOW,
            50,
            50,
            400,
            300,
            0,
            0,
            module,
            0,
        );
        let right = CreateWindowExW(
            0,
            class,
            title,
            VISIBLE_CHILD,
            200,
            0,
            180,
            250,
            window,
            1,
            module,
            0,
        );
        RIGHT.store(right, Relaxed);
        let target = create([
            query as *const c_void,
            add_reference as *const c_void,
            drop_reference as *const c_void,
            enter as *const c_void,
            over as *const c_void,
            leave as *const c_void,
            dropped as *const c_void,
        ]);
        let target = &raw const *target as u64;
        println!("apuntar: {:#x}", RegisterDragDrop(right, target));
        println!("ventana lista");
        let mut message = [0; 6];
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            DispatchMessageW(&message);
        }
        println!(
            "quitar: {:#x}, quedan {}",
            RevokeDragDrop(right),
            release(target)
        );
        OleUninitialize();
        questions();
    }
}
