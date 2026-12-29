//! The new way of opening and saving: the COM object `IFileDialog`, with its notifications and the
//! controls added by the program (`IFileDialogCustomize`), and the shell items it returns
//! (`IShellItem`).

use crate::files::{ANSWER, QUIET, STEPS, answer, base, clean, prepare, short};
use crate::*;
use std::cell::{Cell, RefCell};
use std::ptr::null_mut;

/// An identifier, with the numbers in the order in which they are written.
type Id = u128;

const OPEN: Id = 0xDC1C5A9C_E88A_4DDE_A5A1_60F82A20AEF7;
const SAVE: Id = 0xC0B4E2F3_BA21_4773_8DBA_335EC946EB8B;
const UNKNOWN: Id = 0x00000000_0000_0000_C000_000000000046;
const FACTORY: Id = 0x00000001_0000_0000_C000_000000000046;
const MODAL: Id = 0xB4DB1657_70D7_485E_8E3E_6FCB5A5C1802;
const DIALOG: Id = 0x42F85136_DB7E_439C_85F1_E4075D135FC8;
const OPEN_DIALOG: Id = 0xD57C7288_D4AD_4768_BE02_9D969532D960;
const SAVE_DIALOG: Id = 0x84BCCD23_5FDE_4CDB_AEA4_AF64B83D78AB;
const CUSTOMIZE: Id = 0xE6FDD21A_163F_4975_9C8C_A69F1BA37034;
const WINDOW: Id = 0x00000114_0000_0000_C000_000000000046;
const EVENTS: Id = 0x973510DB_7D7F_452B_8975_74A85828D354;
const CONTROL_EVENTS: Id = 0x36116642_D713_4B97_9B83_7484A9D00433;
const ITEM: Id = 0x43826D1E_E718_42EE_BC55_A1E261C37BFE;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: u64, mode: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        class: *const [u8; 16],
        outer: u64,
        context: u32,
        id: *const [u8; 16],
        object: *mut u64,
    ) -> i32;
    fn CoGetClassObject(
        class: *const [u8; 16],
        context: u32,
        server: u64,
        id: *const [u8; 16],
        object: *mut u64,
    ) -> i32;
    fn CoTaskMemFree(block: *mut u16);
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(
        path: *const u16,
        context: u64,
        id: *const [u8; 16],
        item: *mut u64,
    ) -> i32;
    fn SHGetIDListFromObject(object: u64, list: *mut u64) -> i32;
    fn SHCreateItemFromIDList(list: u64, id: *const [u8; 16], item: *mut u64) -> i32;
    fn SHCreateShellItemArrayFromIDLists(count: u32, lists: *const u64, array: *mut u64) -> i32;
    fn SHGetNameFromIDList(list: u64, form: u32, text: *mut *mut u16) -> i32;
    fn ILFree(list: u64);
    fn SHBrowseForFolderW(asked: *mut Browse) -> u64;
    fn SHGetPathFromIDListW(list: u64, target: *mut u16) -> i32;
}

fn guid(id: Id) -> [u8; 16] {
    let mut bytes = id.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

/// Calls function number `$index` of an object.
macro_rules! call {
    ($object:expr, $index:expr $(, $value:expr => $kind:ty)*) => {{
        let object: u64 = $object;
        // SAFETY: the object is alive, and the number and the types are those of its interface.
        unsafe {
            let table = *(object as *const *const u64);
            let function: unsafe extern "system" fn(u64 $(, $kind)*) -> i32 =
                std::mem::transmute(*table.add($index));
            function(object $(, $value)*)
        }
    }};
}

fn release(object: u64) {
    if object != 0 {
        call!(object, 2);
    }
}

/// Another interface of the same object, or zero.
fn other(object: u64, id: Id) -> u64 {
    let mut found = 0;
    call!(object, 0, &guid(id) => *const [u8; 16], &mut found => *mut u64);
    found
}

/// Requests a text that has to be freed.
macro_rules! text {
    ($object:expr, $index:expr $(, $value:expr => $kind:ty)*) => {{
        let mut text: *mut u16 = null_mut();
        let status = call!($object, $index $(, $value => $kind)*, &mut text => *mut *mut u16);
        said(status, text)
    }};
}

/// The text, or the error. Frees it.
fn said(status: i32, text: *mut u16) -> String {
    if status != 0 || text.is_null() {
        return format!("{status:#x}");
    }
    // SAFETY: it is a text that ends in a null, allocated for whoever requests it.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        let found = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        CoTaskMemFree(text);
        format!("«{}»", short(&found))
    }
}

// The shell items.

mod form {
    pub const SHOWN: u32 = 0;
    pub const NAME: u32 = 0x8001_8001;
    pub const WHOLE: u32 = 0x8002_8000;
    pub const EDITED: u32 = 0x8003_1001;
    pub const WHOLE_EDITED: u32 = 0x8004_C000;
    pub const PATH: u32 = 0x8005_8000;
    pub const URL: u32 = 0x8006_8000;
}

fn name_of(item: u64, form: u32) -> String {
    text!(item, 5, form => u32)
}

fn new_item(path: &str) -> Result<u64, i32> {
    let mut item = 0;
    // SAFETY: the text lives during the call.
    let status =
        unsafe { SHCreateItemFromParsingName(wide(path).as_ptr(), 0, &guid(ITEM), &mut item) };
    if status == 0 { Ok(item) } else { Err(status) }
}

/// Item given by a function, or its error.
macro_rules! item {
    ($object:expr, $index:expr $(, $value:expr => $kind:ty)*) => {{
        let mut item = 0;
        match call!($object, $index $(, $value => $kind)*, &mut item => *mut u64) {
            0 => {
                let name = name_of(item, form::PATH);
                release(item);
                name
            }
            status => format!("{status:#x}"),
        }
    }};
}

