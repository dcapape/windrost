//! The functions that install, change and remove.

use crate::engine::{self, Mode, Order};
use crate::handles::{Object, close_handle, find, keep, lock};
use crate::record::Product;
use crate::text::{Letter, given, or_empty, put};
use crate::{error, state};
use installer::Answer;
use std::sync::Mutex;

/// What to change in a product that is already installed.
pub enum Wanted {
    /// The same again.
    Same,
    /// A feature more.
    Add(String),
    /// Or one less.
    Remove(String),
}

/// Goes over a product again, from where it was installed.
pub fn install_again(product: &str, wanted: Wanted, line: &str) -> u32 {
    let mut properties = match engine::properties_from(line) {
        Ok(properties) => properties,
        Err(error) => return error,
    };
    properties.push(match wanted {
        Wanted::Same => ("REINSTALL".into(), "ALL".into()),
        Wanted::Add(feature) => ("ADDLOCAL".into(), feature),
        Wanted::Remove(feature) => ("REMOVE".into(), feature),
    });
    engine::perform(Order::install(product, properties))
}

fn remove(product: &str, line: &str) -> u32 {
    match engine::properties_from(line) {
        Ok(properties) => {
            let mut order = Order::install(product, properties);
            order.mode = Mode::Remove;
            engine::perform(order)
        }
        Err(error) => error,
    }
}

pub unsafe fn install_product<L: Letter>(path: *const L, line: *const L) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let (path, line) = unsafe { (or_empty(path), or_empty(line)) };
    if path.is_empty() {
        return error::INVALID_PARAMETER;
    }
    match engine::properties_from(&line) {
        Ok(properties) => engine::perform(Order::install(&path, properties)),
        Err(error) => error,
    }
}

pub unsafe fn configure_product<L: Letter>(product: *const L, level: i32, asked: i32) -> u32 {
    // SAFETY: the same as in the other one.
    unsafe { configure_product_ex(product, level, asked, std::ptr::null()) }
}

pub unsafe fn configure_product_ex<L: Letter>(
    product: *const L,
    level: i32,
    asked: i32,
    line: *const L,
) -> u32 {
    /// The highest one that a feature can have.
    const MOST: i32 = 32767;
    // SAFETY: the caller guarantees the texts.
    let (product, line) = unsafe { (or_empty(product), or_empty(line)) };
    if let Err(error) = Product::known(&product) {
        return error;
    }
    match asked {
        state::ABSENT => remove(&product, &line),
        state::LOCAL | state::SOURCE => {
            let line = format!("{line} ADDLOCAL=ALL");
            install_again(&product, Wanted::Same, &line)
        }
        state::DEFAULT => {
            let line = match level {
                0 => line,
                level => format!("{line} INSTALLLEVEL={}", level.clamp(1, MOST)),
            };
            install_again(&product, Wanted::Same, &line)
        }
        // Only leaving it announced.
        state::ADVERTISED => error::CALL_NOT_IMPLEMENTED,
        _ => error::INVALID_PARAMETER,
    }
}

pub unsafe fn configure_feature<L: Letter>(
    product: *const L,
    feature: *const L,
    asked: i32,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let (product, feature) = unsafe { (or_empty(product), or_empty(feature)) };
    let found = match Product::known(&product) {
        Ok(found) => found,
        Err(error) => return error,
    };
    let Some(now) = found.feature(&feature) else {
        return error::UNKNOWN_FEATURE;
    };
    match asked {
        state::ABSENT => {
            if now == state::ABSENT {
                return error::SUCCESS;
            }
            // Without any of them, nothing of the product is left.
            let features = found.features();
            let is_under = |name: &str| {
                let mut at = name;
                (0..=features.len()).any(|_| {
                    let is_it = at == feature;
                    let parent = features.iter().find(|one| one.name == at);
                    at = parent.map_or("", |one| one.parent.as_str());
                    is_it
                })
            };
            let mut installed = features.iter().filter(|one| one.is_installed);
            match installed.all(|one| is_under(&one.name)) {
                true => remove(&product, ""),
                false => install_again(&product, Wanted::Remove(feature.clone()), ""),
            }
        }
        state::LOCAL | state::SOURCE | state::DEFAULT => {
            if now == state::LOCAL {
                return error::SUCCESS;
            }
            install_again(&product, Wanted::Add(feature), "")
        }
        state::ADVERTISED => error::CALL_NOT_IMPLEMENTED,
        _ => error::INVALID_PARAMETER,
    }
}

