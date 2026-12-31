//! Measuring where a program spends its time, as `ntdll` asks the kernel for it.

pub mod operation {
    /// (*`Wanted`, *handle)
    pub const CREATE: u32 = 0;
    /// (profile)
    pub const START: u32 = 1;
    /// (profile). What was counted is added to the memory of the program.
    pub const STOP: u32 = 2;
    /// (every how long, in units of 100 ns)
    pub const SET_INTERVAL: u32 = 3;
    /// (*every how long)
    pub const INTERVAL: u32 = 4;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Wanted {
    /// Zero for all of them.
    pub process: u64,
    pub base: u64,
    pub size: u64,
    /// The 32-bit counters.
    pub counts: u64,
    pub counts_size: u32,
    /// Each counter is for as many bytes as two to the power of this.
    pub shift: u32,
    pub processors: u64,
}
