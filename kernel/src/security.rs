//! What each program may do. Each one has credentials (a token) that say whose it is, and how much it
//! is trusted: an integrity level, as in Windows, which its children inherit and which can only go
//! down.
//!
//! Nobody changes anything that belongs to someone of a higher level: neither its processes, nor
//! its named objects, nor its windows, nor the files. Nor does anyone use the processes and the named
//! objects of another user, except for the administrators. The disk does not have
//! the permissions of each file in its own place: if nobody has decided anything about it, they depend on the folder where
//! it is (see `may_change`), and reading it is not restricted; if someone has, see
//! `fs/permissions.rs`.

use crate::object::Object;
use crate::process::Process;
use crate::scheduler;
use crate::sync::SpinLock;
use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::access::{self, CHANGES, Confined, Identity};
use comun::keeper;
use comun::nt::{Status, file, integrity, rights};
use comun::privilege;
use core::net::{IpAddr, SocketAddr};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};

/// Who somebody is, the same in all of its programs since it signs in.
pub struct Account {
    pub user: Vec<u8>,
    /// One after another, as in `Identity`.
    pub groups: Vec<u8>,
    /// The number of its session.
    logon: u64,
    /// The privileges that the local policy gives it, if somebody said which ones.
    rights: Option<u64>,
}

/// Those that somebody has signed in with.
static SIGNED_IN: SpinLock<Vec<Weak<Account>>> = SpinLock::new(Vec::new());

/// Whether some credentials of that session are still open.
pub fn is_open(logon: u64) -> bool {
    let all = SIGNED_IN.lock();
    all.iter()
        .any(|one| one.strong_count() > 0 && one.upgrade().is_some_and(|one| one.logon == logon))
}

impl Account {
    /// The number is given here. `groups` has already been checked.
    pub fn new(user: Vec<u8>, groups: Vec<u8>, rights: Option<u64>) -> Arc<Self> {
        let new = Arc::new(Self {
            user,
            groups,
            logon: next_id(),
            rights,
        });
        let mut all = SIGNED_IN.lock();
        all.retain(|one| one.strong_count() > 0);
        all.push(Arc::downgrade(&new));
        new
    }

    /// The privileges that its credentials have with that level. Those of an administrator without
    /// all its rights only have the ones of anyone.
    fn privileges(&self, level: u32) -> u64 {
        let usual = privilege::of_level(level);
        match self.rights {
            Some(rights) if level < integrity::SYSTEM => {
                let is_less =
                    level < integrity::MEDIUM || level < integrity::HIGH && self.is_administrator();
                if is_less { rights & usual } else { rights }
            }
            _ => usual,
        }
    }

    /// The user that windrost comes with.
    pub fn usual() -> Arc<Self> {
        static USUAL: SpinLock<Option<Arc<Account>>> = SpinLock::new(None);
        const LOGON: u64 = 0x1_0000;
        let mut usual = USUAL.lock();
        let usual = usual.get_or_insert_with(|| {
            Arc::new(Self {
                user: access::USER.to_vec(),
                groups: access::USUAL_GROUPS.to_vec(),
                logon: LOGON,
                rights: None,
            })
        });
        usual.clone()
    }

    fn identity(&self, level: u32) -> Identity<'_> {
        Identity {
            level,
            user: &self.user,
            groups: &self.groups,
        }
    }

    pub fn is_administrator(&self) -> bool {
        self.identity(0).is_administrator()
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.user == other.user
    }
}

/// Whose the desktop is.
static SESSION: SpinLock<Option<Arc<Account>>> = SpinLock::new(None);
/// Whether someone has to sign in before it is of anyone. Without a desktop nobody asks who it is.
static IS_ASKED: AtomicBool = AtomicBool::new(false);

pub fn session() -> Option<Arc<Account>> {
    SESSION.lock().clone()
}

pub fn set_session(account: Option<Arc<Account>>) {
    let before = core::mem::replace(&mut *SESSION.lock(), account);
    IS_ASKED.store(true, SeqCst);
    drop(before);
}

