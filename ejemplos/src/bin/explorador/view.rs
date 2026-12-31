//! The view of a folder (`IShellView`) placed in a window, as file explorers do, and the ready-made
//! explorer that `shell32` provides (`IExplorerBrowser`). Only for windrost: it is driven with the
//! mouse and uses the clipboard.

#![allow(non_snake_case)]

use crate::api::*;
use crate::com::{add_reference, create, drop_reference};
use crate::lazy::lazy;
use std::ffi::c_void;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::{fs, ptr};

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;

lazy! { c"shell32.dll":
    fn SHBindToObject(folder: u64, list: u64, context: u64, id: *const Guid, target: *mut u64) -> i32;
    fn SHGetIDListFromObject(object: u64, target: *mut u64) -> i32;
    fn SHCreateShellItemArrayFromIDLists(count: u32, lists: *const u64, target: *mut u64) -> i32;
    fn SHGetImageList(which: i32, id: *const Guid, target: *mut u64) -> i32;
}

lazy! { c"ole32.dll":
    fn CoCreateInstance(class: *const Guid, outer: u64, context: u32, id: *const Guid, target: *mut u64) -> i32;
}

lazy! { c"user32.dll":
    fn FindWindowExW(parent: u64, after: u64, class: *const u16, title: *const u16) -> u64;
    fn GetClassNameW(window: u64, target: *mut u16, size: i32) -> i32;
    fn MsgWaitForMultipleObjects(count: u32, handles: u64, all: i32, ms: u32, mask: u32) -> u32;
    fn PeekMessageW(message: *mut [u64; 6], window: u64, first: u32, last: u32, flags: u32) -> i32;
    fn SendMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn TranslateMessage(message: *const [u64; 6]) -> i32;
}

/// An identifier, written as a number.
const fn id(number: u128) -> Guid {
    let mut bytes = number.to_be_bytes();
    let mut at = 0;
    while at < 2 {
        (bytes[at], bytes[3 - at]) = (bytes[3 - at], bytes[at]);
        at += 1;
    }
    (bytes[4], bytes[5], bytes[6], bytes[7]) = (bytes[5], bytes[4], bytes[7], bytes[6]);
    bytes
}

const fn old(number: u32) -> Guid {
    id((number as u128) << 96 | 0xC000_0000_0000_0046)
}

const FOLDER: Guid = old(0x214E6);
const VIEW: Guid = old(0x214E3);
const MENU: Guid = old(0x214E4);
const COMMON: Guid = old(0x214F1);
const FOLDER_2: Guid = id(0x93F2F68C_1D1B_11D3_A30E_00C04F79ABD1);
const FOLDER_VIEW: Guid = id(0x1AF3A467_214F_4298_908E_06B03E0B39F9);
const IMAGES: Guid = id(0x46EB5926_582E_4017_9FDF_E8998DAA0950);
const EXPLORER_CLASS: Guid = id(0x71F96385_DDD6_48D3_A0C1_AE06E8B055FB);
const EXPLORER: Guid = id(0xDFD3B6B5_C10C_4BE9_85F6_A66969F402F6);
const EVENTS: Guid = id(0x361BBDC7_E6EE_4E13_BE58_58E2240C810F);
const COLUMNS: Guid = id(0xD8EC27BB_3F3B_4042_B10A_4ACFD924D453);
const RESULTS: Guid = id(0x96E5AE6D_6AE1_4B1C_900C_C6480EAA8828);
const ITEMS: Guid = id(0xB63EA76D_1F85_456F_A19C_48159EFA858B);

type Simple = unsafe extern "system" fn(u64) -> i32;
type Number = unsafe extern "system" fn(u64, *mut i32) -> i32;
type Object = unsafe extern "system" fn(u64, *mut u64) -> i32;

unsafe fn ask(object: u64, id: &Guid) -> u64 {
    type Query = unsafe extern "system" fn(u64, *const Guid, *mut u64) -> i32;
    let mut found = 0;
    unsafe { method::<Query>(object, 0)(object, id, &mut found) };
    found
}

