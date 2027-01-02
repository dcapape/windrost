//! `LanmanServer`: the folders of this computer that others can use. `smb-server` speaks the
//! protocol, in threads that can do no more than whoever uses the computer without being an
//! administrator: the permissions of the files count too.
//!
//! Only the user that windrost comes with can come in, because the threads that serve the files are of
//! that user: whoever came in as another one would have its rights. Nobody comes in from the network
//! without a password, as in Windows, and `net user` gives them the one with which they can.

use crate::native::{self, Lowered, own_folder};
use crate::secrets::{self, OWN, Secret};
use comun::access::{self, Identity, Rules};
use comun::firewall::{self, Network, Ports, Rule};
use comun::nt::integrity;
use comun::redirector::{SERVER_PIPE, server as what};
use ordenes::descriptor::{self, Descriptor};
use ordenes::manager::{Answer, Parts, Reader};
use ordenes::registry::{self, Key, Path, READ, WRITE};
use ordenes::who::Who;
use smb_server::{Access, ConfigHandle, LocalFsBackend, Share, ShutdownHandle, SmbServer};
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;
use tokio::runtime::Runtime;

const ACCESS_DENIED: u32 = 5;
const NOT_SUPPORTED: u32 = 50;
const INVALID_PARAMETER: u32 = 87;
const INVALID_NAME: u32 = 123;
const NOT_FOUND: u32 = 2310;
const DUPLICATE: u32 = 2118;
const USER_NOT_FOUND: u32 = 2221;

const PORT: u16 = 445;
const USER: &str = "usuario";
const SHARES: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\LanmanServer\Shares";
/// The key with who can use each one.
const SECURITY: &str = "Security";
/// Everybody can read, which is what Windows gives if nothing is said.
const USUAL: &str = "D:(A;;0x1200a9;;;WD)";

#[derive(Clone)]
struct Folder {
    name: String,
    path: String,
    comment: String,
    security: Vec<u8>,
}

/// While something is shared.
struct Running {
    config: ConfigHandle,
    shutdown: ShutdownHandle,
}

struct State {
    folders: Vec<Folder>,
    running: Option<Running>,
}

struct Work {
    runtime: Runtime,
    state: Mutex<State>,
}

static WORK: OnceLock<Work> = OnceLock::new();

fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// What the user can do there from another computer. `None` if they cannot come in.
fn access_of(security: &[u8]) -> Option<Access> {
    const READ_DATA: u32 = 1;
    const WRITE_DATA: u32 = 2;
    let own = Descriptor::parse(security)?;
    let Some(entries) = &own.list else {
        // Without a list everybody can do everything.
        return Some(Access::ReadWrite);
    };
    let list = descriptor::list(entries);
    let rules = Rules(&list[access::LIST..]);
    let by = Identity::usual(integrity::MEDIUM);
    let granted = access::granted(rules, &own.owner, by, access::map_generic);
    match (granted & READ_DATA != 0, granted & WRITE_DATA != 0) {
        (true, true) => Some(Access::ReadWrite),
        (true, false) => Some(Access::Read),
        _ => None,
    }
}

fn check_name(name: &str) -> Answer {
    const LONGEST: usize = 80;
    let is_wrong = |letter: char| letter.is_control() || r#""/\[]:|<>+=;,?*"#.contains(letter);
    let is_wrong = name.trim().is_empty()
        || name.encode_utf16().count() > LONGEST
        || name.contains(is_wrong)
        || same(name, "IPC$")
        || same(name, "PIPE");
    if is_wrong { Err(INVALID_NAME) } else { Ok(()) }
}

fn password() -> Option<String> {
    let secret = secrets::find(OWN, USER)?;
    Some(secret.password).filter(|password| !password.is_empty())
}

// --- Where they are written down, as Windows does ---

fn key(access: u32) -> Answer<Key> {
    let path = Path::parse(SHARES).ok_or(INVALID_PARAMETER)?;
    Ok(path.create(access)?.0)
}

