//! The other computers: the session with each one, the folders in use and the files open in them.
//! `smb2` speaks the protocol; what is here is what the kernel asks for (`comun::redirector`).
//!
//! The connection can be lost at any time. It is made again when it is needed, and then what was
//! open is opened again, by its name, the first time that it is used.

use comun::nt::Status;
use comun::redirector::{Info, Opened, Space, flag, outcome};
use smb2::client::Connection;
use smb2::msg::close::CloseRequest;
use smb2::msg::create::{
    CreateAction, CreateDisposition, CreateRequest, CreateResponse, ImpersonationLevel, ShareAccess,
};
use smb2::msg::directory_info::parse_entries;
use smb2::msg::flush::FlushRequest;
use smb2::msg::query_directory::{
    FileInformationClass, QueryDirectoryFlags, QueryDirectoryRequest, QueryDirectoryResponse,
};
use smb2::msg::query_info::{InfoType, QueryInfoRequest, QueryInfoResponse};
use smb2::msg::read::{ReadRequest, ReadResponse};
use smb2::msg::set_info::SetInfoRequest;
use smb2::msg::write::{WriteRequest, WriteResponse};
use smb2::pack::{Pack, ReadCursor, Unpack};
use smb2::types::flags::FileAccessMask;
use smb2::types::{Command, CreditCharge, FileId, OplockLevel, TreeId};
use smb2::{ClientConfig, ErrorKind, SmbClient, Tree};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

pub type Answer<T = ()> = Result<T, Status>;

const PORT: u16 = 445;
/// What is said while there is no answer has to come before the kernel gives up.
const CONNECT_PATIENCE: Duration = Duration::from_secs(10);
const ANSWER_PATIENCE: Duration = Duration::from_secs(30);
/// What each credit pays for.
const CREDIT: usize = 0x1_0000;

const NO_MORE_FILES: Status = Status::NO_MORE_FILES;
const END_OF_FILE: Status = Status::END_OF_FILE;

/// Nothing panics while it has one, and what is inside is always whole.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Who one says to be.
#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    pub domain: String,
    pub user: String,
    pub password: String,
}

impl Account {
    /// Without a name: only what is open to everyone.
    pub const fn nobody() -> Self {
        Self {
            domain: String::new(),
            user: String::new(),
            password: String::new(),
        }
    }

    /// `domain\user`, or just the user.
    pub fn new(name: &str, password: &str) -> Self {
        let (domain, user) = name.split_once('\\').unwrap_or(("", name));
        Self {
            domain: domain.into(),
            user: user.into(),
            password: password.into(),
        }
    }

    pub fn name(&self) -> String {
        match self.domain.is_empty() {
            true => self.user.clone(),
            false => format!("{}\\{}", self.domain, self.user),
        }
    }
}

/// How an error of the client is told.
fn status_of(error: &smb2::Error) -> Status {
    if let Some(status) = error.status() {
        return Status(status.0);
    }
    match error.kind() {
        ErrorKind::AuthRequired | ErrorKind::GuestSessionRefused => Status::LOGON_FAILURE,
        ErrorKind::HostLookupFailed => Status::BAD_NETWORK_PATH,
        ErrorKind::TimedOut => Status::IO_TIMEOUT,
        ErrorKind::ConnectionLost | ErrorKind::SessionExpired => Status::CONNECTION_DISCONNECTED,
        ErrorKind::AccessDenied => Status::ACCESS_DENIED,
        ErrorKind::Unsupported | ErrorKind::SigningRequired => Status::NOT_SUPPORTED,
        ErrorKind::DfsReferral | ErrorKind::DfsTargetUnreachable => Status::BAD_NETWORK_NAME,
        ErrorKind::SignatureInvalid | ErrorKind::NegotiateValidationFailed => {
            Status::NETWORK_ACCESS_DENIED
        }
        ErrorKind::Io => Status::BAD_NETWORK_PATH,
        _ => Status::IO_DEVICE_ERROR,
    }
}

