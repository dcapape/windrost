//! `sc`: sees and changes the services. It writes what the one of Windows writes, because there
//! are scripts that look for it, and ends with the number of the error.

use comun::access;
use comun::service::{self as wire, accepts, kind, right, start, state};
use ordenes::line::explain;
use ordenes::services::{Answer, Change, Configuration, Entry, Manager, Service, Status};
use ordenes::{Result, help, say};
use std::io::Error;

const INVALID_PARAMETER: u32 = 87;
const INVALID_COMMAND: u32 = 1639;
const CONNECT: u32 = right::CONNECT | right::ENUMERATE;

/// A command that has not worked: the function that has failed and its error.
struct Failed(&'static str, u32);

type Done = std::result::Result<(), Failed>;

fn by(function: &'static str) -> impl Fn(u32) -> Failed {
    move |error| Failed(function, error)
}

/// The words of Windows for an error of a service.
pub fn words(error: u32) -> String {
    match error {
        1051 => "A stop control has been sent to a service that other running services are \
            dependent on."
            .into(),
        1052 => "The requested control is not valid for this service.".into(),
        1053 => "The service did not respond to the start or control request in a timely fashion."
            .into(),
        1056 => "An instance of the service is already running.".into(),
        1057 => "The account name is invalid or does not exist, or the password is invalid for \
            the account name specified."
            .into(),
        1058 => "The service cannot be started, either because it is disabled or because it has \
            no enabled devices associated with it."
            .into(),
        1059 => "Circular service dependency was specified.".into(),
        1060 => "The specified service does not exist as an installed service.".into(),
        1061 => "The service cannot accept control messages at this time.".into(),
        1062 => "The service has not been started.".into(),
        1067 => "The process terminated unexpectedly.".into(),
        1068 => "The dependency service or group failed to start.".into(),
        1072 => "The specified service has been marked for deletion.".into(),
        1073 => "The specified service already exists.".into(),
        1075 => "The dependency service does not exist or has been marked for deletion.".into(),
        1078 => {
            "The name is already in use as either a service name or a service display name.".into()
        }
        50 => "The request is not supported.".into(),
        87 => "The parameter is incorrect.".into(),
        123 => "The filename, directory name, or volume label syntax is incorrect.".into(),
        1639 => "Invalid command line argument.".into(),
        other => explain(&Error::from_raw_os_error(other as i32)),
    }
}

/// The words of a number of those that are flags or a list.
fn state_name(state: u32) -> &'static str {
    match state {
        state::STOPPED => "STOPPED",
        state::STARTING => "START_PENDING",
        state::STOPPING => "STOP_PENDING",
        state::RUNNING => "RUNNING",
        state::CONTINUING => "CONTINUE_PENDING",
        state::PAUSING => "PAUSE_PENDING",
        state::PAUSED => "PAUSED",
        _ => "",
    }
}

fn kind_name(kind: u32) -> String {
    let name = match kind & !kind::INTERACTIVE {
        kind::KERNEL => "KERNEL_DRIVER",
        kind::FILE_SYSTEM => "FILE_SYSTEM_DRIVER",
        kind::OWN => "WIN32_OWN_PROCESS",
        kind::SHARED => "WIN32_SHARE_PROCESS",
        _ => "WIN32",
    };
    match kind & kind::INTERACTIVE {
        0 => name.into(),
        _ => format!("{name} (interactive)"),
    }
}

