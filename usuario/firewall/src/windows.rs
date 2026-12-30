//! The firewall of Windows, with what Microsoft documents for managing it: `INetFwPolicy2` for the
//! rules, and the events of the Windows Filtering Platform for what has been blocked. Reading the
//! rules is allowed to anyone; for the rest it has to be opened as an administrator.

use crate::com::{Code, Flag, Guid, Object, Text, Variant, check};
use crate::model::{Blocked, Field, Origin, Policy, Profile, Result, Rule, Setting, System};
use ordenes::either;
use ordenes::firewall::text::{any, near};
use ordenes::registry::{until_null, wide};
use std::collections::HashMap;
use std::ffi::{CStr, c_void};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr::{null, null_mut};
use std::time::{SystemTime, UNIX_EPOCH};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn GetProcAddress(module: usize, name: *const i8) -> usize;
    fn QueryDosDeviceW(name: *const u16, target: *mut u16, size: u32) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn IsUserAnAdmin() -> i32;
    fn ShellExecuteW(
        owner: usize,
        verb: *const u16,
        file: *const u16,
        parameters: *const u16,
        folder: *const u16,
        show: i32,
    ) -> isize;
}

/// The one of mi-os is asked for in another way.
pub fn is_mios() -> bool {
    // SAFETY: both names end in a null, and `ntdll.dll` is always loaded.
    unsafe {
        let library = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        GetProcAddress(library, c"NtQueryFirewall".as_ptr().cast()) != 0
    }
}

/// The argument of the window that is opened as an administrator, so that it does not give way to
/// the one that opens it.
/// On mi-os, whether it has not been opened with fewer rights.
pub fn is_administrator() -> bool {
    // SAFETY: it takes nothing.
    unsafe { IsUserAnAdmin() != 0 }
}

pub const ELEVATED: &str = "/elevado";

/// Opens the program again as an administrator. Windows asks the user first.
pub fn open_as_administrator(owner: usize) -> bool {
    const NORMAL: i32 = 1;
    const LAST_ERROR: isize = 32;
    let Ok(program) = std::env::current_exe() else {
        return false;
    };
    let (verb, arguments) = (wide("runas"), wide(ELEVATED));
    let program = wide(&program.to_string_lossy());
    // SAFETY: all the texts end in a null.
    unsafe {
        let (verb, program) = (verb.as_ptr(), program.as_ptr());
        ShellExecuteW(owner, verb, program, arguments.as_ptr(), null(), NORMAL) > LAST_ERROR
    }
}

/// A function of a library of the system, which mi-os may not have.
fn function(library: &str, name: &CStr) -> io::Result<usize> {
    const ONLY_SYSTEM: u32 = 0x800;
    // SAFETY: both names end in a null.
    let found = unsafe {
        let library = LoadLibraryExW(wide(library).as_ptr(), 0, ONLY_SYSTEM);
        if library == 0 {
            return Err(io::Error::last_os_error());
        }
        GetProcAddress(library, name.as_ptr().cast())
    };
    match found {
        0 => Err(io::Error::last_os_error()),
        found => Ok(found),
    }
}

// --- `netfw.h` ---

