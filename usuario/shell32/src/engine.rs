//! `IFileOperation`: a list of things to do with files, and whom to notify of each one. It is what
//! today's explorers use instead of `SHFileOperationW`, and inside it is done the same way.
//!
//! The notifications, their order and their numbers are those of Windows, which `operaciones.exe`
//! compares. A file being copied cannot be canceled until it finishes, and there is no window with
//! what is left.

use crate::bin;
use crate::item::{self, hand_over};
use crate::object::{Object, Table, add_reference, method, query, release};
use crate::operation::*;
use crate::text::*;
use crate::{E_INVALIDARG, E_NOTIMPL, S_OK};
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::mem::take;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: u64,
        how: u32,
        attributes: u32,
        template: u64,
    ) -> u64;
}

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const OPERATION: u128 = 0x947AAB5F_0A5C_4C13_B4D6_4BF7836FC9F8;
const ITEM_ARRAY: [u8; 16] = 0x8B85FA9E_15489CA1_456F1F85_B63EA76D_u128.to_le_bytes();
const ITEM: [u8; 16] = 0xFE7BC361_E2A155BC_42EEE718_43826D1E_u128.to_le_bytes();

/// How each thing went, besides well.
mod done {
    /// What is inside goes separately.
    pub const NOT_HANDLED: i32 = 0x0027_0003;
    pub const SKIPPED: i32 = 0x0027_0005;
    /// What is inside went with it.
    pub const WHOLE: i32 = 0x0027_0008;
}

/// A function of whoever receives the notifications, by its number.
mod notice {
    pub const START: usize = 3;
    pub const FINISH: usize = 4;
    pub const RENAME: usize = 5;
    pub const MOVE: usize = 7;
    pub const COPY: usize = 9;
    pub const DELETE: usize = 11;
    pub const NEW: usize = 13;
    pub const PROGRESS: usize = 15;
}

/// A thing and its path. The object may be the program's.
struct Thing {
    item: u64,
    path: Vec<u16>,
    /// The one it has unless it is given another. What is in the Recycle Bin recovers its own.
    name: Vec<u16>,
}

impl Thing {
    /// Keeps a reference.
    unsafe fn of(item: u64) -> Result<Self, i32> {
        if item == 0 {
            return Err(E_INVALIDARG);
        }
        let path = unsafe { item::path_of(item) }?;
        unsafe { add_reference(item) };
        let name = bin::shown_name(&path);
        Ok(Self { item, path, name })
    }

    /// The one at a path. If there is nothing, it has no object.
    fn at(path: Vec<u16>) -> Self {
        let item = item::from_whole_path(&path).unwrap_or(0);
        let name = split(&path).1.to_vec();
        Self { item, path, name }
    }

    fn name(&self) -> &[u16] {
        &self.name
    }

    fn holds(&self, path: &[u16]) -> bool {
        let start = within(&self.path, &[]);
        path.get(..start.len())
            .is_some_and(|other| same(other, &start))
    }
}

impl Drop for Thing {
    fn drop(&mut self) {
        // SAFETY: the reference is its own, and `release` does nothing with a zero.
        unsafe { release(self.item) };
    }
}

enum Action {
    Rename(Thing, Vec<u16>),
    Move(Thing, Vec<u16>, Option<Vec<u16>>),
    Copy(Thing, Vec<u16>, Option<Vec<u16>>),
    Delete(Thing),
    New(Thing, Vec<u16>, u32),
}

struct Step {
    action: Action,
    /// Whom to notify of this one only.
    sink: u64,
}

impl Drop for Step {
    fn drop(&mut self) {
        // SAFETY: the reference is its own.
        unsafe { release(self.sink) };
    }
}

struct Queue {
    steps: RefCell<Vec<Step>>,
    /// Whom to notify of all of them, with the number to remove it.
    sinks: RefCell<Vec<(u32, u64)>>,
    next_cookie: Cell<u32>,
    flags: Cell<u32>,
    window: Cell<u64>,
    /// The program's window with what is left: here it only says whether it has been canceled.
    dialog: Cell<u64>,
    aborted: Cell<bool>,
}

impl Drop for Queue {
    fn drop(&mut self) {
        // SAFETY: the references are its own.
        unsafe {
            take(&mut *self.sinks.borrow_mut())
                .into_iter()
                .for_each(|(_, sink)| release(sink));
            release(self.dialog.get());
        }
    }
}

type Engine = Object<Queue>;