fn print_status(status: &Status, is_extended: bool) {
    say!(
        "        TYPE               : {:<3x} {} ",
        status.kind,
        kind_name(status.kind)
    );
    let state = status.state;
    say!(
        "        STATE              : {state}  {} ",
        state_name(state)
    );
    let has = |flag, yes, no| if status.accepted & flag != 0 { yes } else { no };
    let shutdown = match status.accepted {
        accepted if accepted & accepts::PRESHUTDOWN != 0 => "ACCEPTS_PRESHUTDOWN",
        accepted if accepted & accepts::SHUTDOWN != 0 => "ACCEPTS_SHUTDOWN",
        _ => "IGNORES_SHUTDOWN",
    };
    say!(
        "                                ({}, {}, {shutdown})",
        has(accepts::STOP, "STOPPABLE", "NOT_STOPPABLE"),
        has(accepts::PAUSE, "PAUSABLE", "NOT_PAUSABLE")
    );
    for (name, number) in [
        ("WIN32_EXIT_CODE    ", status.code),
        ("SERVICE_EXIT_CODE  ", status.specific),
    ] {
        say!("        {name}: {number}  ({number:#x})");
    }
    say!("        CHECKPOINT         : {:#x}", status.checkpoint);
    say!("        WAIT_HINT          : {:#x}", status.hint);
    if is_extended {
        say!("        PID                : {}", status.process);
        let flags = if status.flags & 1 != 0 {
            "RUNS_IN_SYSTEM_PROCESS"
        } else {
            ""
        };
        say!("        FLAGS              : {flags}");
    }
}

/// `name= value`, `name=value`: in pairs. Whatever is not one of those that are known is an error.
fn pairs(arguments: &[String], known: &[&'static str]) -> Answer<Vec<(&'static str, String)>> {
    let mut found = Vec::new();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        let (name, value) = argument.split_once('=').ok_or(INVALID_COMMAND)?;
        let known = known.iter().find(|one| one.eq_ignore_ascii_case(name));
        let value = match value {
            "" => arguments.next().ok_or(INVALID_COMMAND)?.clone(),
            value => value.to_owned(),
        };
        found.push((*known.ok_or(INVALID_COMMAND)?, value));
    }
    Ok(found)
}

fn query(arguments: &[String], is_extended: bool) -> Done {
    let manager = Manager::open(CONNECT).map_err(by("OpenSCManager"))?;
    // Without an equals sign, it is the name of one.
    if let [name] = arguments
        && !name.contains('=')
    {
        let failed = by("EnumQueryServicesStatus:OpenService");
        let service = manager.service(name, right::QUERY_STATUS).map_err(failed)?;
        let status = service.status().map_err(by("QueryServiceStatus"))?;
        say!("\r\nSERVICE_NAME: {name} ");
        print_status(&status, is_extended);
        return Ok(());
    }
    let known = ["type", "state", "bufsize", "ri", "group"];
    let bad = by("");
    let (mut kinds, mut states, mut group) = (kind::OWN | kind::SHARED, 1, None);
    let (mut skip, mut own_kind) = (0, None);
    for (name, value) in pairs(arguments, &known).map_err(&bad)? {
        let value = value.to_lowercase();
        match (name, value.as_str()) {
            ("type", "service") => kinds = kind::OWN | kind::SHARED,
            ("type", "driver") => kinds = kind::KERNEL | kind::FILE_SYSTEM,
            ("type", "all") => kinds = 0x3F,
            ("type", "own") => own_kind = Some(kind::OWN),
            ("type", "share") => own_kind = Some(kind::SHARED),
            ("type", "interact") => own_kind = Some(kind::INTERACTIVE),
            ("type", "kernel") => own_kind = Some(kind::KERNEL),
            ("type", "filesys") => own_kind = Some(kind::FILE_SYSTEM),
            ("state", "active") => states = 1,
            ("state", "inactive") => states = 2,
            ("state", "all") => states = 3,
            ("bufsize", _) => {}
            ("ri", number) => skip = number.parse().map_err(|_| bad(INVALID_PARAMETER))?,
            ("group", name) => group = Some(name.trim_matches('"').to_owned()),
            _ => return Err(bad(INVALID_PARAMETER)),
        }
    }
    let list = manager.list(kinds, states, group.as_deref());
    let list = list.map_err(by("EnumServicesStatusEx"))?;
    for entry in list.iter().skip(skip) {
        if own_kind.is_some_and(|kind| entry.status.kind & kind == 0) {
            continue;
        }
        say!("\r\nSERVICE_NAME: {}", entry.name);
        say!("DISPLAY_NAME: {}", entry.display);
        print_status(&entry.status, is_extended);
    }
    Ok(())
}

