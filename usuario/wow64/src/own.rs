//! Windows functions that are not called as they are: they only exist in 32 bits, or what they receive or
//! give back depends on more than its type.

use crate::gateway::{Call, Own};
use crate::{
    bytes, call, fail, kernel32, link_name, lists, low, printf, read, seh, sync, thread, write,
};
use crate::{exports, messages, sheets};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// Name, function and how many places it takes off the stack.
const ALL: &[(&str, Own, usize)] = &[
    // What waits.
    ("InitializeCriticalSection", sync::initialize, 1),
    (
        "InitializeCriticalSectionAndSpinCount",
        sync::initialize_with_spins,
        2,
    ),
    (
        "InitializeCriticalSectionEx",
        sync::initialize_with_spins,
        3,
    ),
    ("RtlInitializeCriticalSection", sync::initialize_status, 1),
    (
        "RtlInitializeCriticalSectionAndSpinCount",
        sync::initialize_status,
        2,
    ),
    ("RtlInitializeCriticalSectionEx", sync::initialize_status, 3),
    ("SetCriticalSectionSpinCount", sync::set_spins, 2),
    ("DeleteCriticalSection", sync::delete, 1),
    ("RtlDeleteCriticalSection", sync::delete, 1),
    ("EnterCriticalSection", sync::enter, 1),
    ("RtlEnterCriticalSection", sync::enter, 1),
    ("TryEnterCriticalSection", sync::try_enter, 1),
    ("RtlTryEnterCriticalSection", sync::try_enter, 1),
    ("LeaveCriticalSection", sync::leave, 1),
    ("RtlLeaveCriticalSection", sync::leave, 1),
    ("InitializeSRWLock", sync::clear, 1),
    ("RtlInitializeSRWLock", sync::clear, 1),
    ("InitializeConditionVariable", sync::clear, 1),
    ("RtlInitializeConditionVariable", sync::clear, 1),
    ("InitOnceInitialize", sync::clear, 1),
    ("RtlRunOnceInitialize", sync::clear, 1),
    ("AcquireSRWLockExclusive", sync::lock_exclusive, 1),
    ("RtlAcquireSRWLockExclusive", sync::lock_exclusive, 1),
    ("AcquireSRWLockShared", sync::lock_shared, 1),
    ("RtlAcquireSRWLockShared", sync::lock_shared, 1),
    ("TryAcquireSRWLockExclusive", sync::try_exclusive, 1),
    ("RtlTryAcquireSRWLockExclusive", sync::try_exclusive, 1),
    ("TryAcquireSRWLockShared", sync::try_shared, 1),
    ("RtlTryAcquireSRWLockShared", sync::try_shared, 1),
    ("ReleaseSRWLockExclusive", sync::unlock_exclusive, 1),
    ("RtlReleaseSRWLockExclusive", sync::unlock_exclusive, 1),
    ("ReleaseSRWLockShared", sync::unlock_shared, 1),
    ("RtlReleaseSRWLockShared", sync::unlock_shared, 1),
    ("WakeConditionVariable", sync::wake, 1),
    ("RtlWakeConditionVariable", sync::wake, 1),
    ("WakeAllConditionVariable", sync::wake_everyone, 1),
    ("RtlWakeAllConditionVariable", sync::wake_everyone, 1),
    ("SleepConditionVariableCS", sync::sleep_section, 3),
    ("SleepConditionVariableSRW", sync::sleep_lock, 4),
    ("InitOnceExecuteOnce", sync::execute_once, 4),
    ("InitOnceBeginInitialize", sync::begin_initialize, 4),
    ("InitOnceComplete", sync::complete_once, 3),
    ("RtlRunOnceExecuteOnce", sync::rtl_execute_once, 4),
    ("RtlRunOnceBeginInitialize", sync::rtl_begin_initialize, 3),
    ("RtlRunOnceComplete", sync::rtl_complete_once, 3),
    ("InitializeSListHead", sync::start_list, 1),
    ("RtlInitializeSListHead", sync::start_list, 1),
    ("InterlockedPushEntrySList", sync::push, 2),
    ("RtlInterlockedPushEntrySList", sync::push, 2),
    ("InterlockedPopEntrySList", sync::pop, 1),
    ("RtlInterlockedPopEntrySList", sync::pop, 1),
    ("InterlockedFlushSList", sync::flush, 1),
    ("RtlInterlockedFlushSList", sync::flush, 1),
    ("QueryDepthSList", sync::depth, 1),
    ("RtlQueryDepthSList", sync::depth, 1),
    ("RtlFirstEntrySList", sync::first, 1),
    ("InterlockedIncrement", sync::increment, 1),
    ("InterlockedDecrement", sync::decrement, 1),
    ("InterlockedExchange", sync::exchange, 2),
    ("InterlockedExchangeAdd", sync::exchange_add, 2),
    ("InterlockedCompareExchange", sync::compare_exchange, 3),
    ("InterlockedCompareExchange64", sync::compare_exchange_64, 5),
    // Exceptions.
    ("RaiseException", seh::raise_exception, 4),
    ("RtlRaiseException", seh::raise_record, 1),
    ("RtlRaiseStatus", seh::raise_status, 1),
    ("RtlUnwind", seh::rtl_unwind, 4),
    ("SetUnhandledExceptionFilter", seh::set_unhandled, 1),
    ("RtlSetUnhandledExceptionFilter", seh::set_unhandled, 1),
    ("UnhandledExceptionFilter", seh::unhandled, 1),
    ("AddVectoredExceptionHandler", seh::add_vectored, 2),
    ("RtlAddVectoredExceptionHandler", seh::add_vectored, 2),
    ("RemoveVectoredExceptionHandler", seh::remove_vectored, 1),
    ("RtlRemoveVectoredExceptionHandler", seh::remove_vectored, 1),
    ("AddVectoredContinueHandler", seh::add_continuing, 2),
    ("RemoveVectoredContinueHandler", seh::remove_continuing, 1),
    ("RtlAddVectoredContinueHandler", seh::add_continuing, 2),
    (
        "RtlRemoveVectoredContinueHandler",
        seh::remove_continuing,
        1,
    ),
    ("RtlCaptureContext", seh::capture, 1),
    // What is written for a debugger. They take as much as they are given.
    ("DbgPrint", nothing, 0),
    ("DbgPrintEx", nothing, 0),
    ("GetThreadContext", seh::get_context, 2),
    ("SetThreadContext", seh::set_context, 2),
    ("RtlCaptureStackBackTrace", nothing, 4),
    ("CaptureStackBackTrace", nothing, 4),
    // Threads.
    ("TlsAlloc", tls_alloc, 0),
    ("TlsFree", tls_free, 1),
    ("TlsGetValue", tls_get, 1),
    ("TlsSetValue", tls_set, 2),
    ("SwitchToFiber", switch_to_fiber, 1),
    ("NtCurrentTeb", current_teb, 0),
    ("RtlGetCurrentPeb", current_peb, 0),
    ("EncodePointer", same, 1),
    ("DecodePointer", same, 1),
    ("EncodeSystemPointer", same, 1),
    ("DecodeSystemPointer", same, 1),
    ("RtlEncodePointer", same, 1),
    ("RtlDecodePointer", same, 1),
    // The system.
    ("GetProcAddress", get_address, 2),
    ("GetModuleHandleA", exports::module, 1),
    ("GetModuleHandleW", exports::module, 1),
    ("LoadLibraryA", exports::module, 1),
    ("LoadLibraryW", exports::module, 1),
    ("LoadLibraryExA", exports::module, 3),
    ("LoadLibraryExW", exports::module, 3),
    ("Wow64DisableWow64FsRedirection", without_redirection, 1),
    ("Wow64RevertWow64FsRedirection", without_redirection, 1),
    ("LdrGetProcedureAddress", native_address, 4),
    ("NtQuerySystemInformation", lists::system_information, 4),
    ("ZwQuerySystemInformation", lists::system_information, 4),
    (
        "RtlGetNativeSystemInformation",
        lists::system_information,
        4,
    ),
    ("NtQueryInformationThread", lists::thread_information, 5),
    ("ZwQueryInformationThread", lists::thread_information, 5),
    ("GetQueuedCompletionStatus", lists::completion, 5),
    ("GetSystemInfo", system_information, 1),
    ("UpdateProcThreadAttribute", update_attribute, 7),
    ("VirtualQuery", query_memory, 3),
    ("VirtualQueryEx", query_memory, 4),
    ("GlobalMemoryStatus", memory_status, 1),
    ("GlobalMemoryStatusEx", memory_status_extended, 1),
    ("FormatMessageA", printf::format_message, 7),
    ("FormatMessageW", printf::format_message, 7),
    ("NtQueryInformationProcess", lists::process_information, 5),
    ("ZwQueryInformationProcess", lists::process_information, 5),
    // Numbers of 64 bits.
    ("_alldiv", signed_divide, 4),
    ("_allrem", signed_divide, 4),
    ("_aulldiv", divide, 4),
    ("_aullrem", divide, 4),
    ("_allmul", multiply, 4),
    // Lists.
    ("SetFileInformationByHandle", lists::set_file, 4),
    ("NtSetInformationFile", lists::set_file, 5),
    ("ZwSetInformationFile", lists::set_file, 5),
    ("EnumProcessModules", lists::modules, 4),
    ("K32EnumProcessModules", lists::modules, 4),
    ("EnumProcessModulesEx", lists::modules, 5),
    ("K32EnumProcessModulesEx", lists::modules, 5),
    ("CommandLineToArgvW", lists::command_line, 2),
    ("GetTokenInformation", lists::token, 5),
    ("GetObjectA", lists::object, 3),
    ("GetObjectW", lists::object, 3),
    ("gethostbyname", lists::host, 1),
    ("gethostbyaddr", lists::host, 3),
    ("getservbyname", lists::service, 2),
    ("getservbyport", lists::service, 2),
    ("getprotobyname", lists::service, 1),
    ("getprotobynumber", lists::service, 1),
    ("getaddrinfo", lists::address_info, 4),
    ("GetAddrInfoW", lists::address_info, 4),
    ("freeaddrinfo", lists::free_address_info, 1),
    ("FreeAddrInfoW", lists::free_address_info, 1),
    ("StartServiceCtrlDispatcherA", lists::services, 1),
    ("StartServiceCtrlDispatcherW", lists::services, 1),
    ("GetAdaptersAddresses", lists::adapter_addresses, 5),
    ("GetAdaptersInfo", lists::adapters, 2),
    ("PropertySheetA", sheets::show_sheet, 1),
    ("PropertySheetW", sheets::show_sheet, 1),
    ("CreatePropertySheetPageA", sheets::create_page, 1),
    ("CreatePropertySheetPageW", sheets::create_page, 1),
    ("TaskDialogIndirect", sheets::task_dialog, 4),
    ("QueryActCtxW", lists::activation, 7),
    ("MiniDumpWriteDump", not_supported, 7),
    ("GetPerAdapterInfo", lists::adapters, 3),
    ("GetNetworkParams", lists::adapters, 2),
    ("GetLogicalProcessorInformation", lists::processors, 2),
    (
        "GetLogicalProcessorInformationEx",
        lists::processors_more,
        3,
    ),
    ("QueryServiceConfig2A", lists::service_details, 5),
    ("QueryServiceConfig2W", lists::service_details, 5),
    ("ChangeServiceConfig2A", lists::change_service, 3),
    ("ChangeServiceConfig2W", lists::change_service, 3),
    ("EnumDependentServicesA", lists::answer, 6),
    ("EnumDependentServicesW", lists::answer, 6),
    ("EnumPrinterDriversA", lists::answer, 7),
    ("EnumPrinterDriversW", lists::answer, 7),
    ("EnumJobsA", lists::answer, 8),
    ("EnumJobsW", lists::answer, 8),
    ("EnumServicesStatusA", lists::answer, 8),
    ("EnumServicesStatusW", lists::answer, 8),
    ("EnumServicesStatusExA", lists::answer, 10),
    ("EnumServicesStatusExW", lists::answer, 10),
    ("QueryServiceConfigA", lists::answer, 4),
    ("QueryServiceConfigW", lists::answer, 4),
    ("EnumPrintersA", lists::answer, 7),
    ("EnumPrintersW", lists::answer, 7),
    ("GetPrinterA", lists::answer, 5),
    ("GetPrinterW", lists::answer, 5),
    // Windows.
    ("SendMessageA", messages::send, 4),
    ("SendMessageW", messages::send, 4),
    ("SendDlgItemMessageA", messages::send_to_item, 5),
    ("SendDlgItemMessageW", messages::send_to_item, 5),
    ("SendMessageTimeoutA", messages::send_with_timeout, 7),
    ("SendMessageTimeoutW", messages::send_with_timeout, 7),
    ("DefWindowProcA", messages::send, 4),
    ("DefWindowProcW", messages::send, 4),
    ("DefDlgProcA", messages::send, 4),
    ("DefDlgProcW", messages::send, 4),
    ("DefMDIChildProcA", messages::send, 4),
    ("DefMDIChildProcW", messages::send, 4),
    ("DefFrameProcA", messages::default_frame, 5),
    ("DefFrameProcW", messages::default_frame, 5),
    ("CallWindowProcA", messages::call_procedure, 5),
    ("CallWindowProcW", messages::call_procedure, 5),
    ("GetWindowLongA", messages::get_long, 2),
    ("GetWindowLongW", messages::get_long, 2),
    ("SetWindowLongA", messages::set_long, 3),
    ("SetWindowLongW", messages::set_long, 3),
    ("GetClassLongA", messages::get_long, 2),
    ("GetClassLongW", messages::get_long, 2),
    ("SetClassLongA", messages::set_long, 3),
    ("SetClassLongW", messages::set_long, 3),
    ("SetWindowsHookExA", messages::set_hook, 4),
    ("SetWindowsHookExW", messages::set_hook, 4),
];