/// `REINSTALLMODE_*`: everything is always put back, which includes all that they can ask for.
const REINSTALL_MODES: u32 = 0xFFE;

pub unsafe fn reinstall_product<L: Letter>(product: *const L, mode: u32) -> u32 {
    // SAFETY: the caller guarantees the text.
    let product = unsafe { or_empty(product) };
    if mode & !REINSTALL_MODES != 0 {
        return error::INVALID_PARAMETER;
    }
    match Product::known(&product) {
        Ok(_) => install_again(&product, Wanted::Same, ""),
        Err(error) => error,
    }
}

pub unsafe fn reinstall_feature<L: Letter>(product: *const L, feature: *const L, mode: u32) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let (product, feature) = unsafe { (or_empty(product), or_empty(feature)) };
    if mode & !REINSTALL_MODES != 0 {
        return error::INVALID_PARAMETER;
    }
    match Product::known(&product).map(|found| found.feature(&feature)) {
        Ok(Some(_)) => install_again(&product, Wanted::Same, ""),
        Ok(None) => error::UNKNOWN_FEATURE,
        Err(error) => error,
    }
}

pub unsafe fn install_missing_component<L: Letter>(
    product: *const L,
    component: *const L,
    asked: i32,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let (product, component) = unsafe { (or_empty(product), or_empty(component)) };
    let found = match Product::known(&product) {
        Ok(found) => found,
        Err(error) => return error,
    };
    match asked {
        state::LOCAL | state::SOURCE | state::DEFAULT => {
            match found.component(&component.to_uppercase()) {
                Some(_) => install_again(&product, Wanted::Same, ""),
                None => error::UNKNOWN_COMPONENT,
            }
        }
        _ => error::INVALID_PARAMETER,
    }
}

pub unsafe fn install_missing_file<L: Letter>(product: *const L, file: *const L) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let (product, file) = unsafe { (or_empty(product), or_empty(file)) };
    match Product::known(&product) {
        _ if file.is_empty() => error::INVALID_PARAMETER,
        Ok(_) => install_again(&product, Wanted::Same, ""),
        Err(error) => error,
    }
}

// --- Several as one ---

/// Those that are installed together, to remove them if it is not finished.
struct Transaction {
    handle: u32,
    event: usize,
    /// Those that were not there.
    new: Vec<String>,
    /// Whether something else was changed, which cannot be undone.
    has_changed: bool,
}

static TRANSACTION: Mutex<Option<Transaction>> = Mutex::new(None);

/// `MSITRANSACTION_*`.
const ATTRIBUTES: u32 = 3;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(security: usize, manual: i32, state: i32, name: usize) -> usize;
    fn SetEvent(event: usize) -> i32;
    fn CloseHandle(handle: usize) -> i32;
    fn GetCurrentProcess() -> usize;
    fn DuplicateHandle(
        from: usize,
        handle: usize,
        to: usize,
        target: *mut usize,
        access: u32,
        inherits: i32,
        options: u32,
    ) -> i32;
}

/// Another one for the same event, which whoever asks for it closes.
fn copy_event(event: usize) -> usize {
    const SAME_ACCESS: u32 = 2;
    let mut copy = 0;
    // SAFETY: both are of this process.
    unsafe {
        let own = GetCurrentProcess();
        DuplicateHandle(own, event, own, &mut copy, 0, 0, SAME_ACCESS);
    }
    copy
}

/// Notes down what has been installed or removed, if it is among several.
pub fn note_change(product: &str, was_there: bool, mode: Mode) {
    if let Some(open) = &mut *lock(&TRANSACTION) {
        let is_new = open.new.iter().any(|one| one == product);
        match mode {
            Mode::Install if !was_there => open.new.push(product.into()),
            Mode::Install if is_new => {}
            Mode::Remove if is_new => open.new.retain(|one| one != product),
            _ => open.has_changed = true,
        }
    }
}

