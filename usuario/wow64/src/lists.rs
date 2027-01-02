//! Functions that fill or read a list whose elements are not the same size in both, or that have others
//! inside.

use crate::gateway::{Call, give, trampoline};
use crate::signatures::layout;
use crate::{call, convert, fail, function, low, read, thread, write};
use alloc::vec::Vec;

/// Addresses in 64 bits, up to the one that is zero.
unsafe fn addresses(from: u64) -> Vec<u32> {
    if from == 0 {
        return Vec::new();
    }
    let all = (0..).map(|index| unsafe { *(from as *const u64).add(index) as u32 });
    all.take_while(|&one| one != 0).collect()
}

/// A list that lasts, ending in zero.
fn keep(mut list: Vec<u32>) -> u32 {
    list.push(0);
    low(list.leak().as_ptr() as u64)
}

/// `EnumProcessModules(process, modules, size, needed)`, and with one more.
pub unsafe fn modules(call_: &mut Call) -> u64 {
    unsafe {
        let room = call_.argument(2) as usize / 4;
        let mut own = alloc::vec![0u64; room.max(1)];
        let mut needed = 0u32;
        let arguments = [
            call_.signed(0),
            own.as_mut_ptr() as u64,
            room as u64 * 8,
            &raw mut needed as u64,
            if call_.name.ends_with("Ex") {
                call_.argument(4) as u64
            } else {
                0
            },
        ];
        let result = call(call_.target, &arguments);
        let needed = (&raw const needed).read_volatile() as usize / 8;
        for (index, &one) in own.iter().take(needed.min(room)).enumerate() {
            write(call_.argument(1) + index as u32 * 4, one as u32);
        }
        give(call_.argument(3), needed as u32 * 4);
        result
    }
}

/// `CommandLineToArgvW(text, count)`. The list and its texts are a single block, which is freed with
/// `LocalFree`.
pub unsafe fn command_line(call_: &mut Call) -> u64 {
    unsafe {
        let result = call(call_.target, &[call_.signed(0), call_.signed(1)]);
        for (index, one) in addresses(result).into_iter().chain([0]).enumerate() {
            if result != 0 {
                write(result as u32 + index as u32 * 4, one);
            }
        }
        result
    }
}

/// `GetTokenInformation(token, class, buffer, size, needed)`. Many of its answers start with addresses of
/// what goes after.
pub unsafe fn token(call_: &mut Call) -> u64 {
    const USER: u32 = 1;
    const GROUPS: u32 = 2;
    const PRIVILEGES: u32 = 3;
    const OWNER: u32 = 4;
    const PRIMARY_GROUP: u32 = 5;
    const DEFAULT_DACL: u32 = 6;
    const RESTRICTED: u32 = 11;
    const LOGON: u32 = 28;
    const INTEGRITY: u32 = 25;
    const LINKED: u32 = 19;
    const INSUFFICIENT: u32 = 122;
    unsafe {
        let class = call_.argument(1);
        let (to, size) = (call_.argument(2), call_.argument(3));
        // How many addresses there are, and how many numbers go after each one.
        let has_attributes = match class {
            USER | GROUPS | RESTRICTED | LOGON | INTEGRITY => true,
            OWNER | PRIMARY_GROUP | DEFAULT_DACL | LINKED => false,
            _ => {
                let _ = PRIVILEGES;
                let rest = [0, 1, 2, 3, 4].map(|index| call_.signed(index));
                return call(call_.target, &rest);
            }
        };
        let mut needed = 0u32;
        let mut own = alloc::vec![0u64; 0x1000];
        let arguments = [
            call_.signed(0),
            class as u64,
            own.as_mut_ptr() as u64,
            own.len() as u64 * 8,
            &raw mut needed as u64,
        ];
        let result = call(call_.target, &arguments);
        if result as u32 == 0 {
            return 0;
        }
        let needed = (&raw const needed).read_volatile();
        let is_list = matches!(class, GROUPS | RESTRICTED | LOGON);
        let count = if is_list { own[0] as u32 } else { 1 };
        let start = is_list as usize;
        let words = 1 + has_attributes as usize;
        let header = (start + count as usize * words) as u32 * 4;
        let after = own.as_ptr() as u64 + (start + count as usize * words) as u64 * 8;
        let total = header + needed.saturating_sub((after - own.as_ptr() as u64) as u32);
        give(call_.argument(4), total);
        if size < total {
            return fail(INSUFFICIENT);
        }
        if is_list {
            write(to, count);
        }
        for index in 0..count as usize {
            let from = start + index * words;
            let at = to + (start + index * words) as u32 * 4;
            let address = own[from];
            // Those that are inside move with the rest.
            let end = own.as_ptr() as u64 + needed as u64;
            let moved = match (after..end).contains(&address) {
                true => to + header + (address - after) as u32,
                false => address as u32,
            };
            write(at, moved);
            if has_attributes {
                write(at + 4, own[from + 1] as u32);
            }
        }
        let rest = (total - header) as usize;
        ((to + header) as u64 as *mut u8).copy_from_nonoverlapping(after as *const u8, rest);
        1
    }
}