/// What would need the registers of 64 bits.
unsafe fn not_supported(_: &mut Call) -> u64 {
    const NOT_SUPPORTED: u32 = 50;
    fail(NOT_SUPPORTED)
}

pub fn find(name: &str) -> Option<(Own, usize)> {
    let found = ALL.iter().find(|one| one.0 == name);
    found.map(|&(_, function, places)| (function, places))
}

unsafe fn nothing(_call: &mut Call) -> u64 {
    0
}

/// The folders of a 32-bit program are never other ones, so it is already as it asks.
unsafe fn without_redirection(_call: &mut Call) -> u64 {
    1
}

/// In the other one they get a number of 64 bits. Nobody looks at what it gives.
unsafe fn same(call: &mut Call) -> u64 {
    call.argument(0) as u64
}

unsafe fn current_teb(_call: &mut Call) -> u64 {
    thread::teb_32() as u64
}

unsafe fn current_peb(_call: &mut Call) -> u64 {
    unsafe { read::<u32>(thread::teb_32() + thread::teb::PEB) as u64 }
}

unsafe fn tls_alloc(call_: &mut Call) -> u64 {
    let index = unsafe { call(call_.target, &[]) };
    thread::clear_slot(index as u32);
    index
}

unsafe fn tls_free(call_: &mut Call) -> u64 {
    thread::clear_slot(call_.argument(0));
    unsafe { call(call_.target, &[call_.argument(0) as u64]) }
}

