//! Dónde guarda los datos un flujo de los de `SHCreateMemStream`.

use crate::stream;
use alloc::vec::Vec;
use core::slice;

pub struct Storage(Vec<u8>);

impl Storage {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }

    /// Lo que crece vale cero. `false` si no hay memoria.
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

unsafe extern "system" fn SHCreateMemStream(data: *const u8, size: u32) -> u64 {
    let data = match data.is_null() {
        true => Vec::new(),
        false => unsafe { slice::from_raw_parts(data, size as usize) }.to_vec(),
    };
    stream::create(Storage(data))
}
