//! The rest: memory, texts, the time, the processors, and what is asked of the system.

use crate::TAG;
use crate::kernel::*;
use crate::layout::*;
use crate::nt::*;
use core::ffi::c_void;
use core::ptr::null_mut;

pub unsafe fn allocate(size: usize) -> *mut u8 {
    ExAllocatePoolWithTag(NON_PAGED, size, TAG)
}

pub unsafe fn free(block: *mut u8) {
    ExFreePoolWithTag(block, TAG);
}

// Memory.

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateMemoryWithTagPriority(
    _: *mut c_void,
    size: u32,
    tag: u32,
    _priority: u32,
) -> *mut u8 {
    ExAllocatePoolWithTag(NON_PAGED, size as usize, tag)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeMemoryWithTagPriority(
    _: *mut c_void,
    block: *mut u8,
    tag: u32,
) {
    ExFreePoolWithTag(block, tag);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateMemoryWithTag(
    result: *mut *mut u8,
    size: u32,
    tag: u32,
) -> i32 {
    *result = ExAllocatePoolWithTag(NON_PAGED, size as usize, tag);
    match (*result).is_null() {
        true => status::FAILURE,
        false => SUCCESS,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeMemoryWithTag(block: *mut u8, tag: u32) {
    ExFreePoolWithTag(block, tag);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeMemory(block: *mut u8, _size: u32, _flags: u32) {
    free(block);
}

/// `NDIS_GENERIC_OBJECT`, and behind it what the driver asks for.
#[repr(C)]
pub struct Generic {
    header: Header,
    caller: u64,
    callers_caller: u64,
    driver: *mut Driver,
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateGenericObject(
    driver: *mut Driver,
    tag: u32,
    size: u16,
) -> *mut Generic {
    let whole = size_of::<Generic>() + usize::from(size);
    let object = ExAllocatePoolWithTag(NON_PAGED, whole, tag);
    if !object.is_null() {
        object.write_bytes(0, whole);
        let object = object.cast::<Generic>();
        (*object).header = Header::of::<Generic>(kind::DEFAULT, 1);
        (*object).driver = driver;
    }
    object.cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeGenericObject(object: *mut Generic) {
    free(object.cast());
}

// Texts.

/// From one byte for each letter, with new memory.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisInitializeString(target: *mut UnicodeString, text: *const u8) {
    let length = strlen(text.cast());
    let size = (length as u16 + 1) * 2;
    let buffer = allocate(size.into()).cast::<u16>();
    *target = UnicodeString::NONE;
    if !buffer.is_null() {
        for at in 0..=length {
            *buffer.add(at) = (*text.add(at)).into();
        }
        *target = UnicodeString {
            length: size - 2,
            maximum: size,
            buffer,
        };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisInitAnsiString(target: *mut AnsiString, text: *const u8) {
    let length = match text.is_null() {
        true => 0,
        false => strlen(text.cast()) as u16,
    };
    target.write(AnsiString {
        length,
        maximum: length + u16::from(!text.is_null()),
        buffer: text.cast_mut(),
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisInitUnicodeString(target: *mut UnicodeString, text: *const u16) {
    let length = match text.is_null() {
        true => 0,
        false => wcslen(text) as u16 * 2,
    };
    target.write(UnicodeString {
        length,
        maximum: length + u16::from(!text.is_null()) * 2,
        buffer: text.cast_mut(),
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAnsiStringToUnicodeString(
    target: *mut UnicodeString,
    source: *const AnsiString,
) -> i32 {
    RtlAnsiStringToUnicodeString(target, source, 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisUnicodeStringToAnsiString(
    target: *mut AnsiString,
    source: *const UnicodeString,
) -> i32 {
    RtlUnicodeStringToAnsiString(target, source, 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisUpcaseUnicodeString(
    target: *mut UnicodeString,
    source: *const UnicodeString,
) -> i32 {
    RtlUpcaseUnicodeString(target, source, 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisEqualString(
    one: *const UnicodeString,
    other: *const UnicodeString,
    any_case: u8,
) -> u8 {
    RtlEqualUnicodeString(one, other, any_case)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGetRoutineAddress(name: *const UnicodeString) -> *mut c_void {
    MmGetSystemRoutineAddress(name)
}

// The time.

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMSleep(microseconds: u32) {
    let time = -10 * i64::from(microseconds);
    KeDelayExecutionThread(0, 0, &time);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisStallExecution(microseconds: u32) {
    KeStallExecutionProcessor(microseconds);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGetCurrentSystemTime(time: *mut i64) {
    KeQuerySystemTimePrecise(time);
}

/// In milliseconds.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGetSystemUpTimeEx(time: *mut u64) {
    *time = KeQueryInterruptTime() / 10_000;
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGetSystemUpTime(time: *mut u32) {
    *time = (KeQueryInterruptTime() / 10_000) as u32;
}

// The processors, which are all in the first group.

const ALL_GROUPS: u16 = 0xFFFF;

unsafe fn processors() -> u32 {
    KeQueryActiveProcessorCount(null_mut())
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisSystemProcessorCount() -> i8 {
    processors() as i8
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisSystemActiveProcessorCount(affinity: *mut u64) -> u32 {
    KeQueryActiveProcessorCount(affinity)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGroupActiveProcessorCount(group: u16) -> u32 {
    match group {
        0 | ALL_GROUPS => processors(),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGroupMaxProcessorCount(group: u16) -> u32 {
    NdisGroupActiveProcessorCount(group)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGroupActiveProcessorMask(group: u16) -> u64 {
    match group {
        0 => KeQueryActiveProcessors(),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisActiveGroupCount() -> u16 {
    1
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisMaxGroupCount() -> u16 {
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisCurrentProcessorIndex() -> u32 {
    KeGetCurrentProcessorNumberEx(null_mut())
}

/// `PROCESSOR_NUMBER`: the group, the number in it, and nothing else.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisCurrentGroupAndProcessor() -> u32 {
    let mut number = [0; 4];
    KeGetCurrentProcessorNumberEx(&mut number);
    u32::from_le_bytes(number)
}

const NO_PROCESSOR: u32 = u32::MAX;

/// The structure is passed in a register.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisProcessorNumberToIndex(number: u32) -> u32 {
    let [group, _, index, _] = number.to_le_bytes().map(u32::from);
    match group == 0 && index < processors() {
        true => index,
        false => NO_PROCESSOR,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisProcessorIndexToNumber(index: u32, number: *mut [u8; 4]) -> i32 {
    if index >= processors() {
        *number = [0; 4];
        return INVALID_PARAMETER;
    }
    *number = [0, 0, index as u8, 0];
    SUCCESS
}

/// Receiving in several processors at once is not offered.
#[unsafe(no_mangle)]
pub extern "win64" fn NdisGetRssProcessorInformation(
    _: *mut c_void,
    _: *mut c_void,
    _: *mut usize,
) -> i32 {
    NOT_SUPPORTED
}

// Versions and records.

#[unsafe(no_mangle)]
pub extern "win64" fn NdisGetVersion() -> u32 {
    let (major, minor) = VERSION;
    u32::from(major) << 16 | u32::from(minor)
}

/// The console says it, because nobody keeps what the drivers record. The values that follow are not
/// read.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisWriteErrorLogEntry(_: *mut c_void, code: u32, _count: u32) {
    DbgPrint(
        c"NDIS: un controlador de red registra el error 0x%08X.\n".as_ptr(),
        code,
    );
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisWriteEventLogEntry(
    _: *mut c_void,
    _: u32,
    _: u32,
    _: u16,
    _: *mut c_void,
    _: u32,
    _: *mut c_void,
) -> i32 {
    NOT_SUPPORTED
}