const POLICY_CLASS: Guid = Guid(
    0xE2B3_C97F,
    0x6AE1,
    0x41AC,
    [0x81, 0x7A, 0xF6, 0xF9, 0x21, 0x66, 0xD7, 0xDD],
);
const RULE_CLASS: Guid = Guid(
    0x2C5B_C43E,
    0x3369,
    0x4C33,
    [0xAB, 0x0C, 0xBE, 0x94, 0x69, 0x67, 0x7A, 0xF4],
);
const POLICY: Guid = Guid(
    0x9832_5047,
    0xC671,
    0x4174,
    [0x8D, 0x81, 0xDE, 0xFC, 0xD3, 0xF0, 0x31, 0x86],
);
const RULE: Guid = Guid(
    0xAF23_0D27,
    0xBABA,
    0x4E42,
    [0xAC, 0xED, 0xF5, 0x24, 0xF2, 0x2C, 0xFC, 0xE2],
);
/// The same one, since Windows 8.
const RULE_3: Guid = Guid(
    0xB215_63FF,
    0xD696,
    0x4222,
    [0xAB, 0x46, 0x4E, 0x89, 0xB7, 0x3A, 0xB3, 0x4A],
);
/// `IEnumVARIANT`.
const ENUMERATOR: Guid = Guid(0x0002_0404, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

/// Places in the table of `INetFwPolicy2`. Where there are two, the second one writes.
mod policy {
    pub const PROFILES_IN_USE: usize = 7;
    pub const IS_ON: usize = 8;
    pub const BLOCKS_EVERYTHING: usize = 12;
    pub const RULES: usize = 18;
    pub const RESET: usize = 22;
    pub const INBOUND: usize = 23;
    pub const OUTBOUND: usize = 25;
    pub const MODIFY_STATE: usize = 28;
}

/// That of `INetFwRules`.
mod rules {
    pub const ADD: usize = 8;
    pub const REMOVE: usize = 9;
    pub const ENUMERATE: usize = 11;
}

/// That of `INetFwRule`, reading. Writing is the next one.
mod rule {
    pub const NAME: usize = 7;
    pub const DESCRIPTION: usize = 9;
    pub const PROGRAM: usize = 11;
    pub const SERVICE: usize = 13;
    pub const PROTOCOL: usize = 15;
    pub const LOCAL_PORTS: usize = 17;
    pub const REMOTE_PORTS: usize = 19;
    pub const LOCAL_ADDRESSES: usize = 21;
    pub const REMOTE_ADDRESSES: usize = 23;
    pub const ICMP_TYPES: usize = 25;
    pub const DIRECTION: usize = 27;
    pub const INTERFACES: usize = 29;
    pub const INTERFACE_TYPES: usize = 31;
    pub const ENABLED: usize = 33;
    pub const GROUP: usize = 35;
    pub const PROFILES: usize = 37;
    pub const ACTION: usize = 41;
    // From here on, only in the third version.
    pub const EDGE_OPTIONS: usize = 43;
    pub const PACKAGE: usize = 45;
    pub const OWNER: usize = 47;
    pub const LOCAL_USERS: usize = 49;
    pub const REMOTE_USERS: usize = 51;
    pub const REMOTE_MACHINES: usize = 53;
    pub const SECURITY: usize = 55;
}

const INBOUND: i32 = 1;
const OUTBOUND: i32 = 2;
const BLOCK: i32 = 0;
const ALLOW: i32 = 1;
const YES: Flag = -1;

const ICMP: [u32; 2] = [1, 58];
const EVERY_PROFILE: u32 = 0x7FFF_FFFF;
/// The three that there are.
fn all_profiles() -> [(&'static str, u32); 3] {
    [
        (either!("Dominio", "Domain"), 1),
        (either!("Privada", "Private"), 2),
        (either!("Pública", "Public"), 4),
    ]
}

const ALL_THREE: u32 = 7;

// SAFETY of these four: the place is that of a property of that type, according to `netfw.h`.
fn get<T: Default>(object: &Object, place: usize) -> io::Result<T> {
    let mut value = T::default();
    unsafe {
        type Get<T> = unsafe extern "system" fn(*mut c_void, *mut T) -> Code;
        check(object.method::<Get<T>>(place)(object.pointer(), &mut value))?;
    }
    Ok(value)
}

fn put<T>(object: &Object, place: usize, value: T) -> io::Result<()> {
    type Put<T> = unsafe extern "system" fn(*mut c_void, T) -> Code;
    unsafe { check(object.method::<Put<T>>(place + 1)(object.pointer(), value)) }
}

fn get_text(object: &Object, place: usize) -> io::Result<String> {
    type Get = unsafe extern "system" fn(*mut c_void, *mut Text) -> Code;
    let mut text = Text::NONE;
    unsafe { check(object.method::<Get>(place)(object.pointer(), &mut text))? };
    Ok(text.read())
}

/// Without text, a null, which is how Windows leaves something without choosing.
fn put_text(object: &Object, place: usize, text: &str) -> io::Result<()> {
    let text = match text {
        "" => Text::NONE,
        text => Text::new(text),
    };
    put(object, place, text.raw())
}

/// One of the rules of Windows. What is written in it is applied at once.
#[derive(Clone)]
pub struct Native(Object);

// --- In writing ---

/// As Windows writes them, to how they are shown.
fn show_ports(text: &str) -> String {
    match text.trim() {
        "" | "*" => any().into(),
        text => split(text).join(", "),
    }
}

fn split(text: &str) -> Vec<&str> {
    text.split(',').map(str::trim).collect()
}

fn is_any(text: &str) -> bool {
    ["", "*", "any", "cualquiera"].contains(&text.trim().to_lowercase().as_str())
}

/// One address, without the mask if it says nothing and with a length if it can be.
fn show_address(text: &str) -> String {
    if text.eq_ignore_ascii_case("LocalSubnet") {
        return near().into();
    }
    if let Some((first, last)) = text.split_once('-')
        && first == last
    {
        return first.into();
    }
    let Some((address, mask)) = text.split_once('/') else {
        return text.into();
    };
    let length = match mask.parse() {
        Ok(IpAddr::V4(mask)) => {
            let bits = mask.to_bits();
            let is_plain = bits.leading_ones() + bits.trailing_zeros() == 32;
            is_plain.then(|| bits.leading_ones())
        }
        _ => mask.parse().ok(),
    };
    let most = if address.contains(':') { 128 } else { 32 };
    match length {
        Some(length) if length == most => address.into(),
        Some(length) => format!("{address}/{length}"),
        None => text.into(),
    }
}

fn show_addresses(text: &str) -> String {
    match text.trim() {
        "" | "*" => any().into(),
        text => {
            let all: Vec<String> = split(text).into_iter().map(show_address).collect();
            all.join(", ")
        }
    }
}

/// How Windows wants the ports or the addresses. `None` if there is something it cannot be.
fn to_windows(text: &str, is_ports: bool) -> std::result::Result<String, String> {
    if is_any(text) {
        return Ok("*".into());
    }
    let one = |part: &str| {
        let lower = part.to_lowercase();
        if !is_ports {
            return match lower.as_str() {
                "subred local" | "local subnet" | "localsubnet" => Ok("LocalSubnet".into()),
                "" => Err(either!(
                    format!("Sobra una coma: «{text}»."),
                    format!("There is a comma too many: “{text}”.")
                )),
                _ => Ok(part.to_owned()),
            };
        }
        // Besides numbers there are words, such as RPC.
        let is_word = part.starts_with(|c: char| c.is_ascii_alphabetic());
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let number = |text: &str| text.trim().parse::<u16>().ok();
        match (number(first), number(last)) {
            _ if is_word => Ok(part.to_owned()),
            (Some(first), Some(last)) if first == last => Ok(first.to_string()),
            (Some(first), Some(last)) if first < last => Ok(format!("{first}-{last}")),
            _ => Err(either!(
                format!(
                    "«{part}» no es un puerto. Valen números del 0 al 65535 e intervalos: 80, \
                     5000-5010."
                ),
                format!(
                    "“{part}” is not a port. Numbers from 0 to 65535 and ranges are valid: 80, \
                     5000-5010."
                )
            )),
        }
    };
    let all: std::result::Result<Vec<String>, String> = split(text).into_iter().map(one).collect();
    Ok(all?.join(","))
}

/// The text of `@library,-number` or `@{package?resource}`, which is how the names of the groups come
/// and those of the rules of the applications of the Store.
fn resolve(text: &str) -> String {
    type Load = unsafe extern "system" fn(*const u16, *mut u16, u32, *const c_void) -> Code;
    if !text.starts_with('@') {
        return text.into();
    }
    let Ok(load) = function("shlwapi.dll", c"SHLoadIndirectString") else {
        return text.into();
    };
    let mut result = [0; 512];
    // SAFETY: it is its signature, and the size is that of the text.
    let code = unsafe {
        let load = std::mem::transmute::<usize, Load>(load);
        load(wide(text).as_ptr(), result.as_mut_ptr(), 512, null())
    };
    match code {
        0 => until_null(&result),
        _ => text.into(),
    }
}

/// The conditions that are not shown in their own place. An empty one is not a condition.
fn extra(object: &Object, protocol: u32) -> String {
    let text = |place| get_text(object, place).unwrap_or_default();
    let mut all = Vec::new();
    match text(rule::SERVICE).as_str() {
        "" => {}
        "*" => all.push(either!("solo servicios", "services only").into()),
        name => all.push(either!(
            format!("servicio {name}"),
            format!("service {name}")
        )),
    }
    let addresses = text(rule::LOCAL_ADDRESSES);
    if !is_any(&addresses) {
        all.push(either!(
            format!("dirección local {}", show_addresses(&addresses)),
            format!("local address {}", show_addresses(&addresses))
        ));
    }
    let types = text(rule::ICMP_TYPES);
    if ICMP.contains(&protocol) && !is_any(&types) {
        all.push(either!(
            format!("tipos de ICMP {types}"),
            format!("ICMP types {types}")
        ));
    }
    let interfaces = text(rule::INTERFACE_TYPES);
    if !interfaces.is_empty() && !interfaces.eq_ignore_ascii_case("All") {
        all.push(either!(
            format!("conexiones {interfaces}"),
            format!("connections {interfaces}")
        ));
    }
    if get::<Variant>(object, rule::INTERFACES).is_ok_and(|one| !one.is_empty()) {
        all.push(either!("algunas tarjetas de red", "some network cards").into());
    }
    if let Ok(third) = object.query(&RULE_3) {
        let text = |place| get_text(&third, place).unwrap_or_default();
        if !text(rule::PACKAGE).is_empty() {
            all.push(
                either!(
                    "una aplicación de la Tienda",
                    "an application from the Store"
                )
                .into(),
            );
        }
        let users = [rule::LOCAL_USERS, rule::REMOTE_USERS, rule::REMOTE_MACHINES];
        if users.iter().any(|place| !text(*place).is_empty()) {
            all.push(either!("algunos usuarios o equipos", "some users or computers").into());
        }
        if get::<i32>(&third, rule::SECURITY).is_ok_and(|flags| flags != 0) {
            all.push(either!("conexión segura (IPsec)", "secure connection (IPsec)").into());
        }
    }
    all.join("; ")
}

fn read_rule(object: Object, groups: &mut HashMap<String, String>) -> io::Result<Rule> {
    let text = |place| get_text(&object, place);
    let protocol = get::<i32>(&object, rule::PROTOCOL)? as u32;
    let ports = |place| match Rule::has_ports(protocol) {
        true => text(place).map(|ports| show_ports(&ports)),
        false => Ok(String::new()),
    };
    let group = text(rule::GROUP).unwrap_or_default();
    let group = groups
        .entry(group)
        .or_insert_with_key(|group| resolve(group));
    Ok(Rule {
        name: resolve(&text(rule::NAME)?),
        is_enabled: get::<Flag>(&object, rule::ENABLED)? != 0,
        is_outbound: get::<i32>(&object, rule::DIRECTION)? == OUTBOUND,
        blocks: get::<i32>(&object, rule::ACTION)? == BLOCK,
        program: text(rule::PROGRAM)?,
        protocol,
        local_ports: ports(rule::LOCAL_PORTS)?,
        remote_ports: ports(rule::REMOTE_PORTS)?,
        remotes: show_addresses(&text(rule::REMOTE_ADDRESSES)?),
        profiles: get::<i32>(&object, rule::PROFILES)? as u32 & ALL_THREE,
        extra: extra(&object, protocol),
        group: group.clone(),
        origin: Origin::Windows(Native(object)),
    })
}

// --- Changes ---

/// How a new one is, with everything that is chosen here different so that it is written.
fn blank(new: &Rule) -> Rule {
    const NOTHING: u32 = u32::MAX;
    Rule {
        is_enabled: !new.is_enabled,
        blocks: !new.blocks,
        protocol: NOTHING,
        remotes: String::new(),
        profiles: NOTHING,
        ..Rule::new(new.is_outbound)
    }
}

/// Writes what is different between two rules, or says what Windows does not admit. The order
/// matters: it only admits the ports that go with the protocol that there is at that moment.
fn write(object: &Object, old: &Rule, new: &Rule) -> std::result::Result<(), (Field, String)> {
    let failed = |field, what: &'static str| {
        move |error| {
            (
                field,
                explain(
                    &either!(
                        format!("Windows no admite {what}"),
                        format!("Windows does not accept {what}")
                    ),
                    &error,
                ),
            )
        }
    };
    let words =
        |field, text: &str, is_ports| to_windows(text, is_ports).map_err(|why| (field, why));
    let enable = |value: bool| {
        let flag = if value { YES } else { 0 };
        put(object, rule::ENABLED, flag).map_err(failed(
            Field::Name,
            either!("habilitarla o deshabilitarla", "enabling or disabling it"),
        ))
    };
    let is_other = old.protocol != new.protocol;
    let mut is_enabled = old.is_enabled;
    if is_other && is_enabled {
        // For a moment it has no ports, and it would be for all of them.
        enable(false)?;
        is_enabled = false;
    }
    if old.name != new.name {
        let result = put_text(object, rule::NAME, &new.name);
        result.map_err(failed(Field::Name, either!("ese nombre", "that name")))?;
    }
    if old.program != new.program {
        let result = put_text(object, rule::PROGRAM, &new.program);
        result.map_err(failed(
            Field::Program,
            either!("ese programa", "that program"),
        ))?;
    }
    if is_other {
        let mut unused = Vec::new();
        if Rule::has_ports(old.protocol) {
            unused.extend([rule::LOCAL_PORTS, rule::REMOTE_PORTS]);
        }
        if ICMP.contains(&old.protocol) {
            unused.push(rule::ICMP_TYPES);
        }
        let mut result = unused
            .into_iter()
            .try_for_each(|place| put_text(object, place, "*"));
        result = result.and_then(|()| put(object, rule::PROTOCOL, new.protocol as i32));
        result.map_err(failed(
            Field::LocalPorts,
            either!("ese protocolo", "that protocol"),
        ))?;
    }
    if Rule::has_ports(new.protocol) {
        // Those of the other protocol have just been removed.
        let is_same = |old: &str, new: &str| new == if is_other { any() } else { old };
        if !is_same(&old.local_ports, &new.local_ports) {
            let ports = words(Field::LocalPorts, &new.local_ports, true)?;
            let result = put_text(object, rule::LOCAL_PORTS, &ports);
            result.map_err(failed(
                Field::LocalPorts,
                either!("esos puertos locales", "those local ports"),
            ))?;
        }
        if !is_same(&old.remote_ports, &new.remote_ports) {
            let ports = words(Field::RemotePorts, &new.remote_ports, true)?;
            let result = put_text(object, rule::REMOTE_PORTS, &ports);
            result.map_err(failed(
                Field::RemotePorts,
                either!("esos puertos remotos", "those remote ports"),
            ))?;
        }
    }
    if old.remotes != new.remotes {
        let remotes = words(Field::Remotes, &new.remotes, false)?;
        let result = put_text(object, rule::REMOTE_ADDRESSES, &remotes);
        result.map_err(failed(
            Field::Remotes,
            either!("esas direcciones", "those addresses"),
        ))?;
    }
    if old.profiles != new.profiles {
        // With the three it is also for whatever others there may be.
        let profiles = match new.profiles {
            ALL_THREE => EVERY_PROFILE,
            some => some,
        };
        let result = put(object, rule::PROFILES, profiles as i32);
        result.map_err(failed(
            Field::Profiles,
            either!("esas redes", "those networks"),
        ))?;
    }
    if old.blocks != new.blocks {
        let action = if new.blocks { BLOCK } else { ALLOW };
        put(object, rule::ACTION, action)
            .map_err(failed(Field::Name, either!("esa acción", "that action")))?;
    }
    // The last one, when everything else is already in place.
    if is_enabled != new.is_enabled {
        enable(new.is_enabled)?;
    }
    Ok(())
}

/// Copies the conditions that are not shown, so that the copy of a rule does not allow more than
/// the original.
fn copy_extra(from: &Object, to: &Object, same_protocol: bool) -> io::Result<()> {
    let copy = |from: &Object, to: &Object, place| match get_text(from, place)?.as_str() {
        "" => Ok(()),
        text => put_text(to, place, text),
    };
    for place in [
        rule::DESCRIPTION,
        rule::SERVICE,
        rule::LOCAL_ADDRESSES,
        rule::INTERFACE_TYPES,
    ] {
        copy(from, to, place)?;
    }
    if same_protocol && ICMP.contains(&(get::<i32>(from, rule::PROTOCOL)? as u32)) {
        copy(from, to, rule::ICMP_TYPES)?;
    }
    let interfaces: Variant = get(from, rule::INTERFACES)?;
    if !interfaces.is_empty() {
        // One of these is passed with a pointer to a copy, which belongs to whoever calls.
        put(to, rule::INTERFACES, &raw const interfaces)?;
    }
    if let (Ok(from), Ok(to)) = (from.query(&RULE_3), to.query(&RULE_3)) {
        for place in [
            rule::PACKAGE,
            rule::OWNER,
            rule::LOCAL_USERS,
            rule::REMOTE_USERS,
            rule::REMOTE_MACHINES,
        ] {
            copy(&from, &to, place)?;
        }
        for place in [rule::SECURITY, rule::EDGE_OPTIONS] {
            let value: i32 = get(&from, place)?;
            if value != 0 {
                put(&to, place, value)?;
            }
        }
    }
    Ok(())
}

fn explain(what: &str, error: &io::Error) -> String {
    const ACCESS_DENIED: i32 = 0x8007_0005_u32 as i32;
    match error.raw_os_error() {
        Some(ACCESS_DENIED) => either!(
            "Para cambiar el firewall de Windows hay que abrir esta ventana como administrador.",
            "To change the Windows firewall, open this window as an administrator."
        )
        .into(),
        _ => {
            // Its number says nothing to whoever reads it.
            let why = error.to_string();
            let why = why.split(" (os error").next().unwrap_or_default();
            format!("{what}:\r\n{why}")
        }
    }
}

fn native(rule: &Rule) -> Result<&Object> {
    match &rule.origin {
        Origin::Windows(Native(object)) => Ok(object),
        _ => Err(either!("Esa regla ya no existe.", "That rule no longer exists.").into()),
    }
}

// --- What has been blocked: `fwpmu.h` ---

/// `FWPM_NET_EVENT_HEADER1`, up to the last thing that is used.
#[repr(C)]
struct Header {
    when: [u32; 2],
    flags: u32,
    version: u32,
    protocol: u8,
    /// An IPv4 one is a number, in the first four bytes.
    local: [u32; 4],
    peer: [u32; 4],
    local_port: u16,
    peer_port: u16,
    scope: u32,
    gap: u32,
    program_size: u32,
    program: *const u16,
    rest: [u64; 8],
}

/// `FWPM_NET_EVENT1`.
#[repr(C)]
struct Event {
    header: Header,
    kind: u32,
    drop: *const Drop1,
}

/// `FWPM_NET_EVENT_CLASSIFY_DROP1`.
#[repr(C)]
struct Drop1 {
    filter: u64,
    layer: u16,
    reasons: [u32; 3],
    direction: u32,
    is_loopback: i32,
}

const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<Event>() == 160 && offset_of!(Event, kind) == 144);
    assert!(offset_of!(Header, local) == 20 && offset_of!(Header, peer) == 36);
    assert!(offset_of!(Header, local_port) == 52 && offset_of!(Header, program) == 72);
    assert!(offset_of!(Drop1, direction) == 24 && offset_of!(Drop1, is_loopback) == 28);
};