/// Whether there is no longer anyone at the other side, so that it is worth trying again.
fn is_lost(error: &smb2::Error) -> bool {
    /// The session or the folder that it was said to be in does not exist.
    const STALE: [u32; 3] = [0xC000_0203, 0xC000_00C9, 0xC000_035C];
    let status = error.status().map(|status| status.0);
    status.is_some_and(|status| STALE.contains(&status))
        || matches!(
            error,
            smb2::Error::Disconnected
                | smb2::Error::SessionExpired
                | smb2::Error::HandleInvalidated { .. }
                | smb2::Error::SendFailed { .. }
                | smb2::Error::ServerUnresponsive { .. }
        )
}

/// A session that works.
struct Live {
    client: SmbClient,
    trees: HashMap<String, Tree>,
}

/// Another computer, and who is said to be there.
pub struct Server {
    pub name: String,
    account: Mutex<Account>,
    live: tokio::sync::Mutex<Option<Live>>,
    /// How many times it has been connected, for telling what is from before.
    generation: Mutex<u64>,
}

/// What a request needs.
#[derive(Clone)]
struct Link {
    connection: Connection,
    tree: TreeId,
    generation: u64,
    most_read: usize,
    most_write: usize,
}

impl Link {
    async fn send(
        &self,
        command: Command,
        body: &dyn Pack,
        size: usize,
    ) -> smb2::Result<smb2::Frame> {
        let charge = CreditCharge(size.div_ceil(CREDIT).max(1) as u16);
        let tree = Some(self.tree);
        let sent = self
            .connection
            .execute_with_credits(command, body, tree, charge);
        let frame = sent.await?;
        // A warning means that there is more than what fits, and what comes is not whole.
        match Status(frame.header.status.0) {
            Status::SUCCESS => Ok(frame),
            _ => Err(smb2::Error::Protocol {
                status: frame.header.status,
                command,
            }),
        }
    }

    async fn ask<T: Unpack>(
        &self,
        command: Command,
        body: &dyn Pack,
        size: usize,
    ) -> smb2::Result<T> {
        let frame = self.send(command, body, size).await?;
        T::unpack(&mut ReadCursor::new(&frame.body))
    }
}

impl Server {
    pub fn new(name: &str, account: Account) -> Arc<Self> {
        Arc::new(Self {
            name: name.into(),
            account: Mutex::new(account),
            live: tokio::sync::Mutex::new(None),
            generation: Mutex::new(0),
        })
    }

    pub fn account(&self) -> Account {
        lock(&self.account).clone()
    }

    pub fn set_account(&self, account: Account) {
        *lock(&self.account) = account;
    }

    /// Whether there is a session now. If someone is making it, it is not known yet.
    pub fn is_live(&self) -> bool {
        let live = self.live.try_lock();
        live.is_ok_and(|live| live.as_ref().is_some_and(Live::is_there))
    }

    /// Whether that session is still the one there is.
    async fn is_in(&self, generation: u64) -> bool {
        let live = self.live.lock().await;
        live.as_ref().is_some_and(Live::is_there) && *lock(&self.generation) == generation
    }

    async fn sign_in(&self) -> smb2::Result<Live> {
        let account = self.account();
        let config = |address: String| ClientConfig {
            addr: address,
            timeout: CONNECT_PATIENCE,
            username: account.user.clone(),
            password: account.password.clone(),
            domain: account.domain.clone(),
            response_timeout: Some(ANSWER_PATIENCE),
            // The other computer does not decide where else the password is sent.
            dfs_enabled: false,
            ..Default::default()
        };
        let address = crate::names::address(&self.name, PORT).await?;
        let client = SmbClient::connect(config(address)).await?;
        *lock(&self.generation) += 1;
        Ok(Live {
            client,
            trees: HashMap::new(),
        })
    }

