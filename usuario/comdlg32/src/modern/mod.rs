//! The new way of opening and saving (`IFileDialog`): an object that is prepared, shown and says
//! what has been chosen. The window is the same as that of `GetOpenFileName`.
//!
//! What each function answers was checked on Windows 10 with `cuadros.exe compare new`.

pub mod custom;
mod shell;

use crate::dialog::read;
use crate::files::{Filter, Setup, option};
use crate::native::*;
use crate::object::{Object, Table, UNKNOWN, add_reference, guid, interface, method, release};
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::mem::offset_of;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
/// The user has canceled it (`ERROR_CANCELLED`).
const CANCELLED: i32 = 0x8007_04C7_u32 as i32;

const OPEN_CLASS: u128 = 0xDC1C5A9C_E88A_4DDE_A5A1_60F82A20AEF7;
const SAVE_CLASS: u128 = 0xC0B4E2F3_BA21_4773_8DBA_335EC946EB8B;

const FACTORY: u128 = interface(1);
const OLE_WINDOW: u128 = interface(0x114);
const MODAL_WINDOW: u128 = 0xB4DB1657_70D7_485E_8E3E_6FCB5A5C1802;
const DIALOG: u128 = 0x42F85136_DB7E_439C_85F1_E4075D135FC8;
const OPEN_DIALOG: u128 = 0xD57C7288_D4AD_4768_BE02_9D969532D960;
const SAVE_DIALOG: u128 = 0x84BCCD23_5FDE_4CDB_AEA4_AF64B83D78AB;
/// `IFileDialog2`.
const SECOND_DIALOG: u128 = 0x61744FC7_85B5_4791_A9B0_272276309B13;
const CUSTOMIZE: u128 = 0xE6FDD21A_163F_4975_9C8C_A69F1BA37034;
/// `IFileDialogControlEvents`, as `QueryInterface` expects it.
const CONTROL_EVENTS: [u8; 16] = [
    0x42, 0x66, 0x11, 0x36, 0x13, 0xD7, 0x97, 0x4B, 0x9B, 0x83, 0x74, 0x84, 0xA9, 0xD0, 0x04, 0x33,
];

// The object.

/// Someone who is notified.
struct Listener {
    cookie: u32,
    object: u64,
    /// If it also handles the controls, for that; if not, zero.
    controls: u64,
}

pub struct Data {
    saves: bool,
    options: u32,
    types: Vec<Filter>,
    /// Starting from one. Zero is that it has not been set.
    index: u32,
    name: Option<Vec<u16>>,
    extension: Option<Vec<u16>>,
    title: Vec<u16>,
    accept_label: Vec<u16>,
    name_label: Vec<u16>,
    folder: Option<Vec<u16>>,
    default_folder: Option<Vec<u16>>,
    /// Places added by the program, and whether they go first.
    places: Vec<(Vec<u16>, bool)>,
    results: Vec<Vec<u16>>,
    listeners: Vec<Listener>,
    last_cookie: u32,
    /// It is being shown, and in which window.
    is_shown: bool,
    was_shown: bool,
    window: u64,
    /// How many notifications are in progress.
    telling: u32,
    /// What the program closes it with.
    closing: Option<i32>,
    controls: Vec<custom::Control>,
    group: Option<u32>,
    client: u128,
    cancel_label: Vec<u16>,
    root: Option<Vec<u16>>,
}

impl Drop for Data {
    fn drop(&mut self) {
        for listener in &self.listeners {
            // SAFETY: those references are ours.
            unsafe {
                release(listener.controls);
                release(listener.object);
            }
        }
    }
}

/// After what is common to all objects go the tables of the other interfaces. A pointer to one of
/// them is the address of its table.
#[repr(C)]
struct Dialog {
    customize: *const (),
    ole_window: *const (),
    second: *const (),
    data: UnsafeCell<Data>,
}

type Shared = Object<Dialog>;

const CUSTOMIZE_AT: u64 = (offset_of!(Shared, data) + offset_of!(Dialog, customize)) as u64;
const OLE_WINDOW_AT: u64 = (offset_of!(Shared, data) + offset_of!(Dialog, ole_window)) as u64;

const SECOND_AT: u64 = (offset_of!(Shared, data) + offset_of!(Dialog, second)) as u64;

