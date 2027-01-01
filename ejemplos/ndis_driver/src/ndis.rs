//! What is used of `ndis.sys`.

#![allow(non_snake_case, reason = "they are the names that they have")]

use crate::layout::*;
use crate::nt::{Driver, Event, Mdl, Pieces, UnicodeString};
use core::ffi::c_void;

pub type Handle = *mut c_void;

/// `NDIS_CONFIGURATION_PARAMETER`, of a number.
#[repr(C)]
pub struct Number {
    pub kind: u32,
    pub alignment: u32,
    pub value: u32,
    pub others: [u32; 3],
}

/// `LOCK_STATE_EX`.
#[repr(C)]
#[derive(Default)]
pub struct LockState {
    irql: u8,
    others: [u8; 3],
}

#[link(name = "ndis.sys", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    pub fn NdisMRegisterMiniportDriver(
        object: *mut Driver,
        path: *const UnicodeString,
        context: Handle,
        characteristics: *const Characteristics,
        handle: *mut Handle,
    ) -> i32;
    pub fn NdisMDeregisterMiniportDriver(handle: Handle);
    pub fn NdisSetOptionalHandlers(handle: Handle, handlers: *const Header) -> i32;
    pub fn NdisMSetMiniportAttributes(adapter: Handle, attributes: *const Header) -> i32;
    pub fn NdisMRestartComplete(adapter: Handle, status: i32);
    pub fn NdisMPauseComplete(adapter: Handle);
    pub fn NdisMResetComplete(adapter: Handle, status: i32, has_forgotten: u8);
    pub fn NdisMOidRequestComplete(adapter: Handle, request: *mut Oid, status: i32);
    pub fn NdisMIndicateStatusEx(adapter: Handle, indication: *const Indication);
    pub fn NdisMIndicateReceiveNetBufferLists(
        adapter: Handle,
        lists: *mut List,
        port: u32,
        count: u32,
        flags: u32,
    );
    pub fn NdisMSendNetBufferListsComplete(adapter: Handle, lists: *mut List, flags: u32);

    pub fn NdisMRegisterInterruptEx(
        adapter: Handle,
        context: Context,
        characteristics: *mut InterruptCharacteristics,
        interrupt: *mut Handle,
    ) -> i32;
    pub fn NdisMDeregisterInterruptEx(interrupt: Handle);
    pub fn NdisMSynchronizeWithInterruptEx(
        interrupt: Handle,
        message: u32,
        call: unsafe extern "win64" fn(Context) -> u8,
        context: Context,
    ) -> u8;
    pub fn NdisMRegisterIoPortRange(
        target: *mut u64,
        adapter: Handle,
        first: u32,
        count: u32,
    ) -> i32;
    pub fn NdisMDeregisterIoPortRange(adapter: Handle, first: u32, count: u32, target: u64);
    pub fn NdisMGetBusData(
        adapter: Handle,
        space: u32,
        offset: u32,
        target: *mut c_void,
        size: u32,
    ) -> u32;

    pub fn NdisMRegisterScatterGatherDma(
        adapter: Handle,
        description: *mut DmaDescription,
        dma: *mut Handle,
    ) -> i32;
    pub fn NdisMDeregisterScatterGatherDma(dma: Handle);
    pub fn NdisMAllocateNetBufferSGList(
        dma: Handle,
        buffer: *mut Buffer,
        context: Context,
        flags: u32,
        list: Handle,
        size: u32,
    ) -> i32;
    pub fn NdisMFreeNetBufferSGList(dma: Handle, list: *mut Pieces, buffer: *mut Buffer);
    pub fn NdisMAllocateSharedMemory(
        adapter: Handle,
        size: u32,
        is_cached: u8,
        address: *mut *mut u8,
        place: *mut u64,
    );
    pub fn NdisMFreeSharedMemory(
        adapter: Handle,
        size: u32,
        is_cached: u8,
        address: *mut u8,
        place: u64,
    );

    pub fn NdisOpenConfigurationEx(object: *const ConfigurationObject, key: *mut Handle) -> i32;
    pub fn NdisCloseConfiguration(key: Handle);
    pub fn NdisReadConfiguration(
        status: *mut i32,
        target: *mut *mut Number,
        key: Handle,
        name: *const UnicodeString,
        kind: u32,
    );
    pub fn NdisWriteConfiguration(
        status: *mut i32,
        key: Handle,
        name: *const UnicodeString,
        parameter: *const Number,
    );
    pub fn NdisReadNetworkAddress(
        status: *mut i32,
        address: *mut *mut u8,
        length: *mut u32,
        key: Handle,
    );

    pub fn NdisAllocateNetBufferListPool(handle: Handle, own: *const PoolParameters) -> Handle;
    pub fn NdisFreeNetBufferListPool(pool: Handle);
    pub fn NdisAllocateNetBufferList(pool: Handle, context: u16, room: u16) -> *mut List;
    pub fn NdisAllocateNetBufferAndNetBufferList(
        pool: Handle,
        context: u16,
        room: u16,
        chain: *mut Mdl,
        offset: u32,
        length: usize,
    ) -> *mut List;
    pub fn NdisFreeNetBufferList(list: *mut List);
    pub fn NdisAllocateCloneNetBufferList(
        original: *mut List,
        pool: Handle,
        buffers: Handle,
        flags: u32,
    ) -> *mut List;
    pub fn NdisFreeCloneNetBufferList(list: *mut List, flags: u32);
    pub fn NdisAdvanceNetBufferDataStart(
        buffer: *mut Buffer,
        delta: u32,
        frees: u8,
        handler: Handle,
    );
    pub fn NdisRetreatNetBufferDataStart(
        buffer: *mut Buffer,
        delta: u32,
        room: u32,
        handler: Handle,
    ) -> i32;
    pub fn NdisGetDataBuffer(
        buffer: *mut Buffer,
        size: u32,
        storage: *mut u8,
        multiple: u32,
        offset: u32,
    ) -> *mut u8;
    pub fn NdisCopyFromNetBufferToNetBuffer(
        target: *mut Buffer,
        target_at: u32,
        size: u32,
        source: *const Buffer,
        source_at: u32,
        copied: *mut u32,
    ) -> i32;
    pub fn NdisAllocateNetBufferListContext(list: *mut List, size: u16, room: u16, tag: u32)
    -> i32;
    pub fn NdisFreeNetBufferListContext(list: *mut List, size: u16);
    pub fn NdisAllocateMdl(handle: Handle, address: *mut u8, size: u32) -> *mut Mdl;
    pub fn NdisFreeMdl(mdl: *mut Mdl);

    pub fn NdisAllocateIoWorkItem(handle: Handle) -> Handle;
    pub fn NdisFreeIoWorkItem(item: Handle);
    pub fn NdisQueueIoWorkItem(
        item: Handle,
        routine: unsafe extern "win64" fn(Context, Handle),
        context: Context,
    );
    pub fn NdisAllocateTimerObject(
        handle: Handle,
        own: *const TimerCharacteristics,
        timer: *mut Handle,
    ) -> i32;
    pub fn NdisSetTimerObject(timer: Handle, due: i64, period: u32, context: Context) -> u8;
    pub fn NdisCancelTimerObject(timer: Handle) -> u8;
    pub fn NdisFreeTimerObject(timer: Handle);
    pub fn NdisInitializeEvent(event: *mut Event);
    pub fn NdisSetEvent(event: *mut Event);
    pub fn NdisResetEvent(event: *mut Event);
    pub fn NdisWaitEvent(event: *mut Event, milliseconds: u32) -> u8;
    pub fn NdisAllocateRWLock(handle: Handle) -> Handle;
    pub fn NdisFreeRWLock(lock: Handle);
    pub fn NdisAcquireRWLockRead(lock: Handle, state: *mut LockState, flags: u8);
    pub fn NdisAcquireRWLockWrite(lock: Handle, state: *mut LockState, flags: u8);
    pub fn NdisReleaseRWLock(lock: Handle, state: *const LockState);
    pub fn NdisMSleep(microseconds: u32);
    pub fn NdisGetVersion() -> u32;
    pub fn NdisInitializeString(target: *mut UnicodeString, text: *const u8);
    pub fn NdisFreeMemory(block: *mut c_void, size: u32, flags: u32);

    pub fn NdisRegisterDeviceEx(
        handle: Handle,
        attributes: *const DeviceAttributes,
        device: *mut *mut crate::nt::Device,
        device_handle: *mut Handle,
    ) -> i32;
    pub fn NdisDeregisterDeviceEx(handle: Handle);
    pub fn NdisGetDeviceReservedExtension(device: *mut crate::nt::Device) -> Handle;
    pub fn NdisRegisterProtocolDriver(
        context: Context,
        characteristics: *const Protocol,
        handle: *mut Handle,
    ) -> i32;
    pub fn NdisDeregisterProtocolDriver(handle: Handle);
}
