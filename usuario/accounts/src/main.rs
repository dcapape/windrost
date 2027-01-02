//! `accounts.exe`: keeps the accounts of this computer and checks their passwords. The kernel opens
//! it the first time that someone needs it, above all the others: nobody else can read what it keeps
//! or make credentials for a user.

#![windows_subsystem = "windows"]

mod native;
mod profile;
mod store;

use accounts::guard::Guard;
use accounts::model::{Secret, check_password};
use accounts::operation::*;
use accounts::{Answer, Parts, Reader, User, error, flag};
use comun::nt::integrity;
use native::Client;
use std::sync::{Mutex, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// Of a clock that nobody can change.
fn seconds() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs()
}

fn with_guard<T>(act: impl FnOnce(&mut Guard) -> T) -> T {
    static GUARD: Mutex<Option<Guard>> = Mutex::new(None);
    let mut guard = GUARD.lock().unwrap_or_else(PoisonError::into_inner);
    act(guard.get_or_insert_default())
}

/// One at a time, because each one takes a lot of memory: asking for many does not use it all up.
fn one_at_a_time<T>(act: impl FnOnce() -> T) -> T {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock();
    act()
}

/// Without a password there is nothing to keep.
fn secret(password: &str) -> Answer<Option<Secret>> {
    check_password(password)?;
    if password.is_empty() {
        return Ok(None);
    }
    let salt = native::random()?;
    one_at_a_time(|| Secret::new(password, salt)).map(Some)
}

/// The user of that name, if that is its password. `is_here` is whether someone is typing it in the
/// window of the system: only there, or for oneself, an account without a password is valid.
fn check(name: &str, password: &str, is_here: bool, is_own: bool) -> Answer<User> {
    check_password(password).map_err(|_| error::LOGON_FAILURE)?;
    let all = store::all()?;
    // There is no reason to say which of the two is wrong.
    let user = all.user(name).map_err(|_| error::LOGON_FAILURE)?;
    let who = (user.id, is_here);
    if with_guard(|guard| guard.is_closed(who, seconds())) {
        return Err(error::LOCKED);
    }
    let is_right = match all.password(user.id) {
        None => password.is_empty(),
        Some(kept) => one_at_a_time(|| {
            // Those that were waiting their turn do not get one more try.
            let is_closed = with_guard(|guard| guard.is_closed(who, seconds()));
            !is_closed && kept.is(password)
        }),
    };
    if !is_right {
        with_guard(|guard| guard.failed(who, seconds()));
        return Err(error::LOGON_FAILURE);
    }
    if password.is_empty() && !is_here && !is_own {
        return Err(error::RESTRICTION);
    }
    with_guard(|guard| guard.passed(who));
    match user.is_active() {
        true => Ok(user.clone()),
        false => Err(error::DISABLED),
    }
}

/// Lets a user in: its credentials, which are not those of an administrator even if it is one, and
/// its folder.
fn sign_in(client: &Client, request: &mut Reader) -> Answer<(User, native::Owned, String)> {
    const INTERACTIVE: u32 = 2;
    let (name, password) = (request.text()?, request.text()?);
    let kind = request.small()?;
    let is_here = client.level >= integrity::SYSTEM && kind == INTERACTIVE;
    let user = check(&name, &password, is_here, false)?;
    if user.flags & flag::MUST_CHANGE != 0 {
        return Err(error::MUST_CHANGE);
    }
    let profile = profile::of(&user)?;
    let groups = store::all()?.groups_of(&user.sid());
    let token = native::token(&user.sid(), &groups, integrity::MEDIUM)?;
    // With a disk that cannot be written it does not stay, but that is no reason to leave anyone out.
    let _ = store::change(|all| {
        all.signed_in(user.id, now());
        Ok(())
    });
    Ok((user, token, profile))
}

fn run(client: &Client, request: &mut Reader) -> Answer<Parts> {
    let (user, token, profile) = sign_in(client, request)?;
    let [program, line, folder] = [request.text()?, request.text()?, request.text()?];
    let given = request.take()?;
    let (options, show) = (request.small()?, request.small()?);
    let environment = match given {
        [] => profile::environment(&user, &profile),
        given => given
            .as_chunks()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect(),
    };
    // It is read until two nulls in a row.
    if !environment.ends_with(&[0, 0])
        || [&program, &line, &folder]
            .iter()
            .any(|text| text.contains('\0'))
    {
        return Err(error::INVALID_PARAMETER);
    }
    let folder = match folder.as_str() {
        "" => &profile,
        folder => folder,
    };
    let new = native::open(
        &token,
        [&program, &line, folder],
        &environment,
        options,
        show as u16,
    )?;
    let parts = Parts::default().number(client.give(&new.process)?);
    let parts = parts.number(client.give(&new.thread)?);
    Ok(parts.number(new.process_id).number(new.thread_id))
}

