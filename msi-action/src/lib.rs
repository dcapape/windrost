//! The DLL that the packages of the test `msi_library.exe` bring: what the installer runs while it
//! installs them. Each function says what it sees in a file, or in a property.

#![allow(non_snake_case)]

use std::io::Write;

#[link(name = "msi", kind = "raw-dylib")]
unsafe extern "system" {
    fn MsiGetPropertyW(install: u32, name: *const u16, value: *mut u16, size: *mut u32) -> u32;
    fn MsiSetPropertyW(install: u32, name: *const u16, value: *const u16) -> u32;
    fn MsiGetActiveDatabase(install: u32) -> u32;
    fn MsiDatabaseOpenViewW(database: u32, query: *const u16, view: *mut u32) -> u32;
    fn MsiViewExecute(view: u32, record: u32) -> u32;
    fn MsiViewFetch(view: u32, record: *mut u32) -> u32;
    fn MsiRecordGetInteger(record: u32, field: u32) -> i32;
    fn MsiCreateRecord(count: u32) -> u32;
    fn MsiRecordSetStringW(record: u32, field: u32, value: *const u16) -> u32;
    fn MsiProcessMessage(install: u32, kind: i32, record: u32) -> i32;
    fn MsiGetMode(install: u32, mode: i32) -> i32;
    fn MsiGetTargetPathW(install: u32, folder: *const u16, path: *mut u16, size: *mut u32) -> u32;
    fn MsiCloseHandle(handle: u32) -> u32;
}

const SUCCESS: u32 = 0;
const FAILURE: u32 = 1603;
/// Where they write what they see.
const SEEN: &str = r"C:\Users\usuario\msi-action.txt";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn get(install: u32, name: &str) -> String {
    let (mut text, mut size) = ([0; 512], 512);
    // SAFETY: there is as much room as it says.
    unsafe { MsiGetPropertyW(install, wide(name).as_ptr(), text.as_mut_ptr(), &mut size) };
    String::from_utf16_lossy(&text[..(size as usize).min(511)])
}

fn say(line: &str) {
    let file = std::fs::File::options()
        .create(true)
        .append(true)
        .open(SEEN);
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{line}");
    }
}

/// Counts the files of the package, looks at where it goes, sends a message, and leaves the answer
/// in a property and the data for the next one.
#[unsafe(no_mangle)]
extern "system" fn Decide(install: u32) -> u32 {
    // SAFETY: the texts end in a null, and the places are from here.
    unsafe {
        let database = MsiGetActiveDatabase(install);
        let (mut view, mut row, mut count) = (0, 0, 0);
        let query = wide("SELECT `Sequence` FROM `File`");
        MsiDatabaseOpenViewW(database, query.as_ptr(), &mut view);
        MsiViewExecute(view, 0);
        while MsiViewFetch(view, &mut row) == SUCCESS {
            count += MsiRecordGetInteger(row, 1).signum();
            MsiCloseHandle(row);
        }
        let (mut path, mut size) = ([0; 260], 260);
        let folder = wide("APPFOLDER");
        MsiGetTargetPathW(install, folder.as_ptr(), path.as_mut_ptr(), &mut size);
        let path = String::from_utf16_lossy(&path[..size as usize]);
        const INFO: i32 = 0x0400_0000;
        let record = MsiCreateRecord(1);
        let text = wide("from the DLL of [ProductName]");
        MsiRecordSetStringW(record, 0, text.as_ptr());
        let answer = MsiProcessMessage(install, INFO, record);
        let data = wide(&format!("files={count};path={path};answer={answer}"));
        MsiSetPropertyW(install, wide("Write").as_ptr(), data.as_ptr());
        // The view and the record are left open, and the installer closes them.
        MsiSetPropertyW(install, wide("DECIDED").as_ptr(), wide("1").as_ptr());
    }
    SUCCESS
}

/// While the changes are made: it only knows what was left for it.
#[unsafe(no_mangle)]
extern "system" fn Write(install: u32) -> u32 {
    const SCHEDULED: i32 = 16;
    let (data, name) = (
        get(install, "CustomActionData"),
        get(install, "ProductName"),
    );
    // SAFETY: they are only numbers.
    let (is_scheduled, database) = unsafe {
        (
            MsiGetMode(install, SCHEDULED),
            MsiGetActiveDatabase(install),
        )
    };
    say(&format!(
        "write {data} name=[{name}] scheduled={is_scheduled} database={database}"
    ));
    SUCCESS
}

#[unsafe(no_mangle)]
extern "system" fn Undo(_: u32) -> u32 {
    say("undo");
    SUCCESS
}

#[unsafe(no_mangle)]
extern "system" fn Finish(_: u32) -> u32 {
    say("finish");
    SUCCESS
}

#[unsafe(no_mangle)]
extern "system" fn Fail(_: u32) -> u32 {
    say("fail");
    FAILURE
}

/// When the product is removed.
#[unsafe(no_mangle)]
extern "system" fn Leave(install: u32) -> u32 {
    let (remove, folder) = (get(install, "REMOVE"), get(install, "APPFOLDER"));
    say(&format!("leave remove={remove} folder={folder}"));
    SUCCESS
}