fn compare_items() {
    println!("cosas del explorador");
    let base = base().display().to_string();
    for path in [
        base.clone(),
        format!("{base}\\uno.txt"),
        format!("{base}\\dentro\\"),
        format!("{base}\\nada.txt"),
        "uno.txt".into(),
        String::new(),
        "C:\\".into(),
    ] {
        println!(" «{}»", short(&path));
        let item = match new_item(&path) {
            Ok(item) => item,
            Err(status) => {
                println!("  {status:#x}");
                continue;
            }
        };
        let is_drive = path.len() == 3;
        for form in [
            form::SHOWN,
            form::NAME,
            form::WHOLE,
            form::EDITED,
            form::WHOLE_EDITED,
            form::PATH,
            form::URL,
        ] {
            // The name of the disk is particular to each one, and the letters of more than one
            // address depend on the test folder.
            if is_drive && (form == form::SHOWN || form == form::EDITED) {
                continue;
            }
            let mut name = name_of(item, form);
            if form == form::URL {
                name = name.rsplit('/').next().unwrap_or("").to_string();
            }
            println!("  {form:#x} {name}");
        }
        /// Copy, move, rename, delete, folder, from the disk and with a stream.
        const ASKED: u32 = 1 | 2 | 0x10 | 0x20 | 0x2000_0000 | 0x4000_0000 | 0x40_0000;
        for asked in [ASKED, 0x2000_0000, 0x4000_0000] {
            let mut attributes = 0;
            let status = call!(item, 6, asked => u32, &mut attributes => *mut u32);
            println!("  atributos {status:#x} {attributes:#x}");
        }
        if !is_drive && !path.is_empty() {
            println!("  en {}", item!(item, 4));
        }
        release(item);
    }

    let items: Vec<u64> = ["", "\\uno.txt", "\\dos.txt", "\\dentro", "\\UNO.TXT"]
        .iter()
        .filter_map(|name| new_item(&format!("{base}{name}")).ok())
        .collect();
    for (a, b) in [(0, 0), (1, 2), (2, 1), (1, 3), (1, 4), (0, 1)] {
        for hint in [0u32, 0x1000_0000] {
            let mut order = 9;
            let status = call!(items[a], 7, items[b] => u64, hint => u32, &mut order => *mut i32);
            println!(" {a} con {b}: {status:#x} {}", order.signum());
        }
    }

    // There and back through identifier lists.
    let lists: Vec<u64> = items[1..4]
        .iter()
        .map(|&item| {
            let mut list = 0;
            // SAFETY: the list is freed afterwards.
            let status = unsafe { SHGetIDListFromObject(item, &mut list) };
            let mut text = null_mut();
            // SAFETY: igual.
            let named = unsafe { SHGetNameFromIDList(list, form::NAME, &mut text) };
            println!(" lista {status:#x} {}", said(named, text));
            list
        })
        .collect();
    let (mut item, mut array) = (0, 0);
    // SAFETY: the lists are alive.
    unsafe {
        let status = SHCreateItemFromIDList(lists[0], &guid(ITEM), &mut item);
        println!(" de la lista {status:#x} {}", name_of(item, form::PATH));
        let status = SHCreateShellItemArrayFromIDLists(3, lists.as_ptr(), &mut array);
        println!(" varias {status:#x}");
    }
    release(item);
    show_array(array);
    let mut found = 0;
    println!(" {:#x}", call!(array, 9, &mut found => *mut u64));
    let mut some = [0u64; 5];
    let mut count = 9;
    for asked in [2, 5, 1] {
        let status =
            call!(found, 3, asked => u32, &mut some => *mut [u64; 5], &mut count => *mut u32);
        println!(" siguientes {asked}: {status:#x} {count}");
        for item in some.iter_mut().take(count as usize) {
            println!("  {}", name_of(std::mem::take(item), form::NAME));
        }
    }
    println!(" {:#x}", call!(found, 5));
    println!(" {:#x}", call!(found, 4, 1 => u32));
    call!(found, 3, 1 => u32, &mut some => *mut [u64; 5], &mut count => *mut u32);
    println!(" {count} {}", name_of(some[0], form::NAME));
    release(found);
    release(array);
    // SAFETY: they were given by `SHGetIDListFromObject`.
    lists.iter().for_each(|&list| unsafe { ILFree(list) });
    items.into_iter().for_each(release);
}

fn show_array(array: u64) {
    if array == 0 {
        return;
    }
    let mut count = 0;
    let status = call!(array, 7, &mut count => *mut u32);
    println!("  {status:#x} {count}");
    for at in 0..=count {
        println!("  {at}: {}", item!(array, 8, at => u32));
    }
}

// The notifications.

/// The two objects that receive notifications are the same one, with a table each.
#[repr(C)]
struct Listener {
    events: &'static [Address; 10],
    controls: &'static [Address; 7],
}

