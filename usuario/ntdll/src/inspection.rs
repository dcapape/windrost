//! What a program has inside: its modules and its heaps. To look at another one, a thread is put in
//! it that writes it down in memory that both share.

use crate::heap::{
    Entry, RtlGetProcessHeaps, RtlLockHeap, RtlUnlockHeap, RtlUsageHeap, RtlWalkHeap,
};
use crate::rest::LdrQueryProcessModuleInformation;
use crate::syscalls::*;
use alloc::vec;
use comun::nt::{
    CURRENT_PROCESS, ClientId, ObjectAttributes, Status, ThreadBasicInformation, memory, rights,
};
use core::ptr;

const MODULES: u32 = 1;
const BACK_TRACES: u32 = 2;
const HEAPS: u32 = 4;
const HEAP_TAGS: u32 = 8;
const HEAP_BLOCKS: u32 = 0x10;
const LOCKS: u32 = 0x20;

/// `RTL_DEBUG_INFORMATION`. What it points to comes after it.
#[repr(C)]
pub struct Information {
    section: u64,
    own_view: u64,
    other_view: u64,
    /// How far the view of the other program is from this one.
    delta: u64,
    events: [u64; 2],
    process_id: u64,
    thread: u64,
    flags: u32,
    /// Where there is still room, and up to where.
    free: usize,
    committed: usize,
    size: usize,
    modules: u64,
    back_traces: u64,
    heaps: u64,
    locks: u64,
    rest: [u64; 10],
}

/// `RTL_HEAP_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct HeapInformation {
    base: u64,
    flags: u32,
    overhead: u16,
    back_trace: u16,
    allocated: usize,
    committed: usize,
    tags: u32,
    entries: u32,
    pseudo_tags: u32,
    granularity: u32,
    reserved: [u32; 5],
    tags_at: u64,
    entries_at: u64,
}

/// `RTL_HEAP_ENTRY`.
#[repr(C)]
struct HeapEntry {
    size: usize,
    flags: u16,
    back_trace: u16,
    /// How much a region has and where its first block is, or the value of the program.
    data: [u64; 2],
}

impl Information {
    /// Room for something more, and where the one who asked will see it.
    unsafe fn add(&mut self, size: usize) -> Result<(*mut u8, u64), Status> {
        let start = self.free.next_multiple_of(16);
        let end = start.checked_add(size).ok_or(Status::NO_MEMORY)?;
        if end > self.size {
            return Err(Status::NO_MEMORY);
        }
        self.free = end;
        let place = (&raw mut *self).cast::<u8>().wrapping_add(start);
        Ok((place, self.own_view + start as u64))
    }

    unsafe fn add_modules(&mut self) -> Result<(), Status> {
        let mut needed = 0;
        unsafe {
            LdrQueryProcessModuleInformation(ptr::null_mut(), 0, &mut needed);
            let (place, seen) = self.add(needed as usize)?;
            LdrQueryProcessModuleInformation(place, needed, &mut needed).ok()?;
            self.modules = seen;
        }
        Ok(())
    }

    /// How many there are, and nothing else: nobody notes where each one comes from.
    unsafe fn add_nothing(&mut self) -> Result<u64, Status> {
        const HEADER: usize = 0x40;
        let (place, seen) = unsafe { self.add(HEADER)? };
        unsafe { place.write_bytes(0, HEADER) };
        Ok(seen)
    }