    /// The session and the folder, which are connected if they were not.
    async fn link(&self, share: &str) -> smb2::Result<Link> {
        let mut live = self.live.lock().await;
        if live.as_ref().is_none_or(|live| !live.is_there()) {
            *live = Some(self.sign_in().await?);
        }
        let own = live.as_mut().ok_or(smb2::Error::Disconnected)?;
        let key = share.to_lowercase();
        if !own.trees.contains_key(&key) {
            let tree = own.client.connect_share(share).await?;
            own.trees.insert(key.clone(), tree);
        }
        let tree = own.trees.get(&key).ok_or(smb2::Error::Disconnected)?;
        let connection = own.client.connection().clone();
        const MOST: usize = 1 << 20;
        let limit = |most: Option<u32>| (most.unwrap_or(CREDIT as u32) as usize).clamp(1, MOST);
        let params = connection.params();
        Ok(Link {
            tree: tree.tree_id,
            generation: *lock(&self.generation),
            most_read: limit(params.as_ref().map(|params| params.max_read_size)),
            most_write: limit(params.as_ref().map(|params| params.max_write_size)),
            connection,
        })
    }

    /// That session is of no use any more, unless there is already another one.
    async fn forget(&self, generation: u64) {
        let mut live = self.live.lock().await;
        if *lock(&self.generation) == generation {
            *live = None;
        }
    }

    /// Leaves a folder, or the computer if there is none left.
    pub async fn leave(&self, share: Option<&str>) {
        let mut live = self.live.lock().await;
        let Some(own) = live.as_mut() else { return };
        match share {
            Some(share) => {
                if let Some(tree) = own.trees.remove(&share.to_lowercase()) {
                    // If it does not answer, there is nothing else to do.
                    _ = own.client.disconnect_share(&tree).await;
                }
            }
            None => *live = None,
        }
    }

    /// What it shares with those that it lets see it: name, kind and comment.
    pub async fn shares(&self) -> Answer<Vec<(String, u32, String)>> {
        let mut live = self.live.lock().await;
        let mut is_new = false;
        loop {
            if live.as_ref().is_none_or(|live| !live.is_there()) {
                is_new = true;
                *live = Some(self.sign_in().await.map_err(|error| status_of(&error))?);
            }
            let own = live.as_mut().ok_or(Status::CONNECTION_DISCONNECTED)?;
            match own.client.list_shares().await {
                Ok(shares) => {
                    let shares = shares.into_iter();
                    return Ok(shares.map(|s| (s.name, s.share_type, s.comment)).collect());
                }
                Err(error) if is_lost(&error) && !is_new => *live = None,
                Err(error) => return Err(status_of(&error)),
            }
        }
    }
}

impl Live {
    fn is_there(&self) -> bool {
        !self.client.is_disconnected()
    }
}

/// A folder of another computer.
pub struct Root {
    pub server: Arc<Server>,
    pub share: String,
}

/// A file or a folder that is open there.
pub struct Handle {
    root: Arc<Root>,
    path: String,
    /// How to open it again: it was already there, and nothing is lost.
    flags: u32,
    id: tokio::sync::Mutex<(u64, FileId)>,
}

/// As the protocol wants it: without the first backslash.
fn plain(path: &str) -> &str {
    path.trim_matches('\\')
}

fn information(attributes: u32, size: u64, created: u64, modified: u64) -> Info {
    const DIRECTORY: u32 = 0x10;
    Info {
        // Read-only, hidden, system, folder and archive. The rest is not known here.
        attributes: (attributes & 0x37) as u64,
        size: if attributes & DIRECTORY != 0 { 0 } else { size },
        created: created as i64,
        modified: modified as i64,
    }
}

