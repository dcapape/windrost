//! Showing the windows of a package without installing it, for the programs with which they are made.
//! They are drawn with the controls of Windows, which do nothing.

use crate::databases::Base;
use crate::handles::{Object, database, keep, lock, preview};
use crate::text::{Letter, given};
use crate::{code, error};
use installer::Answer;
use installer::database::{Database, Table};
use ordenes::registry::wide;
use std::sync::{Arc, Mutex};

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        text: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: usize,
        menu: usize,
        instance: usize,
        data: usize,
    ) -> usize;
    fn PostMessageW(window: usize, message: u32, wide: usize, long: isize) -> i32;
    fn SendMessageW(window: usize, message: u32, wide: usize, long: isize) -> isize;
    fn AdjustWindowRectEx(area: *mut [i32; 4], style: u32, menu: i32, extended: u32) -> i32;
    fn GetSystemMetrics(what: i32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetStockObject(what: i32) -> usize;
}

const CHILD: u32 = 0x4000_0000;
const VISIBLE: u32 = 0x1000_0000;
const DISABLED: u32 = 0x0800_0000;

/// What is shown.
#[derive(Default)]
struct Shown {
    window: usize,
    dialog: String,
}

pub struct Preview {
    base: Base,
    shown: Mutex<Shown>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        close(lock(&self.shown).window);
    }
}

fn close(window: usize) {
    const CLOSE: u32 = 0x10;
    if window != 0 {
        // SAFETY: it may be of another thread, and one that no longer exists is not found.
        unsafe { PostMessageW(window, CLOSE, 0, 0) };
    }
}

pub unsafe fn enable_ui_preview(handle: u32, target: *mut u32) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let made = database(handle).map(|base| {
        let shown = Mutex::new(Shown::default());
        keep(Object::Preview(Arc::new(Preview { base, shown })))
    });
    // SAFETY: it is not null, and the caller guarantees it.
    code(made.map(|handle| unsafe { target.write(handle) }))
}

/// A control, with its place in the units of the installer.
#[derive(Clone)]
struct Control {
    name: String,
    kind: String,
    place: [i32; 4],
    attributes: i32,
    text: String,
}

/// The rows of a table for which a column has a text, with the texts and numbers of each.
fn rows<'a>(
    table: &'a Table,
    column: &str,
    value: &str,
) -> impl Iterator<Item = impl Fn(&str) -> (String, i32) + 'a> {
    let (at, value) = (table.column(column), value.to_string());
    let rows = table.rows.iter();
    let rows = rows.filter(move |row| at.is_some_and(|at| row.cells[at].show() == value));
    rows.map(move |row| {
        move |name: &str| match table.column(name) {
            Some(at) => (row.cells[at].show(), row.cells[at].as_number().unwrap_or(0)),
            None => (String::new(), 0),
        }
    })
}

fn controls(database: &Database, table: &str, column: &str, of: &str) -> Vec<Control> {
    let Ok(table) = database.table(table) else {
        return Vec::new();
    };
    let name = if column == "Dialog_" {
        "Control"
    } else {
        "BBControl"
    };
    let all = rows(table, column, of).map(|get| Control {
        name: get(name).0,
        kind: get("Type").0,
        place: ["X", "Y", "Width", "Height"].map(|one| get(one).1),
        attributes: get("Attributes").1,
        text: plain(database, &get("Text").0),
    });
    all.collect()
}

/// A text without the style in front (`{\Title}`) and with the properties of the package.
fn plain(database: &Database, text: &str) -> String {
    let text = match text.strip_prefix(['{']) {
        Some(rest) if rest.starts_with(['\\', '&']) => {
            rest.split_once('}').map_or(text, |(_, rest)| rest)
        }
        _ => text,
    };
    let mut done = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('[') {
        done += before;
        let Some((name, after)) = after.split_once(']') else {
            break;
        };
        done += &installer::transform::property(database, name);
        rest = after;
    }
    done + rest
}

/// The units of the installer are twelfths of the height of the letter, which is 16.
fn scaled(units: i32) -> i32 {
    units.saturating_mul(4) / 3
}

