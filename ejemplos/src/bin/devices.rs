//! Test of the devices: what `setupapi` and `cfgmgr32` tell of them, and the Device Manager. In
//! Windows both of them read the registry, so it is only for windrost: it must never be among the
//! ones that are compared with Windows.

use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;
use std::{env, thread};

const NOT_DISABLEABLE: u32 = 0xE000_0231;
const NO_MORE_ITEMS: u32 = 259;
const NO_SUCH_DEVICE: u32 = 13;
const PRESENT: u32 = 2;
const ALL_CLASSES: u32 = 4;
const INTERFACES: u32 = 0x10;
/// `GUID_DEVCLASS_NET`.
const NET: Guid = Guid(
    0x4D36_E972,
    0xE325,
    0x11CE,
    [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18],
);

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Default)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `SP_DEVINFO_DATA`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Info {
    size: u32,
    class: Guid,
    number: u32,
    reserved: usize,
}

#[link(name = "setupapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetupDiGetClassDevsW(
        class: *const Guid,
        from: *const u16,
        window: usize,
        flags: u32,
    ) -> usize;
    fn SetupDiDestroyDeviceInfoList(list: usize) -> i32;
    fn SetupDiEnumDeviceInfo(list: usize, at: u32, target: *mut Info) -> i32;
    fn SetupDiGetDeviceInstanceIdW(
        list: usize,
        info: *const Info,
        target: *mut u16,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetupDiGetDeviceRegistryPropertyW(
        list: usize,
        info: *const Info,
        property: u32,
        kind: *mut u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetupDiSetClassInstallParamsW(
        list: usize,
        info: *const Info,
        parameters: *const [u32; 5],
        size: u32,
    ) -> i32;
    fn SetupDiCallClassInstaller(function: u32, list: usize, info: *const Info) -> i32;
}

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Locate_DevNodeW(device: *mut u32, id: *const u16, flags: u32) -> u32;
    fn CM_Get_Parent(found: *mut u32, device: u32, flags: u32) -> u32;
    fn CM_Get_Child(found: *mut u32, device: u32, flags: u32) -> u32;
    fn CM_Get_Device_IDW(device: u32, target: *mut u16, size: u32, flags: u32) -> u32;
    fn CM_Get_DevNode_Status(status: *mut u32, problem: *mut u32, device: u32, flags: u32) -> u32;
    fn CM_Get_Device_ID_List_SizeW(size: *mut u32, filter: *const u16, flags: u32) -> u32;
    fn CM_Get_Device_ID_ListW(filter: *const u16, target: *mut u16, size: u32, flags: u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, got: T, expected: T) {
    if got != expected {
        WRONG.fetch_add(1, Relaxed);
        println!("WRONG: {what}: {got:?} instead of {expected:?}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn texts(units: &[u16]) -> Vec<String> {
    let texts = units.split(|&unit| unit == 0);
    let texts = texts.take_while(|text| !text.is_empty());
    texts.map(String::from_utf16_lossy).collect()
}

fn last_error() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { GetLastError() }
}

struct List(usize);

impl Drop for List {
    fn drop(&mut self) {
        // SAFETY: it is from here.
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

impl List {
    fn new(class: Option<&Guid>, from: Option<&str>, flags: u32) -> Self {
        let from = from.map(wide);
        let from = from.as_ref().map_or(null(), |from| from.as_ptr());
        let class = class.map_or(null(), |class| class);
        // SAFETY: the pointers are valid, or null.
        Self(unsafe { SetupDiGetClassDevsW(class, from, 0, flags) })
    }

    fn all(&self) -> Vec<Info> {
        let at = |at| {
            let mut info = Info {
                size: size_of::<Info>() as u32,
                class: Guid::default(),
                number: 0,
                reserved: 0,
            };
            // SAFETY: the structure says its size.
            (unsafe { SetupDiEnumDeviceInfo(self.0, at, &mut info) } != 0).then_some(info)
        };
        (0..).map_while(at).collect()
    }

    fn id(&self, info: &Info) -> String {
        let mut id = [0; 256];
        // SAFETY: the size is that of the buffer.
        unsafe { SetupDiGetDeviceInstanceIdW(self.0, info, id.as_mut_ptr(), 256, null_mut()) };
        texts(&id).concat()
    }

    fn property(&self, info: &Info, property: u32) -> Vec<String> {
        let mut data = [0u16; 1024];
        let (size, none) = (size_of_val(&data) as u32, null_mut());
        // SAFETY: the size is that of the buffer.
        let is_there = unsafe {
            let data = data.as_mut_ptr().cast();
            SetupDiGetDeviceRegistryPropertyW(self.0, info, property, none, data, size, none)
        };
        if is_there == 0 {
            return Vec::new();
        }
        texts(&data)
    }
}

fn located(id: &str) -> Result<u32, u32> {
    let mut number = 0;
    // SAFETY: the text ends in a null.
    match unsafe { CM_Locate_DevNodeW(&mut number, wide(id).as_ptr(), 0) } {
        0 => Ok(number),
        error => Err(error),
    }
}

fn id_of(number: u32) -> String {
    let mut id = [0; 256];
    // SAFETY: the size is that of the buffer.
    unsafe { CM_Get_Device_IDW(number, id.as_mut_ptr(), 256, 0) };
    texts(&id).concat()
}

/// How many there are up to the root, which has none above.
fn depth(mut number: u32) -> Option<usize> {
    const DEEPEST: usize = 40;
    for depth in 0..DEEPEST {
        let mut parent = 0;
        // SAFETY: the pointer is valid.
        if unsafe { CM_Get_Parent(&mut parent, number, 0) } != 0 {
            return (id_of(number) == r"HTREE\ROOT\0").then_some(depth);
        }
        number = parent;
    }
    None
}

fn every_one() {
    const DESCRIPTION: u32 = 0;
    const NO_DRIVER: u32 = 28;
    const HAS_PROBLEM: u32 = 0x400;
    let list = List::new(None, None, PRESENT | ALL_CLASSES);
    let all = list.all();
    check("the end of the list", last_error(), NO_MORE_ITEMS);
    check("there are several", all.len() > 10, true);
    for info in &all {
        let id = list.id(info);
        check(&format!("{id}: its number"), located(&id), Ok(info.number));
        check(&format!("{id}: its ID"), id_of(info.number), id.clone());
        let is_below = depth(info.number).is_some_and(|depth| depth > 0);
        check(&format!("{id}: up to the root"), is_below, true);
        let (mut status, mut problem) = (0, 0);
        // SAFETY: the pointers are valid.
        let result = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.number, 0) };
        check(&format!("{id}: its state"), result, 0);
        let has_problem = status & HAS_PROBLEM != 0;
        check(&format!("{id}: its problem"), problem != 0, has_problem);
        let has_class = info.class != Guid::default();
        check(&format!("{id}: its class"), has_class, problem != NO_DRIVER);
        let name = list.property(info, DESCRIPTION).concat();
        check(&format!("{id}: its name"), name.is_empty(), false);
        println!("{id}: {name} ({status:X}, {problem})");
    }
}

fn some() {
    const HARDWARE: u32 = 1;
    let cards = List::new(Some(&NET), Some("PCI"), PRESENT);
    let all = cards.all();
    check("there is a network card", all.is_empty(), false);
    for info in &all {
        check("it is of its class", info.class == NET, true);
        let hardware = cards.property(info, HARDWARE);
        let is_pci = |id: &String| id.starts_with(r"PCI\VEN_") && id.contains("&DEV_");
        check("the IDs of a card", hardware.len() >= 4, true);
        check("how they are", hardware.iter().all(is_pci), true);
        let whole = List::new(None, Some(&cards.id(info)), PRESENT | ALL_CLASSES);
        check("only it, by its ID", whole.all().len(), 1);
        disable(&cards, info);
    }
    let interfaces = List::new(Some(&NET), None, PRESENT | INTERFACES);
    check("the interfaces", interfaces.all().len(), 0);
    let invented = r"PCI\VEN_0000&DEV_0000\0";
    check(
        "one that there is not",
        located(invented),
        Err(NO_SUCH_DEVICE),
    );

    const ONLY_FROM: u32 = 1;
    let (filter, mut size) = (wide("PCI"), 0);
    // SAFETY: the text ends in a null, and the size is that of the buffer.
    let ids = unsafe {
        let result = CM_Get_Device_ID_List_SizeW(&mut size, filter.as_ptr(), ONLY_FROM);
        check("the size of the IDs", result, 0);
        let mut ids = vec![0; size as usize];
        let result = CM_Get_Device_ID_ListW(filter.as_ptr(), ids.as_mut_ptr(), size, ONLY_FROM);
        check("the IDs", result, 0);
        texts(&ids)
    };
    let from_setup = List::new(None, Some("PCI"), PRESENT | ALL_CLASSES);
    check("as many as in the list", ids.len(), from_setup.all().len());

    let (mut root, mut child) = (0, 0);
    // SAFETY: the pointers are valid. Without an ID, it is the root.
    unsafe {
        check("the root", CM_Locate_DevNodeW(&mut root, null(), 0), 0);
        check("one below", CM_Get_Child(&mut child, root, 0), 0);
    }
    check("its depth", depth(child), Some(1));
}

/// The drivers of windrost cannot be stopped, and it has to say so.
fn disable(list: &List, info: &Info) {
    const PROPERTY_CHANGE: u32 = 0x12;
    /// The size of the header, the function, disabling it, everywhere and the profile.
    const CHANGE: [u32; 5] = [8, PROPERTY_CHANGE, 2, 1, 0];
    // SAFETY: the structures last until the end.
    unsafe {
        let size = size_of_val(&CHANGE) as u32;
        let is_set = SetupDiSetClassInstallParamsW(list.0, info, &CHANGE, size) != 0;
        check("what is asked", is_set, true);
        let is_done = SetupDiCallClassInstaller(PROPERTY_CHANGE, list.0, info) != 0;
        check(
            "disabling it",
            (is_done, last_error()),
            (false, NOT_DISABLEABLE),
        );
    }
}

/// What `services.exe` has written of each one in the event log.
fn events() {
    let of = |id: &str, number: u32| {
        let query = format!(
            "*[System[EventID={number}] and EventData[Data[@Name='DeviceInstanceId']='{id}']]"
        );
        let channel = "Microsoft-Windows-Kernel-PnP/Configuration";
        let mut command = Command::new("wevtutil");
        let output = command.args(["qe", channel, &format!("/q:{query}"), "/f:xml"]);
        let output = output.output().unwrap();
        String::from_utf8_lossy(&output.stdout)
            .matches("<Event ")
            .count()
    };
    let cards = List::new(Some(&NET), Some("PCI"), PRESENT);
    let Some(card) = cards.all().first().map(|info| cards.id(info)) else {
        return;
    };
    // It is written shortly after turning on.
    for _ in 0..100 {
        if of(&card, 410) > 0 {
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
    check("the event of its start", of(&card, 410), 1);
    check("the one of when it was new", of(&card, 400), 1);
    check("none that it failed", of(&card, 411), 0);
    let mut reg = Command::new("reg");
    let key = format!(r"HKLM\SYSTEM\CurrentControlSet\Enum\{card}");
    let output = reg.args(["query", &key, "/v", "Service"]).output().unwrap();
    check("it is noted down", output.status.success(), true);
}

/// `language`: another one for it, which stays chosen.
fn window(language: Option<&str>) {
    if let Some(language) = language {
        const KEY: &str = r"HKCU\Control Panel\Desktop";
        let value = ["/v", "PreferredUILanguages", "/t", "REG_MULTI_SZ"];
        let mut reg = Command::new("reg");
        reg.args(["add", KEY])
            .args(value)
            .args(["/d", language, "/f"]);
        check("the language", reg.status().unwrap().success(), true);
    }
    let mut cmd = Command::new("cmd")
        .args(["/c", "devmgmt.msc"])
        .spawn()
        .unwrap();
    wait_window(true);
    println!("devices window: open");
    wait_window(false);
    let _ = cmd.wait();
    println!("devices window: closed");
}

fn wait_window(is_open: bool) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    }
    let class = wide("MMCMainFrame");
    // SAFETY: the name ends in a null.
    while (unsafe { FindWindowW(class.as_ptr(), null()) } != 0) != is_open {
        thread::sleep(Duration::from_millis(50));
    }
    thread::sleep(Duration::from_millis(500));
}

fn main() -> ExitCode {
    if env::args().nth(1).as_deref() == Some("window") {
        window(env::args().nth(2).as_deref());
        return ExitCode::SUCCESS;
    }
    every_one();
    some();
    events();
    let wrong = WRONG.load(Relaxed);
    println!("devices: {wrong} wrong");
    ExitCode::from(wrong.min(1) as u8)
}
