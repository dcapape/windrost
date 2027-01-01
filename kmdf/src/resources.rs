//! `WDFCMRESLIST`: the resources that a device has been given.

use crate::nt::*;
use crate::object::{self, Body, Handle, Kind, Settings, body};
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ptr::null_mut;

/// `CM_PARTIAL_RESOURCE_DESCRIPTOR`.
#[repr(C, packed(4))]
#[derive(Clone, Copy, PartialEq)]
pub struct Resource {
    pub kind: u8,
    pub sharing: u8,
    pub flags: u16,
    pub first: u64,
    pub second: u64,
}

impl Resource {
    /// `CM_RESOURCE_INTERRUPT_MESSAGE`, if it is an interrupt.
    pub fn is_message(&self) -> bool {
        self.flags & 2 != 0
    }

    /// How many messages there are in an interrupt as the device has it.
    pub fn messages(&self) -> u32 {
        match self.is_message() {
            true => (self.first as u32 >> 16).max(1),
            false => 1,
        }
    }

    /// One of them, in an interrupt as the processor sees it.
    pub fn message(self, which: u32) -> Self {
        Self {
            first: self.first + (u64::from(which) << 32),
            ..self
        }
    }
}

struct List {
    all: UnsafeCell<Vec<Resource>>,
}

impl Body for List {
    const KIND: Kind = Kind::Resources;
}

/// A `CM_RESOURCE_LIST`, which may not be there.
pub unsafe fn from_kernel(device: Handle, list: *const u32) -> Result<Handle> {
    let mut all = Vec::new();
    // How many lists, the kind of bus and its number, and version and revision.
    if !list.is_null() && *list != 0 {
        let count = *list.add(4) as usize;
        let first = list.add(5).cast::<Resource>();
        all.extend((0..count).map(|at| first.add(at).read_unaligned()));
    }
    let all = UnsafeCell::new(all);
    object::create_under(device, &Settings::NONE, List { all })
}

pub unsafe fn all<'a>(list: Handle) -> &'a mut Vec<Resource> {
    &mut *body::<List>(list).all.get()
}

pub unsafe extern "win64" fn count(_: Handle, list: Handle) -> u32 {
    all(list).len() as u32
}

pub unsafe extern "win64" fn get(_: Handle, list: Handle, at: u32) -> *mut Resource {
    all(list)
        .get_mut(at as usize)
        .map_or(null_mut(), |one| &raw mut *one)
}

pub unsafe extern "win64" fn append(_: Handle, list: Handle, one: *const Resource) -> i32 {
    all(list).push(one.read_unaligned());
    SUCCESS
}

pub unsafe extern "win64" fn insert(_: Handle, list: Handle, one: *const Resource, at: u32) -> i32 {
    let (all, at) = (all(list), at as usize);
    if at > all.len() {
        return INVALID_PARAMETER;
    }
    all.insert(at, one.read_unaligned());
    SUCCESS
}

pub unsafe extern "win64" fn remove(_: Handle, list: Handle, at: u32) {
    let all = all(list);
    if (at as usize) < all.len() {
        all.remove(at as usize);
    }
}

pub unsafe extern "win64" fn remove_one(_: Handle, list: Handle, one: *const Resource) {
    let all = all(list);
    if let Some(at) = all.iter().position(|other| core::ptr::eq(other, one)) {
        all.remove(at);
    }
}
