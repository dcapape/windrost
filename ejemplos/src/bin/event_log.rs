//! Test of the event log: with the functions of `advapi32`, with those of `wevtapi.dll` and with
//! `wevtutil` and `eventcreate`. It writes in it, so it is only for windrost: it must never be among
//! the ones that are compared with Windows.

#[path = "../limited.rs"]
mod limited;

use std::ffi::c_void;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

#[link(name = "advapi32")]
unsafe extern "system" {
    fn BackupEventLogW(log: usize, path: *const u16) -> i32;
    fn ClearEventLogW(log: usize, path: *const u16) -> i32;
    fn CloseEventLog(log: usize) -> i32;
    fn DeregisterEventSource(log: usize) -> i32;
    fn GetNumberOfEventLogRecords(log: usize, count: *mut u32) -> i32;
    fn GetOldestEventLogRecord(log: usize, oldest: *mut u32) -> i32;
    fn NotifyChangeEventLog(log: usize, event: usize) -> i32;
    fn OpenBackupEventLogW(machine: *const u16, path: *const u16) -> usize;
    fn OpenEventLogW(machine: *const u16, name: *const u16) -> usize;
    fn ReadEventLogW(
        log: usize,
        flags: u32,
        from: u32,
        target: *mut u8,
        room: u32,
        done: *mut u32,
        needed: *mut u32,
    ) -> i32;
    fn RegisterEventSourceW(machine: *const u16, source: *const u16) -> usize;
    fn ReportEventW(
        log: usize,
        kind: u16,
        category: u16,
        id: u32,
        user: *const u8,
        count: u16,
        size: u32,
        texts: *const *const u16,
        data: *const u8,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: usize) -> i32;
    fn CreateEventW(security: usize, manual: i32, set: i32, name: usize) -> usize;
    fn GetLastError() -> u32;
    fn WaitForSingleObject(handle: usize, limit: u32) -> u32;
}

type Callback = unsafe extern "system" fn(u32, *mut c_void, usize) -> u32;

#[link(name = "wevtapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn EvtClose(handle: usize) -> i32;
    fn EvtCreateBookmark(xml: *const u16) -> usize;
    fn EvtCreateRenderContext(count: u32, paths: *const *const u16, flags: u32) -> usize;
    fn EvtFormatMessage(
        publisher: usize,
        event: usize,
        id: u32,
        count: u32,
        values: usize,
        flags: u32,
        room: u32,
        target: *mut u16,
        used: *mut u32,
    ) -> i32;
    fn EvtNext(
        results: usize,
        count: u32,
        target: *mut usize,
        limit: u32,
        flags: u32,
        given: *mut u32,
    ) -> i32;
    fn EvtOpenChannelEnum(session: usize, flags: u32) -> usize;
    fn EvtNextChannelPath(list: usize, room: u32, target: *mut u16, used: *mut u32) -> i32;
    fn EvtQuery(session: usize, path: *const u16, query: *const u16, flags: u32) -> usize;
    fn EvtRender(
        context: usize,
        event: usize,
        flags: u32,
        room: u32,
        target: *mut c_void,
        used: *mut u32,
        count: *mut u32,
    ) -> i32;
    fn EvtSeek(results: usize, at: i64, bookmark: usize, limit: u32, flags: u32) -> i32;
    fn EvtSubscribe(
        session: usize,
        signal: usize,
        path: *const u16,
        query: *const u16,
        bookmark: usize,
        context: *mut c_void,
        callback: Option<Callback>,
        flags: u32,
    ) -> usize;
    fn EvtUpdateBookmark(bookmark: usize, event: usize) -> i32;
}

const SOURCE: &str = "mi-os test";
const FOLDER: &str = r"C:\Users\usuario\event-log";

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

fn last() -> u32 {
    // SAFETY: it only returns a number.
    unsafe { GetLastError() }
}

fn done(result: i32) -> Result<(), u32> {
    match result {
        0 => Err(last()),
        _ => Ok(()),
    }
}