/// What is known about a dialog box. Like the state of the dialogs, it cannot be kept across calls
/// to the program, which can use the object again.
pub fn data<'a>(object: u64) -> &'a mut Data {
    // SAFETY: it is one of our objects and belongs to a single thread.
    unsafe { &mut *Shared::at(object).data.data.get() }
}

fn base_of_custom(this: u64) -> u64 {
    this - CUSTOMIZE_AT
}

fn create(saves: bool) -> u64 {
    let options = option::PATH_EXISTS
        | option::KEEP_FOLDER
        | match saves {
            true => option::OVERWRITE | option::NO_READ_ONLY,
            false => option::FILE_EXISTS,
        };
    let data = Data {
        saves,
        options,
        types: Vec::new(),
        index: 0,
        name: None,
        extension: None,
        title: Vec::new(),
        accept_label: Vec::new(),
        name_label: Vec::new(),
        folder: None,
        default_folder: None,
        places: Vec::new(),
        results: Vec::new(),
        listeners: Vec::new(),
        last_cookie: 0,
        is_shown: false,
        was_shown: false,
        window: 0,
        telling: 0,
        closing: None,
        controls: Vec::new(),
        group: None,
        client: 0,
        cancel_label: Vec::new(),
        root: None,
    };
    let dialog = Dialog {
        customize: (&raw const custom::TABLE).cast(),
        ole_window: (&raw const WINDOW_TABLE).cast(),
        second: (&raw const SECOND_TABLE).cast(),
        data: UnsafeCell::new(data),
    };
    match saves {
        true => Shared::create(&SAVE_TABLE, dialog),
        false => Shared::create(&OPEN_TABLE, dialog),
    }
}

macro_rules! dialog_table {
    ($($own:ident),*) => { Table([
        query as *const (),
        Shared::add_reference as *const (),
        Shared::release as *const (),
        show as *const (),
        set_types as *const (),
        set_index as *const (),
        get_index as *const (),
        advise as *const (),
        unadvise as *const (),
        set_options as *const (),
        get_options as *const (),
        set_default_folder as *const (),
        set_folder as *const (),
        get_folder as *const (),
        get_selection as *const (),
        set_name as *const (),
        get_name as *const (),
        set_title as *const (),
        set_accept_label as *const (),
        set_name_label as *const (),
        get_result as *const (),
        add_place as *const (),
        set_extension as *const (),
        close as *const (),
        set_client as *const (),
        clear_client as *const (),
        set_filter as *const (),
        $($own as *const ()),*
    ]) };
}

static OPEN_TABLE: Table<29> = dialog_table!(get_results, get_selected);
static SAVE_TABLE: Table<32> = dialog_table!(
    set_saved_item,
    no_properties,
    no_collected,
    get_properties,
    apply_properties
);

unsafe extern "system" fn query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    let own = if data(this).saves {
        SAVE_DIALOG
    } else {
        OPEN_DIALOG
    };
    unsafe {
        *target = match guid(id) {
            UNKNOWN | MODAL_WINDOW | DIALOG => this,
            id if id == own => this,
            CUSTOMIZE => this + CUSTOMIZE_AT,
            OLE_WINDOW => this + OLE_WINDOW_AT,
            SECOND_DIALOG => this + SECOND_AT,
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        };
        Shared::add_reference(this);
    }
    S_OK
}

macro_rules! other_interface {
    ($at:expr; $query:ident, $keep:ident, $release:ident) => {
        unsafe extern "system" fn $query(this: u64, id: *const u8, target: *mut u64) -> i32 {
            unsafe { query(this - $at, id, target) }
        }

        unsafe extern "system" fn $keep(this: u64) -> u32 {
            unsafe { Shared::add_reference(this - $at) }
        }

        unsafe extern "system" fn $release(this: u64) -> u32 {
            unsafe { Shared::release(this - $at) }
        }
    };
}

other_interface! { CUSTOMIZE_AT; custom_query, custom_keep, custom_release }
other_interface! { OLE_WINDOW_AT; window_query, window_keep, window_release }

/// `IOleWindow`, through which the program knows which window it is.
static WINDOW_TABLE: Table<5> = Table([
    window_query as *const (),
    window_keep as *const (),
    window_release as *const (),
    get_window as *const (),
    context_help as *const (),
]);