static TABLE: Table<23> = Table([
    engine_query as *const (),
    Engine::add_reference as *const (),
    Engine::release as *const (),
    advise as *const (),
    unadvise as *const (),
    set_flags as *const (),
    ignored as *const (), // SetProgressMessage
    set_dialog as *const (),
    not_done as *const (), // SetProperties
    set_window as *const (),
    not_done as *const (), // ApplyPropertiesToItem
    not_done as *const (), // ApplyPropertiesToItems
    rename_item as *const (),
    rename_items as *const (),
    move_item as *const (),
    move_items as *const (),
    copy_item as *const (),
    copy_items as *const (),
    delete_item as *const (),
    delete_items as *const (),
    new_item as *const (),
    perform as *const (),
    was_aborted as *const (),
]);

/// The class, for its factory.
pub unsafe extern "system" fn create(_: u64, id: *const u8, target: *mut u64) -> i32 {
    /// It can be undone, and missing folders are created without asking.
    const DEFAULT_FLAGS: u32 = 0x240;
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    let queue = Queue {
        steps: RefCell::new(Vec::new()),
        sinks: RefCell::new(Vec::new()),
        next_cookie: Cell::new(1),
        flags: Cell::new(DEFAULT_FLAGS),
        window: Cell::new(0),
        dialog: Cell::new(0),
        aborted: Cell::new(false),
    };
    unsafe { hand_over(Engine::create(&TABLE, queue), id, target) }
}

unsafe fn queue<'a>(this: u64) -> &'a Queue {
    unsafe { &Engine::at(this).data }
}

unsafe extern "system" fn engine_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[OPERATION]) }
}

extern "system" fn ignored(_: u64) -> i32 {
    S_OK
}

extern "system" fn not_done(_: u64) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn advise(this: u64, sink: u64, cookie: *mut u32) -> i32 {
    if sink == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let queue = queue(this);
        add_reference(sink);
        *cookie = queue.next_cookie.replace(queue.next_cookie.get() + 1);
        queue.sinks.borrow_mut().push((*cookie, sink));
    }
    S_OK
}

unsafe extern "system" fn unadvise(this: u64, cookie: u32) -> i32 {
    let mut sinks = unsafe { queue(this) }.sinks.borrow_mut();
    let Some(at) = sinks.iter().position(|sink| sink.0 == cookie) else {
        return E_INVALIDARG;
    };
    let (_, sink) = sinks.remove(at);
    // It may call the program.
    drop(sinks);
    unsafe { release(sink) };
    S_OK
}

unsafe extern "system" fn set_flags(this: u64, flags: u32) -> i32 {
    unsafe { queue(this) }.flags.set(flags);
    S_OK
}

unsafe extern "system" fn set_window(this: u64, window: u64) -> i32 {
    unsafe { queue(this) }.window.set(window);
    S_OK
}

unsafe extern "system" fn set_dialog(this: u64, dialog: u64) -> i32 {
    unsafe {
        if dialog != 0 {
            add_reference(dialog);
        }
        release(queue(this).dialog.replace(dialog));
    }
    S_OK
}

// --- Recording what has to be done ---

unsafe fn add(this: u64, action: Action, sink: u64) {
    unsafe {
        if sink != 0 {
            add_reference(sink);
        }
        queue(this).steps.borrow_mut().push(Step { action, sink });
    }
}

/// The new name, if given.
unsafe fn given(name: *const u16) -> Option<Vec<u16>> {
    let name = unsafe { units(name) };
    (!name.is_empty()).then(|| name.to_vec())
}

fn status(result: Result<(), i32>) -> i32 {
    result.err().unwrap_or(S_OK)
}

/// The things in a list. A single one is also valid.
unsafe fn each(list: u64, mut add: impl FnMut(u64) -> Result<(), i32>) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    type Count = unsafe extern "system" fn(u64, *mut u32) -> i32;
    type At = unsafe extern "system" fn(u64, u32, *mut u64) -> i32;
    if list == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let ask = method::<Query>(list, 0);
        let mut found = 0;
        if ask(list, ITEM.as_ptr(), &mut found) == S_OK {
            let result = add(found);
            release(found);
            return status(result);
        }
        if ask(list, ITEM_ARRAY.as_ptr(), &mut found) != S_OK {
            return E_NOINTERFACE;
        }
        let mut count = 0;
        let mut result = method::<Count>(found, 7)(found, &mut count);
        for at in 0..count {
            let mut item = 0;
            result = method::<At>(found, 8)(found, at, &mut item);
            if result == S_OK {
                result = status(add(item));
                release(item);
            }
            if result != S_OK {
                break;
            }
        }
        release(found);
        result
    }
}