fn create_request(path: &str, flags: u32, attributes: u32) -> CreateRequest {
    const DIRECTORY_FILE: u32 = 1;
    const NON_DIRECTORY_FILE: u32 = 0x40;
    const ATTRIBUTES: u32 = 0x10_0080;
    const READ: u32 = 0x12_0089;
    const WRITE: u32 = 0x12_0116;
    const WRITE_ATTRIBUTES: u32 = 0x100;
    let has = |bit: u32| flags & bit != 0;
    let mut access = ATTRIBUTES;
    for (bit, more) in [
        (flag::READ, READ),
        (flag::WRITE, WRITE),
        (flag::WRITE_ATTRIBUTES, WRITE_ATTRIBUTES),
    ] {
        access |= if has(bit) { more } else { 0 };
    }
    let mut share = ShareAccess::FILE_SHARE_DELETE;
    for (bit, more) in [
        (flag::DENY_READ, ShareAccess::FILE_SHARE_READ),
        (flag::DENY_WRITE, ShareAccess::FILE_SHARE_WRITE),
    ] {
        share |= if has(bit) { 0 } else { more };
    }
    let overwrites = flags & flag::OVERWRITE_IF_EXISTS == flag::OVERWRITE_IF_EXISTS;
    let disposition = match (overwrites, has(flag::FAIL_IF_NEW)) {
        _ if has(flag::LOOK_UP) => CreateDisposition::FileOpen,
        (true, true) => CreateDisposition::FileOverwrite,
        (true, false) => CreateDisposition::FileOverwriteIf,
        (false, true) => CreateDisposition::FileOpen,
        (false, false) if has(flag::FAIL_IF_EXISTS) => CreateDisposition::FileCreate,
        (false, false) => CreateDisposition::FileOpenIf,
    };
    let options = match () {
        () if has(flag::LOOK_UP) => 0,
        () if has(flag::DIRECTORY) => DIRECTORY_FILE,
        () => NON_DIRECTORY_FILE,
    };
    CreateRequest {
        requested_oplock_level: OplockLevel::None,
        impersonation_level: ImpersonationLevel::Impersonation,
        desired_access: FileAccessMask::new(access),
        file_attributes: if has(flag::DIRECTORY) { 0 } else { attributes },
        share_access: ShareAccess(share),
        create_disposition: disposition,
        create_options: options,
        name: plain(path).into(),
        create_contexts: Vec::new(),
    }
}

async fn close_there(link: &Link, id: FileId) {
    let request = CloseRequest {
        flags: 0,
        file_id: id,
    };
    // Whatever it says, it is not used again.
    _ = link.send(Command::Close, &request, 0).await;
}

impl Root {
    async fn link(&self) -> smb2::Result<Link> {
        self.server.link(&self.share).await
    }

    /// It is there, and one can use it.
    pub async fn check(&self) -> Answer {
        match self.link().await {
            Ok(_) => Ok(()),
            Err(error) => Err(status_of(&error)),
        }
    }

    /// Asks for something that does not harm if it is done twice: if the session is lost, it is
    /// tried again with a new one.
    async fn ask<T>(&self, act: impl AsyncFn(&Link) -> smb2::Result<T>) -> Answer<T> {
        let mut is_first = true;
        loop {
            let link = self.link().await.map_err(|error| status_of(&error))?;
            match act(&link).await {
                Err(error) if is_lost(&error) => {
                    self.server.forget(link.generation).await;
                    if !std::mem::take(&mut is_first) {
                        return Err(status_of(&error));
                    }
                }
                result => return result.map_err(|error| status_of(&error)),
            }
        }
    }

    /// The same for what could be left half done: it is only tried again if nothing was sent.
    async fn ask_once<T>(&self, act: impl AsyncFn(&Link) -> smb2::Result<T>) -> Answer<T> {
        let link = self.link().await.map_err(|error| status_of(&error))?;
        let result = act(&link).await;
        if result.as_ref().is_err_and(is_lost) {
            self.server.forget(link.generation).await;
        }
        result.map_err(|error| status_of(&error))
    }

