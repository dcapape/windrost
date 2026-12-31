//! The variables of the firmware, as `ntdll` asks the kernel for them.

pub mod operation {
    /// Where to write whether the firmware is UEFI.
    pub const IS_EFI: u32 = 0;
    /// The name, the owner, where the data goes, how much fits and will be written, and where the
    /// attributes go.
    pub const GET: u32 = 1;
    /// The name, the owner, the data and its size, and the attributes.
    pub const SET: u32 = 2;
    /// Where the `VARIABLE_NAME` go, and how much fits and will be written.
    pub const LIST: u32 = 3;
}