unsafe extern "system" fn rename_item(this: u64, item: u64, name: *const u16, sink: u64) -> i32 {
    unsafe {
        let Some(name) = given(name) else {
            return E_INVALIDARG;
        };
        let item = Thing::of(item);
        status(item.map(|item| add(this, Action::Rename(item, name), sink)))
    }
}

unsafe extern "system" fn rename_items(this: u64, items: u64, name: *const u16) -> i32 {
    unsafe {
        let Some(name) = given(name) else {
            return E_INVALIDARG;
        };
        each(items, |item| {
            add(this, Action::Rename(Thing::of(item)?, name.clone()), 0);
            Ok(())
        })
    }
}

macro_rules! transfers {
    ($($one:ident $many:ident $action:ident)*) => { $(
        unsafe extern "system" fn $one(
            this: u64,
            item: u64,
            folder: u64,
            name: *const u16,
            sink: u64,
        ) -> i32 {
            unsafe {
                let both = Thing::of(item).and_then(|item| Ok((item, Thing::of(folder)?)));
                status(both.map(|(item, folder)| {
                    let folder = folder.path.clone();
                    add(this, Action::$action(item, folder, given(name)), sink);
                }))
            }
        }

        unsafe extern "system" fn $many(this: u64, items: u64, folder: u64) -> i32 {
            unsafe {
                let folder = match Thing::of(folder) {
                    Ok(folder) => folder.path.clone(),
                    Err(status) => return status,
                };
                each(items, |item| {
                    add(this, Action::$action(Thing::of(item)?, folder.clone(), None), 0);
                    Ok(())
                })
            }
        }
    )* };
}

transfers! {
    move_item move_items Move
    copy_item copy_items Copy
}

unsafe extern "system" fn delete_item(this: u64, item: u64, sink: u64) -> i32 {
    unsafe {
        let item = Thing::of(item);
        status(item.map(|item| add(this, Action::Delete(item), sink)))
    }
}

unsafe extern "system" fn delete_items(this: u64, items: u64) -> i32 {
    unsafe {
        each(items, |item| {
            add(this, Action::Delete(Thing::of(item)?), 0);
            Ok(())
        })
    }
}

unsafe extern "system" fn new_item(
    this: u64,
    folder: u64,
    attributes: u32,
    name: *const u16,
    template: *const u16,
    sink: u64,
) -> i32 {
    unsafe {
        // The templates are from the templates folder, which there is not.
        if given(template).is_some() {
            return E_NOTIMPL;
        }
        let Some(name) = given(name) else {
            return E_INVALIDARG;
        };
        let folder = Thing::of(folder);
        status(folder.map(|folder| add(this, Action::New(folder, name, attributes), sink)))
    }
}

// --- Hacerlo ---

unsafe extern "system" fn was_aborted(this: u64, aborted: *mut i32) -> i32 {
    if aborted.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *aborted = queue(this).aborted.get() as i32 };
    S_OK
}

unsafe extern "system" fn perform(this: u64) -> i32 {
    const NOTHING_TO_DO: i32 = 0x8000_FFFF_u32 as i32;
    unsafe {
        let queue = queue(this);
        let steps = take(&mut *queue.steps.borrow_mut());
        queue.aborted.set(false);
        if steps.is_empty() {
            return NOTHING_TO_DO;
        }
        // A notification may remove whoever receives it, and even release this.
        add_reference(this);
        let sinks = queue.sinks.borrow().iter().map(|sink| sink.1).collect();
        let mut run = Run {
            operation: Operation::new(queue.window.get(), queue.flags.get()),
            early: queue.flags.get() & Run::EARLY_FAILURE != 0,
            sinks,
            own_sink: 0,
            dialog: queue.dialog.get(),
        };
        run.sinks.iter().for_each(|&sink| add_reference(sink));
        let result = run.all(&steps);
        run.sinks.iter().for_each(|&sink| release(sink));
        queue.aborted.set(run.operation.aborted);
        release(this);
        status(result)
    }
}

struct Run {
    operation: Operation<'static>,
    /// Stop at the first error.
    early: bool,
    sinks: Vec<u64>,
    own_sink: u64,
    dialog: u64,
}