/// `GetObject(object, size, buffer)`: only a bitmap has addresses.
pub unsafe fn object(call_: &mut Call) -> u64 {
    const BITMAP: u32 = 7;
    unsafe {
        let (size, to) = (call_.argument(1), call_.argument(2));
        let kind = call(function("gdi32.dll", "GetObjectType"), &[call_.signed(0)]) as u32;
        let (Some(bitmap), Some(section)) = (layout("BITMAP"), layout("DIBSECTION")) else {
            return 0;
        };
        if kind != BITMAP {
            return call(
                call_.target,
                &[call_.signed(0), size as u64, call_.signed(2)],
            );
        }
        if to == 0 {
            return bitmap.size_32 as u64;
        }
        let which = match size as usize >= section.size_32 {
            true => section,
            false if size as usize >= bitmap.size_32 => bitmap,
            false => return 0,
        };
        let mut own = [0u64; 16];
        let arguments = [
            call_.signed(0),
            which.size_64 as u64,
            own.as_mut_ptr() as u64,
        ];
        let result = call(call_.target, &arguments) as usize;
        // One that is not a section only fills the first part.
        let filled = match result {
            0 => return 0,
            _ if result == section.size_64 => section,
            _ => bitmap,
        };
        convert::narrow(filled, own.as_ptr() as u64, to);
        filled.size_32 as u64
    }
}

// --- Names of the network ---

/// `hostent`, whose lists are of addresses: each thread has its own until the next call.
pub unsafe fn host(call_: &mut Call) -> u64 {
    unsafe {
        let arguments = [0, 1, 2].map(|index| match call_.name {
            "gethostbyname" if index > 0 => 0,
            _ => call_.signed(index),
        });
        let own = call(call_.target, &arguments) as *const u64;
        if own.is_null() {
            return 0;
        }
        let kind = *own.add(2) as u32;
        thread::forever([
            *own as u32,
            keep(addresses(*own.add(1))),
            kind,
            keep(addresses(*own.add(3))),
        ]) as u64
    }
}

/// `servent` and `protoent`: name, other names and a number, and the first one also a protocol. In 64 bits,
/// the protocol goes before the number.
pub unsafe fn service(call_: &mut Call) -> u64 {
    unsafe {
        let is_service = call_.name.starts_with("getserv");
        let arguments = [
            call_.signed(0),
            if is_service { call_.signed(1) } else { 0 },
        ];
        let own = call(call_.target, &arguments) as *const u64;
        if own.is_null() {
            return 0;
        }
        let names = keep(addresses(*own.add(1)));
        let (number, protocol) = match is_service {
            true => (*own.add(3) as u16, *own.add(2) as u32),
            false => (*own.add(2) as u16, 0),
        };
        thread::forever([*own as u32, names, number as u32, protocol]) as u64
    }
}

/// `getaddrinfo(name, service, hints, result)`. In both, an element has four numbers and then its size, a
/// name, an address and the next one. The program gets a copy, which says where the original one is.
pub unsafe fn address_info(call_: &mut Call) -> u64 {
    unsafe {
        let hints = call_.argument(2);
        let mut asked = [0u64; 6];
        let asked_at = match hints {
            0 => 0,
            _ => {
                let numbers = (asked.as_mut_ptr() as *mut [u32; 4], read::<[u32; 4]>(hints));
                numbers.0.write(numbers.1);
                asked.as_ptr() as u64
            }
        };
        let mut found = 0u64;
        let arguments = [
            call_.signed(0),
            call_.signed(1),
            asked_at,
            &raw mut found as u64,
        ];
        let result = call(call_.target, &arguments);
        let found = (&raw const found).read_volatile();
        let mut list = 0;
        let mut all = Vec::new();
        let mut one = found;
        while result as u32 == 0 && one != 0 {
            all.push(one);
            one = *((one + 40) as *const u64);
        }
        // From the last one, since each one says which is the next.
        for &one in all.iter().rev() {
            let numbers = *(one as *const [u32; 5]);
            let rest = *((one + 24) as *const [u64; 2]);
            let [flags, family, kind, protocol, size] = numbers;
            let (name, address) = (rest[0] as u32, rest[1] as u32);
            let new = [
                flags,
                family,
                kind,
                protocol,
                size,
                name,
                address,
                list,
                found as u32,
            ];
            list = thread::forever(new);
        }
        give(call_.argument(3), list);
        result
    }
}

