//! The event log: each channel is a file in `C:\Windows\System32\winevt\Logs`, with its events one
//! after another. They are not in the format of Windows, which is not one to add to little by
//! little: `wevtutil epl` writes them as XML.

use crate::{Client, audit};
use comun::nt::integrity::{self, HIGH};
use ordenes::events::messages::{AUDITING, CLEARED, LOG};
use ordenes::events::{
    APPLICATION, AUDIT_SUCCESS, CHANNEL_NOT_FOUND, CHANNELS, CHANNELS_KEY, CLASSIC, CLASSIC_KEY,
    DEVICES, Event, Info, SECURITY, SYSTEM, TASKS, is_modern, level, now,
};
use ordenes::manager::{Answer, Parts, Reader};
use ordenes::registry::{self, Path as Key, READ, WRITE};
use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const FOLDER: &str = r"C:\Windows\System32\winevt\Logs";
const ACCESS_DENIED: u32 = 5;
const INVALID_PARAMETER: u32 = 87;
const CHANNEL_DISABLED: u32 = 15038;
/// In front of each event, with its size.
const MARK: u32 = 0x7476_4F4D;
const HEAD: usize = 8;
/// The most that an event can take.
const LARGEST_EVENT: usize = 1 << 20;
/// The most that is answered at once.
const LARGEST_ANSWER: usize = 4 << 20;
const SMALLEST_LOG: u64 = 1 << 20;

struct Channel {
    name: String,
    file: Option<File>,
    path: PathBuf,
    /// Where each event starts. The first one is the number `oldest`.
    places: VecDeque<u64>,
    oldest: u64,
    size: u64,
    largest: u64,
    is_enabled: bool,
    is_classic: bool,
}

#[derive(Default)]
struct All {
    /// By their names in lowercase.
    channels: BTreeMap<String, Channel>,
    /// Those written since this was opened.
    count: u64,
    /// For the tasks that wait for one.
    recent: VecDeque<Event>,
}

static ALL: Mutex<Option<All>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();

type Guard = MutexGuard<'static, Option<All>>;

fn lock() -> Guard {
    let mut guard = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    guard.get_or_insert_with(load);
    guard
}

fn with<T>(act: impl FnOnce(&mut All) -> T) -> T {
    act(lock().as_mut().expect("`lock` fills it"))
}

fn key_of(name: &str) -> Option<(Key, bool)> {
    let classic = Key::parse(CLASSIC_KEY)?.child(name);
    if classic.open(READ).is_ok() || [APPLICATION, SECURITY, SYSTEM].contains(&name) {
        return Some((classic, true));
    }
    Some((Key::parse(CHANNELS_KEY)?.child(name), false))
}

impl Channel {
    /// Only what is whole counts: the machine may have been turned off in the middle.
    fn open(name: &str) -> Self {
        let file = format!("{}.log", name.replace('/', "%4"));
        let path = PathBuf::from(FOLDER).join(file);
        let mut new = Self {
            name: name.into(),
            file: None,
            path,
            places: VecDeque::new(),
            oldest: 1,
            size: 0,
            largest: if is_modern(name) { 10 << 20 } else { 20 << 20 },
            is_enabled: true,
            is_classic: !is_modern(name),
        };
        if let Some((key, is_classic)) = key_of(name) {
            new.is_classic = is_classic;
            let number = |name| {
                let value = key.open(READ).ok()?.value(name).ok()?;
                registry::number(value.kind, &value.data)
            };
            new.largest = number("MaxSize").unwrap_or(new.largest).max(SMALLEST_LOG);
            new.is_enabled = number("Enabled") != Some(0);
        }
        let options = |path: &PathBuf| {
            let mut options = OpenOptions::new();
            options.read(true).write(true).create(true).open(path)
        };
        let file = fs::create_dir_all(FOLDER).and_then(|()| options(&new.path));
        new.file = file.ok();
        new.index();
        new
    }

    fn index(&mut self) {
        let mut data = Vec::new();
        if let Some(file) = &mut self.file {
            _ = file.seek(SeekFrom::Start(0));
            _ = file.read_to_end(&mut data);
        }
        self.places.clear();
        let mut at = 0;
        while let Some(event) = event_at(&data[at..]) {
            if self.places.is_empty() {
                self.oldest = event.record;
            }
            self.places.push_back(at as u64);
            at += HEAD + size_at(&data[at..]).unwrap_or(0);
        }
        self.size = at as u64;
        if let Some(file) = &self.file
            && at < data.len()
        {
            _ = file.set_len(self.size);
        }
    }

    fn next(&self) -> u64 {
        self.oldest + self.places.len() as u64
    }