/// Whether someone has to sign in and has not yet, or has left.
pub fn is_nobody_in() -> bool {
    SESSION.lock().is_none() && IS_ASKED.load(SeqCst)
}

/// Who does something, or whose something is. Without an account, it is of nobody in particular, and
/// only the level counts.
#[derive(Clone)]
pub struct Who {
    pub level: u32,
    pub account: Option<Arc<Account>>,
}

impl From<u32> for Who {
    fn from(level: u32) -> Self {
        Self {
            level,
            account: None,
        }
    }
}

impl Who {
    /// The last part of the identifier of its account, or zero if it is not of this computer.
    pub fn account_number(&self) -> u32 {
        let start = access::USER.len() - 4;
        match self.identity().user.split_at_checked(start) {
            Some((before, number)) if before == &access::USER[..start] => {
                number.try_into().map_or(0, u32::from_le_bytes)
            }
            _ => 0,
        }
    }

    pub fn identity(&self) -> Identity<'_> {
        match &self.account {
            Some(account) => account.identity(self.level),
            None => Identity::usual(self.level),
        }
    }

    /// Whether it is the user that windrost comes with. What files have if nobody decides anything was
    /// thought for it, so there are quick answers for it that are not valid for the others.
    pub fn is_usual(&self) -> bool {
        self.identity().user == access::USER
    }

    /// Whose is what this one creates, where by its place it would be of `usual`. If it is not of
    /// another user, it stays that way.
    pub fn owner_of_new(&self, usual: &[u8]) -> Vec<u8> {
        let identity = self.identity();
        let is_own = usual == identity.user;
        let is_of_system = [access::SYSTEM, access::ADMINISTRATORS, access::INSTALLER];
        let is_shared = is_of_system.contains(&usual);
        let owner = match self.level {
            integrity::SYSTEM.. => usual,
            integrity::HIGH.. if is_own || is_shared => usual,
            integrity::HIGH.. => access::ADMINISTRATORS,
            _ if self.is_usual() && is_shared => usual,
            _ => identity.user,
        };
        owner.to_vec()
    }

    /// Whether this is of another user than `by`, who is not an administrator that acts as one.
    /// What the programs of the system have is for all of them.
    pub fn is_hidden_from(&self, by: &Self) -> bool {
        let (Some(own), Some(other)) = (&self.account, &by.account) else {
            return false;
        };
        self.level < integrity::SYSTEM && by.level < integrity::HIGH && !own.is_same(other)
    }

    /// Fails if it is of a higher level than the current thread, or of another user.
    pub fn check(&self) -> Result<(), Status> {
        match self.is_hidden_from(&who()) {
            true => Err(Status::ACCESS_DENIED),
            false => require(self.level),
        }
    }
}

/// The credentials of a process, or those that one of its threads takes for a while.
pub struct Token {
    /// It and its copies have different ones.
    pub id: u64,
    /// Another number each time that it changes.
    modified: AtomicU64,
    level: AtomicU32,
    /// Those that it has and those that are on (`comun::privilege`).
    privileges: SpinLock<[u64; 2]>,
    container: Option<Arc<Container>>,
    account: Arc<Account>,
    /// Whether it comes from those of a program of the system, like those of the services: they do
    /// not belong to whoever has signed in, even if they are worth less.
    is_of_system: bool,
}

/// What a confined program (`AppContainer`) is. It can only use what says so.
pub struct Container {
    /// See `access::Confined`.
    data: Vec<u8>,
    /// What it keeps open.
    _kept: Vec<Object>,
}

impl Container {
    /// Without its number, which is given here.
    pub fn new(mut data: Vec<u8>, kept: Vec<Object>) -> Arc<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        data[..4].copy_from_slice(&NEXT.fetch_add(1, SeqCst).to_le_bytes());
        Arc::new(Self { data, _kept: kept })
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn what(&self) -> Confined<'_> {
        Confined(&self.data)
    }
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0x1_0001);
    NEXT.fetch_add(1, SeqCst)
}

