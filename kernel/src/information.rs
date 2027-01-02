//! What can be queried about the processes and the system, with the structures of
//! `NtQuerySystemInformation` and `NtQueryInformationProcess`.

use crate::arch::processor;
use crate::memory::PAGE_SIZE;
use crate::memory::frames;
use crate::memory::heap;
use crate::memory::swap;
use crate::memory::user::{GRANULARITY, HIGHEST, Usage, bytes_of, commitment};
use crate::process::{self, Process};
use crate::scheduler::{self, TICKS_PER_SECOND};
use crate::time::{self, UNITS_PER_SECOND};
use crate::{fs, inventory, net};
use alloc::vec::Vec;
use comun::nt::{
    self, DriveMap, IDLE_PROCESS, IoCounters, Peb, ProcessBasicInformation, ProcessParameters,
    STILL_ACTIVE, SYSTEM_PROCESS, Status, SystemBasicInformation, SystemFileCacheInformation,
    SystemPageFileInformation, SystemPerformanceInformation, SystemProcessInformation,
    SystemThreadInformation, SystemTimeOfDayInformation, UnicodeString, VmCounters, system,
};
use core::mem::{offset_of, size_of};

const PRIORITY: u64 = scheduler::NORMAL as u64;

/// `at` is where the answer will end up in the process that asks, for the pointers it contains.
pub fn system(class: u32, at: u64) -> Result<Vec<u8>, Status> {
    Ok(match class {
        system::BASIC => bytes_of(&basic()).to_vec(),
        system::PERFORMANCE => bytes_of(&performance()).to_vec(),
        system::TIME_OF_DAY => {
            let boot_time = time::boot_time();
            bytes_of(&SystemTimeOfDayInformation {
                boot_time,
                current_time: time::now(),
                ..SystemTimeOfDayInformation::default()
            })
            .to_vec()
        }
        system::PROCESSES => processes(at),
        // One after another.
        system::PROCESSOR_PERFORMANCE => {
            let all = scheduler::processor_usage();
            all.iter().flat_map(bytes_of).copied().collect()
        }
        system::PAGE_FILE => page_file(at),
        system::FILE_CACHE => bytes_of(&file_cache()).to_vec(),
        system::DEVICE_CHANGES => inventory::changes().to_le_bytes().to_vec(),
        system::TIME_ADJUSTMENT => {
            let rate = time::rate();
            let is_right = u32::from(rate.is_none());
            let rate = rate.unwrap_or(time::TICK);
            bytes_of(&[rate, time::TICK, is_right]).to_vec()
        }
        system::DISK => bytes_of(&fs::disk_usage()).to_vec(),
        system::CONNECTIONS => {
            let all = net::connections();
            all.iter().flat_map(bytes_of).copied().collect()
        }
        system::DEVICES => {
            let all = inventory::all();
            all.iter().flat_map(bytes_of).copied().collect()
        }
        _ => return Err(Status::INVALID_INFO_CLASS),
    })
}

fn basic() -> SystemBasicInformation {
    let (_, total) = frames::stats();
    SystemBasicInformation {
        timer_resolution: (UNITS_PER_SECOND as u64 / TICKS_PER_SECOND) as u32,
        page_size: PAGE_SIZE as u32,
        physical_pages: total as u32,
        lowest_page: 1,
        highest_page: total as u32,
        granularity: GRANULARITY as u32,
        minimum_address: GRANULARITY,
        maximum_address: HIGHEST - 1,
        affinity: processor::all(),
        processors: processor::count() as u64,
        ..SystemBasicInformation::default()
    }
}

/// Nothing if there is none.
fn page_file(at: u64) -> Vec<u8> {
    const SIZE: usize = size_of::<SystemPageFileInformation>();
    let Some(state) = swap::state() else {
        return Vec::new();
    };
    let name = state.path.encode_utf16().chain([0]);
    let name: Vec<u8> = name.flat_map(u16::to_le_bytes).collect();
    let information = SystemPageFileInformation {
        next: 0,
        total: state.total as u32,
        used: state.used as u32,
        peak: state.peak as u32,
        name: UnicodeString {
            length: name.len() as u16 - 2,
            maximum_length: name.len() as u16,
            buffer: (at + SIZE as u64) as *mut u16,
        },
    };
    [bytes_of(&information), &name].concat()
}

