//! Numbers and texts of the errors.

use crate::crt::FormatMessageA;
use core::ffi::CStr;

/// Windows errors that have an equivalent in the C library.
const FROM_WINDOWS: [(i32, i32); 84] = [
    (1, 40),      // function not supported
    (2, 2),       // no such file or directory
    (3, 2),       // no such file or directory
    (4, 24),      // too many files open
    (5, 13),      // permission denied
    (6, 22),      // invalid argument
    (8, 12),      // not enough memory
    (12, 13),     // permission denied
    (14, 12),     // not enough memory
    (15, 19),     // no such device
    (16, 13),     // permission denied
    (17, 18),     // cross device link
    (19, 13),     // permission denied
    (20, 19),     // no such device
    (21, 11),     // resource unavailable try again
    (25, 5),      // io error
    (29, 5),      // io error
    (30, 5),      // io error
    (32, 13),     // permission denied
    (33, 39),     // no lock available
    (39, 28),     // no space on device
    (50, 129),    // not supported
    (53, 2),      // no such file or directory
    (55, 19),     // no such device
    (67, 2),      // no such file or directory
    (80, 17),     // file exists
    (82, 13),     // permission denied
    (87, 22),     // invalid argument
    (109, 32),    // broken pipe
    (110, 5),     // io error
    (111, 38),    // filename too long
    (112, 28),    // no space on device
    (121, 138),   // timed out
    (123, 2),     // no such file or directory
    (131, 22),    // invalid argument
    (142, 16),    // device or resource busy
    (145, 41),    // directory not empty
    (170, 16),    // device or resource busy
    (183, 17),    // file exists
    (206, 38),    // filename too long
    (212, 39),    // no lock available
    (258, 138),   // timed out
    (267, 22),    // invalid argument
    (995, 105),   // operation canceled
    (998, 13),    // permission denied
    (1011, 5),    // io error
    (1012, 5),    // io error
    (1013, 5),    // io error
    (1237, 11),   // resource unavailable try again
    (1460, 138),  // timed out
    (2401, 16),   // device or resource busy
    (2404, 16),   // device or resource busy
    (4393, 22),   // invalid argument
    (10004, 4),   // interrupted
    (10009, 9),   // bad file descriptor
    (10013, 13),  // permission denied
    (10014, 14),  // bad address
    (10022, 22),  // invalid argument
    (10024, 24),  // too many files open
    (10035, 140), // operation would block
    (10036, 112), // operation in progress
    (10037, 103), // connection already in progress
    (10038, 128), // not a socket
    (10039, 109), // destination address required
    (10040, 115), // message size
    (10041, 136), // wrong protocol type
    (10042, 123), // no protocol option
    (10043, 135), // protocol not supported
    (10045, 130), // operation not supported
    (10047, 102), // address family not supported
    (10048, 100), // address in use
    (10049, 101), // address not available
    (10050, 116), // network down
    (10051, 118), // network unreachable
    (10052, 117), // network reset
    (10053, 106), // connection aborted
    (10054, 108), // connection reset
    (10055, 119), // no buffer space
    (10056, 113), // already connected
    (10057, 126), // not connected
    (10060, 138), // timed out
    (10061, 107), // connection refused
    (10063, 38),  // filename too long
    (10065, 110), // host unreachable
];