impl Token {
    /// Those of the user that windrost comes with.
    pub fn new(level: u32) -> Arc<Self> {
        Self::made(Account::usual(), level, level >= integrity::SYSTEM)
    }

    /// Only an administrator has a high level.
    pub fn of(account: Arc<Account>, level: u32) -> Arc<Self> {
        Self::made(account, level, false)
    }

    /// The other ones of an administrator: those with all its rights, or those without them.
    pub fn linked(&self, level: u32) -> Arc<Self> {
        Self::made(self.account.clone(), level, self.is_of_system)
    }

    fn made(account: Arc<Account>, level: u32, is_of_system: bool) -> Arc<Self> {
        let level = match account.is_administrator() {
            true => level,
            false => level.min(integrity::MEDIUM),
        };
        let has = account.privileges(level);
        let privileges = [has, has & privilege::enabled_at_start(level)];
        let id = next_id();
        Arc::new(Self {
            id,
            modified: AtomicU64::new(id),
            level: AtomicU32::new(level),
            privileges: SpinLock::new(privileges),
            container: None,
            account,
            is_of_system,
        })
    }

    /// Another one just like it, or with fewer rights.
    pub fn copy(&self, level: u32) -> Arc<Self> {
        self.confined(level, self.container.clone())
    }

    /// Another one, of a program that is confined.
    pub fn confined(&self, level: u32, container: Option<Arc<Container>>) -> Arc<Self> {
        let level = self.level().min(level);
        let id = next_id();
        let copy = Arc::new(Self {
            id,
            modified: AtomicU64::new(id),
            level: AtomicU32::new(level),
            privileges: SpinLock::new([0; 2]),
            container,
            account: self.account.clone(),
            is_of_system: self.is_of_system,
        });
        let left = copy.account.privileges(copy.level());
        *copy.privileges.lock() = self.privileges().map(|bits| bits & left);
        copy
    }

    pub fn account(&self) -> &Arc<Account> {
        &self.account
    }

    /// Whether whoever has it ends when whoever has signed in leaves: everything that is not of the
    /// system.
    pub fn ends_with_session(&self) -> bool {
        !self.is_of_system && self.level() < integrity::SYSTEM && self.who().account_number() != 0
    }

    pub fn who(&self) -> Who {
        Who {
            level: self.level(),
            account: Some(self.account.clone()),
        }
    }

    /// Fails if whoever has these credentials cannot act as that account: as its own anyone can, and
    /// as another one, only an administrator with the privilege for it.
    pub fn may_act_as(&self, account: &Account) -> Result<(), Status> {
        let has_privilege = self.privileges()[1] >> privilege::IMPERSONATE & 1 != 0;
        let can = match self.level() {
            integrity::SYSTEM.. => true,
            integrity::HIGH.. => has_privilege,
            _ => false,
        };
        match can || self.account.is_same(account) {
            true => Ok(()),
            false => Err(Status::PRIVILEGE_NOT_HELD),
        }
    }

    pub fn is_of_system(&self) -> bool {
        self.is_of_system
    }

    pub fn container(&self) -> Option<&Arc<Container>> {
        self.container.as_ref()
    }

    /// Whether the other one would take a confined program out of where it is.
    pub fn escapes(&self, other: &Self) -> bool {
        let package = |token: &Self| {
            let container = token.container()?;
            Some(container.what().package().to_vec())
        };
        let own = package(self);
        own.is_some() && own != package(other)
    }

    pub fn privileges(&self) -> [u64; 2] {
        *self.privileges.lock()
    }

    /// Turns on, turns off and takes away privileges. Those that it does not have are not given.
    pub fn adjust(&self, [on, off, gone]: [u64; 3]) {
        let mut privileges = self.privileges.lock();
        let [present, enabled] = &mut *privileges;
        *present &= !gone;
        *enabled = (*enabled & !off | on) & *present;
        self.modified.store(next_id(), SeqCst);
    }