#[derive(Clone, Copy)]
struct Address(#[allow(dead_code)] *const ());

// SAFETY: they are addresses of functions, which do not change.
unsafe impl Sync for Address {}

static LISTENER: Listener = Listener {
    events: &[
        Address(listener_query as *const ()),
        Address(keep as *const ()),
        Address(keep as *const ()),
        Address(on_accept as *const ()),
        Address(on_changing as *const ()),
        Address(on_folder as *const ()),
        Address(on_selection as *const ()),
        Address(on_question as *const ()),
        Address(on_type as *const ()),
        Address(on_question as *const ()),
    ],
    controls: &[
        Address(listener_query as *const ()),
        Address(keep as *const ()),
        Address(keep as *const ()),
        Address(on_item as *const ()),
        Address(on_button as *const ()),
        Address(on_check as *const ()),
        Address(on_opening as *const ()),
    ],
};

thread_local! {
    static SHOWN: Cell<u64> = const { Cell::new(0) };
    static HANDLE: Cell<Handle> = const { Cell::new(0) };
    /// What the program closes the dialog box with on accepting.
    static CLOSED: Cell<Option<i32>> = const { Cell::new(None) };
    static REFUSED: Cell<u32> = const { Cell::new(0) };
    static ACTIONS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
    /// The folder has already been read: Windows does it separately.
    static IS_READY: Cell<bool> = const { Cell::new(false) };
    /// It has been accepted and the effect has not been seen: Windows also does it separately.
    static IS_PENDING: Cell<bool> = const { Cell::new(false) };
    /// The program changes some controls when others are used.
    static IS_CHANGING: Cell<bool> = const { Cell::new(false) };
    static IS_QUIET: Cell<bool> = const { Cell::new(false) };
}

/// What is done with the dialog box open, besides typing names.
#[derive(Clone, Copy)]
enum Action {
    Type(u32),
    Folder(&'static str),
    Extension(&'static str),
    Close(i32),
    Ask,
}

unsafe extern "system" fn listener_query(this: u64, id: *const [u8; 16], found: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let id = *id;
        let start = &raw const LISTENER as u64;
        *found = match () {
            _ if id == guid(EVENTS) || id == guid(UNKNOWN) => start,
            _ if id == guid(CONTROL_EVENTS) => start + 8,
            _ => 0,
        };
        let _ = this;
        if *found == 0 {
            0x8000_4002_u32 as i32
        } else {
            0
        }
    }
}

extern "system" fn keep(_: u64) -> u32 {
    1
}

fn note(text: &str) {
    QUIET.set(0);
    IS_PENDING.set(false);
    if !IS_QUIET.get() {
        println!("    {text}");
    }
}

extern "system" fn on_accept(_: u64, dialog: u64) -> i32 {
    let chosen = item!(dialog, 20);
    note(&format!("aceptar {chosen} {}", text!(dialog, 16)));
    if IS_CHANGING.get() {
        // It is lost on closing.
        let custom = other(dialog, CUSTOMIZE);
        println!("escrito {}", text!(custom, 15, 1 => u32));
        release(custom);
    }
    if let Some(status) = CLOSED.take() {
        println!("    se cierra {:#x}", call!(dialog, 23, status => i32));
        return 1;
    }
    match REFUSED.get() {
        0 => 0,
        left => {
            REFUSED.set(left - 1);
            1
        }
    }
}

extern "system" fn on_changing(_: u64, _dialog: u64, folder: u64) -> i32 {
    IS_READY.set(false);
    note(&format!("va a {}", name_of(folder, form::PATH)));
    0
}

extern "system" fn on_folder(_: u64, dialog: u64) -> i32 {
    IS_READY.set(true);
    note(&format!("carpeta {}", item!(dialog, 13)));
    0
}

/// It arrives when the list is filled, and how many times is not defined.
extern "system" fn on_selection(_: u64, _dialog: u64) -> i32 {
    QUIET.set(0);
    0
}

extern "system" fn on_type(_: u64, dialog: u64) -> i32 {
    let mut index = 0;
    call!(dialog, 6, &mut index => *mut u32);
    note(&format!("tipo {index}"));
    0
}

/// Another program is using it, or it already exists: let the dialog box ask.
extern "system" fn on_question(_: u64, _dialog: u64, item: u64, response: *mut u32) -> i32 {
    note(&format!("¿se reemplaza {}?", name_of(item, form::PATH)));
    IS_PENDING.set(true);
    // SAFETY: it is one of the caller's numbers.
    unsafe { *response = 0 };
    0
}

extern "system" fn on_item(_: u64, _custom: u64, control: u32, item: u32) -> i32 {
    note(&format!("control {control}: elemento {item}"));
    0
}

extern "system" fn on_button(_: u64, _custom: u64, control: u32) -> i32 {
    note(&format!("control {control}: pulsado"));
    0
}

extern "system" fn on_check(_: u64, custom: u64, control: u32, checked: i32) -> i32 {
    note(&format!("control {control}: marcado {checked}"));
    if IS_CHANGING.get() {
        call!(custom, 12, 4 => u32, wide("Otro texto").as_ptr() => *const u16);
    }
    0
}

extern "system" fn on_opening(_: u64, custom: u64, control: u32) -> i32 {
    note(&format!("control {control}: se abre"));
    if IS_CHANGING.get() {
        for (id, item) in [(7, "Siete"), (8, "Ocho"), (9, "Nueve")] {
            call!(custom, 19, control => u32, id => u32, wide(item).as_ptr() => *const u16);
        }
    }
    0
}

// The dialog boxes.

/// Without types, `SetFileTypes` is not called.
const TYPES: [(&str, &str); 3] = [
    ("Textos", "*.txt"),
    ("Imágenes", "*.png;*.bmp"),
    ("Todos", "*.*"),
];

#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    save: bool,
    /// Flags that are added and that are removed.
    add: u32,
    remove: u32,
    has_types: bool,
    index: u32,
    file: &'static str,
    extension: &'static str,
    typed: &'static [&'static str],
    actions: &'static [Action],
    refused: u32,
    closed: Option<i32>,
}

const PLAIN: Case = Case {
    name: "",
    save: false,
    add: 0,
    remove: 0,
    has_types: true,
    index: 0,
    file: "",
    extension: "",
    typed: &[],
    actions: &[],
    refused: 0,
    closed: None,
};

