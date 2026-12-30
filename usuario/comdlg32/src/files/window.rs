//! The open and save window.
//!
//! The controls a program may look for have the usual numbers (`edt1`, `cmb1`, `lst1`…). If the
//! program sets a function of its own, it is given a child dialog, with its template if it brings
//! one, in which it receives the `CDN_*` notifications.

use super::folder::{self, Entry, Kinds, column};
use super::names::{self, extension, join, name_start, parent, resolve, same, trimmed};
use super::{Asked, Filter, everything, flag, known_folder, option, shown};
use crate::dialog::*;
use crate::modern::{self, custom};
use crate::native::*;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

mod id {
    pub const NAME: u64 = 0x480;
    pub const NAME_COMBO: u64 = 0x47C;
    pub const FILTER: u64 = 0x470;
    pub const LIST: u64 = 0x460;
    pub const READ_ONLY: u64 = 0x410;
    pub const PLACES: u64 = 0x4A0;
    pub const ADDRESS: u64 = 0x471;
    pub const TOOLS: u64 = 0x4A1;
    /// Between the border and the places, of the same white.
    pub const EDGE: u64 = 0x4A3;
    pub const NAME_LABEL: u64 = 0x442;
    pub const FILTER_LABEL: u64 = 0x441;
    /// In a program's template, where it wants the usual controls.
    pub const STANDARD: u64 = 0x45F;

    pub const BACK: u64 = 0x4B0;
    pub const FORWARD: u64 = 0x4B1;
    pub const UP: u64 = 0x4B2;
    pub const NEW_FOLDER: u64 = 0x4B3;
}

/// What the program can request from the dialog box (`CDM_*`).
mod cdm {
    pub const SPEC: u32 = 0x464;
    pub const FILE: u32 = 0x465;
    pub const FOLDER: u32 = 0x466;
    pub const FOLDER_LIST: u32 = 0x467;
    pub const SET_TEXT: u32 = 0x468;
    pub const HIDE: u32 = 0x469;
    pub const SET_EXTENSION: u32 = 0x46A;
}

/// What it is notified of (`CDN_*`).
mod cdn {
    pub const READY: i32 = -601;
    pub const SELECTION: i32 = -602;
    pub const FOLDER: i32 = -603;
    pub const HELP: i32 = -605;
    pub const ACCEPT: i32 = -606;
    pub const TYPE: i32 = -607;
}

/// The selection of the list has changed: it is handled when it stops changing.
const SELECTION_CHANGED: u32 = wm::APP + 1;

/// Messages of the common controls.
mod control {
    pub const BUTTON_SIZE: u32 = 0x41E;
    pub const ADD_BUTTONS: u32 = 0x444;
    pub const ENABLE_BUTTON: u32 = 0x401;
    pub const TOOLS_SIZE: u32 = 0x463;

    pub const SET_IMAGES: u32 = 0x1003;
    pub const NEXT: u32 = 0x100C;
    pub const SHOW: u32 = 0x1013;
    pub const HEADER: u32 = 0x101F;
    pub const SET_STATE: u32 = 0x102B;
    pub const SET_COUNT: u32 = 0x102F;
    pub const SET_EXTENDED: u32 = 0x1036;
    pub const ADD_COLUMN: u32 = 0x1061;
    pub const EDIT_NAME: u32 = 0x1076;
    pub const HEADER_SET: u32 = 0x120C;

    pub const TREE_SET_IMAGES: u32 = 0x1109;
    pub const TREE_SELECT: u32 = 0x110B;
    pub const TREE_ROW_HEIGHT: u32 = 0x111B;
    pub const TREE_ADD: u32 = 0x1132;
}

struct State {
    asked: *mut Asked,
    narrow: bool,
    saves: bool,
    /// Empty is the computer, with its drives.
    folder: Vec<u16>,
    entries: Vec<Entry>,
    kinds: Kinds,
    column: i32,
    descending: bool,
    filters: Vec<Filter>,
    /// The one that is set. The first can be the one the program keeps.
    filter: usize,
    has_custom: bool,
    /// A pattern typed by hand takes precedence over that of the list.
    typed_filter: Option<Vec<u16>>,
    extension: Option<Vec<u16>>,
    back: Vec<Vec<u16>>,
    forward: Vec<Vec<u16>>,
    places: Vec<(u64, Vec<u16>)>,
    /// The folder selected in the list, if the last thing done was selecting it.
    picked_folder: Option<Vec<u16>>,
    /// The changes are made by the dialog box, not by the user.
    is_quiet: bool,
    is_selection_pending: bool,
    /// The program has already been notified that it is ready.
    is_ready: bool,
    hook: u64,
    /// What the program's template adds on each side, and where each of its controls was.
    margins: Rect,
    own_controls: Vec<(u64, Rect)>,
    own_size: Point,
    /// The name it opens with.
    initial: Vec<u16>,
    /// The `IFileDialog` object that opened it, or zero.
    modern: u64,
    /// Folders are chosen and not files.
    picks_folders: bool,
    title: Vec<u16>,
    accept_label: Vec<u16>,
    name_label: Vec<u16>,
    /// Places added by the program, and whether they go first.
    own_places: Vec<(Vec<u16>, bool)>,
    /// The extension was set by the program with the dialog box open, and takes precedence over
    /// that of the type.
    is_extension_fixed: bool,
    client: u128,
    cancel_label: Vec<u16>,
}

/// What an `IFileDialog` object requests.
pub struct Setup {
    pub object: u64,
    pub owner: u64,
    pub saves: bool,
    pub options: u32,
    pub types: Vec<Filter>,
    /// Desde uno.
    pub index: u32,
    pub title: Vec<u16>,
    pub accept_label: Vec<u16>,
    pub name_label: Vec<u16>,
    pub name: Vec<u16>,
    pub extension: Option<Vec<u16>>,
    pub folder: Option<Vec<u16>>,
    pub default_folder: Option<Vec<u16>>,
    pub places: Vec<(Vec<u16>, bool)>,
    /// So that each dialog box of the program remembers its folder. Zero is the one for all.
    pub client: u128,
    pub cancel_label: Vec<u16>,
    /// The one that cannot be left.
    pub root: Option<Vec<u16>>,
}

/// The last folder in which something was chosen in this program, by what the dialog box was for.
static LAST: Lock<Vec<(u128, Vec<u16>)>> = Lock::new(Vec::new());

fn last_folder(client: u128) -> Option<Vec<u16>> {
    let last = LAST.lock();
    let found = last.iter().find(|(known, _)| *known == client);
    found.map(|(_, folder)| folder.clone())
}

fn remember_folder(client: u128, folder: Vec<u16>) {
    forget_folder(client);
    LAST.lock().push((client, folder));
}

pub fn forget_folder(client: u128) {
    LAST.lock().retain(|(known, _)| *known != client);
}

const WIDTH: i32 = 680;
const HEIGHT: i32 = 440;
const LEAST: (i32, i32) = (480, 300);

fn asked<'a>(state: &State) -> &'a mut Asked {
    // SAFETY: it is the structure of the program, which waits for the dialog box to finish.
    unsafe { &mut *state.asked }
}

fn is_explorer(state: &State) -> bool {
    asked(state).flags & flag::EXPLORER != 0
}