    fn read(&mut self, number: u64) -> Option<Event> {
        let at = *self.places.get(number.checked_sub(self.oldest)? as usize)?;
        let file = self.file.as_mut()?;
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut head = [0; HEAD];
        file.read_exact(&mut head).ok()?;
        let mut data = vec![0; size_at(&head)?];
        file.read_exact(&mut data).ok()?;
        Event::read(&data).ok()
    }

    fn add(&mut self, event: &mut Event) -> Answer {
        event.record = self.next();
        let body = event.write();
        if body.len() > LARGEST_EVENT {
            return Err(INVALID_PARAMETER);
        }
        if self.size + body.len() as u64 > self.largest {
            self.shorten();
        }
        let head = [MARK.to_le_bytes(), (body.len() as u32).to_le_bytes()].concat();
        let whole = [head, body].concat();
        let at = self.size;
        let written = self.file.as_mut().ok_or(ACCESS_DENIED).and_then(|file| {
            let done = file.seek(SeekFrom::Start(at));
            done.and_then(|_| file.write_all(&whole)).map_err(|error| {
                error
                    .raw_os_error()
                    .map_or(ACCESS_DENIED, |code| code as u32)
            })
        });
        written?;
        self.places.push_back(at);
        self.size += whole.len() as u64;
        Ok(())
    }

    /// Takes away the oldest half.
    fn shorten(&mut self) {
        let half = self.size / 2;
        let gone = self.places.iter().take_while(|at| **at < half).count();
        let start = self.places.get(gone).copied().unwrap_or(self.size);
        let mut data = Vec::new();
        let done = self.file.as_mut().is_some_and(|file| {
            file.seek(SeekFrom::Start(start)).is_ok() && file.read_to_end(&mut data).is_ok()
        });
        if !done {
            return;
        }
        self.oldest += gone as u64;
        self.replace(&data);
        self.places.drain(..gone);
        self.places.iter_mut().for_each(|at| *at -= start);
    }

    /// Changes all that there is for something else, which is either there or not.
    fn replace(&mut self, data: &[u8]) {
        let new = self.path.with_extension("new");
        // Another program cannot have it open: it is closed to change it.
        self.file = None;
        let done = fs::write(&new, data).and_then(|()| fs::rename(&new, &self.path));
        let open = OpenOptions::new().read(true).write(true).open(&self.path);
        self.file = open.ok();
        if let (Err(_), Some(file)) = (done, &mut self.file) {
            _ = file.set_len(0);
            _ = file.seek(SeekFrom::Start(0));
            _ = file.write_all(data);
        }
        self.size = data.len() as u64;
    }

    fn info(&self) -> Info {
        let data = fs::metadata(&self.path).ok();
        let time = |time: std::io::Result<std::time::SystemTime>| {
            let since = time.ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
            Some(116_444_736_000_000_000 + since.as_nanos() as u64 / 100)
        };
        let created = data.as_ref().and_then(|data| time(data.created()));
        let written = data.as_ref().and_then(|data| time(data.modified()));
        Info {
            count: self.places.len() as u64,
            oldest: if self.places.is_empty() {
                0
            } else {
                self.oldest
            },
            size: self.size,
            largest: self.largest,
            is_enabled: self.is_enabled,
            is_classic: self.is_classic,
            file: self.path.to_string_lossy().into_owned(),
            created: created.unwrap_or(0),
            written: written.unwrap_or(0),
        }
    }
}

fn size_at(data: &[u8]) -> Option<usize> {
    let (mark, rest) = data.split_first_chunk()?;
    let size = u32::from_le_bytes(*rest.first_chunk()?) as usize;
    (u32::from_le_bytes(*mark) == MARK && size <= LARGEST_EVENT).then_some(size)
}

fn event_at(data: &[u8]) -> Option<Event> {
    let size = size_at(data)?;
    Event::read(data.get(HEAD..HEAD + size)?).ok()
}

fn load() -> All {
    let mut all = All::default();
    let mut names: Vec<String> = CHANNELS.map(str::to_owned).into();
    names.extend(classic_names());
    for name in names {
        let key = name.to_lowercase();
        all.channels
            .entry(key)
            .or_insert_with(|| Channel::open(&name));
    }
    all
}

/// The logs that the programs create, which are keys.
fn classic_names() -> Vec<String> {
    let key = Key::parse(CLASSIC_KEY).and_then(|key| key.open(READ).ok());
    key.and_then(|key| key.children().ok()).unwrap_or_default()
}

impl All {
    /// One may have been created a moment ago.
    fn find(&mut self, name: &str) -> Answer<&mut Channel> {
        let key = name.to_lowercase();
        if !self.channels.contains_key(&key) {
            let names = classic_names();
            let found = names.iter().find(|one| one.to_lowercase() == key);
            let found = found.ok_or(CHANNEL_NOT_FOUND)?;
            self.channels.insert(key.clone(), Channel::open(found));
        }
        self.channels.get_mut(&key).ok_or(CHANNEL_NOT_FOUND)
    }