mod option {
    pub const OVERWRITE: u32 = 0x2;
    pub const FOLDERS: u32 = 0x20;
    pub const MULTIPLE: u32 = 0x200;
    pub const PATH_EXISTS: u32 = 0x800;
    pub const FILE_EXISTS: u32 = 0x1000;
    pub const CREATE: u32 = 0x2000;
}

fn create(class: Id, id: Id) -> Result<u64, i32> {
    const IN_PROCESS: u32 = 1;
    let mut object = 0;
    // SAFETY: the pointers are valid.
    let status = unsafe { CoCreateInstance(&guid(class), 0, IN_PROCESS, &guid(id), &mut object) };
    if status == 0 { Ok(object) } else { Err(status) }
}

fn set_types(dialog: u64) -> i32 {
    let texts: Vec<[Vec<u16>; 2]> = TYPES.iter().map(|(a, b)| [wide(a), wide(b)]).collect();
    let types: Vec<[*const u16; 2]> = texts
        .iter()
        .map(|[a, b]| [a.as_ptr(), b.as_ptr()])
        .collect();
    call!(dialog, 4, types.len() as u32 => u32, types.as_ptr() => *const [*const u16; 2])
}

/// The timer: waits for the dialog box to be idle and does the next thing.
unsafe extern "system" fn tick(_: Handle, _: u32, timer: u64, _: u32) {
    let shown = SHOWN.get();
    if shown == 0 {
        // SAFETY: it is this thread's timer.
        unsafe { KillTimer(0, timer) };
        return;
    }
    let window = other(shown, WINDOW);
    let mut handle = 0;
    if window != 0 {
        call!(window, 3, &mut handle => *mut u64);
        release(window);
    }
    if handle == 0 {
        return;
    }
    if HANDLE.replace(handle) != handle {
        hide(handle);
    }
    // SAFETY: it is the window of the dialog box, from this thread.
    unsafe { answer(handle) };
    // How many times in a row it has to be idle. Accepting may have no effect.
    let still = if IS_PENDING.get() { 30 } else { 5 };
    if !IS_READY.get() || QUIET.replace(QUIET.get() + 1) < still {
        return;
    }
    QUIET.set(0);
    IS_PENDING.set(false);
    if let Some(action) = next_action() {
        act(shown, action);
        return;
    }
    let next = STEPS.with_borrow_mut(|steps| match steps.len() {
        0 => None,
        _ => Some(steps.remove(0)),
    });
    let command = match next {
        Some(text) => {
            println!("   se escribe «{}»", short(&narrow(&text)));
            call!(shown, 15, text.as_ptr() => *const u16);
            IS_PENDING.set(true);
            OK
        }
        None => {
            println!("   se cancela");
            CANCEL
        }
    };
    // SAFETY: no lleva punteros.
    unsafe { PostMessageW(handle, COMMAND, command, 0) };
}

fn next_action() -> Option<Action> {
    ACTIONS.with_borrow_mut(|actions| match actions.len() {
        0 => None,
        _ => Some(actions.remove(0)),
    })
}

fn act(dialog: u64, action: Action) {
    let done = match action {
        Action::Type(index) => {
            println!("   se pone el tipo {index}");
            call!(dialog, 5, index => u32)
        }
        Action::Folder(name) => {
            println!("   se va a «{name}»");
            let Ok(folder) = new_item(&format!("{}\\{name}", base().display())) else {
                return;
            };
            IS_PENDING.set(true);
            let done = call!(dialog, 12, folder => u64);
            release(folder);
            done
        }
        Action::Extension(extension) => {
            println!("   se pone la extensión «{extension}»");
            call!(dialog, 22, wide(extension).as_ptr() => *const u16)
        }
        Action::Close(status) => {
            println!("   se cierra con {status:#x}");
            call!(dialog, 23, status => i32)
        }
        Action::Ask => {
            println!("   abierto");
            let mut options = 0;
            println!("   tipos {:#x}", set_types(dialog));
            println!("   señales {:#x}", call!(dialog, 9, 0x1808 => u32));
            println!("   {:#x}", call!(dialog, 10, &mut options => *mut u32));
            println!("   carpeta {}", item!(dialog, 13));
            println!("   nombre {}", text!(dialog, 16));
            println!("   resultado {}", item!(dialog, 20));
            println!("   otra vez {:#x}", call!(dialog, 3, 0 => u64));
            0
        }
    };
    if done != 0 {
        println!("   {done:#x}");
    }
}

fn show(dialog: u64) -> i32 {
    QUIET.set(0);
    HANDLE.set(0);
    IS_READY.set(false);
    IS_PENDING.set(false);
    SHOWN.set(dialog);
    // SAFETY: the timer stops when there is no dialog box any more.
    unsafe { SetTimer(0, 0, 40, tick as *const () as u64) };
    let status = call!(dialog, 3, 0 => u64);
    SHOWN.set(0);
    status
}

