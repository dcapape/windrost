//! The buffers in which programs give and receive the messages.

use crate::{allocate, error};
use sspi::{
    BufferType, ErrorKind, Result, SecurityBuffer, SecurityBufferFlags, SecurityBufferRef,
    SecurityBufferType,
};
use std::{ptr, slice};

/// `SecBuffer`.
#[repr(C)]
pub struct Buffer {
    size: u32,
    kind: u32,
    data: *mut u8,
}

/// `SecBufferDesc`.
#[repr(C)]
pub struct Buffers {
    version: u32,
    count: u32,
    list: *mut Buffer,
}

unsafe fn list<'a>(buffers: *mut Buffers) -> &'a mut [Buffer] {
    // SAFETY: the caller guarantees it.
    unsafe {
        match buffers.as_ref() {
            Some(all) if all.count > 0 && !all.list.is_null() => {
                slice::from_raw_parts_mut(all.list, all.count as usize)
            }
            _ => &mut [],
        }
    }
}

impl Buffer {
    unsafe fn bytes<'a>(&self) -> &'a mut [u8] {
        if self.data.is_null() || self.size == 0 {
            return &mut [];
        }
        // SAFETY: the caller guarantees it.
        unsafe { slice::from_raw_parts_mut(self.data, self.size as usize) }
    }
}

/// A copy of what comes from the other side.
pub unsafe fn received(buffers: *mut Buffers) -> Result<Vec<SecurityBuffer>> {
    // SAFETY: the caller guarantees it.
    let list = unsafe { list(buffers) };
    let copy = |buffer: &Buffer| {
        Ok(SecurityBuffer {
            // SAFETY: the caller guarantees it.
            buffer: unsafe { buffer.bytes() }.to_vec(),
            buffer_type: SecurityBufferType::try_from(buffer.kind)?,
        })
    };
    list.iter().map(copy).collect()
}

/// Gives the program what has to be sent.
pub unsafe fn send(buffers: *mut Buffers, answer: &[u8], allocates: bool) -> Result<()> {
    const TOKEN: u32 = BufferType::Token as u32;
    const EMPTY: u32 = BufferType::Empty as u32;
    const MASK: u32 = SecurityBufferType::SECBUFFER_ATTRMASK;
    // SAFETY: the caller guarantees it.
    let list = unsafe { list(buffers) };
    let at = |wanted| list.iter().position(|buffer| buffer.kind & !MASK == wanted);
    let Some(place) = at(TOKEN).or_else(|| at(EMPTY)) else {
        return match answer.is_empty() {
            true => Ok(()),
            false => Err(error(ErrorKind::InvalidToken, "no room for the answer")),
        };
    };
    let place = &mut list[place];
    let room = place.size as usize;
    place.kind = TOKEN;
    place.size = answer.len() as u32;
    if allocates {
        place.data = match answer.is_empty() {
            true => ptr::null_mut(),
            false => allocate(answer)?,
        };
    } else if !answer.is_empty() {
        if place.data.is_null() || room < answer.len() {
            return Err(error(ErrorKind::BufferTooSmall, "the answer does not fit"));
        }
        // SAFETY: it has just been checked that it fits.
        unsafe { place.data.copy_from(answer.as_ptr(), answer.len()) };
    }
    Ok(())
}

/// Works on a message where the program has it. With `is_untouched`, its data are only read.
pub unsafe fn in_place<T>(
    buffers: *mut Buffers,
    is_untouched: bool,
    work: impl FnOnce(&mut [SecurityBufferRef<'_>]) -> Result<T>,
) -> Result<T> {
    // SAFETY: the caller guarantees it.
    let list = unsafe { list(buffers) };
    let mut parts = Vec::with_capacity(list.len());
    for buffer in list.iter() {
        let mut kind = SecurityBufferType::try_from(buffer.kind)?;
        if is_untouched && kind.buffer_type == BufferType::Data {
            kind.buffer_flags |= SecurityBufferFlags::SECBUFFER_READONLY_WITH_CHECKSUM;
        }
        let part = match kind.buffer_type {
            BufferType::Missing => SecurityBufferRef::missing_buf(buffer.size as usize),
            // SAFETY: the caller guarantees that they are different places.
            _ => SecurityBufferRef::with_owned_security_buffer_type(kind)?
                .with_data(unsafe { buffer.bytes() })?,
        };
        parts.push(part);
    }
    let result = work(&mut parts)?;
    if is_untouched {
        // Only the signature may have changed its size.
        for (buffer, part) in list.iter_mut().zip(&parts) {
            if part.buffer_type() == BufferType::Token {
                buffer.size = part.buf_len() as u32;
            }
        }
        return Ok(result);
    }
    for (buffer, mut part) in list.iter_mut().zip(parts) {
        match part.buffer_type() {
            // It still says where the whole message is.
            BufferType::Stream => {}
            BufferType::Missing => buffer.size = part.buf_len() as u32,
            _ => {
                buffer.size = part.buf_len() as u32;
                if buffer.size > 0 {
                    buffer.data = part.take_data().as_mut_ptr();
                }
            }
        }
    }
    Ok(result)
}