fn performance() -> SystemPerformanceInformation {
    let (free, _) = frames::stats();
    // What the programs have requested and what the kernel takes up.
    let (committed, limit) = commitment();
    let kernel = (heap::stats().1 as u64 / PAGE_SIZE) as u32;
    let committed = committed as u32 + kernel;
    // Pages brought from the page file and taken to it.
    let mut faults = [0; 13];
    let (away, back) = swap::traffic();
    (faults[5], faults[9]) = (back as u32, away as u32);
    let mut io = IoCounters::default();
    for process in process::all() {
        let one = process.io.counters();
        io.reads += one.reads;
        io.writes += one.writes;
        io.read_bytes += one.read_bytes;
        io.write_bytes += one.write_bytes;
    }
    SystemPerformanceInformation {
        idle_time: scheduler::processor_usage()
            .iter()
            .map(|p| p.idle_time)
            .sum(),
        read_bytes: io.read_bytes,
        write_bytes: io.write_bytes,
        other_bytes: 0,
        reads: io.reads as u32,
        writes: io.writes as u32,
        others: 0,
        available_pages: free as u32,
        committed_pages: committed,
        commit_limit: limit as u32,
        peak_commitment: committed,
        faults,
        paged_pool: 0,
        non_paged_pool: kernel,
        rest: {
            let mut rest = [0; 48];
            rest[SystemPerformanceInformation::CACHED] = fs::cache::held() as u32;
            rest
        },
    }
}

/// The cache of the disk. All of it is given to whoever needs the memory, so it has no least size.
fn file_cache() -> SystemFileCacheInformation {
    let state = fs::cache::state();
    SystemFileCacheInformation {
        size: state.held as u64 * PAGE_SIZE,
        peak: state.peak as u64 * PAGE_SIZE,
        faults: state.missed as u32,
        least: 0,
        most: state.limit as u64 * PAGE_SIZE,
        whole: state.held as u64,
        whole_peak: state.peak as u64,
        ..SystemFileCacheInformation::default()
    }
}

/// All the processes, one after another: each one with its threads and its name.
fn processes(at: u64) -> Vec<u8> {
    let threads = scheduler::threads();
    let mut list = Vec::new();
    let mut last = 0;
    let mut add = |name: &str, mut information: SystemProcessInformation| {
        let own = || threads.iter().filter(|t| t.id.process == information.id);
        let start = list.len();
        let name: Vec<u16> = name.encode_utf16().collect();
        let name_at = start + size_of::<SystemProcessInformation>() + size_of_threads(own());
        information.threads = own().count() as u32;
        information.peak_threads = information.threads;
        if !name.is_empty() {
            let bytes = name.len() as u16 * 2;
            information.name = UnicodeString {
                length: bytes,
                maximum_length: bytes + 2,
                buffer: (at + name_at as u64) as *mut u16,
            };
        }
        list.extend_from_slice(bytes_of(&information));
        for thread in own() {
            list.extend_from_slice(bytes_of(thread));
        }
        // The name ends in a null, and the next process starts aligned.
        list.extend(name.iter().chain([&0]).flat_map(|unit| unit.to_le_bytes()));
        list.resize(list.len().next_multiple_of(8), 0);
        if start != 0 {
            let next = (start - last) as u32;
            let field = last + offset_of!(SystemProcessInformation, next);
            list[field..field + 4].copy_from_slice(&next.to_le_bytes());
        }
        last = start;
    };
    let kernel = |id, base_priority| {
        let own = threads.iter().filter(|t| t.id.process == id);
        SystemProcessInformation {
            created: time::boot_time(),
            kernel_time: own.map(|thread| thread.kernel_time).sum(),
            base_priority,
            id,
            ..EMPTY
        }
    };
    add("", kernel(IDLE_PROCESS, 0));
    add("System", kernel(SYSTEM_PROCESS, PRIORITY));
    for process in process::all() {
        let times = process.usage.times();
        let usage = process.space.lock().usage();
        let handles = process.handles.lock().count() as u32;
        let information = SystemProcessInformation {
            private_working_set: usage.private,
            created: times.created,
            user_time: times.user,
            kernel_time: times.kernel,
            base_priority: process.base_priority() as u64,
            id: process.id,
            parent: process.parent(),
            handles,
            session: process.session(),
            memory: memory(usage),
            io: process.io.counters(),
            ..EMPTY
        };
        add(&process.name, information);
    }
    list
}

fn size_of_threads<'a>(threads: impl Iterator<Item = &'a SystemThreadInformation>) -> usize {
    threads.count() * size_of::<SystemThreadInformation>()
}

const EMPTY: SystemProcessInformation = SystemProcessInformation {
    next: 0,
    threads: 0,
    private_working_set: 0,
    hard_faults: 0,
    peak_threads: 0,
    cycles: 0,
    created: 0,
    user_time: 0,
    kernel_time: 0,
    name: UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: core::ptr::null_mut(),
    },
    base_priority: 0,
    id: 0,
    parent: 0,
    handles: 0,
    session: 0,
    key: 0,
    memory: VmCounters {
        peak_virtual_size: 0,
        virtual_size: 0,
        page_faults: 0,
        peak_working_set: 0,
        working_set: 0,
        quota: [0; 4],
        pagefile: 0,
        peak_pagefile: 0,
        private: 0,
    },
    io: IoCounters {
        reads: 0,
        writes: 0,
        others: 0,
        read_bytes: 0,
        write_bytes: 0,
        other_bytes: 0,
    },
};

