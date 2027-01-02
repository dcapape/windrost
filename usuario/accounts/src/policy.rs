//! What programs ask about the local policy, and who is signed in.

use crate::native::{self, Client};
use crate::store::POLICY;
use accounts::operation::*;
use accounts::{Answer, Logon, Parts, Reader, Rules, User, error, policy};
use comun::nt::integrity;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// In units of 100 nanoseconds since 1601, as Windows counts.
fn now() -> u64 {
    const UNTIL_1970: u64 = 11_644_473_600;
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        (since.as_secs() + UNTIL_1970) * 10_000_000 + u64::from(since.subsec_nanos()) / 100
    })
}

/// Some names of rights, and how many go first.
fn rights(request: &mut Reader) -> Answer<u64> {
    const NO_SUCH_RIGHT: u32 = error::NO_SUCH_PRIVILEGE;
    let mut all = 0;
    for _ in 0..request.number()? {
        all |= 1 << policy::right(&request.text()?).ok_or(NO_SUCH_RIGHT)?;
    }
    Ok(all)
}

fn sid(request: &mut Reader) -> Answer<Vec<u8>> {
    let sid = request.take()?;
    match comun::access::sid(sid) == Some(sid) {
        true => Ok(sid.to_vec()),
        false => Err(error::INVALID_SID),
    }
}

/// Those that say what they are for with their name, as in Windows: `L$` and `M$` are only for the
/// programs of this computer and of the system, and `NL$`, `_sc_` and the like are only of the
/// system.
fn may_see(client: &Client, name: &str) -> Answer {
    const OF_SYSTEM: [&str; 4] = ["NL$", "_SC_", "M$", "DPAPI"];
    let name = name.to_ascii_uppercase();
    let is_of_system = OF_SYSTEM.iter().any(|start| name.starts_with(start));
    match is_of_system && client.level < integrity::SYSTEM {
        true => Err(error::ACCESS_DENIED),
        false => Ok(()),
    }
}

pub fn attend(client: &Client, what: u64, request: &mut Reader) -> Answer<Parts> {
    let nothing = Parts::default;
    match what {
        RULES => return Ok(POLICY.get()?.rules.put(nothing())),
        LOGONS => return Ok(logons(client)),
        _ if client.level < integrity::HIGH => return Err(error::ACCESS_DENIED),
        RIGHTS => {
            let all = POLICY.get()?.own(&sid(request)?);
            let names: Vec<String> = policy::names(all.ok_or(error::FILE_NOT_FOUND)?).collect();
            let parts = nothing().number(names.len() as u64);
            return Ok(names.iter().fold(parts, |parts, name| parts.text(name)));
        }
        ADD_RIGHTS => {
            let (sid, new) = (sid(request)?, rights(request)?);
            POLICY.change(|all| {
                all.add(&sid, new);
                Ok(())
            })?;
        }
        REMOVE_RIGHTS => {
            let (sid, is_all) = (sid(request)?, request.number()? != 0);
            let old = rights(request)?;
            let old = if is_all { u64::MAX } else { old };
            POLICY.change(|all| all.remove(&sid, old))?;
        }
        WITH_RIGHT => {
            let name = request.text()?;
            let right = match name.as_str() {
                "" => None,
                name => Some(policy::right(name).ok_or(error::NO_SUCH_PRIVILEGE)?),
            };
            let all = POLICY.get()?;
            return Ok(nothing().put(&all.with(right).collect::<Vec<_>>().concat()));
        }
        SET_RULES => {
            let new = Rules::take(request)?;
            POLICY.change(|all| {
                all.rules = new;
                Ok(())
            })?;
        }
        SECRET => {
            let name = request.text()?;
            may_see(client, &name)?;
            let all = POLICY.get()?;
            let one = all.secret(&name).ok_or(error::FILE_NOT_FOUND)?;
            let parts = nothing().put(&one.data).number(one.when);
            let parts = parts.number(one.old.is_some() as u64);
            let old = one.old.as_deref().unwrap_or_default();
            return Ok(parts.put(old).number(one.old_when));
        }
        SET_SECRET => {
            let (name, has_data) = (request.text()?, request.number()? != 0);
            may_see(client, &name)?;
            let data = request.take()?.to_vec();
            POLICY.change(|all| all.set_secret(&name, has_data.then_some(data), now()))?;
        }
        _ => return Err(error::INVALID_PARAMETER),
    }
    Ok(nothing())
}

// --- Who is signed in ---

static SIGNED_IN: Mutex<Vec<Logon>> = Mutex::new(Vec::new());

/// Without those that have no credentials open any more.
fn signed_in() -> MutexGuard<'static, Vec<Logon>> {
    let mut all = SIGNED_IN.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|one| native::is_open(one.number));
    all
}

/// Notes down somebody that has just signed in.
pub fn signed(user: &User, token: &native::Owned, kind: u32, package: &str) -> Answer {
    /// Those that are for whoever is in front of the computer.
    const AT_IT: [u32; 5] = [2, 7, 10, 11, 12];
    let one = Logon {
        number: native::logon_of(token)?,
        user: user.name.clone(),
        sid: user.sid(),
        kind,
        package: package.into(),
        session: if AT_IT.contains(&kind) {
            comun::nt::SESSION
        } else {
            0
        },
        when: now(),
    };
    signed_in().push(one);
    Ok(())
}

fn logons(client: &Client) -> Parts {
    let all = signed_in();
    let can_see = |one: &&Logon| client.level >= integrity::HIGH || one.sid == client.user;
    let mut seen: Vec<Logon> = all.iter().filter(can_see).cloned().collect();
    let is_there = all.iter().any(|one| one.number == client.logon);
    if client.level < integrity::SYSTEM && !is_there {
        // That of the user that windrost starts with, when nobody has to sign in.
        seen.extend(started(client));
    }
    let parts = Parts::default().number(seen.len() as u64);
    seen.iter().fold(parts, |parts, one| one.put(parts))
}

fn started(client: &Client) -> Option<Logon> {
    const INTERACTIVE: u32 = 2;
    let all = crate::store::all().ok()?.list();
    let user = all
        .users
        .into_iter()
        .find(|user| user.sid() == client.user)?;
    Some(Logon {
        number: client.logon,
        user: user.name,
        sid: client.user.clone(),
        kind: INTERACTIVE,
        package: "NTLM".into(),
        session: comun::nt::SESSION,
        when: 0,
    })
}