/// `freeaddrinfo(list)`.
pub unsafe fn free_address_info(call_: &mut Call) -> u64 {
    unsafe {
        let mut one = call_.argument(0);
        if one == 0 {
            return 0;
        }
        call(call_.target, &[read::<u32>(one + 32) as u64]);
        while one != 0 {
            let next = read::<u32>(one + 28);
            drop(alloc::boxed::Box::from_raw(one as u64 as *mut [u32; 9]));
            one = next;
        }
        0
    }
}

/// `StartServiceCtrlDispatcher(table)`: names and functions, until an empty one.
pub unsafe fn services(call_: &mut Call) -> u64 {
    unsafe {
        let mut own = Vec::new();
        for at in (call_.argument(0)..).step_by(8) {
            let [name, start] = read::<[u32; 2]>(at);
            if start == 0 {
                break;
            }
            own.extend([name as u64, trampoline(start, "LPSERVICE_MAIN_FUNCTIONW")]);
        }
        own.extend([0, 0]);
        call(call_.target, &[own.as_ptr() as u64])
    }
}

/// `SetFileInformationByHandle(file, class, buffer, size)` and `NtSetInformationFile(file, status, buffer,
/// size, class)`. The new name of a file goes after a handle.
pub unsafe fn set_file(call_: &mut Call) -> u64 {
    /// `FileRenameInfo` and `FileRenameInfoEx`.
    const RENAMES: [u32; 2] = [3, 22];
    /// Those of renaming, and those of giving one more name.
    const NATIVE_RENAMES: [u32; 4] = [10, 11, 65, 72];
    unsafe {
        let is_native = !call_.name.starts_with("Set");
        let (buffer, size) = (call_.argument(2), call_.argument(3));
        let class = call_.argument(if is_native { 4 } else { 1 });
        let is_rename = match is_native {
            true => NATIVE_RENAMES.contains(&class),
            false => RENAMES.contains(&class),
        };
        let mut own = Vec::new();
        let (mut at, mut size) = (buffer as u64, size as usize);
        if is_rename && size >= 12 {
            let [flags, folder, length] = read::<[u32; 3]>(buffer);
            own = alloc::vec![0u64; (size + 8).div_ceil(8) + 1];
            own[0] = flags as u64;
            own[1] = folder as i32 as u64;
            own[2] = length as u64;
            at = own.as_mut_ptr() as u64;
            size += 8;
            let text = (buffer + 12) as u64 as *const u8;
            ((at + 20) as *mut u8).copy_from_nonoverlapping(text, size - 20);
        }
        let mut status = [0u64; 2];
        let status_at = status.as_mut_ptr() as u64;
        let (file, size) = (call_.signed(0), size as u64);
        let result = match is_native {
            true => call(call_.target, &[file, status_at, at, size, class as u64]),
            false => call(call_.target, &[file, class as u64, at, size]),
        };
        drop(own);
        if is_native && call_.argument(1) != 0 {
            let status = (&raw const status).read_volatile().map(|one| one as u32);
            write(call_.argument(1), status);
        }
        result
    }
}

/// `NtQueryInformationProcess(process, class, buffer, size, needed)`.
pub unsafe fn process_information(call_: &mut Call) -> u64 {
    const BASIC: u32 = 0;
    const WRONG_SIZE: u64 = 0xC000_0004;
    /// Those that are one address or one handle.
    const ONE: [u32; 4] = [7, 26, 30, 31];
    unsafe {
        let (class, to, size) = (call_.argument(1), call_.argument(2), call_.argument(3));
        let count = match class {
            BASIC => 6,
            _ if ONE.contains(&class) && class != 31 => 1,
            _ => {
                let all = [0, 1, 2, 3, 4].map(|index| call_.signed(index));
                return call(call_.target, &all);
            }
        };
        if size != count * 4 {
            return WRONG_SIZE;
        }
        let mut own = [0u64; 6];
        let arguments = [
            call_.signed(0),
            class as u64,
            own.as_mut_ptr() as u64,
            count as u64 * 8,
            0,
        ];
        let result = call(call_.target, &arguments);
        if (result as i32) >= 0 {
            if class == BASIC {
                // Its environment block is the one that it sees.
                let all = own.map(|one| one as u32);
                write(to, all);
                let peb = read::<u32>(thread::teb_32() + thread::teb::PEB);
                let is_self = all[4] == read::<u32>(thread::teb_32() + thread::teb::PROCESS);
                if is_self {
                    write(to + 4, peb);
                }
            } else {
                write(to, own[0] as u32);
            }
            give(call_.argument(4), size);
        }
        result
    }
}