    fn add(&mut self, mut event: Event) -> Answer {
        const KEPT: usize = 1000;
        let channel = self.find(&event.channel)?;
        if !channel.is_enabled {
            return Err(CHANNEL_DISABLED);
        }
        event.channel = channel.name.clone();
        channel.add(&mut event)?;
        self.count += 1;
        self.recent.push_back(event);
        if self.recent.len() > KEPT {
            self.recent.pop_front();
        }
        CHANGED.notify_all();
        Ok(())
    }
}

/// In which log a source is. Whoever has not said it is in that of the applications.
fn channel_of(source: &str) -> String {
    let named = |log: &String| {
        let key = Key::parse(CLASSIC_KEY).map(|key| key.child(log).child(source));
        key.is_some_and(|key| key.open(READ).is_ok())
    };
    let found = classic_names().into_iter().find(named);
    found.unwrap_or_else(|| APPLICATION.into())
}

fn computer() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "WINDROST".into())
}

/// One of windrost itself that already has everything but where and when.
pub fn add(event: Event) {
    let event = Event {
        time: now(),
        computer: computer(),
        ..event
    };
    // There is nobody to tell that it could not be written.
    _ = with(|all| all.add(event));
}

/// One of windrost itself.
pub fn log(channel: &str, provider: &str, id: u16, level: u8, data: &[(&str, &str)]) {
    // Those of before Windows Vista have half of the level in their number.
    let is_classic = !is_modern(channel);
    let severity = match level {
        level::ERROR => 0xC000,
        level::WARNING => 0x8000,
        _ => 0x4000,
    };
    let event = Event {
        time: now(),
        channel: channel.into(),
        provider: provider.into(),
        id,
        qualifiers: if is_classic { severity } else { 0 },
        level,
        keywords: match channel {
            TASKS | DEVICES => 0x8000_0000_0000_0000,
            SECURITY => CLASSIC | AUDIT_SUCCESS,
            _ => CLASSIC,
        },
        process: std::process::id(),
        computer: computer(),
        user: "S-1-5-18".into(),
        data: data
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        ..Event::default()
    };
    // There is nobody to tell that it could not be written.
    _ = with(|all| all.add(event));
}

/// The machine has been turned on.
pub fn started() {
    let is_known = |event: &Event| event.provider == LOG && [6005, 6006].contains(&event.id);
    let last = with(|all| {
        let channel = all.find(SYSTEM).ok()?;
        let numbers = channel.oldest..channel.next();
        let mut events = numbers.rev().filter_map(|number| channel.read(number));
        events.find(is_known).map(|event| event.id)
    });
    let (major, minor, build) = ordenes::version();
    let version = format!("{major}.{minor}.{build}");
    log(SYSTEM, LOG, 6009, level::INFORMATION, &[("", &version)]);
    if last == Some(6005) {
        log(SYSTEM, LOG, 6008, level::ERROR, &[]);
    }
    log(SYSTEM, LOG, 6005, level::INFORMATION, &[]);
}

pub fn close() {
    log(SYSTEM, LOG, 6006, level::INFORMATION, &[]);
    with(|all| {
        for channel in all.channels.values() {
            if let Some(file) = &channel.file {
                _ = file.sync_all();
            }
        }
    });
}

/// Those written since the last time that this was asked.
pub fn take_recent() -> Vec<Event> {
    with(|all| all.recent.drain(..).collect())
}

/// Waits until that log has more than `known`, or all of them together without a name, or for that long.
pub fn wait(name: &str, known: u64, limit: Duration) -> u64 {
    let count = |all: &All| match all.channels.get(&name.to_lowercase()) {
        Some(channel) => channel.next(),
        None => all.count,
    };
    let guard = lock();
    let is_same = |all: &mut Option<All>| all.as_ref().is_some_and(|all| count(all) <= known);
    let result = CHANGED.wait_timeout_while(guard, limit, is_same);
    let guard = result.unwrap_or_else(PoisonError::into_inner).0;
    guard.as_ref().map_or(0, count)
}

fn read(name: &str, from: u64, most: u64, is_backwards: bool) -> Answer<Parts> {
    with(|all| {
        let channel = all.find(name)?;
        let (first, next) = (channel.oldest, channel.next());
        let numbers: Box<dyn Iterator<Item = u64>> = match is_backwards {
            true => Box::new((first..next.min(from.saturating_add(1))).rev()),
            false => Box::new(from.max(first)..next),
        };
        let mut parts = Parts::default();
        for number in numbers.take(most.min(4096) as usize) {
            if let Some(event) = channel.read(number) {
                parts = parts.put(&event.write());
            }
            if parts.0.len() > LARGEST_ANSWER {
                break;
            }
        }
        Ok(parts)
    })
}