fn load() -> Answer<Vec<Folder>> {
    let key = key(READ | WRITE)?;
    let rules = key.create(SECURITY, READ | WRITE)?.0;
    let usual = descriptor::from_text(USUAL).map_err(|_| INVALID_PARAMETER)?;
    let found = key.values()?.into_iter().filter_map(|value| {
        let parts = registry::multi_texts(&value.data);
        let part = |name: &str| {
            let find = |one: &String| one.strip_prefix(name)?.strip_prefix('=').map(str::to_owned);
            parts.iter().find_map(find)
        };
        // Only folders: there are no printers to share.
        if part("Type").is_some_and(|kind| kind != "0") || check_name(&value.name).is_err() {
            return None;
        }
        let security = rules.value(&value.name).map(|value| value.data);
        Some(Folder {
            path: part("Path")?,
            comment: part("Remark").unwrap_or_default(),
            security: security.unwrap_or_else(|_| usual.clone()),
            name: value.name,
        })
    });
    Ok(found.collect())
}

fn save(folder: &Folder) -> Answer {
    let key = key(READ | WRITE)?;
    let parts = [
        "CSCFlags=0".to_owned(),
        "MaxUses=4294967295".to_owned(),
        format!("Path={}", folder.path),
        "Permissions=0".to_owned(),
        format!("Remark={}", folder.comment),
        "Type=0".to_owned(),
    ];
    let parts = registry::multi_data(parts.iter().map(String::as_str).collect::<Vec<_>>());
    key.set(&folder.name, registry::MULTI_SZ, &parts)?;
    let rules = key.create(SECURITY, READ | WRITE)?.0;
    rules.set(&folder.name, registry::BINARY, &folder.security)
}

fn forget(name: &str) -> Answer {
    let key = key(READ | WRITE)?;
    key.delete_value(name)?;
    // It may not have had them.
    _ = key
        .create(SECURITY, READ | WRITE)
        .and_then(|(rules, _)| rules.delete_value(name));
    Ok(())
}

// --- What is served ---