/// Texts of the errors of the C library.
const GENERIC: [(i32, &CStr); 79] = [
    (0, c"success"),
    (1, c"operation not permitted"),
    (2, c"no such file or directory"),
    (3, c"no such process"),
    (4, c"interrupted"),
    (5, c"io error"),
    (6, c"no such device or address"),
    (7, c"argument list too long"),
    (8, c"executable format error"),
    (9, c"bad file descriptor"),
    (10, c"no child process"),
    (11, c"resource unavailable try again"),
    (12, c"not enough memory"),
    (13, c"permission denied"),
    (14, c"bad address"),
    (16, c"device or resource busy"),
    (17, c"file exists"),
    (18, c"cross device link"),
    (19, c"no such device"),
    (20, c"not a directory"),
    (21, c"is a directory"),
    (22, c"invalid argument"),
    (23, c"too many files open in system"),
    (24, c"too many files open"),
    (25, c"inappropriate io control operation"),
    (27, c"file too large"),
    (28, c"no space on device"),
    (29, c"invalid seek"),
    (30, c"read only file system"),
    (31, c"too many links"),
    (32, c"broken pipe"),
    (33, c"argument out of domain"),
    (34, c"result out of range"),
    (36, c"resource deadlock would occur"),
    (38, c"filename too long"),
    (39, c"no lock available"),
    (40, c"function not supported"),
    (41, c"directory not empty"),
    (42, c"illegal byte sequence"),
    (100, c"address in use"),
    (101, c"address not available"),
    (102, c"address family not supported"),
    (103, c"connection already in progress"),
    (104, c"bad message"),
    (105, c"operation canceled"),
    (106, c"connection aborted"),
    (107, c"connection refused"),
    (108, c"connection reset"),
    (109, c"destination address required"),
    (110, c"host unreachable"),
    (111, c"identifier removed"),
    (112, c"operation in progress"),
    (113, c"already connected"),
    (114, c"too many symbolic link levels"),
    (115, c"message size"),
    (116, c"network down"),
    (117, c"network reset"),
    (118, c"network unreachable"),
    (119, c"no buffer space"),
    (120, c"no message available"),
    (121, c"no link"),
    (122, c"no message"),
    (123, c"no protocol option"),
    (124, c"no stream resources"),
    (125, c"not a stream"),
    (126, c"not connected"),
    (127, c"state not recoverable"),
    (128, c"not a socket"),
    (129, c"not supported"),
    (130, c"operation not supported"),
    (132, c"value too large"),
    (133, c"owner dead"),
    (134, c"protocol error"),
    (135, c"protocol not supported"),
    (136, c"wrong protocol type"),
    (137, c"stream timeout"),
    (138, c"timed out"),
    (139, c"text file busy"),
    (140, c"operation would block"),
];

/// Texts of `std::regex_error`.
const REGEX: [&CStr; 15] = [
    c"regex_error(error_collate): The expression contained an invalid collating element name.",
    c"regex_error(error_ctype): The expression contained an invalid character class name.",
    c"regex_error(error_escape): The expression contained an invalid escaped character, or a trailing escape.",
    c"regex_error(error_backref): The expression contained an invalid back reference.",
    c"regex_error(error_brack): The expression contained mismatched [ and ].",
    c"regex_error(error_paren): The expression contained mismatched ( and ).",
    c"regex_error(error_brace): The expression contained mismatched { and }.",
    c"regex_error(error_badbrace): The expression contained an invalid range in a {} expression.",
    c"regex_error(error_range): The expression contained an invalid character range, such as [b-a] in most encodings.",
    c"regex_error(error_space): There was insufficient memory to convert the expression into a finite state machine.",
    c"regex_error(error_badrepeat): One of *?+{ was not preceded by a valid regular expression.",
    c"regex_error(error_complexity): The complexity of an attempted match against a regular expression exceeded a pre-set level.",
    c"regex_error(error_stack): There was insufficient memory to determine whether the regular expression could match the specified character sequence.",
    c"regex_error(error_parse)",
    c"regex_error(error_syntax)",
];

pub fn regex_text(kind: i32) -> &'static CStr {
    REGEX.get(kind as usize).copied().unwrap_or(c"regex_error")
}

pub fn generic_text(error: i32) -> &'static CStr {
    let found = GENERIC.iter().find(|(value, _)| *value == error);
    found.map_or(c"unknown error", |(_, text)| text)
}

pub fn future_name(error: i32) -> Option<&'static CStr> {
    Some(match error {
        1 => c"broken promise",
        2 => c"future already retrieved",
        3 => c"promise already satisfied",
        4 => c"no state",
        _ => return None,
    })
}

//= const char* _Syserror_map(int)
pub extern "C" fn _Syserror_map(error: i32) -> *const u8 {
    generic_text(error).as_ptr().cast()
}

//= int _Winerror_map(int)
pub extern "C" fn _Winerror_map(error: i32) -> i32 {
    let found = FROM_WINDOWS.iter().find(|(value, _)| *value == error);
    found.map_or(0, |&(_, own)| own)
}

//= ulong _Winerror_message(ulong,char*,ulong)
pub extern "C" fn _Winerror_message(error: u32, to: *mut u8, size: u32) -> u32 {
    const FROM_SYSTEM: u32 = 0x1000;
    const IGNORE_INSERTS: u32 = 0x200;
    let flags = FROM_SYSTEM | IGNORE_INSERTS;
    // SAFETY: the caller gives a buffer of that size.
    unsafe {
        let mut length = FormatMessageA(flags, 0, error, 0, to, size, 0) as usize;
        while length > 0 && matches!(*to.add(length - 1), b' ' | b'\n' | b'\r' | b'\t' | 0) {
            length -= 1;
        }
        length as u32
    }
}