fn try_case(case: &Case) {
    println!("{}", case.name);
    let (class, id) = match case.save {
        true => (SAVE, SAVE_DIALOG),
        false => (OPEN, OPEN_DIALOG),
    };
    let dialog = match create(class, id) {
        Ok(dialog) => dialog,
        Err(status) => {
            println!("  {status:#x}");
            return;
        }
    };
    let base_path = base().display().to_string();
    STEPS.set(
        case.typed
            .iter()
            .map(|text| wide(&text.replace("<base>", &base_path)))
            .collect(),
    );
    ACTIONS.set(case.actions.to_vec());
    REFUSED.set(case.refused);
    CLOSED.set(case.closed);
    let mut options = 0;
    call!(dialog, 10, &mut options => *mut u32);
    call!(dialog, 9, (options | case.add) & !case.remove => u32);
    if case.has_types {
        set_types(dialog);
    }
    if case.index != 0 {
        call!(dialog, 5, case.index => u32);
    }
    if !case.file.is_empty() {
        call!(dialog, 15, wide(case.file).as_ptr() => *const u16);
    }
    if !case.extension.is_empty() {
        call!(dialog, 22, wide(case.extension).as_ptr() => *const u16);
    }
    let folder = new_item(&base_path).unwrap_or(0);
    call!(dialog, 12, folder => u64);
    release(folder);
    let mut cookie = 0;
    let status = call!(dialog, 7, &raw const LISTENER as u64 => u64, &mut cookie => *mut u32);
    if status != 0 || cookie == 0 {
        println!("  sin avisos: {status:#x}");
    }
    let status = show(dialog);
    println!("  = {status:#x}");
    println!("  {}", item!(dialog, 20));
    if !case.save {
        let mut array = 0;
        let status = call!(dialog, 27, &mut array => *mut u64);
        println!("  varios {status:#x}");
        show_array(array);
        release(array);
    }
    let mut index = 0;
    call!(dialog, 6, &mut index => *mut u32);
    println!("  tipo {index} nombre {}", text!(dialog, 16));
    println!("  carpeta {}", item!(dialog, 13));
    println!("  elegido {}", item!(dialog, 14));
    println!("  {:#x}", call!(dialog, 8, cookie => u32));
    release(dialog);
}

/// What they reply without being opened.
fn compare_closed() {
    for (name, class, id) in [("abrir", OPEN, OPEN_DIALOG), ("guardar", SAVE, SAVE_DIALOG)] {
        println!("{name}, sin abrirlo");
        let dialog = match create(class, id) {
            Ok(dialog) => dialog,
            Err(status) => {
                println!("  {status:#x}");
                continue;
            }
        };
        for (name, id) in [
            ("IUnknown", UNKNOWN),
            ("IModalWindow", MODAL),
            ("IFileDialog", DIALOG),
            ("IFileOpenDialog", OPEN_DIALOG),
            ("IFileSaveDialog", SAVE_DIALOG),
            ("IFileDialogCustomize", CUSTOMIZE),
            ("IOleWindow", WINDOW),
            ("IShellItem", ITEM),
        ] {
            let found = other(dialog, id);
            // They all lead to the same `IUnknown`.
            let (one, same) = (
                other(dialog, UNKNOWN),
                match found {
                    0 => 0,
                    found => other(found, UNKNOWN),
                },
            );
            println!("  {name}: {} {}", found != 0, found != 0 && one == same);
            release(one);
            release(same);
            release(found);
        }
        let mut value = 77;
        println!("  {:#x}", call!(dialog, 10, &mut value => *mut u32));
        println!("  señales {value:#x}");
        println!("  tipo {:#x}", call!(dialog, 6, &mut value => *mut u32));
        println!("  {value}");
        println!("  poner tipo {:#x}", call!(dialog, 5, 1 => u32));
        println!("  nombre {}", text!(dialog, 16));
        println!("  resultado {}", item!(dialog, 20));
        println!("  elegido {}", item!(dialog, 14));
        println!("  ninguno {:#x}", call!(dialog, 4, 0 => u32, 0 => u64));
        println!("  tipos {:#x}", set_types(dialog));
        println!("  tipo {:#x}", call!(dialog, 6, &mut value => *mut u32));
        println!("  {value}");
        println!("  otra vez {:#x}", set_types(dialog));
        for index in [0, 2, 9] {
            println!("  poner {index} {:#x}", call!(dialog, 5, index => u32));
            println!("  tipo {:#x}", call!(dialog, 6, &mut value => *mut u32));
            println!("  {value}");
        }
        call!(dialog, 15, wide("algo").as_ptr() => *const u16);
        println!("  nombre {}", text!(dialog, 16));
        println!("  cerrar {:#x}", call!(dialog, 23, 5 => i32));
        println!("  sin avisar {:#x}", call!(dialog, 8, 55 => u32));
        let folder = new_item(&base().display().to_string()).unwrap_or(0);
        println!("  carpeta {:#x}", call!(dialog, 12, folder => u64));
        println!("  carpeta {}", item!(dialog, 13));
        println!("  otra {:#x}", call!(dialog, 11, folder => u64));
        println!("  sitio {:#x}", call!(dialog, 21, folder => u64, 0 => u32));
        release(folder);
        println!(
            "  título {:#x}",
            call!(dialog, 17, wide("Título").as_ptr() => *const u16)
        );
        println!(
            "  botón {:#x}",
            call!(dialog, 18, wide("Vale").as_ptr() => *const u16)
        );
        println!(
            "  letrero {:#x}",
            call!(dialog, 19, wide("Cuál").as_ptr() => *const u16)
        );
        println!(
            "  de quién {:#x}",
            call!(dialog, 24, &guid(OPEN) => *const [u8; 16])
        );
        println!("  olvidar {:#x}", call!(dialog, 25));
        if class == OPEN {
            println!("  varios {:#x}", call!(dialog, 27, &mut 0 => *mut u64));
            println!("  marcados {:#x}", call!(dialog, 28, &mut 0 => *mut u64));
        }
        let window = other(dialog, WINDOW);
        let mut handle = 5;
        println!("  ventana {:#x}", call!(window, 3, &mut handle => *mut u64));
        println!("  {handle}");
        release(window);
        println!("  queda {}", call!(dialog, 2));
    }
}