fn memory(usage: Usage) -> VmCounters {
    VmCounters {
        peak_virtual_size: usage.peak_reserved,
        virtual_size: usage.reserved,
        peak_working_set: usage.peak_memory,
        working_set: usage.memory,
        pagefile: usage.committed,
        peak_pagefile: usage.peak_committed,
        private: usage.committed,
        ..VmCounters::default()
    }
}

pub fn process(process: &Process, class: u32, at: u64) -> Result<Vec<u8>, Status> {
    use nt::process as class_of;
    Ok(match class {
        class_of::BASIC => {
            // While it has threads left, it has not completely finished.
            let status = match process.has_ended() {
                true => process.exit_status(),
                false => STILL_ACTIVE,
            };
            bytes_of(&ProcessBasicInformation {
                exit_status: status.0 as u64,
                peb: process.peb,
                affinity: process.affinity() & processor::all(),
                base_priority: process.base_priority() as u64,
                process_id: process.id,
                parent_id: process.parent(),
            })
            .to_vec()
        }
        class_of::IO_COUNTERS => bytes_of(&process.io.counters()).to_vec(),
        class_of::MEMORY => bytes_of(&memory(process.space.lock().usage())).to_vec(),
        class_of::TIMES => bytes_of(&process.usage.times()).to_vec(),
        class_of::PRIORITY_CLASS => [0, process.priority_class()].to_vec(),
        class_of::HANDLE_COUNT => (process.handles.lock().count() as u32)
            .to_le_bytes()
            .to_vec(),
        class_of::DRIVES => {
            let mut map = DriveMap::default();
            for (letter, kind) in fs::drives() {
                let at = letter as usize - 'A' as usize;
                map.present |= 1 << at;
                map.kinds[at] = kind;
            }
            // Those of `subst` are like the disk of the folder that they lead to.
            for letter in crate::names::given_letters() {
                let at = letter as usize - 'A' as usize;
                map.present |= 1 << at;
                map.kinds[at] = DriveMap::FIXED;
            }
            bytes_of(&map).to_vec()
        }
        class_of::DEBUG_PORT => match process.debugger() {
            Some(_) => u64::MAX.to_le_bytes().to_vec(),
            None => 0u64.to_le_bytes().to_vec(),
        },
        class_of::DEBUG_FLAGS => {
            let is_only_this =
                process.debugger().is_some() && process.debugger_of_children().is_none();
            (!is_only_this as u32).to_le_bytes().to_vec()
        }
        class_of::SESSION => process.session().to_le_bytes().to_vec(),
        class_of::BREAK_ON_TERMINATION => (process.is_critical() as u32).to_le_bytes().to_vec(),
        class_of::SHUTDOWN => bytes_of(&process.shutdown_order()).to_vec(),
        // There are no 32-bit programs.
        class_of::WOW64 => 0u64.to_le_bytes().to_vec(),
        class_of::WIN32_IMAGE_NAME => {
            let units: Vec<u16> = process.path.encode_utf16().collect();
            text(&units, at)
        }
        class_of::COMMAND_LINE => text(&command_line(process)?, at),
        _ => return Err(Status::INVALID_INFO_CLASS),
    })
}

/// A `UNICODE_STRING` with its text after it.
fn text(units: &[u16], at: u64) -> Vec<u8> {
    let length = units.len() as u16 * 2;
    let string = UnicodeString {
        length,
        maximum_length: length + 2,
        buffer: (at + size_of::<UnicodeString>() as u64) as *mut u16,
    };
    let mut answer = bytes_of(&string).to_vec();
    answer.extend(units.iter().chain([&0]).flat_map(|unit| unit.to_le_bytes()));
    answer
}

/// The one it has in its memory, which is where programs look for it too.
fn command_line(process: &Process) -> Result<Vec<u16>, Status> {
    let space = process.space.lock();
    // SAFETY: they are structures of integers and pointers.
    let peb: Peb = unsafe { space.read_value(process.peb)? };
    // SAFETY: same as above.
    let parameters: ProcessParameters = unsafe { space.read_value(peb.parameters as u64)? };
    let mut bytes = alloc::vec![0; parameters.command_line.length as usize & !1];
    space.read(parameters.command_line.buffer as u64, &mut bytes)?;
    let pairs = bytes.as_chunks().0.iter();
    Ok(pairs.map(|&pair| u16::from_le_bytes(pair)).collect())
}