/// What fails for everything, with its number. The rest goes on.
type Going = Result<(), i32>;

/// The number `IFileOperation` gives to an error.
fn numbered(error: u32) -> i32 {
    let own = match error {
        CANCELLED => 0x8027_0000,
        SAME_FILE => 0x8027_0003,
        TARGET_IS_FILE => 0x8027_000B,
        TARGET_IS_FOLDER => 0x8027_000C,
        ROOT => 0x8027_001F,
        DISK_FULL => 0x8027_0032,
        _ => 0x8007_0000 | error,
    };
    own as i32
}

fn pointer(text: &[u16]) -> u64 {
    text.as_ptr() as u64
}

impl Run {
    const EARLY_FAILURE: u32 = 0x10_0000;

    /// Calls the same function of everyone that receives notifications. Stops at the first one that
    /// says no.
    fn tell(&self, function: usize, arguments: [u64; 7]) -> Going {
        type Notice = unsafe extern "system" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> i32;
        let [a, b, c, d, e, f, g] = arguments;
        let own = (self.own_sink != 0).then_some(&self.own_sink);
        for &sink in self.sinks.iter().chain(own) {
            // SAFETY: they all receive numbers or pointers, and in x86-64 passing too many does not
            // matter: the caller cleans them up.
            let status = unsafe { method::<Notice>(sink, function)(sink, a, b, c, d, e, f, g) };
            if status < 0 {
                return Err(status);
            }
        }
        Ok(())
    }

    /// Notifies of what is about to be done. Fails if the program does not want to continue.
    fn before(&self, function: usize, arguments: [u64; 3]) -> Going {
        type Status = unsafe extern "system" fn(u64, *mut i32) -> i32;
        const CANCELLED_BY_USER: i32 = 3;
        if self.dialog != 0 {
            let mut state = 0;
            // SAFETY: it is `GetOperationStatus` of `IOperationsProgressDialog`.
            unsafe { method::<Status>(self.dialog, 13)(self.dialog, &mut state) };
            if state == CANCELLED_BY_USER {
                return Err(numbered(CANCELLED));
            }
        }
        let [a, b, c] = arguments;
        self.tell(function, [0, a, b, c, 0, 0, 0])
    }

    /// A thing could not be done.
    fn failed(&mut self, error: u32) -> Going {
        if self.early || error == CANCELLED {
            return Err(numbered(error));
        }
        self.operation.show_error(error);
        self.operation.aborted = true;
        Ok(())
    }

    fn all(&mut self, steps: &[Step]) -> Going {
        let _ = self.tell(notice::START, [0; 7]);
        let result = self.steps(steps);
        let _ = self.tell(notice::FINISH, [0; 7]);
        result
    }

    fn steps(&mut self, steps: &[Step]) -> Going {
        let deleted = steps.iter().filter_map(|step| match &step.action {
            Action::Delete(thing) => Some(thing.path.as_slice()),
            _ => None,
        });
        let deleted: Vec<_> = deleted.collect();
        if !deleted.is_empty() && !self.operation.may_delete(&deleted) {
            return Ok(());
        }
        for (at, step) in steps.iter().enumerate() {
            let progress = [steps.len() as u64, at as u64, 0, 0, 0, 0, 0];
            let _ = self.tell(notice::PROGRESS, progress);
            self.own_sink = step.sink;
            let result = self.step(&step.action);
            self.own_sink = 0;
            result?;
        }
        let total = steps.len() as u64;
        let _ = self.tell(notice::PROGRESS, [total, total, 0, 0, 0, 0, 0]);
        Ok(())
    }

    fn step(&mut self, action: &Action) -> Going {
        match action {
            Action::Rename(thing, name) => self.rename(thing, name),
            Action::Delete(thing) if self.operation.recycles(&thing.path) => self.recycle(thing),
            Action::Delete(thing) => self.delete(thing),
            Action::New(folder, name, attributes) => self.create(folder, name, *attributes),
            Action::Move(thing, folder, name) | Action::Copy(thing, folder, name) => {
                let target = within(folder, name.as_deref().unwrap_or(thing.name()));
                let keep_source = matches!(action, Action::Copy(..));
                // Windows sees it before starting, and does not notify.
                if thing.holds(&target) || !keep_source && same(&thing.path, &target) {
                    self.operation.aborted = true;
                    return Ok(());
                }
                let folder = Thing::at(folder.clone());
                match keep_source {
                    true => self.copy(thing, &folder, name.as_deref()),
                    false => self.relocate(thing, &folder, name.as_deref()),
                }
            }
        }
    }