fn run(program: &str, arguments: &[&str]) -> (i32, String) {
    match Command::new(program).args(arguments).output() {
        Ok(output) => {
            let whole = [&output.stdout[..], &output.stderr[..]].concat();
            let text = String::from_utf8_lossy(&whole).trim().to_owned();
            (output.status.code().unwrap_or(-1), text)
        }
        Err(error) => (-1, error.to_string()),
    }
}

fn has(what: &str, (code, text): (i32, String), expected: i32, words: &[&str]) {
    if code == expected && words.iter().all(|word| text.contains(word)) {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, SeqCst);
        println!("{what}: WRONG, {code}: {text}\n  and not {expected}: {words:?}");
    }
}

fn report(kind: u16, id: u32, texts: &[&str], data: &[u8]) -> Result<(), u32> {
    let source = wide(SOURCE);
    let texts: Vec<Vec<u16>> = texts.iter().map(|text| wide(text)).collect();
    let pointers: Vec<*const u16> = texts.iter().map(|text| text.as_ptr()).collect();
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let log = RegisterEventSourceW(null(), source.as_ptr());
        if log == 0 {
            return Err(last());
        }
        let result = done(ReportEventW(
            log,
            kind,
            3,
            id,
            null(),
            pointers.len() as u16,
            data.len() as u32,
            pointers.as_ptr(),
            data.as_ptr(),
        ));
        DeregisterEventSource(log);
        result
    }
}

fn number(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn text_at(data: &[u8], at: usize) -> String {
    let units = data[at..].as_chunks().0.iter();
    let units = units.map(|pair| u16::from_le_bytes(*pair));
    String::from_utf16_lossy(&units.take_while(|unit| *unit != 0).collect::<Vec<_>>())
}

/// The records of a log, from the newest one.
fn backwards(log: usize) -> Vec<Vec<u8>> {
    const SEQUENTIAL_BACKWARDS: u32 = 9;
    let mut all = Vec::new();
    let mut data = vec![0; 4096];
    loop {
        let (mut used, mut needed) = (0, 0);
        // SAFETY: what fits is stated.
        let read = unsafe {
            let room = data.len() as u32;
            let target = data.as_mut_ptr();
            ReadEventLogW(
                log,
                SEQUENTIAL_BACKWARDS,
                0,
                target,
                room,
                &mut used,
                &mut needed,
            )
        };
        match done(read) {
            Ok(()) => {
                let mut at = 0;
                while at < used as usize {
                    let size = number(&data, at) as usize;
                    all.push(data[at..at + size].to_vec());
                    at += size;
                }
            }
            Err(122) => data.resize(needed as usize, 0),
            Err(error) => {
                check("  and then there are no more", error, 38);
                return all;
            }
        }
    }
}

fn classic() {
    check(
        "an event is written",
        report(2, 0x8000_0007, &["one", "two"], &[1, 2, 3]),
        Ok(()),
    );
    let source = wide("Security");
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let log = RegisterEventSourceW(null(), source.as_ptr());
        check(
            "that of security is not for the programs",
            (log, last()),
            (0, 5),
        );
        check(
            "one that is not open",
            done(DeregisterEventSource(0x1234)),
            Err(6),
        );
        let name = wide("Application");
        let log = OpenEventLogW(null(), name.as_ptr());
        let all = backwards(log);
        let newest = &all[0];
        check("its number", number(newest, 20), 0x8000_0007);
        check("its kind and its texts", number(newest, 24), 2 | 2 << 16);
        check("its category", number(newest, 28) as u16, 3);
        check("its source", text_at(newest, 56), SOURCE.into());
        let texts = number(newest, 36) as usize;
        check("its first text", text_at(newest, texts), "one".into());
        check("its second text", text_at(newest, texts + 8), "two".into());
        let data = number(newest, 52) as usize;
        check("its data", newest[data..data + 3].to_vec(), vec![1, 2, 3]);
        check("its mark", number(newest, 4), 0x654C_664C);
        check(
            "its size, again",
            number(newest, newest.len() - 4),
            newest.len() as u32,
        );

        let (mut count, mut oldest) = (0, 0);
        GetNumberOfEventLogRecords(log, &mut count);
        GetOldestEventLogRecord(log, &mut oldest);
        check("how many there are", count as usize, all.len());
        check("the last number", number(newest, 8), oldest + count - 1);

        // One that is told.
        let event = CreateEventW(0, 0, 0, 0);
        check("being told", done(NotifyChangeEventLog(log, event)), Ok(()));
        thread::sleep(Duration::from_millis(500));
        check("  nothing yet", WaitForSingleObject(event, 0), 258);
        report(4, 8, &["three"], &[]).unwrap();
        check("  now", WaitForSingleObject(event, 20_000), 0);
        CloseHandle(event);

        let copy = format!(r"{FOLDER}\copy.evt");
        let path = wide(&copy);
        check("a copy", done(BackupEventLogW(log, path.as_ptr())), Ok(()));
        check(
            "not twice",
            done(BackupEventLogW(log, path.as_ptr())),
            Err(80),
        );
        let other = OpenBackupEventLogW(null(), path.as_ptr());
        let copied = backwards(other);
        check("it has all of them", copied.len(), all.len() + 1);
        check("and they are the same", &copied[1], &all[0]);
        check(
            "a copy is not cleared",
            done(ClearEventLogW(other, null())),
            Err(6),
        );
        CloseEventLog(other);
        check("closing", done(CloseEventLog(log)), Ok(()));
        check("only once", done(CloseEventLog(log)), Err(6));
    }
}