pub unsafe fn begin_transaction<L: Letter>(
    name: *const L,
    attributes: u32,
    target: *mut u32,
    event_target: *mut usize,
) -> u32 {
    // SAFETY: the caller guarantees the text.
    let name = unsafe { or_empty(name) };
    if name.is_empty() || target.is_null() || attributes & !ATTRIBUTES != 0 {
        return error::INVALID_PARAMETER;
    }
    let mut open = lock(&TRANSACTION);
    if open.is_some() {
        return error::ALREADY_RUNNING;
    }
    let handle = keep(Object::Transaction);
    // SAFETY: they are not null, or nothing is written, and the caller guarantees them.
    let event = unsafe {
        let event = CreateEventW(0, 1, 0, 0);
        target.write(handle);
        if !event_target.is_null() {
            put(event_target, copy_event(event));
        }
        event
    };
    *open = Some(Transaction {
        handle,
        event,
        new: Vec::new(),
        has_changed: false,
    });
    error::SUCCESS
}

/// Only the one who began it is here: another process does not see it.
pub unsafe fn join_transaction(handle: u32, attributes: u32, event_target: *mut usize) -> u32 {
    if attributes & !ATTRIBUTES != 0 {
        return error::INVALID_PARAMETER;
    }
    let open = lock(&TRANSACTION);
    match &*open {
        Some(open) if open.handle == handle && matches!(find(handle), Ok(Object::Transaction)) => {
            if !event_target.is_null() {
                // SAFETY: it is not null, and the caller guarantees it.
                unsafe { put(event_target, copy_event(open.event)) };
            }
            error::SUCCESS
        }
        _ => error::INVALID_HANDLE_STATE,
    }
}

pub unsafe fn end_transaction(how: i32) -> u32 {
    const ROLLBACK: i32 = 0;
    const COMMIT: i32 = 1;
    if ![ROLLBACK, COMMIT].contains(&how) {
        return error::INVALID_PARAMETER;
    }
    let Some(open) = lock(&TRANSACTION).take() else {
        return error::INSTALL_FAILURE;
    };
    // SAFETY: they were opened when it began.
    unsafe {
        SetEvent(open.event);
        CloseHandle(open.event);
        close_handle(open.handle);
    }
    if how == COMMIT {
        return error::SUCCESS;
    }
    let mut is_undone = !open.has_changed;
    for product in open.new.iter().rev() {
        is_undone &= engine::remove_quietly(product) == error::SUCCESS;
    }
    match is_undone {
        true => error::SUCCESS,
        // What was there before cannot be put back.
        false => error::INSTALL_FAILURE,
    }
}

// --- Leaving something announced ---

// A script of Windows says what would be installed the first time that it is used. Its format is not
// public, and here nothing is installed that way.

fn not_announced(is_valid: bool) -> u32 {
    match is_valid {
        true => error::CALL_NOT_IMPLEMENTED,
        false => error::INVALID_PARAMETER,
    }
}

pub unsafe fn advertise_product<L: Letter>(
    path: *const L,
    _: *const L,
    _: *const L,
    _: u16,
) -> u32 {
    not_announced(!path.is_null())
}

pub unsafe fn advertise_product_ex<L: Letter>(
    path: *const L,
    _: *const L,
    _: *const L,
    _: u16,
    _: u32,
    _: u32,
) -> u32 {
    not_announced(!path.is_null())
}

pub unsafe fn advertise_script<L: Letter>(path: *const L, _: u32, _: *const usize, _: i32) -> u32 {
    not_announced(!path.is_null())
}

pub unsafe fn process_advertise_script<L: Letter>(
    path: *const L,
    _: *const L,
    _: usize,
    _: i32,
    _: i32,
) -> u32 {
    not_announced(!path.is_null())
}

/// The products that someone gives in a list.
pub fn split(list: &str) -> Vec<String> {
    let all = list.split(';').map(str::trim);
    all.filter(|one| !one.is_empty())
        .map(String::from)
        .collect()
}

/// A text that cannot be missing.
pub unsafe fn needed<L: Letter>(text: *const L) -> Answer<String> {
    // SAFETY: the caller guarantees the text.
    let text = unsafe { given(text) };
    text.filter(|text| !text.is_empty())
        .ok_or(error::INVALID_PARAMETER)
}
