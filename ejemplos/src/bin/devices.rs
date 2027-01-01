//! Test of the devices: what `setupapi` and `cfgmgr32` tell of them, and the Device Manager. In
//! Windows both of them read the registry, so it is only for windrost: it must never be among the
//! ones that are compared with Windows.

use std::net::UdpSocket;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;
use std::{env, fs, thread};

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

// --- Disabling those that windrost drives itself ---

const DISABLED: u32 = 22;
const DISABLEABLE: u32 = 0x2000;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Enabled = 1,
    Disabled = 2,
    Restarted = 3,
}

/// Asks for it as the Device Manager does, and returns the error.
fn ask(list: &List, info: &Info, state: State) -> u32 {
    const PROPERTY_CHANGE: u32 = 0x12;
    // The size of the header, the function, what is wanted, everywhere and the profile.
    let change = [8, PROPERTY_CHANGE, state as u32, 1, 0];
    // SAFETY: the structures last until the end.
    unsafe {
        let size = size_of_val(&change) as u32;
        let is_set = SetupDiSetClassInstallParamsW(list.0, info, &change, size) != 0;
        check("what is asked", is_set, true);
        match SetupDiCallClassInstaller(PROPERTY_CHANGE, list.0, info) {
            0 => last_error(),
            _ => 0,
        }
    }
}

struct Device {
    id: String,
    service: String,
    status: u32,
    problem: u32,
}

impl Device {
    fn can_disable(&self) -> bool {
        self.status & DISABLEABLE != 0
    }
}

fn devices() -> Vec<Device> {
    const SERVICE: u32 = 4;
    let list = List::new(None, None, PRESENT | ALL_CLASSES);
    let read = |info: &Info| {
        let (mut status, mut problem) = (0, 0);
        // SAFETY: the pointers are valid.
        unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.number, 0) };
        Device {
            id: list.id(info),
            service: list.property(info, SERVICE).concat(),
            status,
            problem,
        }
    };
    list.all().iter().map(read).collect()
}

fn problem(id: &str) -> Option<u32> {
    let all = devices().into_iter();
    all.filter(|one| one.id == id).map(|one| one.problem).next()
}

/// The first one whose ID starts like that, if it can be disabled.
fn find(start: &str, service: &str) -> Option<String> {
    let is_it = |one: &Device| one.id.starts_with(start) && one.service == service;
    let mut all = devices().into_iter();
    all.find(|one| is_it(one) && one.can_disable())
        .map(|one| one.id)
}

fn change_by_id(id: &str, state: State) -> u32 {
    let list = List::new(None, Some(id), PRESENT | ALL_CLASSES);
    list.all()
        .first()
        .map_or(NO_MORE_ITEMS, |info| ask(&list, info, state))
}