fn open(name: &str, access: u32) -> std::result::Result<Service, Failed> {
    let manager = Manager::open(right::CONNECT).map_err(by("OpenSCManager"))?;
    manager.service(name, access).map_err(by("OpenService"))
}

fn show_configuration(name: &str) -> Done {
    let service = open(name, right::QUERY_CONFIG)?;
    let found = service.configuration().map_err(by("QueryServiceConfig"))?;
    let is_delayed = service.number(wire::DELAYED).unwrap_or(0) != 0;
    say!("[SC] QueryServiceConfig SUCCESS\r\n");
    say!("SERVICE_NAME: {name}");
    print_configuration(&found, is_delayed);
    Ok(())
}

fn print_configuration(found: &Configuration, is_delayed: bool) {
    let start = match found.start {
        start::BOOT => "BOOT_START",
        start::SYSTEM => "SYSTEM_START",
        start::AUTOMATIC if is_delayed => "AUTO_START  (DELAYED)",
        start::AUTOMATIC => "AUTO_START",
        start::DEMAND => "DEMAND_START",
        _ => "DISABLED",
    };
    let severity = ["IGNORE", "NORMAL", "SEVERE", "CRITICAL"];
    let severity = severity.get(found.severity as usize).unwrap_or(&"");
    say!(
        "        TYPE               : {:<3x} {} ",
        found.kind,
        kind_name(found.kind)
    );
    say!("        START_TYPE         : {}   {start}", found.start);
    say!(
        "        ERROR_CONTROL      : {}   {severity}",
        found.severity
    );
    say!("        BINARY_PATH_NAME   : {}  ", found.path);
    say!("        LOAD_ORDER_GROUP   : {}  ", found.group);
    say!("        TAG                : 0  ");
    say!("        DISPLAY_NAME       : {}  ", found.display);
    let mut dependencies = found.dependencies.iter();
    let first = dependencies.next().map_or("", String::as_str);
    say!("        DEPENDENCIES       : {first}  ");
    for one in dependencies {
        say!("                           : {one}  ");
    }
    say!("        SERVICE_START_NAME : {}  ", found.account);
}

const SETTINGS: [&str; 10] = [
    "type",
    "start",
    "error",
    "binPath",
    "group",
    "tag",
    "depend",
    "obj",
    "DisplayName",
    "password",
];

/// What is after the name in `create` and `config`. The second one is whether its start is delayed.
fn settings(arguments: &[String]) -> Answer<(Change, Option<bool>)> {
    let mut change = Change::default();
    let mut is_delayed = None;
    for (name, value) in pairs(arguments, &SETTINGS)? {
        let small = value.to_lowercase();
        let number = |known: &[(&str, u32)]| {
            let found = known.iter().find(|one| one.0 == small);
            found.map(|one| one.1).ok_or(INVALID_PARAMETER)
        };
        match name {
            "type" => {
                let new = number(&[
                    ("own", kind::OWN),
                    ("share", kind::SHARED),
                    ("interact", kind::INTERACTIVE),
                    ("kernel", kind::KERNEL),
                    ("filesys", kind::FILE_SYSTEM),
                    ("rec", 8),
                ])?;
                // `type= own type= interact`.
                change.kind = Some(change.kind.unwrap_or(0) | new);
            }
            "start" => {
                let known = [
                    ("boot", start::BOOT),
                    ("system", start::SYSTEM),
                    ("auto", start::AUTOMATIC),
                    ("demand", start::DEMAND),
                    ("disabled", start::DISABLED),
                    ("delayed-auto", start::AUTOMATIC),
                ];
                change.start = Some(number(&known)?);
                is_delayed = Some(small == "delayed-auto");
            }
            "error" => {
                let known = [("ignore", 0), ("normal", 1), ("severe", 2), ("critical", 3)];
                change.severity = Some(number(&known)?);
            }
            "binPath" => change.path = Some(value),
            "group" => change.group = Some(value),
            "depend" => {
                let all = value.split('/').filter(|one| !one.is_empty());
                change.dependencies = Some(all.map(str::to_owned).collect());
            }
            "obj" => change.account = Some(value),
            "DisplayName" => change.display = Some(value),
            // Nobody checks the order, and the password is not needed.
            _ => {}
        }
    }
    Ok((change, is_delayed))
}

