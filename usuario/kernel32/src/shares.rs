//! `mpr`: the shared folders of other computers, for the programs. `net_folders.rs` asks for them
//! to `lanman.exe`, which is who knows how to use them.

use crate::accounts::own_name;
use crate::net_folders::{Table, Use, connect, disconnect, own_or, same, shares_of, uses};
use crate::service::Result;
use crate::services::to_ansi;
use crate::text::{to_wide, wide};
use alloc::vec::Vec;
use comun::redirector::workstation;
use comun::user::Lock;
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

const SUCCESS: u32 = 0;
const INVALID_HANDLE: u32 = 6;
const NOT_SUPPORTED: u32 = 50;
const BAD_KIND: u32 = 66;
const BAD_NAME: u32 = 67;
const INVALID_PARAMETER: u32 = 87;
const MORE_DATA: u32 = 234;
const NO_MORE_ITEMS: u32 = 259;
const BAD_DEVICE: u32 = 1200;
const BAD_PROVIDER: u32 = 1204;
const NOT_CONTAINER: u32 = 1207;
const NO_NETWORK: u32 = 1222;
const NOT_CONNECTED: u32 = 2250;

const BACKSLASH: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;
/// The name that Windows gives to whoever takes care of these folders.
const PROVIDER: &str = "Microsoft Windows Network";
const PROVIDER_KIND: u32 = 0x2_0000;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn code(result: Result) -> u32 {
    result.err().unwrap_or(SUCCESS)
}

macro_rules! answers {
    ($($answer:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $answer
        }
    )*)* };
}

answers! {
    NOT_CONNECTED => { WNetRestoreSingleConnectionW }
    NO_NETWORK => {
        WNetConnectionDialog WNetConnectionDialog1A WNetConnectionDialog1W WNetDisconnectDialog
        WNetDisconnectDialog1A WNetDisconnectDialog1W MultinetGetConnectionPerformanceA
        MultinetGetConnectionPerformanceW
    }
}

// --- Texts of both kinds ---

/// The text of a program, in UTF-16 or not. Nothing is a null pointer.
unsafe fn given(text: *const u8, is_ansi: bool) -> Option<Vec<u16>> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        Some(match is_ansi {
            true => {
                let mut text = to_wide(text);
                text.pop();
                text
            }
            false => wide(text.cast()).to_vec(),
        })
    }
}

/// The size counts characters, with the null.
unsafe fn give(text: &[u16], is_ansi: bool, target: *mut u8, size: *mut u32) -> Result {
    if size.is_null() {
        return Err(INVALID_PARAMETER);
    }
    let whole: Vec<u8> = match is_ansi {
        true => to_ansi(text).into_iter().chain([0]).collect(),
        false => {
            let units = text.iter().chain(&[0]);
            units.flat_map(|unit| unit.to_le_bytes()).collect()
        }
    };
    let needed = whole.len() as u32 / if is_ansi { 1 } else { 2 };
    // SAFETY: the caller guarantees `size` characters.
    unsafe {
        if target.is_null() || *size < needed {
            *size = needed;
            return Err(MORE_DATA);
        }
        target.copy_from_nonoverlapping(whole.as_ptr(), whole.len());
    }
    Ok(())
}

