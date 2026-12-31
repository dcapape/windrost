//! Test of `mstask.dll`, the objects of the scheduled tasks before Windows Vista. It makes tasks,
//! so it is only for windrost: it must never be among the ones that are compared with Windows.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use std::{env, fs, thread};
use windows::Win32::Foundation::{
    S_OK, SCHED_S_TASK_HAS_NOT_RUN, SCHED_S_TASK_NOT_SCHEDULED, SYSTEMTIME,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile,
};
use windows::Win32::System::TaskScheduler::*;
use windows::core::{Interface, PCWSTR, PWSTR, Result, w};

const LIMIT: Duration = Duration::from_secs(60);
const FILE: &str = r"C:\Users\usuario\old-task.txt";
static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, Relaxed);
        println!("{what}: WRONG, {found:?} and not {expected:?}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Takes one that has been given, and releases it.
fn taken(text: PWSTR) -> String {
    // SAFETY: it ends in a null, and whoever receives it releases it.
    unsafe {
        let found = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        found
    }
}

fn names(scheduler: &ITaskScheduler) -> Result<Vec<String>> {
    let mut all = Vec::new();
    // SAFETY: the pointers are valid during the calls, and what is given is released.
    unsafe {
        let list = scheduler.Enum()?;
        loop {
            let (mut some, mut count) = (std::ptr::null_mut(), 0);
            let code = list.Next(2, &mut some, &mut count);
            for at in 0..count as usize {
                all.push(taken(*some.add(at)));
            }
            CoTaskMemFree(Some(some.cast()));
            if code != S_OK {
                return Ok(all);
            }
        }
    }
}

fn test() -> Result<()> {
    _ = fs::remove_file(FILE);
    let own = env::current_exe().unwrap_or_default();
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let scheduler: ITaskScheduler = CoCreateInstance(&CLSID_CTaskScheduler, None, CLSCTX_ALL)?;
        let name = w!("old test");
        _ = scheduler.Delete(name);
        let item = scheduler.NewWorkItem(name, &CLSID_CTask, &ITask::IID)?;
        let task: ITask = item.cast()?;
        check(
            "not yet there",
            task.GetStatus()?,
            SCHED_S_TASK_NOT_SCHEDULED,
        );
        let program = wide(&own.display().to_string());
        task.SetApplicationName(PCWSTR(program.as_ptr()))?;
        task.SetParameters(w!("note \"some text\""))?;
        task.SetComment(w!("what it does"))?;
        task.SetPriority(0x80)?;
        task.SetMaxRunTime(120_000)?;
        task.SetFlags(TASK_FLAG_HIDDEN | TASK_FLAG_RUN_ONLY_IF_LOGGED_ON)?;
        task.SetWorkItemData(4, [1, 2, 3, 250].as_ptr())?;

        let (mut at, mut trigger) = (9, None);
        task.CreateTrigger(&mut at, &mut trigger)?;
        let trigger = trigger.expect("one");
        check("the first trigger", at, 0);
        let mut data = TASK_TRIGGER::default();
        trigger.GetTrigger(&mut data)?;
        check(
            "as it is born",
            (data.TriggerType, data.rgFlags, data.Type.Daily.DaysInterval),
            (TASK_TIME_TRIGGER_DAILY, TASK_TRIGGER_FLAG_DISABLED, 1),
        );
        data.rgFlags = 0;
        (data.wBeginYear, data.wBeginMonth, data.wBeginDay) = (2030, 1, 7);
        (data.wStartHour, data.wStartMinute) = (9, 30);
        data.TriggerType = TASK_TIME_TRIGGER_WEEKLY;
        data.Type.Weekly = WEEKLY {
            WeeksInterval: 1,
            rgfDaysOfTheWeek: 0b10010,
        };
        trigger.SetTrigger(&data)?;
        data.wBeginMonth = 13;
        check("a wrong date", trigger.SetTrigger(&data).is_err(), true);
        check(
            "it has a text",
            taken(trigger.GetTriggerString()?).is_empty(),
            false,
        );

        let file: IPersistFile = task.cast()?;
        check("it has changed", file.IsDirty(), S_OK);
        file.Save(PCWSTR::null(), true)?;
        check("it no longer has", file.IsDirty() == S_OK, false);
        let place = taken(file.GetCurFile()?);
        check("its file", Path::new(&place).is_file(), true);
        let is_there = names(&scheduler)?.contains(&"old test.job".to_owned());
        check("it is in the list", is_there, true);
        let again = scheduler.NewWorkItem(name, &CLSID_CTask, &ITask::IID);
        check(
            "not twice",
            again.err().map(|error| error.code().0 as u32),
            Some(0x8007_0050),
        );

        // As it is read again.
        let item = scheduler.Activate(w!("old test.job"), &ITask::IID)?;
        let task: ITask = item.cast()?;
        check(
            "the comment",
            taken(task.GetComment()?).as_str(),
            "what it does",
        );
        check(
            "the parameters",
            taken(task.GetParameters()?).as_str(),
            "note \"some text\"",
        );
        check("the priority", task.GetPriority()?, 0x80);
        check("the limit", task.GetMaxRunTime()?, 120_000);
        check(
            "the flags",
            task.GetFlags()?,
            TASK_FLAG_HIDDEN | TASK_FLAG_RUN_ONLY_IF_LOGGED_ON,
        );
        let (mut size, mut kept) = (0, std::ptr::null_mut());
        task.GetWorkItemData(&mut size, &mut kept)?;
        let found = std::slice::from_raw_parts(kept, size as usize).to_vec();
        CoTaskMemFree(Some(kept.cast()));
        check("its data", found, vec![1, 2, 3, 250]);
        let mut next = SYSTEMTIME::default();
        task.GetNextRunTime(&mut next)?;
        // The 7th of January of 2030 is a Monday.
        check(
            "the next time",
            [
                next.wYear,
                next.wMonth,
                next.wDay,
                next.wHour,
                next.wMinute,
                next.wDayOfWeek,
            ],
            [2030, 1, 7, 9, 30, 1],
        );
        let (mut count, mut times) = (3, std::ptr::null_mut());
        task.GetRunTimes(&next, std::ptr::null(), &mut count, &mut times)?;
        let days: Vec<u16> = (0..count as usize)
            .map(|at| (*times.add(at)).wDay)
            .collect();
        CoTaskMemFree(Some(times.cast()));
        check("the next ones", days, vec![7, 10, 14]);

        check(
            "it has not run",
            task.GetStatus()?,
            SCHED_S_TASK_HAS_NOT_RUN,
        );
        task.Run()?;
        let start = Instant::now();
        while !Path::new(FILE).exists() && start.elapsed() < LIMIT {
            thread::sleep(Duration::from_millis(100));
        }
        while task.GetStatus()? == windows::Win32::Foundation::SCHED_S_TASK_RUNNING
            && start.elapsed() < LIMIT
        {
            thread::sleep(Duration::from_millis(100));
        }
        let written = fs::read_to_string(FILE).unwrap_or_default();
        check("it runs", written.as_str(), "some text");
        check("its code", task.GetExitCode()?, 5);
        scheduler.Delete(name)?;
        let gone = scheduler.Activate(name, &ITask::IID).is_err();
        check("it is deleted", gone, true);
    }
    Ok(())
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    if let [_, text] = &arguments[..] {
        _ = fs::write(FILE, text);
        std::process::exit(5);
    }
    if let Err(error) = test() {
        check("the objects", error.to_string(), String::new());
    }
    println!("old tasks: {} wrong", WRONG.load(Relaxed));
}