pub fn open(given: *mut Asked, saves: bool, narrow: bool, file: &[u16]) -> Option<bool> {
    // SAFETY: its size has already been checked.
    let asked = unsafe { &mut *given };
    if asked.flags & flag::CREATE != 0 && !saves {
        asked.flags |= flag::FILE_EXISTS;
    }
    if asked.flags & flag::FILE_EXISTS != 0 {
        asked.flags |= flag::PATH_EXISTS;
    }
    let (mut filters, custom) = unsafe {
        (
            super::read_filters(asked.filter, narrow, usize::MAX),
            match asked.custom_filter {
                0 => Vec::new(),
                // It is a single pair, without an empty text after it.
                at => super::read_filters(at, narrow, 1),
            },
        )
    };
    let has_custom = !custom.is_empty();
    if let Some(first) = custom.into_iter().next() {
        filters.insert(0, first);
    }
    let wanted = asked.filter_index as usize;
    let filter = match has_custom {
        true => wanted,
        false => wanted.saturating_sub(1),
    };
    let start = name_start(file);
    let wanted_folder = unsafe { read(asked.folder, narrow) };
    let caption = unsafe { read(asked.caption, narrow) };
    let (title, accept_label) = match saves {
        true => ("Guardar como", "&Guardar"),
        false => ("Abrir", "&Abrir"),
    };
    let state = State {
        title: match caption.is_empty() {
            true => units(title),
            false => caption,
        },
        accept_label: units(accept_label),
        name_label: units("&Nombre:"),
        asked: given,
        narrow,
        saves,
        folder: first_folder(&file[..start], &wanted_folder, 0),
        entries: Vec::new(),
        kinds: Kinds::new(),
        column: column::NAME,
        descending: false,
        filter: filter.min(filters.len().saturating_sub(1)),
        filters,
        has_custom,
        typed_filter: None,
        extension: (asked.extension != 0).then(|| unsafe { read(asked.extension, narrow) }),
        back: Vec::new(),
        forward: Vec::new(),
        places: Vec::new(),
        picked_folder: None,
        is_quiet: true,
        is_selection_pending: false,
        is_ready: false,
        hook: 0,
        margins: Rect::default(),
        own_controls: Vec::new(),
        own_size: Point::default(),
        initial: file[start..].to_vec(),
        modern: 0,
        picks_folders: false,
        own_places: Vec::new(),
        is_extension_fixed: false,
        client: 0,
        cancel_label: Vec::new(),
    };
    launch(state, asked.owner)
}

/// Opens the dialog box of an `IFileDialog` object. Returns whether it was accepted, or nothing if
/// it could not be opened.
pub fn open_modern(setup: Setup) -> Option<bool> {
    // The same as `GetOpenFileName` would give, with only what is looked at from here. SAFETY: they
    // are numbers and pointers that may be missing.
    let mut asked: Asked = unsafe { core::mem::zeroed() };
    asked.flags = setup.options & option::COMMON | flag::HIDE_READ_ONLY | flag::EXPLORER;
    let folder = match (&setup.folder, &setup.default_folder) {
        (Some(folder), _) if folder.is_empty() || names::is_folder(folder) => folder.clone(),
        (_, Some(folder)) if last_folder(setup.client).is_none() => {
            first_folder(&[], folder, setup.client)
        }
        _ => first_folder(&[], &[], setup.client),
    };
    let folder = match setup.root {
        Some(root) if !names::is_within(&folder, &root) => root,
        _ => folder,
    };
    let last = setup.types.len().saturating_sub(1);
    let state = State {
        asked: &raw mut asked,
        narrow: false,
        saves: setup.saves,
        folder,
        entries: Vec::new(),
        kinds: Kinds::new(),
        column: column::NAME,
        descending: false,
        filters: setup.types,
        filter: (setup.index as usize).saturating_sub(1).min(last),
        has_custom: false,
        typed_filter: None,
        extension: setup.extension,
        back: Vec::new(),
        forward: Vec::new(),
        places: Vec::new(),
        picked_folder: None,
        is_quiet: true,
        is_selection_pending: false,
        is_ready: false,
        hook: 0,
        margins: Rect::default(),
        own_controls: Vec::new(),
        own_size: Point::default(),
        initial: setup.name,
        modern: setup.object,
        picks_folders: setup.options & option::FOLDERS != 0,
        title: setup.title,
        accept_label: setup.accept_label,
        name_label: setup.name_label,
        own_places: setup.places,
        is_extension_fixed: false,
        client: setup.client,
        cancel_label: setup.cancel_label,
    };
    launch(state, setup.owner)
}

fn launch(mut state: State, owner: u64) -> Option<bool> {
    const ALL_CONTROLS: u32 = 0xFFFF;
    // SAFETY: the pointer is valid.
    unsafe { InitCommonControlsEx(&[8, ALL_CONTROLS]) };
    let style = PLAIN | ws::SIZE_FRAME;
    let result = run(owner, style, procedure, &raw mut state as u64);
    match result {
        1 => {
            remember_folder(state.client, state.folder);
            Some(true)
        }
        -1 => None,
        _ => Some(false),
    }
}

/// Where it starts: the folder of the given name, the one the program requests, the last one in
/// which something was chosen, or the documents.
fn first_folder(of_name: &[u16], wanted: &[u16], client: u128) -> Vec<u16> {
    const DOCUMENTS: i32 = 5;
    let current = super::current_folder();
    let usable = |path: &[u16]| {
        let path = resolve(&current, path);
        names::is_folder(&path).then_some(path)
    };
    if !of_name.is_empty()
        && let Some(path) = usable(of_name)
    {
        return path;
    }
    if !wanted.is_empty()
        && let Some(path) = usable(wanted)
    {
        return path;
    }
    let last = last_folder(client).filter(|path| names::is_folder(path));
    last.or_else(|| known_folder(DOCUMENTS).filter(|path| names::is_folder(path)))
        .unwrap_or(current)
}

// Notifications to the program.

/// Sends a notification to the program's dialog. Returns what it answers.
fn tell(dialog: u64, code: i32) -> u64 {
    /// `OFNOTIFYW`.
    #[repr(C)]
    struct Told {
        header: Notice,
        asked: u64,
        file: u64,
    }
    let Some(state) = state::<State>(dialog) else {
        return 0;
    };
    if state.modern != 0 {
        if state.is_ready {
            tell_modern(state.modern, state.filter as u32 + 1, code);
        }
        return 0;
    }
    if state.hook == 0 || !is_explorer(state) || !state.is_ready {
        return 0;
    }
    let mut told = Told {
        header: Notice {
            window: dialog,
            id: 0,
            code,
        },
        asked: state.asked as u64,
        file: 0,
    };
    send(state.hook, wm::NOTIFY, 0, &raw mut told as u64)
}

fn tell_modern(object: u64, index: u32, code: i32) {
    match code {
        cdn::SELECTION => modern::selection_changed(object),
        cdn::FOLDER => modern::folder_changed(object),
        cdn::TYPE => modern::type_changed(object, index),
        _ => {}
    }
}

/// Puts the program's dialog below the usual controls.
fn add_hook(dialog: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let given = asked(state);
    let has_template = given.flags & (flag::TEMPLATE | flag::TEMPLATE_HANDLE) != 0;
    if !is_explorer(state) || given.flags & flag::HOOK == 0 && !has_template {
        return;
    }
    let hook = given.hook.filter(|_| given.flags & flag::HOOK != 0);
    let procedure = Some(hook.unwrap_or(nothing));
    let data = state.asked as u64;
    let narrow = state.narrow;
    // SAFETY: they are the template and the function given by the program.
    let window = unsafe {
        if given.flags & flag::TEMPLATE_HANDLE != 0 {
            let template = match GlobalLock(given.instance) {
                0 => given.instance,
                at => at,
            };
            let instance = crate::module();
            let window = CreateDialogIndirectParamW(
                instance,
                template as *const u16,
                dialog,
                procedure,
                data,
            );
            GlobalUnlock(given.instance);
            window
        } else if given.flags & flag::TEMPLATE != 0 {
            let create = if narrow {
                CreateDialogParamA
            } else {
                CreateDialogParamW
            };
            create(given.instance, given.template, dialog, procedure, data)
        } else {
            const CONTROL: u32 = 0x400;
            let style = ws::CHILD | ws::CLIP_SIBLINGS | CONTROL;
            let template = template(style, ws::EX_CONTROL_PARENT);
            CreateDialogIndirectParamW(crate::module(), template.as_ptr(), dialog, procedure, data)
        }
    };
    let Some(state) = crate::dialog::state::<State>(dialog) else {
        return;
    };
    state.hook = window;
    if window == 0 || !has_template {
        return;
    }
    const FIRST_CHILD: u32 = 5;
    const NEXT: u32 = 2;
    let size = client(window);
    state.own_size = Point {
        x: size.right,
        y: size.bottom,
    };
    // SAFETY: it only reads numbers.
    let mut control = unsafe { GetWindow(window, FIRST_CHILD) };
    while control != 0 {
        state
            .own_controls
            .push((control, place_of(window, control)));
        control = unsafe { GetWindow(control, NEXT) };
    }
    let standard = item(window, id::STANDARD);
    state.margins = match standard {
        0 => Rect {
            bottom: size.bottom,
            ..Rect::default()
        },
        standard => {
            show(standard, false);
            let around = place_of(window, standard);
            Rect {
                left: around.left,
                top: around.top,
                right: size.right - around.right,
                bottom: size.bottom - around.bottom,
            }
        }
    };
    show(window, true);
}

