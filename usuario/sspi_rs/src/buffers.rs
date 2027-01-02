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

pub const TOKEN: u32 = 2;
/// What ties the conversation to the channel that it goes in.
pub const CHANNEL: u32 = 14;

/// The first one of that kind.
pub unsafe fn one<'a>(buffers: *mut Buffers, kind: u32) -> Option<&'a [u8]> {
    const MASK: u32 = SecurityBufferType::SECBUFFER_ATTRMASK;
    // SAFETY: the caller guarantees it.
    unsafe {
        let found = list(buffers).iter().find(|one| one.kind & !MASK == kind)?;
        Some(found.bytes())
    }
}

/// Where the program has a message and its signature.
pub struct Parts<'a> {
    pub token: Option<&'a mut [u8]>,
    /// Each part, and whether it is made secret: those that are only for reading are just signed, such
    /// as the header of a remote call.
    pub data: Vec<(&'a mut [u8], bool)>,
}

/// Of a stream, in which the signature goes before the data, they are told apart and the data are
/// left where they are, as Windows does.
pub unsafe fn parts<'a>(buffers: *mut Buffers) -> Result<Parts<'a>> {
    const DATA: u32 = 1;
    const STREAM: u32 = 10;
    const SIGNATURE: usize = 16;
    const MASK: u32 = SecurityBufferType::SECBUFFER_ATTRMASK;
    let mut parts = Parts {
        token: None,
        data: Vec::new(),
    };
    // SAFETY: the caller guarantees that they are different places.
    unsafe {
        let list = list(buffers);
        if let Some(at) = list.iter().position(|one| one.kind & !MASK == STREAM) {
            let cut = || error(ErrorKind::InvalidToken, "cut");
            let whole = list[at].bytes();
            let (token, data) = whole.split_at_mut_checked(SIGNATURE).ok_or_else(cut)?;
            if let Some(place) = list.iter_mut().find(|one| one.kind & !MASK == DATA) {
                (place.data, place.size) = (data.as_mut_ptr(), data.len() as u32);
            }
            parts.token = Some(token);
            parts.data.push((data, true));
            return Ok(parts);
        }
        for buffer in list.iter() {
            match buffer.kind & !MASK {
                TOKEN => parts.token = Some(buffer.bytes()),
                DATA => parts.data.push((buffer.bytes(), buffer.kind & MASK == 0)),
                _ => {}
            }
        }
    }
    Ok(parts)
}

pub unsafe fn set_token_size(buffers: *mut Buffers, size: u32) {
    const MASK: u32 = SecurityBufferType::SECBUFFER_ATTRMASK;
    // SAFETY: the caller guarantees it.
    let list = unsafe { list(buffers) };
    if let Some(one) = list.iter_mut().find(|one| one.kind & !MASK == TOKEN) {
        one.size = size;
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
