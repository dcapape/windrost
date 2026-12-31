//! Test of `tdh.dll`: what the events of a trace have inside, with a manifest, with TraceLogging and
//! with those of the kernel. It starts the session of the kernel, of which there is only one, so it
//! must never be among the ones that are compared with Windows.

use std::cell::RefCell;
use std::ffi::c_void;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::{env, fs, mem};

type Guid = [u8; 16];

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CloseTrace(trace: u64) -> u32;
    fn ControlTraceW(session: u64, name: *const u16, settings: *mut Session, what: u32) -> u32;
    fn EnableTraceEx2(
        session: u64,
        provider: *const Guid,
        code: u32,
        level: u8,
        any: u64,
        all: u64,
        timeout: u32,
        parameters: usize,
    ) -> u32;
    fn EventRegister(guid: *const Guid, callback: usize, context: usize, handle: *mut u64) -> u32;
    fn EventSetInformation(handle: u64, class: u32, data: *const u8, size: u32) -> u32;
    fn EventUnregister(handle: u64) -> u32;
    fn EventWrite(handle: u64, event: *const Descriptor, count: u32, data: *const Piece) -> u32;
    fn OpenTraceW(log: *mut Log) -> u64;
    fn ProcessTrace(all: *const u64, count: u32, from: *const i64, to: *const i64) -> u32;
    fn StartTraceW(session: *mut u64, name: *const u16, settings: *mut Session) -> u32;
}

