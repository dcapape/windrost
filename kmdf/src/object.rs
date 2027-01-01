//! What all the objects of the framework share. They are in a tree: deleting one deletes those below it.
//! Each one has the contexts that its driver asks for, with the functions to clean them, and is not freed
//! until nobody refers to it.
//!
//! In all the functions of the table the first parameter is the globals of the driver. Here it is written
//! as another `Handle`, since most do not use it.

use crate::device::Own as DeviceBody;
use crate::driver::Globals;
use crate::locks::{Guarded, Lock};
use crate::nt::*;
use crate::queue::Queue;
use crate::{violation, work};
use alloc::alloc::{alloc_zeroed, dealloc};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::alloc::Layout;
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Driver = 1,
    Device,
    Queue,
    Request,
    File,
    Memory,
    Lookaside,
    Collection,
    Text,
    SpinLock,
    WaitLock,
    Interrupt,
    Dpc,
    Timer,
    WorkItem,
    DmaEnabler,
    CommonBuffer,
    Transaction,
    Target,
    Key,
    Resources,
    UsbInterface,
    ChildList,
    /// Those that only have contexts.
    Plain,
}

pub struct Object {
    magic: u32,
    pub kind: Kind,
    references: AtomicU32,
    is_deleted: AtomicBool,
    globals: *mut Globals,
    parent: Cell<Handle>,
    child: Cell<Handle>,
    sibling: Cell<Handle>,
    contexts: Cell<*mut Context>,
    /// Its functions are called without anything that prevents waiting.
    pub is_passive: bool,
    pub scope: Scope,
    body: *mut c_void,
    dispose: unsafe fn(Handle),
    free_body: unsafe fn(*mut c_void),
}

pub type Handle = *mut Object;

/// Who the functions take turns with (`WDF_SYNCHRONIZATION_SCOPE`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Device,
    Queue,
    None,
}

/// What each kind of object has of its own.
pub trait Body: 'static {
    const KIND: Kind;

    /// Stops what it was doing, before its contexts are cleaned.
    unsafe fn dispose(&self, _own: Handle) {}
}

type Cleanup = unsafe extern "win64" fn(Handle);

/// `WDF_OBJECT_ATTRIBUTES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Settings {
    size: u32,
    cleanup: Option<Cleanup>,
    destroy: Option<Cleanup>,
    level: u32,
    scope: u32,
    pub parent: Handle,
    context_size: usize,
    context: *const ContextType,
}

impl Settings {
    pub const NONE: Self = Self {
        size: size_of::<Self>() as u32,
        cleanup: None,
        destroy: None,
        level: 1,
        scope: 1,
        parent: null_mut(),
        context_size: 0,
        context: core::ptr::null(),
    };

    pub unsafe fn of(settings: *const Self) -> Self {
        if settings.is_null() {
            Self::NONE
        } else {
            *settings
        }
    }
}

/// `WDF_OBJECT_CONTEXT_TYPE_INFO`.
#[repr(C)]
pub struct ContextType {
    size: u32,
    name: *const u8,
    length: usize,
    unique: *const Self,
    evaluate: Option<unsafe extern "win64" fn() -> *const Self>,
}

impl ContextType {
    /// Each file of a driver can have its own: they are told apart by this one.
    unsafe fn unique(own: *const Self) -> *const Self {
        if own.is_null() {
            return own;
        }
        match (*own).evaluate {
            Some(evaluate) => evaluate(),
            None if (*own).unique.is_null() => own,
            None => (*own).unique,
        }
    }
}

/// What goes before the memory that the driver sees.
#[repr(C, align(16))]
struct Context {
    next: *mut Self,
    object: Handle,
    kind: *const ContextType,
    cleanup: Option<Cleanup>,
    destroy: Option<Cleanup>,
    size: usize,
}

impl Context {
    fn layout(size: usize) -> Option<Layout> {
        let whole = size_of::<Self>().checked_add(size)?;
        Layout::from_size_align(whole, align_of::<Self>()).ok()
    }