fn create(control: &Control, parent: usize) {
    const IS_VISIBLE: i32 = 1;
    const IS_ENABLED: i32 = 2;
    const SUNKEN: i32 = 4;
    const CLIENT_EDGE: u32 = 0x200;
    const SET_FONT: u32 = 0x30;
    const DEFAULT_FONT: i32 = 17;
    /// The styles of each class of Windows.
    const CHECK: u32 = 3;
    const RADIO: u32 = 9;
    const GROUP: u32 = 7;
    const ETCHED: u32 = 0x10;
    const MULTILINE: u32 = 4;
    const DROP_DOWN: u32 = 3;
    if control.attributes & IS_VISIBLE == 0 {
        return;
    }
    let (class, style) = match control.kind.as_str() {
        "PushButton" => ("BUTTON", 0),
        "CheckBox" => ("BUTTON", CHECK),
        "RadioButtonGroup" => ("BUTTON", RADIO),
        "GroupBox" => ("BUTTON", GROUP),
        "Edit" | "PathEdit" | "MaskedEdit" => ("EDIT", 0),
        "ScrollableText" => ("EDIT", MULTILINE),
        "ComboBox" | "DirectoryCombo" | "VolumeSelectCombo" => ("COMBOBOX", DROP_DOWN),
        "ListBox" | "DirectoryList" | "ListView" | "SelectionTree" | "VolumeCostList" => {
            ("LISTBOX", 0)
        }
        "Line" => ("STATIC", ETCHED),
        "ProgressBar" => ("msctls_progress32", 0),
        // Their text is the name of what is drawn, not something to read.
        "Bitmap" | "Icon" | "Billboard" => return,
        _ => ("STATIC", 0),
    };
    let text = if control.kind == "ScrollableText" {
        ""
    } else {
        &control.text
    };
    let mut style = style | CHILD | VISIBLE;
    if control.attributes & IS_ENABLED == 0 {
        style |= DISABLED;
    }
    let edge = if control.attributes & SUNKEN != 0 {
        CLIENT_EDGE
    } else {
        0
    };
    let [x, y, width, height] = control.place.map(scaled);
    let (class, text) = (wide(class), wide(text));
    // SAFETY: the texts end in a null, and the window above is of this thread.
    unsafe {
        let (class, text, height) = (class.as_ptr(), text.as_ptr(), height.max(2));
        let made = CreateWindowExW(
            edge, class, text, style, x, y, width, height, parent, 0, 0, 0,
        );
        SendMessageW(made, SET_FONT, GetStockObject(DEFAULT_FONT), 1);
    }
}

/// Shows a dialog. Whoever asks for it has to attend to its messages, as on Windows. Without a name,
/// it closes the one that there is.
pub unsafe fn preview_dialog<L: Letter>(handle: u32, name: *const L) -> u32 {
    // SAFETY: the caller guarantees the text.
    let name = unsafe { given(name) }.unwrap_or_default();
    code(preview(handle).and_then(|preview| show(&preview, &name)))
}

fn show(preview: &Preview, name: &str) -> Answer {
    /// The class of the dialogs, which draws and closes itself.
    const CLASS: &str = "#32770";
    const CAPTION: u32 = 0x00C0_0000;
    const SYSTEM_MENU: u32 = 0x0008_0000;
    const DIALOG_FRAME: u32 = 0x1_0000;
    let mut shown = lock(&preview.shown);
    if name.is_empty() {
        close(std::mem::take(&mut *shown).window);
        return Ok(());
    }
    let (title, place, inside) = preview.base.with(|database| {
        let table = database
            .table("Dialog")
            .map_err(|_| error::FUNCTION_FAILED)?;
        let get = rows(table, "Dialog", name).next();
        let get = get.ok_or(error::FUNCTION_FAILED)?;
        let place = ["HCentering", "VCentering", "Width", "Height"].map(|one| get(one).1);
        let title = plain(database, &get("Title").0);
        let inside = controls(database, "Control", "Dialog_", name);
        Ok((title, place, inside))
    })?;
    let [across, down, width, height] = place;
    let style = CAPTION | SYSTEM_MENU;
    let (class, title) = (wide(CLASS), wide(&title));
    // SAFETY: the texts end in a null, and the rest are numbers.
    let window = unsafe {
        let mut area = [0, 0, scaled(width), scaled(height)];
        AdjustWindowRectEx(&mut area, style, 0, DIALOG_FRAME);
        let (width, height) = (area[2] - area[0], area[3] - area[1]);
        // The place is in hundredths of what is left of the screen.
        let at = |what: i32, size: i32, part: i32| {
            (GetSystemMetrics(what) - size).max(0) * part.clamp(0, 100) / 100
        };
        let (x, y) = (at(0, width, across), at(1, height, down));
        let (class, title, style) = (class.as_ptr(), title.as_ptr(), style | VISIBLE);
        CreateWindowExW(
            DIALOG_FRAME,
            class,
            title,
            style,
            x,
            y,
            width,
            height,
            0,
            0,
            0,
            0,
        )
    };
    if window == 0 {
        return Err(error::FUNCTION_FAILED);
    }
    for control in &inside {
        create(control, window);
    }
    let new = Shown {
        window,
        dialog: name.into(),
    };
    close(std::mem::replace(&mut *shown, new).window);
    Ok(())
}

/// Shows a billboard in its control of the dialog that is being shown.
pub unsafe fn preview_billboard<L: Letter>(
    handle: u32,
    control: *const L,
    billboard: *const L,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let (control, billboard) = unsafe { (given(control), given(billboard)) };
    let show = || {
        let preview = preview(handle)?;
        let control = control.ok_or(error::INVALID_PARAMETER)?;
        let mut shown = lock(&preview.shown);
        if shown.window == 0 {
            return Err(error::FUNCTION_FAILED);
        }
        let dialog = shown.dialog.clone();
        let inside = preview.base.with(|database| {
            let mut all = controls(database, "Control", "Dialog_", &dialog).into_iter();
            let place = all.find(|one| one.name == control && one.kind == "Billboard");
            let place = place.ok_or(error::FUNCTION_FAILED)?.place;
            let Some(billboard) = billboard.filter(|name| !name.is_empty()) else {
                return Ok(Vec::new());
            };
            let inside = controls(database, "BBControl", "Billboard_", &billboard);
            let moved = inside.into_iter().map(|mut one| {
                one.place[0] += place[0];
                one.place[1] += place[1];
                one
            });
            Ok(moved.collect())
        })?;
        for one in &inside {
            create(one, shown.window);
        }
        shown.dialog = dialog;
        Ok(())
    };
    code(show())
}