fn query(channel: &str, query: &str, flags: u32) -> usize {
    let (channel, query) = (wide(channel), wide(query));
    // SAFETY: the texts end in a null.
    unsafe { EvtQuery(0, channel.as_ptr(), query.as_ptr(), flags) }
}

fn next(results: usize) -> Option<usize> {
    let (mut event, mut given) = (0, 0);
    // SAFETY: there is room for one.
    match done(unsafe { EvtNext(results, 1, &mut event, 0, 0, &mut given) }) {
        Ok(()) => Some(event),
        Err(259) => None,
        Err(error) => {
            check("the next one", error, 259);
            None
        }
    }
}

fn xml(event: usize, flags: u32) -> String {
    let (mut used, mut count) = (0, 0);
    // SAFETY: the first time it only says how much it needs.
    unsafe {
        EvtRender(0, event, flags, 0, null_mut(), &mut used, &mut count);
        let mut data = vec![0u8; used as usize];
        let target = data.as_mut_ptr().cast();
        match EvtRender(0, event, flags, used, target, &mut used, &mut count) {
            0 => format!("error {}", last()),
            _ => text_at(&data, 0),
        }
    }
}

fn message(event: usize, flags: u32) -> String {
    let mut used = 0;
    // SAFETY: the same.
    unsafe {
        EvtFormatMessage(0, event, 0, 0, 0, flags, 0, null_mut(), &mut used);
        let mut text = vec![0u16; used as usize];
        let target = text.as_mut_ptr();
        match EvtFormatMessage(0, event, 0, 0, 0, flags, used, target, &mut used) {
            0 => format!("error {}", last()),
            _ => String::from_utf16_lossy(&text[..text.len() - 1]),
        }
    }
}

static TOLD: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn told(action: u32, context: *mut c_void, event: usize) -> u32 {
    let is_right = action == 1 && context as usize == 77 && xml(event, 1).contains("<Data>four<");
    TOLD.fetch_add(if is_right { 1 } else { 100 }, SeqCst);
    0
}