impl Work {
    /// Does something in the threads that can do less, and waits for it.
    fn run<T: Send + 'static>(&self, task: impl Future<Output = T> + Send + 'static) -> Option<T> {
        self.runtime.block_on(self.runtime.spawn(task)).ok()
    }

    fn serve(&self, running: &Running, folder: &Folder, has_password: bool) {
        let (config, folder) = (running.config.clone(), folder.clone());
        self.run(async move {
            // It may be in a drive that is not there now.
            let Ok(place) = LocalFsBackend::new(&folder.path) else {
                return;
            };
            let share = Share::new(&folder.name, place).remark(&folder.comment);
            let share = match access_of(&folder.security).filter(|_| has_password) {
                Some(access) => share.user(USER, access),
                None => share,
            };
            _ = config.add_share(share).await;
        });
    }

    fn hide(&self, running: &Running, name: &str) {
        let (config, name) = (running.config.clone(), name.to_owned());
        self.run(async move { _ = config.remove_share(&name).await });
    }

    /// Starts listening if there is something to share, and stops if there is nothing.
    fn settle(&self, state: &mut State) {
        if state.folders.is_empty() {
            if let Some(running) = state.running.take() {
                running.shutdown.shutdown();
            }
            return;
        }
        if state.running.is_some() {
            return;
        }
        let password = password();
        let has_password = password.is_some();
        let (sender, receiver) = std::sync::mpsc::channel();
        self.runtime.spawn(async move {
            // The port may still be held by the one that has just been closed.
            const RETRY: Duration = Duration::from_millis(500);
            let listen = SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT));
            let builder = SmbServer::builder()
                .listen(listen)
                .netbios_name(native::computer_name());
            let builder = match password {
                Some(password) => builder.user(USER, password),
                None => builder,
            };
            let Ok(server) = builder.build() else { return };
            let shutdown = server.shutdown_handle();
            _ = sender.send(Running {
                config: server.config_handle(),
                shutdown,
            });
            while tokio::net::TcpListener::bind(listen).await.is_err() {
                tokio::time::sleep(RETRY).await;
            }
            _ = server.serve().await;
        });
        let Ok(running) = receiver.recv() else { return };
        for folder in &state.folders {
            self.serve(&running, folder, has_password);
        }
        state.running = Some(running);
    }

    fn add(&self, request: &mut Reader) -> Answer<Parts> {
        let (name, path) = (request.text()?, request.text()?);
        let (comment, security) = (request.text()?, request.take()?);
        check_name(&name)?;
        check_comment(&comment)?;
        let folder = Folder {
            path: own_folder(&path)?,
            security: security_of(security)?,
            name,
            comment,
        };
        let mut state = self.lock();
        if state
            .folders
            .iter()
            .any(|one| same(&one.name, &folder.name))
        {
            return Err(DUPLICATE);
        }
        save(&folder)?;
        if state.folders.is_empty() {
            // Without it others would not reach it, but what is already shared is.
            _ = open_firewall();
        }
        state.folders.push(folder.clone());
        match &state.running {
            Some(running) => self.serve(running, &folder, password().is_some()),
            None => self.settle(&mut state),
        }
        Ok(Parts::default())
    }

    fn remove(&self, name: &str) -> Answer<Parts> {
        let mut state = self.lock();
        let found = state.folders.iter().position(|one| same(&one.name, name));
        let at = found.ok_or(NOT_FOUND)?;
        forget(&state.folders[at].name)?;
        let folder = state.folders.remove(at);
        if let Some(running) = &state.running {
            self.hide(running, &folder.name);
        }
        self.settle(&mut state);
        Ok(Parts::default())
    }

    fn change(&self, request: &mut Reader) -> Answer<Parts> {
        let name = request.text()?;
        let comment = request.optional(Reader::text)?;
        let security = request.take()?;
        let mut state = self.lock();
        let found = state.folders.iter().position(|one| same(&one.name, &name));
        let at = found.ok_or(NOT_FOUND)?;
        let mut new = state.folders[at].clone();
        if let Some(comment) = comment {
            check_comment(&comment)?;
            new.comment = comment;
        }
        if !security.is_empty() {
            new.security = security_of(security)?;
        }
        save(&new)?;
        state.folders[at] = new.clone();
        if let Some(running) = &state.running {
            self.hide(running, &new.name);
            self.serve(running, &new, password().is_some());
        }
        Ok(Parts::default())
    }

    fn list(&self) -> Parts {
        let state = self.lock();
        state.folders.iter().fold(Parts::default(), |parts, one| {
            let parts = parts.text(&one.name).text(&one.path).text(&one.comment);
            parts.put(&one.security)
        })
    }

    /// Whoever is in with another one goes out.
    fn set_password(&self, request: &mut Reader) -> Answer<Parts> {
        let (user, password) = (request.text()?, request.text()?);
        if !same(&user, USER) {
            return Err(USER_NOT_FOUND);
        }
        let state = self.lock();
        let secret = (!password.is_empty()).then(|| Secret {
            name: USER.into(),
            user: String::new(),
            password: password.clone(),
        });
        secrets::change(OWN, USER, secret)?;
        let Some(running) = &state.running else {
            return Ok(Parts::default());
        };
        let config = running.config.clone();
        let folders = state.folders.clone();
        self.run(async move {
            if password.is_empty() {
                _ = config.remove_user(USER).await;
                return;
            }
            _ = config.add_user(USER, password).await;
            for folder in folders {
                if let Some(access) = access_of(&folder.security) {
                    _ = config.grant_share_user(&folder.name, USER, access).await;
                }
            }
        });
        Ok(Parts::default())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn check_comment(comment: &str) -> Answer {
    const LONGEST: usize = 256;
    let is_wrong = comment.contains(char::is_control) || comment.encode_utf16().count() > LONGEST;
    if is_wrong {
        Err(INVALID_PARAMETER)
    } else {
        Ok(())
    }
}

/// The usual ones if there are none.
fn security_of(given: &[u8]) -> Answer<Vec<u8>> {
    match given.is_empty() {
        true => descriptor::from_text(USUAL).map_err(|_| INVALID_PARAMETER),
        false => {
            Descriptor::parse(given).ok_or(INVALID_PARAMETER)?;
            Ok(given.to_vec())
        }
    }
}

/// Lets in the computers that are near, unless somebody has already decided something about it.
fn open_firewall() -> Answer {
    const NAME: &str = "File and Printer Sharing (SMB-In)";
    let port = Ports {
        first: PORT,
        last: PORT,
    };
    let done = ordenes::firewall::change(|rules| {
        let is_it = |rule: &Rule| {
            !rule.is(firewall::OUTBOUND)
                && rule.protocol == firewall::TCP
                && rule.local_ports.contains(&port)
        };
        if rules.all.iter().any(is_it) {
            return Ok(());
        }
        let mut new = Rule::EMPTY;
        new.protocol = firewall::TCP;
        new.local_ports[0] = port;
        new.remotes[0] = Network::NEAR;
        ordenes::firewall::set_name(&mut new, NAME)?;
        rules.all.push(new);
        Ok(())
    });
    done.map_err(|_| ACCESS_DENIED)
}

fn attend(by: &Who, operation: u64, request: &mut Reader) -> Answer<Parts> {
    let work = WORK.get().ok_or(NOT_SUPPORTED)?;
    let is_question = matches!(operation, what::LIST | what::HAS_PASSWORD);
    if !is_question && by.level < integrity::HIGH {
        return Err(ACCESS_DENIED);
    }
    match operation {
        what::LIST => Ok(work.list()),
        what::ADD => work.add(request),
        what::REMOVE => work.remove(&request.text()?),
        what::CHANGE => work.change(request),
        what::SET_PASSWORD => work.set_password(request),
        what::HAS_PASSWORD => match same(&request.text()?, USER) {
            true => Ok(Parts::default().number(password().is_some())),
            false => Err(USER_NOT_FOUND),
        },
        _ => Err(NOT_SUPPORTED),
    }
}

pub fn start() -> Answer {
    const NO_THREADS: u32 = 164;
    const THREADS: usize = 2;
    let lowered: Lowered = native::lowered()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(THREADS)
        .enable_all()
        .on_thread_start(move || lowered.wear())
        .build()
        .map_err(|_| NO_THREADS)?;
    let state = State {
        folders: load()?,
        running: None,
    };
    let work = WORK.get_or_init(|| Work {
        runtime,
        state: Mutex::new(state),
    });
    work.settle(&mut work.lock());
    native::serve(SERVER_PIPE, attend);
    Ok(())
}

pub fn stop() {
    if let Some(running) = WORK.get().and_then(|work| work.lock().running.take()) {
        running.shutdown.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_can_use_it() {
        let access = |text: &str| access_of(&descriptor::from_text(text).ok().unwrap());
        assert_eq!(access(USUAL), Some(Access::Read));
        assert_eq!(access("D:(A;;0x1301bf;;;WD)"), Some(Access::ReadWrite));
        assert_eq!(access("D:(A;;FA;;;WD)"), Some(Access::ReadWrite));
        assert_eq!(access("D:"), None);
        assert_eq!(access("D:(D;;FA;;;WD)(A;;FA;;;WD)"), None);
        // An administrator is one only when they are asked in front of the computer.
        assert_eq!(access("D:(A;;FA;;;BA)"), None);
    }

    #[test]
    fn names() {
        for right in ["Música", "a b", "secret$", "C$"] {
            assert_eq!(check_name(right), Ok(()), "{right}");
        }
        for wrong in ["", " ", "a/b", r"a\b", "ipc$", "a*", &"a".repeat(81)] {
            assert_eq!(check_name(wrong), Err(INVALID_NAME), "{wrong}");
        }
    }
}
