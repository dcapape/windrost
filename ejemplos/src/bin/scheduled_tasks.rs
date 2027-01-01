//! Test of the scheduled tasks: with `schtasks`, with the objects of `taskschd.dll` and waiting for
//! them to start on their own. It writes in the registry and in the folder of the tasks, so it is
//! only for windrost: it must never be among the ones that are compared with Windows.
//!
//! What the tasks open is also this program, with other arguments.

#[path = "../by_name.rs"]
mod by_name;
#[path = "../limited.rs"]
mod limited;

use by_name::Named;
use std::ffi::c_void;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Output};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use std::{env, fs, thread};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface, Result};

const LIMIT: Duration = Duration::from_secs(60);
const FOLDER: &str = r"C:\Users\usuario\scheduled-tasks";
const HIGH: u32 = 0x3000;
const MEDIUM: u32 = 0x2000;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetTokenInformation(
        token: isize,
        class: u32,
        data: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
}

/// The integrity level of this program.
fn level() -> u32 {
    let (mut data, mut needed) = ([0u64; 8], 0);
    // SAFETY: the pointers are valid during the call. The number is the last thing that there is.
    unsafe {
        GetTokenInformation(-4, 25, data.as_mut_ptr().cast(), 64, &mut needed);
        *data.as_ptr().cast::<u32>().add(needed as usize / 4 - 1)
    }
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, Relaxed);
        println!("{what}: WRONG, {found:?} and not {expected:?}");
    }
}