unsafe extern "system" fn get_window(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = data(this - OLE_WINDOW_AT).window };
    S_OK
}

extern "system" fn context_help(_: u64, _enter: i32) -> i32 {
    E_NOTIMPL
}

/// `IFileDialog2`: the same as `IFileDialog`, and two more functions.
macro_rules! second_dialog {
    ($($name:ident($($value:ident: $kind:ty),*);)*) => {
        mod second {
            use super::*;
            $(
                pub unsafe extern "system" fn $name(this: u64, $($value: $kind),*) -> i32 {
                    #[allow(unused_unsafe)]
                    unsafe { super::$name(this - SECOND_AT, $($value),*) }
                }
            )*
        }

        static SECOND_TABLE: Table<29> = Table([
            second_query as *const (),
            second_keep as *const (),
            second_release as *const (),
            $(second::$name as *const (),)*
            set_cancel_label as *const (),
            set_root as *const (),
        ]);
    };
}

other_interface! { SECOND_AT; second_query, second_keep, second_release }

second_dialog! {
    show(owner: u64);
    set_types(count: u32, types: *const [u64; 2]);
    set_index(index: u32);
    get_index(target: *mut u32);
    advise(listener: u64, cookie: *mut u32);
    unadvise(cookie: u32);
    set_options(options: u32);
    get_options(target: *mut u32);
    set_default_folder(item: u64);
    set_folder(item: u64);
    get_folder(target: *mut u64);
    get_selection(target: *mut u64);
    set_name(name: u64);
    get_name(target: *mut *mut u16);
    set_title(title: u64);
    set_accept_label(label: u64);
    set_name_label(label: u64);
    get_result(target: *mut u64);
    add_place(item: u64, side: i32);
    set_extension(extension: u64);
    close(status: i32);
    set_client(client: *const u8);
    clear_client();
    set_filter(filter: u64);
}

unsafe extern "system" fn set_cancel_label(this: u64, label: u64) -> i32 {
    let data = data(this - SECOND_AT);
    data.cancel_label = unsafe { read(label, false) };
    if data.window != 0 {
        crate::files::set_cancel_label(data.window, &data.cancel_label);
    }
    S_OK
}

/// The folder that cannot be left.
unsafe extern "system" fn set_root(this: u64, item: u64) -> i32 {
    if item == 0 {
        return E_INVALIDARG;
    }
    let Some(path) = (unsafe { shell::path(item) }) else {
        return E_INVALIDARG;
    };
    data(this - SECOND_AT).root = Some(path);
    S_OK
}

// What is given to the program.

/// A text that the program frees.
unsafe fn give_text(target: *mut *mut u16, text: Result<Vec<u16>, i32>) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = core::ptr::null_mut();
        let text = match text {
            Ok(text) => crate::dialog::ended(&text),
            Err(status) => return status,
        };
        let block: *mut u16 = CoTaskMemAlloc(text.len() * 2).cast();
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        block.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *target = block;
    }
    S_OK
}

/// A newly made object, or zero if it was not possible.
unsafe fn give_object(target: *mut u64, object: Result<u64, i32>) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let object = object.and_then(|object| if object == 0 { Err(E_FAIL) } else { Ok(object) });
    unsafe { *target = object.unwrap_or(0) };
    object.err().unwrap_or(S_OK)
}

// `IFileDialog`.