fn name_of(list: u64) -> String {
    let mut path = [0; 260];
    // SAFETY: caben 260 letras.
    unsafe { SHGetPathFromIDListW(list, path.as_mut_ptr()) };
    let path = text(&path);
    path.rsplit('\\').next().unwrap_or_default().to_owned()
}

/// The whole list of a path.
fn list_of(path: &Path) -> u64 {
    let (name, mut list) = (w(&path.to_string_lossy()), 0);
    // SAFETY: the text ends in a null.
    unsafe { SHParseDisplayName(name.as_ptr(), 0, &mut list, 0, ptr::null_mut()) };
    list
}

// --- The program, as seen by the view ---

static WINDOW: AtomicU64 = AtomicU64::new(0);
static COMMON_HOST: AtomicU64 = AtomicU64::new(0);
static STATUS: Mutex<String> = Mutex::new(String::new());
/// The folder being seen, to name what the view asks for.
static CURRENT: AtomicU64 = AtomicU64::new(0);

unsafe extern "system" fn host_query(this: u64, id: *const Guid, target: *mut u64) -> i32 {
    unsafe {
        *target = match *id {
            COMMON => COMMON_HOST.load(Relaxed),
            _ if this == COMMON_HOST.load(Relaxed) => 0,
            id if id == old(0) || id == old(0x214E2) || id == old(0x114) => this,
            _ => 0,
        };
        if *target == 0 { E_NOINTERFACE } else { S_OK }
    }
}

extern "system" fn missing() -> i32 {
    E_NOTIMPL
}

extern "system" fn done() -> i32 {
    S_OK
}

unsafe extern "system" fn window(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = WINDOW.load(Relaxed) };
    S_OK
}

unsafe extern "system" fn status(_: u64, value: *const u16) -> i32 {
    unsafe {
        let length = (0..).take_while(|&at| *value.add(at) != 0).count();
        *STATUS.lock().unwrap() = text(std::slice::from_raw_parts(value, length));
    }
    S_OK
}

unsafe extern "system" fn browse(_: u64, list: u64, flags: u32) -> i32 {
    unsafe {
        let whole = ILCombine(CURRENT.load(Relaxed), list);
        println!("ir a «{}» con {flags:#x}", name_of(whole));
        ILFree(whole);
    }
    S_OK
}

/// What ends in `.oculto` is not shown.
unsafe extern "system" fn include(_: u64, _view: u64, child: u64) -> i32 {
    unsafe {
        let whole = ILCombine(CURRENT.load(Relaxed), child);
        let is_hidden = name_of(whole).ends_with(".oculto");
        ILFree(whole);
        is_hidden as i32
    }
}

unsafe extern "system" fn open_by_host(_: u64, _view: u64) -> i32 {
    1
}

fn host() -> u64 {
    let missing = missing as *const c_void;
    let done = done as *const c_void;
    let common = create([
        host_query as *const c_void,
        add_reference as *const c_void,
        drop_reference as *const c_void,
        open_by_host as *const c_void,
        done,
        include as *const c_void,
    ]);
    COMMON_HOST.store(&raw const *common as u64, Relaxed);
    let mut table = [missing; 18];
    table[0] = host_query as *const c_void;
    table[1] = add_reference as *const c_void;
    table[2] = drop_reference as *const c_void;
    table[3] = window as *const c_void;
    table[4] = done;
    table[8] = status as *const c_void;
    table[9] = done;
    table[11] = browse as *const c_void;
    table[16] = done;
    &raw const *create(table) as u64
}

/// Handles messages for a while.
unsafe fn pump(ms: u64) {
    const ALL: u32 = 0x4FF;
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    unsafe {
        while std::time::Instant::now() < end {
            let mut message = [0; 6];
            while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            MsgWaitForMultipleObjects(0, 0, 0, 20, ALL);
        }
    }
}

// --- What is looked at ---

