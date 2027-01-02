//! Creates shortcuts, with the Windows object (`IShellLinkW`).

use ordenes::registry::wide;
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::null_mut;

type Object = *mut c_void;

#[repr(C)]
struct Id(u32, u16, u16, [u8; 8]);

/// The OLE ones only differ in the first number.
const fn id(number: u32) -> Id {
    Id(number, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46])
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: usize, how: u32) -> i32;
    fn CoCreateInstance(c: *const Id, o: usize, w: u32, id: *const Id, target: *mut Object) -> i32;
}

pub struct Link {
    pub target: String,
    pub arguments: String,
    pub description: String,
    pub folder: String,
    pub icon: Option<(String, i32)>,
    /// `SW_*`.
    pub show: i32,
}

/// Calls a function of an object by its position in the table.
macro_rules! call {
    ($object:expr, $index:expr $(, $kind:ty: $value:expr)*) => {{
        let table = *($object as *const *const usize);
        let function: unsafe extern "system" fn(Object $(, $kind)*) -> i32 =
            transmute(*table.add($index));
        check(function($object $(, $value)*))
    }};
}

fn check(status: i32) -> Result<(), i32> {
    if status < 0 { Err(status) } else { Ok(()) }
}

/// Saves it in `path`. On failure, returns the `HRESULT`.
pub fn save(link: &Link, path: &str) -> Result<(), i32> {
    const CLASS: Id = id(0x2_1401);
    const LINK: Id = id(0x2_14F9);
    const FILE: Id = id(0x10B);
    const IN_PROCESS: u32 = 1;
    const APARTMENT: u32 = 2;
    let (mut object, mut file) = (null_mut(), null_mut());
    // SAFETY: the positions and types are those of `IShellLinkW` and `IPersistFile`, and the texts
    // end in a null and last as long as each call.
    unsafe {
        // If it was already there, nothing happens.
        CoInitializeEx(0, APARTMENT);
        check(CoCreateInstance(&CLASS, 0, IN_PROCESS, &LINK, &mut object))?;
        let result = (|| {
            call!(object, 20, *const u16: wide(&link.target).as_ptr())?;
            call!(object, 7, *const u16: wide(&link.description).as_ptr())?;
            call!(object, 9, *const u16: wide(&link.folder).as_ptr())?;
            call!(object, 11, *const u16: wide(&link.arguments).as_ptr())?;
            call!(object, 15, i32: link.show)?;
            if let Some((icon, index)) = &link.icon {
                call!(object, 17, *const u16: wide(icon).as_ptr(), i32: *index)?;
            }
            call!(object, 0, *const Id: &FILE, *mut Object: &mut file)?;
            let saved = call!(file, 6, *const u16: wide(path).as_ptr(), i32: 1);
            let _ = call!(file, 2);
            saved
        })();
        let _ = call!(object, 2);
        result
    }
}
