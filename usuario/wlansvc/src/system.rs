//! What is asked of windrost: the card, the file with the profiles and the pipe.

use comun::nt::{Status, WifiEvent, WifiInformation, WifiJoin, WifiKey, WifiNetwork, wifi as nt};
use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use std::{env, fs, ptr, slice};
use wifi::profile::{Profile, Secret};
use wifi::security::{Kind, Method, Skills};
use wifi::service;
use wifi::station::{self, Network, Reason, Way};
use wifi::{Band, Channel, Mac};
use wifi_keys::guest::Order;
use wlansvc::{Card, Random, Saved, Store};

#[repr(C)]
struct Blob {
    size: u32,
    data: *mut u8,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(library: usize, name: *const c_char) -> *const c_void;
    fn LoadLibraryA(name: *const c_char) -> usize;
    fn CreateNamedPipeA(
        path: *const c_char,
        open: u32,
        mode: u32,
        instances: u32,
        outgoing: u32,
        incoming: u32,
        ms: u32,
        security: usize,
    ) -> usize;
    fn ConnectNamedPipe(pipe: usize, overlapped: usize) -> i32;
    fn DisconnectNamedPipe(pipe: usize) -> i32;
    fn FlushFileBuffers(pipe: usize) -> i32;
    fn CloseHandle(handle: usize) -> i32;
    fn GetLastError() -> u32;
    fn LocalFree(memory: *mut u8) -> usize;
    fn ReadFile(file: usize, data: *mut u8, size: u32, read: *mut u32, overlapped: usize) -> i32;
    fn WriteFile(
        file: usize,
        data: *const u8,
        size: u32,
        written: *mut u32,
        overlapped: usize,
    ) -> i32;
}

type Control = extern "system" fn(u32, u64, *const u8, u32) -> Status;
type Query = extern "system" fn(*mut WifiInformation) -> Status;
type List = extern "system" fn(*mut WifiNetwork, u32, *mut u32) -> Status;
type Wait = extern "system" fn(*mut WifiEvent, *const i64) -> Status;
type Protect =
    extern "system" fn(*const Blob, *const u16, *const Blob, usize, usize, u32, *mut Blob) -> i32;
type Unprotect = extern "system" fn(
    *const Blob,
    *mut *mut u16,
    *const Blob,
    usize,
    usize,
    u32,
    *mut Blob,
) -> i32;
type Fill = extern "system" fn(*mut u8, usize) -> i32;

/// What is not in the libraries that come with the compiler, or is only in windrost.
struct Functions {
    control: Control,
    query: Query,
    list: List,
    wait: Wait,
    protect: Protect,
    unprotect: Unprotect,
    fill: Fill,
}

fn functions() -> Option<&'static Functions> {
    static ALL: OnceLock<Option<Functions>> = OnceLock::new();
    fn find(library: &CStr, name: &CStr) -> Option<*const c_void> {
        // SAFETY: the texts end in a null.
        let found = unsafe { GetProcAddress(LoadLibraryA(library.as_ptr()), name.as_ptr()) };
        (!found.is_null()).then_some(found)
    }
    let all = ALL.get_or_init(|| {
        let (nt, crypt) = (c"ntdll.dll", c"crypt32.dll");
        // SAFETY: they are the signatures that those libraries give them.
        unsafe {
            Some(Functions {
                control: std::mem::transmute::<*const c_void, Control>(find(nt, c"NtControlWifi")?),
                query: std::mem::transmute::<*const c_void, Query>(find(nt, c"NtQueryWifi")?),
                list: std::mem::transmute::<*const c_void, List>(find(nt, c"NtListWifi")?),
                wait: std::mem::transmute::<*const c_void, Wait>(find(nt, c"NtWaitWifi")?),
                protect: std::mem::transmute::<*const c_void, Protect>(find(
                    crypt,
                    c"CryptProtectData",
                )?),
                unprotect: std::mem::transmute::<*const c_void, Unprotect>(find(
                    crypt,
                    c"CryptUnprotectData",
                )?),
                fill: std::mem::transmute::<*const c_void, Fill>(find(
                    c"bcryptprimitives.dll",
                    c"ProcessPrng",
                )?),
            })
        }
    });
    all.as_ref()
}

fn random(target: &mut [u8; 32]) -> bool {
    // SAFETY: that is how much there is.
    functions().is_some_and(|all| (all.fill)(target.as_mut_ptr(), target.len()) != 0)
}

