//! Dialogs that are described with a structure that has lists of others inside: property sheets and
//! `TaskDialogIndirect`.

use crate::convert::{is_address, narrow, widen};
use crate::gateway::{Call, behind};
use crate::signatures::{Layout, layout};
use crate::{NtReadVirtualMemory, call, low, read};
use alloc::vec::Vec;
use comun::nt::CURRENT_PROCESS;

/// `PROPSHEETHEADER`.
mod sheet {
    pub const FLAGS: u32 = 4;
    pub const COUNT: u32 = 24;
    pub const PAGES: u32 = 32;
    /// Where the pages are in 64 bits.
    pub const PAGES_64: usize = 56 / 8;
    /// `PSH_PROPSHEETPAGE`: they come whole.
    pub const AS_DATA: u32 = 8;
}

/// A page in its 64-bit layout. Some have data of the program at the end, which only it looks at.
unsafe fn page(layout: &Layout, from: u32) -> Vec<u64> {
    let mut all = alloc::vec![0u64; layout.size_64.div_ceil(8)];
    let size = unsafe { read::<u32>(from) } as usize;
    let mut whole = alloc::vec![0u32; layout.size_32.div_ceil(4)];
    let at = low(whole.as_mut_ptr() as u64);
    unsafe {
        (at as u64 as *mut u8)
            .copy_from_nonoverlapping(from as u64 as *const u8, size.min(layout.size_32));
        (at as u64 as *mut u32).write_volatile(size.min(layout.size_32) as u32);
        let to = all.as_mut_ptr() as u64;
        widen(layout, at, to);
        // One from before is shorter, and the next one starts where it says that it ends.
        all.truncate((to as *const u32).read_volatile() as usize / 8);
    }
    all
}

fn names(is_narrow: bool) -> (&'static str, &'static str) {
    match is_narrow {
        true => ("PROPSHEETHEADERA_V2", "PROPSHEETPAGEA"),
        false => ("PROPSHEETHEADERW_V2", "PROPSHEETPAGEW"),
    }
}

/// `CreatePropertySheetPage(page)`.
pub unsafe fn create_page(call_: &mut Call) -> u64 {
    let (_, name) = names(call_.name.ends_with('A'));
    let given = call_.argument(0);
    unsafe {
        match layout(name) {
            Some(layout) if is_address(given) => {
                let own = page(layout, given);
                call(call_.target, &[own.as_ptr() as u64])
            }
            _ => call(call_.target, &[0]),
        }
    }
}

/// `PropertySheet(sheet)`.
pub unsafe fn show_sheet(call_: &mut Call) -> u64 {
    let (name, page_name) = names(call_.name.ends_with('A'));
    let given = call_.argument(0);
    unsafe {
        let (Some(layout), Some(page_layout)) = (layout(name), layout(page_name)) else {
            return 0;
        };
        if !is_address(given) {
            return call(call_.target, &[0]);
        }
        let mut own = alloc::vec![0u64; layout.size_64.div_ceil(8)];
        widen(layout, given, own.as_mut_ptr() as u64);
        let count: u32 = read(given + sheet::COUNT);
        let mut from: u32 = read(given + sheet::PAGES);
        let mut pages: Vec<u64> = Vec::new();
        if is_address(from) {
            let as_data = read::<u32>(given + sheet::FLAGS) & sheet::AS_DATA != 0;
            for _ in 0..count {
                if as_data {
                    pages.extend(page(page_layout, from));
                    from += read::<u32>(from);
                } else {
                    pages.push(read::<i32>(from) as u64);
                    from += 4;
                }
            }
            own[sheet::PAGES_64] = pages.as_ptr() as u64;
        }
        call(call_.target, &[own.as_ptr() as u64])
    }
}

/// What the dialog of a page receives when it starts is the page itself. Any other dialog, what its program
/// has given, which only it knows: it is a page if it has that procedure in its place.
pub unsafe fn as_page(procedure: u32, given: u64) -> Option<u32> {
    const WORDS: usize = 13;
    const PROCEDURE: usize = 5;
    let layout = layout("PROPSHEETPAGEW")?;
    let mut all = [0u64; WORDS];
    let mut count = 0u64;
    let status = unsafe {
        NtReadVirtualMemory(
            CURRENT_PROCESS,
            given,
            all.as_mut_ptr() as u64,
            size_of_val(&all) as u64,
            &mut count,
        )
    };
    let all = core::hint::black_box(&all);
    if !status.is_success() || behind(all[PROCEDURE]) != Some(procedure) {
        return None;
    }
    // Some keep the address: there are as many as pages.
    let own = alloc::vec![0u32; layout.size_32.div_ceil(4)].leak();
    own[0] = layout.size_32 as u32;
    let at = low(own.as_mut_ptr() as u64);
    unsafe { narrow(layout, given, at) };
    Some(at)
}

/// `TaskDialogIndirect(config, button, radio, checked)`.
pub unsafe fn task_dialog(call_: &mut Call) -> u64 {
    let given = call_.argument(0);
    let rest = [1, 2, 3].map(|index| call_.signed(index));
    unsafe {
        let Some(own) = task_config(given) else {
            return call(call_.target, &[0, rest[0], rest[1], rest[2]]);
        };
        call(call_.target, &[own.at(), rest[0], rest[1], rest[2]])
    }
}

/// `TASKDIALOGCONFIG`, with its two lists of buttons.
pub struct Config {
    all: Vec<u64>,
    _lists: [Vec<u8>; 2],
}

impl Config {
    pub fn at(&self) -> u64 {
        self.all.as_ptr() as u64
    }
}

pub unsafe fn task_config(given: u32) -> Option<Config> {
    /// How many there are and where, in each layout.
    const LISTS: [(u32, u32, usize); 2] = [(36, 40, 64), (48, 52, 80)];
    let layout = layout("TASKDIALOGCONFIG")?;
    if !is_address(given) {
        return None;
    }
    unsafe {
        let mut all = alloc::vec![0u64; layout.size_64.div_ceil(8)];
        widen(layout, given, all.as_mut_ptr() as u64);
        let lists = LISTS.map(|(count_at, at, _)| {
            let (count, from): (u32, u32) = (read(given + count_at), read(given + at));
            let mut list = Vec::new();
            if is_address(from) {
                // The number and the text of each one, without gaps.
                for index in 0..count {
                    let [id, text]: [i32; 2] = read(from + index * 8);
                    list.extend(id.to_le_bytes());
                    list.extend((text as i64).to_le_bytes());
                }
            }
            list
        });
        for (list, (_, _, to)) in lists.iter().zip(LISTS) {
            if !list.is_empty() {
                all[to / 8] = list.as_ptr() as u64;
            }
        }
        Some(Config { all, _lists: lists })
    }
}
