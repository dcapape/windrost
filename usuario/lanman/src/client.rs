//! `LanmanWorkstation`: the folders of other computers. The kernel asks for what the programs do
//! with their files, and the libraries (`mpr` and `netapi32`), for connecting and disconnecting
//! them.

use crate::native::{self, Kernel, error_of};
use crate::remote::{Account, Handle, Root, Server};
use crate::secrets::{self, Secret, of_others};
use comun::nt::Status;
use comun::nt::integrity::HIGH;
use comun::redirector::{Info, Plain, Request, WORKSTATION_PIPE, operation, workstation as what};
use ordenes::manager::{Answer, Parts, Reader};
use ordenes::registry::{self, Path, READ, WRITE};
use ordenes::who::{Who, session_user};
use std::collections::{BTreeMap, HashMap};
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::runtime::Runtime;
use tokio::sync::Notify;

const INVALID_PARAMETER: u32 = 87;
const NOT_SUPPORTED: u32 = 50;
const BAD_NAME: u32 = 67;
const ALREADY_ASSIGNED: u32 = 85;
const NO_MORE_DEVICES: u32 = 1248;
const BAD_DEVICE: u32 = 1200;
/// Two users cannot be used at once in the same computer.
const CONFLICT: u32 = 1219;
const NOT_CONNECTED: u32 = 2250;
const OPEN_FILES: u32 = 2401;

/// The folder that is only for talking to the programs of the other computer.
const PIPES: &str = "IPC$";

/// Something that is connected.
struct Use {
    letter: Option<char>,
    root: u32,
    is_remembered: bool,
    times: u64,
}

struct State {
    servers: HashMap<String, Arc<Server>>,
    roots: BTreeMap<u32, Arc<Root>>,
    uses: Vec<Use>,
    files: HashMap<u64, (u32, Arc<Handle>)>,
    last_root: u32,
    last_file: u64,
    /// The roots of the files that are being closed: nobody waits for that.
    closing: Vec<u32>,
}

struct Work {
    kernel: Kernel,
    runtime: Runtime,
    state: Mutex<State>,
    /// Connecting and disconnecting are done one at a time.
    turn: Mutex<()>,
    /// Each time that a file has been closed.
    closed: Notify,
}

static WORK: OnceLock<Work> = OnceLock::new();

/// Nothing panics while it has one, and what is inside is always whole.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn root(&self, number: u32) -> Result<Arc<Root>, Status> {
        let found = self.roots.get(&number).cloned();
        found.ok_or(Status::CONNECTION_DISCONNECTED)
    }

    fn file(&self, root: u32, number: u64) -> Result<Arc<Handle>, Status> {
        match self.files.get(&number) {
            Some((own, file)) if *own == root => Ok(file.clone()),
            _ => Err(Status::CONNECTION_DISCONNECTED),
        }
    }

    fn find_root(&self, server: &str, share: &str) -> Option<u32> {
        let mut all = self.roots.iter();
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        all.find(|(_, root)| same(&root.server.name, server) && same(&root.share, share))
            .map(|(&number, _)| number)
    }

    /// The computer, with whom one is there if nobody says anything.
    fn server(&mut self, name: &str) -> Arc<Server> {
        let known = self.servers.entry(name.to_lowercase());
        known
            .or_insert_with(|| Server::new(name, account_of(name)))
            .clone()
    }

    fn add_root(&mut self, server: Arc<Server>, share: &str) -> u32 {
        self.last_root += 1;
        let root = Root {
            server,
            share: share.into(),
        };
        self.roots.insert(self.last_root, Arc::new(root));
        self.last_root
    }

    fn is_used(&self, server: &str) -> bool {
        self.uses.iter().any(|one| {
            let root = self.roots.get(&one.root);
            root.is_some_and(|root| root.server.name.eq_ignore_ascii_case(server))
        })
    }
}

