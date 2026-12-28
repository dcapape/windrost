//! Where a stream from `SHCreateMemStream` keeps its data.

use crate::settings::{Key, create};
use crate::stream;
use alloc::vec::Vec;
use core::slice;

/// The second one, if it must be saved when the stream is released.
pub struct Storage(Vec<u8>, Option<Saved>);

/// A registry value that is written to through a stream.
pub struct Saved {
    key: Key,
    name: Vec<u16>,
}

impl Drop for Storage {
    fn drop(&mut self) {
        if let Some(saved) = &self.1 {
            saved.key.put(&saved.name, &self.0);
        }
    }
}

/// One with what that value holds, which is saved whole when it is released. If the key does not
/// exist, it is created.
///
/// # Safety
///
/// The path and the name must be null or end in a null.
pub unsafe fn registry_stream(key: u64, path: *const u16, name: *const u16) -> u64 {
    const READ_AND_WRITE: u32 = 0x2001F;
    // SAFETY: the caller guarantees it.
    unsafe {
        let Ok(key) = create(key, path, READ_AND_WRITE) else {
            return 0;
        };
        let data = crate::more_keys::value(key.0, name).unwrap_or_default();
        let name = crate::text::terminated(crate::text::units(name));
        stream::create(Storage(data, Some(Saved { key, name })))
    }
}

impl Storage {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }

    /// What grows is set to zero. `false` if there is no memory.
    pub fn resize(&mut self, size: usize) -> bool {
        let more = size.saturating_sub(self.0.len());
        if self.0.try_reserve(more).is_err() {
            return false;
        }
        self.0.resize(size, 0);
        true
    }
}

comun::numbered! {
    SHCreateMemStream: SHCreateMemStream = 12;
}

pub unsafe extern "system" fn SHCreateMemStream(data: *const u8, size: u32) -> u64 {
    let data = match data.is_null() {
        true => Vec::new(),
        false => unsafe { slice::from_raw_parts(data, size as usize) }.to_vec(),
    };
    stream::create(Storage(data, None))
}