/// How the disks are called inside: `\device\harddiskvolume3` is `C:`.
fn drives() -> Vec<(String, String)> {
    let target = |letter: char| {
        let drive = format!("{letter}:");
        let mut target = [0; 512];
        // SAFETY: the name ends in a null, and the size is that of the text.
        let size = unsafe { QueryDosDeviceW(wide(&drive).as_ptr(), target.as_mut_ptr(), 512) };
        (size != 0).then(|| (until_null(&target).to_lowercase() + "\\", drive))
    };
    ('A'..='Z').filter_map(target).collect()
}

/// # Safety
/// It is one of those that Windows gives.
unsafe fn read_event(event: &Event, drives: &[(String, String)]) -> Option<Blocked> {
    const DROPPED: u32 = 3;
    // Which data there are.
    const PROTOCOL: u32 = 1;
    const PEER: u32 = 4;
    const PROGRAM: u32 = 0x20;
    // `FWP_DIRECTION_IN`, or the one of the enumeration.
    const INBOUND: [u32; 2] = [0x3900, 1];
    const OUTBOUND: [u32; 2] = [0x3901, 0];
    let Header {
        when,
        flags,
        version,
        protocol,
        peer,
        local_port,
        peer_port,
        program_size,
        program,
        ..
    } = event.header;
    if event.kind != DROPPED || flags & PROTOCOL == 0 || flags & PEER == 0 {
        return None;
    }
    // SAFETY: it is that of this kind.
    let drop = unsafe { event.drop.as_ref() }?;
    let is_outbound = OUTBOUND.contains(&drop.direction);
    if drop.is_loopback != 0 || !is_outbound && !INBOUND.contains(&drop.direction) {
        return None;
    }
    let peer: IpAddr = match version {
        0 => Ipv4Addr::from(peer[0]).into(),
        1 => {
            let mut bytes = [0; 16];
            for (place, part) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(peer) {
                *place = part.to_ne_bytes();
            }
            Ipv6Addr::from(bytes).into()
        }
        _ => return None,
    };
    let program = match flags & PROGRAM != 0 && !program.is_null() {
        // SAFETY: the size is that of the text, in bytes.
        true => {
            until_null(unsafe { std::slice::from_raw_parts(program, program_size as usize / 2) })
        }
        false => String::new(),
    };
    let on_drive = drives.iter().find_map(|(inside, drive)| {
        let rest = program.to_lowercase().starts_with(inside.as_str());
        rest.then(|| program.get(inside.len()..))
            .flatten()
            .map(|rest| format!("{drive}\\{rest}"))
    });
    // The system itself signs like this.
    let is_system = program.eq_ignore_ascii_case("System");
    Some(Blocked {
        when: u64::from(when[0]) | u64::from(when[1]) << 32,
        count: 1,
        is_outbound,
        protocol: protocol.into(),
        local_port,
        peer,
        peer_port,
        program: match on_drive {
            Some(path) => path,
            None if is_system => String::new(),
            None => program,
        },
    })
}

