//! Who can call: what a server says with a security descriptor is looked at with the token of the
//! program that calls. Whoever comes through the network has none, and does not go through.

use crate::transport::Stream;
use alloc::vec::Vec;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetSecurityDescriptorLength(descriptor: *const u8) -> u32;
    fn MakeSelfRelativeSD(descriptor: *const u8, target: *mut u8, size: *mut u32) -> i32;
    fn OpenProcessToken(process: u64, access: u32, token: *mut u64) -> i32;
    fn DuplicateToken(token: u64, level: u32, copy: *mut u64) -> i32;
    fn AccessCheck(
        descriptor: *const u8,
        token: u64,
        wanted: u32,
        mapping: *const [u32; 4],
        privileges: *mut u8,
        privileges_size: *mut u32,
        granted: *mut u32,
        is_allowed: *mut i32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn OpenProcess(access: u32, inherits: i32, id: u32) -> u64;
}

/// A copy, in a single block, of the one of the program.
pub struct Descriptor(Vec<u8>);

impl Descriptor {
    /// Without one, everybody can. `None` is one that cannot be read, which is not the same.
    pub unsafe fn read(descriptor: *const u8) -> Option<Option<Self>> {
        const SELF_RELATIVE: u16 = 0x8000;
        if descriptor.is_null() {
            return Some(None);
        }
        // SAFETY: the caller guarantees it, and that is the size of the block.
        unsafe {
            let mut size = GetSecurityDescriptorLength(descriptor);
            if descriptor.add(2).cast::<u16>().read_unaligned() & SELF_RELATIVE != 0 {
                let bytes = core::slice::from_raw_parts(descriptor, size as usize);
                return Some(Some(Self(bytes.to_vec())));
            }
            size = 0;
            MakeSelfRelativeSD(descriptor, core::ptr::null_mut(), &mut size);
            let mut copy = alloc::vec![0; size as usize];
            let is_good = MakeSelfRelativeSD(descriptor, copy.as_mut_ptr(), &mut size) != 0;
            is_good.then_some(Some(Self(copy)))
        }
    }

    pub fn allows(&self, client: &Stream) -> bool {
        const QUERY_LIMITED: u32 = 0x1000;
        const QUERY_AND_DUPLICATE: u32 = 0xA;
        const IMPERSONATION: u32 = 2;
        /// `RPC_IF_EXECUTE` is the only thing that is asked for.
        const EXECUTE: u32 = 1;
        const MAPPING: [u32; 4] = [0x8000_0000, 0x4000_0000, EXECUTE, 0x1F_0001];
        let Some(process) = client.client_process() else {
            return false;
        };
        let (mut token, mut copy) = (0, 0);
        let (mut granted, mut is_allowed) = (0, 0);
        // SAFETY: the sizes are those of each thing, and the handles are closed.
        unsafe {
            let process = OpenProcess(QUERY_LIMITED, 0, process);
            if process == 0 {
                return false;
            }
            let mut is_good = OpenProcessToken(process, QUERY_AND_DUPLICATE, &mut token) != 0;
            CloseHandle(process);
            if is_good {
                is_good = DuplicateToken(token, IMPERSONATION, &mut copy) != 0;
                CloseHandle(token);
            }
            if is_good {
                let mut privileges = [0u8; 256];
                let mut size = privileges.len() as u32;
                is_good = AccessCheck(
                    self.0.as_ptr(),
                    copy,
                    EXECUTE,
                    &MAPPING,
                    privileges.as_mut_ptr(),
                    &mut size,
                    &mut granted,
                    &mut is_allowed,
                ) != 0;
                CloseHandle(copy);
            }
            is_good && is_allowed != 0
        }
    }
}