unsafe fn tls_get(call_: &mut Call) -> u64 {
    unsafe {
        match thread::slot(call_.argument(0)) {
            Some(at) => {
                crate::RtlSetLastWin32Error(0);
                read::<u32>(at) as u64
            }
            None => call(call_.target, &[call_.argument(0) as u64]),
        }
    }
}

unsafe fn tls_set(call_: &mut Call) -> u64 {
    unsafe {
        match thread::slot(call_.argument(0)) {
            Some(at) => {
                write(at, call_.argument(1));
                1
            }
            None => call(call_.target, &[call_.argument(0) as u64, call_.signed(1)]),
        }
    }
}

/// Each fiber has its own list of exception handlers.
unsafe fn switch_to_fiber(call_: &mut Call) -> u64 {
    unsafe {
        let at = thread::teb_32() + thread::teb::EXCEPTIONS;
        let own = read::<u32>(at);
        write(at, thread::NOBODY);
        let result = call(call_.target, &[call_.signed(0)]);
        // It may have come back in another thread.
        write(thread::teb_32() + thread::teb::EXCEPTIONS, own);
        result
    }
}

/// `GetProcAddress(module, name)`.
unsafe fn get_address(call_: &mut Call) -> u64 {
    unsafe { address_of(call_.target, call_.signed(0), call_.argument(1)) }
}