    pub fn modified(&self) -> u64 {
        self.modified.load(SeqCst)
    }

    /// The session that whoever has it started: that of the system or that of its user.
    pub fn logon(&self) -> u64 {
        const SYSTEM: u64 = 0x3E7;
        match self.level() >= integrity::SYSTEM {
            true => SYSTEM,
            false => self.account.logon,
        }
    }

    pub fn level(&self) -> u32 {
        self.level.load(SeqCst)
    }

    /// There is no way back up.
    pub fn lower(&self, level: u32) -> Result<(), Status> {
        match self.level.fetch_min(level, SeqCst) >= level {
            true => {
                self.adjust([0, 0, !self.account.privileges(level)]);
                Ok(())
            }
            false => Err(Status::PRIVILEGE_NOT_HELD),
        }
    }
}

/// The level with which the current thread acts. What the kernel does on its own has no limits.
pub fn level() -> u32 {
    match scheduler::current_thread() {
        Some(thread) => thread.level(),
        None => of_kernel().level,
    }
}

/// For whom the threads of the kernel act in its own tests.
static TESTED: SpinLock<Option<Who>> = SpinLock::new(None);

/// Only for the tests of the kernel, which have no user threads. It changes nothing in those that
/// there are.
pub fn test_as(token: Option<&Token>) {
    *TESTED.lock() = token.map(Token::who);
}

fn of_kernel() -> Who {
    let tested = TESTED.lock().clone();
    tested.unwrap_or_else(|| integrity::SYSTEM.into())
}

/// Who the current thread acts for. What the kernel does on its own has no limits.
pub fn who() -> Who {
    match scheduler::current_thread() {
        Some(thread) => thread.who(),
        None => of_kernel(),
    }
}

/// Fails if the current thread does not have that privilege on.
pub fn need(number: u32) -> Result<(), Status> {
    let is_on = |token: &Token| token.privileges()[1] >> number & 1 != 0;
    let held = scheduler::current_thread().is_none_or(|thread| {
        let own = thread.token.lock().clone();
        is_on(own.as_ref().unwrap_or(&thread.process.token))
    });
    match held {
        true => Ok(()),
        false => Err(Status::PRIVILEGE_NOT_HELD),
    }
}

/// What the current thread is confined to, if it is.
pub fn container() -> Option<Arc<Container>> {
    let thread = scheduler::current_thread()?;
    let own = thread.token.lock().clone();
    own.as_ref()
        .unwrap_or(&thread.process.token)
        .container
        .clone()
}

/// Fails if the current thread is confined.
pub fn outside() -> Result<(), Status> {
    match container() {
        None => Ok(()),
        Some(_) => Err(Status::ACCESS_DENIED),
    }
}

/// Whether what the current thread is confined to is something else than what that is.
fn is_foreign(other: &Token) -> bool {
    let Some(thread) = scheduler::current_thread() else {
        return false;
    };
    let own = thread.token.lock().clone();
    own.as_ref().unwrap_or(&thread.process.token).escapes(other)
}

/// Whether what is at that address counts as the local network. As in Windows, in a public network
/// everything counts as the Internet.
fn is_local(ip: IpAddr, in_private: bool) -> bool {
    in_private
        && match ip.to_canonical() {
            IpAddr::V4(ip) => {
                ip.is_private() || ip.is_link_local() || ip.is_broadcast() || ip.is_multicast()
            }
            IpAddr::V6(ip) => {
                ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_multicast()
            }
        }
}

impl Container {
    /// Whether it can talk to that address of another computer. `in_private`: whether this one is in
    /// a private network.
    pub fn may_reach(&self, to: IpAddr, in_private: bool) -> bool {
        let what = self.what();
        match is_local(to, in_private) {
            true => what.can(access::PRIVATE_NETWORK),
            false => what.can(access::INTERNET) || what.can(access::INTERNET_SERVER),
        }
    }