/// Those whose answer has addresses inside that nobody has converted: it is better that the program knows
/// that it has nothing.
pub unsafe fn refuse(call_: &mut Call) -> u64 {
    const NOT_SUPPORTED: u32 = 50;
    // Those of the network return the error.
    match call_.name.starts_with("GetAdapters") || call_.name.starts_with("GetPerAdapter") {
        true => NOT_SUPPORTED as u64,
        false => fail(NOT_SUPPORTED),
    }
}

/// `NtQuerySystemInformation(class, buffer, size, needed)`: those that are the same in both.
pub unsafe fn system_information(call_: &mut Call) -> u64 {
    const WRONG_CLASS: u64 = 0xC000_0003;
    const WRONG_SIZE: u64 = 0xC000_0004;
    const BASIC: u32 = 0;
    const NATIVE_BASIC: u32 = 114;
    /// Processor, performance of each one, interrupts, clock, version of the code, firmware.
    const SAME: [u32; 9] = [1, 8, 23, 28, 35, 76, 90, 103, 138];
    unsafe {
        let (class, to, size) = (call_.argument(0), call_.argument(1), call_.argument(2));
        if SAME.contains(&class) {
            let all = [0, 1, 2, 3].map(|index| call_.signed(index));
            return call(call_.target, &all);
        }
        if class != BASIC && class != NATIVE_BASIC {
            return WRONG_CLASS;
        }
        if size != 44 {
            return WRONG_SIZE;
        }
        // Seven numbers, and then three addresses, which processors and how many.
        let mut own = [0u64; 8];
        let result = call(
            call_.target,
            &[class as u64, own.as_mut_ptr() as u64, 64, 0],
        );
        let numbers = own.as_ptr() as *const u32;
        for index in 0..7 {
            write(to + index * 4, numbers.add(index as usize).read_volatile());
        }
        let processors = (&raw const own[6]).read_volatile() as u32;
        let count = (&raw const own[7]).read_volatile() as u32;
        write(to + 28, [0x1_0000u32, 0x7FFE_FFFF, processors, count]);
        give(call_.argument(3), size);
        result
    }
}

/// `NtQueryInformationThread(thread, class, buffer, size, needed)`.
pub unsafe fn thread_information(call_: &mut Call) -> u64 {
    const WRONG_SIZE: u64 = 0xC000_0004;
    const BASIC: u32 = 0;
    const START: u32 = 9;
    unsafe {
        let (class, to, size) = (call_.argument(1), call_.argument(2), call_.argument(3));
        let (count, expected) = match class {
            BASIC => (6, 28),
            START => (1, 4),
            _ => {
                let all = [0, 1, 2, 3, 4].map(|index| call_.signed(index));
                return call(call_.target, &all);
            }
        };
        if size != expected {
            return WRONG_SIZE;
        }
        let mut own = [0u64; 6];
        let at = own.as_mut_ptr() as u64;
        let arguments = [call_.signed(0), class as u64, at, count * 8, 0];
        let result = call(call_.target, &arguments);
        let own = (&raw const own).read_volatile();
        if class == BASIC {
            // How it ended, its block, its process and itself, its processors and its priorities.
            let block = own[1] as u32 + comun::wow64::TEB_32 as u32;
            let (one, other) = (own[5] as u32, (own[5] >> 32) as u32);
            let all = [own[0], own[2], own[3], own[4]].map(|one| one as u32);
            write(to, [all[0], block, all[1], all[2], all[3], one, other]);
        } else {
            write(to, own[0] as u32);
        }
        give(call_.argument(4), size);
        result
    }
}

/// `GetQueuedCompletionStatus(port, count, key, overlapped, ms)`.
pub unsafe fn completion(call_: &mut Call) -> u64 {
    unsafe {
        let mut own = [0u64; 2];
        let at = own.as_mut_ptr() as u64;
        let (port, count, ms) = (call_.signed(0), call_.signed(1), call_.argument(4));
        let result = call(call_.target, &[port, count, at, at + 8, ms as u64]);
        let [key, overlapped] = (&raw const own).read_volatile();
        give(call_.argument(2), key as u32);
        give(call_.argument(3), convert::overlapped_back(overlapped));
        result
    }
}