// --- The card ---

pub enum Event {
    Of(station::Event),
    Switched(bool),
}

fn reason_of(event: &WifiEvent) -> Reason {
    match event.a {
        nt::ASKED => Reason::Asked,
        nt::SILENT => Reason::Silent,
        nt::REFUSED => Reason::Refused(event.b as u16),
        nt::PUT_OUT => Reason::PutOut(event.b as u16),
        nt::WRONG_PASSWORD => Reason::WrongPassword,
        nt::WITHOUT_KEYS => Reason::WithoutKeys,
        nt::CHANGED => Reason::Changed,
        _ => Reason::Lost,
    }
}

/// The next thing that happens in the card, or nothing in that time. It fails if there is no card.
pub fn wait(time: Duration) -> Result<Option<Event>, Status> {
    let functions = functions().ok_or(Status::NOT_IMPLEMENTED)?;
    let timeout = -(time.as_micros() as i64 * 10);
    let mut event = WifiEvent {
        kind: 0,
        a: 0,
        b: 0,
        size: 0,
        data: [0; nt::LONGEST],
    };
    match (functions.wait)(&mut event, &timeout) {
        Status::SUCCESS => {}
        Status::TIMEOUT => return Ok(None),
        error => return Err(error),
    }
    let data = || event.data[..(event.size as usize).min(nt::LONGEST)].to_vec();
    let found = match event.kind {
        nt::SCANNED => station::Event::Scanned,
        nt::PROOF => station::Event::Proof {
            step: event.a as u16,
            status: event.b as u16,
            body: data(),
        },
        nt::ENTERED => station::Event::Entered,
        nt::KEY_MESSAGE => station::Event::KeyMessage(data()),
        nt::JOINED => station::Event::Connected,
        nt::LEFT => station::Event::Left(reason_of(&event)),
        nt::SWITCHED => return Ok(Some(Event::Switched(event.a != 0))),
        _ => return Ok(None),
    };
    Ok(Some(Event::Of(found)))
}

fn control(action: u32, value: u64, data: &[u8]) -> bool {
    let Some(functions) = functions() else {
        return false;
    };
    let status = (functions.control)(action, value, data.as_ptr(), data.len() as u32);
    status == Status::SUCCESS
}

fn network(one: &WifiNetwork) -> Option<Network> {
    let bands = [Band::Two, Band::Five, Band::Six];
    Some(Network {
        mac: one.mac,
        name: one.name.get(..one.name_size as usize)?.into(),
        channel: Channel {
            band: *bands.get(usize::from(one.band))?,
            number: one.channel,
        },
        signal: one.signal as i8,
        kind: match one.kind {
            nt::IS_OPEN => Kind::Open,
            nt::IS_PASSWORD => Kind::Password(Method::Password),
            nt::IS_PASSWORD_SHA256 => Kind::Password(Method::PasswordSha256),
            nt::IS_SAE => Kind::Password(Method::Sae),
            nt::IS_ENHANCED => Kind::Enhanced,
            nt::IS_COMPANY => Kind::Company,
            nt::IS_OLD => Kind::Old,
            _ => Kind::Unknown,
        },
        abilities: one.abilities,
        interval: one.interval,
        elements: one.elements.get(..one.elements_size as usize)?.into(),
        seen: 0,
    })
}

pub struct Radio;

impl Radio {
    fn information(&self) -> WifiInformation {
        let mut information = WifiInformation::default();
        if let Some(functions) = functions() {
            // If it fails, it is as if there were no card.
            _ = (functions.query)(&mut information);
        }
        information
    }
}

/// The bytes of a structure of integers without gaps.
fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: it is only used with `WifiJoin` and `WifiKey`, which are arrays of bytes.
    unsafe { slice::from_raw_parts(ptr::from_ref(value).cast(), size_of::<T>()) }
}

impl Card for Radio {
    fn is_on(&self) -> bool {
        self.information().is_on != 0
    }

    fn mac(&self) -> Mac {
        self.information().mac
    }

    fn skills(&self) -> Skills {
        let information = self.information();
        Skills {
            has_proof: information.lacks_proof != 1,
            doubts_proof: information.lacks_proof == 2,
            protects: information.lacks_protection == 0,
        }
    }