unsafe extern "system" fn nothing(_: u64, _: u32, _: u64, _: u64) -> u64 {
    0
}

/// The program's controls that go to the right of the usual ones or below them move with them.
fn arrange_own(state: &State, whole: &Rect) {
    const LAST: u64 = 1;
    if state.own_controls.is_empty() && state.own_size.y == 0 {
        return;
    }
    let (extra_x, extra_y) = (
        whole.right - state.own_size.x,
        whole.bottom - state.own_size.y,
    );
    // SAFETY: no lleva punteros.
    unsafe {
        let (width, height) = (whole.right, whole.bottom);
        SetWindowPos(state.hook, LAST, 0, 0, width, height, swp::NO_ACTIVATE);
    }
    let right = state.own_size.x - state.margins.right;
    let below = state.own_size.y - state.margins.bottom;
    for (control, area) in &state.own_controls {
        let mut area = *area;
        if area.left >= right && state.margins.right > 0 {
            area.left += extra_x;
            area.right += extra_x;
        }
        if area.top >= below {
            area.top += extra_y;
            area.bottom += extra_y;
        }
        place(*control, &area);
    }
}

// The window.

/// A button bar with only text.
fn add_tools(dialog: u64, buttons: &[(u64, &str)], id: u64, area: Rect) {
    /// `TBBUTTON`.
    #[repr(C)]
    struct Button {
        image: i32,
        command: i32,
        state: u8,
        style: u8,
        reserved: [u8; 6],
        data: u64,
        text: u64,
    }
    const FLAT_LIST: u32 = 0x800 | 0x1000 | 0x8000;
    const FREE: u32 = 0x4 | 0x8 | 0x40;
    const NO_IMAGE: i32 = -2;
    const FIT_TEXT: u8 = 0x10 | 0x40;
    const ENABLED: u8 = 4;
    let bar = add(dialog, "ToolbarWindow32", "", FLAT_LIST | FREE, area, id);
    send(bar, control::BUTTON_SIZE, size_of::<Button>() as u64, 0);
    for (command, text) in buttons {
        let text = wide(text);
        let button = Button {
            image: NO_IMAGE,
            command: *command as i32,
            state: ENABLED,
            style: FIT_TEXT,
            reserved: [0; 6],
            data: 0,
            text: text.as_ptr() as u64,
        };
        send(bar, control::ADD_BUTTONS, 1, &raw const button as u64);
    }
}

/// The width a button bar needs.
fn tools_width(bar: u64) -> i32 {
    let mut size = Point::default();
    send(bar, control::TOOLS_SIZE, 0, &raw mut size as u64);
    size.x
}

fn add_columns(list: u64) {
    /// `LVCOLUMNW`.
    #[repr(C)]
    struct Column {
        mask: u32,
        format: i32,
        width: i32,
        text: u64,
        rest: [u32; 8],
    }
    const RIGHT: i32 = 1;
    let columns = [
        ("Nombre", 185, 0),
        ("Fecha de modificación", 135, 0),
        ("Tipo", 118, 0),
        ("Tamaño", 72, RIGHT),
    ];
    for (at, (text, width, format)) in columns.into_iter().enumerate() {
        let text = wide(text);
        let column = Column {
            mask: 7,
            format,
            width,
            text: text.as_ptr() as u64,
            rest: [0; 8],
        };
        send(
            list,
            control::ADD_COLUMN,
            at as u64,
            &raw const column as u64,
        );
    }
}

fn add_controls(dialog: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let given = asked(state);
    let none = at(0, 0, 10, 10);
    let arrows = [(id::BACK, "←"), (id::FORWARD, "→"), (id::UP, "↑")];
    add_tools(dialog, &arrows, id::TOOLS, none);
    edit(dialog, none, id::ADDRESS, 0);
    add_tools(
        dialog,
        &[(id::NEW_FOLDER, "Nueva carpeta")],
        id::TOOLS + 1,
        none,
    );

    const TREE: u32 = 0x20 | 0x1000 | 0x10 | 0x8000;
    const WHITE: u32 = 6;
    add(dialog, "Static", "", WHITE, none, id::EDGE);
    let style = (0, TREE | ws::TAB_STOP);
    let tree = add_framed(dialog, "SysTreeView32", "", style, none, id::PLACES);
    send(tree, control::TREE_SET_IMAGES, 0, state.kinds.images);
    send(tree, control::TREE_ROW_HEIGHT, 24, 0);
    add_places(tree, state);

    const REPORT: u32 = 1;
    const SINGLE: u32 = 4;
    const LIST: u32 = REPORT | 0x8 | 0x40 | 0x200 | 0x1000;
    const FULL_ROW: u64 = 0x20 | 0x1_0000;
    const SMALL: u64 = 1;
    let single = if given.flags & flag::MULTIPLE == 0 {
        SINGLE
    } else {
        0
    };
    let style = (0, LIST | single | ws::TAB_STOP);
    let list = add_framed(dialog, "SysListView32", "", style, none, id::LIST);
    send(list, control::SET_EXTENDED, FULL_ROW, FULL_ROW);
    send(list, control::SET_IMAGES, SMALL, state.kinds.images);
    add_columns(list);

    let label = add(dialog, "Static", "", 0, none, id::NAME_LABEL);
    set_text(label, &state.name_label);
    let name = edit(dialog, none, id::NAME, 0);
    set_text(name, &state.initial);
    add(dialog, "Static", "&Tipo:", 0, none, id::FILTER_LABEL);
    const DROP_LIST: u32 = 3;
    const ADD_STRING: u32 = 0x143;
    const SET_SELECTED: u32 = 0x14E;
    let style = DROP_LIST | ws::VERTICAL_SCROLL | ws::TAB_STOP;
    let combo = add(
        dialog,
        "ComboBox",
        "",
        style,
        at(0, 0, 100, 240),
        id::FILTER,
    );
    for filter in &state.filters {
        let label = ended(&filter.label);
        send(combo, ADD_STRING, 0, label.as_ptr() as u64);
    }
    send(combo, SET_SELECTED, state.filter as u64, 0);
    if state.filters.is_empty() {
        enable(combo, false);
    }
    if state.modern != 0 {
        custom::build(state.modern, dialog);
        if state.filters.is_empty() || state.picks_folders {
            show(combo, false);
            show(item(dialog, id::FILTER_LABEL), false);
        }
    }

    if given.flags & flag::HIDE_READ_ONLY == 0 && !state.saves {
        let box_ = check_box(dialog, "Abrir como &solo lectura", none, id::READ_ONLY);
        check(box_, given.flags & flag::READ_ONLY != 0);
    }
    if given.flags & flag::SHOW_HELP != 0 {
        button(dialog, "Ay&uda", none, HELP);
    }
    let accept = button(dialog, "", none, OK);
    set_text(accept, &state.accept_label);
    let cancel = button(dialog, "Cancelar", none, CANCEL);
    if !state.cancel_label.is_empty() {
        set_text(cancel, &state.cancel_label);
    }
}