fn wait(mut is_done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < LIMIT {
        if is_done() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

fn text(output: &Output) -> String {
    let whole = [&output.stdout[..], &output.stderr[..]].concat();
    String::from_utf8_lossy(&whole).trim().to_owned()
}

fn schtasks(arguments: &[&str]) -> (i32, String) {
    match Command::new("schtasks").args(arguments).output() {
        Ok(output) => (output.status.code().unwrap_or(-1), text(&output)),
        Err(error) => (-1, error.to_string()),
    }
}

fn note(name: &str) -> PathBuf {
    PathBuf::from(FOLDER).join(name)
}

/// What a task has left written, waiting for it.
fn left(name: &str) -> String {
    let file = note(name);
    wait(|| fs::read_to_string(&file).is_ok_and(|text| text.ends_with('\n')));
    fs::read_to_string(&file)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// The command line with which a task opens this program.
fn line(rest: &str) -> String {
    let own = env::current_exe().unwrap_or_default();
    format!("\"{}\" {rest}", own.display())
}

fn field(name: &str, wanted: &str) -> String {
    let (_, text) = schtasks(&["/query", "/tn", name, "/v", "/fo", "list"]);
    let mut lines = text.lines().filter_map(|line| line.split_once(':'));
    // Some of the names have a colon.
    let found = lines.find(|(name, _)| *name == wanted);
    found.map_or(String::new(), |(_, value)| value.trim().to_owned())
}

fn commands() {
    let (code, said) = schtasks(&[
        "/create",
        "/tn",
        "once",
        "/tr",
        &line("note once"),
        "/sc",
        "daily",
    ]);
    check(
        "it is created",
        (code, said.as_str()),
        (
            0,
            "SUCCESS: The scheduled task \"once\" has successfully been created.",
        ),
    );
    let xml = fs::read(r"C:\Windows\System32\Tasks\once").unwrap_or_default();
    check(
        "it is a file in UTF-16",
        xml.starts_with(&[0xFF, 0xFE, b'<', 0]),
        true,
    );
    check("it is ready", field("once", "Status").as_str(), "Ready");
    check(
        "it has not run",
        field("once", "Last Run Time").as_str(),
        "N/A",
    );
    check("it runs", schtasks(&["/run", "/tn", r"\Once"]).0, 0);
    check("without rights", left("once"), format!("{MEDIUM:#x}"));
    wait(|| field("once", "Status") == "Ready");
    check("its result", field("once", "Last Result").as_str(), "7");

    let high = [
        "/create",
        "/tn",
        r"group\high",
        "/tr",
        &line("note high"),
        "/sc",
        "onstart",
        "/rl",
        "highest",
    ];
    check("one with rights", schtasks(&high).0, 0);
    check(
        "in a folder",
        fs::metadata(r"C:\Windows\System32\Tasks\group\high").is_ok(),
        true,
    );
    schtasks(&["/run", "/tn", r"group\high"]);
    check("it has them", left("high"), format!("{HIGH:#x}"));

    let stays = [
        "/create",
        "/tn",
        "stays",
        "/tr",
        &line("stay"),
        "/sc",
        "monthly",
        "/ru",
        "SYSTEM",
    ];
    check("one of the system", schtasks(&stays).0, 0);
    schtasks(&["/run", "/tn", "stays"]);
    check(
        "it is running",
        field("stays", "Status").as_str(),
        "Running",
    );
    check("it is ended", schtasks(&["/end", "/tn", "stays"]).0, 0);
    check(
        "it ends",
        wait(|| field("stays", "Status") == "Ready"),
        true,
    );
    check(
        "how it ended",
        field("stays", "Last Result").as_str(),
        "267014",
    );
    let (code, said) = schtasks(&["/end", "/tn", "stays"]);
    check(
        "again",
        (code, said.as_str()),
        (1, "ERROR: There is no running instance of the task."),
    );

    check(
        "it is disabled",
        schtasks(&["/change", "/tn", "stays", "/disable"]).0,
        0,
    );
    check("so it says", field("stays", "Status").as_str(), "Disabled");
    check("and does not run", schtasks(&["/run", "/tn", "stays"]).0, 1);
    let (_, table) = schtasks(&["/query", "/fo", "csv", "/nh"]);
    let names: Vec<&str> = table
        .lines()
        .filter_map(|line| line.split('"').nth(1))
        .collect();
    check("the list", names, vec![r"\group\high", r"\once", r"\stays"]);
    let missing = schtasks(&["/query", "/tn", "nothing"]);
    check(
        "one that is not there",
        (missing.0, missing.1.as_str()),
        (1, "ERROR: The system cannot find the file specified."),
    );
    check(
        "an event",
        schtasks(&["/create", "/tn", "x", "/tr", "x", "/sc", "onevent"]).0,
        1,
    );
}

/// What a program without rights can and cannot do. Returns how many are wrong.
fn user() -> u32 {
    let create = |more: &[&str]| {
        let own = line("note own");
        let first = ["/create", "/f", "/tn", "own", "/tr", &own];
        schtasks(&[&first[..], more].concat()).0
    };
    check("a user creates one", create(&["/sc", "daily"]), 0);
    // As in Windows it can ask for them, but here it then runs without them.
    check(
        "asking for rights",
        create(&["/sc", "daily", "/rl", "highest"]),
        0,
    );
    check("running it", schtasks(&["/run", "/tn", "own"]).0, 0);
    check("it does not have them", left("own"), format!("{MEDIUM:#x}"));
    check(
        "nor of the system",
        create(&["/sc", "daily", "/ru", "SYSTEM"]),
        1,
    );
    check("nor for turning on", create(&["/sc", "onstart"]), 1);
    check("for when they come in", create(&["/sc", "onlogon"]), 0);
    let high = [
        ("run", "/run"),
        ("change", "/change"),
        ("delete", "/delete"),
    ];
    for (what, option) in high {
        let more = if what == "change" { "/enable" } else { "/f" };
        // It runs as the same user, who only needs to see it for that.
        let is_run = what == "run";
        let more: &[&str] = if is_run { &[] } else { &[more] };
        let all = [&[option, "/tn", r"group\high"][..], more].concat();
        let code = i32::from(!is_run);
        check(&format!("{what} one with rights"), schtasks(&all).0, code);
    }
    let file = r"C:\Windows\System32\Tasks\group\high";
    check("nor write its file", fs::write(file, "x").is_err(), true);
    check(
        "a user deletes one",
        schtasks(&["/delete", "/f", "/tn", "own"]).0,
        0,
    );
    WRONG.load(Relaxed)
}

fn objects() -> Result<()> {
    let empty = VARIANT::default();
    // SAFETY: they are the calls of COM, with pointers to what is here.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_ALL)?;
        check(
            "before connecting",
            service.GetFolder(&"\\".into()).is_err(),
            true,
        );
        service.Connect(&empty, &empty, &empty, &empty)?;
        let root = service.GetFolder(&"\\".into())?;
        let definition = service.NewTask(0)?;
        let mut answer = BSTR::new();
        definition
            .RegistrationInfo()?
            .SetDescription(&"With objects".into())?;
        let settings = definition.Settings()?;
        settings.SetDisallowStartIfOnBatteries(false.into())?;
        settings.SetMultipleInstances(TASK_INSTANCES_PARALLEL)?;
        settings.SetExecutionTimeLimit(&"PT5M".into())?;
        let triggers = definition.Triggers()?;
        let weekly: IWeeklyTrigger = triggers.Create(TASK_TRIGGER_WEEKLY)?.cast()?;
        weekly.SetDaysOfWeek(0b10)?;
        weekly.SetStartBoundary(&"2030-01-01T09:00:00".into())?;
        weekly.Repetition()?.SetInterval(&"PT1H".into())?;
        weekly.StartBoundary(&mut answer)?;
        check("a date", answer.to_string().as_str(), "2030-01-01T09:00:00");
        check(
            "a wrong one",
            weekly.SetEndBoundary(&"x".into()).is_err(),
            true,
        );
        // Once it is registered.
        triggers.Create(TASK_TRIGGER_REGISTRATION)?;
        let event: IEventTrigger = triggers.Create(TASK_TRIGGER_EVENT)?.cast()?;
        event.SetSubscription(
            &"<QueryList><Query Path=\"System\"><Select>*[System[EventID=1]]</Select></Query></QueryList>"
                .into(),
        )?;
        let values = event.ValueQueries()?;
        values.Create(&"one".into(), &"Event/System/EventID".into())?;
        values.Create(&"two".into(), &"Event/System/Level".into())?;
        values.Remove(1)?;
        let mut count = 0;
        event.ValueQueries()?.Count(&mut count)?;
        check("the values of an event", count, 1);
        values.get_Item(1)?.Name(&mut answer)?;
        check("and which", answer.to_string().as_str(), "two");
        let session = triggers.Create(TASK_TRIGGER_SESSION_STATE_CHANGE)?;
        let session: ISessionStateChangeTrigger = session.cast()?;
        session.SetStateChange(TASK_SESSION_LOCK)?;
        let mut change = TASK_CONSOLE_CONNECT;
        session.StateChange(&mut change)?;
        check("one of the session", change, TASK_SESSION_LOCK);
        let action: IExecAction = definition.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
        let own = env::current_exe().unwrap_or_default();
        action.SetPath(&own.display().to_string().into())?;
        action.SetArguments(&"note object $(Arg0)".into())?;
        let task = root.RegisterTaskDefinition(
            &"object".into(),
            &definition,
            TASK_CREATE_OR_UPDATE.0,
            &empty,
            &empty,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &empty,
        )?;
        check("its path", task.Path()?.to_string().as_str(), r"\object");
        check(
            "it runs on being registered",
            left("object"),
            format!("{MEDIUM:#x}"),
        );
        check("its next time", task.NextRunTime()?.fract(), 0.375);
        wait(|| task.State().is_ok_and(|state| state == TASK_STATE_READY));
        check("its result", task.LastTaskResult()?, 7);
        _ = fs::remove_file(note("object"));
        task.Run(&VARIANT::from("given"))?;
        check(
            "with what it is given",
            left("object"),
            format!("{MEDIUM:#x} given"),
        );
        let again = task.Definition()?;
        again.RegistrationInfo()?.Description(&mut answer)?;
        check(
            "its description",
            answer.to_string().as_str(),
            "With objects",
        );
        let mut count = 0;
        again.Triggers()?.Count(&mut count)?;
        check("its triggers", count, 4);
        check(
            "the first",
            again
                .Triggers()?
                .get_Item(1)?
                .cast::<IWeeklyTrigger>()
                .is_ok(),
            true,
        );
        let all: IEnumVARIANT = root.GetTasks(0)?._NewEnum()?.cast()?;
        let (mut found, mut names) = ([VARIANT::default()], Vec::new());
        while all.Next(&mut found, &mut 0).is_ok() {
            // It is what the list has inside.
            let one = found[0].Anonymous.Anonymous.Anonymous.pdispVal.as_ref();
            let Some(one) = one else { break };
            names.push(one.cast::<IRegisteredTask>()?.Name()?.to_string());
            found = [VARIANT::default()];
        }
        check("all of them", names.join(" ").as_str(), "object once stays");
        root.DeleteTask(&"object".into(), 0)?;
        check(
            "it is deleted",
            root.GetTask(&"object".into()).is_err(),
            true,
        );
    }
    Ok(())
}

/// One that starts on its own, a little after being created, and deletes itself.
/// The same as a script: with the name of the class and those of its members.
fn by_name() -> Result<()> {
    const NAME: &str = "mi-os by name";
    let service = Named::create("Schedule.Service")?;
    let code = |result: Result<VARIANT>| result.err().map_or(0, |error| error.code().0 as u32);
    let root = [VARIANT::from("\\")];
    check(
        "before connecting",
        code(service.get("GetFolder", &root)),
        0x8007_04E3,
    );
    service.get("Connect", &[])?;
    let is_connected = bool::try_from(&service.get("connected", &[])?)?;
    check("connected, in lowercase", is_connected, true);
    check(
        "a name that is not there",
        code(service.get("Nothing", &[])),
        0x8002_0006,
    );
    check(
        "too few arguments",
        code(service.get("GetFolder", &[])),
        0x8002_000E,
    );
    check(
        "too many arguments",
        code(service.get("NewTask", &[0.into(), 0.into()])),
        0x8002_000E,
    );
    check(
        "an argument that makes no sense",
        code(service.get("NewTask", &["x".into()])),
        0x8002_0005,
    );
    let folder = service.object("GetFolder", &root)?;
    let task = service.object("NewTask", &[0.into()])?;
    let information = task.object("RegistrationInfo", &[])?;
    information.put("Description", "Hecha por su nombre")?;
    let settings = task.object("Settings", &[])?;
    settings.put("StartWhenAvailable", true)?;
    // Scripts leave numbers in texts, and the other way round.
    settings.put("Priority", "5")?;
    check(
        "a number",
        i32::try_from(&settings.get("Priority", &[])?)?,
        5,
    );
    let trigger = task
        .object("Triggers", &[])?
        .object("Create", &[2.into()])?;
    trigger.put("StartBoundary", "2030-01-02T03:04:05")?;
    trigger.put("DaysInterval", 3)?;
    let days = i32::try_from(&trigger.get("DaysInterval", &[])?)?;
    check("a short number", days, 3);
    let kind = i32::try_from(&trigger.get("Type", &[])?)?;
    check("what all the triggers have", kind, 2);
    let action = task.object("Actions", &[])?.object("Create", &[0.into()])?;
    action.put(
        "Path",
        env::current_exe()
            .unwrap_or_default()
            .display()
            .to_string()
            .as_str(),
    )?;
    action.put("Arguments", "note by-name")?;
    let nothing = VARIANT::default;
    let done = folder.object(
        "RegisterTaskDefinition",
        &[
            NAME.into(),
            task.0.clone().into(),
            6.into(),
            nothing(),
            nothing(),
            3.into(),
        ],
    )?;
    let text = |object: &Named, name: &str| -> Result<String> {
        Ok(BSTR::try_from(&object.get(name, &[])?)?.to_string())
    };
    check("its path", text(&done, "Path")?, format!("\\{NAME}"));
    let xml = text(&done, "Xml")?;
    check("its description", xml.contains("Hecha por su nombre"), true);
    check(
        "its days",
        xml.contains("<DaysInterval>3</DaysInterval>"),
        true,
    );
    let next = done.get("NextRunTime", &[])?;
    // SAFETY: all of them have a type.
    check("a date", unsafe { next.Anonymous.Anonymous.vt.0 }, 7);
    let all = folder.object("GetTasks", &[0.into()])?;
    let is_there = all.object("Item", &[NAME.into()]).is_ok();
    check("in the list", is_there, true);
    let every: IEnumVARIANT = all.unknown("_NewEnum")?.cast()?;
    let mut one = [VARIANT::default()];
    let mut count = 0;
    // SAFETY: the pointers are valid during the call.
    unsafe { every.Next(&mut one, &mut count).ok()? };
    check("going through them", count, 1);
    done.get("Run", &[nothing()])?;
    check("it runs", left("by-name").is_empty(), false);
    folder.get("DeleteTask", &[NAME.into(), 0.into()])?;
    let code = code(folder.get("GetTask", &[NAME.into()]));
    check("the failure of a function", code, 0x8007_0002);
    Ok(())
}

fn on_time() {
    let file = note("timed.xml");
    let own = env::current_exe().unwrap_or_default();
    let start = ordenes::tasks::now() + 5;
    let date = ordenes::tasks::time::write_date;
    let xml = format!(
        "<?xml version=\"1.0\"?><Task version=\"1.2\"><Triggers><TimeTrigger>\
         <StartBoundary>{}</StartBoundary><EndBoundary>{}</EndBoundary></TimeTrigger></Triggers>\
         <Settings><DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter></Settings><Actions><Exec>\
         <Command>{}</Command><Arguments>note timed</Arguments></Exec></Actions></Task>",
        date(start),
        date(start + 5),
        own.display(),
    );
    check("its definition", fs::write(&file, xml).is_ok(), true);
    let made = schtasks(&[
        "/create",
        "/tn",
        "timed",
        "/xml",
        &file.display().to_string(),
    ]);
    check("from a file", made.0, 0);
    check(
        "it starts on its own",
        left("timed"),
        format!("{MEDIUM:#x}"),
    );
    let late = ordenes::tasks::now() - start;
    check("when it is its time", (0..15).contains(&late), true);
    let is_gone = || schtasks(&["/query", "/tn", "timed"]).0 == 1;
    check("and is deleted", wait(is_gone), true);
}

fn test() {
    _ = fs::create_dir_all(FOLDER);
    commands();
    WRONG.fetch_add(limited::run_as_user(), Relaxed);
    if let Err(error) = objects() {
        check("the objects", error.to_string(), String::new());
    }
    if let Err(error) = by_name() {
        check("by name", error.to_string(), String::new());
    }
    by_event();
    on_time();
    for name in ["once", "stays"] {
        check("deleting", schtasks(&["/delete", "/f", "/tn", name]).0, 0);
    }
    println!("tasks: {} wrong", WRONG.load(Relaxed));
}

/// After turning on: the one that was left for that has to have run.
/// Those that start because of an event of the log, and what is written of all of them.
fn by_event() {
    let which = "*[System[Provider[@Name='tasks test'] and EventID=77]]";
    let made = [
        "/create",
        "/tn",
        "on event",
        "/tr",
        &line("note event"),
        "/sc",
        "onevent",
        "/ec",
        "Application",
        "/mo",
        which,
    ];
    check("one for an event", schtasks(&made).0, 0);
    check(
        "as it is shown",
        field("on event", "Schedule Type").as_str(),
        "When an event occurs",
    );
    // One that takes something of the event.
    let own = env::current_exe().unwrap_or_default();
    let xml = format!(
        "<Task version=\"1.2\"><Triggers><EventTrigger><Subscription>&lt;QueryList&gt;&lt;Query \
         Id=\"0\" Path=\"Application\"&gt;&lt;Select Path=\"Application\"&gt;{}&lt;/Select&gt;\
         &lt;/Query&gt;&lt;/QueryList&gt;</Subscription><ValueQueries><Value name=\"which\">\
         Event/System/EventID</Value><Value name=\"text\">Event/EventData/Data</Value>\
         </ValueQueries></EventTrigger></Triggers><Actions><Exec><Command>{}</Command>\
         <Arguments>note values $(which) $(text)</Arguments></Exec></Actions></Task>",
        which.replace("77", "78"),
        own.display(),
    );
    let file = note("values.xml");
    _ = fs::write(&file, xml);
    let file = file.display().to_string();
    let made = schtasks(&["/create", "/tn", "values", "/xml", &file]);
    check("one with its values", made.0, 0);
    let bad = schtasks(&[
        "/create",
        "/tn",
        "bad",
        "/tr",
        "cmd",
        "/sc",
        "onevent",
        "/ec",
        "Application",
        "/mo",
        "*[",
    ]);
    check("a wrong query is not", bad.0, 1);
    let write = |id: &str| {
        let kind = [
            "/so",
            "tasks test",
            "/t",
            "information",
            "/l",
            "application",
        ];
        let rest = ["/id", id, "/d", "hello there"];
        let written = Command::new("eventcreate").args(kind).args(rest).output();
        check(
            "an event",
            written.is_ok_and(|output| output.status.success()),
            true,
        );
    };
    write("76");
    write("77");
    write("78");
    let high = format!("{HIGH:#x}");
    let medium = format!("{MEDIUM:#x}");
    let event = left("event");
    check(
        "it starts with its event",
        event == high || event == medium,
        true,
    );
    let values = left("values");
    check(
        "and with its values",
        values.split_once(' ').map(|two| two.1),
        Some("78 hello there"),
    );
    let history = |id: u32, name: &str| {
        let query = format!("*[System[EventID={id}] and EventData[Data='\\{name}']]");
        let log = "Microsoft-Windows-TaskScheduler/Operational";
        let found = Command::new("wevtutil")
            .args(["qe", log, &format!("/q:{query}")])
            .output();
        found.map_or(0, |found| text(&found).matches("<Event ").count())
    };
    // It is written when it has ended.
    wait(|| history(102, "on event") > 0);
    for id in [106, 108, 100, 129, 200, 201, 102] {
        check(&format!("its history has {id}"), history(id, "on event"), 1);
    }
    check(
        "deleting",
        schtasks(&["/delete", "/f", "/tn", "on event"]).0,
        0,
    );
    check("which is also written", history(141, "on event"), 1);
    check(
        "deleting",
        schtasks(&["/delete", "/f", "/tn", "values"]).0,
        0,
    );
}

fn restarted() {
    // With `run=`, `services.exe` is not opened until somebody asks it for something.
    check(
        "it is still there",
        schtasks(&["/query", "/tn", r"group\high"]).0,
        0,
    );
    check("it runs on turning on", left("high"), format!("{HIGH:#x}"));
    check(
        "it is deleted",
        schtasks(&["/delete", "/f", "/tn", r"group\high"]).0,
        0,
    );
    println!("tasks: {} wrong", WRONG.load(Relaxed));
}

/// Opens `taskschd.msc`, as whoever writes its name in `cmd`, and waits until it is closed. What is
/// done in it comes from outside, with the keyboard: running and disabling the chosen task, and
/// creating another one, `made`, which opens `cmd` every day.
fn window() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    }
    let is_open = || {
        let class: Vec<u16> = "MMCMainFrame\0".encode_utf16().collect();
        // SAFETY: the name ends in a null.
        let window = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        window != 0
    };
    _ = fs::remove_dir_all(FOLDER);
    fs::create_dir_all(FOLDER).unwrap();
    let own = line("note window");
    let create = |name: &str, when: &[&str]| {
        let all = [&["/create", "/tn", name, "/tr", &own, "/sc"], when].concat();
        check("creating it", schtasks(&all).0, 0);
    };
    create(
        "for the window",
        &["weekly", "/d", "MON,FRI", "/st", "09:30"],
    );
    create(r"mi-os\inside", &["minute", "/mo", "10"]);
    let cmd = Command::new("cmd").args(["/c", "taskschd.msc"]).spawn();
    check("it opens", wait(is_open), true);
    println!("tasks window: open");
    while is_open() {
        thread::sleep(Duration::from_millis(50));
    }
    _ = cmd.unwrap().wait();
    check(
        "run from the window",
        wait(|| note("window").exists()),
        true,
    );
    let (_, all) = schtasks(&["/query", "/tn", "for the window", "/fo", "list"]);
    check("disabled from the window", all.contains("Disabled"), true);
    let (code, made) = schtasks(&["/query", "/tn", "made", "/v", "/fo", "list"]);
    check("created from the window", code, 0);
    check("every day", made.contains("Every 1 day(s)"), true);
    check("with its program", made.contains("cmd"), true);
    check(
        "with a second trigger from its properties",
        made.contains("When the session changes"),
        true,
    );
    let folder = r"C:\Windows\System32\Tasks\folder";
    check("a folder", fs::remove_dir(folder).is_ok(), true);
    for name in ["for the window", r"mi-os\inside", "made"] {
        check(
            "deleting it",
            schtasks(&["/delete", "/tn", name, "/f"]).0,
            0,
        );
    }
    println!("tasks window: {} wrong", WRONG.load(Relaxed));
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    match arguments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["note", name, rest @ ..] => {
            let text = format!("{:#x} {}", level(), rest.join(" "));
            _ = fs::write(note(name), format!("{}\n", text.trim_end()));
            return ExitCode::from(7);
        }
        ["window"] => window(),
        ["stay"] => thread::sleep(10 * LIMIT),
        ["user"] => return ExitCode::from(user() as u8),
        ["restart"] if fs::exists(note("high")).unwrap_or(false) => {
            restarted();
            _ = Command::new("shutdown").args(["/s", "/t", "0"]).status();
            thread::sleep(LIMIT);
        }
        ["restart"] => {
            _ = fs::create_dir_all(FOLDER);
            let own = line("note high");
            let made = [
                "/create",
                "/tn",
                r"group\high",
                "/tr",
                &own,
                "/sc",
                "onstart",
                "/rl",
                "highest",
            ];
            check("one for turning on", schtasks(&made).0, 0);
            // So that whoever starts again knows it.
            _ = fs::write(note("high"), "");
            _ = Command::new("shutdown").args(["/r", "/t", "0"]).status();
            thread::sleep(LIMIT);
        }
        _ => test(),
    }
    ExitCode::SUCCESS
}