#[link(name = "tdh", kind = "raw-dylib")]
unsafe extern "system" {
    fn TdhEnumerateManifestProviderEvents(
        guid: *const Guid,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn TdhEnumerateProviderFieldInformation(
        guid: *const Guid,
        kind: u32,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn TdhEnumerateProviders(target: *mut u8, size: *mut u32) -> u32;
    fn TdhFormatProperty(
        information: *const u8,
        map: *const u8,
        pointer: u32,
        input: u16,
        output: u16,
        length: u16,
        data_size: u16,
        data: *const u8,
        size: *mut u32,
        target: *mut u16,
        used: *mut u16,
    ) -> u32;
    fn TdhGetEventInformation(
        record: *const Record,
        count: u32,
        contexts: usize,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn TdhGetEventMapInformation(
        record: *const Record,
        name: *const u16,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn TdhGetManifestEventInformation(
        guid: *const Guid,
        event: *const Descriptor,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn TdhGetProperty(
        record: *const Record,
        context_count: u32,
        contexts: usize,
        count: u32,
        asked: *const Asked,
        room: u32,
        target: *mut u8,
    ) -> u32;
    fn TdhGetPropertySize(
        record: *const Record,
        context_count: u32,
        contexts: usize,
        count: u32,
        asked: *const Asked,
        size: *mut u32,
    ) -> u32;
    fn TdhLoadManifest(path: *const u16) -> u32;
    fn TdhLoadManifestFromBinary(path: *const u16) -> u32;
    fn TdhQueryProviderFieldInformation(
        guid: *const Guid,
        value: u64,
        kind: u32,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn TdhUnloadManifest(path: *const u16) -> u32;
}

/// `EVENT_TRACE_PROPERTIES`, with room for the texts.
#[repr(C)]
struct Session {
    size: u32,
    provider: [u32; 5],
    guid: Guid,
    clock: u32,
    flags: u32,
    blocks: [u32; 3],
    max_file: u32,
    mode: u32,
    timer: u32,
    enable: u32,
    rest: [u32; 7],
    thread: u64,
    file_at: u32,
    name_at: u32,
    file: [u16; 60],
    name: [u16; 60],
}

/// `EVENT_TRACE_LOGFILEW`
#[repr(C)]
struct Log {
    file: *const u16,
    name: *const u16,
    time: i64,
    blocks: u32,
    mode: u32,
    event: [u64; 11],
    header: [u64; 35],
    block_callback: usize,
    sizes: [u32; 4],
    callback: Option<extern "system" fn(*const Record)>,
    is_kernel: u32,
    context: u64,
}

/// `EVENT_DESCRIPTOR`
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Descriptor {
    id: u16,
    version: u8,
    channel: u8,
    level: u8,
    opcode: u8,
    task: u16,
    keyword: u64,
}

/// `EVENT_DATA_DESCRIPTOR`
#[repr(C)]
struct Piece {
    at: u64,
    size: u32,
    kind: u32,
}

/// `EVENT_RECORD`
#[repr(C)]
struct Record {
    size: u16,
    kind: u16,
    flags: u16,
    property: u16,
    thread: u32,
    process: u32,
    time: i64,
    provider: Guid,
    descriptor: Descriptor,
    times: u64,
    activity: Guid,
    context: [u16; 3],
    data_size: u16,
    extras: *const c_void,
    data: *const u8,
    own: u64,
}

/// `PROPERTY_DATA_DESCRIPTOR`
#[repr(C)]
struct Asked {
    name: u64,
    index: u32,
    unused: u32,
}

const INSUFFICIENT_BUFFER: u32 = 122;
const NOT_FOUND: u32 = 1168;
const NOT_SUPPORTED: u32 = 50;
const FILE: &str = r"C:\Pruebas\schemas.etl";
const MANIFEST: &str = r"C:\Pruebas\schemas.man";
/// `{11112222-3333-4444-5555-666677778888}`
const OWN: Guid = [
    0x22, 0x22, 0x11, 0x11, 0x33, 0x33, 0x44, 0x44, 0x55, 0x55, 0x66, 0x66, 0x77, 0x77, 0x88, 0x88,
];
const LOGGING: Guid = [
    0x22, 0x22, 0x11, 0x11, 0x33, 0x33, 0x44, 0x44, 0x55, 0x55, 0x66, 0x66, 0x77, 0x77, 0x88, 0x99,
];
/// `SystemTraceControlGuid`
const KERNEL: Guid = [
    0xAD, 0x4A, 0x81, 0x9E, 0x04, 0x32, 0xD2, 0x11, 0x9A, 0x82, 0x00, 0x60, 0x08, 0xA8, 0x69, 0x39,
];

const XML: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<instrumentationManifest xmlns="http://schemas.microsoft.com/win/2004/08/events"
    xmlns:win="http://manifests.microsoft.com/win/2004/08/windows/events">
  <instrumentation><events>
    <provider name="Windrost-Test" guid="{11112222-3333-4444-5555-666677778888}" symbol="TEST"
        messageFileName="x.dll" resourceFileName="x.dll" message="$(string.provider)">
      <channels>
        <importChannel chid="S" name="System"/>
        <channel chid="C" name="Windrost-Test/Operational" type="Operational" enabled="true"/>
      </channels>
      <levels><level name="Fine" value="17" message="$(string.fine)"/></levels>
      <tasks>
        <task name="Copy" value="7" message="$(string.copy)">
          <opcodes><opcode name="Half" value="20" message="$(string.half)"/></opcodes>
        </task>
      </tasks>
      <keywords>
        <keyword name="Read" mask="0x1" message="$(string.read)"/>
        <keyword name="Write" mask="0x2"/>
        <keyword name="Other" mask="0x4"/>
      </keywords>
      <maps>
        <valueMap name="Mode">
          <map value="1" message="$(string.slow)"/><map value="2" message="$(string.fast)"/>
        </valueMap>
        <bitMap name="Bits">
          <map value="0x1" message="$(string.one)"/><map value="0x4" message="$(string.four)"/>
        </bitMap>
      </maps>
      <templates>
        <template tid="T">
          <data name="Count" inType="win:UInt16"/>
          <data name="Values" inType="win:UInt32" outType="win:HexInt32" count="Count"/>
          <data name="Name" inType="win:UnicodeString"/>
          <data name="Mode" inType="win:UInt32" map="Mode"/>
          <data name="Bits" inType="win:UInt32" map="Bits"/>
          <data name="Size" inType="win:UInt8"/>
          <data name="Bytes" inType="win:Binary" length="Size"/>
          <struct name="Points" count="2">
            <data name="X" inType="win:Int32"/><data name="Y" inType="win:Int16"/>
          </struct>
          <data name="When" inType="win:FILETIME"/>
          <data name="Port" inType="win:UInt16" outType="win:Port"/>
          <data name="Id" inType="win:GUID"/>
          <data name="Code" inType="win:UInt32" outType="win:Win32Error"/>
        </template>
      </templates>
      <events>
        <event value="1" symbol="A" template="T" level="Fine" channel="C" task="Copy" opcode="Half"
            keywords="Read Write" message="$(string.event)"/>
        <event value="2" version="3" symbol="B" level="win:Warning"/>
      </events>
    </provider>
  </events></instrumentation>
  <localization><resources culture="en-US"><stringTable>
    <string id="provider" value="The provider"/><string id="fine" value="Very fine"/>
    <string id="copy" value="Copying"/><string id="half" value="Halfway"/>
    <string id="read" value="It reads"/>
    <string id="slow" value="Slow"/><string id="fast" value="Fast"/>
    <string id="one" value="One"/><string id="four" value="Four"/>
    <string id="event" value="%3 is copied"/>
  </stringTable></resources></localization>
</instrumentationManifest>"#;

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, SeqCst);
        println!("{what}: WRONG, {found:?} and not {expected:?}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Asks how much it takes up, and then for it.
fn ask(mut what: impl FnMut(*mut u8, *mut u32) -> u32) -> Result<Vec<u8>, u32> {
    let mut size = 0;
    match what(null_mut(), &mut size) {
        INSUFFICIENT_BUFFER => {}
        error => return Err(error),
    }
    let mut data = vec![0; size as usize];
    match what(data.as_mut_ptr(), &mut size) {
        0 => Ok(data),
        error => Err(error),
    }
}

fn number(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}

fn short(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

/// The text whose place is there. Empty if there is none.
fn text(data: &[u8], at: usize) -> String {
    match number(data, at) {
        0 => String::new(),
        place => {
            let units = data[place..]
                .as_chunks()
                .0
                .iter()
                .map(|one| u16::from_le_bytes(*one));
            let units: Vec<u16> = units.take_while(|unit| *unit != 0).collect();
            String::from_utf16_lossy(&units)
        }
    }
}

// --- What an event has ---

fn information(record: &Record) -> Result<Vec<u8>, u32> {
    // SAFETY: there is room for what it says.
    ask(|target, size| unsafe { TdhGetEventInformation(record, 0, 0, target, size) })
}

/// `path` is a property, or one of a structure and its member.
fn property(record: &Record, path: &[(&str, u32)]) -> Result<Vec<u8>, u32> {
    let names: Vec<_> = path.iter().map(|one| wide(one.0)).collect();
    let pairs = names.iter().zip(path);
    let asked: Vec<_> = pairs
        .map(|(name, one)| Asked {
            name: name.as_ptr() as u64,
            index: one.1,
            unused: 0,
        })
        .collect();
    let (count, asked) = (asked.len() as u32, asked.as_ptr());
    let mut size = 0;
    // SAFETY: there is room for what it says.
    unsafe {
        match TdhGetPropertySize(record, 0, 0, count, asked, &mut size) {
            0 => {}
            error => return Err(error),
        }
        let mut data = vec![0; size as usize];
        match TdhGetProperty(record, 0, 0, count, asked, size, data.as_mut_ptr()) {
            0 => Ok(data),
            error => Err(error),
        }
    }
}

fn map_of(record: &Record, name: &str) -> Result<Vec<u8>, u32> {
    let name = wide(name);
    // SAFETY: there is room for what it says.
    ask(|target, size| unsafe { TdhGetEventMapInformation(record, name.as_ptr(), target, size) })
}

/// How it is shown, and how much of the data it was.
fn format(kinds: (u16, u16), length: u16, map: &[u8], data: &[u8]) -> Result<(String, u16), u32> {
    let map = if map.is_empty() { null() } else { map.as_ptr() };
    let (input, output) = kinds;
    let (mut room, mut used) = (0, 0);
    let size = data.len() as u16;
    let mut target = Vec::new();
    loop {
        // SAFETY: there is room for what it says.
        let result = unsafe {
            TdhFormatProperty(
                null(),
                map,
                8,
                input,
                output,
                length,
                size,
                data.as_ptr(),
                &mut room,
                target.as_mut_ptr(),
                &mut used,
            )
        };
        match result {
            0 => break,
            INSUFFICIENT_BUFFER if target.is_empty() => target = vec![0; room as usize / 2],
            error => return Err(error),
        }
    }
    target.pop();
    Ok((String::from_utf16_lossy(&target), used))
}

/// All the values of an event, one after another, as the programs that show traces do.
fn show(record: &Record) -> Result<Vec<String>, u32> {
    let information = information(record)?;
    // SAFETY: the record says how much there is.
    let data = unsafe { std::slice::from_raw_parts(record.data, record.data_size.into()) };
    let mut walk = Walk {
        record,
        information: &information,
        rest: data,
        numbers: Vec::new(),
        lines: Vec::new(),
    };
    walk.go(0, number(&information, 104))?;
    if !walk.rest.is_empty() {
        let task = text(&information, 68);
        check(&format!("what {task} has left"), walk.rest.len(), 0);
    }
    Ok(walk.lines)
}

struct Walk<'a> {
    record: &'a Record,
    information: &'a [u8],
    rest: &'a [u8],
    numbers: Vec<(usize, u16)>,
    lines: Vec<String>,
}

impl Walk<'_> {
    fn go(&mut self, from: usize, count: usize) -> Result<(), u32> {
        for index in from..from + count {
            let own = &self.information[112 + 24 * index..];
            let (flags, name) = (number(own, 0), text_at(self.information, number(own, 4)));
            let amount = |value: u16, is_other: bool| match is_other {
                true => {
                    let found = self.numbers.iter().find(|one| one.0 == value.into());
                    found.map_or(0, |one| one.1)
                }
                false => value,
            };
            let times = amount(short(own, 16), flags & 4 != 0);
            let length = amount(short(own, 18), flags & 2 != 0);
            for _ in 0..times {
                if flags & 1 != 0 {
                    self.lines.push(format!("{name}:"));
                    self.go(short(own, 8).into(), short(own, 10).into())?;
                    continue;
                }
                let map = match number(own, 12) {
                    0 => Vec::new(),
                    place => map_of(self.record, &text_at(self.information, place))?,
                };
                let kinds = (short(own, 8), short(own, 10));
                // Nothing in the binary ones that say that they have nothing.
                if flags & 2 != 0 && length == 0 {
                    self.lines.push(format!("{name}="));
                    continue;
                }
                let (shown, used) = format(kinds, length, &map, self.rest)?;
                let (value, rest) = self.rest.split_at(used.into());
                if value.len() <= 2 && !value.is_empty() {
                    let value = value
                        .iter()
                        .rev()
                        .fold(0, |sum, byte| sum << 8 | u16::from(*byte));
                    self.numbers.push((index, value));
                }
                self.rest = rest;
                self.lines.push(format!("{name}={shown}"));
            }
        }
        Ok(())
    }
}

fn text_at(data: &[u8], place: usize) -> String {
    text(&[&(place as u32).to_le_bytes(), &data[4..]].concat(), 0)
}

// --- The sessions ---

fn start(name: &str, flags: u32) -> (u64, Box<Session>) {
    const NEEDS_GUID: u32 = 0x2_0000;
    // SAFETY: it is made of integers.
    let mut settings: Box<Session> = Box::new(unsafe { mem::zeroed() });
    settings.size = size_of::<Session>() as u32;
    (settings.flags, settings.clock, settings.mode) = (NEEDS_GUID, 1, 1);
    settings.enable = flags;
    settings.file_at = mem::offset_of!(Session, file) as u32;
    settings.name_at = mem::offset_of!(Session, name) as u32;
    let file = wide(FILE);
    settings.file[..file.len()].copy_from_slice(&file);
    let mut session = 0;
    // SAFETY: there is room for everything.
    let result = unsafe { StartTraceW(&mut session, wide(name).as_ptr(), &mut *settings) };
    check(&format!("the session {name}"), result, 0);
    (session, settings)
}

fn stop((session, mut settings): (u64, Box<Session>)) {
    // SAFETY: there is room for everything.
    let result = unsafe { ControlTraceW(session, null(), &mut *settings, 1) };
    check("it ends", result, 0);
}

type Callback = Box<dyn FnMut(&Record)>;

thread_local! {
    static CALLBACK: RefCell<Option<Callback>> = const { RefCell::new(None) };
}

extern "system" fn read_one(record: *const Record) {
    CALLBACK.with_borrow_mut(|callback| {
        // SAFETY: it is valid during the call.
        if let (Some(callback), Some(record)) = (callback, unsafe { record.as_ref() }) {
            callback(record);
        }
    });
}

fn read(callback: impl FnMut(&Record) + 'static) {
    CALLBACK.set(Some(Box::new(callback)));
    let file = wide(FILE);
    // SAFETY: it is made of integers and pointers, and the path is valid during the calls.
    unsafe {
        let mut log: Log = mem::zeroed();
        (log.file, log.mode) = (file.as_ptr(), 0x1000_0000);
        log.callback = Some(read_one);
        let trace = OpenTraceW(&mut log);
        check("it is read", ProcessTrace(&trace, 1, null(), null()), 0);
        CloseTrace(trace);
    }
    CALLBACK.set(None);
    _ = fs::remove_file(FILE);
}

fn write(handle: u64, event: &Descriptor, pieces: &[(&[u8], u32)]) -> u32 {
    let pieces: Vec<_> = pieces
        .iter()
        .map(|(data, kind)| Piece {
            at: data.as_ptr() as u64,
            size: data.len() as u32,
            kind: *kind,
        })
        .collect();
    // SAFETY: the pieces are valid during the call.
    unsafe { EventWrite(handle, event, pieces.len() as u32, pieces.as_ptr()) }
}

// --- What is tested ---

fn load() {
    let units = wide(XML);
    let units = &units[..units.len() - 1];
    let mut data = vec![0xFF, 0xFE];
    data.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    fs::write(MANIFEST, data).expect("the manifest");
    let path = |text: &str| wide(text);
    // SAFETY: the paths end in a null.
    unsafe {
        check("a manifest", TdhLoadManifest(path(MANIFEST).as_ptr()), 0);
        let absent = TdhLoadManifest(path(r"C:\Pruebas\nada.man").as_ptr());
        check("one that there is not", absent, 2);
        fs::write(r"C:\Pruebas\bad.man", "<a><b></a>").expect("the other one");
        let bad = TdhLoadManifest(path(r"C:\Pruebas\bad.man").as_ptr());
        check("one that is not right", bad, 1465);
        let binary = TdhLoadManifestFromBinary(path(MANIFEST).as_ptr());
        check("a compiled one", binary, NOT_SUPPORTED);
    }
}

fn providers() {
    // SAFETY: there is room for what it says, here and in the rest.
    let all = ask(|target, size| unsafe { TdhEnumerateProviders(target, size) }).unwrap();
    let names: Vec<_> = (0..number(&all, 0))
        .map(|at| text(&all, 8 + 24 * at + 20))
        .collect();
    let expected = ["Windows Kernel Trace", "Windrost-Test"].map(String::from);
    check("the providers", names, expected.to_vec());
    let fields = |guid: Guid, kind: u32| {
        let all = ask(|target, size| unsafe {
            TdhEnumerateProviderFieldInformation(&guid, kind, target, size)
        })?;
        let one = |at: usize| {
            let at = 8 + 16 * at;
            let value = u64::from_le_bytes(all[at + 8..at + 16].try_into().unwrap());
            (text(&all, at), text(&all, at + 4), value)
        };
        Ok::<_, u32>((0..number(&all, 0)).map(one).collect::<Vec<_>>())
    };
    let own = |name: &str, message: &str, value| (name.to_owned(), message.to_owned(), value);
    let keywords = vec![
        own("Read", "It reads", 1),
        own("Write", "", 2),
        own("Other", "", 4),
    ];
    check("its keywords", fields(OWN, 0), Ok(keywords));
    let opcodes = vec![own("Half", "Halfway", 7 << 16 | 20)];
    check("its opcodes", fields(OWN, 4), Ok(opcodes));
    check("an unknown one", fields(LOGGING, 0), Err(NOT_FOUND));
    let kernel = fields(KERNEL, 0).unwrap_or_default();
    let process = own("EVENT_TRACE_FLAG_PROCESS", "", 1);
    check("those of the kernel", kernel.first(), Some(&process));
    let some =
        ask(|target, size| unsafe { TdhQueryProviderFieldInformation(&OWN, 6, 0, target, size) });
    check("two of them", some.map(|all| number(&all, 0)), Ok(2));

    let all = ask(|target, size| unsafe { TdhEnumerateManifestProviderEvents(&OWN, target, size) });
    let all = all.unwrap();
    check("its events", number(&all, 0), 2);
    check(
        "the first one",
        all[8..16].to_vec(),
        vec![1, 0, 0, 17, 17, 20, 7, 0],
    );
    let event = Descriptor {
        id: 2,
        version: 3,
        level: 3,
        ..Descriptor::default()
    };
    let told =
        ask(|target, size| unsafe { TdhGetManifestEventInformation(&OWN, &event, target, size) });
    check(
        "the second one",
        told.map(|all| (text(&all, 56), number(&all, 100))),
        Ok(("Warning".into(), 0)),
    );
}

fn with_manifest() {
    // `mc.exe` puts the bit of the channel in the keywords.
    let event = Descriptor {
        id: 1,
        version: 0,
        channel: 17,
        level: 17,
        opcode: 20,
        task: 7,
        keyword: 3 | 1 << 62,
    };
    let mut handle = 0;
    let session = start("Windrost schemas", 0);
    let name: Vec<u8> = wide("año")
        .iter()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    let mut data = [&[2, 0, 0x1F, 0, 0, 0, 0xFF, 0, 0, 0][..], &name].concat();
    data.extend([2, 0, 0, 0, 5, 0, 0, 0, 3, 0xAB, 0, 0xCD]);
    data.extend([0xFF, 0xFF, 0xFF, 0xFF, 1, 0, 2, 0, 0, 0, 0xFE, 0xFF]);
    // 2026-01-01T10:20:30.456Z
    data.extend((134_116_992_000_000_000_i64 + 372_304_560_000).to_le_bytes());
    data.extend([0x01, 0xBB]);
    data.extend(OWN);
    data.extend([0xFF, 0xFF, 0xFF, 0x0F]);
    // SAFETY: the provider is valid.
    unsafe {
        EventRegister(&OWN, 0, 0, &mut handle);
        EnableTraceEx2(session.0, &OWN, 1, 255, 0, 0, 0, 0);
        check("it is written", write(handle, &event, &[(&data, 0)]), 0);
        let half = &data[..20];
        check("and half of it", write(handle, &event, &[(half, 0)]), 0);
        EventUnregister(handle);
    }
    stop(session);
    let mut count = 0;
    read(move |record| {
        if record.provider != OWN {
            return;
        }
        count += 1;
        if count == 2 {
            check(
                "one that is cut",
                property(record, &[("Code", 0)]),
                Err(15005),
            );
            return;
        }
        let about = information(record).unwrap();
        check("its provider", about[..16].to_vec(), OWN.to_vec());
        check("its source", number(&about, 48), 0);
        let texts = [52, 56, 60, 64, 68, 72, 76, 80].map(|at| text(&about, at));
        let expected = [
            "Windrost-Test",
            "Very fine",
            "Windrost-Test/Operational",
            "It reads",
            "Copying",
            "Halfway",
            "%3 is copied",
            "The provider",
        ];
        check("its names", texts, expected.map(String::from));
        let expected = [
            "Count=2",
            "Values=0x1F",
            "Values=0xFF",
            "Name=año",
            "Mode=Fast",
            "Bits=One | Four",
            "Size=3",
            "Bytes=AB00CD",
            "Points:",
            "X=-1",
            "Y=1",
            "Points:",
            "X=2",
            "Y=-2",
            "When=2026-01-01T10:20:30.456Z",
            "Port=443",
            "Id={11112222-3333-4444-5555-666677778888}",
            "Code=Unknown Win32 Error code: 0xFFFFFFF",
        ];
        let shown = show(record).unwrap_or_default();
        check("its values", shown, expected.map(String::from).to_vec());
        let one = |path: &[(&str, u32)]| property(record, path);
        check(
            "one of a list",
            one(&[("Values", 1)]),
            Ok(vec![0xFF, 0, 0, 0]),
        );
        let whole = vec![0x1F, 0, 0, 0, 0xFF, 0, 0, 0];
        check("a whole list", one(&[("Values", u32::MAX)]), Ok(whole));
        check("beyond the list", one(&[("Values", 2)]), Err(NOT_FOUND));
        check(
            "one inside",
            one(&[("Points", 1), ("Y", 0)]),
            Ok(vec![0xFE, 0xFF]),
        );
        check("binary", one(&[("Bytes", 0)]), Ok(vec![0xAB, 0, 0xCD]));
        check("one without name", one(&[("Nada", 0)]), Err(NOT_FOUND));
        check(
            "a map that there is not",
            map_of(record, "Nada"),
            Err(NOT_FOUND),
        );
    });
}

fn with_trace_logging() {
    /// The size goes first, with itself.
    fn sized(data: &[&[u8]]) -> Vec<u8> {
        let data = data.concat();
        [&(data.len() as u16 + 2).to_le_bytes()[..], &data].concat()
    }
    let traits = sized(&[b"Windrost.Logging\0"]);
    let schema = sized(&[
        // The tag of the event is 0x200000.
        &[1],
        b"Happened\0",
        // A number shown in base 16, with a tag.
        b"number\0\x88\x84\x01",
        b"list\0\x46",
        b"group\0\x98\x02",
        b"inside\0\x17",
        b"address\0\x88\x08",
        b"bytes\0\x0E",
        b"three\0\x24\x03\x00",
        b"last\0\x82\x23",
    ]);
    let data = [
        &0xABCD_u32.to_le_bytes()[..],
        &[2, 0, 7, 0, 8, 0],
        &[2, 0, b'o', b'k'],
        &[192, 168, 1, 2],
        &[2, 0, 0x12, 0x34],
        &[1, 2, 3],
        "ñ\0".as_bytes(),
    ]
    .concat();
    let event = Descriptor {
        channel: 11,
        level: 5,
        opcode: 1,
        ..Descriptor::default()
    };
    let session = start("Windrost schemas", 0);
    let mut handle = 0;
    // SAFETY: the provider and its description are valid.
    unsafe {
        EventRegister(&LOGGING, 0, 0, &mut handle);
        let told = EventSetInformation(handle, 2, traits.as_ptr(), traits.len() as u32);
        check("the provider is described", told, 0);
        EnableTraceEx2(session.0, &LOGGING, 1, 255, 0, 0, 0, 0);
        let pieces: [(&[u8], u32); 3] = [(&traits, 2), (&schema, 1), (&data, 0)];
        check("it is written", write(handle, &event, &pieces), 0);
        let cut: [(&[u8], u32); 3] = [(&traits, 2), (&schema[..20], 1), (&data, 0)];
        check("another with half of it", write(handle, &event, &cut), 0);
        EventUnregister(handle);
    }
    stop(session);
    let mut count = 0;
    read(move |record| {
        if record.provider != LOGGING {
            return;
        }
        count += 1;
        if count == 2 {
            check("half a description", information(record), Err(NOT_FOUND));
            return;
        }
        let about = information(record).unwrap();
        check("its source", number(&about, 48), 3);
        let texts = [52, 56, 68, 72, 92].map(|at| text(&about, at));
        let expected = [
            "Windrost.Logging",
            "Verbose",
            "Happened",
            "Start",
            "Happened",
        ];
        check("its names", texts, expected.map(String::from));
        check("its tag", number(&about, 108) >> 4, 0x20_0000);
        check("that of the first one", number(&about, 112 + 20), 0x20_0000);
        let expected = [
            "number=0xABCD",
            "list.Count=",
            "list=7",
            "list=8",
            "group:",
            "inside=ok",
            "address=192.168.1.2",
            "bytes.Length=",
            "bytes=1234",
            "three=1",
            "three=2",
            "three=3",
            "last=ñ",
        ];
        let shown = show(record).unwrap_or_default();
        check("its values", shown, expected.map(String::from).to_vec());
        let inside = property(record, &[("group", 0), ("inside", 0)]);
        check("one inside", inside, Ok(vec![2, 0, b'o', b'k']));
    });
}

fn with_kernel() {
    // Processes, threads, images, switches, files, disk, calls and pages.
    const FLAGS: u32 = 0x1 | 0x2 | 0x4 | 0x10 | 0x80 | 0x100 | 0x200 | 0x1000 | 0x200_0000;
    let session = start("NT Kernel Logger", FLAGS);
    let done = Command::new(env::current_exe().unwrap())
        .arg("child")
        .status();
    check("a program", done.unwrap().code(), Some(7));
    stop(session);
    let (mut count, mut wrong, mut processes) = (0, Vec::new(), Vec::new());
    let is_done = std::rc::Rc::new(RefCell::new((0, Vec::new(), Vec::new())));
    let target = is_done.clone();
    read(move |record| {
        let about = match information(record) {
            Ok(about) => about,
            Err(error) => {
                wrong.push((record.provider[0], record.descriptor.opcode, error));
                return;
            }
        };
        let name = format!("{}/{}", text(&about, 68), text(&about, 72));
        // The first one has the names behind.
        if name.starts_with("EventTrace/") {
            return;
        }
        count += 1;
        match show(record) {
            Ok(shown) if name == "Process/Start" => processes.push(shown),
            Ok(_) => {}
            Err(error) => wrong.push((record.provider[0], record.descriptor.opcode, error)),
        }
        *target.borrow_mut() = (count, mem::take(&mut wrong), processes.clone());
    });
    let (count, wrong, processes) = is_done.take();
    check("there are many", count > 100, true);
    check("all are known", wrong, Vec::new());
    let is_it = |one: &Vec<String>| {
        one.iter()
            .any(|line| line == "ImageFileName=event_schemas.exe")
    };
    let own = processes.iter().find(|one| is_it(one));
    check("the program is there", own.is_some(), true);
    println!("{:#?}", own);
}

fn formats() {
    let show = |kinds, length, data: &[u8]| format(kinds, length, &[], data).map(|one| one.0);
    let text = |text: &str| Ok(text.to_owned());
    check(
        "a float",
        show((11, 11), 0, &1.5_f32.to_le_bytes()),
        text("1.500000"),
    );
    check(
        "a SID",
        show((19, 1), 0, &[1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0]),
        text("S-1-5-18"),
    );
    let six = [0x20, 1, 0xD, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    check("IPv6", show((14, 24), 16, &six), text("2001:db8::1"));
    let socket = [2, 0, 0, 80, 10, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    check("a socket", show((14, 25), 16, &socket), text("10.0.0.1:80"));
    let access = show((8, 30), 0, &5_u32.to_le_bytes()).unwrap_or_default();
    check(
        "an error",
        access.is_empty() || access.starts_with("Unknown"),
        false,
    );
    println!("{access}");
    check("what does not fit", show((8, 8), 0, &[1, 2]), Err(15005));
    check("no such type", show((99, 0), 0, &[1, 2]), Err(87));
}

fn main() -> ExitCode {
    if env::args().nth(1).as_deref() == Some("child") {
        return ExitCode::from(7);
    }
    fs::create_dir_all(r"C:\Pruebas").expect("the folder");
    load();
    providers();
    formats();
    with_manifest();
    with_trace_logging();
    with_kernel();
    // SAFETY: the path ends in a null.
    let gone = unsafe { TdhUnloadManifest(wide(MANIFEST).as_ptr()) };
    check("without the manifest", gone, 0);
    let all = ask(|target, size| unsafe { TdhEnumerateManifestProviderEvents(&OWN, target, size) });
    check("nothing is known", all, Err(NOT_FOUND));
    let wrong = WRONG.load(SeqCst);
    println!("event schemas: {wrong} wrong");
    ExitCode::from((wrong != 0) as u8)
}