/// The places on the left: the user's folders and the drives.
fn add_places(tree: u64, state: &mut State) {
    /// `TVINSERTSTRUCTW`.
    #[repr(C)]
    struct Added {
        parent: u64,
        after: u64,
        mask: u32,
        item: u64,
        state: u32,
        state_mask: u32,
        text: u64,
        size: i32,
        image: i32,
        selected_image: i32,
        children: i32,
        data: u64,
        rest: [u64; 3],
    }
    const LAST: u64 = 0xFFFF_FFFF_FFFF_0002;
    const TEXT_IMAGES: u32 = 1 | 2 | 0x20;
    let user = [
        ("Escritorio", 0x10),
        ("Documentos", 0x5),
        ("Imágenes", 0x27),
        ("Música", 0xD),
        ("Vídeos", 0xE),
    ];
    let user = user.into_iter().filter_map(|(name, which)| {
        let path = known_folder(which)?;
        names::is_folder(&path).then(|| (units(name), path))
    });
    let (first, last): (Vec<_>, Vec<_>) = state.own_places.iter().partition(|(_, first)| *first);
    let own = |places: Vec<&(Vec<u16>, bool)>| {
        let there = places
            .into_iter()
            .filter(|(path, _)| names::is_folder(path));
        let named = there.map(|(path, _)| match path.len() {
            ..=3 => (path.clone(), path.clone()),
            _ => (path[name_start(path)..].to_vec(), path.clone()),
        });
        named.collect::<Vec<_>>()
    };
    let last = own(last);
    let mut places: Vec<_> = own(first).into_iter().chain(user).collect();
    places.push((units("Este equipo"), Vec::new()));
    places.extend(folder::drives().into_iter().map(|path| {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDriveTypeW(root: *const u16) -> u32;
        }
        // SAFETY: the text ends in a null.
        let kind = match unsafe { GetDriveTypeW(ended(&path).as_ptr()) } {
            2 => "Unidad USB",
            4 => "Unidad de red",
            _ => "Disco local",
        };
        let name = units(&alloc::format!("{kind} ({}:)", shown(&path[..1])));
        (name, path)
    }));
    places.extend(last);
    for (name, path) in places {
        let kind = match path.is_empty() {
            true => state.kinds.of(&units("C:\\"), true),
            false => state.kinds.of(&path, true),
        };
        let (name, image) = (ended(&name), state.kinds.image(kind));
        let added = Added {
            parent: 0,
            after: LAST,
            mask: TEXT_IMAGES,
            item: 0,
            state: 0,
            state_mask: 0,
            text: name.as_ptr() as u64,
            size: 0,
            image,
            selected_image: image,
            children: 0,
            data: 0,
            rest: [0; 3],
        };
        let item = send(tree, control::TREE_ADD, 0, &raw const added as u64);
        state.places.push((item, path));
    }
}

fn arrange(dialog: u64) {
    const PAD: i32 = 10;
    const FIELD: i32 = 24;
    const BUTTON: Point = Point { x: 88, y: 26 };
    const PLACES: i32 = 150;
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let whole = client(dialog);
    arrange_own(state, &whole);
    let Rect {
        left,
        top,
        right,
        bottom,
    } = state.margins;
    // The space for the usual controls.
    let (x, y) = (left, top);
    let (end, base) = (whole.right - right, whole.bottom - bottom);
    let put = |id: u64, area: Rect| place(item(dialog, id), &area);

    let arrows = tools_width(item(dialog, id::TOOLS)).max(60);
    let row = y + 8;
    put(id::TOOLS, at(x + PAD, row, arrows, FIELD));
    let address = x + PAD + arrows + 6;
    put(id::ADDRESS, at(address, row, end - PAD - address, FIELD));
    let row = row + FIELD + 6;
    let new = tools_width(item(dialog, id::TOOLS + 1)).max(100);
    put(id::TOOLS + 1, at(x + PAD, row, new, FIELD));
    let middle = row + FIELD + 6;

    let buttons = base - PAD - BUTTON.y;
    // The controls added by the program go above the buttons.
    let own_width = end - x - 2 * PAD - 4;
    let own = match state.modern {
        0 => 0,
        object => custom::arrange(object, 0, own_width, None),
    };
    let fields = buttons - 10 - FIELD - own;
    if own > 0 {
        custom::arrange(
            state.modern,
            x + PAD + 4,
            own_width,
            Some(fields + FIELD + 8),
        );
    }
    let height = (fields - 12 - middle).max(20);
    const EDGE: i32 = 8;
    put(id::EDGE, at(x, middle, EDGE, height));
    put(id::PLACES, at(x + EDGE, middle, PLACES - EDGE, height));
    put(id::LIST, at(x + PLACES, middle, end - x - PLACES, height));

    let combo = 200;
    put(id::NAME_LABEL, at(x + PAD + 4, fields + 4, 56, 18));
    let name = x + PAD + 64;
    let filter = end - PAD - combo;
    let has_filter = state.modern == 0 || !state.filters.is_empty() && !state.picks_folders;
    let name_end = if has_filter { filter - 44 } else { end - PAD };
    put(id::NAME, at(name, fields, name_end - name, FIELD));
    put(id::FILTER_LABEL, at(filter - 36, fields + 4, 34, 18));
    put(id::FILTER, at(filter, fields, combo, 240));

    let cancel = end - PAD - BUTTON.x;
    put(CANCEL, at(cancel, buttons, BUTTON.x, BUTTON.y));
    let accept = custom::button_width(dialog, &state.accept_label);
    let accept_end = match state.modern {
        0 => cancel - 8,
        object => custom::arrange_buttons(object, cancel - 8, buttons, BUTTON.y, accept),
    };
    put(OK, at(accept_end - accept, buttons, accept, BUTTON.y));
    let mut start = x + PAD;
    if item(dialog, HELP) != 0 {
        put(HELP, at(start, buttons, BUTTON.x, BUTTON.y));
        start += BUTTON.x + 12;
    }
    if item(dialog, id::READ_ONLY) != 0 {
        put(id::READ_ONLY, at(start, buttons + 3, 200, 20));
    }
    redraw(dialog);
}

fn start(dialog: u64, given: u64) {
    keep(dialog, given as *mut State);
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    set_text(dialog, &state.title);
    if state.modern != 0 {
        modern::opened(state.modern, dialog);
    }
    add_controls(dialog);
    add_hook(dialog);
    let Some(state) = crate::dialog::state::<State>(dialog) else {
        return;
    };
    let extra = state.margins;
    let width = WIDTH + extra.left + extra.right;
    let own = match state.modern {
        0 => 0,
        object => custom::arrange(object, 0, WIDTH - 24, None),
    };
    let height = HEIGHT + extra.top + extra.bottom + own;
    fit(dialog, width, height);
    arrange(dialog);
    if !show_folder(dialog) {
        state.folder = Vec::new();
        show_folder(dialog);
    }
    state.is_quiet = false;
    state.is_ready = true;
    if state.modern != 0 {
        if !state.filters.is_empty() {
            tell(dialog, cdn::TYPE);
        }
        modern::may_go(state.modern, &state.folder.clone());
    }
    tell(dialog, cdn::READY);
    tell(dialog, cdn::FOLDER);
    let name = item(dialog, id::NAME);
    // SAFETY: no lleva punteros.
    unsafe { SetFocus(name) };
    select_all(name);
}

fn select_all(edit: u64) {
    const SELECT: u32 = 0xB1;
    send(edit, SELECT, 0, u64::MAX);
}

// The folder being shown.

fn patterns(state: &State) -> Vec<u16> {
    if let Some(typed) = &state.typed_filter {
        return typed.clone();
    }
    state
        .filters
        .get(state.filter)
        .map_or_else(everything, |filter| filter.patterns.clone())
}