/// What Windows remembers that it has blocked, the oldest first.
fn events() -> std::result::Result<Vec<Blocked>, (u32, &'static str)> {
    type Open =
        unsafe extern "system" fn(*const u16, u32, *const c_void, *const c_void, *mut usize) -> u32;
    type Close = unsafe extern "system" fn(usize) -> u32;
    type Start = unsafe extern "system" fn(usize, *const c_void, *mut usize) -> u32;
    type Next =
        unsafe extern "system" fn(usize, usize, u32, *mut *mut *const Event, *mut u32) -> u32;
    type End = unsafe extern "system" fn(usize, usize) -> u32;
    type Free = unsafe extern "system" fn(*mut *mut *const Event);
    const DEFAULT_AUTHENTICATION: u32 = 10;
    const EACH_TIME: u32 = 512;
    const MISSING: u32 = 127;
    let find =
        |name| function("fwpuclnt.dll", name).map_err(|_| (MISSING, either!("buscar", "find")));
    let mut all = Vec::new();
    let drives = drives();
    // SAFETY: they are their signatures, and each block that Windows gives is freed once.
    unsafe {
        use std::mem::transmute;
        let open = transmute::<usize, Open>(find(c"FwpmEngineOpen0")?);
        let close = transmute::<usize, Close>(find(c"FwpmEngineClose0")?);
        let start = transmute::<usize, Start>(find(c"FwpmNetEventCreateEnumHandle0")?);
        let next = transmute::<usize, Next>(find(c"FwpmNetEventEnum1")?);
        let end = transmute::<usize, End>(find(c"FwpmNetEventDestroyEnumHandle0")?);
        let free = transmute::<usize, Free>(find(c"FwpmFreeMemory0")?);
        let (mut engine, mut list) = (0, 0);
        match open(null(), DEFAULT_AUTHENTICATION, null(), null(), &mut engine) {
            0 => {}
            code => return Err((code, either!("abrir", "open"))),
        }
        let code = start(engine, null(), &mut list);
        if code != 0 {
            close(engine);
            return Err((code, either!("empezar", "start reading")));
        }
        let mut result = Ok(());
        loop {
            let (mut entries, mut count) = (null_mut(), 0);
            let code = next(engine, list, EACH_TIME, &mut entries, &mut count);
            if code != 0 {
                result = Err((code, either!("leer", "read")));
                break;
            }
            for at in 0..count as usize {
                all.extend(read_event(&**entries.add(at), &drives));
            }
            if !entries.is_null() {
                free(&mut entries);
            }
            if count < EACH_TIME {
                break;
            }
        }
        end(engine, list);
        close(engine);
        result?;
    }
    Ok(all)
}

