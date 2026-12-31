//! The files with the tables of the code pages and of capital letters. Windows has them on the disk;
//! here they are made when someone asks for them, with what the conversion functions know.

use crate::strings::{lower, upper};
use crate::syscalls::{NtClose, NtCreateSection, NtMapViewOfSection, NtUnmapViewOfSection};
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, Status, memory};
use core::ptr;

const CASES: u32 = 10;
const CODE_PAGE: u32 = 11;
const UTF8: u32 = 65001;
/// What stands for a character that is not in the page.
const DEFAULT: u8 = b'?';
const REPLACEMENT: u16 = 0xFFFD;

/// `CPINFO`
#[repr(C)]
#[derive(Default)]
struct PageInformation {
    longest: u32,
    default: [u8; 2],
    lead: [u8; 12],
}

/// Where the list of each 256 characters is, then where each group of 16 is, and then how far each
/// character is from the other case. What is the same is written only once.
fn case_table(change: fn(u16) -> u16) -> Vec<u16> {
    const FIRST: usize = 0x100;
    let mut table = alloc::vec![0; FIRST];
    let mut groups: Vec<([u16; 16], u16)> = Vec::new();
    let mut lists: Vec<([u16; 16], u16)> = Vec::new();
    let place = |known: &mut Vec<([u16; 16], u16)>, table: &mut Vec<u16>, new: [u16; 16]| {
        if let Some(&(_, at)) = known.iter().find(|(one, _)| *one == new) {
            return at;
        }
        let at = table.len() as u16;
        table.extend(new);
        known.push((new, at));
        at
    };
    for high in 0..0x100_u16 {
        let list = core::array::from_fn(|middle| {
            let group = core::array::from_fn(|low| {
                let unit = high << 8 | (middle as u16) << 4 | low as u16;
                change(unit).wrapping_sub(unit)
            });
            place(&mut groups, &mut table, group)
        });
        table[high as usize] = place(&mut lists, &mut table, list);
    }
    table
}

/// `L_INTL.NLS`: a mark, how much there is up to the second table, and the two.
fn cases() -> Vec<u16> {
    let (capitals, small) = (case_table(upper), case_table(lower));
    let mut file = alloc::vec![1, capitals.len() as u16 + 1];
    file.extend(capitals);
    // Before each table goes its size.
    file.push(small.len() as u16 + 1);
    file.extend(small);
    file
}