/// What a program writes. What it is and who it is are not for it to say.
fn write(who: &Client, process: u32, user: String, name: &str, event: &[u8]) -> Answer {
    let client = who.level;
    let mut event = Event::read(event)?;
    event.channel = match name {
        "" => channel_of(&event.provider),
        name => name.into(),
    };
    let is = |name: &str| event.channel.eq_ignore_ascii_case(name);
    // Those of windrost are only written by windrost.
    // Services can also write in the security one, always as the audit.
    let is_audit = client >= integrity::SYSTEM && is(SECURITY) && event.provider == AUDITING;
    if !is_audit {
        if is(SECURITY) || is(TASKS) || is(DEVICES) || is(SYSTEM) && client < HIGH {
            return Err(ACCESS_DENIED);
        }
        if ordenes::events::messages::is_own(&event.provider) {
            return Err(ACCESS_DENIED);
        }
    }
    if is_audit {
        audit::complete(&mut event, client, process, &who.program);
    }
    event.time = now();
    event.process = process;
    event.computer = computer();
    if !event.user.is_empty() {
        event.user = user;
    }
    with(|all| all.add(event))
}

fn clear(name: &str) -> Answer {
    let name = with(|all| {
        let channel = all.find(name)?;
        channel.oldest = channel.next();
        channel.replace(&[]);
        channel.places.clear();
        Answer::Ok(channel.name.clone())
    })?;
    match name == SECURITY {
        true => log(SECURITY, CLEARED, 1102, level::INFORMATION, &[]),
        false => {
            let data = [("Channel", name.as_str())];
            log(SYSTEM, CLEARED, 104, level::INFORMATION, &data);
        }
    }
    Ok(())
}

fn change(name: &str, is_enabled: u64, largest: u64) -> Answer {
    const SAME: u64 = u64::MAX;
    with(|all| {
        let channel = all.find(name)?;
        // The three of always cannot be turned off.
        if is_enabled == 0 && channel.is_classic {
            return Err(INVALID_PARAMETER);
        }
        let (key, _) = key_of(&channel.name).ok_or(CHANNEL_NOT_FOUND)?;
        let (key, _) = key.create(WRITE)?;
        if is_enabled != SAME {
            let value = (is_enabled != 0) as u32;
            key.set("Enabled", registry::DWORD, &value.to_le_bytes())?;
            channel.is_enabled = is_enabled != 0;
        }
        if largest != SAME {
            // In steps of 64 KB, as Windows does.
            let largest = largest
                .clamp(SMALLEST_LOG, 0xFFFF_0000)
                .next_multiple_of(1 << 16);
            key.set("MaxSize", registry::DWORD, &(largest as u32).to_le_bytes())?;
            channel.largest = largest;
            if channel.size > largest {
                channel.shorten();
            }
        }
        Ok(())
    })
}

pub fn attend(who: &Client, process: u32, operation: u64, request: &mut Reader) -> Answer<Parts> {
    use comun::service::operation as what;
    const PATIENCE: Duration = Duration::from_secs(20);
    let nothing = |()| Parts::default();
    let name = request.text()?;
    let need = |is_needed: bool| match is_needed && who.level < HIGH {
        true => Err(ACCESS_DENIED),
        false => Ok(()),
    };
    match operation {
        what::CHANNELS => {
            for name in classic_names() {
                _ = with(|all| all.find(&name).map(drop));
            }
            let names = with(|all| {
                let names = all.channels.values().map(|one| one.name.clone());
                names.collect::<Vec<_>>()
            });
            Ok(Parts::default().list(&names))
        }
        what::CHANNEL => with(|all| Ok(all.find(&name)?.info().write())),
        what::READ_EVENTS => {
            need(name.eq_ignore_ascii_case(SECURITY))?;
            let (from, most) = (request.number()?, request.number()?);
            read(&name, from, most, request.number()? != 0)
        }
        what::WRITE_EVENT => {
            let user = ordenes::who::sid_text(&who.who.user);
            write(who, process, user, &name, request.take()?).map(nothing)
        }
        what::CLEAR_EVENTS => {
            need(true)?;
            clear(&name).map(nothing)
        }
        what::CHANGE_CHANNEL => {
            need(true)?;
            change(&name, request.number()?, request.number()?).map(nothing)
        }
        what::WAIT_EVENTS => Ok(Parts::default().number(wait(&name, request.number()?, PATIENCE))),
        _ => Err(50),
    }
}