fn create(name: &str, arguments: &[String]) -> Done {
    let failed = by("CreateService");
    let (change, is_delayed) = settings(arguments).map_err(by(""))?;
    if change.path.is_none() {
        return Err(Failed("", INVALID_COMMAND));
    }
    let manager = Manager::open(right::CONNECT | right::CREATE);
    let manager = manager.map_err(by("OpenSCManager"))?;
    let service = manager.create(name, &change).map_err(&failed)?;
    if is_delayed == Some(true) {
        service.set_number(wire::DELAYED, 1).map_err(&failed)?;
    }
    say!("[SC] CreateService SUCCESS");
    Ok(())
}

fn configure(name: &str, arguments: &[String]) -> Done {
    let failed = by("ChangeServiceConfig");
    let (change, is_delayed) = settings(arguments).map_err(by(""))?;
    let service = open(name, right::CHANGE_CONFIG)?;
    service.change(&change).map_err(&failed)?;
    if let Some(is_delayed) = is_delayed {
        let done = service.set_number(wire::DELAYED, is_delayed as u32);
        done.map_err(&failed)?;
    }
    say!("[SC] ChangeServiceConfig SUCCESS");
    Ok(())
}

fn control(name: &str, code: u32) -> Done {
    let access = match code {
        wire::STOP => right::STOP,
        wire::PAUSE | wire::CONTINUE => right::PAUSE,
        wire::INTERROGATE => right::INTERROGATE,
        _ => right::USER_CONTROL,
    };
    let service = open(name, access | right::QUERY_STATUS)?;
    service.control(code).map_err(by("ControlService"))?;
    let status = service.status().map_err(by("QueryServiceStatus"))?;
    say!("\r\nSERVICE_NAME: {name} ");
    print_status(&status, false);
    Ok(())
}

fn start(name: &str, arguments: &[String]) -> Done {
    let service = open(name, right::START | right::QUERY_STATUS)?;
    service.start(arguments).map_err(by("StartService"))?;
    let status = service.status().map_err(by("QueryServiceStatus"))?;
    say!("\r\nSERVICE_NAME: {name} ");
    print_status(&status, true);
    Ok(())
}

fn show_failures(name: &str) -> Done {
    let service = open(name, right::QUERY_CONFIG)?;
    let found = service.failures().map_err(by("QueryServiceConfig2"))?;
    say!("[SC] QueryServiceConfig2 SUCCESS\r\n");
    say!("SERVICE_NAME: {name}");
    let reset = match found.reset {
        u32::MAX => "INFINITE".into(),
        seconds => seconds.to_string(),
    };
    say!("        RESET_PERIOD (in seconds)    : {reset}");
    say!("        REBOOT_MESSAGE               : {}", found.message);
    say!("        COMMAND_LINE                 : {}", found.command);
    for (at, [kind, delay]) in found.actions.iter().enumerate() {
        let title = if at == 0 {
            "FAILURE_ACTIONS              :"
        } else {
            "                              "
        };
        let action = ["NONE", "RESTART", "REBOOT", "RUN PROCESS"];
        let action = action.get(*kind as usize).unwrap_or(&"");
        say!("        {title} {action} -- Delay = {delay} milliseconds.");
    }
    Ok(())
}

