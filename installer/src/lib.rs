//! What `msiexec.exe` and `msi.dll` share: the `.msi` packages, which are databases, and what is
//! decided with them. It does not touch the registry nor ask Windows for anything, and that is why
//! its tests run anywhere: `cargo test -p installer`.

pub mod archive;
pub mod database;
pub mod encoding;
pub mod expression;
pub mod package;
pub mod query;
pub mod state;
pub mod summary;
pub mod transform;
pub mod validate;
pub mod view;

#[cfg(test)]
mod tests;

/// The codes of Windows with which something can fail.
pub mod error {
    pub const INVALID_DATA: u32 = 13;
    pub const OPEN_FAILED: u32 = 110;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const NO_DATA: u32 = 232;
    pub const NO_MORE_ITEMS: u32 = 259;
    pub const DATATYPE_MISMATCH: u32 = 1629;
    pub const BAD_QUERY_SYNTAX: u32 = 1615;
    pub const INSTALL_FAILURE: u32 = 1603;
    pub const INVALID_TABLE: u32 = 1628;
    pub const FUNCTION_FAILED: u32 = 1627;
    pub const CREATE_FAILED: u32 = 1631;
    pub const PACKAGE_OPEN_FAILED: u32 = 1619;
    pub const PACKAGE_INVALID: u32 = 1620;
    pub const USER_EXIT: u32 = 1602;
    pub const INVALID_FIELD: u32 = 1616;
    pub const INSTALL_TRANSFORM: u32 = 1624;
    pub const PATCH_OPEN_FAILED: u32 = 1635;
    pub const PATCH_INVALID: u32 = 1636;
    pub const PATCH_UNSUPPORTED: u32 = 1637;
    pub const PATCH_TARGET: u32 = 1642;
}

/// With a code of Windows.
pub type Answer<T = ()> = std::result::Result<T, u32>;

/// Why an installation does not go on.
#[derive(Debug)]
pub struct Stop {
    pub code: u32,
    pub text: String,
}

pub type Result<T = ()> = std::result::Result<T, Stop>;

impl Stop {
    pub fn damaged(table: &str) -> Self {
        Self {
            code: error::PACKAGE_INVALID,
            text: format!("La tabla {table} del paquete está dañada."),
        }
    }

    pub fn cancelled() -> Self {
        Self {
            code: error::USER_EXIT,
            text: "Se ha cancelado la instalación.".into(),
        }
    }
}