fn modern() {
    let own = format!("*[System[Provider[@Name='{SOURCE}'] and Level<=4]]");
    let results = query("Application", &own, 0x101);
    let first = next(results).expect("there are two");
    let text = xml(first, 1);
    let is_whole = text.contains("<EventID Qualifiers='32768'>7</EventID>")
        && text.contains("<Data>one</Data><Data>two</Data><Binary>010203</Binary>")
        && text.contains("<Channel>Application</Channel>");
    check("its XML", (is_whole, text.as_str()), (true, text.as_str()));
    let second = next(results).expect("there are two");
    check(
        "the second one",
        xml(second, 1).contains("<Data>three</Data>"),
        true,
    );
    check("no more", next(results), None);
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let mark = EvtCreateBookmark(null());
        check("a bookmark", done(EvtUpdateBookmark(mark, first)), Ok(()));
        let saved = xml(mark, 2);
        check("its text", saved.contains("Channel='Application'"), true);
        check(
            "to the first one",
            done(EvtSeek(results, 0, 0, 0, 1)),
            Ok(()),
        );
        check("which is there", next(results).is_some(), true);
        check(
            "to the bookmark",
            done(EvtSeek(results, 1, mark, 0, 4)),
            Ok(()),
        );
        let again = next(results).map(|event| xml(event, 1));
        check("and one more", again, Some(xml(second, 1)));

        // The values: the number of the source and one of its texts.
        let paths = [
            "Event/System/EventID",
            "Event/EventData/Data",
            "Event/Nothing",
        ]
        .map(wide);
        let pointers = paths.each_ref().map(|path| path.as_ptr());
        let context = EvtCreateRenderContext(3, pointers.as_ptr(), 0);
        let mut values = [0u64; 64];
        let (mut used, mut count) = (0, 0);
        let target = values.as_mut_ptr().cast();
        let given = EvtRender(context, first, 0, 512, target, &mut used, &mut count);
        check("the values", (done(given), count), (Ok(()), 3));
        check("a number", (values[0], values[1] >> 32), (7, 6));
        let text = values[2] as *const u16;
        let text = std::slice::from_raw_parts(text, 3);
        check("a text", String::from_utf16_lossy(text), "one".into());
        check("nothing", values[5] >> 32, 0);
        check("its level", message(first, 2).is_empty(), false);
        EvtClose(context);

        // Being told of the new ones.
        let channel = wide("Application");
        let wanted = wide("*[System[EventID=9]]");
        let callback: Option<Callback> = Some(told);
        let (path, wanted) = (channel.as_ptr(), wanted.as_ptr());
        let own = EvtSubscribe(0, 0, path, wanted, 0, 77 as *mut c_void, callback, 1);
        check("a subscription", own != 0, true);
        report(4, 10, &["other"], &[]).unwrap();
        report(4, 9, &["four"], &[]).unwrap();
        let start = Instant::now();
        while TOLD.load(SeqCst) == 0 && start.elapsed() < Duration::from_secs(30) {
            thread::sleep(Duration::from_millis(50));
        }
        check("it is told of one", TOLD.load(SeqCst), 1);
        EvtClose(own);
        report(4, 9, &["four"], &[]).unwrap();
        thread::sleep(Duration::from_millis(500));
        check("and of none when it is closed", TOLD.load(SeqCst), 1);

        let signal = CreateEventW(0, 0, 0, 0);
        let own = EvtSubscribe(0, signal, path, wanted, 0, null_mut(), None, 2);
        check("with an event", WaitForSingleObject(signal, 20_000), 0);
        let found = (0..3).map(|_| next(own).is_some());
        check(
            "which has the old ones",
            found.collect::<Vec<_>>(),
            [true, true, false].into(),
        );
        EvtClose(own);

        let list = EvtOpenChannelEnum(0, 0);
        let (mut names, mut name) = (Vec::new(), [0u16; 128]);
        while EvtNextChannelPath(list, 128, name.as_mut_ptr(), &mut used) != 0 {
            names.push(String::from_utf16_lossy(&name[..used as usize - 1]));
        }
        let is_there = |name: &str| names.iter().any(|own| own == name);
        let known = ["Application", "System", "Security"].map(is_there);
        check("the channels", known, [true; 3]);
    }
    check(
        "one that is not there",
        (query("Nothing", "*", 1), last()),
        (0, 15007),
    );
    check(
        "a wrong query",
        (query("System", "*[", 1), last()),
        (0, 15001),
    );
}