/// The controls added by the program.
fn add_controls(custom: u64) {
    let w = wide;
    let say = |what: &str, status: i32| println!("  {what} {status:#x}");
    say(
        "menú",
        call!(custom, 4, 10 => u32, w("Herramientas").as_ptr() => *const u16),
    );
    say(
        "botón",
        call!(custom, 5, 11 => u32, w("&Pulsa").as_ptr() => *const u16),
    );
    say("lista", call!(custom, 6, 12 => u32));
    say("redondos", call!(custom, 7, 13 => u32));
    say(
        "casilla",
        call!(custom, 8, 14 => u32, w("Con &copia").as_ptr() => *const u16, 1 => i32),
    );
    say(
        "escribir",
        call!(custom, 9, 15 => u32, w("texto").as_ptr() => *const u16),
    );
    say("raya", call!(custom, 10, 16 => u32));
    say(
        "letrero",
        call!(custom, 11, 17 => u32, w("Un letrero").as_ptr() => *const u16),
    );
    say(
        "repetido",
        call!(custom, 5, 11 => u32, w("Otro").as_ptr() => *const u16),
    );
    for (control, items) in [
        (10, &["Uno", "Dos"][..]),
        (12, &["Alto", "Medio", "Bajo"]),
        (13, &["Sí", "No"]),
        (14, &["Nada"]),
    ] {
        for (at, item) in items.iter().enumerate() {
            let id = 100 + at as u32;
            let status =
                call!(custom, 19, control => u32, id => u32, w(item).as_ptr() => *const u16);
            println!("  {control} «{item}» {status:#x}");
        }
    }
}

fn ask_controls(custom: u64) {
    for control in 10..=18 {
        let mut value = 77;
        let status = call!(custom, 13, control => u32, &mut value => *mut u32);
        println!("  {control}: estado {status:#x} {value:#x}");
        let mut value = 77;
        let status = call!(custom, 24, control => u32, &mut value => *mut u32);
        println!("   elegido {status:#x} {value}");
        let mut value = 77;
        let status = call!(custom, 17, control => u32, &mut value => *mut i32);
        println!("   marcado {status:#x} {value}");
        println!("   texto {}", text!(custom, 15, control => u32));
        let mut value = 77;
        let status = call!(custom, 22, control => u32, 101 => u32, &mut value => *mut u32);
        println!("   elemento {status:#x} {value:#x}");
    }
}

fn compare_controls() {
    println!("controles del programa");
    let Ok(dialog) = create(SAVE, DIALOG) else {
        return;
    };
    let custom = other(dialog, CUSTOMIZE);
    if custom == 0 {
        return;
    }
    let w = wide;
    let say = |what: &str, status: i32| println!("  {what} {status:#x}");
    add_controls(custom);
    ask_controls(custom);
    say("elegir", call!(custom, 25, 12 => u32, 102 => u32));
    say("elegir", call!(custom, 25, 13 => u32, 101 => u32));
    say("elegir otro", call!(custom, 25, 12 => u32, 555 => u32));
    say("desmarcar", call!(custom, 18, 14 => u32, 0 => i32));
    say(
        "escribir",
        call!(custom, 16, 15 => u32, w("más").as_ptr() => *const u16),
    );
    say("apagar", call!(custom, 14, 11 => u32, 2 => u32));
    say(
        "esconder",
        call!(custom, 23, 12 => u32, 101 => u32, 0 => u32),
    );
    say("quitar", call!(custom, 20, 13 => u32, 100 => u32));
    say("quitar otra vez", call!(custom, 20, 13 => u32, 100 => u32));
    say("quitar todos", call!(custom, 21, 10 => u32));
    say(
        "cambiar",
        call!(custom, 12, 14 => u32, w("Otra").as_ptr() => *const u16),
    );
    say(
        "cambiar",
        call!(custom, 29, 12 => u32, 100 => u32, w("Más alto").as_ptr() => *const u16),
    );
    say(
        "grupo",
        call!(custom, 26, 30 => u32, w("Grupo").as_ptr() => *const u16),
    );
    say(
        "grupo dentro",
        call!(custom, 26, 31 => u32, w("Otro").as_ptr() => *const u16),
    );
    say(
        "en el grupo",
        call!(custom, 8, 32 => u32, w("Dentro").as_ptr() => *const u16, 0 => i32),
    );
    say("fin", call!(custom, 27));
    say("fin otra vez", call!(custom, 27));
    say("destacar", call!(custom, 28, 32 => u32));
    say("con lista", call!(custom, 3, 40 => u32));
    say(
        "en ella",
        call!(custom, 19, 40 => u32, 200 => u32, w("Normal").as_ptr() => *const u16),
    );
    say(
        "en ella",
        call!(custom, 19, 40 => u32, 201 => u32, w("Solo leer").as_ptr() => *const u16),
    );
    println!(" después");
    ask_controls(custom);
    // With the dialog box open.
    let folder = new_item(&base().display().to_string()).unwrap_or(0);
    call!(dialog, 12, folder => u64);
    release(folder);
    STEPS.set(vec![w("nuevo.txt")]);
    ACTIONS.set(Vec::new());
    IS_QUIET.set(true);
    let mut cookie = 0;
    call!(dialog, 7, &raw const LISTENER as u64 => u64, &mut cookie => *mut u32);
    println!("  = {:#x}", show(dialog));
    IS_QUIET.set(false);
    println!(" cerrado");
    ask_controls(custom);
    release(custom);
    release(dialog);
}

