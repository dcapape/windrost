use crate::{heap, path, peb, teb};
use comun::nt::{Peb, Status, Teb, UnicodeString};

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetCurrentPeb() -> *mut Peb {
    peb()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitUnicodeString(target: *mut UnicodeString, text: *const u16) {
    let bytes = (unsafe { path::from_pointer(text) }.len() * 2).min(0xFFFC) as u16;
    let null = text.is_null();
    let string = UnicodeString {
        length: bytes,
        maximum_length: if null { 0 } else { bytes + 2 },
        buffer: text.cast_mut(),
    };
    unsafe { *target = string };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeUnicodeString(string: *mut UnicodeString) {
    unsafe {
        heap::RtlFreeHeap(0, 0, (*string).buffer.cast());
        *string = UnicodeString {
            length: 0,
            maximum_length: 0,
            buffer: core::ptr::null_mut(),
        };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetLastWin32Error() -> u32 {
    // SAFETY: the environment block is always valid.
    unsafe { (*teb()).last_error }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetLastWin32Error(error: u32) {
    // SAFETY: the environment block is always valid.
    unsafe { (*teb()).last_error = error };
}

fn last_status() -> *mut Status {
    teb().wrapping_byte_add(Teb::LAST_STATUS).cast()
}

/// The last `NTSTATUS` that was converted to a Win32 error.
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetLastNtStatus() -> Status {
    // SAFETY: the environment block is always valid.
    unsafe { *last_status() }
}

/// Win32 error equivalent to an `NTSTATUS`, which is recorded.
#[unsafe(no_mangle)]
pub extern "system" fn RtlNtStatusToDosError(status: Status) -> u32 {
    // SAFETY: the environment block is always valid.
    unsafe { *last_status() = status };
    RtlNtStatusToDosErrorNoTeb(status)
}

/// The same, without recording it.
#[unsafe(no_mangle)]
pub extern "system" fn RtlNtStatusToDosErrorNoTeb(status: Status) -> u32 {
    if let Some(error) = comun::transaction::error_of(status) {
        return error;
    }
    match status {
        Status::SUCCESS => 0,
        Status::NOT_IMPLEMENTED => 1,
        Status::INSUFFICIENT_RESOURCES => 1450,
        Status::DEVICE_NOT_READY => 21,
        Status::NO_MORE_ENTRIES => 259,
        Status::IMAGE_ALREADY_LOADED => 1056,
        Status::DRIVER_UNABLE_TO_LOAD => 2001,
        Status::DRIVER_FAILED_PRIOR_UNLOAD => 654,
        Status::UNSUCCESSFUL => 31,
        Status::MUTANT_NOT_OWNED => 288,
        Status::INVALID_VOLUME_LABEL => 154,
        Status::EXTENDED_NOT_SUPPORTED => 282,
        Status::NONEXISTENT_EXTENDED | Status::NO_EXTENDED_ON_FILE => 1392,
        Status::INVALID_EXTENDED_NAME => 254,
        Status::EXTENDED_LIST_INCONSISTENT | Status::EXTENDED_TOO_LARGE => 255,
        Status::NO_MORE_EXTENDED => 259,
        Status::SECTION_NOT_IMAGE => 87,
        Status::SEMAPHORE_LIMIT_EXCEEDED => 298,
        Status::PENDING => 997,
        Status::TIMEOUT => 1460,
        Status::INVALID_SYSTEM_SERVICE | Status::INVALID_DEVICE_REQUEST => 1,
        Status::ILLEGAL_FUNCTION => 1,
        Status::OBJECT_NAME_NOT_FOUND | Status::NO_SUCH_FILE => 2,
        Status::OBJECT_PATH_NOT_FOUND => 3,
        Status::THREAD_IS_TERMINATING => 5,
        Status::SUSPEND_COUNT_EXCEEDED => 156,
        Status::ACCESS_DENIED | Status::FILE_IS_A_DIRECTORY | Status::CANNOT_DELETE => 5,
        Status::DELETE_PENDING => 5,
        Status::BUFFER_TOO_SMALL => 122,
        Status::INVALID_OWNER => 1307,
        Status::INVALID_ACL => 1336,
        Status::INVALID_SID => 1337,
        Status::INVALID_SECURITY_DESCRIPTOR => 1338,
        Status::NO_TOKEN => 1008,
        Status::VARIABLE_NOT_FOUND => 203,
        Status::PRIVILEGE_NOT_HELD => 1314,
        Status::INVALID_HANDLE | Status::OBJECT_TYPE_MISMATCH => 6,
        Status::NO_MEMORY => 8,
        Status::COMMITMENT_LIMIT => 1455,
        Status::QUOTA_EXCEEDED => 1816,
        Status::NO_MORE_FILES => 18,
        Status::INFO_LENGTH_MISMATCH => 24,
        Status::SHARING_VIOLATION => 32,
        Status::NOT_SAME_DEVICE => 17,
        Status::TOO_MANY_LINKS => 1142,
        Status::MEDIA_WRITE_PROTECTED => 19,
        Status::NO_SUCH_DEVICE => 433,
        Status::DEVICE_BUSY => 170,
        Status::UNRECOGNIZED_VOLUME => 1005,
        Status::FILE_LOCK_CONFLICT | Status::LOCK_NOT_GRANTED => 33,
        Status::RANGE_NOT_LOCKED | Status::NOT_LOCKED => 158,
        Status::NAME_TOO_LONG => 206,
        Status::END_OF_FILE => 38,
        Status::PIPE_BROKEN => 109,
        Status::IO_TIMEOUT => 121,
        Status::DEVICE_NOT_CONNECTED => 1167,
        Status::INVALID_BUFFER_SIZE => 1784,
        Status::INVALID_PIPE_STATE | Status::INVALID_READ_MODE => 230,
        Status::INSTANCE_NOT_AVAILABLE | Status::PIPE_NOT_AVAILABLE | Status::PIPE_BUSY => 231,
        Status::PIPE_CLOSING | Status::PIPE_EMPTY => 232,
        Status::PIPE_DISCONNECTED => 233,
        Status::BUFFER_OVERFLOW => 234,
        Status::PIPE_CONNECTED => 535,
        Status::PIPE_LISTENING => 536,
        Status::CANCELLED => 995,
        Status::NOT_FOUND => 1168,
        Status::NOT_SUPPORTED => 50,
        Status::CONNECTION_RESET | Status::CONNECTION_DISCONNECTED => 64,
        Status::CONNECTION_REFUSED => 1225,
        Status::CONNECTION_INVALID => 1229,
        Status::CONNECTION_ACTIVE => 1230,
        Status::BAD_NETWORK_PATH => 53,
        Status::NETWORK_ACCESS_DENIED => 65,
        Status::BAD_NETWORK_NAME => 67,
        Status::LOGON_FAILURE => 1326,
        Status::ACCOUNT_RESTRICTION => 1327,
        Status::NETWORK_UNREACHABLE => 1231,
        Status::CONNECTION_ABORTED => 1236,
        Status::INVALID_PARAMETER | Status::INVALID_INFO_CLASS | Status::INVALID_CID => 87,
        Status::PARTIAL_COPY => 299,
        Status::INVALID_PAGE_PROTECTION | Status::SECTION_PROTECTION => 87,
        Status::DISK_FULL => 112,
        Status::OBJECT_NAME_INVALID => 123,
        Status::DLL_NOT_FOUND => 126,
        Status::ENTRYPOINT_NOT_FOUND
        | Status::DRIVER_ENTRYPOINT_NOT_FOUND
        | Status::DRIVER_ORDINAL_NOT_FOUND => 127,
        Status::DIRECTORY_NOT_EMPTY => 145,
        Status::OBJECT_NAME_COLLISION => 183,
        Status::WMI_GUID_NOT_FOUND => 4200,
        Status::WMI_INSTANCE_NOT_FOUND => 4201,
        Status::INVALID_IMAGE_FORMAT => 193,
        Status::NOT_A_DIRECTORY => 267,
        Status::CONFLICTING_ADDRESSES | Status::NOT_COMMITTED | Status::NOT_MAPPED_VIEW => 487,
        Status::SECTION_TOO_BIG => 8,
        Status::MAPPED_FILE_SIZE_ZERO => 1006,
        Status::MAPPED_ALIGNMENT => 1132,
        Status::USER_MAPPED_FILE => 1224,
        Status::INVALID_VIEW_SIZE => 5,
        Status::ACCESS_VIOLATION => 998,
        Status::DLL_INIT_FAILED => 1114,
        Status::IO_DEVICE_ERROR => 1117,
        Status::NOT_SAME_OBJECT => 1656,
        Status::FILE_CORRUPT => 1392,
        Status::REPARSE_POINT_NOT_RESOLVED => 1921,
        Status::NOT_A_REPARSE_POINT => 4390,
        Status::REPARSE_DATA_INVALID => 4392,
        _ => 317, // ERROR_MR_MID_NOT_FOUND, the Windows one for the unknown
    }
}

/// `RTL_OSVERSIONINFOW`: the same version `kernel32` declares. The size only says whether it is the long one:
/// some, such as Process Explorer, leave there whatever there was.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetVersion(target: *mut u32) -> Status {
    const LONG: u32 = 284;
    const LONG_PART: usize = 276;
    /// A single session, and it is not a server.
    const ABOUT: [u8; 8] = [0, 0, 0, 0, 0, 1, 1, 0];
    unsafe {
        // There is no service pack to name.
        target.add(5).cast::<u16>().write(0);
        if *target == LONG {
            let about = target.cast::<u8>().add(LONG_PART);
            about.copy_from_nonoverlapping(ABOUT.as_ptr(), ABOUT.len());
        }
        let [major, minor, build] = comun::nt::WINDOWS_VERSION;
        target
            .add(1)
            .copy_from_nonoverlapping([major, minor, build, 2].as_ptr(), 4);
    }
    Status::SUCCESS
}
