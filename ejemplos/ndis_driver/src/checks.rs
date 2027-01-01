//! What can be checked of `ndis.sys` without a card: frames in pieces, locks, events and timers.

use crate::TAG;
use crate::layout::*;
use crate::ndis::*;
use crate::nt::*;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

/// Each bit is something that has gone wrong.
pub unsafe fn all(adapter: Handle) -> u32 {
    let mut wrong = 0;
    for (bit, is_good) in frames(adapter)
        .into_iter()
        .chain(contexts(adapter))
        .chain(time(adapter))
        .chain(others(adapter))
        .enumerate()
    {
        if !is_good {
            wrong |= 1 << bit;
        }
    }
    wrong
}

unsafe fn pool(adapter: Handle, data: u32) -> Handle {
    NdisAllocateNetBufferListPool(
        adapter,
        &PoolParameters {
            header: Header::of::<PoolParameters>(kind::DEFAULT, 1),
            protocol: 0,
            has_buffer: 1,
            context_size: 0,
            tag: TAG,
            data_size: data,
        },
    )
}

unsafe fn start_of(buffer: *mut Buffer, storage: &mut [u8]) -> bool {
    let size = storage.len() as u32;
    let data = NdisGetDataBuffer(buffer, size, storage.as_mut_ptr(), 1, 0);
    if !data.is_null() && data != storage.as_mut_ptr() {
        storage.copy_from_slice(core::slice::from_raw_parts(data, storage.len()));
    }
    !data.is_null()
}

/// A frame of 30 bytes in three pieces: the 0 to the 29, from the fourth byte of the first one.
unsafe fn frames(adapter: Handle) -> [bool; 9] {
    let pool = pool(adapter, 0);
    let mut data: [u8; 40] = core::array::from_fn(|at| (at as u8).wrapping_sub(4));
    let start = data.as_mut_ptr();
    let mdls = [(0, 10), (10, 20), (30, 10)]
        .map(|(at, size)| NdisAllocateMdl(adapter, start.add(at), size));
    (*mdls[0]).next = mdls[1];
    (*mdls[1]).next = mdls[2];
    let list = NdisAllocateNetBufferAndNetBufferList(pool, 0, 0, mdls[0], 4, 30);
    let buffer = (*list).first;
    let mut whole = [0; 30];
    let gathers = start_of(buffer, &mut whole) && (0..30).all(|at| whole[at] == at as u8);
    let is_in_place = NdisGetDataBuffer(buffer, 6, null_mut(), 1, 0) == start.add(4);
    let needs_storage = NdisGetDataBuffer(buffer, 7, null_mut(), 1, 0).is_null();

    NdisAdvanceNetBufferDataStart(buffer, 14, 0, null_mut());
    let advances = (*buffer).current == mdls[1]
        && ((*buffer).current_offset, (*buffer).offset) == (8, 18)
        && (*buffer).length == 16;
    let clone = NdisAllocateCloneNetBufferList(list, pool, null_mut(), 0);
    let mut half = [0; 16];
    let clones = !clone.is_null()
        && (*clone).parent == list
        && start_of((*clone).first, &mut half)
        && (0..16).all(|at| half[at] == at as u8 + 14);
    let retreats = NdisRetreatNetBufferDataStart(buffer, 14, 0, null_mut()) == SUCCESS
        && (*buffer).current == mdls[0]
        && ((*buffer).offset, (*buffer).length) == (4, 30);

    // More than what there is, so a piece is added.
    let grows = NdisRetreatNetBufferDataStart(buffer, 20, 12, null_mut()) == SUCCESS
        && (*buffer).chain != mdls[0]
        && (*(*buffer).chain).next == mdls[0]
        && ((*buffer).offset, (*buffer).length) == (12, 50);
    NdisAdvanceNetBufferDataStart(buffer, 20, 1, null_mut());
    let shrinks = (*buffer).chain == mdls[0] && (*buffer).offset == 4;

    let other = NdisAllocateCloneNetBufferList(list, pool, null_mut(), 2);
    let shares = !other.is_null() && (*(*other).first).chain == mdls[0];
    NdisFreeCloneNetBufferList(other, 2);

    // From one in pieces to another one.
    let mut copied = 0;
    let target = (*clone).first;
    NdisCopyFromNetBufferToNetBuffer(target, 3, 100, buffer, 1, &mut copied);
    let copies = copied == 13 && data[18 + 3] == 1 && data[18 + 15] == 13;
    NdisFreeCloneNetBufferList(clone, 0);
    NdisFreeNetBufferList(list);
    for mdl in mdls {
        NdisFreeMdl(mdl);
    }
    NdisFreeNetBufferListPool(pool);
    [
        gathers,
        is_in_place && needs_storage,
        advances,
        clones,
        retreats,
        grows,
        shrinks,
        shares,
        copies,
    ]
}