    /// Whether another computer can call it.
    pub fn may_be_called(&self, from: IpAddr, in_private: bool) -> bool {
        self.what().can(match is_local(from, in_private) {
            true => access::PRIVATE_NETWORK,
            false => access::INTERNET_SERVER,
        })
    }
}

/// Whether the current thread can talk to that address with a socket that is not confined. Those that
/// are, are looked at when they do it.
pub fn may_reach(to: SocketAddr) -> Result<(), Status> {
    match container().is_none_or(|container| container.may_reach(to.ip(), crate::net::is_private()))
    {
        true => Ok(()),
        false => Err(Status::ACCESS_DENIED),
    }
}

/// Whether it can wait for others to call, also with one of those.
pub fn may_listen() -> Result<(), Status> {
    let can = |container: Arc<Container>| {
        let what = container.what();
        what.can(access::INTERNET_SERVER) || what.can(access::PRIVATE_NETWORK)
    };
    match container().is_none_or(can) {
        true => Ok(()),
        false => Err(Status::ACCESS_DENIED),
    }
}

/// The name that an object has for the current thread. Those of a confined program are its own, and
/// nobody else finds them, except for what the libraries of the system share.
pub fn own_name(name: String) -> String {
    match container() {
        Some(container) if !keeper::SHARED.contains(&name.as_str()) => {
            crate::names::confined(&name, container.what().package())
        }
        _ => name,
    }
}

/// Fails if the current thread has less than that level.
pub fn require(level: u32) -> Result<(), Status> {
    match self::level() >= level {
        true => Ok(()),
        false => Err(Status::ACCESS_DENIED),
    }
}

/// Fails if that process has a higher level than the current thread, or is of another user.
pub fn check_process(process: &Process) -> Result<(), Status> {
    process.token.who().check()
}

/// What the generic rights mean for a type of object, and which ones those of a lower level can
/// have.
struct Meaning {
    read: u32,
    write: u32,
    execute: u32,
    all: u32,
    lower: u32,
}

/// The types whose handles are looked at. Files and pipes have their own way of doing it.
fn meaning(object: &Object) -> Option<Meaning> {
    use rights::SYNCHRONIZE;
    let new = |read, write, execute, all, lower| {
        Some(Meaning {
            read,
            write,
            execute,
            all,
            lower: lower | rights::READ_CONTROL,
        })
    };
    // The numbers are those of the generic mappings that Windows documents.
    match object {
        Object::Process(_) => {
            let lower = rights::process::QUERY_LIMITED | SYNCHRONIZE;
            new(0x2_0410, 0x2_0BEA, 0x12_1001, 0x1F_FFFF, lower)
        }
        Object::Thread(_) => {
            let lower = rights::thread::QUERY_LIMITED | SYNCHRONIZE;
            new(0x2_0048, 0x2_0437, 0x12_0800, 0x1F_FFFF, lower)
        }
        Object::Token(_) => new(0x2_0008, 0x2_00E0, 0x2_0000, 0xF_01FF, rights::token::QUERY),
        Object::Event(_) | Object::Semaphore(_) | Object::Timer(_) => {
            new(0x2_0001, 0x2_0002, 0x12_0000, 0x1F_0003, 1 | SYNCHRONIZE)
        }
        // Waiting for it is taking it, and whoever takes it can keep the others from going on.
        Object::Mutant(_) => new(0x2_0001, 0x2_0000, 0x12_0000, 0x1F_0001, 1),
        Object::Job(_) => new(
            0x2_0004,
            0x2_000B,
            0x12_0000,
            0x1F_003F,
            rights::job::QUERY | SYNCHRONIZE,
        ),
        Object::Section(_) => new(0x2_0005, 0x2_0002, 0x2_0008, 0xF_001F, 1 | 4 | 8),
        Object::Extra(extra) => {
            let [read, write, execute, all, lower] = extra.rights()?;
            new(read, write, execute, all, lower)
        }
        _ => None,
    }
}

