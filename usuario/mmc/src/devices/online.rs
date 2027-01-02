//! Looking for a driver on the Internet: in the index of a catalogue (`inf::catalogue`), which is
//! downloaded whole so that nobody is told what this computer has. The test of the drivers, `edu.exe`, also
//! and `drvinst.exe` also use this file.

use inf::catalogue::{self, Entry, Found};
use ordenes::devices::{Sheet, Value, key};
use ordenes::drivers::Available;
use ordenes::registry::{self, Path as Key, wide};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[link(name = "winhttp", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        direct: *const u16,
        flags: u32,
    ) -> usize;
    fn WinHttpConnect(session: usize, host: *const u16, port: u16, reserved: u32) -> usize;
    fn WinHttpOpenRequest(
        server: usize,
        verb: *const u16,
        path: *const u16,
        version: *const u16,
        referrer: *const u16,
        accepted: *const *const u16,
        flags: u32,
    ) -> usize;
    fn WinHttpSetTimeouts(
        handle: usize,
        resolve: i32,
        connect: i32,
        send: i32,
        receive: i32,
    ) -> i32;
    fn WinHttpSendRequest(
        request: usize,
        headers: *const u16,
        length: u32,
        data: *const u8,
        size: u32,
        total: u32,
        context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(request: usize, reserved: usize) -> i32;
    fn WinHttpQueryHeaders(
        request: usize,
        what: u32,
        name: *const u16,
        target: *mut u32,
        size: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpReadData(request: usize, target: *mut u8, size: u32, done: *mut u32) -> i32;
    fn WinHttpCloseHandle(handle: usize) -> i32;
}

/// The one of windrost. There can be another one, in `Catalog` of this key.
const CATALOGUE: &str =
    "https://github.com/dcapape/windrost-drivers/releases/latest/download/index.txt";
const SETTINGS: &str = r"HKLM\SOFTWARE\windrost\Drivers";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Problem {
    Cancelled,
    /// The error of Windows.
    Connection(u32),
    /// What the server answers.
    Status(u32),
    /// What is there is not an index.
    NoCatalogue,
    /// It would come without encryption.
    Insecure,
    /// It is not the package that the index says.
    Changed,
    /// It cannot be opened.
    Damaged,
    Disk(u32),
    /// There is a driver, but for windrost from this version on.
    Later([u32; 4]),
}

type Result<T = ()> = std::result::Result<T, Problem>;

fn disk(error: io::Error) -> Problem {
    Problem::Disk(error.raw_os_error().unwrap_or(0) as u32)
}

/// How a search goes. Whoever looks at it can also stop it.
#[derive(Default)]
pub struct Progress(AtomicU32);

impl Progress {
    const STOPPED: u32 = u32::MAX;

    pub fn stop(&self) {
        self.0.store(Self::STOPPED, Relaxed);
    }

    /// How much of the package has been downloaded, in hundredths, once it has started.
    pub fn percent(&self) -> Option<u32> {
        let value = self.0.load(Relaxed);
        value.checked_sub(1).filter(|_| value != Self::STOPPED)
    }

    fn put(&self, percent: u32) -> Result {
        // It only grows, and nothing is above having been stopped.
        match self.0.fetch_max(percent + 1, Relaxed) {
            Self::STOPPED => Err(Problem::Cancelled),
            _ => Ok(()),
        }
    }

    fn check(&self) -> Result {
        match self.0.load(Relaxed) {
            Self::STOPPED => Err(Problem::Cancelled),
            _ => Ok(()),
        }
    }
}

struct Handle(usize);

impl Handle {
    fn new(handle: usize) -> Result<Self> {
        match handle {
            0 => Err(connection()),
            handle => Ok(Self(handle)),
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is open, and nobody else has it.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn connection() -> Problem {
    Problem::Connection(ordenes::devices::last_error())
}

fn done(result: i32) -> Result {
    match result {
        0 => Err(connection()),
        _ => Ok(()),
    }
}

/// The server, its port, the path, and whether it is encrypted. Without encryption, only from this computer.
fn split(address: &str) -> Result<(&str, u16, &str, bool)> {
    let (rest, is_secure) = match address.strip_prefix("https://") {
        Some(rest) => (rest, true),
        None => {
            let rest = address.strip_prefix("http://");
            (rest.ok_or(Problem::Insecure)?, false)
        }
    };
    let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match server.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| Problem::Insecure)?),
        None => (server, if is_secure { 443 } else { 80 }),
    };
    match is_secure || host == "127.0.0.1" {
        true => Ok((host, port, path, is_secure)),
        false => Err(Problem::Insecure),
    }
}

/// Gives what there is in an address piece by piece.
fn download(address: &str, mut take: impl FnMut(&[u8]) -> Result) -> Result {
    const AUTOMATIC_PROXY: u32 = 4;
    const SECURE: u32 = 0x80_0000;
    /// `WINHTTP_QUERY_STATUS_CODE`, as a number.
    const STATUS: u32 = 19 | 0x2000_0000;
    const PATIENCE: i32 = 15_000;
    let (host, port, path, is_secure) = split(address)?;
    let flags = if is_secure { SECURE } else { 0 };
    let (host, path) = (wide(host), wide(path));
    // SAFETY: the texts end in a null, the handles are open, and each buffer has the size that is said.
    unsafe {
        // Without anyone's name: saying which program it is is enough.
        let agent = wide("windrost-drivers/1.0");
        let session = WinHttpOpen(agent.as_ptr(), AUTOMATIC_PROXY, null(), null(), 0);
        let session = Handle::new(session)?;
        done(WinHttpSetTimeouts(
            session.0, PATIENCE, PATIENCE, PATIENCE, PATIENCE,
        ))?;
        let server = Handle::new(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
        let verb = wide("GET");
        let request = Handle::new(WinHttpOpenRequest(
            server.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        ))?;
        done(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        done(WinHttpReceiveResponse(request.0, 0))?;
        let (mut status, mut size) = (0, 4);
        done(WinHttpQueryHeaders(
            request.0,
            STATUS,
            null(),
            &mut status,
            &mut size,
            null_mut(),
        ))?;
        if status != 200 {
            return Err(Problem::Status(status));
        }
        let mut piece = vec![0; 64 * 1024];
        loop {
            let mut length = 0;
            let size = piece.len() as u32;
            done(WinHttpReadData(
                request.0,
                piece.as_mut_ptr(),
                size,
                &mut length,
            ))?;
            match length {
                0 => return Ok(()),
                length => take(&piece[..length as usize])?,
            }
        }
    }
}

pub fn catalogue(progress: &Progress) -> Result<Vec<Entry>> {
    const LIMIT: usize = 64 << 20;
    let chosen = Key::parse(SETTINGS).and_then(|key| key.open(registry::READ).ok());
    let chosen = chosen.and_then(|key| key.value("Catalog").ok());
    let chosen = chosen.map(|value| registry::until_null(&registry::units(&value.data)));
    let address = chosen.filter(|address| !address.is_empty());
    let mut data = Vec::new();
    download(address.as_deref().unwrap_or(CATALOGUE), |piece| {
        progress.check()?;
        data.extend(piece);
        match data.len() > LIMIT {
            true => Err(Problem::NoCatalogue),
            false => Ok(()),
        }
    })?;
    let text = String::from_utf8(data).map_err(|_| Problem::NoCatalogue)?;
    let mut all = catalogue::read(&text).ok_or(Problem::NoCatalogue)?;
    // Another one may be downloaded as it should.
    all.retain(|one| split(&one.address).is_ok());
    Ok(all)
}

/// A folder with the files of a driver, for as long as it is needed.
#[derive(Debug)]
pub struct Package(PathBuf);

impl Package {
    /// Where only an administrator can change what has already been checked.
    fn new() -> Result<Self> {
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let parent = Path::new(&system).join("Temp");
        fs::create_dir_all(&parent).map_err(disk)?;
        for number in 0.. {
            let name = format!("windrost-drivers-{}-{number}", std::process::id());
            let folder = parent.join(name);
            match fs::create_dir(&folder) {
                Ok(()) => return Ok(Self(folder)),
                // It may be of anyone.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(disk(error)),
            }
        }
        unreachable!()
    }

    pub fn folder(&self) -> PathBuf {
        self.0.join("files")
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        // If something has it open, it stays with what is temporary.
        _ = fs::remove_dir_all(&self.0);
    }
}

fn fetch(entry: &Entry, progress: &Progress) -> Result<Package> {
    const WITHOUT_WINDOW: u32 = 0x0800_0000;
    let package = Package::new()?;
    let path = package.0.join("package.zip");
    let mut file = File::create_new(&path).map_err(disk)?;
    let (mut hash, mut size) = (Sha256::new(), 0);
    progress.put(0)?;
    download(&entry.address, |piece| {
        size += piece.len() as u64;
        if size > entry.size {
            return Err(Problem::Changed);
        }
        hash.update(piece);
        file.write_all(piece).map_err(disk)?;
        progress.put((size * 100 / entry.size) as u32)
    })?;
    if size != entry.size || hash.finalize()[..] != entry.hash {
        return Err(Problem::Changed);
    }
    drop(file);
    fs::create_dir(package.folder()).map_err(disk)?;
    // The one of the system, which does not write outside the folder.
    let system = package.0.ancestors().nth(2).unwrap_or(Path::new(""));
    let status = Command::new(system.join(r"System32\tar.exe"))
        .arg("-xf")
        .arg(&path)
        .arg("-C")
        .arg(package.folder())
        .creation_flags(WITHOUT_WINDOW)
        .status();
    match status.map_err(disk)?.success() {
        true => Ok(package),
        false => Err(Problem::Damaged),
    }
}

/// The package with the best driver for a device. `None` if there is none, or if this computer already
/// has it.
pub fn search(id: &str, progress: &Progress) -> Result<Option<Package>> {
    search_in(&catalogue(progress)?, id, progress)
}

/// The same, in a catalogue that has already been downloaded.
pub fn search_in(all: &[Entry], id: &str, progress: &Progress) -> Result<Option<Package>> {
    let sheet = Sheet::open(id);
    let ids = [key::HARDWARE, key::COMPATIBLE].map(|key| match sheet.get(&key) {
        Some(Value::Texts(texts)) => texts,
        _ => Vec::new(),
    });
    let best = match catalogue::find(all, &ids.concat(), env!("CARGO_PKG_VERSION")) {
        Found::This(best) => best,
        Found::Later(one) => return Err(Problem::Later(catalogue::numbers(&one.since))),
        Found::Nothing => return Ok(None),
    };
    let known = Available::of(id).map_or(Vec::new(), |known| known.drivers);
    let is_same = |version: &str| catalogue::numbers(version) == best.numbers();
    if known.iter().any(|one| is_same(&one.version)) {
        return Ok(None);
    }
    fetch(best, progress).map(Some)
}