    fn networks(&self) -> Vec<Network> {
        /// The kernel does not remember more.
        const MOST: usize = 256;
        let Some(functions) = functions() else {
            return Vec::new();
        };
        let mut all = vec![WifiNetwork::default(); MOST];
        let mut count = 0;
        if (functions.list)(all.as_mut_ptr(), MOST as u32, &mut count) != Status::SUCCESS {
            return Vec::new();
        }
        all.truncate(count as usize);
        all.iter().filter_map(network).collect()
    }

    fn scan(&mut self, name: &[u8]) {
        // If it cannot, it will be asked again.
        control(nt::SCAN, 0, name);
    }

    fn join(&mut self, mac: Mac, way: &Way) -> bool {
        let mut join = WifiJoin {
            mac,
            has_proof: 0,
            asked_size: 0,
            asked: [0; 64],
        };
        if let Way::Protected { asked, has_proof } = way {
            let Some(place) = join.asked.get_mut(..asked.len()) else {
                return false;
            };
            place.copy_from_slice(asked);
            join.asked_size = asked.len() as u8;
            join.has_proof = (*has_proof).into();
        }
        control(nt::JOIN, 0, bytes_of(&join))
    }

    fn obey(&mut self, order: Order) {
        // If the card has just been turned off, there is nothing left to obey.
        match order {
            Order::Prove { step, status, body } => {
                control(nt::PROVE, u64::from(status) << 16 | u64::from(step), &body)
            }
            Order::Proved => control(nt::PROVED, 0, &[]),
            Order::SendKeyMessage(message) => control(nt::SEND_KEY_MESSAGE, 0, &message),
            Order::Install(key) => {
                let key = WifiKey {
                    kind: key.kind as u8,
                    number: key.number,
                    key: key.key,
                    sequence: key.sequence,
                    is_old: key.signing.is_some().into(),
                    signing: key.signing.unwrap_or_default(),
                };
                control(nt::INSTALL, 0, bytes_of(&key))
            }
            Order::Open => control(nt::OPEN, 0, &[]),
            Order::GiveUp(reason) => {
                let value = match reason {
                    Reason::WrongPassword => nt::WRONG_PASSWORD,
                    Reason::Changed => nt::CHANGED,
                    Reason::Refused(status) => u32::from(status) << 16 | nt::REFUSED,
                    _ => nt::WITHOUT_KEYS,
                };
                control(nt::LEAVE, value.into(), &[])
            }
        };
    }

    fn leave(&mut self) {
        control(nt::LEAVE, nt::ASKED.into(), &[]);
    }
}

// --- The profiles ---

/// A file with the XML of each one, in order. The passwords are encrypted with the key of the
/// machine, as in Windows.
pub struct Disk {
    folder: PathBuf,
}

impl Disk {
    /// `None` if this is not windrost.
    pub fn open() -> Option<Self> {
        functions()?;
        let data = env::var_os("ProgramData").unwrap_or(r"C:\ProgramData".into());
        let folder = PathBuf::from(data).join(r"Microsoft\Wlansvc\Profiles");
        Some(Self { folder })
    }

    fn read(&self) -> Option<Saved> {
        let bytes = fs::read(self.folder.join("profiles")).ok()?;
        let (is_automatic, names) = bytes.split_first()?;
        let mut profiles = Vec::new();
        for xml in service::read_names(names)? {
            let Ok(mut profile) = Profile::read(&xml) else {
                continue;
            };
            if let Secret::Protected(password) = &profile.secret {
                // Without the key of the machine, it has to be saved again.
                let Some(password) = self.unprotect(password) else {
                    eprintln!("No se puede leer la contraseña de «{}».", profile.name);
                    continue;
                };
                profile.secret = Secret::Plain(password);
            }
            profiles.push(profile);
        }
        Some(Saved {
            profiles,
            is_automatic: *is_automatic != 0,
        })
    }

    fn write(&self, saved: &Saved) -> Option<()> {
        let mut all = Vec::new();
        for profile in &saved.profiles {
            let mut profile = profile.clone();
            if let Secret::Plain(password) = &profile.secret {
                profile.secret = Secret::Protected(self.protect(password)?);
            }
            all.push(profile.write());
        }
        let mut bytes = vec![u8::from(saved.is_automatic)];
        bytes.extend(service::write_names(&all));
        fs::create_dir_all(&self.folder).ok()?;
        // If the power is cut halfway, the old one is still whole.
        let new = self.folder.join("profiles.new");
        fs::write(&new, bytes).ok()?;
        fs::rename(new, self.folder.join("profiles")).ok()
    }
}