    unsafe fn new(settings: &Settings) -> Option<*mut Self> {
        let kind = ContextType::unique(settings.context);
        let size = match settings.context_size {
            0 if !kind.is_null() => (*kind).length,
            size => size,
        };
        let context = alloc_zeroed(Self::layout(size)?).cast::<Self>();
        if context.is_null() {
            return None;
        }
        context.write(Self {
            next: null_mut(),
            object: null_mut(),
            kind,
            cleanup: settings.cleanup,
            destroy: settings.destroy,
            size,
        });
        Some(context)
    }

    unsafe fn free(context: *mut Self) {
        if let Some(layout) = Self::layout((*context).size) {
            dealloc(context.cast(), layout);
        }
    }
}

const MAGIC: u32 = u32::from_le_bytes(*b"WdfO");

/// The tree of all the objects.
static TREE: Guarded<()> = Guarded::new(());

/// What an object has of its own. If it is not of that kind, the driver is wrong.
pub unsafe fn body<'a, T: Body>(object: Handle) -> &'a T {
    if kind(object) != T::KIND {
        violation(5, object as u64);
    }
    &*(*object).body.cast::<T>()
}

pub unsafe fn kind(object: Handle) -> Kind {
    if object.is_null() || (*object).magic != MAGIC {
        violation(5, object as u64);
    }
    (*object).kind
}

pub unsafe fn parent(object: Handle) -> Handle {
    (*object).parent.get()
}

/// The closest one of that kind, going up.
pub unsafe fn above(object: Handle, wanted: Kind) -> Option<Handle> {
    let mut at = object;
    while !at.is_null() {
        if kind(at) == wanted {
            return Some(at);
        }
        at = parent(at);
    }
    None
}

/// Those of that kind that are right below it.
pub unsafe fn children(object: Handle, wanted: Kind) -> Vec<Handle> {
    let _tree = TREE.lock();
    let mut found = Vec::new();
    let mut next = (*object).child.get();
    while !next.is_null() {
        if (*next).kind == wanted {
            found.push(next);
        }
        next = (*next).sibling.get();
    }
    found
}

unsafe fn free_body<T>(body: *mut c_void) {
    drop(Box::from_raw(body.cast::<T>()));
}

unsafe fn dispose<T: Body>(object: Handle) {
    body::<T>(object).dispose(object);
}

/// Makes an object. Without a parent in its attributes, it has the one that is given here.
pub unsafe fn create_under<T: Body>(
    parent: Handle,
    settings: *const Settings,
    own: T,
) -> Result<Handle> {
    let settings = Settings::of(settings);
    let parent = match settings.parent {
        none if none.is_null() => parent,
        parent => {
            kind(parent);
            parent
        }
    };
    let (mut is_passive, mut scope) = (false, Scope::None);
    if !parent.is_null() {
        (is_passive, scope) = ((*parent).is_passive, (*parent).scope);
    }
    match settings.level {
        2 => is_passive = true,
        3 => is_passive = false,
        _ => {}
    }
    match settings.scope {
        2 => scope = Scope::Device,
        3 => scope = Scope::Queue,
        4 => scope = Scope::None,
        _ => {}
    }
    let context = Context::new(&settings).ok_or(INSUFFICIENT_RESOURCES)?;
    let object = Box::into_raw(Box::new(Object {
        magic: MAGIC,
        kind: T::KIND,
        references: AtomicU32::new(1),
        is_deleted: AtomicBool::new(false),
        globals: if parent.is_null() {
            null_mut()
        } else {
            (*parent).globals
        },
        parent: Cell::new(parent),
        child: Cell::new(null_mut()),
        sibling: Cell::new(null_mut()),
        contexts: Cell::new(context),
        is_passive,
        scope,
        body: Box::into_raw(Box::new(own)).cast(),
        dispose: dispose::<T>,
        free_body: free_body::<T>,
    }));
    (*context).object = object;
    if !parent.is_null() {
        let _tree = TREE.lock();
        (*object).sibling.set((*parent).child.get());
        (*parent).child.set(object);
    }
    Ok(object)
}