fn commands() {
    let wevtutil = |arguments: &[&str]| run("wevtutil", arguments);
    has(
        "el",
        wevtutil(&["el"]),
        0,
        &["Application", "TaskScheduler/Operational"],
    );
    has(
        "gl",
        wevtutil(&["gl", "System"]),
        0,
        &["name: System", "maxSize: 20971520"],
    );
    has(
        "gli",
        wevtutil(&["gli", "Application"]),
        0,
        &["numberOfLogRecords: "],
    );
    let system = [
        "qe",
        "System",
        "/f:text",
        "/q:*[System[EventID=6005]]",
        "/c:1",
    ];
    has(
        "that it was turned on",
        wevtutil(&system),
        0,
        &["Source: EventLog", "was started"],
    );
    let create = |more: &[&str]| {
        let own = ["/T", "ERROR", "/ID", "100", "/D", "made by hand"];
        run("eventcreate", &[&own[..], more].concat())
    };
    has("eventcreate", create(&["/SO", "mine"]), 0, &["SUCCESS"]);
    has(
        "in the other log",
        create(&["/SO", "yours", "/L", "system"]),
        0,
        &["SUCCESS"],
    );
    has(
        "a source of another log",
        create(&["/SO", "yours"]),
        1,
        &["ERROR"],
    );
    let made = ["qe", "Application", "/rd:true", "/c:1", "/f:text"];
    let words = [
        "Event ID: 100",
        "Level: Error",
        "Source: mine",
        "made by hand",
    ];
    has("and it is there", wevtutil(&made), 0, &words);
    let copy = format!(r"{FOLDER}\copy.xml");
    has("epl", wevtutil(&["epl", "Application", &copy]), 0, &[]);
    has(
        "epl twice",
        wevtutil(&["epl", "Application", &copy]),
        80,
        &["Failed"],
    );
    let copied = ["qe", &copy, "/lf:true", "/rd:true", "/c:1"];
    has(
        "what it has",
        wevtutil(&copied),
        0,
        &["<Data>made by hand</Data>"],
    );
    has(
        "a wrong option",
        wevtutil(&["qe", "System", "/zz:1"]),
        87,
        &["Invalid option"],
    );
    has(
        "one that is not there",
        wevtutil(&["gl", "None"]),
        15007 & 0xFF,
        &["could not be found"],
    );

    // Services write what happens to them.
    let service = ["create", "logged", "binPath=", r"C:\Pruebas\nothing.exe"];
    has("a service", run("sc", &service), 0, &[]);
    has(
        "that does not start",
        run("sc", &["start", "logged"]),
        2,
        &[],
    );
    has("deleted", run("sc", &["delete", "logged"]), 0, &[]);
    let found = wevtutil(&["qe", "System", "/f:text", "/rd:true", "/c:2"]);
    let words = [
        "Event ID: 7045",
        "Event ID: 7000",
        "logged",
        "Service Control Manager",
    ];
    has("both are there", found, 0, &words);

    check("as a normal user", limited::run_as_user(), 0);

    has("sl", wevtutil(&["sl", "System", "/ms:2000000"]), 0, &[]);
    has(
        "it is rounded",
        wevtutil(&["gl", "System"]),
        0,
        &["maxSize: 2031616"],
    );
    has("cl", wevtutil(&["cl", "Application"]), 0, &[]);
    has(
        "it has none",
        wevtutil(&["gli", "Application"]),
        0,
        &["numberOfLogRecords: 0"],
    );
    let cleared = wevtutil(&["qe", "System", "/f:text", "/rd:true", "/c:1"]);
    has(
        "and that is written",
        cleared,
        0,
        &["Event ID: 104", "Application"],
    );
}

/// Those that are not administrators.
fn as_user() {
    let wevtutil = |arguments: &[&str]| run("wevtutil", arguments);
    let read = ["qe", "Application", "/c:1"];
    has("  reads", wevtutil(&read), 0, &["<Event "]);
    let denied = &["Access is denied."];
    has(
        "  does not clear",
        wevtutil(&["cl", "Application"]),
        5,
        denied,
    );
    has(
        "  nor read that of security",
        wevtutil(&["qe", "Security"]),
        5,
        denied,
    );
    has(
        "  nor change one",
        wevtutil(&["sl", "System", "/ms:9"]),
        5,
        denied,
    );
    check("  but writes", report(4, 12, &["user"], &[]), Ok(()));
}