unsafe extern "system" fn show(this: u64, owner: u64) -> i32 {
    let data = data(this);
    if data.is_shown {
        return E_UNEXPECTED;
    }
    data.is_shown = true;
    data.was_shown = true;
    data.results.clear();
    data.closing = None;
    if data.index == 0 && !data.types.is_empty() {
        data.index = 1;
    }
    let or_else = |text: &[u16], own: &str| match text.is_empty() {
        true => crate::dialog::units(own),
        false => text.to_vec(),
    };
    let picks_folders = data.options & option::FOLDERS != 0;
    let (title, accept_label, name_label) = match (picks_folders, data.saves) {
        (true, _) => ("Seleccionar carpeta", "&Seleccionar carpeta", "&Carpeta:"),
        (_, true) => ("Guardar como", "&Guardar", "&Nombre:"),
        _ => ("Abrir", "&Abrir", "&Nombre:"),
    };
    let setup = Setup {
        object: this,
        owner,
        saves: data.saves,
        options: data.options,
        types: data.types.clone(),
        index: data.index,
        title: or_else(&data.title, title),
        accept_label: or_else(&data.accept_label, accept_label),
        name_label: or_else(&data.name_label, name_label),
        name: data.name.clone().unwrap_or_default(),
        extension: data.extension.clone(),
        folder: data.folder.clone(),
        default_folder: data.default_folder.clone(),
        places: data.places.clone(),
        client: data.client,
        cancel_label: data.cancel_label.clone(),
        root: data.root.clone(),
    };
    // The program may release the object in a notification.
    unsafe { add_reference(this) };
    let outcome = crate::files::open_modern(setup);
    let data = self::data(this);
    data.is_shown = false;
    data.window = 0;
    custom::closed(this);
    let status = match (data.closing.take(), outcome) {
        (Some(status), _) => status,
        (_, Some(true)) => S_OK,
        (_, Some(false)) => CANCELLED,
        _ => E_FAIL,
    };
    if status != S_OK {
        data.results.clear();
    }
    unsafe { release(this) };
    status
}

/// They can only be set once.
unsafe extern "system" fn set_types(this: u64, count: u32, types: *const [u64; 2]) -> i32 {
    let data = data(this);
    if count == 0 || types.is_null() {
        return E_INVALIDARG;
    }
    if !data.types.is_empty() || data.is_shown {
        return E_UNEXPECTED;
    }
    // SAFETY: they are pairs of texts, and it is said how many there are.
    let types = unsafe { core::slice::from_raw_parts(types, count as usize) };
    let read = |&[label, patterns]: &[u64; 2]| unsafe {
        Filter {
            label: read(label, false),
            patterns: read(patterns, false),
        }
    };
    data.types = types.iter().map(read).collect();
    S_OK
}

/// With the dialog box open it does nothing, as in Windows.
extern "system" fn set_index(this: u64, index: u32) -> i32 {
    let data = data(this);
    if data.types.is_empty() {
        return E_FAIL;
    }
    if !data.is_shown {
        data.index = index.clamp(1, data.types.len() as u32);
    }
    S_OK
}

unsafe extern "system" fn get_index(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = data(this).index };
    S_OK
}

unsafe extern "system" fn advise(this: u64, listener: u64, cookie: *mut u32) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    if listener == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    let mut controls = 0;
    unsafe {
        add_reference(listener);
        let ask = method::<Query>(listener, 0);
        if ask(listener, CONTROL_EVENTS.as_ptr(), &mut controls) != S_OK {
            controls = 0;
        }
        let data = data(this);
        data.last_cookie += 1;
        data.listeners.push(Listener {
            cookie: data.last_cookie,
            object: listener,
            controls,
        });
        *cookie = data.last_cookie;
    }
    S_OK
}

extern "system" fn unadvise(this: u64, cookie: u32) -> i32 {
    let listeners = &mut data(this).listeners;
    let Some(at) = listeners.iter().position(|one| one.cookie == cookie) else {
        return E_INVALIDARG;
    };
    let listener = listeners.remove(at);
    // SAFETY: those references were ours.
    unsafe {
        release(listener.controls);
        release(listener.object);
    }
    S_OK
}

extern "system" fn set_options(this: u64, options: u32) -> i32 {
    let data = data(this);
    if data.is_shown {
        return E_UNEXPECTED;
    }
    data.options = options;
    S_OK
}

unsafe extern "system" fn get_options(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = data(this).options };
    S_OK
}

unsafe extern "system" fn set_default_folder(this: u64, item: u64) -> i32 {
    if item == 0 {
        return E_INVALIDARG;
    }
    let Some(path) = (unsafe { shell::path(item) }) else {
        return E_INVALIDARG;
    };
    data(this).default_folder = Some(path);
    S_OK
}

unsafe extern "system" fn set_folder(this: u64, item: u64) -> i32 {
    if item == 0 {
        return E_INVALIDARG;
    }
    let Some(path) = (unsafe { shell::path(item) }) else {
        return E_INVALIDARG;
    };
    let data = data(this);
    match data.window {
        0 => data.folder = Some(path),
        // The one that was set is still the one for the next time.
        window => crate::files::set_folder(window, path),
    }
    S_OK
}

