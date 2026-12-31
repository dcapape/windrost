//! The list of windrost countries. Like that of the time zones, it comes from this Windows, in its
//! language, and is not stored in the repository. `comun/src/nation.rs` explains the format.

use crate::Result;
use comun::nation::KINDS;
use std::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn EnumSystemGeoNames(
        class: u32,
        callback: unsafe extern "system" fn(*const u16, *mut c_void) -> i32,
        names: *mut c_void,
    ) -> i32;
    fn GetGeoInfoEx(nation: *const u16, kind: u32, target: *mut u16, size: i32) -> i32;
}

unsafe extern "system" fn note(name: *const u16, names: *mut c_void) -> i32 {
    // SAFETY: it is the list of `list`, and Windows gives a text that ends in a null.
    let names = unsafe { &mut *names.cast::<Vec<Vec<u16>>>() };
    let units = (0..).map(|at| unsafe { *name.add(at) });
    names.push(units.take_while(|&unit| unit != 0).chain([0]).collect());
    1
}

/// Empty if it does not say it.
fn ask(nation: &[u16], kind: u32) -> String {
    let mut text = [0; 512];
    // SAFETY: the name ends in a null and the room is given.
    let size = unsafe { GetGeoInfoEx(nation.as_ptr(), kind, text.as_mut_ptr(), 512) };
    let text = &text[..(size - 1).max(0) as usize];
    String::from_utf16_lossy(text).replace(['\t', '\n', '\r'], " ")
}

pub fn list() -> Result<String> {
    const NATION: u32 = 16;
    const FIRST: u32 = 2;
    const FRIENDLY_NAME: usize = 6;
    let mut names: Vec<Vec<u16>> = Vec::new();
    // SAFETY: the list lasts for the whole call.
    if unsafe { EnumSystemGeoNames(NATION, note, (&raw mut names).cast()) } == 0 {
        return Err("Windows does not say which countries there are".into());
    }
    let mut lines = String::new();
    for name in names {
        let kinds = FIRST..FIRST + KINDS as u32;
        let fields: Vec<String> = kinds.map(|kind| ask(&name, kind)).collect();
        // Without a name there is nothing to show.
        if !fields[FRIENDLY_NAME].is_empty() {
            lines += &fields.join("\t");
            lines.push('\n');
        }
    }
    Ok(lines)
}
