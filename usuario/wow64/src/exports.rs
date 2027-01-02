//! What 32-bit code sees of the DLLs of windrost without asking for it: the list of modules of the process
//! and the table of functions of each one, which some programs walk by themselves.
//!
//! The header of a 64-bit DLL is not the one they expect, but where a 32-bit one has its first directory,
//! that of the functions, this one has the sizes of the heap of a program, which are nothing in a DLL. So
//! there goes one whose functions are found when they are called.

use crate::gateway::{Call, to_own};
use crate::{call, kernel32, low, own, read, thread, write};
use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, memory};
use comun::user::Lock;

/// `IMAGE_EXPORT_DIRECTORY`.
mod directory {
    pub const SIZE: usize = 40;
    pub const ORDINAL_BASE: u32 = 16;
    pub const FUNCTION_COUNT: u32 = 20;
    pub const NAME_COUNT: u32 = 24;
    pub const FUNCTIONS: u32 = 28;
    pub const NAMES: u32 = 32;
    pub const ORDINALS: u32 = 36;
}

/// Of the header, from the signature.
mod header {
    pub const START: u32 = 0x3C;
    pub const MAGIC: u32 = 24;
    pub const MAGIC_64: u16 = 0x20B;
    pub const ENTRY: u32 = 40;
    pub const IMAGE_SIZE: u32 = 80;
    /// How many directories there are, and the first one, in 32 bits.
    pub const COUNT_32: u32 = 116;
    pub const EXPORTS_32: u32 = 120;
    pub const EXPORTS: u32 = 136;
}

/// Those that already have it.
static DONE: Lock<BTreeSet<u32>> = Lock::new(BTreeSet::new());

/// The code that finds the function whose module and name are on the stack, and goes to it.
fn finder() -> u32 {
    static CODE: Lock<u32> = Lock::new(0);
    let mut code = CODE.lock();
    if *code == 0 {
        let get = crate::function("kernel32.dll", "GetProcAddress");
        let gate = own::find("GetProcAddress").map_or(0, |(function, places)| {
            to_own(get, "GetProcAddress", function, places)
        });
        // push ecx; push [esp + 8]; push [esp + 8]; mov eax, gate; call eax; pop ecx; add esp, 8; jmp eax
        let mut all = alloc::vec![0x51, 0xFF, 0x74, 0x24, 0x08, 0xFF, 0x74, 0x24, 0x08, 0xB8];
        all.extend(gate.to_le_bytes());
        all.extend([0xFF, 0xD0, 0x59, 0x83, 0xC4, 0x08, 0xFF, 0xE0]);
        *code = crate::gateway::piece(&all);
    }
    *code
}

fn protect(at: u32, size: u32, protection: u32) -> u32 {
    let mut old = 0u32;
    // SAFETY: the pointer is valid during the call.
    unsafe {
        kernel32(
            "VirtualProtect",
            &[
                at as u64,
                size as u64,
                protection as u64,
                &raw mut old as u64,
            ],
        );
        (&raw const old).read_volatile()
    }
}

/// Prepares the table of a module.
pub unsafe fn prepare(base: u32) {
    // push name; push module; jmp finder
    const PIECE: usize = 16;
    if base == 0 || base & 0xFFFF != 0 || !DONE.lock().insert(base) {
        return;
    }
    unsafe {
        let start = base + read::<u32>(base + header::START);
        if read::<u16>(start + header::MAGIC) != header::MAGIC_64 {
            return;
        }
        let from = match read::<u32>(start + header::EXPORTS) {
            0 => return,
            offset => base + offset,
        };
        let field = |at: u32| read::<u32>(from + at);
        let (count, names) = (
            field(directory::FUNCTION_COUNT),
            field(directory::NAME_COUNT),
        );
        // The ones without a name go by their number.
        let first = field(directory::ORDINAL_BASE);
        let mut wanted: Vec<u32> = (0..count).map(|index| first + index).collect();
        for index in 0..names {
            let name = base + read::<u32>(base + field(directory::NAMES) + index * 4);
            let place = read::<u16>(base + field(directory::ORDINALS) + index * 2);
            if let Some(one) = wanted.get_mut(place as usize) {
                *one = name;
            }
        }

        let code = kernel32(
            "VirtualAlloc",
            &[
                0,
                (wanted.len() * PIECE) as u64,
                (memory::RESERVE | memory::COMMIT) as u64,
                memory::EXECUTE_READ_WRITE as u64,
            ],
        ) as u32;
        if code == 0 {
            return;
        }
        let finder = finder();
        let mut functions = Vec::with_capacity(wanted.len());
        for (index, name) in wanted.into_iter().enumerate() {
            let own = read::<u32>(base + field(directory::FUNCTIONS) + index as u32 * 4);
            let at = code + (index * PIECE) as u32;
            write(at, 0x68u8);
            write(at + 1, name);
            write(at + 5, 0x68u8);
            write(at + 6, base);
            write(at + 10, 0xE9u8);
            write(at + 11, finder.wrapping_sub(at + 15));
            // It can be before the module: in 32 bits it goes around.
            functions.push(match own {
                0 => 0,
                _ => at.wrapping_sub(base),
            });
        }
        let table: &'static mut [u8; directory::SIZE] =
            alloc::boxed::Box::leak(alloc::boxed::Box::new([0; directory::SIZE]));
        let table = low(table.as_mut_ptr() as u64);
        (table as u64 as *mut u8)
            .copy_from_nonoverlapping(from as u64 as *const u8, directory::SIZE);
        let functions = low(functions.leak().as_ptr() as u64);
        write(table + directory::FUNCTIONS, functions.wrapping_sub(base));

        let at = start + header::COUNT_32;
        let old = protect(at, 12, memory::READ_WRITE);
        write(at, 1u32);
        write(start + header::EXPORTS_32, table.wrapping_sub(base));
        write(start + header::EXPORTS_32 + 4, directory::SIZE as u32);
        protect(at, 12, old);
    }
}