// --- The system ---

pub struct Windows {
    policy: Object,
    is_administrator: bool,
}

impl Windows {
    pub fn connect() -> Result<Self> {
        crate::com::start();
        let policy = Object::create(&POLICY_CLASS, &POLICY);
        Ok(Self {
            policy: policy.map_err(|error| {
                explain(
                    either!(
                        "No se puede usar el firewall",
                        "The firewall cannot be used"
                    ),
                    &error,
                )
            })?,
            // SAFETY: it carries no pointers.
            is_administrator: is_administrator(),
        })
    }

    fn collection(&self) -> io::Result<Object> {
        Object::new(get::<Pointer>(&self.policy, policy::RULES)?.0)
    }

    /// One of the properties that there are for each kind of network.
    fn setting<T: Default>(&self, place: usize, profile: u32) -> io::Result<T> {
        type Get<T> = unsafe extern "system" fn(*mut c_void, u32, *mut T) -> Code;
        let mut value = T::default();
        // SAFETY: the place is that of a property of that type.
        unsafe {
            let get = self.policy.method::<Get<T>>(place);
            check(get(self.policy.pointer(), profile, &mut value))?;
        }
        Ok(value)
    }

    fn put_setting<T>(&self, place: usize, profile: u32, value: T) -> io::Result<()> {
        type Put<T> = unsafe extern "system" fn(*mut c_void, u32, T) -> Code;
        // SAFETY: as above.
        unsafe {
            let put = self.policy.method::<Put<T>>(place + 1);
            check(put(self.policy.pointer(), profile, value))
        }
    }