/// With the `GetProcAddress` of 64 bits.
unsafe fn address_of(get: u64, module: u64, name: u32) -> u64 {
    const NOT_FOUND: u32 = 127;
    unsafe {
        let found = call(get, &[module, name as u64]);
        if let Some(own) = crate::gateway::behind(found) {
            return own as u64;
        }
        let module = match module {
            0 => kernel32("GetModuleHandleW", &[0]),
            _ => module,
        };
        if found != 0 && is_32(found) {
            return found;
        }
        // It can be one that only exists in 32 bits, or be asked by its number.
        let text = match name >> 16 {
            0 => exported_name(module, name),
            _ => core::str::from_utf8(bytes(name)).ok(),
        };
        let found = match text {
            Some(text) if found != 0 || !is_32(module) => link_name(text, found),
            _ => 0,
        };
        match found {
            0 => crate::fail(NOT_FOUND),
            _ => {
                crate::RtlSetLastWin32Error(0);
                found as u64
            }
        }
    }
}

/// `LdrGetProcedureAddress(module, name, number, address)`, whose name says how long it is.
unsafe fn native_address(call_: &mut Call) -> u64 {
    const NOT_FOUND: u64 = 0xC000_0139;
    unsafe {
        let (module, name) = (call_.signed(0), call_.argument(1));
        let name = match name {
            0 => call_.argument(2),
            _ => {
                let length = read::<u16>(name) as usize;
                let from = read::<u32>(name + 4) as u64 as *const u8;
                let mut text = alloc::vec![0u8; length + 1];
                text.as_mut_ptr().copy_from_nonoverlapping(from, length);
                low(text.leak().as_ptr() as u64)
            }
        };
        let get = crate::function("kernel32.dll", "GetProcAddress");
        let found = address_of(get, module, name);
        crate::gateway::give(call_.argument(3), found as u32);
        if found == 0 { NOT_FOUND } else { 0 }
    }
}