/// What `CryptProtectData` and its opposite have in common.
fn convert(data: &[u8], ask: impl FnOnce(&Functions, &Blob, &mut Blob) -> i32) -> Option<Vec<u8>> {
    let from = Blob {
        size: data.len() as u32,
        data: data.as_ptr().cast_mut(),
    };
    let mut to = Blob {
        size: 0,
        data: ptr::null_mut(),
    };
    if ask(functions()?, &from, &mut to) == 0 || to.data.is_null() {
        return None;
    }
    // SAFETY: it has just given a block of that size, which has to be freed this way.
    unsafe {
        let converted = slice::from_raw_parts(to.data, to.size as usize).to_vec();
        LocalFree(to.data);
        Some(converted)
    }
}

/// It never asks the user anything, and any program of this computer could undo it.
const FLAGS: u32 = 1 | 4;

impl Store for Disk {
    fn load(&mut self) -> Saved {
        self.read().unwrap_or(Saved {
            profiles: Vec::new(),
            is_automatic: true,
        })
    }

    fn save(&mut self, saved: &Saved) -> bool {
        self.write(saved).is_some()
    }

    fn protect(&self, password: &str) -> Option<Vec<u8>> {
        convert(password.as_bytes(), |all, from, to| {
            (all.protect)(from, ptr::null(), ptr::null(), 0, 0, FLAGS, to)
        })
    }

    fn unprotect(&self, password: &[u8]) -> Option<String> {
        let plain = convert(password, |all, from, to| {
            (all.unprotect)(from, ptr::null_mut(), ptr::null(), 0, 0, FLAGS, to)
        });
        String::from_utf8(plain?).ok()
    }

    fn random(&self) -> Random {
        random
    }
}

// --- The programs ---

/// A program that has connected.
pub struct Pipe(usize);

impl Pipe {
    /// Waits for one. `None` if there cannot be a pipe.
    pub fn listen() -> Option<Self> {
        const DUPLEX: u32 = 3;
        const MESSAGES: u32 = 4 | 2;
        const REJECT_REMOTE: u32 = 8;
        const UNLIMITED: u32 = 255;
        const ROOM: u32 = 4096;
        const INVALID: usize = usize::MAX;
        const PIPE_CONNECTED: u32 = 535;
        let path = std::ffi::CString::new(service::PIPE).ok()?;
        // SAFETY: the text ends in a null.
        let pipe = unsafe {
            CreateNamedPipeA(
                path.as_ptr(),
                DUPLEX,
                MESSAGES | REJECT_REMOTE,
                UNLIMITED,
                ROOM,
                ROOM,
                0,
                0,
            )
        };
        if pipe == INVALID {
            return None;
        }
        let pipe = Self(pipe);
        // SAFETY: the pipe is open. Someone may have connected right after creating it. If they have
        // already left, it is seen when reading.
        if unsafe { ConnectNamedPipe(pipe.0, 0) == 0 && GetLastError() != PIPE_CONNECTED } {
            const NO_DATA: u32 = 232;
            // SAFETY: nothing else has been called in this thread.
            if unsafe { GetLastError() } != NO_DATA {
                return None;
            }
        }
        Some(pipe)
    }

    pub fn read(&self) -> Option<Vec<u8>> {
        const MORE_DATA: u32 = 234;
        let mut message = Vec::new();
        let mut part = [0; 4096];
        loop {
            let mut count = 0;
            // SAFETY: that is how much fits.
            let (is_whole, error) = unsafe {
                let read = ReadFile(self.0, part.as_mut_ptr(), part.len() as u32, &mut count, 0);
                (read != 0, GetLastError())
            };
            message.extend(&part[..count as usize]);
            if is_whole {
                return Some(message);
            }
            if error != MORE_DATA || message.len() > service::LONGEST {
                return None;
            }
        }
    }

    pub fn write(&self, message: &[u8]) -> Option<()> {
        let mut written = 0;
        // SAFETY: that is how much there is. It waits for the other side to read it.
        unsafe {
            let size = message.len() as u32;
            let is_done = WriteFile(self.0, message.as_ptr(), size, &mut written, 0) != 0;
            (is_done && FlushFileBuffers(self.0) != 0).then_some(())
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        // SAFETY: nobody else uses it.
        unsafe {
            DisconnectNamedPipe(self.0);
            CloseHandle(self.0);
        }
    }
}