    fn rename(&mut self, thing: &Thing, name: &[u16]) -> Going {
        let folder = split(&thing.path).0;
        let asked = terminated(name);
        let refused = self.before(notice::RENAME, [thing.item, pointer(&asked), 0]);
        let result = match refused {
            Ok(()) => self
                .operation
                .relocate(&thing.path, folder, name, numbered_name),
            Err(status) => {
                let after = [0, thing.item, pointer(&asked), status as u64, 0, 0, 0];
                let _ = self.tell(notice::RENAME + 1, after);
                return Err(status);
            }
        };
        let (status, made) = ended(&result, done::WHOLE);
        let new_name = made.as_ref().map_or(name, |made| made.name());
        let (new_name, made) = (
            terminated(new_name),
            made.as_ref().map_or(0, |made| made.item),
        );
        let after = [0, thing.item, pointer(&new_name), status as u64, made, 0, 0];
        let _ = self.tell(notice::RENAME + 1, after);
        match result {
            Err(error) => self.failed(error),
            Ok(_) => Ok(()),
        }
    }

    /// Notifies of the end of a copy or a change of folder.
    fn transferred(
        &self,
        function: usize,
        (thing, folder): (&Thing, &Thing),
        status: i32,
        made: Option<&Thing>,
    ) {
        let name = made.map(|made| terminated(made.name()));
        let name = name.as_ref().map_or(0, |name| pointer(name));
        let (status, made) = (status as u64, made.map_or(0, |made| made.item));
        let after = [0, thing.item, folder.item, name, status, made, 0];
        let _ = self.tell(function + 1, after);
    }

    fn relocate(&mut self, thing: &Thing, folder: &Thing, name: Option<&[u16]>) -> Going {
        let asked = terminated(name.unwrap_or(&[]));
        let arguments = [thing.item, folder.item, pointer(&asked)];
        if let Err(status) = self.before(notice::MOVE, arguments) {
            self.transferred(notice::MOVE, (thing, folder), status, None);
            return Err(status);
        }
        let name = name.unwrap_or(thing.name());
        let result = self
            .operation
            .relocate(&thing.path, &folder.path, name, free_name);
        let (status, made) = ended(&result, done::WHOLE);
        self.transferred(notice::MOVE, (thing, folder), status, made.as_ref());
        match result {
            Err(error) => self.failed(error),
            Ok(_) => Ok(()),
        }
    }

    fn copy(&mut self, thing: &Thing, folder: &Thing, name: Option<&[u16]>) -> Going {
        let asked = terminated(name.unwrap_or(&[]));
        let arguments = [thing.item, folder.item, pointer(&asked)];
        if let Err(status) = self.before(notice::COPY, arguments) {
            self.transferred(notice::COPY, (thing, folder), status, None);
            return Err(status);
        }
        let name = name.unwrap_or(thing.name());
        // It is checked before creating anything.
        let inside = inside(&thing.path);
        let result = self.operation.copy_one(&thing.path, &folder.path, name);
        let (status, made) = ended(&result, S_OK);
        self.transferred(notice::COPY, (thing, folder), status, made.as_ref());
        match (result, made) {
            (Err(error), _) => return self.failed(error),
            (_, None) => return Ok(()),
            (_, Some(made)) => {
                for name in inside.or_else(|error| self.failed(error).map(|()| Vec::new()))? {
                    self.copy(&Thing::at(within(&thing.path, &name)), &made, None)?;
                }
            }
        }
        Ok(())
    }

    /// Notifies that something has been deleted and, if it is in the Recycle Bin, where.
    fn deleted(&self, thing: &Thing, status: i32, made: Option<&Thing>) {
        let made = made.map_or(0, |made| made.item);
        let after = [0, thing.item, status as u64, made, 0, 0, 0];
        let _ = self.tell(notice::DELETE + 1, after);
    }

    /// Takes it whole to the Recycle Bin.
    fn recycle(&mut self, thing: &Thing) -> Going {
        if let Err(status) = self.before(notice::DELETE, [thing.item, 0, 0]) {
            self.deleted(thing, status, None);
            return Err(status);
        }
        match bin::put(&thing.path) {
            Ok(path) => {
                self.deleted(thing, done::WHOLE, Some(&Thing::at(path)));
                Ok(())
            }
            Err(error) => {
                self.deleted(thing, numbered(error), None);
                self.failed(error)
            }
        }
    }