/// The size counts bytes.
unsafe fn give_table(table: Table, target: *mut u8, size: *mut u32) -> Result {
    if size.is_null() {
        return Err(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees `size` bytes.
    unsafe {
        if target.is_null() || (*size as usize) < table.size() {
            *size = table.size() as u32;
            return Err(MORE_DATA);
        }
        table.write(target);
    }
    Ok(())
}

// --- What describes a folder or a computer ---

const DISK: u32 = 1;
/// A folder and a computer.
const SHARE: u32 = 3;
const SERVER: u32 = 2;
const CONNECTABLE: u32 = 1;
const CONTAINER: u32 = 2;

/// `NETRESOURCEW` or `NETRESOURCEA`.
#[derive(Clone, Default)]
struct Resource {
    scope: u32,
    kind: u32,
    display: u32,
    usage: u32,
    local: Option<Vec<u16>>,
    remote: Vec<u16>,
    comment: Vec<u16>,
}

impl Resource {
    unsafe fn read(block: *const u8, is_ansi: bool) -> Result<Self> {
        if block.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller guarantees it.
        unsafe {
            let number = |at: usize| block.add(at).cast::<u32>().read_unaligned();
            let text =
                |at: usize| given(block.add(at).cast::<*const u8>().read_unaligned(), is_ansi);
            Ok(Self {
                scope: number(0),
                kind: number(4),
                display: number(8),
                usage: number(12),
                local: text(16),
                remote: text(24).unwrap_or_default(),
                comment: Vec::new(),
            })
        }
    }

    fn put(&self, table: &mut Table, is_ansi: bool) {
        for number in [self.scope, self.kind, self.display, self.usage] {
            table.number(number);
        }
        table.text(self.local.as_deref(), is_ansi);
        table.text(Some(&self.remote), is_ansi);
        let comment = Some(&self.comment[..]).filter(|comment| !comment.is_empty());
        table.text(comment, is_ansi);
        table.text(Some(&units(PROVIDER)), is_ansi);
    }

    fn of_use(one: &Use, scope: u32) -> Self {
        Self {
            scope,
            kind: DISK,
            display: SHARE,
            usage: CONNECTABLE,
            local: (!one.local.is_empty()).then(|| one.local.clone()),
            remote: one.remote.clone(),
            comment: Vec::new(),
        }
    }
}

/// `\\server`, `\share` if there is one, and what comes after.
fn split(path: &[u16]) -> Option<(&[u16], &[u16], &[u16])> {
    let rest = path.strip_prefix(&[BACKSLASH, BACKSLASH])?;
    let end = |text: &[u16]| {
        let at = text.iter().position(|&unit| unit == BACKSLASH);
        at.unwrap_or(text.len())
    };
    let server = end(rest);
    if server == 0 {
        return None;
    }
    let after = &rest[server..];
    let share = match after {
        [] => 0,
        [_, name @ ..] => 1 + end(name),
    };
    Some((&path[..2 + server], &after[..share], &after[share..]))
}

// --- Connecting ---

/// `CONNECT_UPDATE_PROFILE`, `CONNECT_REDIRECT` and `CONNECT_CMD_SAVECRED`.
const UPDATE_PROFILE: u32 = 1;
const REDIRECT: u32 = 0x80;
const SAVE_PASSWORD: u32 = 0x1000;

/// It gives the letter that has been used, if one has.
fn add(
    resource: &Resource,
    password: Option<Vec<u16>>,
    user: Option<Vec<u16>>,
    flags: u32,
) -> Result<Vec<u16>> {
    const ANY: u32 = 0;
    if ![ANY, DISK].contains(&resource.kind) {
        return Err(BAD_KIND);
    }
    let local = resource.local.as_deref().unwrap_or_default();
    let account = match (user, password) {
        (None, None) => None,
        (user, password) => Some((
            own_or(&user.unwrap_or_default()),
            password.unwrap_or_default(),
        )),
    };
    let account = account
        .as_ref()
        .map(|(user, password)| (&user[..], &password[..]));
    let mut options = 0;
    for (flag, option) in [
        (UPDATE_PROFILE, workstation::REMEMBER),
        (SAVE_PASSWORD, workstation::SAVE_PASSWORD),
    ] {
        if flags & flag != 0 {
            options |= option;
        }
    }
    if flags & REDIRECT != 0 && local.is_empty() {
        options |= workstation::ANY_LETTER;
    }
    connect(local, &resource.remote, account, options)
}

macro_rules! connects {
    ($($is_ansi:literal: $type:ty => $one:ident $two:ident $three:ident $four:ident $use:ident
        $use_four:ident $cancel:ident $cancel_two:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $one(
            remote: *const $type,
            password: *const $type,
            local: *const $type,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let Some(remote) = given(remote.cast(), $is_ansi) else {
                    return BAD_NAME;
                };
                let local = given(local.cast(), $is_ansi);
                let resource = Resource { kind: DISK, local, remote, ..Resource::default() };
                let password = given(password.cast(), $is_ansi);
                // It is remembered, as in the first versions of Windows.
                code(add(&resource, password, None, UPDATE_PROFILE).map(drop))
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $two(
            resource: *const u8,
            password: *const $type,
            user: *const $type,
            flags: u32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe { $three(0, resource, password, user, flags) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $three(
            _window: u64,
            resource: *const u8,
            password: *const $type,
            user: *const $type,
            flags: u32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let password = given(password.cast(), $is_ansi);
                let user = given(user.cast(), $is_ansi);
                let done = Resource::read(resource, $is_ansi)
                    .and_then(|resource| add(&resource, password, user, flags));
                code(done.map(drop))
            }
        }

        /// The packed passwords are not understood.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $four(
            window: u64,
            resource: *const u8,
            secret: *const u8,
            _secret_size: u32,
            flags: u32,
            _options: *const u8,
            _options_size: u32,
        ) -> u32 {
            if !secret.is_null() {
                return NOT_SUPPORTED;
            }
            // SAFETY: the caller guarantees it.
            unsafe { $three(window, resource, core::ptr::null(), core::ptr::null(), flags) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $use(
            _window: u64,
            resource: *const u8,
            password: *const $type,
            user: *const $type,
            flags: u32,
            target: *mut $type,
            size: *mut u32,
            result: *mut u32,
        ) -> u32 {
            /// It has a letter.
            const LOCAL_DRIVE: u32 = 0x100;
            // SAFETY: the caller guarantees it.
            unsafe {
                let password = given(password.cast(), $is_ansi);
                let user = given(user.cast(), $is_ansi);
                let done = Resource::read(resource, $is_ansi).and_then(|resource| {
                    // Whether it fits is said before connecting.
                    if !target.is_null() && !size.is_null() {
                        let longest = resource.remote.len() as u32 + 1;
                        if *size < longest {
                            *size = longest;
                            return Err(MORE_DATA);
                        }
                    }
                    let letter = add(&resource, password, user, flags)?;
                    if !result.is_null() {
                        *result = if letter.is_empty() { 0 } else { LOCAL_DRIVE };
                    }
                    if target.is_null() {
                        return Ok(());
                    }
                    let name = if letter.is_empty() { &resource.remote } else { &letter };
                    give(name, $is_ansi, target.cast(), size)
                });
                code(done)
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $use_four(
            window: u64,
            resource: *const u8,
            secret: *const u8,
            _secret_size: u32,
            flags: u32,
            _options: *const u8,
            _options_size: u32,
            target: *mut $type,
            size: *mut u32,
            result: *mut u32,
        ) -> u32 {
            if !secret.is_null() {
                return NOT_SUPPORTED;
            }
            let none = core::ptr::null();
            // SAFETY: the caller guarantees it.
            unsafe { $use(window, resource, none, none, flags, target, size, result) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $cancel(name: *const $type, force: i32) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe { $cancel_two(name, UPDATE_PROFILE, force) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $cancel_two(
            name: *const $type,
            flags: u32,
            force: i32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            match unsafe { given(name.cast(), $is_ansi) } {
                Some(name) => code(disconnect(&name, force != 0, flags & UPDATE_PROFILE != 0)),
                None => INVALID_PARAMETER,
            }
        }
    )* };
}

connects! {
    false: u16 => WNetAddConnectionW WNetAddConnection2W WNetAddConnection3W WNetAddConnection4W
        WNetUseConnectionW WNetUseConnection4W WNetCancelConnectionW WNetCancelConnection2W
    true: u8 => WNetAddConnectionA WNetAddConnection2A WNetAddConnection3A WNetAddConnection4A
        WNetUseConnectionA WNetUseConnection4A WNetCancelConnectionA WNetCancelConnection2A
}

// --- What there is ---

/// What has the letter with which a text starts.
fn of_drive(path: &[u16], is_whole: bool) -> Result<Use> {
    let drive = match path {
        [letter, COLON, rest @ ..]
            if u8::try_from(*letter).is_ok_and(|letter| letter.is_ascii_alphabetic())
                && (!is_whole || rest.is_empty()) =>
        {
            &path[..2]
        }
        _ => return Err(BAD_DEVICE),
    };
    // Without the service, no drive is of the network.
    let mut all = uses().unwrap_or_default().into_iter();
    all.find(|one| same(&one.local, drive)).ok_or(NOT_CONNECTED)
}

/// `UNIVERSAL_NAME_INFO` and `REMOTE_NAME_INFO`.
unsafe fn universal(
    path: Option<Vec<u16>>,
    level: u32,
    is_ansi: bool,
    target: *mut u8,
    size: *mut u32,
) -> Result {
    const UNIVERSAL: u32 = 1;
    const REMOTE: u32 = 2;
    let path = path.ok_or(INVALID_PARAMETER)?;
    let one = of_drive(&path, false)?;
    let rest = &path[2..];
    let whole = [&one.remote[..], rest].concat();
    let mut table = Table::default();
    table.text(Some(&whole), is_ansi);
    match level {
        UNIVERSAL => {}
        REMOTE => {
            table.text(Some(&one.remote), is_ansi);
            table.text(Some(rest), is_ansi);
        }
        _ => return Err(INVALID_PARAMETER),
    }
    // SAFETY: the caller guarantees it.
    unsafe { give_table(table, target, size) }
}

/// Without a name, that of whoever started the program.
fn user_of(name: Option<Vec<u16>>) -> Result<Vec<u16>> {
    let Some(name) = name.filter(|name| !name.is_empty()) else {
        return Ok(units(&own_name()));
    };
    let is_it = |one: &Use| same(&one.local, &name) || same(&one.remote, &name);
    let one = uses()?.into_iter().find(is_it).ok_or(NOT_CONNECTED)?;
    Ok(own_or(&one.user))
}

/// Who contains a folder, or what a path is and what is left of it.
fn parent(resource: &Resource) -> Result<Resource> {
    let (server, share, _) = split(&resource.remote).ok_or(BAD_NAME)?;
    if share.is_empty() {
        return Err(NOT_CONTAINER);
    }
    Ok(Resource {
        kind: DISK,
        display: SERVER,
        usage: CONTAINER,
        remote: server.to_vec(),
        ..Resource::default()
    })
}

macro_rules! questions {
    ($($is_ansi:literal: $type:ty => $connection:ident $universal:ident $user:ident $provider:ident
        $network:ident $information:ident $parent:ident $open:ident $next:ident $error:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $connection(
            local: *const $type,
            remote: *mut $type,
            size: *mut u32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let Some(local) = given(local.cast(), $is_ansi).filter(|_| !size.is_null()) else {
                    return INVALID_PARAMETER;
                };
                code(of_drive(&local, true).and_then(|one| {
                    give(&one.remote, $is_ansi, remote.cast(), size)
                }))
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $universal(
            path: *const $type,
            level: u32,
            target: *mut u8,
            size: *mut u32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe { code(universal(given(path.cast(), $is_ansi), level, $is_ansi, target, size)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $user(
            name: *const $type,
            target: *mut $type,
            size: *mut u32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let user = user_of(given(name.cast(), $is_ansi));
                code(user.and_then(|user| give(&user, $is_ansi, target.cast(), size)))
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $provider(
            kind: u32,
            target: *mut $type,
            size: *mut u32,
        ) -> u32 {
            match kind {
                // SAFETY: the caller guarantees it.
                PROVIDER_KIND => unsafe {
                    code(give(&units(PROVIDER), $is_ansi, target.cast(), size))
                },
                _ => NO_NETWORK,
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $network(name: *const $type, target: *mut Network) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let name = given(name.cast(), $is_ansi).unwrap_or_default();
                if !same(&name, &units(PROVIDER)) {
                    return BAD_PROVIDER;
                }
                match target.as_mut() {
                    Some(target) if target.size as usize >= size_of::<Network>() => {
                        *target = Network::OWN;
                        SUCCESS
                    }
                    _ => INVALID_PARAMETER,
                }
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $information(
            resource: *const u8,
            target: *mut u8,
            size: *mut u32,
            rest: *mut *const $type,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                code(Resource::read(resource, $is_ansi).and_then(|resource| {
                    let (server, share, after) = split(&resource.remote).ok_or(BAD_NAME)?;
                    let is_server = share.is_empty();
                    let found = Resource {
                        kind: DISK,
                        display: if is_server { SERVER } else { SHARE },
                        usage: if is_server { CONTAINER } else { CONNECTABLE },
                        remote: [server, share].concat(),
                        ..Resource::default()
                    };
                    // The rest goes at the end, as one more pointer that is not of the structure.
                    let mut table = Table::default();
                    found.put(&mut table, $is_ansi);
                    let at = 48;
                    table.text(Some(after), $is_ansi);
                    give_table(table, target, size)?;
                    if !rest.is_null() {
                        *rest = target.add(at).cast::<*const $type>().read_unaligned();
                    }
                    Ok(())
                }))
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $parent(
            resource: *const u8,
            target: *mut u8,
            size: *mut u32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                code(Resource::read(resource, $is_ansi).and_then(|resource| {
                    let mut table = Table::default();
                    parent(&resource)?.put(&mut table, $is_ansi);
                    give_table(table, target, size)
                }))
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $open(
            scope: u32,
            kind: u32,
            _usage: u32,
            from: *const u8,
            list: *mut u64,
        ) -> u32 {
            if list.is_null() {
                return INVALID_PARAMETER;
            }
            // SAFETY: the caller guarantees it.
            unsafe {
                *list = 0;
                let from = match from.is_null() {
                    true => None,
                    false => match Resource::read(from, $is_ansi) {
                        Ok(from) => Some(from),
                        Err(error) => return error,
                    },
                };
                code(open_list(scope, kind, from).map(|handle| *list = handle))
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $next(
            list: u64,
            count: *mut u32,
            target: *mut u8,
            size: *mut u32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe { code(next(list, count, target, size, $is_ansi)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $error(
            error: *mut u32,
            text: *mut $type,
            text_size: u32,
            name: *mut $type,
            name_size: u32,
        ) -> u32 {
            if error.is_null() {
                return INVALID_PARAMETER;
            }
            // Whoever takes care of a network explains its errors here: this one has none that
            // Windows does not already have.
            // SAFETY: the caller guarantees it.
            unsafe {
                *error = SUCCESS;
                for (text, size) in [(text, text_size), (name, name_size)] {
                    if !text.is_null() && size > 0 {
                        text.write(0);
                    }
                }
            }
            SUCCESS
        }
    )* };
}

questions! {
    false: u16 => WNetGetConnectionW WNetGetUniversalNameW WNetGetUserW WNetGetProviderNameW
        WNetGetNetworkInformationW WNetGetResourceInformationW WNetGetResourceParentW
        WNetOpenEnumW WNetEnumResourceW WNetGetLastErrorW
    true: u8 => WNetGetConnectionA WNetGetUniversalNameA WNetGetUserA WNetGetProviderNameA
        WNetGetNetworkInformationA WNetGetResourceInformationA WNetGetResourceParentA
        WNetOpenEnumA WNetEnumResourceA WNetGetLastErrorA
}

/// `NETINFOSTRUCT`.
#[repr(C)]
pub struct Network {
    size: u32,
    version: u32,
    status: u32,
    characteristics: u32,
    handle: u64,
    kind: u16,
    printers: u32,
    drives: u32,
}

impl Network {
    const OWN: Self = Self {
        size: size_of::<Self>() as u32,
        version: 0x0A00_0000,
        status: SUCCESS,
        characteristics: 0,
        handle: 0,
        kind: (PROVIDER_KIND >> 16) as u16,
        printers: 0,
        // Any letter.
        drives: 0x3FF_FFFF,
    };
}

// --- Lists ---

struct List {
    handle: u64,
    left: Vec<Resource>,
}

static LISTS: Lock<Vec<List>> = Lock::new(Vec::new());

fn open_list(scope: u32, kind: u32, from: Option<Resource>) -> Result<u64> {
    const CONNECTED: u32 = 1;
    const GLOBAL: u32 = 2;
    const REMEMBERED: u32 = 3;
    static NEXT: AtomicU64 = AtomicU64::new(0x4D50_0000);
    let mut left: Vec<Resource> = match (scope, from) {
        // Without the service there is nothing connected.
        (CONNECTED | REMEMBERED, _) => {
            let all = uses().unwrap_or_default();
            let all = all
                .iter()
                .filter(|one| scope == CONNECTED || one.is_remembered);
            all.map(|one| Resource::of_use(one, scope)).collect()
        }
        // Which computers there are is not known, but what each one shares is.
        (GLOBAL, Some(from)) => match split(&from.remote) {
            Some((server, [], [])) => {
                let folder = |(name, kind, comment): (Vec<u16>, u32, Vec<u16>)| Resource {
                    scope: GLOBAL,
                    // Those of `SHARE_INFO_1` start at zero, and hidden ones have a bit on top.
                    kind: (kind & 0xFFFF) + 1,
                    display: SHARE,
                    usage: CONNECTABLE,
                    local: None,
                    remote: [server, &[BACKSLASH], &name].concat(),
                    comment,
                };
                let all = shares_of(server)?.into_iter();
                all.filter(|one| one.0.last() != Some(&(b'$' as u16)))
                    .map(folder)
                    .collect()
            }
            _ => return Err(NOT_CONTAINER),
        },
        _ => return Err(NO_NETWORK),
    };
    if kind != 0 {
        left.retain(|one| kind & one.kind != 0);
    }
    left.reverse();
    let handle = NEXT.fetch_add(4, SeqCst);
    LISTS.lock().push(List { handle, left });
    Ok(handle)
}

/// As many as are asked for, or as many as fit. What does not fit is left for the next time.
unsafe fn next(
    handle: u64,
    count: *mut u32,
    target: *mut u8,
    size: *mut u32,
    is_ansi: bool,
) -> Result {
    if count.is_null() || size.is_null() || target.is_null() {
        return Err(INVALID_PARAMETER);
    }
    let mut lists = LISTS.lock();
    let list = lists.iter_mut().find(|list| list.handle == handle);
    let list = list.ok_or(INVALID_HANDLE)?;
    // SAFETY: the caller guarantees it.
    let (wanted, room) = unsafe { (count.replace(0) as usize, *size as usize) };
    if list.left.is_empty() {
        return Err(NO_MORE_ITEMS);
    }
    let table = |how_many: usize| {
        let mut table = Table::default();
        let first = list.left.iter().rev().take(how_many);
        first.for_each(|one| one.put(&mut table, is_ansi));
        table
    };
    let most = wanted.min(list.left.len());
    let fits = (1..=most).take_while(|&how_many| table(how_many).size() <= room);
    let how_many = fits.last().unwrap_or(0);
    // SAFETY: the caller guarantees it, and it has just been measured.
    unsafe {
        if how_many == 0 {
            *size = table(1).size() as u32;
            return Err(MORE_DATA);
        }
        table(how_many).write(target);
        *count = how_many as u32;
    }
    list.left.truncate(list.left.len() - how_many);
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "system" fn WNetCloseEnum(handle: u64) -> u32 {
    let mut lists = LISTS.lock();
    let before = lists.len();
    lists.retain(|list| list.handle != handle);
    if lists.len() < before {
        SUCCESS
    } else {
        INVALID_HANDLE
    }
}