/// Whether handles to it are checked.
pub fn is_checked(object: &Object) -> bool {
    meaning(object).is_some()
}

/// All the rights that its type has.
pub fn all_rights(object: &Object) -> u32 {
    const OF_FILE: u32 = 0x1F_01FF;
    meaning(object).map_or(OF_FILE, |meaning| meaning.all)
}

/// The rights that a handle gets when `wanted` is asked for. `owner` is whose the object is.
pub fn grant(object: &Object, wanted: u32, owner: impl Into<Who>) -> Result<u32, Status> {
    let owner = owner.into();
    let Some(meaning) = meaning(object) else {
        return Ok(rights::EVERYTHING);
    };
    let is_foreign = match object {
        Object::Process(process) => is_foreign(&process.token),
        Object::Thread(thread) => is_foreign(&thread.process.token),
        _ => false,
    };
    if is_foreign {
        return Err(Status::ACCESS_DENIED);
    }
    let own = who();
    // Of another user only what it is can be seen, as the list of what is running does.
    let is_hidden = owner.is_hidden_from(&own);
    if is_hidden && !matches!(object, Object::Process(_) | Object::Thread(_)) {
        return Err(Status::ACCESS_DENIED);
    }
    let is_lower = own.level < owner.level || is_hidden;
    let mut granted = wanted & !(rights::GENERIC | rights::MAXIMUM_ALLOWED);
    for (generic, specific) in [
        (rights::GENERIC_READ, meaning.read),
        (rights::GENERIC_WRITE, meaning.write),
        (rights::GENERIC_EXECUTE, meaning.execute),
        (rights::GENERIC_ALL, meaning.all),
    ] {
        if wanted & generic != 0 {
            granted |= specific;
        }
    }
    if wanted & rights::MAXIMUM_ALLOWED != 0 {
        granted |= match is_lower {
            true => meaning.lower,
            false => meaning.all,
        };
    }
    if is_lower && granted & !meaning.lower != 0 {
        return Err(Status::ACCESS_DENIED);
    }
    // Whoever can do the most can do the least.
    let implied = match object {
        Object::Process(_) => [
            (rights::process::QUERY, rights::process::QUERY_LIMITED),
            (rights::process::SET, rights::process::SET_LIMITED),
        ],
        Object::Thread(_) => [
            (rights::thread::QUERY, rights::thread::QUERY_LIMITED),
            (rights::thread::SET, rights::thread::SET_LIMITED),
        ],
        _ => [(0, 0); 2],
    };
    for (more, less) in implied {
        if granted & more != 0 {
            granted |= less;
        }
    }
    Ok(granted)
}

