//! How the card reaches the memory on its own: what it shares with the driver, and the parts of a
//! frame.

use crate::adapter::Adapter;
use crate::later;
use crate::layout::*;
use crate::nt::{Adapter as Channel, *};
use alloc::boxed::Box;
use core::ffi::c_void;
use core::ptr::null_mut;

const PAGE: u64 = 4096;

pub fn pages(address: u64, size: u64) -> u32 {
    (address % PAGE + size).div_ceil(PAGE) as u32
}

/// What `NdisMRegisterScatterGatherDma` gives.
struct Dma {
    adapter: *mut Adapter,
    channel: *mut Channel,
    process: Scattered,
    shared: Option<unsafe extern "win64" fn(Context, *mut u8, *const u64, u32, Context)>,
}

unsafe fn open(adapter: &Adapter, maximum: u32, is_64_bit: bool) -> *mut Channel {
    const PCI: u32 = 5;
    let mut registers = 0;
    let description = Description {
        is_master: 1,
        scatters: 1,
        is_32_bit: 1,
        is_64_bit: is_64_bit.into(),
        interface: PCI,
        maximum,
        ..Description::default()
    };
    IoGetDmaAdapter(adapter.bus, &description, &mut registers)
}

pub unsafe fn close(channel: *mut Channel) {
    if !channel.is_null() {
        ((*(*channel).operations).put)(channel);
    }
}

/// That of the shared memory: every card reaches the first 4 GB.
unsafe fn common(adapter: &Adapter) -> *mut Channel {
    if adapter.channel.get().is_null() {
        adapter.channel.set(open(adapter, u32::MAX, false));
    }
    adapter.channel.get()
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMRegisterScatterGatherDma(
    adapter: *mut Adapter,
    description: *mut DmaDescription,
    result: *mut *mut c_void,
) -> i32 {
    const IS_64_BIT: u32 = 1;
    let own = &mut *description;
    let Some(process) = own.process else {
        return status::BAD_CHARACTERISTICS;
    };
    let channel = open(&*adapter, own.maximum, own.flags & IS_64_BIT != 0);
    if channel.is_null() {
        return status::RESOURCES;
    }
    // The header, and each part.
    own.list_size = 16 + 24 * (own.maximum.div_ceil(PAGE as u32) + 2);
    *result = Box::into_raw(Box::new(Dma {
        adapter,
        channel,
        process,
        shared: own.shared,
    }))
    .cast();
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMDeregisterScatterGatherDma(dma: *mut c_void) {
    close(Box::from_raw(dma.cast::<Dma>()).channel);
}

/// The driver gets the parts in its function. In `ndis[1]` the buffer keeps which way it goes.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMAllocateNetBufferSGList(
    dma: *mut c_void,
    buffer: *mut Buffer,
    context: Context,
    flags: u32,
    _: *mut c_void,
    _: u32,
) -> i32 {
    const TO_DEVICE: u32 = 1;
    let dma = &*dma.cast::<Dma>();
    let mdl = (*buffer).current;
    let is_write = flags & TO_DEVICE != 0;
    (*buffer).ndis[1] = is_write.into();
    ((*(*dma.channel).operations).scatter)(
        dma.channel,
        (*dma.adapter).device,
        mdl,
        Mdl::address(mdl).add((*buffer).current_offset as usize),
        (*buffer).length as u32,
        dma.process,
        context,
        is_write.into(),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMFreeNetBufferSGList(
    dma: *mut c_void,
    pieces: *mut Pieces,
    buffer: *mut Buffer,
) {
    let channel = (*dma.cast::<Dma>()).channel;
    ((*(*channel).operations).gather)(channel, pieces, (*buffer).ndis[1] as u8);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMAllocateSharedMemory(
    adapter: *mut Adapter,
    size: u32,
    is_cached: u8,
    address: *mut *mut u8,
    place: *mut u64,
) {
    *address = null_mut();
    let channel = common(&*adapter);
    if !channel.is_null() {
        *address = ((*(*channel).operations).allocate)(channel, size, place, is_cached);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMFreeSharedMemory(
    adapter: *mut Adapter,
    size: u32,
    is_cached: u8,
    address: *mut u8,
    place: u64,
) {
    let channel = common(&*adapter);
    if !channel.is_null() {
        ((*(*channel).operations).free)(channel, size, place, address, is_cached);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMAllocateSharedMemoryAsyncEx(
    dma: *mut c_void,
    size: u32,
    is_cached: u8,
    context: Context,
) -> i32 {
    let own = dma.cast::<Dma>();
    let Some(done) = (*own).shared else {
        return status::FAILURE;
    };
    later::run(move || {
        let adapter = (*own).adapter;
        let (mut address, mut place) = (null_mut(), 0);
        NdisMAllocateSharedMemory(adapter, size, is_cached, &mut address, &mut place);
        done((*adapter).context(), address, &place, size, context);
    });
    PENDING
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMGetDmaAlignment(adapter: *mut Adapter) -> u32 {
    (*(*adapter).device).alignment + 1
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisGetSharedDataAlignment() -> u32 {
    64
}