/// The one being shown, or the one that has been set.
unsafe extern "system" fn get_folder(this: u64, target: *mut u64) -> i32 {
    let data = data(this);
    let folder = match data.window {
        0 => data.folder.clone().or_else(|| data.default_folder.clone()),
        window => crate::files::folder(window),
    };
    unsafe { give_object(target, folder.map(|path| shell::item(&path)).ok_or(E_FAIL)) }
}

/// What is selected or typed with the dialog box open.
fn selection(this: u64) -> Vec<Vec<u16>> {
    match data(this).window {
        0 => Vec::new(),
        window => crate::files::selection(window),
    }
}

unsafe extern "system" fn get_selection(this: u64, target: *mut u64) -> i32 {
    let data = data(this);
    let selected = selection(this);
    // It is what Windows answers after choosing folders.
    if data.was_shown && data.window == 0 && data.options & option::FOLDERS != 0 {
        return unsafe { give_object(target, Err(E_OUTOFMEMORY)) };
    }
    unsafe {
        give_object(
            target,
            selected.first().map(|p| shell::item(p)).ok_or(E_FAIL),
        )
    }
}

unsafe extern "system" fn set_name(this: u64, name: u64) -> i32 {
    let name = unsafe { read(name, false) };
    let data = data(this);
    data.name = Some(name.clone());
    if data.window != 0 {
        crate::files::set_name(data.window, &name);
    }
    S_OK
}

unsafe extern "system" fn get_name(this: u64, target: *mut *mut u16) -> i32 {
    let data = data(this);
    let name = match data.window {
        0 => data.name.clone().ok_or(E_FAIL),
        window => Ok(crate::files::name(window)),
    };
    unsafe { give_text(target, name) }
}

unsafe extern "system" fn set_title(this: u64, title: u64) -> i32 {
    let data = data(this);
    data.title = unsafe { read(title, false) };
    if data.window != 0 {
        crate::dialog::set_text(data.window, &data.title);
    }
    S_OK
}

unsafe extern "system" fn set_accept_label(this: u64, label: u64) -> i32 {
    let data = data(this);
    data.accept_label = unsafe { read(label, false) };
    if data.window != 0 {
        crate::files::set_labels(data.window, Some(&data.accept_label), None);
    }
    S_OK
}

unsafe extern "system" fn set_name_label(this: u64, label: u64) -> i32 {
    let data = data(this);
    data.name_label = unsafe { read(label, false) };
    if data.window != 0 {
        crate::files::set_labels(data.window, None, Some(&data.name_label));
    }
    S_OK
}

/// If several have been chosen they have to be requested with `GetResults`.
unsafe extern "system" fn get_result(this: u64, target: *mut u64) -> i32 {
    let result = match &data(this).results[..] {
        [only] => Ok(shell::item(only)),
        _ => Err(E_UNEXPECTED),
    };
    unsafe { give_object(target, result) }
}

unsafe extern "system" fn add_place(this: u64, item: u64, side: i32) -> i32 {
    const FIRST: i32 = 1;
    if item == 0 {
        return E_INVALIDARG;
    }
    let Some(path) = (unsafe { shell::path(item) }) else {
        return E_INVALIDARG;
    };
    data(this).places.push((path, side == FIRST));
    S_OK
}

unsafe extern "system" fn set_extension(this: u64, extension: u64) -> i32 {
    let extension = unsafe { read(extension, false) };
    let data = data(this);
    data.extension = (!extension.is_empty()).then(|| extension.clone());
    if data.window != 0 {
        crate::files::set_extension(data.window, extension);
    }
    S_OK
}

/// It is only valid while a notification is being handled.
extern "system" fn close(this: u64, status: i32) -> i32 {
    let data = data(this);
    if data.telling > 0 {
        data.closing = Some(status);
    }
    S_OK
}

/// With this each dialog box of the program remembers its folder.
unsafe extern "system" fn set_client(this: u64, client: *const u8) -> i32 {
    if client.is_null() {
        return E_INVALIDARG;
    }
    data(this).client = unsafe { guid(client) };
    S_OK
}