/// `C_….NLS`.
fn code_page(page: u32) -> Option<Vec<u16>> {
    const HEADER: u16 = 13;
    let ask = kernel32!("GetCPInfo" as fn(u32, *mut PageInformation) -> i32);
    let to_wide =
        kernel32!("MultiByteToWideChar" as fn(u32, u32, *const u8, i32, *mut u16, i32) -> i32);
    let to_bytes = kernel32!(
        "WideCharToMultiByte" as fn(u32, u32, *const u16, i32, *mut u8, i32, u64, u64) -> i32
    );
    let mut information = PageInformation::default();
    // SAFETY: the pointer is valid during the call.
    if unsafe { ask(page, &mut information) } == 0 || !matches!(information.longest, 1 | 2) {
        return (page == UTF8).then(|| {
            let mut file = alloc::vec![0; HEADER as usize];
            let start = [
                HEADER,
                UTF8 as u16,
                4,
                DEFAULT as u16,
                REPLACEMENT,
                DEFAULT as u16,
            ];
            file[..6].copy_from_slice(&start);
            file[6] = DEFAULT as u16;
            file
        });
    }
    let decode = |bytes: &[u8]| {
        let mut units = [0_u16; 2];
        // SAFETY: the sizes are those of the texts.
        let count = unsafe {
            let size = bytes.len() as i32;
            to_wide(page, 0, bytes.as_ptr(), size, units.as_mut_ptr(), 2)
        };
        if count == 1 { units[0] } else { REPLACEMENT }
    };
    let is_double = information.longest == 2;
    let pairs = information.lead.as_chunks::<2>().0;
    let ranges: Vec<[u8; 2]> = pairs
        .iter()
        .copied()
        .take_while(|one| one[0] != 0)
        .collect();
    let is_lead = |byte: u8| ranges.iter().any(|&[from, to]| (from..=to).contains(&byte));
    let default = DEFAULT as u16;
    let mut file = alloc::vec![
        HEADER,
        page as u16,
        information.longest as u16,
        default,
        REPLACEMENT,
        default,
        default,
    ];
    let lead = information.lead.as_chunks().0.iter();
    file.extend(lead.map(|&pair| u16::from_le_bytes(pair)));

    // The table from bytes, whose size goes before it.
    let mut table: Vec<u16> = (0..=u8::MAX)
        .map(|byte| if is_lead(byte) { 0 } else { decode(&[byte]) })
        .collect();
    // There is no table of drawings.
    table.push(0);
    table.push(ranges.len() as u16);
    if is_double {
        let mut offsets = alloc::vec![0_u16; 0x100];
        for first in (0..=u8::MAX).filter(|&byte| is_lead(byte)) {
            offsets[first as usize] = offsets.len() as u16;
            offsets.extend((0..=u8::MAX).map(|second| decode(&[first, second])));
        }
        table.extend(offsets);
    }
    file.push(table.len() as u16 + 1);
    file.extend(table);
    // It says whether the other table has two bytes for each character.
    file.push(is_double as u16);

    let encode = |unit: u16| {
        let mut bytes = [0_u8; 2];
        // SAFETY: likewise.
        let count = unsafe { to_bytes(page, 0, &unit, 1, bytes.as_mut_ptr(), 2, 0, 0) };
        match count {
            1 => bytes[0] as u16,
            2 => u16::from_be_bytes(bytes),
            _ => DEFAULT as u16,
        }
    };
    if is_double {
        file.extend((0..=u16::MAX).map(encode));
    } else {
        let units: Vec<u8> = (0..=u16::MAX).map(|unit| encode(unit) as u8).collect();
        let pairs = units.as_chunks().0.iter();
        file.extend(pairs.map(|&pair| u16::from_le_bytes(pair)));
    }
    Some(file)
}

unsafe fn map_view(section: u64, protection: u32) -> (Status, u64, u64) {
    const DO_NOT_INHERIT: u32 = 2;
    let (mut base, mut size) = (0, 0);
    let status = unsafe {
        NtMapViewOfSection(
            section,
            CURRENT_PROCESS,
            &mut base,
            0,
            0,
            ptr::null_mut(),
            &mut size,
            DO_NOT_INHERIT,
            0,
            protection,
        )
    };
    (status, base, size)
}

/// A view that whoever asks for it can remove, as in Windows.
unsafe fn show(file: &[u16], target: *mut u64, size: *mut u64) -> Status {
    const ACCESS: u32 = 0xF_001F;
    const COMMIT: u32 = 0x800_0000;
    let bytes = size_of_val(file) as i64;
    let mut section = 0;
    unsafe {
        let status = NtCreateSection(
            &mut section,
            ACCESS,
            ptr::null(),
            &bytes,
            memory::READ_WRITE,
            COMMIT,
            0,
        );
        if !status.is_success() {
            return status;
        }
        let (mut status, writable, _) = map_view(section, memory::READ_WRITE);
        if status.is_success() {
            (writable as *mut u16).copy_from_nonoverlapping(file.as_ptr(), file.len());
            NtUnmapViewOfSection(CURRENT_PROCESS, writable);
            (status, *target, *size) = map_view(section, memory::READ_ONLY);
        }
        NtClose(section);
        status
    }
}

/// The table of a code page or that of capital letters. The others have forms that nobody has
/// described.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtGetNlsSectionPtr(
    kind: u32,
    page: u32,
    _context: u64,
    target: *mut u64,
    size: *mut u64,
) -> Status {
    let file = match kind {
        CASES if page != 0 => return Status::UNSUCCESSFUL,
        CASES => cases(),
        CODE_PAGE => match code_page(page) {
            Some(file) => file,
            None => return Status::OBJECT_NAME_NOT_FOUND,
        },
        _ => return Status::NOT_SUPPORTED,
    };
    unsafe { show(&file, target, size) }
}