/// Reads the folder and shows it. If it cannot be read, everything stays as it was.
fn show_folder(dialog: u64) -> bool {
    let Some(state) = state::<State>(dialog) else {
        return false;
    };
    let patterns = patterns(state);
    let hidden = asked(state).flags & flag::SHOW_HIDDEN != 0;
    let Some(mut entries) = folder::list(&state.folder, &patterns, hidden, &mut state.kinds) else {
        return false;
    };
    if state.picks_folders {
        entries.retain(|entry| entry.is_folder);
    }
    let was_quiet = core::mem::replace(&mut state.is_quiet, true);
    state.entries = entries;
    state.picked_folder = None;
    folder::sort(
        &mut state.entries,
        &state.kinds,
        state.column,
        state.descending,
    );
    let list = item(dialog, id::LIST);
    select(list, -1, false);
    send(list, control::SET_COUNT, state.entries.len() as u64, 0);
    if !state.entries.is_empty() {
        send(list, control::SHOW, 0, 0);
    }
    redraw(list);
    show_sort(list, state.column, state.descending);

    let address = match state.folder.is_empty() {
        true => units("Este equipo"),
        false => state.folder.clone(),
    };
    set_text(item(dialog, id::ADDRESS), &address);
    let place = state
        .places
        .iter()
        .find(|(_, path)| same(path, &state.folder));
    const CARET: u64 = 9;
    let place = place.map_or(0, |(item, _)| *item);
    send(item(dialog, id::PLACES), control::TREE_SELECT, CARET, place);

    let tools = item(dialog, id::TOOLS);
    for (button, enabled) in [
        (id::BACK, !state.back.is_empty()),
        (id::FORWARD, !state.forward.is_empty()),
        (id::UP, !state.folder.is_empty()),
    ] {
        send(tools, control::ENABLE_BUTTON, button, enabled as u64);
    }
    let new = item(dialog, id::TOOLS + 1);
    let has_folder = !state.folder.is_empty();
    send(
        new,
        control::ENABLE_BUTTON,
        id::NEW_FOLDER,
        has_folder as u64,
    );
    state.is_quiet = was_quiet;
    true
}

/// The arrow of the header that it is sorted by.
fn show_sort(list: u64, sorted: i32, descending: bool) {
    /// `HDITEMW`.
    #[repr(C)]
    #[derive(Default)]
    struct Item {
        mask: u32,
        width: i32,
        text: u64,
        bitmap: u64,
        size: i32,
        format: i32,
        rest: [u64; 5],
    }
    const FORMAT: u32 = 4;
    const STRING: i32 = 0x4000;
    const RIGHT: i32 = 1;
    let header = send(list, control::HEADER, 0, 0);
    for column in column::NAME..=column::SIZE {
        let arrow = match (column == sorted, descending) {
            (false, _) => 0,
            (_, false) => 0x400,
            (_, true) => 0x200,
        };
        let side = if column == column::SIZE { RIGHT } else { 0 };
        let item = Item {
            mask: FORMAT,
            format: STRING | side | arrow,
            ..Item::default()
        };
        send(
            header,
            control::HEADER_SET,
            column as u64,
            &raw const item as u64,
        );
    }
}

/// `LVITEMW`.
#[repr(C)]
#[derive(Default)]
struct Row {
    mask: u32,
    row: i32,
    column: i32,
    state: u32,
    state_mask: u32,
    text: u64,
    size: i32,
    image: i32,
    data: u64,
    rest: [u64; 5],
}

const SELECTED: u32 = 2;
const FOCUSED: u32 = 1;

/// Selects a row, or deselects it. -1 is all of them.
fn select(list: u64, row: i32, selected: bool) {
    let state = if selected { SELECTED | FOCUSED } else { 0 };
    let item = Row {
        state,
        state_mask: if selected {
            SELECTED | FOCUSED
        } else {
            SELECTED
        },
        ..Row::default()
    };
    send(
        list,
        control::SET_STATE,
        row as i64 as u64,
        &raw const item as u64,
    );
}

fn selected(list: u64) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = u64::MAX;
    loop {
        at = send(list, control::NEXT, at, SELECTED as u64) as i32 as i64 as u64;
        match usize::try_from(at as i64) {
            Ok(row) => found.push(row),
            Err(_) => return found,
        }
    }
}

/// Changes folder and reports it to the program.
fn go(dialog: u64, path: Vec<u16>) -> bool {
    let Some(state) = state::<State>(dialog) else {
        return false;
    };
    if !may_go(state, &path) {
        return false;
    }
    let before = core::mem::replace(&mut state.folder, path);
    if !show_folder(dialog) {
        let path = core::mem::replace(&mut state.folder, before);
        let text = alloc::format!("No se puede abrir la carpeta:\n{}", shown(&path));
        ask(dialog, &text, WARNING);
        return false;
    }
    if !same(&before, &state.folder) {
        state.back.push(before);
        state.forward.clear();
        show_folder(dialog);
    }
    tell(dialog, cdn::FOLDER);
    true
}

/// The program may not allow changing folder.
fn may_go(state: &State, path: &[u16]) -> bool {
    let is_there = path.is_empty() || names::is_folder(path);
    state.modern == 0 || !state.is_ready || !is_there || modern::may_go(state.modern, path)
}

fn travel(dialog: u64, is_back: bool) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let wanted = if is_back {
        state.back.last()
    } else {
        state.forward.last()
    };
    if wanted.is_some_and(|path| !may_go(state, &path.clone())) {
        return;
    }
    let next = if is_back {
        state.back.pop()
    } else {
        state.forward.pop()
    };
    let Some(next) = next else {
        return;
    };
    let before = core::mem::replace(&mut state.folder, next);
    match is_back {
        true => state.forward.push(before),
        false => state.back.push(before),
    }
    if !show_folder(dialog) {
        state.folder = Vec::new();
        show_folder(dialog);
    }
    tell(dialog, cdn::FOLDER);
}

fn go_up(dialog: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    if state.folder.is_empty() {
        return;
    }
    let from = state.folder.clone();
    let above = match from.len() {
        ..=3 => Vec::new(),
        _ => parent(&from).unwrap_or_default(),
    };
    if !go(dialog, above) {
        return;
    }
    // The folder one comes from is left selected.
    let name = match from.len() {
        ..=3 => from,
        _ => from[name_start(&from)..].to_vec(),
    };
    if let Some(row) = state
        .entries
        .iter()
        .position(|entry| same(&entry.name, &name))
    {
        let list = item(dialog, id::LIST);
        select(list, row as i32, true);
        send(list, control::SHOW, row as u64, 0);
    }
}

/// What is selected in the list goes to the name.
fn selection_changed(dialog: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    state.is_selection_pending = false;
    let rows = selected(item(dialog, id::LIST));
    let rows = rows.iter().filter_map(|&row| state.entries.get(row));
    let (folders, files): (Vec<&Entry>, Vec<&Entry>) = rows.partition(|entry| entry.is_folder);
    state.picked_folder = match (&folders[..], files.is_empty()) {
        ([only], true) => Some(only.name.clone()),
        _ => None,
    };
    let text = match &files[..] {
        [] if state.picks_folders => state.picked_folder.clone(),
        [] => None,
        [only] => Some(only.name.clone()),
        several => {
            let quoted = several.iter().map(|entry| {
                let name = shown(&entry.name);
                alloc::format!("\"{name}\"")
            });
            let quoted: Vec<String> = quoted.collect();
            Some(units(&quoted.join(" ")))
        }
    };
    if let Some(text) = text {
        state.is_quiet = true;
        set_text(item(dialog, id::NAME), &text);
        state.is_quiet = false;
    }
    tell(dialog, cdn::SELECTION);
}

fn new_folder(dialog: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let name = (1..).map(|number| match number {
        1 => String::from("Nueva carpeta"),
        _ => alloc::format!("Nueva carpeta ({number})"),
    });
    let mut free = name.map(|name| units(&name));
    let Some(name) = free.find(|name| !names::exists(&join(&state.folder, name))) else {
        return;
    };
    let path = ended(&join(&state.folder, &name));
    // SAFETY: the text ends in a null.
    if unsafe { CreateDirectoryW(path.as_ptr(), 0) } == 0 {
        ask(dialog, "No se puede crear la carpeta aquí.", WARNING);
        return;
    }
    show_folder(dialog);
    let list = item(dialog, id::LIST);
    if let Some(row) = state.entries.iter().position(|entry| entry.name == name) {
        // SAFETY: no lleva punteros.
        unsafe { SetFocus(list) };
        select(list, row as i32, true);
        send(list, control::SHOW, row as u64, 0);
        send(list, control::EDIT_NAME, row as u64, 0);
    }
}