    fn read_policy(&self) -> io::Result<Policy> {
        let used: i32 = get(&self.policy, policy::PROFILES_IN_USE)?;
        let mut profiles = Vec::new();
        for (name, bit) in all_profiles() {
            profiles.push(Profile {
                name,
                bit,
                is_in_use: used as u32 & bit != 0,
                is_on: self.setting::<Flag>(policy::IS_ON, bit)? != 0,
                blocks_inbound: self.setting::<i32>(policy::INBOUND, bit)? == BLOCK,
                blocks_outbound: self.setting::<i32>(policy::OUTBOUND, bit)? == BLOCK,
                blocks_everything: self.setting::<Flag>(policy::BLOCKS_EVERYTHING, bit)? != 0,
            });
        }
        // Without this one it can also be used.
        let state = get::<i32>(&self.policy, policy::MODIFY_STATE).unwrap_or(0);
        Ok(Policy {
            profiles,
            warning: match state {
                0 => "",
                1 => {
                    either!(
                        "La directiva de grupo de tu organización manda sobre lo que se cambie \
                         aquí, y sus reglas no salen en las listas.",
                        "Your organization's group policy overrides what is changed here, and its \
                         rules are not in the lists."
                    )
                }
                _ => {
                    either!(
                        "Ahora se bloquea toda la entrada: las reglas de entrada que se cambien \
                         no se aplicarán hasta que deje de bloquearse.",
                        "Everything inbound is blocked now: changes to the inbound rules will not \
                         apply until it stops being blocked."
                    )
                }
            },
        })
    }