/// `GetModuleHandle(name)` and the `LoadLibrary` ones.
pub unsafe fn module(call_: &mut Call) -> u64 {
    unsafe {
        let arguments = [0, 1, 2].map(|index| match index {
            _ if call_.name.contains("Ex") || index == 0 => call_.signed(index),
            _ => 0,
        });
        let count = if call_.name.contains("Ex") { 3 } else { 1 };
        let found = call(call_.target, &arguments[..count]);
        if found != 0 && found & 0xFFFF == 0 {
            prepare(low(found));
        }
        found
    }
}

/// The modules there are when the program starts, for those who walk the list.
pub unsafe fn start() {
    /// The ones that are looked for there.
    const PREPARED: [&str; 4] = ["ntdll.dll", "kernel32.dll", "kernelbase.dll", "user32.dll"];
    /// `LDR_DATA_TABLE_ENTRY`: the three links, the module and its names.
    const ENTRY: usize = 0x80 / 4;
    const LISTS: u32 = 0x0C;
    unsafe {
        let peb = read::<u32>(thread::teb_32() + thread::teb::PEB);
        let data = read::<u32>(peb + 0x0C);
        let mut all = alloc::vec![0u64; 256];
        let mut needed = 0u32;
        kernel32(
            "K32EnumProcessModules",
            &[
                CURRENT_PROCESS,
                all.as_mut_ptr() as u64,
                all.len() as u64 * 8,
                &raw mut needed as u64,
            ],
        );
        let count = (&raw const needed).read_volatile() as usize / 8;
        for base in all.into_iter().take(count) {
            let mut path = alloc::vec![0u16; 300];
            let length = kernel32(
                "GetModuleFileNameW",
                &[base, path.as_mut_ptr() as u64, path.len() as u64],
            ) as usize;
            path.truncate(length + 1);
            let path: &'static [u16] = path.leak();
            let name = path
                .iter()
                .rposition(|&unit| unit == b'\\' as u16)
                .map_or(0, |at| at + 1);
            let base = low(base);
            let header = base + read::<u32>(base + header::START);
            let entry: &'static mut [u32; ENTRY] = alloc::boxed::Box::leak(Default::default());
            entry[6] = base;
            entry[7] = match read::<u32>(header + header::ENTRY) {
                0 => 0,
                offset => base + offset,
            };
            entry[8] = read(header + header::IMAGE_SIZE);
            for (place, from) in [(9, 0), (11, name)] {
                let bytes = (length - from) as u32 * 2;
                entry[place] = bytes | (bytes + 2) << 16;
                entry[place + 1] = low(path[from..].as_ptr() as u64);
            }
            // It stays as long as the process does.
            entry[14] = 0xFFFF;
            let entry = low(entry.as_ptr() as u64);
            for index in 0..3 {
                let (head, link) = (data + LISTS + index * 8, entry + index * 8);
                let last = read::<u32>(head + 4);
                write(link, head);
                write(link + 4, last);
                write(last, link);
                write(head + 4, link);
            }
            let own = alloc::string::String::from_utf16_lossy(&path[name..length]);
            if PREPARED.iter().any(|one| own.eq_ignore_ascii_case(one)) {
                prepare(base);
            }
        }
    }
}