/// One of the parts, or all of them. They are separated so that they can be run at the same time.
pub fn compare(part: Option<&str>) {
    let is_wanted = |name| part.is_none_or(|part| part == name);
    const APARTMENT: u32 = 2;
    let missing = 0x12345678_0000_0000_0000_000000000001;
    let failed = |class, id| match create(class, id) {
        Ok(object) => {
            release(object);
            "vale".into()
        }
        Err(status) => format!("{status:#x}"),
    };
    println!("sin iniciar COM: {}", failed(missing, UNKNOWN));
    prepare();
    // SAFETY: it is closed at the end.
    unsafe { CoInitializeEx(0, APARTMENT) };
    println!("sin clase: {}", failed(missing, UNKNOWN));
    println!("sin interfaz: {}", failed(OPEN, ITEM));
    let mut factory = 0;
    // SAFETY: the pointers are valid.
    let status = unsafe { CoGetClassObject(&guid(OPEN), 1, 0, &guid(FACTORY), &mut factory) };
    println!("fábrica {status:#x}");
    if factory != 0 {
        let mut object = 0;
        let status =
            call!(factory, 3, 0 => u64, &guid(DIALOG) => *const [u8; 16], &mut object => *mut u64);
        println!(" crea {status:#x}");
        release(object);
        release(factory);
    }
    if is_wanted("items") {
        compare_items();
    }
    if is_wanted("closed") {
        compare_closed();
    }
    ANSWER.set(6);
    let must_exist = option::PATH_EXISTS | option::FILE_EXISTS;
    let save = Case {
        save: true,
        ..PLAIN
    };
    for case in [
        Case {
            name: "cancelar",
            ..PLAIN
        },
        Case {
            name: "un nombre",
            typed: &["uno.txt"],
            ..PLAIN
        },
        Case {
            name: "sin extensión",
            typed: &["uno"],
            ..PLAIN
        },
        Case {
            name: "no existe",
            typed: &["nada", "foto.png"],
            ..PLAIN
        },
        Case {
            name: "no existe y da igual",
            remove: must_exist,
            typed: &["nuevo"],
            ..PLAIN
        },
        Case {
            name: "no existe y da igual, con extensión",
            remove: must_exist,
            extension: "txt",
            typed: &["nuevo"],
            ..PLAIN
        },
        Case {
            name: "sin tipos",
            has_types: false,
            typed: &["foto.png"],
            ..PLAIN
        },
        Case {
            name: "cambiar de carpeta",
            typed: &["dentro", "tres.txt"],
            ..PLAIN
        },
        Case {
            name: "ruta relativa",
            typed: &["dentro\\tres.txt"],
            ..PLAIN
        },
        Case {
            name: "ruta entera",
            typed: &["<base>\\dentro\\tres.txt"],
            ..PLAIN
        },
        Case {
            name: "varios",
            add: option::MULTIPLE,
            typed: &["\"uno.txt\" \"dos.txt\""],
            ..PLAIN
        },
        Case {
            name: "varios, uno solo",
            add: option::MULTIPLE,
            typed: &["uno.txt"],
            ..PLAIN
        },
        Case {
            name: "nombre inicial",
            file: "dos.txt",
            index: 2,
            ..PLAIN
        },
        Case {
            name: "crear",
            add: option::CREATE,
            typed: &["nuevo.txt"],
            ..PLAIN
        },
        Case {
            name: "una carpeta",
            has_types: false,
            add: option::FOLDERS,
            typed: &["dentro"],
            ..PLAIN
        },
        Case {
            name: "una carpeta, por su ruta",
            has_types: false,
            add: option::FOLDERS,
            typed: &["<base>\\vacía"],
            ..PLAIN
        },
        Case {
            name: "una carpeta que no existe",
            has_types: false,
            add: option::FOLDERS,
            typed: &["nada"],
            ..PLAIN
        },
        Case {
            name: "la carpeta que se ve",
            has_types: false,
            add: option::FOLDERS,
            typed: &["dentro\\", ""],
            ..PLAIN
        },
        Case {
            name: "el programa se niega",
            typed: &["uno.txt", "dos.txt"],
            refused: 1,
            ..PLAIN
        },
        Case {
            name: "con el cuadro abierto",
            actions: &[
                Action::Ask,
                Action::Type(2),
                Action::Folder("dentro"),
                Action::Type(3),
            ],
            typed: &["tres.txt"],
            ..PLAIN
        },
        Case {
            name: "lo cierra el programa",
            actions: &[Action::Close(0x8000_4005_u32 as i32)],
            ..PLAIN
        },
        Case {
            name: "lo cierra el programa al aceptar",
            typed: &["uno.txt"],
            closed: Some(5),
            ..PLAIN
        },
        Case {
            name: "lo cierra el programa con un error",
            typed: &["uno.txt"],
            closed: Some(0x8000_4005_u32 as i32),
            ..PLAIN
        },
        Case {
            name: "guardar",
            extension: "txt",
            typed: &["nuevo"],
            ..save
        },
        Case {
            name: "guardar sin extensión",
            typed: &["nuevo"],
            ..save
        },
        Case {
            name: "guardar con otra",
            extension: "txt",
            typed: &["nuevo.dat"],
            ..save
        },
        Case {
            name: "guardar con otro tipo",
            index: 2,
            extension: "txt",
            typed: &["nuevo"],
            ..save
        },
        Case {
            name: "guardar con todos",
            index: 3,
            extension: "txt",
            typed: &["nuevo"],
            ..save
        },
        Case {
            name: "guardar encima",
            extension: "txt",
            typed: &["uno"],
            ..save
        },
        Case {
            name: "guardar encima sin preguntar",
            remove: option::OVERWRITE,
            extension: "txt",
            typed: &["uno"],
            ..save
        },
        Case {
            name: "guardar donde no hay carpeta",
            typed: &["nada\\uno.txt"],
            ..save
        },
        Case {
            name: "cambiar de tipo al guardar",
            extension: "txt",
            file: "nuevo.txt",
            actions: &[Action::Type(2), Action::Extension("bmp")],
            typed: &["otro"],
            ..save
        },
    ] {
        if is_wanted(if case.save { "save" } else { "open" }) {
            try_case(&case);
        }
    }
    if is_wanted("save") {
        ANSWER.set(7);
        try_case(&Case {
            name: "no guardar encima",
            typed: &["uno.txt", "nuevo.txt"],
            ..save
        });
    }
    if is_wanted("controls") {
        compare_controls();
    }
    // SAFETY: it was initialized above.
    unsafe { CoUninitialize() };
    clean();
}