/// Forgets what it remembered with that identifier.
extern "system" fn clear_client(this: u64) -> i32 {
    match data(this).client {
        0 => E_FAIL,
        client => {
            crate::files::forget_folder(client);
            S_OK
        }
    }
}

/// Windows has not handled it since version 7.
extern "system" fn set_filter(_: u64, _filter: u64) -> i32 {
    E_NOTIMPL
}

unsafe fn give_array(target: *mut u64, paths: &[Vec<u16>]) -> i32 {
    let array = match paths.is_empty() {
        true => Err(E_FAIL),
        false => Ok(shell::array(paths)),
    };
    unsafe { give_object(target, array) }
}

unsafe extern "system" fn get_results(this: u64, target: *mut u64) -> i32 {
    unsafe { give_array(target, &data(this).results) }
}

unsafe extern "system" fn get_selected(this: u64, target: *mut u64) -> i32 {
    unsafe { give_array(target, &selection(this)) }
}

/// The file that is saved again: its folder and its name.
unsafe extern "system" fn set_saved_item(this: u64, item: u64) -> i32 {
    if item == 0 {
        return E_INVALIDARG;
    }
    let Some(path) = (unsafe { shell::path(item) }) else {
        return E_INVALIDARG;
    };
    let (folder, name) = crate::files::divided(&path);
    let data = data(this);
    data.folder = folder.or(data.folder.take());
    data.name = Some(name);
    S_OK
}

// The files of windrost have no properties that can be saved.

extern "system" fn no_properties(_: u64, _store: u64) -> i32 {
    E_NOTIMPL
}

extern "system" fn no_collected(_: u64, _list: u64, _with_default: i32) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn get_properties(_: u64, target: *mut u64) -> i32 {
    unsafe { give_object(target, Err(E_NOTIMPL)) }
}

extern "system" fn apply_properties(_: u64, _: u64, _: u64, _: u64, _: u64) -> i32 {
    E_NOTIMPL
}

// The notifications.

/// Calls each of the listeners. Returns the first answer from any of them that is not yes, and
/// closes the dialog box if requested.
fn tell(this: u64, with_controls: bool, call: impl Fn(u64) -> i32) -> i32 {
    let pick = |listener: &Listener| match with_controls {
        true => listener.controls,
        false => listener.object,
    };
    let listeners = data(this).listeners.iter().map(pick);
    let listeners: Vec<u64> = listeners.filter(|&listener| listener != 0).collect();
    // Any of them may stop listening while being notified. SAFETY: they are alive, and each
    // reference is released afterwards.
    listeners
        .iter()
        .for_each(|&one| unsafe { add_reference(one) });
    data(this).telling += 1;
    let mut answer = S_OK;
    for &listener in &listeners {
        let own = call(listener);
        // Whoever does not handle a notification answers that it does not.
        if answer == S_OK && own != E_NOTIMPL {
            answer = own;
        }
    }
    listeners.iter().for_each(|&one| unsafe { release(one) });
    let data = data(this);
    data.telling -= 1;
    if data.closing.is_some() && data.telling == 0 && data.window != 0 {
        // SAFETY: it is the dialog of this object.
        unsafe { EndDialog(data.window, 0) };
    }
    answer
}

fn is_denied(status: i32) -> bool {
    status == S_FALSE || status < 0
}

type Simple = unsafe extern "system" fn(u64, u64) -> i32;
type WithItem = unsafe extern "system" fn(u64, u64, u64) -> i32;
type Question = unsafe extern "system" fn(u64, u64, u64, *mut u32) -> i32;

/// There is a window now.
pub fn opened(this: u64, window: u64) {
    data(this).window = window;
}

/// Whether the program allows going to that folder.
pub fn may_go(this: u64, path: &[u16]) -> bool {
    let is_outside = |root: &Vec<u16>| !crate::files::is_within(path, root);
    if data(this).root.as_ref().is_some_and(is_outside) {
        return false;
    }
    let item = shell::item(path);
    // SAFETY: the listening object lives during the call.
    let status = tell(this, false, |listener| unsafe {
        method::<WithItem>(listener, 4)(listener, this, item)
    });
    // SAFETY: the reference is ours.
    unsafe { release(item) };
    !is_denied(status)
}