    fn read_rules(&self) -> io::Result<Vec<Rule>> {
        type Next = unsafe extern "system" fn(*mut c_void, u32, *mut Variant, *mut u32) -> Code;
        const NEXT: usize = 3;
        let list = Object::new(get::<Pointer>(&self.collection()?, rules::ENUMERATE)?.0)?;
        let list = list.query(&ENUMERATOR)?;
        let (mut all, mut groups) = (Vec::new(), HashMap::new());
        loop {
            let (mut variant, mut count) = (Variant::default(), 0);
            // SAFETY: it is `IEnumVARIANT::Next`, asking for one.
            let code =
                unsafe { list.method::<Next>(NEXT)(list.pointer(), 1, &mut variant, &mut count) };
            check(code)?;
            if code != 0 || count == 0 {
                return Ok(all);
            }
            if let Some(object) = variant.object() {
                // If one of them cannot be read, the others can.
                all.extend(read_rule(object.query(&RULE)?, &mut groups));
            }
        }
    }

    /// Removing goes by name, and there can be several with the same one: then this one is given
    /// another one before.
    fn remove_one(&self, gone: &Rule, all: &[Rule]) -> Result {
        let object = native(gone)?;
        let failed = |error: io::Error| {
            explain(
                either!(
                    "No se puede eliminar la regla",
                    "The rule cannot be deleted"
                ),
                &error,
            )
        };
        // The one it has inside, which may not be the one that is shown.
        let name_of = |object| get_text(object, rule::NAME).map_err(failed);
        let own = name_of(object)?;
        let lower = own.to_lowercase();
        let mut same = 0;
        for one in all {
            same += usize::from(name_of(native(one)?)?.to_lowercase() == lower);
        }
        let is_only = same < 2;
        let mut name = own.clone();
        if !is_only {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let now = now.map_or(0, |time| time.as_nanos());
            name = format!("Se va a eliminar {}-{now}", std::process::id());
            put_text(object, rule::NAME, &name).map_err(failed)?;
        }
        let list = self.collection().map_err(failed)?;
        let text = Text::new(&name);
        type Remove = unsafe extern "system" fn(*mut c_void, *const u16) -> Code;
        // SAFETY: it is that method.
        let code = unsafe { list.method::<Remove>(rules::REMOVE)(list.pointer(), text.raw()) };
        check(code).map_err(|error| {
            if !is_only {
                let _ = put_text(object, rule::NAME, &own);
            }
            failed(error)
        })
    }
}

/// To receive an object.
struct Pointer(*mut c_void);

impl Default for Pointer {
    fn default() -> Self {
        Self(null_mut())
    }
}

impl System for Windows {
    fn policy(&self) -> Result<Policy> {
        self.read_policy().map_err(|error| {
            explain(
                either!(
                    "No se puede leer el firewall",
                    "The firewall cannot be read"
                ),
                &error,
            )
        })
    }

    fn rules(&self) -> Result<Vec<Rule>> {
        self.read_rules().map_err(|error| {
            explain(
                either!("No se pueden leer las reglas", "The rules cannot be read"),
                &error,
            )
        })
    }

    fn blocked(&self) -> Result<Vec<Blocked>> {
        const MOST: usize = 512;
        const ACCESS_DENIED: u32 = 5;
        let events = events().map_err(|(code, step)| match code & 0xFFFF {
            ACCESS_DENIED => either!(
                "para verlos hay que abrir esta ventana como administrador",
                "to see them, open this window as an administrator"
            )
            .into(),
            _ => {
                let why = io::Error::from_raw_os_error(code as i32);
                either!(
                    format!("no se pueden {step} los de Windows: {why}"),
                    format!("those of Windows cannot be read (failed to {step}): {why}")
                )
            }
        })?;
        let mut all: Vec<Blocked> = Vec::new();
        for event in events.into_iter().rev() {
            if let Some(one) = all.iter_mut().find(|one| one.is_same(&event)) {
                one.count += 1;
            } else if all.len() < MOST {
                all.push(event);
            }
        }
        Ok(all)
    }

    fn can_change(&self) -> bool {
        self.is_administrator
    }

    fn can_elevate(&self) -> bool {
        true
    }

    fn is_quick(&self) -> bool {
        false
    }