    fn delete(&mut self, thing: &Thing) -> Going {
        let after = |run: &Self, status: i32| run.deleted(thing, status, None);
        if let Err(status) = self.before(notice::DELETE, [thing.item, 0, 0]) {
            after(self, status);
            return Err(status);
        }
        let result = match is_whole_folder(&thing.path) {
            // The folder is notified before what it holds.
            true => inside(&thing.path),
            false => attributes(&thing.path)
                .ok_or(FILE_NOT_FOUND)
                .and_then(|found| remove(&thing.path, found))
                .map(|()| Vec::new()),
        };
        let inside = match result {
            Ok(inside) => inside,
            Err(error) => {
                after(self, numbered(error));
                return self.failed(error);
            }
        };
        if !is_whole_folder(&thing.path) {
            after(self, done::WHOLE);
            return Ok(());
        }
        after(self, done::NOT_HANDLED);
        let before = core::mem::replace(&mut self.operation.aborted, false);
        for name in inside {
            self.delete(&Thing::at(within(&thing.path, &name)))?;
        }
        // If something is left inside, the reason has already been notified.
        let left = core::mem::replace(&mut self.operation.aborted, before);
        if left {
            self.operation.aborted = true;
            return Ok(());
        }
        let found = attributes(&thing.path).ok_or(FILE_NOT_FOUND);
        match found.and_then(|found| remove(&thing.path, found)) {
            Err(error) => self.failed(error),
            Ok(()) => Ok(()),
        }
    }

    fn create(&mut self, folder: &Thing, name: &[u16], attributes: u32) -> Going {
        let asked = terminated(name);
        let after = |run: &Self, name: &[u16], status: i32, made: u64| {
            let name = pointer(name);
            let (attributes, status) = (attributes as u64, status as u64);
            let after = [0, folder.item, name, 0, attributes, status, made];
            let _ = run.tell(notice::NEW + 1, after);
        };
        if let Err(status) = self.before(notice::NEW, [folder.item, pointer(&asked), 0]) {
            after(self, &asked, status, 0);
            return Err(status);
        }
        let result = create_new(&folder.path, name, attributes).map(Some);
        let (status, made) = ended(&result, S_OK);
        match &made {
            Some(made) => after(self, &terminated(made.name()), status, made.item),
            None => after(self, &asked, status, 0),
        }
        match result {
            Err(error) => self.failed(error),
            Ok(_) => Ok(()),
        }
    }
}

/// The number of how it went, and what it resulted in. Without a path, the user said no.
fn ended(result: &Done<Option<Vec<u16>>>, well: i32) -> (i32, Option<Thing>) {
    match result {
        Ok(Some(path)) => (well, Some(Thing::at(path.clone()))),
        Ok(None) => (done::SKIPPED, None),
        Err(error) => (numbered(*error), None),
    }
}

/// Names of what is in a folder, files first. For a file, nothing.
fn inside(path: &[u16]) -> Done<Vec<Vec<u16>>> {
    if !is_whole_folder(path) {
        return Ok(Vec::new());
    }
    let mut all = children(path)?;
    all.sort_by_key(|(_, found)| found & DIRECTORY);
    Ok(all.into_iter().map(|(name, _)| name).collect())
}

/// Whether it is a real folder, and not a link to another.
fn is_whole_folder(path: &[u16]) -> bool {
    attributes(path).is_some_and(|found| found & (DIRECTORY | REPARSE) == DIRECTORY)
}

/// Creates an empty file or a folder, with another name if that one is taken.
fn create_new(folder: &[u16], name: &[u16], wanted: u32) -> Done<Vec<u16>> {
    const WRITE: u32 = 0x4000_0000;
    const NEW: u32 = 1;
    let mut target = target_in(folder, name)?;
    if attributes(&target).is_some() {
        target = numbered_name(&target);
    }
    if wanted & DIRECTORY != 0 {
        create_folder(&target)?;
        return Ok(target);
    }
    let path = terminated(&target);
    // SAFETY: the text ends in a null.
    unsafe {
        let file = CreateFileW(path.as_ptr(), WRITE, 0, 0, NEW, wanted, 0);
        if file == u64::MAX {
            return Err(last_error());
        }
        CloseHandle(file);
    }
    Ok(target)
}