/// Whether it is the only one that comes in from other computers, whatever it is called now.
fn is_usual(name: &str) -> Answer<bool> {
    Ok(store::all()?.user(name)?.sid() == comun::access::USER)
}

fn change_password(client: &Client, request: &mut Reader) -> Answer<Parts> {
    let (name, old, new) = (request.text()?, request.text()?, request.text()?);
    let is_system = client.level >= integrity::SYSTEM;
    let all = store::all()?;
    let own = all.user(&name).map_or(Vec::new(), User::sid);
    let is_own = client.user == own;
    let user = check(&name, &old, is_system, is_own).map_err(|error| match error {
        error::LOGON_FAILURE => error::WRONG_PASSWORD,
        error => error,
    })?;
    if user.flags & flag::CANNOT_CHANGE != 0 {
        return Err(error::ACCESS_DENIED);
    }
    let secret = secret(&new)?;
    store::change(|all| all.set_password(&name, secret, now()))?;
    if is_usual(&name)? {
        native::set_network_password(&new);
    }
    Ok(Parts::default())
}

fn attend(client: &Client, what: u64, request: &mut Reader) -> Answer<Parts> {
    let needed = match what {
        LIST => integrity::LOW,
        SIGN_IN | RUN | CHANGE_PASSWORD => integrity::MEDIUM,
        ALONE => integrity::SYSTEM,
        _ => integrity::HIGH,
    };
    if client.level < needed {
        return Err(error::ACCESS_DENIED);
    }
    match what {
        LIST => return Ok(store::all()?.list().put(Parts::default())),
        ALONE => {
            let all = store::all()?;
            let name = all.only_one().map_or("", |user| &user.name);
            return Ok(Parts::default().text(name));
        }
        SIGN_IN => {
            let (_, token, profile) = sign_in(client, request)?;
            return Ok(Parts::default().number(client.give(&token)?).text(&profile));
        }
        RUN => return run(client, request),
        CHANGE_PASSWORD => return change_password(client, request),
        ADD_USER => {
            let new = User::take(request)?;
            let secret = match request.number()? {
                0 => None,
                _ => secret(&request.text()?)?,
            };
            store::change(|all| all.add_user(new, secret, now()))?;
        }
        SET_USER => {
            let (name, new) = (request.text()?, User::take(request)?);
            let closes = !new.is_active() && is_usual(&name)?;
            store::change(|all| all.set_user(&name, new))?;
            if closes {
                native::set_network_password("");
            }
        }
        SET_PASSWORD => {
            let (name, has_one) = (request.text()?, request.number()? != 0);
            let password = match has_one {
                true => request.text()?,
                false => String::new(),
            };
            let secret = secret(&password)?;
            store::change(|all| all.set_password(&name, secret, now()))?;
            if is_usual(&name)? {
                native::set_network_password(&password);
            }
        }
        DELETE_USER => {
            let name = request.text()?;
            store::change(|all| all.delete_user(&name))?;
        }
        ADD_GROUP => {
            let (name, comment) = (request.text()?, request.text()?);
            store::change(|all| all.add_group(&name, &comment))?;
        }
        SET_GROUP => {
            let [name, new, comment] = [request.text()?, request.text()?, request.text()?];
            store::change(|all| all.set_group(&name, &new, &comment))?;
        }
        DELETE_GROUP => {
            let name = request.text()?;
            store::change(|all| all.delete_group(&name))?;
        }
        ADD_MEMBER | DELETE_MEMBER => {
            let (name, sid) = (request.text()?, request.take()?);
            store::change(|all| match what {
                ADD_MEMBER => all.add_member(&name, sid),
                _ => all.delete_member(&name, sid),
            })?;
        }
        _ => return Err(error::INVALID_PARAMETER),
    }
    Ok(Parts::default())
}

fn main() {
    seconds();
    // If someone else opens it, it cannot listen, and it ends.
    native::serve(attend);
}