fn set_failures(name: &str, arguments: &[String]) -> Done {
    let bad = by("");
    let known = ["reset", "reboot", "command", "actions"];
    let service = open(
        name,
        right::CHANGE_CONFIG | right::QUERY_CONFIG | right::START,
    )?;
    let mut new = service.failures().map_err(by("QueryServiceConfig2"))?;
    let (mut has_reset, mut has_actions) = (false, false);
    for (name, value) in pairs(arguments, &known).map_err(&bad)? {
        match name {
            "reset" => {
                has_reset = true;
                new.reset = match value.eq_ignore_ascii_case("infinite") {
                    true => u32::MAX,
                    false => value.parse().map_err(|_| bad(INVALID_PARAMETER))?,
                };
            }
            "reboot" => new.message = value,
            "command" => new.command = value,
            _ => {
                has_actions = true;
                new.actions = parse_actions(&value).map_err(&bad)?;
            }
        }
    }
    // They go together, as in Windows.
    if has_reset != has_actions {
        return Err(bad(INVALID_COMMAND));
    }
    service
        .set_failures(&new)
        .map_err(by("ChangeServiceConfig2"))?;
    say!("[SC] ChangeServiceConfig2 SUCCESS");
    Ok(())
}

/// `restart/60000/run/1000//`
fn parse_actions(text: &str) -> Answer<Vec<[u32; 2]>> {
    let parts: Vec<&str> = text.split('/').collect();
    let mut actions = Vec::new();
    for pair in parts.chunks(2) {
        let kind = match pair[0].to_lowercase().as_str() {
            "" => 0,
            "restart" => 1,
            "reboot" => 2,
            "run" => 3,
            _ => return Err(INVALID_PARAMETER),
        };
        let delay = match pair.get(1) {
            None | Some(&"") => 0,
            Some(delay) => delay.parse().map_err(|_| INVALID_PARAMETER)?,
        };
        actions.push([kind, delay]);
    }
    while actions.last() == Some(&[0, 0]) {
        actions.pop();
    }
    Ok(actions)
}

fn show_dependents(name: &str) -> Done {
    let failed = by("EnumDependentServices");
    let service = open(name, right::ENUMERATE_DEPENDENTS)?;
    let found: Vec<Entry> = service.dependents(3).map_err(failed)?;
    say!("Enum: entriesRead = {}", found.len());
    for entry in &found {
        say!("\r\nSERVICE_NAME: {}", entry.name);
        say!("DISPLAY_NAME: {}", entry.display);
        print_status(&entry.status, false);
    }
    Ok(())
}