/// The one that was saved for that computer. Without one, nobody is told who one is: that a path
/// says the name of a computer is no reason to trust it.
fn account_of(server: &str) -> Account {
    match secrets::find(&of_others(), server) {
        Some(secret) => Account::new(&secret.user, &secret.password),
        None => Account::nobody(),
    }
}

// --- What the kernel asks for ---

impl Work {
    async fn connect(&self, name: &str) -> Result<Vec<u8>, Status> {
        let (server, share) = name.split_once('\\').ok_or(Status::BAD_NETWORK_NAME)?;
        if share.eq_ignore_ascii_case(PIPES) || share.eq_ignore_ascii_case("PIPE") {
            return Err(Status::BAD_NETWORK_NAME);
        }
        let known = lock(&self.state).find_root(server, share);
        if let Some(number) = known {
            return Ok((number as u64).bytes().to_vec());
        }
        let server = lock(&self.state).server(server);
        let root = Root {
            server: server.clone(),
            share: share.into(),
        };
        if let Err(status) = root.check().await {
            self.tidy();
            return Err(status);
        }
        let mut state = lock(&self.state);
        // Someone else may have connected it in the meantime.
        let number = match state.find_root(&server.name, share) {
            Some(number) => number,
            None => {
                let number = state.add_root(server, share);
                state.uses.push(Use {
                    letter: None,
                    root: number,
                    is_remembered: false,
                    times: 1,
                });
                number
            }
        };
        Ok((number as u64).bytes().to_vec())
    }

    async fn attend(&self, request: &Request, data: &[u8]) -> Result<Vec<u8>, Status> {
        let text = || std::str::from_utf8(data).map_err(|_| Status::OBJECT_NAME_INVALID);
        let [first, second, third] = request.values;
        let root = || lock(&self.state).root(request.root);
        let file = || lock(&self.state).file(request.root, request.handle);
        let nothing = |()| Vec::new();
        let given = |info: Info| info.bytes().to_vec();
        match request.operation {
            operation::CONNECT => self.connect(text()?).await,
            operation::CREATE => {
                let done = root()?.create(text()?, first as u32, second as u32).await?;
                let (mut opened, handle) = done;
                if let Some(handle) = handle {
                    let mut state = lock(&self.state);
                    state.last_file += 1;
                    let number = state.last_file;
                    let entry = (request.root, Arc::new(handle));
                    state.files.insert(number, entry);
                    opened.handle = number;
                }
                Ok(opened.bytes().to_vec())
            }
            operation::CLOSE => {
                self.close(request.handle).await;
                let mut state = lock(&self.state);
                if let Some(at) = state.closing.iter().position(|one| *one == request.root) {
                    state.closing.swap_remove(at);
                }
                drop(state);
                self.closed.notify_waiters();
                Ok(Vec::new())
            }
            operation::FLUSH => file()?.flush().await.map(nothing),
            operation::READ => file()?.read(first, second as usize).await,
            operation::WRITE => {
                let count = file()?.write(first, data).await?;
                Ok(count.bytes().to_vec())
            }
            operation::LIST => {
                let mut answer = Vec::new();
                for (name, info) in file()?.list().await? {
                    answer.extend(info.bytes());
                    answer.extend((name.len() as u64).bytes());
                    answer.extend(name.as_bytes());
                }
                Ok(answer)
            }
            operation::INFO => file()?.info().await.map(given),
            operation::SET_INFO => {
                let done = file()?.set_info(first as u32, second, third).await;
                done.map(given)
            }
            operation::SET_SIZE => file()?.set_size(first).await.map(nothing),
            operation::SPACE => {
                let (space, name) = file()?.space().await?;
                Ok([space.bytes(), name.as_bytes()].concat())
            }
            operation::REMOVE => {
                self.wait_closing(request.root).await;
                root()?.remove(text()?, first != 0).await.map(nothing)
            }
            operation::RENAME => {
                self.wait_closing(request.root).await;
                let (from, to) = text()?.split_once('\0').ok_or(Status::INVALID_PARAMETER)?;
                let done = root()?.rename(from, to, second != 0).await;
                done.map(nothing)
            }
            _ => Err(Status::NOT_SUPPORTED),
        }
    }

