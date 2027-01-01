//! What only NDIS uses of the kernel.

#![allow(non_snake_case, reason = "they are the names that they have")]

use crate::nt::{Event, Mdl, UnicodeString};
use core::ffi::c_void;

/// `ANSI_STRING`.
#[repr(C)]
pub struct AnsiString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *mut u8,
}

/// What windrost wants to know of a card.
#[repr(C)]
pub struct Card {
    pub size: u32,
    pub mac: [u8; 6],
    pub is_up: u8,
    pub context: *mut c_void,
    pub send: unsafe extern "win64" fn(*mut c_void, *const u8, u32),
}

/// A part of a frame.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Piece {
    pub address: *const u8,
    pub size: usize,
}

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    pub fn WindrostAttachNetwork(card: *const Card) -> i32;
    pub fn WindrostDetachNetwork();
    pub fn WindrostReceiveNetwork(pieces: *const Piece, count: u32);
    pub fn WindrostChangeNetworkLink(is_up: u8);

    pub fn KeAcquireSpinLockAtDpcLevel(lock: *mut u64);
    pub fn KeReleaseSpinLockFromDpcLevel(lock: *mut u64);
    pub fn KeResetEvent(event: *mut Event) -> i32;
    pub fn KeDelayExecutionThread(mode: u8, alertable: u8, time: *const i64) -> i32;
    pub fn KeQueryInterruptTime() -> u64;
    pub fn KeQuerySystemTimePrecise(time: *mut i64);
    pub fn KeStallExecutionProcessor(microseconds: u32);
    pub fn KeQueryActiveProcessorCount(affinity: *mut u64) -> u32;
    pub fn KeQueryActiveProcessors() -> u64;
    pub fn KeGetCurrentProcessorNumberEx(number: *mut [u8; 4]) -> u32;
    pub fn MmMapIoSpace(place: u64, size: usize, cache: u32) -> *mut u8;
    pub fn MmUnmapIoSpace(address: *mut u8, size: usize);
    pub fn IoBuildPartialMdl(source: *const Mdl, target: *mut Mdl, address: *mut u8, size: u32);
    pub fn ZwEnumerateKey(
        handle: u64,
        index: u32,
        class: u32,
        target: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    pub fn RtlAnsiStringToUnicodeString(
        target: *mut UnicodeString,
        source: *const AnsiString,
        allocate: u8,
    ) -> i32;
    pub fn RtlUnicodeStringToAnsiString(
        target: *mut AnsiString,
        source: *const UnicodeString,
        allocate: u8,
    ) -> i32;
    pub fn RtlUpcaseUnicodeString(
        target: *mut UnicodeString,
        source: *const UnicodeString,
        allocate: u8,
    ) -> i32;
    pub fn RtlEqualUnicodeString(
        one: *const UnicodeString,
        other: *const UnicodeString,
        any_case: u8,
    ) -> u8;
    pub fn MmGetSystemRoutineAddress(name: *const UnicodeString) -> *mut c_void;
}

// The compiler also calls them on its own, when it finds a loop that does the same.
#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    pub fn strlen(text: *const core::ffi::c_char) -> usize;
    pub fn wcslen(text: *const u16) -> usize;
}
