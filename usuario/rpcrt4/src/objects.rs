//! COM objects among the arguments of a call: `combase.dll` is who knows how to take them to another
//! program.

use crate::error;
use crate::system::Result;
use alloc::vec::Vec;

pub fn write(_object: u64, _id: &[u8; 16], _destination: u32) -> Result<Vec<u8>> {
    Err(error::CANNOT_SUPPORT)
}

pub fn read(_data: &[u8], _id: &[u8; 16]) -> Result<u64> {
    Err(error::CANNOT_SUPPORT)
}

pub fn release(_object: u64) {}