/// Changes the name of something in the list.
fn rename(dialog: u64, row: usize, name: &[u16]) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let name = trimmed(name);
    let Some(entry) = state.entries.get(row) else {
        return;
    };
    if name.is_empty() || name == entry.name {
        return;
    }
    let from = ended(&join(&state.folder, &entry.name));
    let to = ended(&join(&state.folder, name));
    // With a folder in front, it would also move it elsewhere.
    let is_path = name_start(name) > 0 || name.contains(&(b':' as u16));
    let is_wrong = is_path || names::is_forbidden(name) || names::has_wildcard(name);
    // SAFETY: the texts end in a null.
    if is_wrong || unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        ask(dialog, "No se puede poner ese nombre.", WARNING);
        return;
    }
    show_folder(dialog);
    if let Some(row) = state.entries.iter().position(|entry| entry.name == name) {
        select(item(dialog, id::LIST), row as i32, true);
    }
}

// Aceptar.

/// What is missing in a name without an extension: that of the chosen type or that of the program.
fn wanted_extension(state: &State) -> Option<Vec<u16>> {
    let own = state.extension.as_ref()?;
    if state.is_extension_fixed {
        return Some(own.clone());
    }
    let filter = state.filters.get(state.filter);
    let of_filter = filter.and_then(|filter| names::extension_of_pattern(&filter.patterns));
    of_filter
        .or_else(|| Some(own.clone()))
        .filter(|e| !e.is_empty())
}

/// The path of a typed name, with the extension it lacks.
fn complete(state: &State, name: &[u16]) -> Vec<u16> {
    let mut path = resolve(&state.folder, name);
    let is_there = !state.saves && names::exists(&path);
    let has_dot = name[name_start(name)..].contains(&names::DOT);
    if !has_dot
        && !is_there
        && let Some(extension) = wanted_extension(state)
    {
        path.push(names::DOT);
        path.extend(extension);
    }
    path
}

/// Asks whatever is needed about a chosen file. Returns whether it is valid.
fn is_accepted(dialog: u64, state: &State, path: &[u16]) -> bool {
    let flags = asked(state).flags;
    // Without checking anything, Windows still asks before overwriting.
    let checks = flags & flag::NO_VALIDATE == 0;
    if !checks && !state.saves {
        return true;
    }
    let name = shown(&path[name_start(path)..]);
    let folder_exists = parent(path).is_none_or(|folder| names::is_folder(&folder));
    if checks && flags & flag::PATH_EXISTS != 0 && !folder_exists {
        let text = alloc::format!(
            "{}\nLa ruta no existe.\nCompruebe la ruta y vuelva a intentarlo.",
            shown(path)
        );
        ask(dialog, &text, WARNING);
        return false;
    }
    let exists = names::exists(path);
    if state.saves {
        if exists && flags & flag::NO_READ_ONLY != 0 && names::is_read_only(path) {
            let text = alloc::format!("{name}\nEste archivo es de solo lectura.");
            ask(dialog, &text, WARNING);
            return false;
        }
        if exists && flags & flag::OVERWRITE != 0 {
            const SECOND_BUTTON: u32 = 0x100;
            if state.modern != 0
                && let Some(decided) = modern::may_overwrite(state.modern, path)
            {
                return decided;
            }
            let text = alloc::format!("{name} ya existe.\n¿Quiere reemplazarlo?");
            return ask(dialog, &text, WARNING | YES_NO | SECOND_BUTTON) == YES;
        }
        return true;
    }
    if !exists && flags & flag::CREATE != 0 {
        let text = alloc::format!("{name}\nEste archivo no existe.\n¿Quiere crearlo?");
        return ask(dialog, &text, WARNING | YES_NO) == YES;
    }
    if !exists && flags & flag::FILE_EXISTS != 0 {
        let text = alloc::format!(
            "{name}\nNo se encuentra el archivo.\nCompruebe el nombre y vuelva a intentarlo."
        );
        ask(dialog, &text, WARNING);
        return false;
    }
    true
}

/// The user accepts, with what is selected or typed.
fn accept(dialog: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    // SAFETY: it only reads a number.
    let focus = unsafe { GetFocus() };
    if focus != 0 && focus == item(dialog, id::ADDRESS) {
        let typed = text_of(focus);
        let typed = trimmed(&typed);
        if !typed.is_empty() && !same(typed, &units("Este equipo")) {
            go(dialog, resolve(&state.folder, typed));
        }
        return;
    }
    if let Some(name) = state.picked_folder.take() {
        let path = match state.folder.is_empty() {
            true => name.clone(),
            false => join(&state.folder, &name),
        };
        match state.picks_folders {
            true => {
                // If the program does not want it, it stays selected.
                state.picked_folder = Some(name);
                finish(dialog, [path].into());
            }
            false => _ = go(dialog, path),
        }
        return;
    }
    let name = item(dialog, id::NAME);
    let text = text_of(name);
    let text = trimmed(&text);
    if text.is_empty() {
        match state.picks_folders {
            // The one being shown. The computer is not a folder on the disk.
            true if state.folder.is_empty() => {}
            true => finish(dialog, [state.folder.clone()].into()),
            false => _ = go(dialog, state.folder.clone()),
        }
        return;
    }
    let flags = asked(state).flags;
    let checks = flags & flag::NO_VALIDATE == 0;
    let wrong = || {
        let text = alloc::format!("{}\nEl nombre no es válido.", shown(text));
        ask(dialog, &text, WARNING);
        select_all(name);
    };
    let typed = names::split(text);
    let several = typed.len() > 1;
    if typed.is_empty() || several && flags & flag::MULTIPLE == 0 {
        return wrong();
    }
    if checks && typed.iter().any(|name| names::is_forbidden(name)) {
        return wrong();
    }
    if let [only] = &typed[..] {
        if checks && names::has_wildcard(only) {
            let start = name_start(only);
            if names::has_wildcard(&only[..start]) {
                return wrong();
            }
            state.typed_filter = Some(only[start..].to_vec());
            match start {
                0 => _ = show_folder(dialog),
                _ => _ = go(dialog, resolve(&state.folder, &only[..start])),
            }
            select_all(name);
            return;
        }
        let path = resolve(&state.folder, only);
        if names::is_folder(&path) {
            if go(dialog, path) {
                state.is_quiet = true;
                set_text(name, &[]);
                state.is_quiet = false;
            }
            return;
        }
    }
    if state.picks_folders {
        let text = alloc::format!(
            "{}\nNo se encuentra la carpeta.\nCompruebe el nombre y vuelva a intentarlo.",
            shown(text)
        );
        ask(dialog, &text, WARNING);
        select_all(name);
        return;
    }
    // Without a folder on the disk, a bare name does not belong anywhere.
    if state.folder.is_empty() && !typed.iter().all(|name| names::is_whole(name)) {
        return wrong();
    }
    let chosen: Vec<Vec<u16>> = typed.iter().map(|name| complete(state, name)).collect();
    if !chosen.iter().all(|path| is_accepted(dialog, state, path)) {
        select_all(name);
        return;
    }
    finish(dialog, chosen);
}

fn finish(dialog: u64, chosen: Vec<Vec<u16>>) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let given = asked(state);
    let folder = match &chosen[..] {
        [only] => parent(only).unwrap_or_else(|| state.folder.clone()),
        _ => state.folder.clone(),
    };
    if state.modern != 0 {
        if !finish_modern(dialog, state, chosen) {
            return;
        }
        return leave(dialog, folder, true);
    }
    given.flags &= !flag::OTHER_EXTENSION;
    if !state.filters.is_empty() {
        given.filter_index = (state.filter + !state.has_custom as usize) as u32;
    }
    if let (Some(own), [only]) = (&state.extension, &chosen[..])
        && !same(own, extension(only))
    {
        given.flags |= flag::OTHER_EXTENSION;
    }
    let read_only = item(dialog, id::READ_ONLY);
    if read_only != 0 {
        given.flags &= !flag::READ_ONLY;
        given.flags |= if is_checked(read_only) {
            flag::READ_ONLY
        } else {
            0
        };
    }
    // SAFETY: it is the structure of the program, with the sizes it says.
    let fits = unsafe { super::fill(given, &folder, &chosen, state.narrow) };
    // SAFETY: the same.
    unsafe {
        if let (Some(typed), true) = (&state.typed_filter, given.custom_filter != 0) {
            save_filter(given, typed, state.narrow);
        }
    }
    if tell(dialog, cdn::ACCEPT) != 0 {
        return;
    }
    // If it did not fit, the program does not have the name: it is as if it had not been chosen,
    // and the error says why. With a function of its own, Windows answers yes: the function could
    // read it.
    let has_hook = given.flags & flag::HOOK != 0;
    leave(dialog, folder, fits || has_hook);
}