    /// What is still open somewhere is not deleted until it is closed.
    async fn wait_closing(&self, root: u32) {
        loop {
            // Before looking, so that none is missed.
            let mut closed = pin!(self.closed.notified());
            closed.as_mut().enable();
            if !lock(&self.state).closing.contains(&root) {
                return;
            }
            closed.await;
        }
    }

    async fn close(&self, number: u64) {
        let found = lock(&self.state).files.remove(&number);
        if let Some((_, file)) = found {
            file.close().await;
        }
    }

    /// Forgets the folders that nobody uses, and the computers with none.
    fn tidy(&self) {
        let (mut left, mut roots_left) = (Vec::new(), Vec::new());
        {
            let state = &mut *lock(&self.state);
            let (uses, files) = (&state.uses, &state.files);
            state.roots.retain(|number, root| {
                let is_used = uses.iter().any(|one| one.root == *number)
                    || files.values().any(|(own, _)| own == number);
                if !is_used {
                    roots_left.push(*number);
                    left.push((root.server.clone(), Some(root.share.clone())));
                }
                is_used
            });
            let roots = &state.roots;
            state.servers.retain(|_, server| {
                let is_used = roots.values().any(|root| Arc::ptr_eq(&root.server, server));
                if !is_used {
                    left.push((server.clone(), None));
                }
                is_used
            });
        }
        for root in roots_left {
            // The kernel may know it by its name, and it would keep asking for it.
            _ = self.kernel.detach(None, root, true);
        }
        self.runtime.spawn(async move {
            for (server, share) in left {
                server.leave(share.as_deref()).await;
            }
        });
    }
}