fn tell_simple(this: u64, index: usize) -> i32 {
    // SAFETY: the listening object lives during the call.
    tell(this, false, |listener| unsafe {
        method::<Simple>(listener, index)(listener, this)
    })
}

pub fn folder_changed(this: u64) {
    tell_simple(this, 5);
}

pub fn selection_changed(this: u64) {
    tell_simple(this, 6);
}

pub fn type_changed(this: u64, index: u32) {
    data(this).index = index;
    tell_simple(this, 8);
}

/// There is already a file with that name: the program can decide for the user.
pub fn may_overwrite(this: u64, path: &[u16]) -> Option<bool> {
    const ACCEPT: u32 = 1;
    const REFUSE: u32 = 2;
    let item = shell::item(path);
    let response = core::cell::Cell::new(0);
    // SAFETY: the listening object and the number live during the call.
    let status = tell(this, false, |listener| unsafe {
        method::<Question>(listener, 9)(listener, this, item, response.as_ptr())
    });
    // SAFETY: the reference is ours.
    unsafe { release(item) };
    match response.get() {
        _ if status != S_OK => None,
        ACCEPT => Some(true),
        REFUSE => Some(false),
        _ => None,
    }
}

/// The user has chosen. Returns whether the program accepts it. `typed` is what was typed.
pub fn accepted(this: u64, chosen: Vec<Vec<u16>>, typed: Vec<u16>) -> bool {
    let own = data(this);
    own.results = chosen;
    own.name = Some(typed);
    let is_accepted = !is_denied(tell_simple(this, 3)) && data(this).closing.is_none();
    if !is_accepted && data(this).closing != Some(S_OK) {
        data(this).results.clear();
    }
    is_accepted
}

/// What the user does with the program's controls.
#[derive(Clone, Copy)]
enum Event {
    Selected(u32, u32),
    Clicked(u32),
    Checked(u32, bool),
    Opening(u32),
}

fn control_event(this: u64, event: Event) {
    type One = unsafe extern "system" fn(u64, u64, u32) -> i32;
    type Two = unsafe extern "system" fn(u64, u64, u32, u32) -> i32;
    let custom = this + CUSTOMIZE_AT;
    // SAFETY: the listening object lives during the call.
    tell(this, true, |listener| unsafe {
        match event {
            Event::Selected(id, item) => method::<Two>(listener, 3)(listener, custom, id, item),
            Event::Clicked(id) => method::<One>(listener, 4)(listener, custom, id),
            Event::Checked(id, is_checked) => {
                method::<Two>(listener, 5)(listener, custom, id, is_checked as u32)
            }
            Event::Opening(id) => method::<One>(listener, 6)(listener, custom, id),
        }
    });
}

// Who creates them.

static FACTORY_TABLE: Table<5> = Table([
    factory_query as *const (),
    factory_keep as *const (),
    factory_keep as *const (),
    factory_create as *const (),
    factory_lock as *const (),
]);

/// One for opening and one for saving, which last forever.
static FACTORIES: [&Table<5>; 2] = [&FACTORY_TABLE, &FACTORY_TABLE];

unsafe extern "system" fn factory_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let is_own = matches!(guid(id), UNKNOWN | FACTORY);
        *target = if is_own { this } else { 0 };
        if is_own { S_OK } else { E_NOINTERFACE }
    }
}

extern "system" fn factory_keep(_: u64) -> u32 {
    1
}

unsafe extern "system" fn factory_create(
    this: u64,
    outer: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    /// It cannot be part of another object.
    const NO_AGGREGATION: i32 = 0x8004_0110_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if outer != 0 {
            return NO_AGGREGATION;
        }
        let object = create(this == &raw const FACTORIES[1] as u64);
        let status = query(object, id, target);
        release(object);
        status
    }
}

extern "system" fn factory_lock(_: u64, _lock: i32) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const u8,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;
    if class.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let factory = match guid(class) {
            OPEN_CLASS => &raw const FACTORIES[0],
            SAVE_CLASS => &raw const FACTORIES[1],
            _ => return NOT_AVAILABLE,
        };
        factory_query(factory as u64, id, target)
    }
}

/// It stays loaded as long as the program lives.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    S_FALSE
}