unsafe fn contexts(adapter: Handle) -> [bool; 2] {
    let pool = pool(adapter, 128);
    let list = NdisAllocateNetBufferList(pool, 32, 16);
    let first = (*list).context;
    let has_data = (*(*(*list).first).chain).byte_count == 128;
    let fits = !first.is_null() && ((*first).size, (*first).offset) == (48, 16);
    let grows = NdisAllocateNetBufferListContext(list, 16, 0, TAG) == SUCCESS
        && (*list).context == first
        && (*first).offset == 0;
    let adds = NdisAllocateNetBufferListContext(list, 64, 0, TAG) == SUCCESS
        && (*list).context != first
        && (*(*list).context).next == first;
    NdisFreeNetBufferListContext(list, 64);
    let returns = (*list).context == first;
    NdisFreeNetBufferList(list);
    NdisFreeNetBufferListPool(pool);
    [has_data && fits, grows && adds && returns]
}

unsafe fn time(adapter: Handle) -> [bool; 4] {
    struct Shared {
        event: Event,
        times: AtomicU32,
    }
    unsafe extern "win64" fn fire(_: Handle, shared: Context, _: Handle, _: Handle) {
        let shared = shared.cast::<Shared>();
        if (*shared).times.fetch_add(1, SeqCst) == 2 {
            NdisSetEvent(&raw mut (*shared).event);
        }
    }
    let mut shared = Shared {
        event: Event::NEW,
        times: AtomicU32::new(0),
    };
    let shared = &raw mut shared;
    let event = &raw mut (*shared).event;
    NdisInitializeEvent(event);
    let waits = NdisWaitEvent(event, 5) == 0;
    let own = TimerCharacteristics {
        header: Header::of::<TimerCharacteristics>(0x97, 1),
        tag: TAG,
        routine: Some(fire),
        context: shared.cast(),
    };
    let mut timer = null_mut();
    let is_made = NdisAllocateTimerObject(adapter, &own, &mut timer) == SUCCESS;
    // In 20 ms, and then every 10.
    let was_set = NdisSetTimerObject(timer, -200_000, 10, null_mut());
    let fires = NdisWaitEvent(event, 3000) == 1;
    let was_still_set = NdisCancelTimerObject(timer);
    let count = (*shared).times.load(SeqCst);
    NdisResetEvent(event);
    let stops = NdisWaitEvent(event, 50) == 0 && (*shared).times.load(SeqCst) <= count + 1;
    NdisFreeTimerObject(timer);
    [
        waits,
        is_made && was_set == 0,
        fires && was_still_set == 1,
        stops,
    ]
}

unsafe fn others(adapter: Handle) -> [bool; 4] {
    // Two can read at once.
    let lock = NdisAllocateRWLock(adapter);
    let (mut one, mut two) = (LockState::default(), LockState::default());
    NdisAcquireRWLockRead(lock, &mut one, 0);
    NdisAcquireRWLockRead(lock, &mut two, 1);
    let is_raised = KeGetCurrentIrql() == 2;
    NdisReleaseRWLock(lock, &two);
    NdisReleaseRWLock(lock, &one);
    NdisAcquireRWLockWrite(lock, &mut one, 0);
    NdisReleaseRWLock(lock, &one);
    let locks = is_raised && KeGetCurrentIrql() == 0;
    NdisFreeRWLock(lock);

    let mut text = UnicodeString::NONE;
    NdisInitializeString(&mut text, c"windrost".as_ptr().cast());
    let writes = "windrost"
        .encode_utf16()
        .eq(UnicodeString::units(&text).iter().copied());
    NdisFreeMemory(text.buffer.cast(), 0, 0);

    let name = crate::wide::<7>("PRUEBA");
    let mut protocol = null_mut::<c_void>();
    let own = Protocol {
        header: Header {
            kind: kind::PROTOCOL,
            revision: 2,
            size: 0x90,
        },
        version: [6, 30],
        driver_version: [1, 0],
        flags: 0,
        name: UnicodeString::of(&name),
    };
    let registers = NdisRegisterProtocolDriver(null_mut(), &own, &mut protocol) == SUCCESS;
    NdisDeregisterProtocolDriver(protocol);
    [
        locks,
        writes,
        registers && !protocol.is_null(),
        NdisGetVersion() == 0x0006_0053,
    ]
}