    unsafe fn add_heaps(&mut self, with_blocks: bool) -> Result<(), Status> {
        const HEADER: usize = 8;
        let count = unsafe { RtlGetProcessHeaps(0, ptr::null_mut()) } as usize;
        let mut heaps = vec![0; count];
        let count = unsafe { RtlGetProcessHeaps(count as u32, heaps.as_mut_ptr()) } as usize;
        heaps.truncate(count);
        let size = HEADER + count * size_of::<HeapInformation>();
        let (place, seen) = unsafe { self.add(size)? };
        unsafe { place.cast::<u64>().write(count as u64) };
        for (index, &heap) in heaps.iter().enumerate() {
            let mut information = HeapInformation {
                base: heap,
                overhead: 16,
                granularity: 16,
                ..HeapInformation::default()
            };
            let mut usage = [0_usize; 16];
            usage[0] = size_of_val(&usage);
            unsafe {
                RtlUsageHeap(heap, 0, usage.as_mut_ptr());
                (information.allocated, information.committed) = (usage[1], usage[2]);
                if with_blocks {
                    RtlLockHeap(heap);
                    let result = self.add_blocks(heap, &mut information);
                    RtlUnlockHeap(heap);
                    result?;
                }
                let list = place.add(HEADER).cast::<HeapInformation>();
                list.add(index).write(information);
            }
        }
        self.heaps = seen;
        Ok(())
    }

    /// Nothing can be asked of the heap here: it is being walked.
    unsafe fn add_blocks(
        &mut self,
        heap: u64,
        information: &mut HeapInformation,
    ) -> Result<(), Status> {
        const REGION: u16 = 2;
        // SAFETY: it is a structure of integers.
        let mut entry: Entry = unsafe { core::mem::zeroed() };
        while unsafe { RtlWalkHeap(heap, &mut entry) } == Status::SUCCESS {
            let (place, seen) = unsafe { self.add(size_of::<HeapEntry>())? };
            if information.entries == 0 {
                information.entries_at = seen;
            }
            information.entries += 1;
            let data = match entry.flags & REGION {
                0 => [0; 2],
                _ => [entry.size as u64, entry.first as u64],
            };
            unsafe {
                place.cast::<HeapEntry>().write(HeapEntry {
                    size: entry.size,
                    flags: entry.flags,
                    back_trace: 0,
                    data,
                })
            };
        }
        Ok(())
    }

    unsafe fn fill(&mut self) -> Result<(), Status> {
        let flags = self.flags;
        unsafe {
            if flags & MODULES != 0 {
                self.add_modules()?;
            }
            if flags & BACK_TRACES != 0 {
                self.back_traces = self.add_nothing()?;
            }
            if flags & (HEAPS | HEAP_TAGS | HEAP_BLOCKS) != 0 {
                self.add_heaps(flags & HEAP_BLOCKS != 0)?;
            }
            if flags & LOCKS != 0 {
                self.locks = self.add_nothing()?;
            }
        }
        Ok(())
    }
}

fn status_of(result: Result<(), Status>) -> Status {
    result.err().unwrap_or(Status::SUCCESS)
}

/// Memory that another program can also see. Without a size, four megabytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateQueryDebugBuffer(
    size: u32,
    _uses_events: u8,
) -> *mut Information {
    const USUAL: i64 = 4 << 20;
    const ACCESS: u32 = 0xF_001F;
    const RESERVED: u32 = 0x800_0000;
    let size = match size {
        0 => USUAL,
        size => size.next_multiple_of(0x1_0000) as i64,
    };
    let (mut section, mut base, mut view) = (0, 0, 0);
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let status = NtCreateSection(
            &mut section,
            ACCESS,
            ptr::null(),
            &size,
            memory::READ_WRITE,
            RESERVED,
            0,
        );
        if !status.is_success() {
            return ptr::null_mut();
        }
        if !map(section, CURRENT_PROCESS, &mut base, &mut view).is_success() {
            NtClose(section);
            return ptr::null_mut();
        }
        let information = base as *mut Information;
        information.write_bytes(0, 1);
        (*information).section = section;
        (*information).own_view = base;
        (*information).other_view = base;
        (*information).free = size_of::<Information>();
        (*information).committed = view as usize;
        (*information).size = view as usize;
        information
    }
}

