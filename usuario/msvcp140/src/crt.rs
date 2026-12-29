//! What is used of the C library and of the system.

#![allow(clippy::upper_case_acronyms)]

/// `mbstate_t`: what is left of a character cut in two.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct State {
    pub wide: u32,
    pub byte: u16,
    pub state: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Tm {
    pub sec: i32,
    pub min: i32,
    pub hour: i32,
    pub mday: i32,
    pub mon: i32,
    pub year: i32,
    pub wday: i32,
    pub yday: i32,
    pub isdst: i32,
}

/// `struct lconv`.
#[repr(C)]
pub struct Conventions {
    pub decimal_point: *const u8,
    pub thousands_sep: *const u8,
    pub grouping: *const u8,
    pub int_curr_symbol: *const u8,
    pub currency_symbol: *const u8,
    pub mon_decimal_point: *const u8,
    pub mon_thousands_sep: *const u8,
    pub mon_grouping: *const u8,
    pub positive_sign: *const u8,
    pub negative_sign: *const u8,
    pub int_frac_digits: i8,
    pub frac_digits: i8,
    pub p_cs_precedes: i8,
    pub p_sep_by_space: i8,
    pub n_cs_precedes: i8,
    pub n_sep_by_space: i8,
    pub p_sign_posn: i8,
    pub n_sign_posn: i8,
}

/// A `FILE`, which only the C library looks into.
#[repr(C)]
pub struct File {
    _private: u64,
}

pub const LC_ALL: i32 = 0;
pub const LC_COLLATE: usize = 1;
pub const LC_CTYPE: usize = 2;

pub const ERANGE: i32 = 34;

#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    pub fn malloc(size: usize) -> *mut u8;
    pub fn calloc(count: usize, size: usize) -> *mut u8;
    pub fn realloc(block: *mut u8, size: usize) -> *mut u8;
    pub fn free(block: *mut u8);
    pub fn _aligned_malloc(size: usize, alignment: usize) -> *mut u8;
    pub fn _aligned_free(block: *mut u8);
    pub fn _callnewh(size: usize) -> i32;
    pub fn _set_new_handler(handler: usize) -> usize;
    pub fn abort() -> !;
    pub fn _CxxThrowException(object: *mut u8, info: *const u8) -> !;
    pub fn __std_exception_copy(from: *const u8, to: *mut u8);
    pub fn __std_exception_destroy(text: *mut u8);
    pub fn __uncaught_exception() -> bool;
    pub fn __uncaught_exceptions() -> i32;
    pub fn __current_exception() -> *mut *mut crate::exception_ptr::Record;
    pub fn __AdjustPointer(object: *const u8, place: *const [i32; 3]) -> *mut u8;
    pub fn _errno() -> *mut i32;
    pub fn _beginthreadex(
        security: u64,
        stack: u32,
        start: u64,
        data: *mut u8,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    pub fn _endthreadex(code: u32) -> !;
    pub fn rand_s(value: *mut u32) -> i32;

    pub fn setlocale(category: i32, name: *const u8) -> *const u8;
    pub fn _wsetlocale(category: i32, name: *const u16) -> *const u16;
    pub fn localeconv() -> *const Conventions;
    pub fn _Getdays() -> *mut u8;
    pub fn _Getmonths() -> *mut u8;
    pub fn _W_Getdays() -> *mut u16;
    pub fn _W_Getmonths() -> *mut u16;
    pub fn _Gettnames() -> *mut u8;
    pub fn _W_Gettnames() -> *mut u8;
    pub fn _Strftime(
        to: *mut u8,
        size: usize,
        format: *const u8,
        time: *const Tm,
        names: *mut u8,
    ) -> usize;
    pub fn _Wcsftime(
        to: *mut u16,
        size: usize,
        format: *const u16,
        time: *const Tm,
        names: *mut u8,
    ) -> usize;
    pub fn ___lc_codepage_func() -> u32;
    pub fn ___lc_collate_cp_func() -> u32;
    pub fn ___lc_locale_name_func() -> *const *const u16;
    pub fn ___mb_cur_max_func() -> i32;
    pub fn __pctype_func() -> *const u16;

    pub fn strtod(text: *const u8, end: *mut *const u8) -> f64;
    pub fn strtof(text: *const u8, end: *mut *const u8) -> f32;
    pub fn wcstod(text: *const u16, end: *mut *const u16) -> f64;
    pub fn wcstof(text: *const u16, end: *mut *const u16) -> f32;
    pub fn frexp(x: f64, exponent: *mut i32) -> f64;
    pub fn pow(x: f64, y: f64) -> f64;
    pub fn powf(x: f32, y: f32) -> f32;
    pub fn __stdio_common_vsprintf(
        options: u64,
        to: *mut u8,
        size: usize,
        format: *const u8,
        locale: u64,
        arguments: *const u64,
    ) -> i32;

    pub fn __acrt_iob_func(index: u32) -> *mut File;
    pub fn _get_stream_buffer_pointers(
        file: *mut File,
        base: *mut *mut *mut u8,
        next: *mut *mut *mut u8,
        count: *mut *mut i32,
    ) -> i32;
    pub fn _lock_file(file: *mut File);
    pub fn _unlock_file(file: *mut File);
    pub fn fgetc(file: *mut File) -> i32;
    pub fn fgetwc(file: *mut File) -> u16;
    pub fn fputc(byte: i32, file: *mut File) -> i32;
    pub fn fputwc(elem: u16, file: *mut File) -> u16;
    pub fn ungetc(byte: i32, file: *mut File) -> i32;
    pub fn ungetwc(elem: u16, file: *mut File) -> u16;
    pub fn fputs(text: *const u8, file: *mut File) -> i32;
    pub fn fread(to: *mut u8, size: usize, count: usize, file: *mut File) -> usize;
    pub fn fwrite(from: *const u8, size: usize, count: usize, file: *mut File) -> usize;
    pub fn fflush(file: *mut File) -> i32;
    pub fn fclose(file: *mut File) -> i32;
    pub fn setvbuf(file: *mut File, buffer: *mut u8, mode: i32, size: usize) -> i32;
    pub fn fgetpos(file: *mut File, position: *mut i64) -> i32;
    pub fn fsetpos(file: *mut File, position: *const i64) -> i32;
    pub fn _fseeki64(file: *mut File, offset: i64, origin: i32) -> i32;
    pub fn fseek(file: *mut File, offset: i32, origin: i32) -> i32;
    pub fn _fsopen(name: *const u8, mode: *const u8, share: i32) -> *mut File;
    pub fn _wfsopen(name: *const u16, mode: *const u16, share: i32) -> *mut File;
    pub fn _wgetcwd(to: *mut u16, size: i32) -> *mut u16;
    pub fn _wchdir(folder: *const u16) -> i32;
    pub fn _wrmdir(folder: *const u16) -> i32;
    pub fn _wrename(from: *const u16, to: *const u16) -> i32;
    pub fn _wremove(name: *const u16) -> i32;
}

