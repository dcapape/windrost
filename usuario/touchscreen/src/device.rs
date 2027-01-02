//! The HID devices that the kernel offers to programs, and which of them are touch screens.

use comun::usb::hid as code;
use ordenes::line::wide;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;
use touch::screen::{Report, Screen};
use usb::hid::{self, Kind};

type Guid = [u8; 16];

#[link(name = "hid", kind = "raw-dylib")]
unsafe extern "system" {
    fn HidD_GetHidGuid(target: *mut Guid);
}

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(
        size: *mut u32,
        class: *const Guid,
        device: *const u16,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        class: *const Guid,
        device: *const u16,
        target: *mut u16,
        size: u32,
        flags: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        device: *mut std::ffi::c_void,
        code: u32,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut std::ffi::c_void,
    ) -> i32;
}

/// The paths of all the HID ones that there are now.
pub fn all() -> Vec<String> {
    let (mut class, none) = (Guid::default(), wide(""));
    let mut size = 0;
    // SAFETY: the size is that of the buffer. If one is plugged in between both calls, the second one
    // fails, and the next time it is seen.
    let list = unsafe {
        HidD_GetHidGuid(&mut class);
        if CM_Get_Device_Interface_List_SizeW(&mut size, &class, none.as_ptr(), 0) != 0 {
            return Vec::new();
        }
        let mut list = vec![0; size as usize];
        if CM_Get_Device_Interface_ListW(&class, none.as_ptr(), list.as_mut_ptr(), size, 0) != 0 {
            return Vec::new();
        }
        list
    };
    let paths = list.split(|unit| *unit == 0).filter(|one| !one.is_empty());
    paths.map(String::from_utf16_lossy).collect()
}

pub struct Device {
    file: File,
    pub screen: Screen,
    /// How much the longest report takes up.
    size: usize,
}

fn ask(file: &File, code: u32, input: &[u8], output: &mut [u8]) -> Option<usize> {
    let mut size = 0;
    // SAFETY: the sizes are those of the buffers.
    let is_done = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            code,
            input.as_ptr(),
            input.len() as u32,
            output.as_mut_ptr(),
            output.len() as u32,
            &mut size,
            null_mut(),
        )
    };
    (is_done != 0).then_some(size as usize)
}

/// Which of the collections of the device it is, and what the device says of all of them.
fn describe(file: &File) -> Option<(usize, Vec<hid::Device>)> {
    const HEAD: usize = code::MARK.len() + 8;
    let mut about = [0; 12];
    ask(file, code::INFORMATION, &[], &mut about)?;
    let size = u32::from_le_bytes(*about.first_chunk()?) as usize;
    let mut data = vec![0; size.min(1 << 17)];
    let size = ask(file, code::DESCRIPTOR, &[], &mut data)?;
    let data = data.get(..size)?.strip_prefix(&code::MARK)?;
    let which = u32::from_le_bytes(*data.first_chunk()?) as usize;
    Some((which, hid::parse(data.get(HEAD - code::MARK.len()..)?)?))
}

impl Device {
    /// Opens it and leaves it ready, if it is a touch screen.
    pub fn open(path: &str) -> Option<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path).ok()?;
        let (which, all) = describe(&file)?;
        let screen = Screen::find(&all, which)?;
        let size = all.get(which)?.length(Kind::Input);
        // Those that do not want to be asked refuse, and work anyway.
        if let Some(mut question) = screen.question.clone() {
            let number: Report = question.clone();
            _ = ask(&file, code::FEATURE, &number, &mut question);
        }
        if let Some(order) = &screen.order {
            _ = ask(&file, code::SET_FEATURE, order, &mut []);
        }
        Some(Self { file, screen, size })
    }

    /// Waits for the next report. `None` if it is no longer there.
    pub fn next(&mut self) -> Option<Vec<u8>> {
        let mut report = vec![0; self.size];
        let size = self.file.read(&mut report).ok().filter(|size| *size > 0)?;
        report.truncate(size);
        Some(report)
    }
}