/// Whether an address is inside an image of 32-bit code.
fn is_32(address: u64) -> bool {
    const FROM_ADDRESS: u64 = 6;
    const MAGIC_32: u16 = 0x10B;
    let mut module = 0u64;
    // SAFETY: the images that are loaded are already validated.
    unsafe {
        let at = &raw mut module as u64;
        let found = kernel32("GetModuleHandleExW", &[FROM_ADDRESS, address, at]);
        let module = (&raw const module).read_volatile();
        found as u32 != 0 && module != 0 && read::<u16>(optional_header(module)) == MAGIC_32
    }
}

unsafe fn optional_header(module: u64) -> u32 {
    unsafe { low(module) + read::<u32>(low(module) + 0x3C) + 24 }
}

/// The name of the function with that number in a 64-bit DLL.
pub unsafe fn exported_name(module: u64, ordinal: u32) -> Option<&'static str> {
    unsafe {
        let base = low(module);
        let exports = base + read::<u32>(optional_header(module) + 112);
        if exports == base {
            return None;
        }
        let index = ordinal.wrapping_sub(read::<u32>(exports + 16));
        let count = read::<u32>(exports + 24);
        let names = base + read::<u32>(exports + 32);
        let ordinals = base + read::<u32>(exports + 36);
        let mut all = 0..count;
        let found = all.find(|&one| read::<u16>(ordinals + one * 2) as u32 == index)?;
        core::str::from_utf8(bytes(base + read::<u32>(names + found * 4))).ok()
    }
}

/// The computer that a 32-bit program sees.
unsafe fn system_information(call_: &mut Call) -> u64 {
    const PENTIUM: u32 = 586;
    unsafe {
        let mut own = [0u64; 6];
        call(call_.target, &[own.as_mut_ptr() as u64]);
        let own = own.as_ptr() as *const u32;
        let to = call_.argument(0);
        let part = |index: usize| own.add(index).read_volatile();
        // Kind and page size, where programs can be, which processors, how many and what they are.
        write(
            to,
            [
                0u32,
                part(1),
                0x1_0000,
                0x7FFE_FFFF,
                part(6),
                part(8),
                PENTIUM,
                part(10),
                part(11),
            ],
        );
    }
    0
}

