//! `net`: starts and stops services, and says who uses the computer. What it does with the shared
//! folders is in `net_folders.rs`. It ends with 2 when something fails, as in Windows.

use crate::net_folders::{self, set_password};
use comun::service::{self as wire, kind, right, state};
use ordenes::elevation::is_elevated;
use ordenes::line::function;
use ordenes::services::{Answer, Manager, Status};
use ordenes::{Failure, Result, confirm, failure, help, say};
use std::env;
use std::time::Duration;

const ACCESS_DENIED: u32 = 5;
const NOT_SUPPORTED: u32 = 50;
const ALREADY_RUNNING: u32 = 1056;
const DOES_NOT_EXIST: u32 = 1060;
const NOT_ACTIVE: u32 = 1062;
const PATIENCE: Duration = Duration::from_secs(60);

/// The words of an error, if they are among those.
pub fn pick(known: &[(u32, &'static str)], error: u32) -> Option<&'static str> {
    known.iter().find(|one| one.0 == error).map(|one| one.1)
}

fn words(error: u32) -> String {
    match net_folders::words(error) {
        Some(words) => words.into(),
        None => crate::sc::words(error),
    }
}

pub fn more_help(text: &str, number: u32) -> Failure {
    failure(
        2,
        format!("{text}\r\n\r\nMore help is available by typing NET HELPMSG {number}.\r\n"),
    )
}

pub fn system_error(error: u32) -> Failure {
    let words = words(error);
    match error {
        DOES_NOT_EXIST => more_help("The service name is invalid.", 2185),
        ALREADY_RUNNING => more_help("The requested service has already been started.", 2182),
        _ => failure(
            2,
            format!("System error {error} has occurred.\r\n\r\n{words}\r\n"),
        ),
    }
}

pub fn syntax(order: &str) -> Failure {
    failure(
        1,
        format!("The syntax of this command is incorrect.\r\nType \"NET HELP {order}\" for usage."),
    )
}

/// Its name and its display name: any of the two can be used.
fn find(manager: &Manager, name: &str) -> Answer<(String, String)> {
    let name = manager.key_name(name)?;
    let display = manager.display_name(&name)?;
    Ok((name, display))
}

fn dot() {
    ordenes::print(format_args!("."));
}

fn start(arguments: &[String]) -> Result<u8> {
    let manager = Manager::open(right::CONNECT | right::ENUMERATE).map_err(system_error)?;
    if arguments.is_empty() {
        let list = manager.list(kind::OWN | kind::SHARED, 1, None);
        let list = list.map_err(system_error)?;
        let mut names: Vec<String> = list.into_iter().map(|entry| entry.display).collect();
        names.sort_by_key(|name| name.to_lowercase());
        say!("These Windows services are started:\r\n");
        names.iter().for_each(|name| say!("   {name}"));
        say!("\r\nThe command completed successfully.\r\n");
        return Ok(0);
    }
    // What starts with a slash is for the service.
    let is_option = |one: &&String| one.starts_with('/');
    let (options, words): (Vec<&String>, Vec<&String>) = arguments.iter().partition(is_option);
    let name = words
        .iter()
        .map(|word| word.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let options: Vec<String> = options.into_iter().cloned().collect();
    let (name, display) = find(&manager, &name).map_err(system_error)?;
    let service = manager.service(&name, right::START | right::QUERY_STATUS);
    let service = service.map_err(system_error)?;
    service.start(&options).map_err(system_error)?;
    say!("The {display} service is starting.");
    let status = service.settle(PATIENCE, dot).map_err(system_error)?;
    if status.state == state::RUNNING {
        say!("The {display} service was started successfully.\r\n");
        return Ok(0);
    }
    Err(not_started(&display, &status))
}

fn not_started(display: &str, status: &Status) -> Failure {
    const SPECIFIC: u32 = 1066;
    let start = format!("The {display} service could not be started.\r\n\r\n");
    match status.code {
        0 => more_help(
            &format!("{start}The service did not report an error."),
            3534,
        ),
        SPECIFIC => more_help(
            &format!(
                "{start}A service specific error occurred: {}.",
                status.specific
            ),
            3547,
        ),
        error => failure(2, format!("{start}{}", system_error(error).text)),
    }
}

fn stop(arguments: &[String]) -> Result<u8> {
    let is_yes = |one: &&String| one.eq_ignore_ascii_case("/y");
    let is_sure = arguments.iter().any(|one| is_yes(&one));
    let words: Vec<&str> = arguments
        .iter()
        .filter(|one| !is_yes(one))
        .map(String::as_str)
        .collect();
    if words.is_empty() {
        return Err(syntax("STOP"));
    }
    let manager = Manager::open(right::CONNECT).map_err(system_error)?;
    let (name, display) = find(&manager, &words.join(" ")).map_err(system_error)?;
    let access = right::STOP | right::QUERY_STATUS | right::ENUMERATE_DEPENDENTS;
    let open = |name: &str| manager.service(name, access).map_err(system_error);
    let service = open(&name)?;
    let others = service.dependents(1).map_err(system_error)?;
    if !others.is_empty() && !is_sure {
        say!("The following services are dependent on the {display} service.");
        say!("Stopping the {display} service will also stop these services.\r\n");
        others.iter().for_each(|other| say!("   {}", other.display));
        say!("");
        if !confirm("Do you want to continue this operation? (Y/N) [N]: ") {
            return Ok(2);
        }
    }
    for other in others {
        halt(&open(&other.name)?, &other.display)?;
    }
    halt(&service, &display)?;
    Ok(0)
}

fn halt(service: &ordenes::services::Service, display: &str) -> Result {
    let not_active = || more_help(&format!("The {display} service is not started."), 3521);
    service.control(wire::STOP).map_err(|error| match error {
        NOT_ACTIVE => not_active(),
        error => system_error(error),
    })?;
    say!("The {display} service is stopping.");
    let status = service.settle(PATIENCE, dot).map_err(system_error)?;
    if status.state != state::STOPPED {
        return Err(more_help(
            &format!("The {display} service could not be stopped."),
            3524,
        ));
    }
    say!("The {display} service was stopped successfully.\r\n");
    Ok(())
}

fn pause(arguments: &[String], code: u32) -> Result<u8> {
    let (order, wanted, done) = match code {
        wire::PAUSE => ("PAUSE", state::PAUSED, "paused"),
        _ => ("CONTINUE", state::RUNNING, "continued"),
    };
    if arguments.is_empty() {
        return Err(syntax(order));
    }
    let manager = Manager::open(right::CONNECT).map_err(system_error)?;
    let (name, display) = find(&manager, &arguments.join(" ")).map_err(system_error)?;
    let service = manager.service(&name, right::PAUSE | right::QUERY_STATUS);
    let service = service.map_err(system_error)?;
    service.control(code).map_err(system_error)?;
    let status = service.settle(PATIENCE, dot).map_err(system_error)?;
    if status.state != wanted {
        let order = order.to_lowercase();
        return Err(failure(
            2,
            format!("The {display} service could not {order}."),
        ));
    }
    say!("The {display} service was {done} successfully.\r\n");
    Ok(0)
}

pub fn done() -> Result<u8> {
    say!("The command completed successfully.\r\n");
    Ok(0)
}

pub fn user_name() -> String {
    env::var("USERNAME").unwrap_or_else(|_| "usuario".into())
}

/// Whether the others can come in with the name of the user.
pub fn has_password() -> Result<bool> {
    // Windows does not have it: there, the user always has one or none for everything.
    let Some(ask) = function(c"kernel32.dll", c"MiosHasNetworkPassword") else {
        return Ok(true);
    };
    let mut has_one = 0;
    // SAFETY: it is of that type, and the pointer is valid during the call.
    let error = unsafe {
        let ask: extern "system" fn(*mut u32) -> u32 = std::mem::transmute(ask);
        ask(&mut has_one)
    };
    match error {
        0 => Ok(has_one != 0),
        error => Err(system_error(error)),
    }
}

/// There is only one, and only its password can be changed.
fn user(arguments: &[String]) -> Result<u8> {
    let own = user_name();
    match arguments {
        [] => {
            say!("\r\nUser accounts for \\\\{}\r\n", comun::COMPUTER);
            say!("{}", "-".repeat(79));
            say!("{own}");
            done()
        }
        [name] if name.eq_ignore_ascii_case(&own) => {
            say!("User name                    {own}");
            say!("Account active               Yes");
            say!("Account expires              Never\r\n");
            let has_password = has_password().unwrap_or(false);
            say!(
                "Password required            {}",
                if has_password {
                    "From other computers"
                } else {
                    "No"
                }
            );
            say!("Local Group Memberships      *Administrators       *Users");
            done()
        }
        [name] if !name.starts_with('/') => {
            Err(more_help("The user name could not be found.", 2221))
        }
        [name, password] if !name.starts_with('/') && !password.starts_with('/') => {
            set_password(name, password)
        }
        _ => Err(system_error(NOT_SUPPORTED)),
    }
}

fn local_group(arguments: &[String]) -> Result<u8> {
    let groups = [
        (
            "Administrators",
            "Administrators have complete access to the computer",
        ),
        ("Users", "Users can run programs, but not change the system"),
    ];
    match arguments {
        [] => {
            say!("\r\nAliases for \\\\{}\r\n", comun::COMPUTER);
            say!("{}", "-".repeat(79));
            groups.iter().for_each(|(name, _)| say!("*{name}"));
            done()
        }
        [name] if !name.starts_with('/') => {
            let found = groups
                .iter()
                .find(|group| group.0.eq_ignore_ascii_case(name));
            let missing = || system_error_text(1376, "The specified local group does not exist.");
            let (name, comment) = found.ok_or_else(missing)?;
            say!("Alias name     {name}");
            say!("Comment        {comment}\r\n");
            say!("Members\r\n\r\n{}", "-".repeat(79));
            say!("{}", user_name());
            done()
        }
        _ => Err(system_error(NOT_SUPPORTED)),
    }
}

pub fn system_error_text(error: u32, text: &str) -> Failure {
    failure(
        2,
        format!("System error {error} has occurred.\r\n\r\n{text}\r\n"),
    )
}

/// Who is connected to this computer: nobody can. Many scripts use it to find out whether they
/// have the rights of an administrator, because without them it fails.
fn session(arguments: &[String]) -> Result<u8> {
    match (is_elevated(), arguments) {
        (false, _) => Err(system_error(ACCESS_DENIED)),
        (true, []) => {
            say!("There are no entries in the list.\r\n");
            Ok(0)
        }
        _ => Err(system_error(NOT_SUPPORTED)),
    }
}

fn help_message(arguments: &[String]) -> Result<u8> {
    let number = arguments.first().and_then(|one| one.parse::<u32>().ok());
    let number = number.ok_or_else(|| syntax("HELPMSG"))?;
    let text = match number {
        2182 => "The requested service has already been started.".into(),
        2185 => "The service name is invalid.\r\n\r\nYou tried to start a service that is not \
            configured on this system."
            .into(),
        2221 => "The user name could not be found.".into(),
        3521 => "The *** service is not started.".into(),
        3524 => "The *** service could not be stopped.".into(),
        3534 => "The service did not report an error.".into(),
        3547 => "A service specific error occurred: ***.".into(),
        number => words(number),
    };
    say!("\r\n{text}\r\n");
    Ok(0)
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let Some((order, rest)) = arguments.split_first() else {
        help::show("net");
        return Ok(1);
    };
    let asks_help = rest.iter().any(|one| one.eq_ignore_ascii_case("/help"));
    match order.to_lowercase().as_str() {
        _ if asks_help => {
            help::show("net");
            Ok(0)
        }
        "help" | "/help" => {
            help::show("net");
            Ok(0)
        }
        "start" => start(rest),
        "stop" => stop(rest),
        "pause" => pause(rest, wire::PAUSE),
        "continue" => pause(rest, wire::CONTINUE),
        "user" | "users" => user(rest),
        "localgroup" => local_group(rest),
        "session" | "sessions" => session(rest),
        "helpmsg" => help_message(rest),
        "use" => net_folders::using(rest),
        "share" => net_folders::share(rest),
        "view" => net_folders::view(rest),
        "accounts" | "computer" | "config" | "file" | "group" | "print" | "statistics" | "time" => {
            Err(system_error(NOT_SUPPORTED))
        }
        _ => Err(syntax("")),
    }
}