/// Opens it for use: `open`, `save`, `folder` or `changes`.
/// `BROWSEINFOW`.
#[repr(C)]
struct Browse {
    owner: u64,
    root: u64,
    name: *mut u16,
    title: *const u16,
    flags: u32,
    callback: unsafe extern "system" fn(u64, u32, u64, u64) -> i32,
    data: u64,
    image: i32,
}

/// Starts in `C:\Pruebas`, and does not want `C:\Windows`.
unsafe extern "system" fn on_browse(window: u64, what: u32, list: u64, data: u64) -> i32 {
    const READY: u32 = 1;
    const CHANGED: u32 = 2;
    const ENABLE: u32 = 0x465;
    const SELECT: u32 = 0x467;
    const ACCEPT_TEXT: u32 = 0x469;
    // SAFETY: the texts end in a null.
    unsafe {
        match what {
            READY => {
                println!("empieza, {data}");
                let folder = wide(r"C:\Windows");
                SendMessageW(window, SELECT, 1, folder.as_ptr() as u64);
                let text = wide("&Esta");
                SendMessageW(window, ACCEPT_TEXT, 0, text.as_ptr() as u64);
            }
            CHANGED => {
                let mut path = [0u16; 260];
                SHGetPathFromIDListW(list, path.as_mut_ptr());
                let path = text_of(&path);
                println!("elige «{path}»");
                let is_good = !path.eq_ignore_ascii_case(r"C:\Windows");
                SendMessageW(window, ENABLE, 0, is_good as u64);
            }
            _ => {}
        }
    }
    0
}

fn text_of(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

/// `SHBrowseForFolderW`, with a function that follows it.
fn browse() {
    let mut name = [0u16; 260];
    let title = wide("Elige una carpeta");
    let mut asked = Browse {
        owner: 0,
        root: 0,
        name: name.as_mut_ptr(),
        title: title.as_ptr(),
        flags: 0x41,
        callback: on_browse,
        data: 77,
        image: 0,
    };
    // SAFETY: everything lives until the end.
    unsafe {
        println!("cuadro de carpetas");
        let list = SHBrowseForFolderW(&mut asked);
        let mut path = [0u16; 260];
        SHGetPathFromIDListW(list, path.as_mut_ptr());
        println!("«{}» «{}»", text_of(&name), text_of(&path));
        ILFree(list);
    }
}

pub fn interactive(arguments: &[&str]) {
    // SAFETY: it is valid for the whole program.
    unsafe { CoInitializeEx(0, 2) };
    let kind = arguments.first().copied().unwrap_or("open");
    if kind == "browse" {
        return browse();
    }
    let class = match kind {
        "save" | "changes" => SAVE,
        _ => OPEN,
    };
    let dialog = match create(class, DIALOG) {
        Ok(dialog) => dialog,
        Err(status) => return println!("{status:#x}"),
    };
    let mut options = 0;
    call!(dialog, 10, &mut options => *mut u32);
    match kind {
        "open" => options |= option::MULTIPLE,
        "folder" => options |= option::FOLDERS,
        _ => {}
    }
    call!(dialog, 9, options => u32);
    if kind != "folder" {
        set_types(dialog);
        call!(dialog, 22, wide("txt").as_ptr() => *const u16);
    }
    let custom = other(dialog, CUSTOMIZE);
    if kind == "save" {
        let w = wide;
        call!(custom, 26, 1 => u32, w("&Letras:").as_ptr() => *const u16);
        call!(custom, 6, 2 => u32);
        for (at, item) in ["UTF-8", "ANSI", "UTF-16"].iter().enumerate() {
            call!(custom, 19, 2 => u32, at as u32 => u32, w(item).as_ptr() => *const u16);
        }
        call!(custom, 25, 2 => u32, 0 => u32);
        call!(custom, 27);
        call!(custom, 8, 3 => u32, w("Con &copia").as_ptr() => *const u16, 1 => i32);
        call!(custom, 5, 4 => u32, w("&Opciones…").as_ptr() => *const u16);
    }
    if kind == "changes" {
        let w = wide;
        IS_CHANGING.set(true);
        call!(custom, 9, 1 => u32, w("").as_ptr() => *const u16);
        call!(custom, 8, 3 => u32, w("Con &copia").as_ptr() => *const u16, 0 => i32);
        call!(custom, 5, 4 => u32, w("Un texto").as_ptr() => *const u16);
        call!(custom, 6, 2 => u32);
    }
    let mut cookie = 0;
    call!(dialog, 7, &raw const LISTENER as u64 => u64, &mut cookie => *mut u32);
    let name = match kind {
        "save" => "guardar",
        "folder" => "carpeta",
        "changes" => "cambios",
        _ => "abrir",
    };
    println!("cuadro nuevo de {name}");
    println!("{:#x}", call!(dialog, 3, 0 => u64));
    if kind == "open" {
        let mut array = 0;
        call!(dialog, 27, &mut array => *mut u64);
        show_array(array);
        release(array);
    } else {
        println!("{}", item!(dialog, 20));
    }
    if kind == "save" {
        let (mut item, mut checked) = (77, 77);
        call!(custom, 24, 2 => u32, &mut item => *mut u32);
        call!(custom, 17, 3 => u32, &mut checked => *mut i32);
        println!("letras {item}, copia {checked}");
    }
    if kind == "changes" {
        let mut item = 77;
        call!(custom, 24, 2 => u32, &mut item => *mut u32);
        println!("elegido {item}");
    }
    release(custom);
    release(dialog);
}