/// The names, in the order in which they are seen.
unsafe fn names(view: u64) -> Vec<String> {
    type Count = unsafe extern "system" fn(u64, u32, *mut i32) -> i32;
    type Item = unsafe extern "system" fn(u64, i32, *mut u64) -> i32;
    unsafe {
        let mut count = 0;
        method::<Count>(view, 7)(view, 2, &mut count);
        (0..count)
            .map(|at| {
                let mut child = 0;
                method::<Item>(view, 6)(view, at, &mut child);
                let whole = ILCombine(CURRENT.load(Relaxed), child);
                let name = name_of(whole);
                ILFree(whole);
                ILFree(child);
                name
            })
            .collect()
    }
}

unsafe fn chosen(view: u64) -> Vec<String> {
    type Next = unsafe extern "system" fn(u64, i32, *mut i32) -> i32;
    let names = unsafe { names(view) };
    let (mut at, mut all) = (-1, Vec::new());
    unsafe {
        while method::<Next>(view, 31)(view, at, &mut at) == S_OK {
            all.push(names[at as usize].clone());
        }
    }
    all
}

/// The columns of the folder and what they say about each thing.
unsafe fn columns(folder: u64, children: &[&str]) {
    #[repr(C)]
    struct Details {
        format: i32,
        width: i32,
        text: StrRet,
    }
    type Text = unsafe extern "system" fn(u64, u64, u32, *mut Details) -> i32;
    type Parse = unsafe extern "system" fn(u64, u64, u64, *const u16, u64, *mut u64, u64) -> i32;
    unsafe {
        let folder = ask(folder, &FOLDER_2);
        let read = |child: u64, column: u32| {
            let mut details = Details {
                format: 0,
                width: 0,
                text: StrRet {
                    kind: 0,
                    value: Value { offset: 0 },
                },
            };
            let status = method::<Text>(folder, 18)(folder, child, column, &mut details);
            if status != S_OK {
                return format!("{status:#x}");
            }
            let mut text = ptr::null_mut();
            StrRetToStrW(&mut details.text, child, &mut text);
            taken(text).unwrap_or_default()
        };
        println!(
            "columnas: {:?}",
            [0, 1, 2, 3, 4].map(|column| read(0, column))
        );
        for name in children {
            let mut child = 0;
            method::<Parse>(folder, 3)(folder, 0, 0, w(name).as_ptr(), 0, &mut child, 0);
            println!("{:?}", [0, 1, 2].map(|column| read(child, column)));
            ILFree(child);
        }
        release(folder);
    }
}

