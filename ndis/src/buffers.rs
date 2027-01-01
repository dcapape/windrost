//! What carries the frames: lists of buffers, each one over a chain of memory descriptors. The pools
//! only say how they have to be: the memory is that of everyone.

use crate::dma;
use crate::kernel::{IoBuildPartialMdl, Piece};
use crate::layout::*;
use crate::nt::*;
use crate::support::{allocate, free};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;

/// What a handle of a pool is, of lists or of buffers.
struct Pool {
    has_buffer: bool,
    context_size: u16,
    data_size: u32,
}

type FreeMdl = unsafe extern "win64" fn(*mut Mdl);
type AllocateMdl = unsafe extern "win64" fn(*mut u32) -> *mut Mdl;

// Descriptors.

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateMdl(
    _: *mut c_void,
    address: *mut u8,
    size: u32,
) -> *mut Mdl {
    let mdl = IoAllocateMdl(address, size, 0, 0, null_mut());
    if !mdl.is_null() {
        MmBuildMdlForNonPagedPool(mdl);
    }
    mdl
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeMdl(mdl: *mut Mdl) {
    IoFreeMdl(mdl);
}

/// New memory, with its descriptor.
unsafe fn new_mdl(size: u32) -> *mut Mdl {
    let data = allocate(size as usize);
    if data.is_null() {
        return null_mut();
    }
    let mdl = NdisAllocateMdl(null_mut(), data, size);
    if mdl.is_null() {
        free(data);
    }
    mdl
}

/// One of `new_mdl`.
unsafe extern "win64" fn free_mdl(mdl: *mut Mdl) {
    let data = Mdl::address(mdl);
    IoFreeMdl(mdl);
    free(data);
}

unsafe extern "win64" fn default_mdl(size: *mut u32) -> *mut Mdl {
    new_mdl(*size)
}

// Pools.

unsafe fn new_pool(has_buffer: bool, context_size: u16, data_size: u32) -> *mut c_void {
    Box::into_raw(Box::new(Pool {
        has_buffer,
        context_size,
        data_size,
    }))
    .cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateNetBufferListPool(
    _: *mut c_void,
    parameters: *const PoolParameters,
) -> *mut c_void {
    let own = read(parameters);
    let has_buffer = own.has_buffer != 0;
    if own.data_size != 0 && !has_buffer || own.context_size % 16 != 0 {
        return null_mut();
    }
    new_pool(has_buffer, own.context_size, own.data_size)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeNetBufferListPool(pool: *mut c_void) {
    drop(Box::from_raw(pool.cast::<Pool>()));
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateNetBufferPool(
    _: *mut c_void,
    parameters: *const BufferPoolParameters,
) -> *mut c_void {
    new_pool(true, 0, read(parameters).data_size)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeNetBufferPool(pool: *mut c_void) {
    drop(Box::from_raw(pool.cast::<Pool>()));
}

// Buffers. In `ndis[0]` they have whether their memory goes with them.

impl Buffer {
    unsafe fn new(pool: *mut c_void, chain: *mut Mdl, offset: u32, length: usize) -> *mut Self {
        let buffer = allocate(size_of::<Self>()).cast::<Self>();
        if !buffer.is_null() {
            buffer.write_bytes(0, 1);
            (*buffer).pool = pool;
            (*buffer).chain = chain;
            (*buffer).offset = offset;
            (*buffer).length = length as u64;
            NdisAdjustNetBufferCurrentMdl(buffer);
        }
        buffer
    }

    /// With memory of its own.
    unsafe fn with_data(pool: *mut c_void, size: u32, offset: u32, length: usize) -> *mut Self {
        let mdl = new_mdl(size);
        if mdl.is_null() {
            return null_mut();
        }
        let buffer = Self::new(pool, mdl, offset, length);
        match buffer.is_null() {
            true => free_mdl(mdl),
            false => (*buffer).ndis[0] = 1,
        }
        buffer
    }

    /// The parts of its frame. None if some memory cannot be seen.
    pub unsafe fn pieces(buffer: *const Self, target: &mut Vec<Piece>) -> Option<()> {
        let mut left = (*buffer).length as usize;
        let (mut mdl, mut skipped) = ((*buffer).current, (*buffer).current_offset as usize);
        while left != 0 {
            if mdl.is_null() {
                return None;
            }
            let size = ((*mdl).byte_count as usize - skipped).min(left);
            if size != 0 {
                let address = Mdl::system_address(mdl);
                if address.is_null() {
                    return None;
                }
                target.push(Piece {
                    address: address.add(skipped),
                    size,
                });
            }
            left -= size;
            (mdl, skipped) = ((*mdl).next, 0);
        }
        Some(())
    }

    /// The parts from a place on. Less than what is asked for, if there is no more.
    unsafe fn pieces_from(buffer: *const Self, mut at: usize, mut size: usize) -> Vec<Piece> {
        let mut all = Vec::new();
        if Self::pieces(buffer, &mut all).is_none() {
            return Vec::new();
        }
        all.retain_mut(|piece| {
            let skipped = at.min(piece.size);
            piece.address = piece.address.add(skipped);
            piece.size = (piece.size - skipped).min(size);
            at -= skipped;
            size -= piece.size;
            piece.size != 0
        });
        all
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateNetBuffer(
    pool: *mut c_void,
    chain: *mut Mdl,
    offset: u32,
    length: usize,
) -> *mut Buffer {
    Buffer::new(pool, chain, offset, length)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateNetBufferMdlAndData(pool: *mut c_void) -> *mut Buffer {
    match (*pool.cast::<Pool>()).data_size {
        0 => null_mut(),
        size => Buffer::with_data(pool, size, 0, 0),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeNetBuffer(buffer: *mut Buffer) {
    if (*buffer).ndis[0] != 0 {
        free_mdl((*buffer).chain);
    }
    free(buffer.cast());
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGetPoolFromNetBuffer(buffer: *const Buffer) -> *mut c_void {
    (*buffer).pool
}

/// It finds again in which descriptor the data starts.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAdjustNetBufferCurrentMdl(buffer: *mut Buffer) {
    let (mut mdl, mut offset) = ((*buffer).chain, (*buffer).offset);
    while !mdl.is_null() && offset >= (*mdl).byte_count && !(*mdl).next.is_null() {
        offset -= (*mdl).byte_count;
        mdl = (*mdl).next;
    }
    (*buffer).current = mdl;
    (*buffer).current_offset = offset;
}

/// What was at the start is no longer part of the frame.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAdvanceNetBufferDataStart(
    buffer: *mut Buffer,
    delta: u32,
    frees: u8,
    handler: Option<FreeMdl>,
) {
    (*buffer).offset += delta;
    (*buffer).length -= u64::from(delta);
    if frees != 0 {
        let handler = handler.unwrap_or(free_mdl);
        while !(*buffer).chain.is_null()
            && (*buffer).offset >= (*(*buffer).chain).byte_count
            && !(*(*buffer).chain).next.is_null()
        {
            let first = (*buffer).chain;
            (*buffer).offset -= (*first).byte_count;
            (*buffer).chain = (*first).next;
            handler(first);
        }
    }
    NdisAdjustNetBufferCurrentMdl(buffer);
}

/// It makes room at the start, with new memory if there is none left.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisRetreatNetBufferDataStart(
    buffer: *mut Buffer,
    delta: u32,
    room: u32,
    handler: Option<AllocateMdl>,
) -> i32 {
    let missing = delta.saturating_sub((*buffer).offset);
    if missing == 0 {
        (*buffer).offset -= delta;
    } else {
        let mut size = missing + room;
        let mdl = handler.unwrap_or(default_mdl)(&raw mut size);
        if mdl.is_null() {
            return status::RESOURCES;
        }
        (*mdl).next = (*buffer).chain;
        (*buffer).chain = mdl;
        (*buffer).offset = (*mdl).byte_count - missing;
    }
    (*buffer).length += u64::from(delta);
    NdisAdjustNetBufferCurrentMdl(buffer);
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAdvanceNetBufferListDataStart(
    list: *mut List,
    delta: u32,
    frees: u8,
    handler: Option<FreeMdl>,
) {
    let mut buffer = (*list).first;
    while !buffer.is_null() {
        NdisAdvanceNetBufferDataStart(buffer, delta, frees, handler);
        buffer = (*buffer).next;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisRetreatNetBufferListDataStart(
    list: *mut List,
    delta: u32,
    room: u32,
    allocator: Option<AllocateMdl>,
    handler: Option<FreeMdl>,
) -> i32 {
    let mut buffer = (*list).first;
    while !buffer.is_null() {
        let result = NdisRetreatNetBufferDataStart(buffer, delta, room, allocator);
        if result != SUCCESS {
            // Those before it are left as they were.
            let mut done = (*list).first;
            while done != buffer {
                NdisAdvanceNetBufferDataStart(done, delta, 1, handler);
                done = (*done).next;
            }
            return result;
        }
        buffer = (*buffer).next;
    }
    SUCCESS
}

/// The start of a frame, all together: where it is, or copied if it is in parts.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGetDataBuffer(
    buffer: *mut Buffer,
    size: u32,
    storage: *mut u8,
    multiple: u32,
    offset: u32,
) -> *mut u8 {
    if (*buffer).length < u64::from(size) || size == 0 {
        return null_mut();
    }
    let pieces = Buffer::pieces_from(buffer, 0, size as usize);
    let Some(first) = pieces.first() else {
        return null_mut();
    };
    let is_aligned = multiple <= 1 || first.address as usize % multiple as usize == offset as usize;
    if first.size == size as usize && is_aligned {
        return first.address.cast_mut();
    }
    if !storage.is_null() {
        gather(&pieces, storage);
    }
    storage
}

unsafe fn gather(pieces: &[Piece], mut target: *mut u8) {
    for piece in pieces {
        target.copy_from_nonoverlapping(piece.address, piece.size);
        target = target.add(piece.size);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisCopyFromNetBufferToNetBuffer(
    target: *mut Buffer,
    target_at: u32,
    size: u32,
    source: *const Buffer,
    source_at: u32,
    copied: *mut u32,
) -> i32 {
    let to = Buffer::pieces_from(target, target_at as usize, size as usize);
    let from = Buffer::pieces_from(source, source_at as usize, size as usize);
    *copied = copy(&to, &from) as u32;
    SUCCESS
}

/// From some parts to others, as much as fits.
unsafe fn copy(to: &[Piece], from: &[Piece]) -> usize {
    let (mut to, mut from) = (to.iter().copied(), from.iter().copied());
    let (mut target, mut source) = (to.next(), from.next());
    let mut done = 0;
    while let (Some(into), Some(out)) = (&mut target, &mut source) {
        let size = into.size.min(out.size);
        let place = into.address.cast_mut();
        place.copy_from_nonoverlapping(out.address, size);
        done += size;
        for piece in [&mut *into, &mut *out] {
            piece.address = piece.address.add(size);
            piece.size -= size;
        }
        if into.size == 0 {
            target = to.next();
        }
        if out.size == 0 {
            source = from.next();
        }
    }
    done
}

/// At most, in how many parts the card would see it.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisQueryNetBufferPhysicalCount(buffer: *const Buffer) -> u32 {
    let mut pieces = Vec::new();
    _ = Buffer::pieces(buffer, &mut pieces);
    let pages = |piece: &Piece| dma::pages(piece.address as u64, piece.size as u64);
    pieces.iter().map(pages).sum()
}

// Lists. `ndis[0]` is the buffer that came with them, and `ndis[1]`, their own context.

impl List {
    unsafe fn new(pool: *mut c_void, own: u16, context: u16, room: u16) -> *mut Self {
        let size = own.max(context.saturating_add(room)).next_multiple_of(16);
        let whole = size_of::<Self>() + size_of::<ListContext>() + usize::from(size);
        let list = allocate(whole).cast::<Self>();
        if list.is_null() {
            return list;
        }
        list.cast::<u8>().write_bytes(0, whole);
        (*list).pool = pool;
        if size != 0 {
            let place = list.add(1).cast::<ListContext>();
            (*place).size = size;
            (*place).offset = size - context;
            (*list).context = place;
            (*list).ndis[1] = place as u64;
        }
        list
    }

    unsafe fn put_buffer(list: *mut Self, buffer: *mut Buffer) -> *mut Self {
        if buffer.is_null() {
            NdisFreeNetBufferList(list);
            return null_mut();
        }
        (*list).first = buffer;
        (*list).ndis[0] = buffer as u64;
        list
    }

    /// One of ours, with a copy of that frame.
    pub unsafe fn of_frame(source: *mut c_void, general: &General, frame: &[u8]) -> *mut Self {
        let list = Self::new(null_mut(), 0, 0, general.context_room as u16);
        if list.is_null() {
            return list;
        }
        let room = general.data_room;
        let size = room + frame.len() as u32;
        let buffer = Buffer::with_data(null_mut(), size, room, frame.len());
        let list = Self::put_buffer(list, buffer);
        if !list.is_null() {
            let data = Mdl::address((*buffer).chain).add(room as usize);
            data.copy_from_nonoverlapping(frame.as_ptr(), frame.len());
            (*list).source = source;
        }
        list
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateNetBufferList(
    pool: *mut c_void,
    context: u16,
    room: u16,
) -> *mut List {
    let own = &*pool.cast::<Pool>();
    let list = List::new(pool, own.context_size, context, room);
    if list.is_null() || !own.has_buffer {
        return list;
    }
    let buffer = match own.data_size {
        0 => Buffer::new(pool, null_mut(), 0, 0),
        size => Buffer::with_data(pool, size, 0, 0),
    };
    List::put_buffer(list, buffer)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateNetBufferAndNetBufferList(
    pool: *mut c_void,
    context: u16,
    room: u16,
    chain: *mut Mdl,
    offset: u32,
    length: usize,
) -> *mut List {
    let own = &*pool.cast::<Pool>();
    let list = List::new(pool, own.context_size, context, room);
    if list.is_null() {
        return list;
    }
    List::put_buffer(list, Buffer::new(pool, chain, offset, length))
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeNetBufferList(list: *mut List) {
    let own = (*list).ndis[0] as *mut Buffer;
    if !own.is_null() {
        NdisFreeNetBuffer(own);
    }
    let mut context = (*list).context;
    while !context.is_null() {
        let next = (*context).next;
        if context as u64 != (*list).ndis[1] {
            free(context.cast());
        }
        context = next;
    }
    free(list.cast());
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGetPoolFromNetBufferList(list: *const List) -> *mut c_void {
    (*list).pool
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateNetBufferListContext(
    list: *mut List,
    size: u16,
    room: u16,
    _tag: u32,
) -> i32 {
    let first = (*list).context;
    if !first.is_null() && (*first).offset >= size {
        (*first).offset -= size;
        return SUCCESS;
    }
    let whole = size.saturating_add(room).next_multiple_of(16);
    let new = allocate(size_of::<ListContext>() + usize::from(whole)).cast::<ListContext>();
    if new.is_null() {
        return status::RESOURCES;
    }
    new.write(ListContext {
        next: first,
        size: whole,
        offset: whole - size,
    });
    (*list).context = new;
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeNetBufferListContext(list: *mut List, size: u16) {
    let first = (*list).context;
    if first.is_null() {
        return;
    }
    (*first).offset += size;
    if (*first).offset >= (*first).size && first as u64 != (*list).ndis[1] {
        (*list).context = (*first).next;
        free(first.cast());
    }
}

mod clone {
    pub const WITH_ORIGINAL_MDLS: u32 = 2;
}

/// Another descriptor of each part of the frame, in the same memory.
unsafe fn partial_chain(buffer: *const Buffer) -> Option<*mut Mdl> {
    let mut left = (*buffer).length as u32;
    let (mut source, mut skipped) = ((*buffer).current, (*buffer).current_offset);
    let mut first: *mut Mdl = null_mut();
    let mut place = &raw mut first;
    while left != 0 && !source.is_null() {
        let size = ((*source).byte_count - skipped).min(left);
        if size != 0 {
            let address = Mdl::address(source).add(skipped as usize);
            let mdl = IoAllocateMdl(address, size, 0, 0, null_mut());
            if mdl.is_null() {
                free_chain(first);
                return None;
            }
            IoBuildPartialMdl(source, mdl, address, size);
            (*mdl).next = null_mut();
            *place = mdl;
            place = &raw mut (*mdl).next;
        }
        left -= size;
        (source, skipped) = ((*source).next, 0);
    }
    Some(first)
}

unsafe fn free_chain(mut mdl: *mut Mdl) {
    while !mdl.is_null() {
        let next = (*mdl).next;
        IoFreeMdl(mdl);
        mdl = next;
    }
}

/// Another list for the same data, without copying it.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateCloneNetBufferList(
    original: *mut List,
    pool: *mut c_void,
    _: *mut c_void,
    flags: u32,
) -> *mut List {
    let list = List::new(pool, 0, 0, 0);
    if list.is_null() {
        return list;
    }
    (*list).parent = original;
    let mut source = (*original).first;
    let mut place = &raw mut (*list).first;
    while !source.is_null() {
        let length = (*source).length as usize;
        let new = if flags & clone::WITH_ORIGINAL_MDLS != 0 {
            Buffer::new(pool, (*source).chain, (*source).offset, length)
        } else {
            match partial_chain(source) {
                Some(chain) => {
                    let new = Buffer::new(pool, chain, 0, length);
                    if new.is_null() {
                        free_chain(chain);
                    }
                    new
                }
                None => null_mut(),
            }
        };
        if new.is_null() {
            NdisFreeCloneNetBufferList(list, flags);
            return null_mut();
        }
        *place = new;
        place = &raw mut (*new).next;
        source = (*source).next;
    }
    list
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeCloneNetBufferList(list: *mut List, flags: u32) {
    let mut buffer = (*list).first;
    while !buffer.is_null() {
        let next = (*buffer).next;
        if flags & clone::WITH_ORIGINAL_MDLS == 0 {
            free_chain((*buffer).chain);
        }
        NdisFreeNetBuffer(buffer);
        buffer = next;
    }
    NdisFreeNetBufferList(list);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisCopySendNetBufferListInfo(target: *mut List, source: *const List) {
    (*target).information = (*source).information;
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisCopyReceiveNetBufferListInfo(
    target: *mut List,
    source: *const List,
) {
    (*target).information = (*source).information;
}