fn wait(what: &str, is_done: impl Fn() -> bool) {
    for _ in 0..300 {
        if is_done() {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
    check(what, false, true);
}

fn change(what: &str, id: &str, state: State) {
    check(what, change_by_id(id, state), 0);
    let expected = match state {
        State::Disabled => DISABLED,
        _ => 0,
    };
    check(what, problem(id), Some(expected));
}

/// Whether there is a way to the router of the virtual machine.
fn has_network() -> bool {
    let socket = UdpSocket::bind("0.0.0.0:0");
    socket.is_ok_and(|socket| socket.connect("10.0.2.2:9").is_ok())
}

/// Those on which the computer depends.
fn others() {
    let mut count = 0;
    for one in devices() {
        if !one.can_disable() && one.problem == 0 {
            let what = format!("{}: disabling it", one.id);
            check(
                &what,
                change_by_id(&one.id, State::Disabled),
                NOT_DISABLEABLE,
            );
            count += 1;
        }
    }
    check("there are some that cannot be", count > 0, true);
}

/// The network card. It is left disabled, for the next time.
fn network(card: &str) {
    wait("the network", has_network);
    change("the card, disabled", card, State::Disabled);
    check("without a network", has_network(), false);
    change("again", card, State::Disabled);
    change("the card, enabled", card, State::Enabled);
    wait("the network is back", has_network);
    change("the card, restarted", card, State::Restarted);
    wait("the network after restarting it", has_network);
    change("the card, for the next time", card, State::Disabled);
}

#[repr(C)]
struct Format(u16, u16, u32, u32, u16, u16, u16);
#[repr(C)]
struct Header(*const i16, u32, u32, usize, u32, u32, usize, usize);

#[link(name = "winmm")]
unsafe extern "system" {
    fn waveOutGetNumDevs() -> u32;
    fn waveOutOpen(
        device: *mut u64,
        number: u32,
        format: *const Format,
        callback: u64,
        instance: u64,
        flags: u32,
    ) -> u32;
    fn waveOutPrepareHeader(device: u64, header: *mut Header, size: u32) -> u32;
    fn waveOutWrite(device: u64, header: *mut Header, size: u32) -> u32;
    fn waveOutClose(device: u64) -> u32;
}

/// Two seconds, with something to do meanwhile.
fn play(meanwhile: impl FnOnce()) {
    const RATE: u32 = 48_000;
    let samples = vec![0i16; RATE as usize * 2];
    let format = Format(1, 1, RATE, RATE * 2, 2, 16, 0);
    let mut header = Header(samples.as_ptr(), RATE * 4, 0, 0, 0, 0, 0, 0);
    let (mut device, size) = (0, size_of::<Header>() as u32);
    // SAFETY: the samples and the header are there until it finishes.
    unsafe {
        let open = waveOutOpen(&mut device, u32::MAX, &format, 0, 0, 0);
        check("opening the sound", open, 0);
        waveOutPrepareHeader(device, &mut header, size);
        check("playing", waveOutWrite(device, &mut header, size), 0);
        thread::sleep(Duration::from_millis(300));
        meanwhile();
        let flags = &raw const header.4;
        wait("the end of the sound", || flags.read_volatile() & 1 != 0);
        check("closing the sound", waveOutClose(device), 0);
    }
}

fn sound(card: &str) {
    // SAFETY: it has no requirements.
    let count = || unsafe { waveOutGetNumDevs() };
    check("the sound cards", count(), 1);
    play(|| change("the sound, disabled", card, State::Disabled));
    check("none is left", count(), 0);
    change("the sound, enabled", card, State::Enabled);
    check("it is back", count(), 1);
    play(|| {});
    play(|| change("the sound, restarted", card, State::Restarted));
    check("it is still there", count(), 1);
}

const ON_STICK: &str = "windrost.txt";

/// The path of the file in the stick, wherever it is.
fn on_stick() -> Option<String> {
    let paths = ('D'..='Z').map(|letter| format!("{letter}:\\{ON_STICK}"));
    paths
        .into_iter()
        .find(|path| fs::exists(path).is_ok_and(|is_there| is_there))
}

/// The label that `.github/boot.py` gives it.
fn find_stick() -> Option<String> {
    let has_label = |letter: &char| {
        let drive = format!("{letter}:");
        let output = Command::new("cmd")
            .args(["/c", "vol", &drive])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).contains("MEMORIA")
    };
    ('D'..='Z')
        .find(has_label)
        .map(|letter| format!("{letter}:\\{ON_STICK}"))
}

fn stick(id: &str) {
    const TEXT: &str = "de la memoria";
    wait("the drive of the stick", || find_stick().is_some());
    let Some(path) = find_stick() else { return };
    fs::write(&path, TEXT).unwrap();
    let file = fs::File::open(&path).unwrap();
    check(
        "with a file open",
        change_by_id(id, State::Disabled) != 0,
        true,
    );
    check("it goes on", problem(id), Some(0));
    check(
        "its file",
        fs::read_to_string(&path).ok().as_deref(),
        Some(TEXT),
    );
    drop(file);
    change("the stick, disabled", id, State::Disabled);
    check("its drive is gone", on_stick(), None);
    change("the stick, enabled", id, State::Enabled);
    wait("its drive is back", || on_stick().is_some());
    let text = on_stick().and_then(|path| fs::read_to_string(path).ok());
    check("what it had", text.as_deref(), Some(TEXT));
}

/// With all that hangs from it.
fn controller(id: &str, mouse: &str) {
    change("the controller, disabled", id, State::Disabled);
    check("what it had plugged in", problem(mouse), None);
    change("the controller, enabled", id, State::Enabled);
    wait("what it has plugged in", || problem(mouse).is_some());
}

/// The first time it leaves some disabled, and the second one it looks at them.
fn own() {
    let all = devices();
    let disabled: Vec<&Device> = all.iter().filter(|one| one.problem == DISABLED).collect();
    if !disabled.is_empty() {
        println!("After restarting:");
        check("without a network", has_network(), false);
        for one in disabled {
            let parts: Vec<&str> = one.id.split('\\').collect();
            println!("{}: still disabled", parts.concat());
            change("one of before", &one.id, State::Enabled);
        }
        wait("the network", has_network);
        return;
    }
    others();
    events();
    if let Some(card) = find("PCI", "hda").or_else(|| find("PCI", "ac97")) {
        sound(&card);
    }
    // Those of `--peripherals`: the mouse and the stick are in the controller without a keyboard.
    if let Some(id) = find("USB\\", "usbstor") {
        stick(&id);
    }
    let mouse = all
        .iter()
        .find(|one| one.id.starts_with(r"USB\VID_0627") && one.can_disable());
    if let Some(mouse) = mouse {
        change("the mouse, disabled", &mouse.id, State::Disabled);
        change("the mouse, enabled", &mouse.id, State::Enabled);
        if let Some(id) = find("PCI", "xhci") {
            controller(&id, &mouse.id);
        }
        change("the mouse, for the next time", &mouse.id, State::Disabled);
    }
    let cards = ["e1000", "virtio-net", "pcnet"];
    match cards.into_iter().find_map(|service| find("PCI", service)) {
        Some(card) => network(&card),
        None => check("a network card that can be disabled", false, true),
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
    own();
    let wrong = WRONG.load(Relaxed);
    println!("devices: {wrong} wrong");
    ExitCode::from(wrong.min(1) as u8)
}