    /// Opens something, or only looks at it.
    pub async fn create(
        self: &Arc<Self>,
        path: &str,
        flags: u32,
        attributes: u32,
    ) -> Answer<(Opened, Option<Handle>)> {
        let request = create_request(path, flags, attributes);
        let act = async |link: &Link| {
            let answer: CreateResponse = link.ask(Command::Create, &request, 0).await?;
            Ok((answer, link.clone()))
        };
        let only_looks = flags & flag::LOOK_UP != 0;
        let result = match only_looks || flags & flag::FAIL_IF_NEW != 0 {
            true => self.ask(act).await,
            false => self.ask_once(act).await,
        };
        let nothing = |outcome: u32| Opened {
            handle: u64::MAX,
            outcome: outcome.into(),
            info: Info::default(),
        };
        let (answer, link) = match result {
            Ok(found) => found,
            Err(Status::OBJECT_NAME_NOT_FOUND | Status::NO_SUCH_FILE) => {
                return Ok((nothing(outcome::NO_FILE), None));
            }
            Err(Status::OBJECT_PATH_NOT_FOUND) => return Ok((nothing(outcome::NO_PATH), None)),
            Err(Status::OBJECT_NAME_COLLISION) => return Ok((nothing(outcome::EXISTS), None)),
            Err(status) => return Err(status),
        };
        let opened = Opened {
            handle: u64::MAX,
            outcome: match answer.create_action {
                CreateAction::FileOpened => outcome::EXISTS,
                CreateAction::FileCreated => outcome::CREATED,
                _ => outcome::REPLACED,
            }
            .into(),
            info: information(
                answer.file_attributes,
                answer.end_of_file,
                answer.creation_time.0,
                answer.last_write_time.0,
            ),
        };
        if only_looks {
            close_there(&link, answer.file_id).await;
            return Ok((opened, None));
        }
        const HOW: u32 = flag::OVERWRITE_IF_EXISTS | flag::FAIL_IF_EXISTS;
        let handle = Handle {
            root: self.clone(),
            path: path.into(),
            flags: flags & !HOW | flag::FAIL_IF_NEW,
            id: tokio::sync::Mutex::new((link.generation, answer.file_id)),
        };
        Ok((opened, Some(handle)))
    }

    pub async fn remove(&self, path: &str, is_directory: bool) -> Answer {
        const DIRECTORY_FILE: u32 = 1;
        const NON_DIRECTORY_FILE: u32 = 0x40;
        const DISPOSITION: u8 = 13;
        let options = match is_directory {
            true => DIRECTORY_FILE,
            false => NON_DIRECTORY_FILE,
        };
        self.change(path, options, DISPOSITION, vec![1]).await
    }

    pub async fn rename(&self, from: &str, to: &str, replace: bool) -> Answer {
        const RENAME: u8 = 10;
        let name: Vec<u8> = plain(to)
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut data = vec![0; 20];
        data[0] = replace as u8;
        data[16..].copy_from_slice(&(name.len() as u32).to_le_bytes());
        data.extend(name);
        self.change(from, 0, RENAME, data).await
    }

    /// Opens something only to change that of it.
    async fn change(&self, path: &str, options: u32, class: u8, data: Vec<u8>) -> Answer {
        const DELETE_ACCESS: u32 = 0x11_0080;
        const OPEN_REPARSE_POINT: u32 = 0x20_0000;
        let mut request = create_request(path, flag::LOOK_UP, 0);
        request.desired_access = FileAccessMask::new(DELETE_ACCESS);
        request.create_options = options | OPEN_REPARSE_POINT;
        self.ask_once(async |link| {
            let opened: CreateResponse = link.ask(Command::Create, &request, 0).await?;
            let change = SetInfoRequest {
                info_type: InfoType::File,
                file_info_class: class,
                additional_information: 0,
                file_id: opened.file_id,
                buffer: data.clone(),
            };
            let done = link.send(Command::SetInfo, &change, 0).await;
            close_there(link, opened.file_id).await;
            done.map(drop)
        })
        .await
    }
}

fn number<const N: usize>(data: &[u8], at: usize) -> smb2::Result<[u8; N]> {
    let found = data.get(at..).and_then(|rest| rest.first_chunk());
    found.copied().ok_or(smb2::Error::InvalidData {
        message: "the answer is too short".into(),
    })
}

