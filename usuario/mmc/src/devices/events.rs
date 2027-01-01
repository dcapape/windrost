//! What has happened to a device, from the event log. It is asked for with `wevtapi`, as in Windows.

use super::words;
use crate::native::Window;
use crate::rows::{Cell, Row, Thing};
use ordenes::events::{DEVICES, Event, messages};
use ordenes::registry::{until_null, wide};
use ordenes::tasks::xml::Node;
use std::ptr::{null, null_mut};

/// More are not looked for.
const MOST: usize = 200;

#[link(name = "wevtapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn EvtQuery(session: usize, channel: *const u16, query: *const u16, flags: u32) -> usize;
    fn EvtNext(
        results: usize,
        count: u32,
        target: *mut usize,
        timeout: u32,
        flags: u32,
        given: *mut u32,
    ) -> i32;
    fn EvtRender(
        context: usize,
        event: usize,
        flags: u32,
        size: u32,
        target: *mut u16,
        used: *mut u32,
        count: *mut u32,
    ) -> i32;
    fn EvtClose(handle: usize) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        window: usize,
        verb: *const u16,
        file: *const u16,
        arguments: *const u16,
        folder: *const u16,
        show: i32,
    ) -> isize;
}

struct Handle(usize);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is from here, and nobody else has it.
        unsafe { EvtClose(self.0) };
    }
}

/// Those of one device, for `EvtQuery` and for the Event Viewer.
fn query(id: &str) -> String {
    let quote = if id.contains('\'') { '"' } else { '\'' };
    format!("*[EventData[Data[@Name='DeviceInstanceId']={quote}{id}{quote}]]")
}

/// The newest one first.
pub fn of(id: &str) -> Vec<Event> {
    const CHANNEL: u32 = 1;
    const BACKWARDS: u32 = 0x200;
    const FOREVER: u32 = u32::MAX;
    let (channel, query) = (wide(DEVICES), wide(&query(id)));
    let mut found = Vec::new();
    // SAFETY: the texts end in a null and the pointers are valid.
    unsafe {
        let results = EvtQuery(0, channel.as_ptr(), query.as_ptr(), CHANNEL | BACKWARDS);
        if results == 0 {
            return found;
        }
        let results = Handle(results);
        let (mut event, mut given) = (0, 0);
        while found.len() < MOST
            && EvtNext(results.0, 1, &mut event, FOREVER, 0, &mut given) != 0
            && given == 1
        {
            found.extend(read(&Handle(event)));
        }
    }
    found
}

fn read(event: &Handle) -> Option<Event> {
    const XML: u32 = 1;
    let (mut used, mut count) = (0, 0);
    // SAFETY: the sizes are those of the buffers. The first time, there is none.
    let text = unsafe {
        EvtRender(0, event.0, XML, 0, null_mut(), &mut used, &mut count);
        let mut text = vec![0; used as usize / 2 + 1];
        let size = size_of_val(&text[..]) as u32;
        let target = text.as_mut_ptr();
        if EvtRender(0, event.0, XML, size, target, &mut used, &mut count) == 0 {
            return None;
        }
        text
    };
    Event::from_node(&Node::parse(&until_null(&text))?)
}

pub fn row(at: usize, event: &Event) -> Row {
    let mut what = messages::task_text(event).to_owned();
    if what.is_empty() {
        what = messages::text_or_data(event).replace(['\r', '\n'], " ");
    }
    let more = ["ServiceName", "DriverName"];
    let mut more = more.iter().filter_map(|name| event.value(name));
    if let Some(more) = more.find(|value| !value.is_empty()) {
        what += &format!(" ({more})");
    }
    Row {
        thing: Thing(at.to_string()),
        cells: vec![Cell(words::date(event.time, true)), Cell(what)],
        image: -1,
        time: 0,
    }
}

const VIEWER: &str = "eventvwr.exe";

pub fn has_viewer() -> bool {
    let folder = std::env::var("SystemRoot").unwrap_or_default();
    std::path::Path::new(&folder)
        .join("System32")
        .join(VIEWER)
        .is_file()
}

/// Opens the Event Viewer with only those of that device.
pub fn open_viewer(window: Window, id: &str) {
    const NORMAL: i32 = 1;
    let query = query(id).replace('"', "\\\"");
    let arguments = wide(&format!("/c:{DEVICES} /f:\"{query}\""));
    // SAFETY: all the texts end in a null.
    unsafe {
        ShellExecuteW(
            window.0,
            null(),
            wide(VIEWER).as_ptr(),
            arguments.as_ptr(),
            null(),
            NORMAL,
        );
    }
}