pub type Handle = u64;
pub const INVALID_HANDLE: Handle = u64::MAX;
pub const INFINITE: u32 = u32::MAX;

// Windows does not have them in `kernel32.dll`.
#[link(name = "api-ms-win-core-synch-l1-2-0", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn WaitOnAddress(place: *const u8, undesired: *const u8, size: usize, time: u32) -> i32;
    pub fn WakeByAddressSingle(place: *const u8);
    pub fn WakeByAddressAll(place: *const u8);
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn AcquireSRWLockExclusive(lock: *mut u64);
    pub fn TryAcquireSRWLockExclusive(lock: *mut u64) -> u8;
    pub fn ReleaseSRWLockExclusive(lock: *mut u64);
    pub fn SleepConditionVariableSRW(
        variable: *mut u64,
        lock: *mut u64,
        milliseconds: u32,
        flags: u32,
    ) -> i32;
    pub fn WakeConditionVariable(variable: *mut u64);
    pub fn WakeAllConditionVariable(variable: *mut u64);
    pub fn InitializeCriticalSectionEx(section: *mut u8, spins: u32, flags: u32) -> i32;
    pub fn DeleteCriticalSection(section: *mut u8);
    pub fn EnterCriticalSection(section: *mut u8);
    pub fn LeaveCriticalSection(section: *mut u8);
    pub fn InitOnceExecuteOnce(once: *mut u64, start: u64, data: u64, context: u64) -> i32;
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetLastError() -> u32;
    pub fn CloseHandle(handle: Handle) -> i32;
    pub fn WaitForSingleObjectEx(handle: Handle, milliseconds: u32, alertable: i32) -> u32;
    pub fn GetExitCodeThread(thread: Handle, code: *mut u32) -> i32;
    pub fn Sleep(milliseconds: u32);
    pub fn SwitchToThread() -> i32;
    pub fn GetLogicalProcessorInformationEx(kind: u32, to: *mut u8, size: *mut u32) -> i32;
    pub fn GetSystemTimePreciseAsFileTime(time: *mut u64);
    pub fn QueryPerformanceCounter(value: *mut i64) -> i32;
    pub fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    pub fn RaiseException(code: u32, flags: u32, count: u32, parameters: *const u64);
    pub fn RtlPcToFileHeader(address: *const u8, base: *mut u64) -> u64;
    pub fn EncodePointer(address: u64) -> u64;
    pub fn DecodePointer(address: u64) -> u64;

    pub fn FormatMessageA(
        flags: u32,
        source: u64,
        id: u32,
        language: u32,
        to: *mut u8,
        size: u32,
        arguments: u64,
    ) -> u32;
    pub fn GetLocaleInfoEx(name: *const u16, kind: u32, to: *mut u16, size: i32) -> i32;
    pub fn GetStringTypeW(kind: u32, text: *const u16, count: i32, to: *mut i16) -> i32;
    pub fn CompareStringEx(
        locale: *const u16,
        flags: u32,
        first: *const u16,
        first_count: i32,
        second: *const u16,
        second_count: i32,
        version: u64,
        reserved: u64,
        data: i64,
    ) -> i32;
    pub fn LCMapStringEx(
        locale: *const u16,
        flags: u32,
        from: *const u16,
        from_count: i32,
        to: *mut u16,
        to_count: i32,
        version: u64,
        reserved: u64,
        data: i64,
    ) -> i32;
    pub fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        from: *const u8,
        from_count: i32,
        to: *mut u16,
        to_count: i32,
    ) -> i32;
    pub fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        from: *const u16,
        from_count: i32,
        to: *mut u8,
        to_count: i32,
        default: *const u8,
        used: *mut i32,
    ) -> i32;

    pub fn CreateFile2(
        name: *const u16,
        access: u32,
        share: u32,
        disposition: u32,
        parameters: *const u8,
    ) -> Handle;
    pub fn FindFirstFileExW(
        name: *const u16,
        level: u32,
        data: *mut u8,
        search: u32,
        filter: u64,
        flags: u32,
    ) -> Handle;
    pub fn FindNextFileW(handle: Handle, data: *mut u8) -> i32;
    pub fn FindClose(handle: Handle) -> i32;
    pub fn AreFileApisANSI() -> i32;
    pub fn GetTempPath2W(size: u32, to: *mut u16) -> u32;
    pub fn CreateDirectoryW(name: *const u16, security: u64) -> i32;
    pub fn GetFileAttributesExW(name: *const u16, level: u32, data: *mut u8) -> i32;
    pub fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32;
    pub fn GetFileInformationByHandle(handle: Handle, data: *mut u8) -> i32;
    pub fn GetFileInformationByHandleEx(handle: Handle, class: u32, to: *mut u8, size: u32) -> i32;
    pub fn SetFileInformationByHandle(
        handle: Handle,
        class: u32,
        from: *const u8,
        size: u32,
    ) -> i32;
    pub fn SetFileTime(handle: Handle, created: u64, accessed: u64, written: *const u64) -> i32;
    pub fn GetDiskFreeSpaceExW(
        name: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    pub fn CreateHardLinkW(name: *const u16, existing: *const u16, security: u64) -> i32;
    pub fn CreateSymbolicLinkW(name: *const u16, target: *const u16, flags: u32) -> u8;
    pub fn CopyFile2(from: *const u16, to: *const u16, parameters: *const u8) -> i32;

    pub fn GetModuleHandleExW(flags: u32, name: u64, module: *mut u64) -> i32;
    pub fn CreateThreadpoolWork(callback: u64, data: *mut u8, environment: u64) -> u64;
    pub fn SubmitThreadpoolWork(work: u64);
    pub fn WaitForThreadpoolWorkCallbacks(work: u64, cancel: i32);
    pub fn GetTickCount64() -> u64;
    pub fn CloseThreadpoolWork(work: u64);
    pub fn RtlCaptureStackBackTrace(skip: u32, count: u32, to: *mut u64, hash: u64) -> u16;

    // They are exported as they are, with another name.
    pub fn CloseThreadpoolTimer();
    pub fn CloseThreadpoolWait();
    pub fn CreateEventExW();
    pub fn CreateSemaphoreExW();
    pub fn CreateThreadpoolTimer();
    pub fn CreateThreadpoolWait();
    pub fn FlushProcessWriteBuffers();
    pub fn FreeLibraryWhenCallbackReturns(instance: u64, module: u64);
    pub fn GetCurrentProcessorNumber();
    pub fn SetThreadpoolTimer();
    pub fn SetThreadpoolWait();
    pub fn WaitForThreadpoolTimerCallbacks();
}

/// Characters before the zero.
pub unsafe fn length<E: crate::kind::Elem>(text: *const E) -> usize {
    let mut count = 0;
    // SAFETY: the caller guarantees the final zero.
    while unsafe { *text.add(count) } != E::default() {
        count += 1;
    }
    count
}

/// A text without its final zero.
pub unsafe fn text<'a, E: crate::kind::Elem>(text: *const E) -> &'a [E] {
    // SAFETY: the caller guarantees the final zero.
    unsafe { core::slice::from_raw_parts(text, length(text)) }
}

/// What there is between two addresses, as the standard library passes it.
pub unsafe fn between<'a, T>(first: *const T, last: *const T) -> &'a [T] {
    if first == last {
        return &[];
    }
    // SAFETY: the caller guarantees that they are from the same array.
    unsafe { core::slice::from_raw_parts(first, last.offset_from(first) as usize) }
}