fn long(data: &[u8], at: usize) -> smb2::Result<u64> {
    number(data, at).map(u64::from_le_bytes)
}

fn word(data: &[u8], at: usize) -> smb2::Result<u32> {
    number(data, at).map(u32::from_le_bytes)
}

async fn query(link: &Link, id: FileId, kind: InfoType, class: u8) -> smb2::Result<Vec<u8>> {
    let request = QueryInfoRequest {
        info_type: kind,
        file_info_class: class,
        output_buffer_length: 4096,
        additional_information: 0,
        flags: 0,
        file_id: id,
        input_buffer: Vec::new(),
    };
    let answer: QueryInfoResponse = link.ask(Command::QueryInfo, &request, 0).await?;
    Ok(answer.output_buffer)
}

async fn info_of(link: &Link, id: FileId) -> smb2::Result<Info> {
    /// `FileNetworkOpenInformation`: the four dates, both sizes and the attributes.
    const NETWORK_OPEN: u8 = 34;
    let data = query(link, id, InfoType::File, NETWORK_OPEN).await?;
    Ok(information(
        word(&data, 48)?,
        long(&data, 40)?,
        long(&data, 0)?,
        long(&data, 16)?,
    ))
}

impl Handle {
    /// Does something with it, after opening it again if it is from another session.
    async fn ask<T>(&self, act: impl AsyncFn(&Link, FileId) -> smb2::Result<T>) -> Answer<T> {
        self.root
            .ask(async |link| {
                let id = {
                    let mut id = self.id.lock().await;
                    if id.0 != link.generation {
                        let request = create_request(&self.path, self.flags, 0);
                        let answer: CreateResponse = link.ask(Command::Create, &request, 0).await?;
                        *id = (link.generation, answer.file_id);
                    }
                    id.1
                };
                act(link, id).await
            })
            .await
    }

    pub async fn close(&self) {
        let (generation, id) = *self.id.lock().await;
        // If it was from another session, it closed it all when it ended.
        if self.root.server.is_in(generation).await
            && let Ok(link) = self.root.link().await
            && link.generation == generation
        {
            close_there(&link, id).await;
        }
    }

    pub async fn flush(&self) -> Answer {
        self.ask(async |link, file_id| {
            let request = FlushRequest { file_id };
            link.send(Command::Flush, &request, 0).await.map(drop)
        })
        .await
    }

    pub async fn read(&self, offset: u64, size: usize) -> Answer<Vec<u8>> {
        let mut data = Vec::new();
        while data.len() < size {
            let start = offset + data.len() as u64;
            let part = self
                .ask(async |link, file_id| {
                    let wanted = (size - data.len()).min(link.most_read);
                    let request = ReadRequest {
                        padding: 0x50,
                        flags: 0,
                        length: wanted as u32,
                        offset: start,
                        file_id,
                        minimum_count: 0,
                        channel: 0,
                        remaining_bytes: 0,
                        read_channel_info: Vec::new(),
                    };
                    let answer: ReadResponse = link.ask(Command::Read, &request, wanted).await?;
                    Ok(answer.data)
                })
                .await;
            match part {
                Ok(part) if !part.is_empty() => data.extend(part),
                Ok(_) | Err(END_OF_FILE) => break,
                Err(status) => return Err(status),
            }
        }
        data.truncate(size);
        Ok(data)
    }

    /// Returns how much has been written.
    pub async fn write(&self, offset: u64, data: &[u8]) -> Answer<u64> {
        let mut done = 0;
        while done < data.len() {
            let count = self
                .ask(async |link, file_id| {
                    let part = &data[done..][..(data.len() - done).min(link.most_write)];
                    let request = WriteRequest {
                        data_offset: 0x70,
                        offset: offset + done as u64,
                        file_id,
                        channel: 0,
                        remaining_bytes: 0,
                        write_channel_info_offset: 0,
                        write_channel_info_length: 0,
                        flags: 0,
                        data: part.to_vec(),
                    };
                    let size = part.len();
                    let answer: WriteResponse = link.ask(Command::Write, &request, size).await?;
                    Ok((answer.count as usize).min(size))
                })
                .await?;
            if count == 0 {
                break;
            }
            done += count;
        }
        Ok(done as u64)
    }