/// Whether an object with those attributes will have its functions called where it is possible to wait.
pub unsafe fn will_be_passive(parent: Handle, settings: *const Settings) -> bool {
    match Settings::of(settings).level {
        2 => true,
        3 => false,
        _ => !parent.is_null() && (*parent).is_passive,
    }
}

/// The driver is the one at the top.
pub unsafe fn set_globals(object: Handle, globals: *mut Globals) {
    (*object).globals = globals;
}

pub unsafe fn driver(globals: Handle) -> Handle {
    (*globals.cast::<Globals>()).driver
}

/// Without a parent, it is of the driver.
pub unsafe fn create_into<T: Body>(
    globals: Handle,
    settings: *const Settings,
    own: T,
    result: *mut Handle,
) -> i32 {
    match create_under(driver(globals), settings, own) {
        Ok(object) => {
            *result = object;
            SUCCESS
        }
        Err(error) => error,
    }
}

pub unsafe fn refer(object: Handle) {
    (*object).references.fetch_add(1, SeqCst);
}

pub unsafe fn leave(object: Handle) {
    if (*object).references.fetch_sub(1, SeqCst) != 1 {
        return;
    }
    let mut next = (*object).contexts.get();
    while !next.is_null() {
        if let Some(destroy) = (*next).destroy {
            destroy(object);
        }
        next = (*next).next;
    }
    let mut next = (*object).contexts.get();
    while !next.is_null() {
        let context = next;
        next = (*context).next;
        Context::free(context);
    }
    ((*object).free_body)((*object).body);
    (*object).magic = 0;
    drop(Box::from_raw(object));
}

unsafe fn take_out(object: Handle) {
    let _tree = TREE.lock();
    let parent = (*object).parent.get();
    if parent.is_null() {
        return;
    }
    let mut place = &(*parent).child;
    while !place.get().is_null() {
        if place.get() == object {
            place.set((*object).sibling.get());
            break;
        }
        place = &(*place.get()).sibling;
    }
    (*object).sibling.set(null_mut());
}

/// Those that need to wait to stop.
fn waits(kind: Kind) -> bool {
    use Kind::*;
    matches!(
        kind,
        Driver
            | Device
            | Queue
            | Interrupt
            | Timer
            | Dpc
            | WorkItem
            | DmaEnabler
            | CommonBuffer
            | Target
            | Key
            | File
    )
}

/// Deletes it and what is below it. It stays in memory while someone refers to it.
pub unsafe fn delete(object: Handle) {
    unsafe extern "win64" fn later(object: *mut c_void) {
        finish_deleting(object.cast());
    }
    kind(object);
    if (*object).is_deleted.swap(true, SeqCst) {
        return;
    }
    take_out(object);
    if waits((*object).kind) && KeGetCurrentIrql() != 0 {
        work::later(later, object.cast());
    } else {
        finish_deleting(object);
    }
}

/// The part that the driver notices: what it has asked to be told.
pub unsafe fn clean(object: Handle) {
    ((*object).dispose)(object);
    loop {
        let child = {
            let _tree = TREE.lock();
            (*object).child.get()
        };
        if child.is_null() {
            break;
        }
        if (*child).is_deleted.swap(true, SeqCst) {
            // Somebody else is with it.
            take_out(child);
            continue;
        }
        take_out(child);
        finish_deleting(child);
    }
    let mut next = (*object).contexts.get();
    while !next.is_null() {
        if let Some(cleanup) = (*next).cleanup.take() {
            cleanup(object);
        }
        next = (*next).next;
    }
}

unsafe fn finish_deleting(object: Handle) {
    clean(object);
    leave(object);
}

/// For those that are cleaned in two steps (the requests): whether nobody had done it yet.
pub unsafe fn start_deleting(object: Handle) -> bool {
    if (*object).is_deleted.swap(true, SeqCst) {
        return false;
    }
    take_out(object);
    true
}