    fn check(&self, rule: &Rule) -> std::result::Result<Rule, (Field, String)> {
        let mut new = rule.clone();
        new.name = rule.name.trim().into();
        if new.name.is_empty()
            || new.name.contains('|')
            || new.name.eq_ignore_ascii_case("all")
            || new.name.contains(char::is_control)
        {
            let why = either!(
                "La regla necesita un nombre, que no puede ser «all» ni tener «|».",
                "The rule needs a name, which cannot be “all” or have “|”."
            );
            return Err((Field::Name, why.into()));
        }
        let program = rule.program.trim().trim_matches('"').replace('/', "\\");
        let is_whole = program.get(1..3) == Some(r":\") || program.starts_with(['\\', '%']);
        // `System` is the kernel.
        if !program.is_empty() && !is_whole && !program.eq_ignore_ascii_case("System") {
            let why = either!(
                format!(
                    r"«{program}» no es la ruta entera de un programa, como C:\carpeta\programa.exe."
                ),
                format!(
                    r"“{program}” is not the whole path of a program, such as C:\folder\program.exe."
                )
            );
            return Err((Field::Program, why));
        }
        new.program = program;
        let ports = |text: &str, field| match Rule::has_ports(rule.protocol) {
            true => to_windows(text, true)
                .map(|ports| show_ports(&ports))
                .map_err(|why| (field, why)),
            false => Ok(String::new()),
        };
        new.local_ports = ports(&rule.local_ports, Field::LocalPorts)?;
        new.remote_ports = ports(&rule.remote_ports, Field::RemotePorts)?;
        let remotes = to_windows(&rule.remotes, false).map_err(|why| (Field::Remotes, why))?;
        new.remotes = show_addresses(&remotes);
        if new.profiles == 0 {
            let why = either!(
                "Elige al menos una clase de red.",
                "Choose at least one kind of network."
            );
            return Err((Field::Profiles, why.into()));
        }
        // Whether Windows admits it is tried in one that is not in the list, and so what has been
        // typed is not lost.
        if let Ok(trial) = Object::create(&RULE_CLASS, &RULE) {
            write(&trial, &blank(&new), &new)?;
        }
        Ok(new)
    }

    fn set(&self, profile: u32, setting: Setting, value: bool) -> Result {
        let flag = if value { YES } else { 0 };
        let action = if value { BLOCK } else { ALLOW };
        let result = match setting {
            Setting::IsOn => self.put_setting(policy::IS_ON, profile, flag),
            Setting::BlocksInbound => self.put_setting(policy::INBOUND, profile, action),
            Setting::BlocksOutbound => self.put_setting(policy::OUTBOUND, profile, action),
        };
        result.map_err(|error| {
            explain(
                either!(
                    "No se puede cambiar el firewall",
                    "The firewall cannot be changed"
                ),
                &error,
            )
        })
    }

    fn add(&self, new: &Rule) -> Result {
        let failed = |error: io::Error| {
            explain(
                either!("No se puede crear la regla", "The rule cannot be created"),
                &error,
            )
        };
        let object = Object::create(&RULE_CLASS, &RULE).map_err(failed)?;
        let direction = if new.is_outbound { OUTBOUND } else { INBOUND };
        put(&object, rule::DIRECTION, direction).map_err(failed)?;
        write(&object, &blank(new), new).map_err(|(_, why)| why)?;
        if let Origin::Windows(Native(from)) = &new.origin {
            let protocol: i32 = get(from, rule::PROTOCOL).map_err(failed)?;
            copy_extra(from, &object, protocol as u32 == new.protocol).map_err(failed)?;
        }
        let list = self.collection().map_err(failed)?;
        type Add = unsafe extern "system" fn(*mut c_void, *mut c_void) -> Code;
        // SAFETY: it is that method, and both objects are valid.
        let code = unsafe { list.method::<Add>(rules::ADD)(list.pointer(), object.pointer()) };
        check(code).map_err(failed)
    }

    fn replace(&self, changes: &[(Rule, Rule)]) -> Result {
        for (old, new) in changes {
            let object = native(old)?;
            if let Err((_, why)) = write(object, old, new) {
                // It may have been left halfway: whatever can be put back is.
                if let Ok(now) = read_rule(object.clone(), &mut HashMap::new()) {
                    let _ = write(object, &now, old);
                }
                return Err(why);
            }
        }
        Ok(())
    }

    fn remove(&self, gone: &[Rule]) -> Result {
        let all = self.rules()?;
        gone.iter().try_for_each(|one| self.remove_one(one, &all))
    }

    fn reset(&self) -> Result {
        type Reset = unsafe extern "system" fn(*mut c_void) -> Code;
        // SAFETY: it is that method.
        let code = unsafe { self.policy.method::<Reset>(policy::RESET)(self.policy.pointer()) };
        check(code).map_err(|error| {
            explain(
                either!(
                    "No se pueden restaurar las reglas",
                    "The rules cannot be restored"
                ),
                &error,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for (windows, shown) in [
            ("*", "Cualquiera"),
            ("LocalSubnet", "Subred local"),
            ("10.0.0.5/255.255.255.255", "10.0.0.5"),
            ("10.0.0.0/255.255.255.0,fe80::/64", "10.0.0.0/24, fe80::/64"),
            ("10.0.0.1-10.0.0.9,DNS", "10.0.0.1-10.0.0.9, DNS"),
            ("2001:db8::1/128", "2001:db8::1"),
        ] {
            assert_eq!(show_addresses(windows), shown);
        }
        let back = to_windows("Subred local, 10.0.0.0/24", false);
        assert_eq!(back, Ok("LocalSubnet,10.0.0.0/24".into()));
    }

    #[test]
    fn ports() {
        assert_eq!(show_ports("80,443"), "80, 443");
        assert_eq!(
            to_windows("80, 5000 - 5010, RPC", true),
            Ok("80,5000-5010,RPC".into())
        );
        assert_eq!(to_windows("Cualquiera", true), Ok("*".into()));
        for bad in ["65536", "9-3", "80,", "-"] {
            assert!(to_windows(bad, true).is_err(), "{bad}");
        }
    }
}
