//! `msi.dll`: the installer of Windows. The databases of the packages, what is installed, and
//! installing and removing it, which `msiexec.exe` does from here.
//!
//! What there is in a package, and what is decided with it, is in the crate `installer`, whose tests
//! run anywhere.

// What has to be valid is what Windows says of each one.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]
// Their names are those of Windows.
#![allow(non_snake_case)]

mod databases;
mod engine;
mod exports;
mod files;
mod handles;
mod patches;
mod preview;
mod products;
mod quiet;
mod record;
mod records;
mod run;
mod session;
mod sources;
mod summaries;
mod text;
mod ui;

/// The codes of Windows, besides those of `installer::error`.
mod error {
    pub use installer::error::*;
    pub const SUCCESS: u32 = 0;
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const ACCESS_DENIED: u32 = 5;
    pub const INVALID_HANDLE: u32 = 6;
    pub const DISK_FULL: u32 = 112;
    pub const CALL_NOT_IMPLEMENTED: u32 = 120;
    pub const DIRECTORY: u32 = 267;
    pub const BAD_PATHNAME: u32 = 161;
    pub const MORE_DATA: u32 = 234;
    pub const FILE_INVALID: u32 = 1006;
    pub const UNKNOWN_PRODUCT: u32 = 1605;
    pub const UNKNOWN_FEATURE: u32 = 1606;
    pub const UNKNOWN_COMPONENT: u32 = 1607;
    pub const UNKNOWN_PROPERTY: u32 = 1608;
    pub const INVALID_HANDLE_STATE: u32 = 1609;
    pub const BAD_CONFIGURATION: u32 = 1610;
    pub const INDEX_ABSENT: u32 = 1611;
    pub const SOURCE_ABSENT: u32 = 1612;
    pub const ALREADY_RUNNING: u32 = 1618;
    pub const FUNCTION_NOT_CALLED: u32 = 1626;
    pub const LOG_FAILURE: u32 = 1622;
    pub const PLATFORM_UNSUPPORTED: u32 = 1633;
    pub const INVALID_COMMAND_LINE: u32 = 1639;
    pub const REBOOT_REQUIRED: u32 = 3010;
    pub const PATCH_REMOVAL_UNSUPPORTED: u32 = 1646;
    pub const UNKNOWN_PATCH: u32 = 1647;
    pub const INVALID_PATCH_XML: u32 = 1650;
    pub const INVALID_DATATYPE: u32 = 1804;
}

/// `INSTALLSTATE`.
mod state {
    pub const MORE_DATA: i32 = -3;
    pub const INVALID_ARGUMENT: i32 = -2;
    pub const UNKNOWN: i32 = -1;
    pub const ADVERTISED: i32 = 1;
    pub const ABSENT: i32 = 2;
    pub const LOCAL: i32 = 3;
    pub const SOURCE: i32 = 4;
    pub const DEFAULT: i32 = 5;
}

/// The code that a function gives.
fn code(answer: installer::Answer) -> u32 {
    match answer {
        Ok(()) => error::SUCCESS,
        Err(code) => code,
    }
}
