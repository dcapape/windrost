//! Test of the programs that talk to a device on their own, with `hid` and `winusb`. The devices are
//! those that `.github/usb_devices.py` pretends to be, so it only makes sense with them.

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

const ACCESS_DENIED: i32 = 5;
const GEN_FAILURE: i32 = 31;
const IO_PENDING: i32 = 997;
const ABORTED: i32 = 995;
const TIMED_OUT: i32 = 121;
const NOT_CONNECTED: i32 = 1167;
const INVALID_USER_BUFFER: i32 = 1784;
const DONE: i32 = 0x0011_0000;
const OTHER_REPORT: i32 = 0xC011_000A_u32 as i32;
const USAGE_NOT_FOUND: i32 = 0xC011_0004_u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Default, Debug)]
struct Guid(u32, u16, u16, [u8; 8]);

const LOOP: Guid = Guid(
    0x6D1F_1C0E,
    0x52A7,
    0x4F0F,
    [0x9F, 0x4E, 0x0A, 0x4B, 0x1C, 0x2D, 0x3E, 0x4F],
);
const BOTH: Guid = Guid(
    0x0F7A_6C52,
    0x93D1,
    0x4B6E,
    [0x8A, 0x55, 0x7C, 0x1D, 0x2E, 0x3F, 0x4A, 0x5B],
);

#[repr(C)]
struct Info {
    size: u32,
    class: Guid,
    number: u32,
    reserved: usize,
}