/// Whether a path is that folder or something inside it. Both in lowercase.
fn is_in(folder: &str, path: &str) -> bool {
    let rest = path.strip_prefix(folder);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// Whether the current thread can open what is at that path to do that with it, whatever its
/// permissions say. What the guardian keeps is not for anyone else, not even to look at; and the
/// folders where it is cannot change their name, because then it would be somewhere else.
pub fn may_open(drive: char, path: &str, access: u32) -> Result<(), Status> {
    if level() >= integrity::SYSTEM || drive != 'C' {
        return Ok(());
    }
    let path = path.trim_end_matches('\\').to_lowercase();
    let is_kept = is_in(keeper::FOLDER, &path);
    // Those of the other users are there too.
    let is_fixed = FIXED_FOLDERS.contains(&path.as_str())
        || path
            .rsplit_once('\\')
            .is_some_and(|(folder, _)| folder == USERS)
            && !who().is_usual();
    let holds = is_in(&path, keeper::FOLDER)
        || is_in(&path, keeper::SYSTEM)
        || level() < integrity::HIGH && is_fixed;
    let moves = access & file::DELETE != 0 && holds;
    let is_of_keeper = access & CHANGES != 0 && is_keeper_file(&path);
    match is_kept || moves || is_of_keeper {
        true => Err(Status::ACCESS_DENIED),
        false => Ok(()),
    }
}

/// Whether the permissions of a path can be changed. Those of the guardian cannot. If somebody locks
/// the user out of the folders of the system, see `Permissions::rescue`.
pub fn may_protect(path: &str) -> bool {
    level() >= integrity::SYSTEM || !is_of_keeper(path)
}

/// Whether a path is of the guardian or of what it keeps.
pub fn is_of_keeper(path: &str) -> bool {
    let path = path.trim_end_matches('\\').to_lowercase();
    is_in(keeper::FOLDER, &path) || is_keeper_file(&path)
}

/// The files that windrost has just put on the disk and that belong to whoever installs it, in
/// lowercase and without the drive.
static INSTALLED: SpinLock<BTreeSet<String>> = SpinLock::new(BTreeSet::new());

/// Writes them down. They are paths with the drive.
pub fn set_installed<'a>(files: impl Iterator<Item = &'a str>) {
    let files = files.filter(|path| keeper::is_protected(path));
    let files = files
        .map(|path| path["C:".len()..].to_lowercase())
        .collect();
    *INSTALLED.lock() = files;
}

pub fn installed() -> BTreeSet<String> {
    INSTALLED.lock().clone()
}

/// Whether, even if nobody has decided anything, not even an administrator can decide who uses that
/// path without taking it first.
pub fn is_of_installer(path: &str) -> bool {
    let path = path.trim_end_matches('\\').to_lowercase();
    INSTALLER_FOLDERS.contains(&path.as_str()) || INSTALLED.lock().contains(&path)
}

/// What a path is for the permissions that files have if nobody decides otherwise.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// The folder of the guardian.
    Kept,
    /// Something that the guardian is made of.
    OfKeeper,
    /// One of the folders of the system that belong to whoever installs it.
    Installer,
    /// A file that windrost brings.
    Installed,
    /// The other folders of the system, such as the Start menu of all the users.
    System,
    /// The root, and the folders that cannot change their name.
    Fixed,
    /// A file at the root.
    RootFile,
    /// The rest, which are like the folder where they are.
    Common,
}

/// `path` is in lowercase and does not end in a backslash.
pub fn place(path: &str, is_folder: bool) -> Place {
    let is_system = |folder: &&str| folder.trim_end_matches('\\') == path;
    if path == keeper::FOLDER {
        Place::Kept
    } else if is_keeper_file(path) {
        Place::OfKeeper
    } else if INSTALLER_FOLDERS.contains(&path) {
        Place::Installer
    } else if SYSTEM_FOLDERS.iter().any(|folder| is_system(folder)) {
        Place::System
    } else if !is_folder && INSTALLED.lock().contains(path) {
        Place::Installed
    } else if path.is_empty() || is_private(path) || FIXED_FOLDERS.contains(&path) {
        Place::Fixed
    } else if !is_folder && path.rfind('\\') == Some(0) {
        Place::RootFile
    } else {
        Place::Common
    }
}

/// Whose is what nobody has given to anyone. It is not written down who creates each file.
pub fn owner_of(place: Place, path: &str) -> &'static [u8] {
    let is_system = |folder: &&str| is_in(folder.trim_end_matches('\\'), path);
    match place {
        Place::Kept | Place::OfKeeper => access::SYSTEM,
        _ if is_in(keeper::FOLDER, path) => access::SYSTEM,
        Place::Installer | Place::Installed => access::INSTALLER,
        Place::Fixed if path.is_empty() => access::INSTALLER,
        Place::Fixed if is_private(path) => access::USER,
        Place::Fixed => access::SYSTEM,
        Place::System | Place::RootFile => access::ADMINISTRATORS,
        _ if SYSTEM_FOLDERS.iter().any(|folder| is_system(folder)) => access::ADMINISTRATORS,
        _ => access::USER,
    }
}