/// `UpdateProcThreadAttribute(list, flags, kind, value, size, previous, returned)`. The list keeps where
/// each value is, and those that have handles or addresses are smaller here.
unsafe fn update_attribute(call_: &mut Call) -> u64 {
    const PARENT: u32 = 0x2_0000;
    const HANDLES: u32 = 0x2_0002;
    const CAPABILITIES: u32 = 0x2_0009;
    const JOBS: u32 = 0x2_000D;
    const CONSOLE: u32 = 0x2_0016;
    unsafe {
        let [kind, value, size] = [2, 3, 4].map(|index| call_.argument(index));
        let handle = |at: u32| read::<i32>(at) as u64;
        let (value, size) = match kind {
            PARENT | HANDLES | JOBS => {
                let all: Vec<u64> = (0..size / 4).map(|at| handle(value + at * 4)).collect();
                // The list does not say when it stops being used.
                let all = all.leak();
                (all.as_ptr() as u64, size_of_val(all) as u64)
            }
            CONSOLE => (value as i32 as u64, 8),
            CAPABILITIES if size == 16 => {
                let [identity, list, count, reserved] = read::<[u32; 4]>(value);
                let each = |at: u32| read::<[u32; 2]>(list + at * 8).map(u64::from);
                let list: Vec<[u64; 2]> = (0..count).map(each).collect();
                let whole = [
                    identity as u64,
                    list.leak().as_ptr() as u64,
                    count as u64 | (reserved as u64) << 32,
                ];
                (Box::leak(Box::new(whole)).as_ptr() as u64, 24)
            }
            _ => (value as u64, size as u64),
        };
        let (list, flags) = (call_.argument(0) as u64, call_.argument(1) as u64);
        call(call_.target, &[list, flags, kind as u64, value, size, 0, 0])
    }
}

/// `VirtualQuery(address, buffer, size)`, which returns how much it has filled.
unsafe fn query_memory(call_: &mut Call) -> u64 {
    let Some(layout) = crate::signatures::layout("MEMORY_BASIC_INFORMATION") else {
        return 0;
    };
    let first = call_.name.ends_with("Ex") as usize;
    unsafe {
        let mut own = [0u64; 6];
        let at = own.as_mut_ptr() as u64;
        let size = layout.size_64 as u64;
        let (process, address) = (call_.signed(0), call_.argument(first) as u64);
        let result = match first {
            0 => call(call_.target, &[address, at, size]),
            _ => call(call_.target, &[process, address, at, size]),
        };
        if result == 0 || (call_.argument(first + 2) as usize) < layout.size_32 {
            return 0;
        }
        crate::convert::narrow(layout, at, call_.argument(first + 1));
    }
    layout.size_32 as u64
}

/// It cannot say more than 2 GB.
unsafe fn memory_status(call_: &mut Call) -> u64 {
    unsafe {
        let mut own = [0u64; 7];
        call(call_.target, &[own.as_mut_ptr() as u64]);
        let to = call_.argument(0);
        write(to, 32u32);
        write(to + 4, (own[0] >> 32) as u32);
        for (index, one) in own[1..].iter().enumerate() {
            let value = (one as *const u64).read_volatile();
            write(to + 8 + index as u32 * 4, value.min(0x7FFF_FFFF) as u32);
        }
    }
    0
}

/// The same structure in both, but a program does not have as much room.
unsafe fn memory_status_extended(call_: &mut Call) -> u64 {
    const ROOM: u64 = 0x7FFE_0000;
    /// Where the size of its room and what is left of it are.
    const TOTAL: u32 = 40;
    unsafe {
        let result = call(call_.target, &[call_.signed(0)]);
        if result as u32 != 0 {
            let at = call_.argument(0) + TOTAL;
            let [total, free] = read::<[u64; 2]>(at);
            let used = total.saturating_sub(free);
            write(at, [ROOM, ROOM.saturating_sub(used)]);
        }
        result
    }
}

unsafe fn signed_divide(call: &mut Call) -> u64 {
    let (from, by) = (call.long(0) as i64, call.long(2) as i64);
    match (by, call.name) {
        (0, _) => unsafe { divided_by_zero(call) },
        (_, "_alldiv") => from.wrapping_div(by) as u64,
        _ => from.wrapping_rem(by) as u64,
    }
}

unsafe fn divide(call: &mut Call) -> u64 {
    let (from, by) = (call.long(0), call.long(2));
    match (by, call.name) {
        (0, _) => unsafe { divided_by_zero(call) },
        (_, "_aulldiv") => from / by,
        _ => from % by,
    }
}

unsafe fn divided_by_zero(call: &Call) -> ! {
    let record = seh::Record {
        code: 0xC000_0094,
        ..seh::Record::default()
    };
    unsafe { seh::raise_here(record, call) }
}

unsafe fn multiply(call: &mut Call) -> u64 {
    call.long(0).wrapping_mul(call.long(2))
}
