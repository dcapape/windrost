//! Test of the scheduled tasks: with `schtasks`, with the objects of `taskschd.dll` and waiting for
//! them to start on their own. It writes in the registry and in the folder of the tasks, so it is
//! only for mi-os: it must never be among the ones that are compared with Windows.
//!
//! What the tasks open is also this program, with other arguments.

#[path = "../limited.rs"]
mod limited;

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
    check(
        "not with rights",
        create(&["/sc", "daily", "/rl", "highest"]),
        1,
    );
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
        let more: &[&str] = if what == "run" { &[] } else { &[more] };
        let all = [&[option, "/tn", r"group\high"][..], more].concat();
        check(&format!("nor {what} one with rights"), schtasks(&all).0, 1);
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
        check(
            "those of events",
            triggers.Create(TASK_TRIGGER_EVENT).is_err(),
            true,
        );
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
        check("its triggers", count, 2);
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
    on_time();
    for name in ["once", "stays"] {
        check("deleting", schtasks(&["/delete", "/f", "/tn", name]).0, 0);
    }
    println!("tasks: {} wrong", WRONG.load(Relaxed));
}

/// After turning on: the one that was left for that has to have run.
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