/// Takes what the kernel asks for. Each thing is done on its own: a computer that takes long does
/// not hold up the others.
fn listen(work: &'static Work) {
    let mut room = Vec::new();
    loop {
        let (request, data) = match work.kernel.next(&mut room) {
            Ok((request, data)) => (request, data.to_vec()),
            // Another one is already doing it.
            Err(Status::ACCESS_DENIED) => std::process::exit(5),
            Err(_) => {
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        if request.operation == operation::CLOSE {
            lock(&work.state).closing.push(request.root);
        }
        work.runtime.spawn_blocking(move || {
            let answer = work.runtime.block_on(work.attend(&request, &data));
            if request.number == 0 {
                return;
            }
            let opened = match (&answer, request.operation) {
                (Ok(data), operation::CREATE) => u64::split(data).map(|(number, _)| number),
                _ => None,
            };
            // If whoever wanted it is no longer there, nobody would close it.
            if work.kernel.reply(request.number, answer).is_err()
                && let Some(number) = opened
            {
                work.runtime.block_on(work.close(number));
            }
        });
    }
}

// --- What the programs ask for ---

/// `\\server\share`.
fn split(remote: &str) -> Answer<(&str, &str)> {
    let rest = remote.strip_prefix(r"\\").ok_or(BAD_NAME)?;
    let (server, share) = rest
        .trim_end_matches('\\')
        .split_once('\\')
        .ok_or(BAD_NAME)?;
    match server.is_empty() || share.is_empty() || share.contains('\\') {
        true => Err(BAD_NAME),
        false => Ok((server, share)),
    }
}

/// `Z:`, or none.
fn letter_of(text: &str) -> Answer<Option<char>> {
    let mut letters = text.chars();
    match (letters.next(), letters.next(), letters.next()) {
        (None, ..) => Ok(None),
        (Some(letter), Some(':'), None) if letter.is_ascii_alphabetic() => {
            Ok(Some(letter.to_ascii_uppercase()))
        }
        _ => Err(BAD_DEVICE),
    }
}

const REMEMBERED: &str = r"HKCU\Network";

/// Where Windows writes down the drives that are there again the next time.
fn remember(letter: char, remote: &str, user: &str) -> Answer {
    const DISK: u32 = 1;
    const PROVIDER_TYPE: u32 = 0x2_0000;
    let path = Path::parse(REMEMBERED).ok_or(INVALID_PARAMETER)?;
    let key = path.child(&letter.to_string()).create(READ | WRITE)?.0;
    for (name, text) in [
        ("RemotePath", remote),
        ("UserName", user),
        ("ProviderName", "Microsoft Windows Network"),
    ] {
        key.set(name, registry::SZ, &registry::text_data(text))?;
    }
    for (name, number) in [
        ("ProviderType", PROVIDER_TYPE),
        ("ConnectionType", DISK),
        ("DeferFlags", 4),
    ] {
        key.set(name, registry::DWORD, &number.to_le_bytes())?;
    }
    Ok(())
}

fn forget(letter: char) {
    if let Some(path) = Path::parse(REMEMBERED) {
        // It may not have been remembered.
        _ = registry::delete(&path.child(&letter.to_string()), 0);
    }
}

fn remembered() -> Vec<(char, String)> {
    let Some(key) = Path::parse(REMEMBERED).and_then(|path| path.open(READ).ok()) else {
        return Vec::new();
    };
    let names = key.children().unwrap_or_default();
    let found = names.iter().filter_map(|name| {
        let letter = letter_of(&format!("{name}:")).ok()??;
        let value = key.open(name, READ).ok()?.value("RemotePath").ok()?;
        let remote = registry::until_null(&registry::units(&value.data));
        Some((letter, remote))
    });
    found.collect()
}

impl Work {
    fn add(&self, request: &mut Reader) -> Answer<Parts> {
        let letter = letter_of(&request.text()?)?;
        let remote = request.text()?;
        let (server_name, share) = split(&remote)?;
        let account = request.optional(|request| {
            let user = request.text()?;
            Ok(Account::new(&user, &request.text()?))
        })?;
        let options = request.small()?;
        let has = |option: u32| options & option != 0;
        let is_for_pipes = share.eq_ignore_ascii_case(PIPES);
        if is_for_pipes && (letter.is_some() || has(what::ANY_LETTER)) {
            return Err(BAD_DEVICE);
        }

        let _turn = lock(&self.turn);
        // One that was already there but could not be used, as without its password.
        let mut again = None;
        if let Some(letter) = letter {
            let state = lock(&self.state);
            let known = state.uses.iter().find(|one| one.letter == Some(letter));
            if let Some(known) = known {
                let root = state.roots.get(&known.root).ok_or(NOT_CONNECTED)?;
                let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
                let is_same = same(&root.server.name, server_name) && same(&root.share, share);
                if !is_same || root.server.is_live() {
                    return Err(ALREADY_ASSIGNED);
                }
                again = Some(known.root);
            }
        }
        let server = lock(&self.state).server(server_name);
        if let Some(account) = &account
            && *account != server.account()
        {
            if server.is_live() && lock(&self.state).is_used(server_name) {
                return Err(CONFLICT);
            }
            server.set_account(account.clone());
            self.runtime.block_on(server.leave(None));
        }
        let new = Root {
            server: server.clone(),
            share: share.into(),
        };
        if let Err(status) = self.runtime.block_on(new.check()) {
            self.tidy();
            return Err(error_of(status));
        }
        let number = {
            let mut state = lock(&self.state);
            let known = again.or_else(|| state.find_root(server_name, share));
            known.unwrap_or_else(|| state.add_root(server.clone(), share))
        };
        let letter = match (letter, again) {
            (Some(letter), Some(_)) => Some(letter),
            _ => {
                let done = self.assign(letter, number, server_name, share, has(what::ANY_LETTER));
                done.inspect_err(|_| self.tidy())?
            }
        };
        let is_remembered = letter.is_some() && has(what::REMEMBER);
        {
            let mut state = lock(&self.state);
            let same = |one: &&mut Use| one.letter == letter && one.root == number;
            match state.uses.iter_mut().find(same) {
                Some(known) => {
                    known.times += 1;
                    known.is_remembered |= is_remembered;
                }
                None => state.uses.push(Use {
                    letter,
                    root: number,
                    is_remembered,
                    times: 1,
                }),
            }
        }
        // It is connected, whatever happens with this: whoever asks is told, but it stays.
        if let Some(letter) = letter.filter(|_| is_remembered) {
            remember(letter, &remote, &server.account().name())?;
        }
        if let Some(account) = account.filter(|_| has(what::SAVE_PASSWORD)) {
            let secret = Secret {
                name: server_name.into(),
                user: account.name(),
                password: account.password,
            };
            secrets::change(&of_others(), server_name, Some(secret))?;
        }
        let text = letter.map_or(String::new(), |letter| format!("{letter}:"));
        Ok(Parts::default().text(&text))
    }

    /// Gives it that letter, or the last one that is free.
    fn assign(
        &self,
        letter: Option<char>,
        root: u32,
        server: &str,
        share: &str,
        any: bool,
    ) -> Answer<Option<char>> {
        let name = format!("{server}\\{share}");
        let give = |letter| match self.kernel.attach(Some(letter), root, &name) {
            Ok(()) => Ok(Some(letter)),
            Err(Status::OBJECT_NAME_COLLISION) => Err(ALREADY_ASSIGNED),
            Err(status) => Err(error_of(status)),
        };
        match letter {
            Some(letter) => give(letter),
            None if any => ('D'..='Z')
                .rev()
                .map(give)
                .find(|done| *done != Err(ALREADY_ASSIGNED))
                .unwrap_or(Err(NO_MORE_DEVICES)),
            None => Ok(None),
        }
    }

    fn cancel(&self, request: &mut Reader) -> Answer<Parts> {
        let name = request.text()?;
        let (force, forgets) = (request.number()? != 0, request.number()? != 0);
        let _turn = lock(&self.turn);
        let letter = match name.starts_with(r"\\") {
            true => None,
            false => Some(letter_of(&name)?.ok_or(BAD_DEVICE)?),
        };
        let root = {
            let state = lock(&self.state);
            let found = match letter {
                Some(_) => state.uses.iter().find(|one| one.letter == letter),
                None => {
                    let (server, share) = split(&name)?;
                    let root = state.find_root(server, share);
                    let mut uses = state.uses.iter();
                    uses.find(|one| one.letter.is_none() && Some(one.root) == root)
                }
            };
            found.map(|one| one.root)
        };
        let root = root.ok_or(NOT_CONNECTED)?;
        match self.kernel.detach(letter, root, force) {
            Ok(()) | Err(Status::OBJECT_NAME_NOT_FOUND) => {}
            Err(Status::SHARING_VIOLATION) => return Err(OPEN_FILES),
            Err(status) => return Err(error_of(status)),
        }
        {
            let state = &mut *lock(&self.state);
            state
                .uses
                .retain(|one| one.letter != letter || one.root != root);
            // What was open through another letter goes on; through this one, it cannot be told.
            if force && state.uses.iter().all(|one| one.root != root) {
                state.files.retain(|_, (own, _)| *own != root);
            }
        }
        if let Some(letter) = letter.filter(|_| forgets) {
            forget(letter);
        }
        self.tidy();
        Ok(Parts::default())
    }

    fn list(&self) -> Parts {
        let state = lock(&self.state);
        state.uses.iter().fold(Parts::default(), |parts, one| {
            let Some(root) = state.roots.get(&one.root) else {
                return parts;
            };
            let letter = one
                .letter
                .map_or(String::new(), |letter| format!("{letter}:"));
            let condition = match root.server.is_live() {
                true => what::OK,
                false => what::DISCONNECTED,
            };
            parts
                .text(&letter)
                .text(&format!(r"\\{}\{}", root.server.name, root.share))
                .text(&root.server.account().name())
                .number(condition)
                .number(one.is_remembered)
                .number(one.times)
        })
    }

    fn shares(&self, name: &str) -> Answer<Parts> {
        let server = lock(&self.state).server(name);
        let found = self.runtime.block_on(server.shares());
        self.tidy();
        let found = found.map_err(error_of)?;
        Ok(found.iter().fold(Parts::default(), |parts, share| {
            parts.text(&share.0).number(share.1).text(&share.2)
        }))
    }

    /// Those of the last time get their letter now, and are connected when they are used.
    fn restore(&self) {
        let _turn = lock(&self.turn);
        for (letter, remote) in remembered() {
            let Ok((server, share)) = split(&remote) else {
                continue;
            };
            let number = {
                let mut state = lock(&self.state);
                let known = state.find_root(server, share);
                known.unwrap_or_else(|| {
                    let server = state.server(server);
                    state.add_root(server, share)
                })
            };
            if self
                .assign(Some(letter), number, server, share, false)
                .is_ok()
            {
                lock(&self.state).uses.push(Use {
                    letter: Some(letter),
                    root: number,
                    is_remembered: true,
                    times: 1,
                });
            }
        }
        self.tidy();
    }
}

fn attend(by: &Who, operation: u64, request: &mut Reader) -> Answer<Parts> {
    const ACCESS_DENIED: u32 = 5;
    // What is connected is of whoever has signed in, and whoever is confined cannot even open the
    // pipe.
    if by.level < HIGH && by.user != session_user() {
        return Err(ACCESS_DENIED);
    }
    let work = WORK.get().ok_or(NOT_SUPPORTED)?;
    match operation {
        what::ADD => work.add(request),
        what::CANCEL => work.cancel(request),
        what::LIST => Ok(work.list()),
        what::SHARES => work.shares(&request.text()?),
        _ => Err(NOT_SUPPORTED),
    }
}

/// Whether it can work: only with the kernel of windrost.
pub fn start() -> Answer {
    const PROCEDURE_NOT_FOUND: u32 = 127;
    const NO_THREADS: u32 = 164;
    const THREADS: usize = 2;
    let kernel = Kernel::find().ok_or(PROCEDURE_NOT_FOUND)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(THREADS)
        .enable_all()
        .build()
        .map_err(|_| NO_THREADS)?;
    // What the kernel remembers of another one that has ended is not mistaken for what is new.
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_micros() as u64);
    let state = State {
        servers: HashMap::new(),
        roots: BTreeMap::new(),
        uses: Vec::new(),
        files: HashMap::new(),
        last_root: now as u32 & 0x3FFF_FFFF,
        last_file: now << 8,
        closing: Vec::new(),
    };
    let work = WORK.get_or_init(|| Work {
        kernel,
        runtime,
        state: Mutex::new(state),
        turn: Mutex::new(()),
        closed: Notify::new(),
    });
    thread::spawn(|| listen(work));
    thread::spawn(|| {
        // Until the kernel knows who answers, it lets nobody give letters.
        for _ in 0..200 {
            match work.kernel.detach(None, u32::MAX >> 1, false) {
                Err(Status::ACCESS_DENIED) => thread::sleep(Duration::from_millis(10)),
                _ => break,
            }
        }
        work.restore();
        native::serve(WORKSTATION_PIPE, attend);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_letters() {
        assert_eq!(split(r"\\nas\music"), Ok(("nas", "music")));
        assert_eq!(split(r"\\nas\music\"), Ok(("nas", "music")));
        for wrong in [
            "nas",
            r"\\nas",
            r"\\nas\",
            r"\\\music",
            r"\\nas\music\old",
            "",
        ] {
            assert_eq!(split(wrong), Err(BAD_NAME), "{wrong}");
        }
        assert_eq!(letter_of("z:"), Ok(Some('Z')));
        assert_eq!(letter_of(""), Ok(None));
        for wrong in ["z", "1:", "zz:", ":"] {
            assert_eq!(letter_of(wrong), Err(BAD_DEVICE), "{wrong}");
        }
    }
}