/// The lock of a device or of a queue, as it asked for when it was created.
pub unsafe fn own_lock(object: Handle) -> Option<*const Lock> {
    match kind(object) {
        Kind::Device => Some(&raw const body::<DeviceBody>(object).lock),
        Kind::Queue => Some(match (*object).scope {
            Scope::Device => own_lock(parent(object))?,
            _ => &raw const body::<Queue>(object).lock,
        }),
        _ => None,
    }
}

/// The one that the functions of an object take turns with, or null.
pub unsafe fn turn(object: Handle) -> *const Lock {
    let owner = match above(object, Kind::Queue) {
        Some(queue) => queue,
        None => match above(object, Kind::Device) {
            Some(device) => device,
            None => return core::ptr::null(),
        },
    };
    let has_turn = match (*owner).scope {
        Scope::Device => true,
        Scope::Queue => (*owner).kind == Kind::Queue,
        Scope::None => false,
    };
    match own_lock(owner) {
        Some(lock) if has_turn => lock,
        _ => core::ptr::null(),
    }
}

/// Reads a structure of a driver, which may be of a version with fewer fields: those that it does not
/// have are zero.
pub unsafe fn read<T: Copy>(source: *const T) -> T {
    let mut own = core::mem::zeroed::<T>();
    if !source.is_null() {
        // The first field is always its size. In one of them, it is of 16 bits.
        let size = (source.cast::<u32>().read_unaligned() as usize).min(size_of::<T>());
        (&raw mut own)
            .cast::<u8>()
            .copy_from_nonoverlapping(source.cast(), size);
    }
    own
}

/// Fills in a structure of the driver, up to the size that it says.
pub unsafe fn write<T: Copy>(target: *mut T, own: &T) {
    let size = (target.cast::<u32>().read_unaligned() as usize).min(size_of::<T>());
    target.cast::<u8>().add(4).copy_from_nonoverlapping(
        (&raw const *own).cast::<u8>().add(4),
        size.saturating_sub(4),
    );
}

// What the drivers call.

struct Plain;

impl Body for Plain {
    const KIND: Kind = Kind::Plain;
}

pub unsafe extern "win64" fn create(
    globals: Handle,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    create_into(globals, settings, Plain, result)
}

pub unsafe extern "win64" fn delete_object(_: Handle, object: Handle) {
    delete(object);
}

pub unsafe extern "win64" fn context(
    _: Handle,
    object: Handle,
    wanted: *const ContextType,
) -> *mut c_void {
    kind(object);
    let wanted = ContextType::unique(wanted);
    let mut next = (*object).contexts.get();
    while !next.is_null() {
        if (*next).kind == wanted {
            return next.add(1).cast();
        }
        next = (*next).next;
    }
    null_mut()
}

pub unsafe extern "win64" fn add_context(
    globals: Handle,
    object: Handle,
    settings: *const Settings,
    result: *mut *mut c_void,
) -> i32 {
    if settings.is_null() || (*settings).context.is_null() {
        return INVALID_PARAMETER;
    }
    let found = context(globals, object, (*settings).context);
    let (status, found) = if found.is_null() {
        let Some(new) = Context::new(&*settings) else {
            return INSUFFICIENT_RESOURCES;
        };
        let _tree = TREE.lock();
        (*new).object = object;
        // The first one stays the first.
        let first = (*object).contexts.get();
        (*new).next = (*first).next;
        (*first).next = new;
        (SUCCESS, new.add(1).cast())
    } else {
        (OBJECT_NAME_EXISTS, found)
    };
    if !result.is_null() {
        *result = found;
    }
    status
}

pub unsafe extern "win64" fn of_context(_: Handle, context: *mut c_void) -> Handle {
    (*context.cast::<Context>().sub(1)).object
}

pub unsafe extern "win64" fn refer_object(
    _: Handle,
    object: Handle,
    _: *mut c_void,
    _: u32,
    _: *const u8,
) {
    kind(object);
    refer(object);
}

pub unsafe extern "win64" fn leave_object(
    _: Handle,
    object: Handle,
    _: *mut c_void,
    _: u32,
    _: *const u8,
) {
    kind(object);
    leave(object);
}