/// One of the folders where a program of low integrity can write.
pub fn is_low(path: &str) -> bool {
    LOW_FOLDERS
        .iter()
        .any(|folder| folder.trim_end_matches('\\') == path)
}

/// Where the folders of the users are.
const USERS: &str = r"\users";

/// The folder of the user that windrost comes with. Those of the others say in their own permissions
/// whose they are, which whoever creates them puts there.
pub const PROFILE: &str = r"\users\usuario";

/// Whether it is one of the folders that are only for that user: its own, and the one where its
/// programs and those of the system leave their temporary files. The others have theirs inside their
/// own folder.
pub fn is_private(path: &str) -> bool {
    path == PROFILE || path == r"\temp"
}

/// Where a program of low integrity can write, with everything there is inside.
const LOW_FOLDERS: [&str; 2] = [
    r"\users\usuario\appdata\locallow\",
    r"\users\usuario\appdata\local\temp\low\",
];

/// What only those of high integrity can change, with everything there is inside. The registry is
/// in the first one, and the last ones are the Start menu of all the users and what the folder of a
/// new user starts with.
const SYSTEM_FOLDERS: [&str; 5] = [
    r"\windows\",
    r"\program files\",
    r"\program files (x86)\",
    r"\programdata\microsoft\windows\start menu\",
    r"\users\default\",
];

/// Those of them that belong to whoever installs the system. What is inside inherits from them.
const INSTALLER_FOLDERS: [&str; 4] = [
    r"\windows",
    r"\windows\system32",
    r"\program files",
    r"\program files (x86)",
];

/// The folders that the ones above are in, and those of the users, which cannot change their name
/// either: the rest of the system would not find them.
const FIXED_FOLDERS: [&str; 5] = [
    r"\users",
    r"\users\usuario",
    r"\programdata",
    r"\programdata\microsoft",
    r"\programdata\microsoft\windows",
];

/// Those that the guardian is made of. They only change when windrost itself is updated.
fn is_keeper_file(path: &str) -> bool {
    let path = path.to_lowercase();
    let name = path.strip_prefix(keeper::SYSTEM);
    let name = name.and_then(|name| name.strip_prefix('\\'));
    name.is_some_and(|name| keeper::FILES.contains(&name))
}

/// What something that is going to change is.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    File,
    Folder,
}

/// Whether the current thread can create, write, delete or rename what is at that path, which has
/// already been walked: it has no links and starts with a backslash.
pub fn may_change(drive: char, path: &str, kind: Kind) -> Result<(), Status> {
    let level = level();
    if level >= integrity::HIGH {
        let is_of_keeper = level < integrity::SYSTEM && drive == 'C' && is_keeper_file(path);
        return match is_of_keeper {
            true => Err(Status::ACCESS_DENIED),
            false => Ok(()),
        };
    }
    let mut path: String = path.to_lowercase();
    if level >= integrity::MEDIUM {
        let trimmed = path.trim_end_matches('\\').len();
        path.truncate(trimmed);
        // As in Windows, at the root anyone can create folders, but not files: that is where what
        // the machine starts with is.
        let is_at_root = path.rfind('\\').is_none_or(|at| at == 0);
        let is_fixed = path.is_empty()
            || is_at_root && (kind == Kind::File || FIXED_FOLDERS.contains(&path.as_str()));
        // The folders themselves count too.
        path.push('\\');
        let is_system = is_fixed || SYSTEM_FOLDERS.iter().any(|folder| path.starts_with(folder));
        return match drive == 'C' && is_system {
            true => Err(Status::ACCESS_DENIED),
            false => Ok(()),
        };
    }
    let is_inside = |folder: &&str| path.len() > folder.len() && path.starts_with(*folder);
    match drive == 'C' && LOW_FOLDERS.iter().any(|folder| is_inside(folder)) {
        true => Ok(()),
        false => Err(Status::ACCESS_DENIED),
    }
}