unsafe fn key(view: u64, key: u64) -> i32 {
    type Key = unsafe extern "system" fn(u64, *const [u64; 6]) -> i32;
    const DOWN: u64 = 0x100;
    let message = [WINDOW.load(Relaxed), DOWN, key, 0, 0, 0];
    unsafe { method::<Key>(view, 5)(view, &message) }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Sorted {
    group: Guid,
    number: u32,
    direction: i32,
}

unsafe fn sort(view: u64, number: u32, direction: i32) {
    type Sort = unsafe extern "system" fn(u64, *const Sorted, i32) -> i32;
    let group = id(0xB725F130_47EF_101A_A5F1_02608C9EEBAC);
    let sorted = Sorted {
        group,
        number,
        direction,
    };
    unsafe {
        let status = method::<Sort>(view, 27)(view, &sorted, 1);
        println!("orden {number} {direction}: {status:#x} {:?}", names(view));
    }
}

unsafe fn select(view: u64, child: &Path, how: u32) -> i32 {
    type Select = unsafe extern "system" fn(u64, u64, u32) -> i32;
    unsafe {
        let list = list_of(child);
        let status = method::<Select>(view, 14)(view, ILFindLastID(list), how);
        ILFree(list);
        pump(50);
        status
    }
}

/// `STORAGE` with the number of each property.
fn property(number: u32) -> (Guid, u32) {
    (id(0xB725F130_47EF_101A_A5F1_02608C9EEBAC), number)
}

/// What is read in the list that is in a window: the titles of the groups, with the items of each
/// one, and the names.
unsafe fn shown(inside: u64) -> (Vec<(String, i32, u32)>, Vec<String>) {
    const COUNT: u32 = 0x1004;
    const TEXT: u32 = 0x1073;
    const GROUP_COUNT: u32 = 0x1098;
    const GROUP_AT: u32 = 0x1099;
    const HAS_GROUPS: u32 = 0x10AF;
    unsafe {
        let class = w("SysListView32");
        let view = match inside {
            0 => 0,
            _ => FindWindowExW(inside, 0, w("SHELLDLL_DefView").as_ptr(), ptr::null()),
        };
        let inside = if view != 0 { view } else { inside };
        let list = FindWindowExW(inside, 0, class.as_ptr(), ptr::null());
        let mut groups = Vec::new();
        if SendMessageW(list, HAS_GROUPS, 0, 0) != 0 {
            for at in 0..SendMessageW(list, GROUP_COUNT, 0, 0) {
                let mut title = [0u16; 80];
                // `LVGROUP`, in words: the title, and what is in the group.
                let mut raw = [0u32; 38];
                raw[0] = 152;
                raw[1] = 0x4001;
                raw.as_mut_ptr()
                    .add(2)
                    .cast::<*mut u16>()
                    .write_unaligned(title.as_mut_ptr());
                raw[4] = 80;
                SendMessageW(list, GROUP_AT, at, raw.as_mut_ptr() as u64);
                groups.push((text(&title), raw[31] as i32, raw[32]));
            }
        }
        let names = (0..SendMessageW(list, COUNT, 0, 0)).map(|at| {
            let mut name = [0u16; 80];
            // `LVITEMW`: the text and its position.
            let mut raw = [0u64; 11];
            raw[3] = name.as_mut_ptr() as u64;
            raw[4] = 80;
            SendMessageW(list, TEXT, at, raw.as_mut_ptr() as u64);
            text(&name)
        });
        let names = names.collect();
        (groups, names)
    }
}

/// Puts them in groups by each column, and removes them.
unsafe fn groups(own: u64, window: u64) {
    type Set = unsafe extern "system" fn(u64, *const (Guid, u32), i32) -> i32;
    type Get = unsafe extern "system" fn(u64, *mut (Guid, u32), *mut i32) -> i32;
    unsafe {
        for (number, ascending) in [(10, 1), (12, 1), (12, 0), (4, 1), (14, 1), (99, 1)] {
            let status = method::<Set>(own, 17)(own, &property(number), ascending);
            let (mut now, mut order) = (property(0), 0);
            method::<Get>(own, 18)(own, &mut now, &mut order);
            println!(
                "grupos {number} {ascending}: {status:#x}, son {} {order}",
                now.1
            );
            println!("  {:?}", shown(window));
        }
        let status = method::<Set>(own, 17)(own, ptr::null(), 1);
        println!("sin grupos: {status:#x} {:?}", shown(window));
    }
}

/// The columns, with the object that changes them.
unsafe fn manage(own: u64) {
    type Count = unsafe extern "system" fn(u64, u32, *mut u32) -> i32;
    type Get = unsafe extern "system" fn(u64, u32, *mut (Guid, u32), u32) -> i32;
    type Set = unsafe extern "system" fn(u64, *const (Guid, u32), u32) -> i32;
    type Info = unsafe extern "system" fn(u64, *const (Guid, u32), *mut [u32; 46]) -> i32;
    const ALL: u32 = 1;
    const SHOWN: u32 = 2;
    unsafe {
        let columns = ask(own, &COLUMNS);
        let order = |which: u32| {
            let (mut count, mut all) = (0, [const { ([0; 16], 0) }; 8]);
            method::<Count>(columns, 5)(columns, which, &mut count);
            let status = method::<Get>(columns, 6)(columns, which, all.as_mut_ptr(), count);
            let numbers = all[..count as usize].iter().map(|one| one.1);
            (status, numbers.collect::<Vec<_>>())
        };
        println!("columnas: {:?} {:?}", order(ALL), order(SHOWN));
        let info = |number: u32| {
            let mut info = [0; 46];
            (info[0], info[1]) = (184, 0x1F);
            let status = method::<Info>(columns, 4)(columns, &property(number), &mut info);
            let name: Vec<u16> = info[6..]
                .iter()
                .flat_map(|&c| [c as u16, (c >> 16) as u16])
                .collect();
            println!(
                "  {number}: {status:#x} estado {} ancho {} «{}»",
                info[2],
                info[3],
                text(&name)
            );
        };
        info(12);
        // In reverse and without the type.
        let some = [property(14), property(10), property(12)];
        let status = method::<Set>(columns, 7)(columns, some.as_ptr(), 3);
        println!("pocas: {status:#x} {:?}", order(SHOWN));
        info(4);
        let mut wide = [0; 46];
        (wide[0], wide[1], wide[3]) = (184, 1, 123);
        method::<Info>(columns, 3)(columns, &property(12), &mut wide);
        info(12);
        let all = [property(10), property(12), property(4), property(14)];
        let status = method::<Set>(columns, 7)(columns, all.as_ptr(), 4);
        println!("todas: {status:#x} {:?}", order(SHOWN));
        wide[3] = -1_i32 as u32;
        method::<Info>(columns, 3)(columns, &property(12), &mut wide);
        info(12);
        release(columns);
    }
}

#[repr(C)]
struct Settings {
    mode: u32,
    flags: u32,
}

const DETAILS: u32 = 4;

unsafe fn try_view(view: u64, folder: u64, root: &Path) {
    type Get = unsafe extern "system" fn(u64, u32, *const Guid, *mut u64) -> i32;
    type Mode = unsafe extern "system" fn(u64, u32) -> i32;
    type Current = unsafe extern "system" fn(u64, *mut Settings) -> i32;
    const SELECT_ONLY: u32 = 1 | 4 | 8 | 0x10;
    unsafe {
        let own = ask(view, &FOLDER_VIEW);
        println!("vista: {:?}", names(own));
        columns(folder, &["Notas", "a2.txt", "grande.bin"]);
        for (number, direction) in [(12, -1), (12, 1), (4, 1), (10, -1), (10, 1)] {
            sort(own, number, direction);
        }
        for mode in [1, 2, 3, 6, 9, DETAILS] {
            let status = method::<Mode>(own, 4)(own, mode);
            let mut settings = Settings { mode: 0, flags: 0 };
            method::<Current>(view, 11)(view, &mut settings);
            println!("modo {mode}: {status:#x}, es {}", settings.mode);
        }

        let mut window = 0;
        method::<Object>(view, 3)(view, &mut window);
        groups(own, window);
        manage(own);

        let nothing = STATUS.lock().unwrap().clone();
        let found = select(view, &root.join("a2.txt"), SELECT_ONLY);
        println!(
            "elegir: {found:#x} {:?} «{}»",
            chosen(own),
            STATUS.lock().unwrap()
        );
        println!("sin elegir: «{nothing}»");
        select(view, &root.join("Notas"), 1);
        println!("otro: {:?} «{}»", chosen(own), STATUS.lock().unwrap());
        for (what, id) in [("menú", &MENU), ("varios", &ITEMS)] {
            let mut object = 0;
            let status = method::<Get>(view, 15)(view, 1, id, &mut object);
            println!("{what}: {status:#x}, {}", object != 0);
            if what == "varios" {
                let mut count = 0;
                method::<Number>(object, 7)(object, &mut count);
                println!("  son {count}");
            }
            release(object);
        }

        // Copy and paste in the same folder.
        select(view, &root.join("a2.txt"), SELECT_ONLY);
        type Verb = unsafe extern "system" fn(u64, *const u8) -> i32;
        for verb in [c"copy", c"paste"] {
            let status = method::<Verb>(own, 34)(own, verb.as_ptr().cast());
            println!("{}: {status:#x}", verb.to_string_lossy());
        }
        println!("pegado: {:?} {:?}", names(own), chosen(own));
        println!("F5: {:#x}, A: {:#x}", key(view, 0x74), key(view, 0x41));

        // What changes from outside is seen by itself.
        fs::write(root.join("b nuevo.txt"), "hola").expect("escribir");
        fs::write(root.join("c.oculto"), "hola").expect("escribir");
        pump(1500);
        println!("creado: {:?}", names(own));
        fs::remove_file(root.join("a2 - copia.txt")).expect("borrar");
        pump(1500);
        println!("borrado: {:?} {:?}", names(own), chosen(own));
        release(own);
    }
}

unsafe fn images() {
    type Count = unsafe extern "system" fn(u64, *mut i32) -> i32;
    type Size = unsafe extern "system" fn(u64, *mut i32, *mut i32) -> i32;
    const INDEX_SMALL: u32 = 0x4000 | 1;
    const PRETEND: u32 = 0x10;
    unsafe {
        let mut info = FileInfo {
            icon: 0,
            index: -1,
            attributes: 0,
            name: [0; 260],
            kind: [0; 80],
        };
        let mut index = |name: &str, attributes: u32| {
            let name = w(name);
            let size = size_of::<FileInfo>() as u32;
            let (at, flags) = (name.as_ptr() as u64, INDEX_SMALL | PRETEND);
            let list = SHGetFileInfoW(at, attributes, &mut info, size, flags);
            (list, info.index)
        };
        let [one, other, folder] = [("a.txt", 0x80), ("b.doc", 0x80), ("c", 0x10)]
            .map(|(name, attributes)| index(name, attributes));
        println!(
            "índices: {} {} {}",
            one == other,
            one.0 == folder.0,
            one.1 != folder.1
        );
        for which in 0..6 {
            let (mut list, mut count, mut size) = (0, 0, [0; 2]);
            let status = SHGetImageList(which, &IMAGES, &mut list);
            if list == 0 {
                println!("lista {which}: {status:#x}");
                continue;
            }
            method::<Count>(list, 18)(list, &mut count);
            let [width, height] = &mut size;
            method::<Size>(list, 16)(list, width, height);
            println!(
                "lista {which}: {status:#x}, {size:?}, tiene {}, es la de antes: {}",
                count > folder.1,
                list == one.0
            );
            release(list);
        }
    }
}

// --- The ready-made explorer ---

unsafe extern "system" fn events_query(this: u64, id: *const Guid, target: *mut u64) -> i32 {
    unsafe {
        let is_own = *id == EVENTS || *id == old(0);
        *target = if is_own { this } else { 0 };
        if is_own { S_OK } else { E_NOINTERFACE }
    }
}

unsafe extern "system" fn pending(_: u64, list: u64) -> i32 {
    println!("  va a «{}»", name_of(list));
    S_OK
}

extern "system" fn view_made(_: u64, view: u64) -> i32 {
    println!("  vista nueva: {}", view != 0);
    S_OK
}

unsafe extern "system" fn arrived(_: u64, list: u64) -> i32 {
    CURRENT.store(unsafe { ILClone(list) }, Relaxed);
    println!("  está en «{}»", name_of(list));
    S_OK
}

unsafe extern "system" fn failed(_: u64, list: u64) -> i32 {
    println!("  no va a «{}»", name_of(list));
    S_OK
}

unsafe fn folder_of(list: u64) -> u64 {
    let mut folder = 0;
    unsafe { SHBindToObject(0, list, 0, &FOLDER, &mut folder) };
    folder
}

/// Fills the explorer with things from several places.
unsafe fn fill(browser: u64, parent: u64, folder: u64, lists: &[u64]) {
    type Fill = unsafe extern "system" fn(u64, u64, u32) -> i32;
    type Get = unsafe extern "system" fn(u64, *const Guid, *mut u64) -> i32;
    type With = unsafe extern "system" fn(u64, u64) -> i32;
    type Add = unsafe extern "system" fn(u64, u64, *mut u64) -> i32;
    const SELECT: u32 = 0x100;
    unsafe {
        let fill = method::<Fill>(browser, 15);
        let mut class = [0; 40];
        let mut inside = 0;
        // The explorer window is the only one there is in the program's.
        loop {
            inside = FindWindowExW(parent, inside, ptr::null(), ptr::null());
            if inside == 0 || !shown(inside).1.is_empty() {
                break;
            }
        }
        GetClassNameW(inside, class.as_mut_ptr(), 40);
        println!("llenar en «{}»: {:?}", text(&class), shown(inside).1);
        let status = fill(browser, folder, 0);
        println!("con una carpeta: {status:#x} {:?}", shown(inside).1);
        let mut array = 0;
        SHCreateShellItemArrayFromIDLists(lists.len() as u32, lists.as_ptr(), &mut array);
        let status = fill(browser, array, 0);
        println!("con varias cosas: {status:#x} {:?}", shown(inside).1);
        println!("vaciar: {:#x}", method::<Simple>(browser, 16)(browser));
        pump(500);
        println!("  {:?}", shown(inside).1);

        let status = fill(browser, 0, 0);
        let (mut own, mut results) = (0, 0);
        method::<Get>(browser, 17)(browser, &FOLDER_VIEW, &mut own);
        let found = method::<Get>(own, 5)(own, &RESULTS, &mut results);
        println!("sin nada: {status:#x}, {found:#x}");
        for &list in lists {
            let status = method::<Add>(results, 4)(results, list, ptr::null_mut());
            let again = method::<Add>(results, 4)(results, list, ptr::null_mut());
            println!("  meter: {status:#x} {again:#x}");
        }
        pump(500);
        println!("  {:?}", shown(inside).1);
        let status = method::<With>(results, 6)(results, lists[0]);
        pump(500);
        println!("  quitar: {status:#x} {:?}", shown(inside).1);
        release(results);
        release(own);

        let status = fill(browser, array, SELECT);
        method::<Get>(browser, 17)(browser, &FOLDER_VIEW, &mut own);
        println!(
            "elegir: {status:#x} {:?} {:?}",
            shown(inside).1,
            chosen(own)
        );
        println!("vaciar: {:#x}", method::<Simple>(browser, 16)(browser));
        release(own);
        release(array);
        release(folder);
    }
}

unsafe fn explorer(root: &Path, parent: u64) {
    type Begin = unsafe extern "system" fn(u64, u64, *const [i32; 4], *const Settings) -> i32;
    type Advise = unsafe extern "system" fn(u64, u64, *mut u32) -> i32;
    type Unadvise = unsafe extern "system" fn(u64, u32) -> i32;
    type Browse = unsafe extern "system" fn(u64, u64, u32) -> i32;
    type Get = unsafe extern "system" fn(u64, *const Guid, *mut u64) -> i32;
    const IN_PROCESS: u32 = 1;
    const PARENT: u32 = 0x2000;
    const BACK: u32 = 0x4000;
    const FORWARD: u32 = 0x8000;
    unsafe {
        let mut browser = 0;
        let status = CoCreateInstance(&EXPLORER_CLASS, 0, IN_PROCESS, &EXPLORER, &mut browser);
        println!("explorador: {status:#x}");
        let settings = Settings {
            mode: DETAILS,
            flags: 0,
        };
        let begin = method::<Begin>(browser, 3);
        println!(
            "empezar: {:#x}",
            begin(browser, parent, &[0, 0, 600, 300], &settings)
        );
        let events = create([
            events_query as *const c_void,
            add_reference as *const c_void,
            drop_reference as *const c_void,
            pending as *const c_void,
            view_made as *const c_void,
            arrived as *const c_void,
            failed as *const c_void,
        ]);
        let mut cookie = 0;
        let status = method::<Advise>(browser, 9)(browser, &raw const *events as u64, &mut cookie);
        println!("avisos: {status:#x}");
        let browse = |list: u64, how: u32| {
            let status = method::<Browse>(browser, 13)(browser, list, how);
            let mut view = 0;
            method::<Get>(browser, 17)(browser, &FOLDER_VIEW, &mut view);
            let count = if view != 0 { names(view).len() } else { 0 };
            println!("ir {how:#x}: {status:#x}, se ven {count}");
            if view != 0 {
                release(view);
            }
        };
        let (whole, inside) = (list_of(root), list_of(&root.join("Notas")));
        browse(whole, 0);
        browse(inside, 0);
        browse(0, BACK);
        browse(0, BACK);
        browse(0, FORWARD);
        browse(0, PARENT);
        let file = list_of(&root.join("a2.txt"));
        browse(file, 0);
        fill(browser, parent, folder_of(whole), &[file, inside]);
        println!(
            "quitar avisos: {:#x}",
            method::<Unadvise>(browser, 10)(browser, cookie)
        );
        println!("acabar: {:#x}", method::<Simple>(browser, 4)(browser));
        println!("quedan {}", release(browser));
        for list in [whole, inside, file] {
            ILFree(list);
        }
    }
}

unsafe extern "system" fn procedure(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const DESTROY: u32 = 2;
    if message == DESTROY {
        // SAFETY: it has no requirements.
        unsafe { PostQuitMessage(0) };
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

pub fn run() {
    type Make = unsafe extern "system" fn(u64, u64, *const Guid, *mut u64) -> i32;
    type Create =
        unsafe extern "system" fn(u64, u64, *const Settings, u64, *const [i32; 4], *mut u64) -> i32;
    type Activate = unsafe extern "system" fn(u64, u32) -> i32;
    const VISIBLE_WINDOW: u32 = 0x12CF_0000;
    let root = Path::new(r"C:\vista");
    fs::create_dir_all(root.join("Notas")).expect("crear");
    fs::write(root.join("Notas").join("dentro.txt"), "dentro").expect("escribir");
    for (name, size) in [("a10.txt", 3000), ("a2.txt", 10), ("grande.bin", 1_300_000)] {
        fs::write(root.join(name), vec![b'x'; size]).expect("escribir");
    }
    // SAFETY: the pointers last for the whole call, and the objects, for the whole program.
    unsafe {
        println!("iniciar: {:#x}", OleInitialize(0));
        images();
        let (module, name, title) = (GetModuleHandleW(0), w("Vista"), w("Vista de carpeta"));
        RegisterClassW(&WindowClass {
            style: 0,
            procedure,
            extra: [0; 2],
            module,
            icon: 0,
            cursor: 0,
            background: 6,
            menu: 0,
            name: name.as_ptr(),
        });
        let (class, title) = (name.as_ptr(), title.as_ptr());
        let parent = CreateWindowExW(
            0,
            class,
            title,
            VISIBLE_WINDOW,
            50,
            50,
            640,
            400,
            0,
            0,
            module,
            0,
        );
        WINDOW.store(parent, Relaxed);
        explorer(root, parent);

        let list = list_of(root);
        CURRENT.store(list, Relaxed);
        let (mut folder, mut view, mut child) = (0, 0, 0);
        println!(
            "carpeta: {:#x}",
            SHBindToObject(0, list, 0, &FOLDER, &mut folder)
        );
        let mut again = 0;
        let status = SHGetIDListFromObject(folder, &mut again);
        println!("cuál es: {status:#x} {}", ILIsEqual(list, again));
        println!(
            "crear: {:#x}",
            method::<Make>(folder, 8)(folder, 0, &VIEW, &mut view)
        );
        let settings = Settings {
            mode: DETAILS,
            flags: 0,
        };
        let area = [0, 0, 624, 361];
        let status = method::<Create>(view, 9)(view, 0, &settings, host(), &area, &mut child);
        let mut class = [0; 40];
        GetClassNameW(child, class.as_mut_ptr(), 40);
        println!("ventana: {status:#x} «{}»", text(&class));
        method::<Activate>(view, 7)(view, 2);
        try_view(view, folder, root);
        pump(100);
        println!("vista lista");

        let own = ask(view, &FOLDER_VIEW);
        let mut message = [0; 6];
        let mut last = (Vec::new(), Vec::new(), Vec::new());
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            type Key = unsafe extern "system" fn(u64, *const [u64; 6]) -> i32;
            if method::<Key>(view, 5)(view, &message) != S_OK {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            let mut found = 0;
            if method::<Object>(view, 3)(view, &mut found) != S_OK {
                break;
            }
            let now = (names(own), chosen(own), shown(child).0);
            if now != last {
                println!("hay {:?}, elegido {:?}", now.0, now.1);
                if !now.2.is_empty() {
                    println!("  en {:?}", now.2);
                }
                last = now;
            }
        }
        println!("quitar: {:#x}", method::<Simple>(view, 10)(view));
        release(own);
        println!("quedan {}", release(view));
        println!("carpeta: quedan {}", release(folder));
        OleUninitialize();
    }
    fs::remove_dir_all(root).expect("borrar");
}