/// Reports it to the object. Returns whether the program accepts it.
fn finish_modern(dialog: u64, state: &State, chosen: Vec<Vec<u16>>) -> bool {
    let name = item(dialog, id::NAME);
    let typed = text_of(name);
    // When saving, the full name is seen.
    if let (true, [only]) = (state.saves, &chosen[..]) {
        let whole = extension(only);
        if extension(&typed).is_empty() && !whole.is_empty() && !typed.ends_with(&[names::DOT]) {
            set_text(name, &[&typed[..], &[names::DOT], whole].concat());
        }
    }
    modern::accepted(state.modern, chosen, typed)
}

/// It closes with something chosen in that folder. `is_given` is whether the program has received
/// it.
fn leave(dialog: u64, folder: Vec<u16>, is_given: bool) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    if asked(state).flags & flag::KEEP_FOLDER == 0 {
        super::enter_folder(&folder);
    }
    state.folder = folder;
    // SAFETY: no lleva punteros.
    unsafe { EndDialog(dialog, is_given as i64) };
}

/// Saves the pattern typed by hand after the name the program gave it.
unsafe fn save_filter(given: &Asked, typed: &[u16], narrow: bool) {
    let label = unsafe { read(given.custom_filter, narrow) };
    let unit = if narrow { 1 } else { 2 };
    let used = length_in(&label, narrow) + 1;
    let room = (given.custom_size as usize).saturating_sub(used);
    unsafe {
        give(
            given.custom_filter + (used * unit) as u64,
            room,
            typed,
            narrow,
        )
    };
}

/// Another type is chosen in the list.
fn filter_changed(dialog: u64) {
    const GET_SELECTED: u32 = 0x147;
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let old = wanted_extension(state);
    state.filter = send(item(dialog, id::FILTER), GET_SELECTED, 0, 0) as usize;
    state.typed_filter = None;
    state.is_extension_fixed = false;
    asked(state).filter_index = (state.filter + !state.has_custom as usize) as u32;
    // When saving, the name changes extension with the type.
    let name = item(dialog, id::NAME);
    let text = text_of(name);
    if let (true, Some(old), Some(new)) = (state.saves, old, wanted_extension(state))
        && !text.contains(&0x22)
        && same(extension(&text), &old)
        && !old.is_empty()
    {
        let stem = &text[..text.len() - old.len()];
        state.is_quiet = true;
        set_text(name, &[stem, &new].concat());
        state.is_quiet = false;
    }
    show_folder(dialog);
    tell(dialog, cdn::TYPE);
}

// What the object requests with the dialog box open.

pub fn rearrange(dialog: u64) {
    // While it is being created, it will be placed later.
    if state::<State>(dialog).is_some_and(|state| state.is_ready) {
        arrange(dialog);
    }
}

pub fn folder(dialog: u64) -> Option<Vec<u16>> {
    state::<State>(dialog).map(|state| state.folder.clone())
}

pub fn set_folder(dialog: u64, path: Vec<u16>) {
    go(dialog, path);
}

pub fn name(dialog: u64) -> Vec<u16> {
    text_of(item(dialog, id::NAME))
}

pub fn set_name(dialog: u64, name: &[u16]) {
    if let Some(state) = state::<State>(dialog) {
        state.picked_folder = None;
    }
    set_text(item(dialog, id::NAME), name);
}

/// What is selected or typed.
pub fn selection(dialog: u64) -> Vec<Vec<u16>> {
    let Some(state) = state::<State>(dialog) else {
        return Vec::new();
    };
    if let Some(picked) = &state.picked_folder {
        return [join(&state.folder, picked)].into();
    }
    let typed = name(dialog);
    let typed = names::split(trimmed(&typed));
    let typed = typed.iter().filter(|name| !name.is_empty());
    typed.map(|name| resolve(&state.folder, name)).collect()
}

pub fn set_extension(dialog: u64, extension: Vec<u16>) {
    if let Some(state) = state::<State>(dialog) {
        state.is_extension_fixed = !extension.is_empty();
        state.extension = (!extension.is_empty()).then_some(extension);
    }
}

pub fn set_labels(dialog: u64, accept: Option<&[u16]>, name: Option<&[u16]>) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    if let Some(label) = accept {
        state.accept_label = label.to_vec();
        set_text(item(dialog, OK), label);
    }
    if let Some(label) = name {
        state.name_label = label.to_vec();
        set_text(item(dialog, id::NAME_LABEL), label);
    }
    rearrange(dialog);
}

pub fn set_cancel_label(dialog: u64, label: &[u16]) {
    set_text(item(dialog, CANCEL), label);
}

// Mensajes.

/// Leaves a text where the program says. Returns how much it takes up with its null.
fn reply(dialog: u64, state: &State, text: &[u16], room: u64, target: u64) -> u64 {
    // SAFETY: the program says how much fits.
    unsafe { give(target, room as usize, text, state.narrow) };
    answer(dialog, length_in(text, state.narrow) as u64 + 1)
}

/// What the program requests from the dialog box.
fn requested(dialog: u64, state: &mut State, message: u32, w: u64, l: u64) -> u64 {
    let typed = || text_of(item(dialog, id::NAME));
    let failed = || answer(dialog, u64::MAX);
    match message {
        cdm::SPEC => reply(dialog, state, &typed(), w, l),
        cdm::FOLDER if state.folder.is_empty() => failed(),
        cdm::FOLDER => reply(dialog, state, &state.folder, w, l),
        cdm::FILE => {
            let typed = typed();
            let path = match typed.contains(&0x22) || names::is_whole(&typed) {
                true if names::is_whole(&typed) => typed,
                true => join(&state.folder, &typed),
                false => resolve(&state.folder, &typed),
            };
            reply(dialog, state, &path, w, l)
        }
        cdm::FOLDER_LIST => {
            let Some(list) = item_list(&state.folder) else {
                return failed();
            };
            if list.len() <= w as usize && l != 0 {
                // SAFETY: the program says how much fits.
                unsafe { (l as *mut u8).copy_from_nonoverlapping(list.as_ptr(), list.len()) };
            }
            answer(dialog, list.len() as u64)
        }
        cdm::SET_TEXT => {
            // SAFETY: it is a text of the program.
            let text = unsafe { read(l, state.narrow) };
            let target = if w == id::NAME_COMBO { id::NAME } else { w };
            if target == id::NAME {
                state.picked_folder = None;
            }
            set_text(item(dialog, target), &text);
            1
        }
        cdm::HIDE => {
            let target = if w == id::NAME_COMBO { id::NAME } else { w };
            show(item(dialog, target), false);
            1
        }
        cdm::SET_EXTENSION => {
            // SAFETY: it is a text of the program.
            state.extension = Some(unsafe { read(l, state.narrow) });
            1
        }
        _ => 0,
    }
}

/// The folder in the explorer's form (`ITEMIDLIST`).
fn item_list(folder: &[u16]) -> Option<Vec<u8>> {
    let name = ended(folder);
    let mut list = core::ptr::null_mut();
    // SAFETY: the list is made of items that start with their size, up to one of zero.
    unsafe {
        let none = core::ptr::null_mut();
        if SHParseDisplayName(name.as_ptr(), 0, &mut list, 0, none) != 0 || list.is_null() {
            return None;
        }
        let mut length = 0;
        loop {
            let size = list.add(length).cast::<u16>().read_unaligned() as usize;
            if size == 0 {
                break;
            }
            length += size;
        }
        let bytes = core::slice::from_raw_parts(list, length + 2).to_vec();
        CoTaskMemFree(list);
        Some(bytes)
    }
}