/// More than fit: the oldest ones go.
fn full() {
    let set = run("wevtutil", &["sl", "Application", "/ms:1048576"]);
    has("a small log", set, 0, &[]);
    let long = "a".repeat(60_000);
    let written = (0..12).filter(|_| report(4, 11, &[&long], &[]).is_ok());
    check("many are written", written.count(), 12);
    let name = wide("Application");
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let log = OpenEventLogW(null(), name.as_ptr());
        let (mut count, mut oldest) = (0, 0);
        GetNumberOfEventLogRecords(log, &mut count);
        GetOldestEventLogRecord(log, &mut oldest);
        check("only some are left", (1..12).contains(&count), true);
        let all = backwards(log);
        check("and they can be read", all.len(), count as usize);
        check("with their numbers", number(all.last().unwrap(), 8), oldest);
        CloseEventLog(log);
    }
}

/// Opens the window, as whoever writes its name in `cmd`, and waits until it is closed. What is done
/// in it comes from outside, with the keyboard: filtering the log of the programs, saving what is
/// left as `kept.xml` and clearing it.
fn window() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    }
    let is_open = || {
        let class = wide("MMCMainFrame");
        // SAFETY: the name ends in a null.
        unsafe { FindWindowW(class.as_ptr(), null()) != 0 }
    };
    let wevtutil = |arguments: &[&str]| run("wevtutil", arguments);
    has("cl", wevtutil(&["cl", "Application"]), 0, &[]);
    let kinds = ["error", "warning", "information"];
    for (id, kind) in (101..).zip(kinds) {
        let id = id.to_string();
        let text = format!("Something of the window: {kind}");
        let all = ["/l", "application", "/so", "windowed", "/t", kind];
        let line = [&all[..], &["/id", &id, "/d", &text]].concat();
        has(kind, run("eventcreate", &line), 0, &[]);
    }
    // Changing what is audited is something that is noted in the log of security.
    for state in ["enable", "disable"] {
        let line = format!("/success:{state}");
        let all = ["/set", "/subcategory:File System", &line];
        has("auditpol", run("auditpol", &all), 0, &[]);
    }
    let cmd = Command::new("cmd").args(["/c", "eventvwr"]).spawn();
    let limit = Instant::now() + Duration::from_secs(30);
    while !is_open() && Instant::now() < limit {
        thread::sleep(Duration::from_millis(50));
    }
    println!(
        "events window: {}",
        if is_open() { "open" } else { "WRONG" }
    );
    while is_open() {
        thread::sleep(Duration::from_millis(50));
    }
    _ = cmd.expect("cmd").wait();
    // Where the dialog starts.
    let path = r"C:\Users\usuario\Documents\kept.xml";
    let kept = fs::read_to_string(path).unwrap_or_default();
    _ = fs::remove_file(path);
    let count = kept.matches("<Event ").count();
    let is_right = count == 1 && kept.contains(">101<");
    has(
        "only the filtered one is saved",
        (is_right.into(), kept),
        1,
        &[],
    );
    has(
        "cleared from the window",
        wevtutil(&["gli", "Application"]),
        0,
        &["numberOfLogRecords: 0"],
    );
    println!("events window: {} wrong", WRONG.load(SeqCst));
}

fn main() -> ExitCode {
    if env::args().nth(1).as_deref() == Some("user") {
        as_user();
        return ExitCode::from(WRONG.load(SeqCst) as u8);
    }
    _ = fs::remove_dir_all(FOLDER);
    fs::create_dir_all(FOLDER).expect("the folder");
    if env::args().nth(1).as_deref() == Some("window") {
        window();
        return ExitCode::from((WRONG.load(SeqCst) != 0) as u8);
    }
    classic();
    modern();
    commands();
    full();
    let wrong = WRONG.load(SeqCst);
    println!("event log: {wrong} wrong");
    ExitCode::from((wrong != 0) as u8)
}