    /// What there is in the folder.
    pub async fn list(&self) -> Answer<Vec<(String, Info)>> {
        const CLASS: FileInformationClass = FileInformationClass::FileBothDirectoryInformation;
        self.ask(async |link, file_id| {
            let mut found = Vec::new();
            let mut flags = QueryDirectoryFlags::RESTART_SCANS;
            loop {
                let request = QueryDirectoryRequest {
                    file_information_class: CLASS,
                    flags: QueryDirectoryFlags(flags),
                    file_index: 0,
                    file_id,
                    output_buffer_length: CREDIT as u32,
                    file_name: "*".into(),
                };
                let answer = link.ask(Command::QueryDirectory, &request, CREDIT).await;
                let answer: QueryDirectoryResponse = match answer {
                    Err(error)
                        if matches!(status_of(&error), NO_MORE_FILES | Status::NO_SUCH_FILE) =>
                    {
                        return Ok(found);
                    }
                    answer => answer?,
                };
                let entries = parse_entries(CLASS, &answer.output_buffer)?;
                if entries.is_empty() {
                    return Ok(found);
                }
                found.extend(entries.into_iter().map(|entry| {
                    let info = information(
                        entry.file_attributes,
                        entry.end_of_file,
                        entry.creation_time.0,
                        entry.last_write_time.0,
                    );
                    (entry.file_name, info)
                }));
                flags = 0;
            }
        })
        .await
    }

    pub async fn info(&self) -> Answer<Info> {
        self.ask(async |link, id| info_of(link, id).await).await
    }

    /// A zero keeps what there is. Returns how it is left.
    pub async fn set_info(&self, attributes: u32, created: u64, modified: u64) -> Answer<Info> {
        const BASIC: u8 = 4;
        // The last two times are those of the last use and of the last change of anything.
        let mut data: Vec<u8> = [created, 0, modified, 0]
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect();
        data.extend(attributes.to_le_bytes());
        data.extend([0; 4]);
        self.set(BASIC, data).await?;
        self.info().await
    }

    pub async fn set_size(&self, size: u64) -> Answer {
        const END_OF_FILE: u8 = 20;
        self.set(END_OF_FILE, size.to_le_bytes().to_vec()).await
    }

    async fn set(&self, class: u8, data: Vec<u8>) -> Answer {
        self.ask(async |link, file_id| {
            let request = SetInfoRequest {
                info_type: InfoType::File,
                file_info_class: class,
                additional_information: 0,
                file_id,
                buffer: data.clone(),
            };
            link.send(Command::SetInfo, &request, 0).await.map(drop)
        })
        .await
    }

    /// How much fits, and what the volume is called.
    pub async fn space(&self) -> Answer<(Space, String)> {
        const VOLUME: u8 = 1;
        const SIZE: u8 = 3;
        self.ask(async |link, id| {
            let size = query(link, id, InfoType::Filesystem, SIZE).await?;
            let volume = query(link, id, InfoType::Filesystem, VOLUME).await?;
            let sector = word(&size, 20)?;
            let unit = sector.saturating_mul(word(&size, 16)?);
            let length = word(&volume, 12)? as usize;
            let label = volume.get(18..).unwrap_or_default();
            let units = label[..length.min(label.len())].as_chunks().0.iter();
            let units: Vec<u16> = units.map(|pair| u16::from_le_bytes(*pair)).collect();
            let space = Space {
                total: long(&size, 0)?.saturating_mul(unit.into()),
                free: long(&size, 8)?.saturating_mul(unit.into()),
                unit,
                sector,
                serial: word(&volume, 8)?,
                reserved: 0,
            };
            Ok((space, String::from_utf16_lossy(&units)))
        })
        .await
    }
}