fn command(dialog: u64, id: u64, code: u64, control: u64) -> u64 {
    const CHANGED: u64 = 0x300;
    const SELECTED: u64 = 1;
    if let Some(state) = state::<State>(dialog)
        && state.modern != 0
        && control != 0
        && custom::command(state.modern, control, code)
    {
        return 1;
    }
    match (id, code) {
        (OK, 0) => accept(dialog),
        // SAFETY: no lleva punteros.
        (CANCEL, 0) => _ = unsafe { EndDialog(dialog, 0) },
        (HELP, 0) => {
            tell(dialog, cdn::HELP);
            if let Some(state) = state::<State>(dialog) {
                ask_help(asked(state).owner, state.asked as u64);
            }
        }
        (id::BACK, 0) => travel(dialog, true),
        (id::FORWARD, 0) => travel(dialog, false),
        (id::UP, 0) => go_up(dialog),
        (id::NEW_FOLDER, 0) => new_folder(dialog),
        (id::FILTER, SELECTED) => filter_changed(dialog),
        (id::NAME, CHANGED) => {
            if let Some(state) = state::<State>(dialog)
                && !state.is_quiet
            {
                state.picked_folder = None;
            }
        }
        _ => return 0,
    }
    1
}

/// Notifications from the list and from the places.
fn noticed(dialog: u64, l: u64) -> u64 {
    // SAFETY: all notifications start with the header, and each one carries its own data after it.
    let notice = unsafe { *(l as *const Notice) };
    match notice.id {
        id::LIST => of_list(dialog, l, notice.code),
        id::PLACES => {
            const CHANGED: i32 = -451;
            /// Where the new item goes in `NMTREEVIEW`.
            const NEW_ITEM: u64 = 24 + 8 + 56 + 8;
            let Some(state) = state::<State>(dialog) else {
                return 0;
            };
            if notice.code == CHANGED && !state.is_quiet {
                let chosen = unsafe { *((l + NEW_ITEM) as *const u64) };
                let place = state.places.iter().find(|(item, _)| *item == chosen);
                if let Some(path) = place.map(|(_, path)| path.clone()) {
                    go(dialog, path);
                }
            }
            0
        }
        _ => 0,
    }
}

fn of_list(dialog: u64, l: u64, code: i32) -> u64 {
    const DOUBLE_CLICK: i32 = -3;
    const CHANGED: i32 = -101;
    const RANGE_CHANGED: i32 = -115;
    const COLUMN: i32 = -108;
    const KEY: i32 = -155;
    const BEGIN_EDIT: i32 = -175;
    const END_EDIT: i32 = -176;
    const GET_INFO: i32 = -177;
    const FIND: i32 = -179;
    let Some(state) = state::<State>(dialog) else {
        return 0;
    };
    let body = l + size_of::<Notice>() as u64;
    match code {
        GET_INFO => {
            const TEXT: u32 = 1;
            const IMAGE: u32 = 2;
            // SAFETY: it is an `NMLVDISPINFOW`.
            let row = unsafe { &mut *(body as *mut Row) };
            let Some(entry) = state.entries.get(row.row as usize) else {
                return 0;
            };
            if row.mask & TEXT != 0 {
                let text = entry.text(&state.kinds, row.column);
                // SAFETY: the list says how much fits.
                unsafe { give(row.text, row.size.max(0) as usize, &text, false) };
            }
            if row.mask & IMAGE != 0 {
                row.image = state.kinds.image(entry.kind);
            }
        }
        CHANGED | RANGE_CHANGED => {
            if !state.is_quiet && !core::mem::replace(&mut state.is_selection_pending, true) {
                // SAFETY: no lleva punteros.
                unsafe { PostMessageW(dialog, SELECTION_CHANGED, 0, 0) };
            }
        }
        DOUBLE_CLICK => {
            // SAFETY: it is an `NMITEMACTIVATE`, which starts with the row.
            if unsafe { *(body as *const i32) } >= 0 {
                selection_changed(dialog);
                // A double click enters, even if folders are being chosen.
                match state.picked_folder.take() {
                    Some(name) => _ = go(dialog, join(&state.folder, &name)),
                    None => accept(dialog),
                }
            }
        }
        COLUMN => {
            // SAFETY: it is an `NMLISTVIEW`, with the column after the row.
            let column = unsafe { *((body + 4) as *const i32) };
            state.descending = column == state.column && !state.descending;
            state.column = column;
            show_folder(dialog);
        }
        KEY => {
            // SAFETY: it is an `NMLVKEYDOWN`.
            match unsafe { *(body as *const u16) } as u32 {
                key::BACK => go_up(dialog),
                key::F5 => _ = show_folder(dialog),
                key::F2 => {
                    let list = item(dialog, id::LIST);
                    if let [row] = selected(list)[..] {
                        send(list, control::EDIT_NAME, row as u64, 0);
                    }
                }
                _ => {}
            }
        }
        // In the computer they are drives, which cannot be renamed.
        BEGIN_EDIT if state.folder.is_empty() => return answer(dialog, 1),
        BEGIN_EDIT => {
            const GET_EDIT: u32 = 0x1018;
            const SELECT: u32 = 0xB1;
            let edit = send(item(dialog, id::LIST), GET_EDIT, 0, 0);
            // SAFETY: it is an `NMLVDISPINFOW`.
            let row = unsafe { (*(body as *const Row)).row };
            if let Some(entry) = state.entries.get(row as usize) {
                send(edit, SELECT, 0, entry.stem() as u64);
            }
        }
        END_EDIT => {
            // SAFETY: it is an `NMLVDISPINFOW`; without a text, it was abandoned.
            let row = unsafe { &*(body as *const Row) };
            if row.text != 0 {
                let name = unsafe { read(row.text, false) };
                rename(dialog, row.row as usize, &name);
            }
        }
        FIND => {
            /// `NMLVFINDITEM` after the header.
            #[repr(C)]
            struct Wanted {
                start: i32,
                flags: u64,
                text: u64,
            }
            // SAFETY: it is the structure of the notification.
            let (start, text) = unsafe {
                let wanted = &*(body as *const Wanted);
                (
                    wanted.start.max(0) as usize,
                    lower(&read(wanted.text, false)),
                )
            };
            let count = state.entries.len();
            let found = (0..count).map(|at| (start + at) % count).find(|&row| {
                let name = lower(&state.entries[row].name);
                name.starts_with(&text)
            });
            return answer(dialog, found.map_or(u64::MAX, |row| row as u64));
        }
        _ => {}
    }
    0
}

/// The function of a program that does not use the explorer dialog box sees its messages.
fn old_hook(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
    let Some(state) = state::<State>(dialog) else {
        return 0;
    };
    let given = asked(state);
    match given.hook {
        Some(hook) if given.flags & (flag::HOOK | flag::EXPLORER) == flag::HOOK => {
            // SAFETY: it is the function the program has given.
            unsafe { hook(dialog, message, w, l) }
        }
        _ => 0,
    }
}

unsafe extern "system" fn procedure(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
    if message == wm::INIT_DIALOG {
        start(dialog, l);
        if let Some(state) = state::<State>(dialog) {
            old_hook(dialog, message, w, state.asked as u64);
        }
        return 0;
    }
    let done = old_hook(dialog, message, w, l);
    if done != 0 {
        return done;
    }
    match message {
        wm::COMMAND => command(dialog, w & 0xFFFF, w >> 16 & 0xFFFF, l),
        wm::NOTIFY => noticed(dialog, l),
        wm::SIZE => {
            arrange(dialog);
            1
        }
        wm::GET_LIMITS => {
            // SAFETY: it is a `MINMAXINFO`, of five points; the fourth is the minimum size.
            let limits = unsafe { &mut *(l as *mut [Point; 5]) };
            let extra = state::<State>(dialog).map_or(Rect::default(), |state| state.margins);
            limits[3] = Point {
                x: LEAST.0 + extra.left + extra.right,
                y: LEAST.1 + extra.top + extra.bottom,
            };
            1
        }
        SELECTION_CHANGED => {
            selection_changed(dialog);
            1
        }
        wm::DESTROY => {
            forget(dialog);
            0
        }
        cdm::SPEC..=cdm::SET_EXTENSION => match state::<State>(dialog) {
            Some(state) => requested(dialog, state, message, w, l),
            None => 0,
        },
        _ => 0,
    }
}