unsafe fn map(section: u64, process: u64, base: &mut u64, size: &mut u64) -> Status {
    const DO_NOT_INHERIT: u32 = 2;
    unsafe {
        NtMapViewOfSection(
            section,
            process,
            base,
            0,
            0,
            ptr::null_mut(),
            size,
            DO_NOT_INHERIT,
            0,
            memory::READ_WRITE,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDestroyQueryDebugBuffer(information: *mut Information) -> Status {
    if information.is_null() {
        return Status::SUCCESS;
    }
    unsafe {
        let section = (*information).section;
        let status = NtUnmapViewOfSection(CURRENT_PROCESS, (*information).own_view);
        NtClose(section);
        status
    }
}

/// What the thread that is put in the other program does.
unsafe extern "system" fn fill_from_inside(information: *mut Information) -> u32 {
    status_of(unsafe { (*information).fill() }).0
}

/// The modules, the heaps or the blocks of any program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryProcessDebugInformation(
    process: u64,
    flags: u32,
    information: *mut Information,
) -> Status {
    // SAFETY: the caller guarantees it.
    let it = unsafe { &mut *information };
    it.flags = flags;
    it.process_id = process;
    it.free = size_of::<Information>();
    (it.modules, it.back_traces, it.heaps, it.locks) = (0, 0, 0, 0);
    // SAFETY: the environment block is always valid.
    if process == unsafe { (*crate::teb()).process_id } {
        return status_of(unsafe { it.fill() });
    }
    unsafe { fill_from_outside(information) }
}

unsafe fn fill_from_outside(information: *mut Information) -> Status {
    const NEEDED: u32 = rights::process::CREATE_THREAD
        | rights::process::MEMORY
        | rights::process::QUERY_LIMITED
        | rights::process::WRITE_MEMORY;
    const EVERYTHING: u32 = 0x1F_FFFF;
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: ptr::null(),
        attributes: 0,
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    unsafe {
        let who = ClientId {
            process: (*information).process_id,
            thread: 0,
        };
        let mut process = 0;
        let status = NtOpenProcess(&mut process, NEEDED, &attributes, &who);
        if !status.is_success() {
            return status;
        }
        let (mut base, mut size) = (0, 0);
        let status = map((*information).section, process, &mut base, &mut size);
        if !status.is_success() {
            NtClose(process);
            return status;
        }
        (*information).other_view = base;
        (*information).delta = base.wrapping_sub((*information).own_view);
        // This DLL is at the same address in all the programs.
        let start = fill_from_inside as *const () as u64;
        let mut thread = 0;
        let create = NtCreateThreadEx;
        let mut status = create(
            &mut thread,
            EVERYTHING,
            &attributes,
            process,
            start,
            base,
            0,
            0,
            0,
            0,
            0,
        );
        if status.is_success() {
            NtWaitForSingleObject(thread, 0, ptr::null());
            let mut end = ThreadBasicInformation::default();
            let length = size_of::<ThreadBasicInformation>() as u32;
            let place = (&raw mut end).cast();
            status = NtQueryInformationThread(thread, 0, place, length, ptr::null_mut());
            if status.is_success() {
                status = Status(end.exit_status as u32);
            }
            NtClose(thread);
        }
        NtUnmapViewOfSection(process, base);
        NtClose(process);
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryProcessHeapInformation(
    information: *mut Information,
) -> Status {
    let blocks = unsafe { (*information).flags } & HEAP_BLOCKS != 0;
    status_of(unsafe { (*information).add_heaps(blocks) })
}

/// Critical sections are not linked to each other, as in any program that does not ask for it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryProcessLockInformation(
    information: *mut Information,
) -> Status {
    match unsafe { (*information).add_nothing() } {
        Ok(seen) => {
            unsafe { (*information).locks = seen };
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

/// Nobody notes them down: that is only done with a debugging option.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryProcessBackTraceInformation(
    information: *mut Information,
) -> Status {
    match unsafe { (*information).add_nothing() } {
        Ok(seen) => {
            unsafe { (*information).back_traces = seen };
            Status::SUCCESS
        }
        Err(status) => status,
    }
}