fn act(order: &str, arguments: &[String]) -> Done {
    let (name, rest) = match arguments.split_first() {
        _ if order == "query" => return query(arguments, false),
        _ if order == "queryex" => return query(arguments, true),
        Some((name, rest)) => (name.as_str(), rest),
        None => return Err(Failed("", INVALID_COMMAND)),
    };
    let done = |function| {
        say!("[SC] {function} SUCCESS");
        Ok(())
    };
    match order {
        "create" => create(name, rest),
        "config" => configure(name, rest),
        "start" => start(name, rest),
        "stop" => control(name, wire::STOP),
        "pause" => control(name, wire::PAUSE),
        "continue" => control(name, wire::CONTINUE),
        "interrogate" => control(name, wire::INTERROGATE),
        "control" => {
            let code = rest.first().and_then(|code| code.parse().ok());
            control(name, code.ok_or(Failed("", INVALID_COMMAND))?)
        }
        "delete" => {
            let service = open(name, right::DELETE)?;
            service.delete().map_err(by("DeleteService"))?;
            done("DeleteService")
        }
        "qc" => show_configuration(name),
        "qdescription" => {
            let service = open(name, right::QUERY_CONFIG)?;
            let text = service.description().map_err(by("QueryServiceConfig2"))?;
            say!("[SC] QueryServiceConfig2 SUCCESS\r\n");
            say!("SERVICE_NAME: {name}");
            say!("DESCRIPTION:  {text}");
            Ok(())
        }
        "description" => {
            let text = rest.first().map_or("", String::as_str);
            let service = open(name, right::CHANGE_CONFIG)?;
            let failed = by("ChangeServiceConfig2");
            service.set_description(text).map_err(failed)?;
            done("ChangeServiceConfig2")
        }
        "qfailure" => show_failures(name),
        "failure" => set_failures(name, rest),
        "qfailureflag" => {
            let service = open(name, right::QUERY_CONFIG)?;
            let flag = service.number(wire::FAILURE_FLAG);
            let flag = flag.map_err(by("QueryServiceConfig2"))? != 0;
            say!("[SC] QueryServiceConfig2 SUCCESS\r\n");
            say!("SERVICE_NAME: {name}");
            let text = if flag { "TRUE" } else { "FALSE" };
            say!("        FAILURE_ACTIONS_ON_NONCRASH_FAILURES: {text}");
            Ok(())
        }
        "failureflag" => {
            let flag = rest.first().and_then(|flag| flag.parse().ok());
            let flag = flag.ok_or(Failed("", INVALID_COMMAND))?;
            let failed = by("ChangeServiceConfig2");
            open(name, right::CHANGE_CONFIG)?
                .set_number(wire::FAILURE_FLAG, flag)
                .map_err(failed)?;
            done("ChangeServiceConfig2")
        }
        "privs" => {
            let list = rest.first().ok_or(Failed("", INVALID_COMMAND))?;
            let list: Vec<&str> = list.split('/').filter(|one| !one.is_empty()).collect();
            let service = open(name, right::CHANGE_CONFIG)?;
            let result = service.set_privileges(&list);
            result.map_err(by("ChangeServiceConfig2"))?;
            done("ChangeServiceConfig2")
        }
        "enumdepend" => show_dependents(name),
        "getdisplayname" | "getkeyname" => {
            let manager = Manager::open(right::CONNECT).map_err(by("OpenSCManager"))?;
            if order == "getkeyname" {
                let found = manager.key_name(name).map_err(by("GetServiceKeyName"))?;
                say!("[SC] GetServiceKeyName SUCCESS");
                say!("Name = {found}");
            } else {
                let found = manager.display_name(name);
                let found = found.map_err(by("GetServiceDisplayName"))?;
                say!("[SC] GetServiceDisplayName SUCCESS");
                say!("Name = {found}");
            }
            Ok(())
        }
        "sdshow" => {
            let service = open(name, right::READ_CONTROL)?;
            let found = service.security(access::LIST_PART);
            say!("\r\n{}", found.map_err(by("QueryServiceObjectSecurity"))?);
            Ok(())
        }
        "sdset" => {
            let text = rest.first().ok_or(Failed("", INVALID_COMMAND))?;
            // Only what is needed: whoever changes the rules may not own it.
            let is_owner = text.starts_with("O:") || text.starts_with("G:");
            let owner = if is_owner { right::WRITE_OWNER } else { 0 };
            let service = open(name, right::WRITE_DAC | owner)?;
            let result = service.set_security(text);
            result.map_err(by("SetServiceObjectSecurity"))?;
            done("SetServiceObjectSecurity")
        }
        _ => Err(Failed("", INVALID_COMMAND)),
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    // Another computer is not reached.
    let arguments = match arguments.first() {
        Some(machine) if machine.starts_with(r"\\") => {
            const SERVER_UNAVAILABLE: i32 = 1722;
            say!("[SC] OpenSCManager FAILED {SERVER_UNAVAILABLE}:\r\n");
            say!("The RPC server is unavailable.\r\n");
            std::process::exit(SERVER_UNAVAILABLE);
        }
        _ => arguments,
    };
    let Some((order, rest)) = arguments.split_first() else {
        help::show("sc");
        return Ok(0);
    };
    let order = order.to_lowercase();
    match act(&order, rest) {
        Ok(()) => Ok(0),
        Err(Failed("", error)) => {
            if error == INVALID_COMMAND {
                say!("*** Unrecognized Command ***\r\n");
                help::show("sc");
            } else {
                say!("[SC] {}", words(error));
            }
            std::process::exit(error as i32);
        }
        Err(Failed(function, error)) => {
            say!("[SC] {function} FAILED {error}:\r\n");
            say!("{}\r\n", words(error));
            std::process::exit(error as i32);
        }
    }
}