#[repr(C)]
struct Interface {
    size: u32,
    class: Guid,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
#[derive(Default)]
struct Overlapped {
    internal: usize,
    high: usize,
    offset: u64,
    event: usize,
}

#[repr(C)]
#[derive(Default, Debug)]
struct Attributes {
    size: u32,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
#[derive(Default, Debug)]
struct Caps {
    usage: u16,
    page: u16,
    lengths: [u16; 3],
    reserved: [u16; 17],
    collections: u16,
    counts: [[u16; 3]; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct ValueCaps {
    page: u16,
    report: u8,
    is_alias: u8,
    flags: u16,
    collection: u16,
    collection_usage: u16,
    collection_page: u16,
    is_range: u8,
    is_string_range: u8,
    is_designator_range: u8,
    is_absolute: u8,
    has_null: u8,
    reserved: u8,
    bits: u16,
    count: u16,
    others: [u16; 5],
    exponent: u32,
    unit: u32,
    logical: [i32; 2],
    physical: [i32; 2],
    usage: u16,
    usage_last: u16,
    rest: [u16; 6],
}

#[repr(C)]
#[derive(Default, Debug, PartialEq)]
struct Pipe {
    kind: i32,
    address: u8,
    packet: u16,
    interval: u8,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: usize,
        how: u32,
        flags: u32,
        like: usize,
    ) -> isize;
    fn ReadFile(
        file: isize,
        target: *mut u8,
        size: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WriteFile(
        file: isize,
        data: *const u8,
        size: u32,
        written: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn CloseHandle(handle: isize) -> i32;
    fn CreateEventW(security: usize, manual: i32, set: i32, name: usize) -> usize;
    fn GetOverlappedResult(
        file: isize,
        overlapped: *mut Overlapped,
        moved: *mut u32,
        wait: i32,
    ) -> i32;
    fn CancelIoEx(file: isize, overlapped: *mut Overlapped) -> i32;
}

#[link(name = "setupapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetupDiGetClassDevsW(class: *const Guid, from: usize, window: usize, flags: u32) -> isize;
    fn SetupDiDestroyDeviceInfoList(list: isize) -> i32;
    fn SetupDiEnumDeviceInterfaces(
        list: isize,
        info: *const Info,
        class: *const Guid,
        at: u32,
        target: *mut Interface,
    ) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(
        list: isize,
        from: *const Interface,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
        info: *mut Info,
    ) -> i32;
    fn SetupDiGetDeviceInstanceIdW(
        list: isize,
        info: *const Info,
        target: *mut u16,
        size: u32,
        needed: *mut u32,
    ) -> i32;
}

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(
        size: *mut u32,
        class: *const Guid,
        device: usize,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        class: *const Guid,
        device: usize,
        target: *mut u16,
        size: u32,
        flags: u32,
    ) -> u32;
}

#[link(name = "hid", kind = "raw-dylib")]
unsafe extern "system" {
    fn HidD_GetHidGuid(target: *mut Guid);
    fn HidD_GetAttributes(device: isize, target: *mut Attributes) -> i32;
    fn HidD_GetPreparsedData(device: isize, target: *mut *mut c_void) -> i32;
    fn HidD_FreePreparsedData(data: *mut c_void) -> i32;
    fn HidD_GetProductString(device: isize, target: *mut u16, size: u32) -> i32;
    fn HidD_GetManufacturerString(device: isize, target: *mut u16, size: u32) -> i32;
    fn HidD_GetSerialNumberString(device: isize, target: *mut u16, size: u32) -> i32;
    fn HidD_GetIndexedString(device: isize, index: u32, target: *mut u16, size: u32) -> i32;
    fn HidD_GetFeature(device: isize, data: *mut u8, size: u32) -> i32;
    fn HidD_SetFeature(device: isize, data: *const u8, size: u32) -> i32;
    fn HidD_GetInputReport(device: isize, data: *mut u8, size: u32) -> i32;
    fn HidD_SetOutputReport(device: isize, data: *const u8, size: u32) -> i32;
    fn HidD_GetNumInputBuffers(device: isize, count: *mut u32) -> i32;
    fn HidD_SetNumInputBuffers(device: isize, count: u32) -> i32;
    fn HidD_FlushQueue(device: isize) -> i32;
    fn HidP_GetCaps(data: *const c_void, target: *mut Caps) -> i32;
    fn HidP_GetValueCaps(
        kind: i32,
        target: *mut ValueCaps,
        count: *mut u16,
        data: *const c_void,
    ) -> i32;
    fn HidP_GetUsages(
        kind: i32,
        page: u16,
        collection: u16,
        target: *mut u16,
        count: *mut u32,
        data: *const c_void,
        report: *mut u8,
        size: u32,
    ) -> i32;
    fn HidP_SetUsages(
        kind: i32,
        page: u16,
        collection: u16,
        usages: *const u16,
        count: *mut u32,
        data: *const c_void,
        report: *mut u8,
        size: u32,
    ) -> i32;
    fn HidP_GetUsageValue(
        kind: i32,
        page: u16,
        collection: u16,
        usage: u16,
        value: *mut u32,
        data: *const c_void,
        report: *mut u8,
        size: u32,
    ) -> i32;
    fn HidP_GetScaledUsageValue(
        kind: i32,
        page: u16,
        collection: u16,
        usage: u16,
        value: *mut i32,
        data: *const c_void,
        report: *mut u8,
        size: u32,
    ) -> i32;
    fn HidP_MaxUsageListLength(kind: i32, page: u16, data: *const c_void) -> u32;
    fn HidP_InitializeReportForID(
        kind: i32,
        number: u8,
        data: *const c_void,
        report: *mut u8,
        size: u32,
    ) -> i32;
}

#[link(name = "winusb", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinUsb_Initialize(device: isize, target: *mut usize) -> i32;
    fn WinUsb_Free(handle: usize) -> i32;
    fn WinUsb_GetDescriptor(
        handle: usize,
        kind: u8,
        index: u8,
        language: u16,
        target: *mut u8,
        size: u32,
        moved: *mut u32,
    ) -> i32;
    fn WinUsb_QueryInterfaceSettings(handle: usize, setting: u8, target: *mut [u8; 9]) -> i32;
    fn WinUsb_QueryPipe(handle: usize, setting: u8, at: u8, target: *mut Pipe) -> i32;
    fn WinUsb_QueryDeviceInformation(
        handle: usize,
        what: u32,
        size: *mut u32,
        target: *mut u8,
    ) -> i32;
    fn WinUsb_ControlTransfer(
        handle: usize,
        packet: u64,
        data: *mut u8,
        size: u32,
        moved: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WinUsb_ReadPipe(
        handle: usize,
        pipe: u8,
        data: *mut u8,
        size: u32,
        moved: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WinUsb_WritePipe(
        handle: usize,
        pipe: u8,
        data: *const u8,
        size: u32,
        moved: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WinUsb_SetPipePolicy(
        handle: usize,
        pipe: u8,
        what: u32,
        size: u32,
        value: *const u32,
    ) -> i32;
    fn WinUsb_AbortPipe(handle: usize, pipe: u8) -> i32;
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found != expected {
        println!("WRONG: {what}: {found:?}, not {expected:?}");
        WRONG.fetch_add(1, Relaxed);
    }
}

fn last() -> i32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// The names of those of a class, and their IDs.
fn find(class: &Guid) -> Vec<(String, String)> {
    const PRESENT: u32 = 2;
    const INTERFACES: u32 = 0x10;
    let mut found = Vec::new();
    // SAFETY: the sizes are those of the buffers.
    unsafe {
        let list = SetupDiGetClassDevsW(class, 0, 0, PRESENT | INTERFACES);
        for at in 0.. {
            let mut one = Interface {
                size: size_of::<Interface>() as u32,
                class: Guid::default(),
                flags: 0,
                reserved: 0,
            };
            if SetupDiEnumDeviceInterfaces(list, null(), class, at, &mut one) == 0 {
                break;
            }
            let mut size = 0;
            SetupDiGetDeviceInterfaceDetailW(list, &one, null_mut(), 0, &mut size, null_mut());
            let mut data: Vec<u32> = vec![0; size as usize / 4 + 1];
            data[0] = 8;
            let mut info = Info {
                size: size_of::<Info>() as u32,
                class: Guid::default(),
                number: 0,
                reserved: 0,
            };
            let target = data.as_mut_ptr().cast();
            let done =
                SetupDiGetDeviceInterfaceDetailW(list, &one, target, size, null_mut(), &mut info);
            check("the detail", done, 1);
            let units =
                std::slice::from_raw_parts(target.add(4).cast::<u16>(), size as usize / 2 - 3);
            let mut id = [0; 200];
            SetupDiGetDeviceInstanceIdW(list, &info, id.as_mut_ptr(), 200, null_mut());
            found.push((String::from_utf16_lossy(units), text(&id)));
        }
        SetupDiDestroyDeviceInfoList(list);
    }
    found
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

const NOTHING: u32 = 0;
const ALL: u32 = 0xC000_0000;
const OVERLAPPED: u32 = 0x4000_0000;

struct File(isize);

impl File {
    fn open(path: &str, access: u32, flags: u32) -> Result<Self, i32> {
        const SHARE_ALL: u32 = 3;
        const EXISTING: u32 = 3;
        let path: Vec<u16> = std::ffi::OsStr::new(path)
            .encode_wide()
            .chain([0])
            .collect();
        // SAFETY: the path ends in a null.
        let file = unsafe { CreateFileW(path.as_ptr(), access, SHARE_ALL, 0, EXISTING, flags, 0) };
        if file == -1 {
            Err(last())
        } else {
            Ok(Self(file))
        }
    }

    fn read(&self) -> Result<Vec<u8>, i32> {
        let mut data = vec![0; 64];
        let mut size = 0;
        // SAFETY: the size is that of the buffer.
        match unsafe { ReadFile(self.0, data.as_mut_ptr(), 64, &mut size, null_mut()) } {
            0 => Err(last()),
            _ => {
                data.truncate(size as usize);
                Ok(data)
            }
        }
    }

    fn write(&self, data: &[u8]) -> Result<u32, i32> {
        let mut size = 0;
        let count = data.len() as u32;
        // SAFETY: the size is that of the data.
        match unsafe { WriteFile(self.0, data.as_ptr(), count, &mut size, null_mut()) } {
            0 => Err(last()),
            _ => Ok(size),
        }
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: it is from here.
        unsafe { CloseHandle(self.0) };
    }
}

fn with_event() -> Overlapped {
    Overlapped {
        // SAFETY: it has no name.
        event: unsafe { CreateEventW(0, 1, 0, 0) },
        ..Overlapped::default()
    }
}

/// The description of its reports.
struct Description(*mut c_void);

impl Description {
    fn of(file: &File) -> Self {
        let mut data = null_mut();
        // SAFETY: it is freed when it is dropped.
        check(
            "its description",
            unsafe { HidD_GetPreparsedData(file.0, &mut data) },
            1,
        );
        Self(data)
    }

    fn caps(&self) -> Caps {
        let mut caps = Caps::default();
        // SAFETY: it is valid.
        check(
            "its limits",
            unsafe { HidP_GetCaps(self.0, &mut caps) },
            DONE,
        );
        caps
    }
}

impl Drop for Description {
    fn drop(&mut self) {
        // SAFETY: it comes from `HidD_GetPreparsedData`.
        unsafe { HidD_FreePreparsedData(self.0) };
    }
}

fn pad(path: &str) {
    println!("direct: the pad");
    let file = File::open(path, ALL, 0).unwrap();
    let mut who = Attributes::default();
    let mut names = [[0u16; 100]; 4];
    // SAFETY: the sizes are those of the buffers.
    unsafe {
        check("the attributes", HidD_GetAttributes(file.0, &mut who), 1);
        let [name, maker, serial, seventh] = &mut names;
        HidD_GetProductString(file.0, name.as_mut_ptr(), 200);
        HidD_GetManufacturerString(file.0, maker.as_mut_ptr(), 200);
        HidD_GetSerialNumberString(file.0, serial.as_mut_ptr(), 200);
        HidD_GetIndexedString(file.0, 7, seventh.as_mut_ptr(), 200);
    }
    check(
        "who it is",
        (who.vendor, who.product, who.version),
        (0x1209, 1, 0x102),
    );
    let names = names.map(|one| text(&one));
    let names = names.each_ref().map(String::as_str);
    check(
        "the texts",
        names,
        ["Mando de pruebas", "windrost", "PAD 1", "siete"],
    );

    let description = Description::of(&file);
    let caps = description.caps();
    check("what it is", (caps.page, caps.usage), (1, 5));
    check("the sizes", caps.lengths, [8, 4, 9]);
    check("how many", caps.counts, [[1, 5, 21], [0, 1, 1], [0, 1, 1]]);
    check("the collections", caps.collections, 2);
    let (mut values, mut count) = ([ValueCaps::default(); 8], 8);
    // SAFETY: there is room for eight.
    let done = unsafe { HidP_GetValueCaps(0, values.as_mut_ptr(), &mut count, description.0) };
    check("the values", (done, count), (DONE, 5));
    let usages: Vec<u16> = values[..5].iter().map(|one| one.usage).collect();
    check("the axes", usages, vec![0x39, 0x30, 0x31, 0x32, 0x35]);
    check(
        "the hat",
        (values[0].has_null, values[0].logical, values[0].bits),
        (1, [0, 7], 4),
    );

    // What it is told comes back.
    check("written", file.write(&[2, 0x05, 0x80, 0x03]), Ok(4));
    let mut report = file.read().unwrap();
    check(
        "the report",
        report.clone(),
        vec![1, 5, 0x80, 3, 5, 0x80, 3, 0xFF],
    );
    let (mut pressed, mut count) = ([0; 16], 16);
    let (mut hat, mut axis, mut other) = (0, 0, 0);
    let size = report.len() as u32;
    // SAFETY: the sizes are those of the buffers.
    unsafe {
        let (data, report) = (description.0, report.as_mut_ptr());
        let target = pressed.as_mut_ptr();
        let done = HidP_GetUsages(0, 9, 0, target, &mut count, data, report, size);
        check(
            "the buttons",
            (done, &pressed[..count as usize]),
            (DONE, &[1, 3, 16][..]),
        );
        check("the most", HidP_MaxUsageListLength(0, 9, data), 16);
        HidP_GetUsageValue(0, 1, 0, 0x39, &mut hat, data, report, size);
        HidP_GetScaledUsageValue(0, 1, 0, 0x35, &mut axis, data, report, size);
        check("the values", (hat, axis), (3, 255));
        let done = HidP_GetUsageValue(0, 1, 0, 0x36, &mut other, data, report, size);
        check("one that there is not", done, USAGE_NOT_FOUND);
        *report = 7;
        let done = HidP_GetUsageValue(0, 1, 0, 0x30, &mut other, data, report, size);
        check("another report", done, OTHER_REPORT);
        // One made by hand.
        check(
            "empty",
            HidP_InitializeReportForID(0, 1, data, report, size),
            DONE,
        );
        let mut two = 2;
        let done = HidP_SetUsages(0, 9, 0, [2, 9].as_ptr(), &mut two, data, report, size);
        check("pressing", done, DONE);
    }
    check(
        "the one made by hand",
        report,
        vec![1, 2, 1, 0xF, 0, 0, 0, 0],
    );

    // The others, one by one.
    let mut kept = [3, 1, 2, 3, 4, 5, 6, 7, 8];
    let mut now = [1; 8];
    // SAFETY: as above.
    unsafe {
        check("a feature", HidD_SetFeature(file.0, kept.as_ptr(), 9), 1);
        kept[1..].fill(0);
        check("and back", HidD_GetFeature(file.0, kept.as_mut_ptr(), 9), 1);
        check("the feature", kept, [3, 1, 2, 3, 4, 5, 6, 7, 8]);
        check(
            "an order",
            HidD_SetOutputReport(file.0, [2, 9, 8, 7].as_ptr(), 4),
            1,
        );
        check(
            "how it is",
            HidD_GetInputReport(file.0, now.as_mut_ptr(), 8),
            1,
        );
        check("the state", now, [1, 9, 8, 7, 9, 8, 7, 0xFF]);
        kept[0] = 9;
        check(
            "a wrong feature",
            HidD_GetFeature(file.0, kept.as_mut_ptr(), 9),
            0,
        );
        let mut count = 0;
        HidD_GetNumInputBuffers(file.0, &mut count);
        check("those it keeps", count, 32);
        check("fewer", HidD_SetNumInputBuffers(file.0, 2), 1);
    }
    check(
        "what came of the order",
        file.read(),
        Ok(vec![1, 9, 8, 7, 9, 8, 7, 0xFF]),
    );
    check("too small", file.write(&[2, 1]), Err(INVALID_USER_BUFFER));
    for number in 1..=5 {
        check("many", file.write(&[2, number, 0, 0]), Ok(4));
    }
    thread::sleep(Duration::from_millis(500));
    // Only the last two are left.
    let firsts = [file.read(), file.read()].map(|one| one.map(|report| report[1]));
    check("the newest", firsts, [Ok(4), Ok(5)]);

    // Another one, without permission to anything, and two at once.
    let looks = File::open(path, NOTHING, 0).unwrap();
    // SAFETY: as above.
    check(
        "only looking",
        unsafe { HidD_GetAttributes(looks.0, &mut who) },
        1,
    );
    check("not reading", looks.read(), Err(ACCESS_DENIED));
    let other = File::open(path, ALL, 0).unwrap();
    file.write(&[2, 77, 0, 0]).unwrap();
    let both = [file.read(), other.read()].map(|one| one.map(|report| report[1]));
    check("for both", both, [Ok(77), Ok(77)]);

    // Without waiting.
    let later = File::open(path, ALL, OVERLAPPED).unwrap();
    let (mut own, mut data, mut size) = (with_event(), [0u8; 8], 0);
    // SAFETY: everything lasts until the operation ends.
    unsafe {
        HidD_FlushQueue(later.0);
        let target = data.as_mut_ptr();
        check(
            "not yet",
            ReadFile(later.0, target, 8, null_mut(), &mut own),
            0,
        );
        check("in a while", last(), IO_PENDING);
        check("cancelled", CancelIoEx(later.0, &mut own), 1);
        check(
            "it ends",
            GetOverlappedResult(later.0, &mut own, &mut size, 1),
            0,
        );
        check("as aborted", last(), ABORTED);
        ReadFile(later.0, target, 8, null_mut(), &mut own);
        file.write(&[2, 66, 0, 0]).unwrap();
        check(
            "it arrives",
            GetOverlappedResult(later.0, &mut own, &mut size, 1),
            1,
        );
    }
    check("what arrives", (size, data[1]), (8, 66));
}

fn setup(to: u8, request: u8, value: u16, index: u16, size: u16) -> u64 {
    let [a, b] = value.to_le_bytes();
    let [c, d] = index.to_le_bytes();
    let [e, f] = size.to_le_bytes();
    u64::from_le_bytes([to, request, a, b, c, d, e, f])
}

fn free(path: &str) {
    println!("direct: {path}");
    let file = File::open(path, ALL, OVERLAPPED).unwrap();
    check(
        "only one at a time",
        File::open(path, ALL, 0).err(),
        Some(ACCESS_DENIED),
    );
    let (mut usb, mut moved) = (0, 0);
    // SAFETY: the sizes are those of the buffers, and everything lasts until it ends.
    unsafe {
        check("started", WinUsb_Initialize(file.0, &mut usb), 1);
        let mut own = [0; 9];
        WinUsb_QueryInterfaceSettings(usb, 0, &mut own);
        check("its interface", (own[4], own[5]), (2, 0xFF));
        let mut pipes = [Pipe::default(), Pipe::default(), Pipe::default()];
        let [first, second, third] = &mut pipes;
        WinUsb_QueryPipe(usb, 0, 0, first);
        WinUsb_QueryPipe(usb, 0, 1, second);
        check("no more", WinUsb_QueryPipe(usb, 0, 2, third), 0);
        let found = pipes.map(|one| (one.kind, one.address, one.packet));
        check(
            "its endpoints",
            found,
            [(2, 0x81, 512), (2, 2, 512), (0, 0, 0)],
        );
        let (mut speed, mut size) = (0, 1);
        WinUsb_QueryDeviceInformation(usb, 1, &mut size, &mut speed);
        check("fast", speed, 3);
        let mut device = [0; 18];
        WinUsb_GetDescriptor(usb, 1, 0, 0, device.as_mut_ptr(), 18, &mut moved);
        check("its descriptor", (moved, device[0], device[8]), (18, 18, 9));

        // Orders of its own.
        let (mut data, none) = (*b"windrost", null_mut());
        let order = setup(0x40, 0x42, 0, 0, 8);
        let done = WinUsb_ControlTransfer(usb, order, data.as_mut_ptr(), 8, &mut moved, none);
        check("an order", (done, moved), (1, 8));
        let mut back = [0; 32];
        let order = setup(0xC0, 0x43, 0x102, 0x304, 32);
        let done = WinUsb_ControlTransfer(usb, order, back.as_mut_ptr(), 32, &mut moved, none);
        let right = &b"windrost\x02\x01\x04\x03"[..];
        check("its answer", (done, &back[..moved as usize]), (1, right));
        let order = setup(0xC0, 0x44, 0, 0, 8);
        let done = WinUsb_ControlTransfer(usb, order, back.as_mut_ptr(), 8, &mut moved, none);
        check("refused", (done, last()), (0, GEN_FAILURE));

        // What goes in one comes back in the other.
        let send = |data: &[u8]| {
            let mut moved = 0;
            let size = data.len() as u32;
            let done = WinUsb_WritePipe(usb, 2, data.as_ptr(), size, &mut moved, null_mut());
            check("sent", (done, moved), (1, size));
        };
        send(b"hola");
        let mut some = [0; 512];
        let done = WinUsb_ReadPipe(usb, 0x81, some.as_mut_ptr(), 512, &mut moved, none);
        check("back", (done, &some[..moved as usize]), (1, &b"hola"[..]));
        // In pieces: what does not fit is for the next one.
        send(b"en trozos");
        let mut whole = Vec::new();
        for _ in 0..3 {
            WinUsb_ReadPipe(usb, 0x81, some.as_mut_ptr(), 3, &mut moved, none);
            whole.extend(&some[..moved as usize]);
        }
        check("in pieces", whole, b"en trozos".to_vec());
        // More than what the kernel moves in one go.
        let large: Vec<u8> = (0..200_000u32).map(|at| (at * 7 / 3) as u8).collect();
        let start = Instant::now();
        send(&large);
        let mut back = vec![0; large.len()];
        let mut have = 0;
        while have < back.len() {
            let left = &mut back[have..];
            let size = left.len() as u32;
            if WinUsb_ReadPipe(usb, 0x81, left.as_mut_ptr(), size, &mut moved, none) == 0 {
                check("the large one", last(), 0);
                break;
            }
            have += moved as usize;
        }
        check("the large one", back == large, true);
        println!(
            "direct: 200000 bytes there and back in {:?}",
            start.elapsed()
        );

        // Waiting, but not for ever.
        let wait = 200;
        WinUsb_SetPipePolicy(usb, 0x81, 3, 4, &wait);
        let start = Instant::now();
        let done = WinUsb_ReadPipe(usb, 0x81, some.as_mut_ptr(), 512, &mut moved, none);
        check("nothing comes", (done, last()), (0, TIMED_OUT));
        let took = start.elapsed().as_millis();
        check("in its time", (150..3000).contains(&took), true);
        WinUsb_SetPipePolicy(usb, 0x81, 3, 4, &0);
        let mut later = with_event();
        let done = WinUsb_ReadPipe(usb, 0x81, some.as_mut_ptr(), 512, null_mut(), &mut later);
        check("later", (done, last()), (0, IO_PENDING));
        check("abandoned", WinUsb_AbortPipe(usb, 0x81), 1);
        let done = GetOverlappedResult(file.0, &mut later, &mut moved, 1);
        check("it says so", (done, last()), (0, ABORTED));
        send(b"y sigue");
        let done = WinUsb_ReadPipe(usb, 0x81, some.as_mut_ptr(), 512, &mut moved, none);
        check(
            "it goes on",
            (done, &some[..moved as usize]),
            (1, &b"y sigue"[..]),
        );
        check("over", WinUsb_Free(usb), 1);
    }
}

/// The two collections of an interface: each one only sees its own.
fn parts(keys: &str, own: &str) {
    println!("direct: the parts");
    let (keys, own) = (
        File::open(keys, ALL, 0).unwrap(),
        File::open(own, ALL, 0).unwrap(),
    );
    let caps = [&keys, &own].map(|one| Description::of(one).caps());
    let is = caps.each_ref().map(|one| (one.page, one.usage));
    check("each one", is, [(0xC, 1), (0xFF00, 1)]);
    check(
        "their sizes",
        caps.map(|one| one.lengths),
        [[2, 0, 0], [9, 9, 0]],
    );
    check("told", own.write(&[2, 1, 2, 3, 4, 5, 6, 7, 8]), Ok(9));
    check("its own", own.read(), Ok(vec![2, 1, 2, 3, 4, 5, 6, 7, 8]));
    check("the other", keys.read(), Ok(vec![1, 1]));
}

/// Disabled, and enabled again, with `pnputil`. `product`: that of the whole device.
fn disabled(product: &str, path: &str) {
    println!("direct: disabled: {product}");
    let pnputil = |arguments: &[&str]| {
        let output = Command::new("pnputil").args(arguments).output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.success(), text)
    };
    let start = format!(r"USB\VID_1209&PID_{product}\");
    let (_, all) = pnputil(&["/enum-devices"]);
    let mut words = all.split_whitespace();
    let Some(id) = words.find(|word| word.starts_with(&start)) else {
        check("its ID", false, true);
        return;
    };
    let file = File::open(path, ALL, OVERLAPPED).unwrap();
    check("with it open", pnputil(&["/disable-device", id]).0, false);
    drop(file);
    let before = pnputil(&["/enum-devices", "/instanceid", id]).1;
    check("disabling it", pnputil(&["/disable-device", id]).0, true);
    check(
        "it is not opened",
        File::open(path, ALL, OVERLAPPED).is_err(),
        true,
    );
    let after = pnputil(&["/enum-devices", "/instanceid", id]).1;
    let same = |text: &str| {
        let lines = text
            .lines()
            .filter(|line| !line.starts_with("Status") && !line.starts_with("Problem"));
        lines.map(str::to_owned).collect::<Vec<_>>()
    };
    check("it is still the same", same(&after), same(&before));
    check("but disabled", after.contains("Disabled"), true);
    check("enabling it", pnputil(&["/enable-device", id]).0, true);
    let is_back = (0..50).any(|_| {
        thread::sleep(Duration::from_millis(100));
        File::open(path, ALL, OVERLAPPED).is_ok()
    });
    check("it is back", is_back, true);
}

fn unplugged(path: &str) {
    let file = File::open(path, ALL, 0).unwrap();
    println!("Quita el mando.");
    check("unplugged", file.read(), Err(NOT_CONNECTED));
    check(
        "it is not there",
        file.write(&[2, 0, 0, 0]),
        Err(NOT_CONNECTED),
    );
    let is_there = || {
        let mut hid = Guid::default();
        // SAFETY: it is of that size.
        unsafe { HidD_GetHidGuid(&mut hid) };
        find(&hid).iter().any(|(one, _)| one == path)
    };
    for _ in 0..50 {
        if !is_there() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    check("nor listed", is_there(), false);
    check("nor opened", File::open(path, ALL, 0).err().is_some(), true);
}

fn main() -> ExitCode {
    let mut hid = Guid::default();
    // SAFETY: it is of that size.
    unsafe { HidD_GetHidGuid(&mut hid) };
    for _ in 0..100 {
        if find(&hid).len() >= 3 && !find(&BOTH).is_empty() && !find(&LOOP).is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let mut all = find(&hid);
    all.sort_by(|a, b| a.1.cmp(&b.1));
    for (path, id) in &all {
        println!("direct: {id}: {path}");
    }
    let (mut size, mut list) = (0, vec![0; 2000]);
    // SAFETY: the size is that of the buffer.
    unsafe {
        CM_Get_Device_Interface_List_SizeW(&mut size, &hid, 0, 0);
        CM_Get_Device_Interface_ListW(&hid, 0, list.as_mut_ptr(), 2000, 0);
    }
    let mut same: Vec<String> = list[..size as usize]
        .split(|&unit| unit == 0)
        .filter(|one| !one.is_empty())
        .map(String::from_utf16_lossy)
        .collect();
    let mut paths: Vec<String> = all.iter().map(|one| one.0.clone()).collect();
    same.sort();
    paths.sort();
    check("the same ones", &same, &paths);
    let of = |start: &str| {
        let mut all = all.iter();
        let found = all.find(|one| one.1.starts_with(start));
        found.map(|one| one.0.clone())
    };
    match (
        of(r"HID\VID_1209&PID_0001"),
        of(r"HID\VID_1209&PID_0003&MI_01&COL01"),
        of(r"HID\VID_1209&PID_0003&MI_01&COL02"),
    ) {
        (Some(one), Some(keys), Some(own)) => {
            pad(&one);
            parts(&keys, &own);
            for class in [LOOP, BOTH] {
                let found = find(&class);
                check("one of each", found.len(), 1);
                found.iter().for_each(|(path, _)| free(path));
            }
            disabled("0001", &one);
            disabled("0003", &keys);
            for class in [LOOP, BOTH] {
                let found = find(&class);
                check("one of each, again", found.len(), 1);
                if let ([(path, _)], LOOP) = (&*found, class) {
                    disabled("0002", path);
                }
            }
            // They work as before.
            pad(&one);
            parts(&keys, &own);
            find(&BOTH).iter().for_each(|(path, _)| free(path));
            unplugged(&one);
        }
        _ => check("they are there", false, true),
    }
    let wrong = WRONG.load(Relaxed);
    println!("direct: {wrong} wrong");
    ExitCode::from(wrong.min(1) as u8)
}
