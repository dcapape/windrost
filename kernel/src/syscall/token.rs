//! The credentials of processes and threads.

use super::*;
use crate::security::{Account, Container, Token};
use comun::access;
use comun::nt::token::{Account as Wanted, *};

impl Call<'_> {
    /// The credentials of a handle, which may be one of those that are not opened, if it allows all
    /// of `needed`.
    pub fn token(&self, handle: u64, needed: u32) -> Result<Arc<Token>> {
        let own = || self.thread.token.lock().clone();
        match handle {
            OF_PROCESS => Ok(self.process.token.clone()),
            OF_THREAD => own().ok_or(Status::NO_TOKEN),
            IN_USE => Ok(own().unwrap_or_else(|| self.process.token.clone())),
            _ => match self.process.handles.lock().get_for(handle, needed)? {
                Object::Token(token) => Ok(token),
                _ => Err(Status::OBJECT_TYPE_MISMATCH),
            },
        }
    }

    // Specific to windrost: (operation, object, and what each one of `comun::nt::token` says)
    pub fn token_control(&self) -> Result<Status> {
        let (a, b) = (self.arg(2)?, self.arg(3)?);
        let give = |token: Arc<Token>, owner: security::Who| {
            let object = Object::Token(token);
            let access = security::grant(&object, a as u32, owner)?;
            self.insert_with(b, object, access, 0)
        };
        match self.arg(0)? as u32 {
            OPEN_PROCESS => {
                let process = self.process_arg(1, rights::process::QUERY_LIMITED)?;
                give(process.token.clone(), process.who())?;
            }
            OPEN_THREAD => {
                let thread = self.thread_arg(1, rights::thread::QUERY_LIMITED)?;
                let token = thread.token.lock().clone().ok_or(Status::NO_TOKEN)?;
                give(token, thread.process.who())?;
            }
            DUPLICATE => {
                let token = self.token(self.arg(1)?, rights::token::DUPLICATE)?;
                // It belongs to whoever makes it, but it is worth no more than the original.
                let copy = Object::Token(token.copy(token.level()));
                let access = match a as u32 {
                    0 => rights::EVERYTHING,
                    wanted => security::grant(&copy, wanted, 0)?,
                };
                self.insert_with(b, copy, access, 0)?;
            }
            CONFINE => {
                let token = self.token(self.arg(1)?, rights::token::DUPLICATE)?;
                self.confine(&token, self.read(a)?, b)?;
            }
            CONFINED => {
                let token = self.token(self.arg(1)?, rights::token::QUERY)?;
                let data = token.container().map(|one| one.data());
                self.give_data(data.unwrap_or_default(), a, b)?;
            }
            IDENTITY => {
                let token = self.token(self.arg(1)?, rights::token::QUERY)?;
                let account = token.account();
                let logon = token.logon().to_le_bytes();
                self.give_data(&[&logon, &account.user[..], &account.groups].concat(), a, b)?;
            }
            CREATE => {
                security::require(integrity::SYSTEM)?;
                let token = self.create_token(self.read(self.arg(1)?)?)?;
                self.insert_with(b, Object::Token(token), rights::EVERYTHING, 0)?;
            }
            SET_SESSION => {
                security::require(integrity::SYSTEM)?;
                let account = match self.arg(1)? {
                    0 => None,
                    token => Some(self.token(token, rights::token::QUERY)?.account().clone()),
                };
                security::set_session(account);
            }
            BOOT => {
                security::require(integrity::SYSTEM)?;
                crate::session::say(self.process, self.arg(1)? as u32, a)?;
            }
            IS_OPEN => {
                security::require(integrity::SYSTEM)?;
                self.write(a, security::is_open(self.arg(1)?) as u32)?;
            }
            SESSION_TOKEN => {
                security::require(integrity::SYSTEM)?;
                let account = security::session().ok_or(Status::NO_SUCH_LOGON_SESSION)?;
                let token = Token::of(account, self.arg(1)? as u32);
                self.insert_with(b, Object::Token(token), rights::EVERYTHING, 0)?;
            }
            SESSION => {
                if security::is_nobody_in() {
                    return Err(Status::NO_SUCH_LOGON_SESSION);
                }
                let account = security::session();
                let user = account.as_ref().map_or(&[][..], |account| &account.user);
                self.give_data(user, a, b)?;
            }
            LINKED => {
                let token = self.token(self.arg(1)?, rights::token::QUERY)?;
                if token.container().is_some() {
                    return Err(Status::ACCESS_DENIED);
                }
                // Only administrators have two.
                if !token.account().is_administrator() {
                    return Err(Status::NO_SUCH_LOGON_SESSION);
                }
                let is_system = security::level() >= integrity::SYSTEM;
                let (level, access) = match token.level() >= integrity::HIGH {
                    true => (integrity::MEDIUM, rights::EVERYTHING),
                    false if is_system => (integrity::HIGH, rights::EVERYTHING),
                    false => (integrity::HIGH, rights::token::QUERY),
                };
                let linked = token.linked(level);
                self.insert_with(b, Object::Token(linked), access, 0)?;
            }
            GET_LEVEL => {
                let token = self.token(self.arg(1)?, rights::token::QUERY)?;
                self.write(a, token.level())?;
            }
            SET_LEVEL => {
                let token = self.token(self.arg(1)?, rights::token::ADJUST_DEFAULT)?;
                token.lower(a as u32)?;
            }
            PRIVILEGES => {
                let needed = match self.arg(3)? {
                    0 => rights::token::QUERY,
                    _ => rights::token::ADJUST_PRIVILEGES,
                };
                let token = self.token(self.arg(1)?, needed)?;
                self.write(a, token.privileges())?;
            }
            ADJUST_PRIVILEGES => {
                let token = self.token(self.arg(1)?, rights::token::ADJUST_PRIVILEGES)?;
                token.adjust(self.read(a)?);
            }
            SET_THREAD => {
                let thread = self.thread_arg(1, rights::thread::SET_TOKEN)?;
                self.impersonate(&thread, a)?;
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    /// Writes some data whose size goes in and out.
    fn give_data(&self, data: &[u8], target: u64, size: u64) -> Result {
        let room: u32 = self.read(size)?;
        self.write(size, data.len() as u32)?;
        if (room as usize) < data.len() {
            return Err(Status::BUFFER_TOO_SMALL);
        }
        self.process.space.lock().write(target, data)
    }

    /// Those of an account that has just signed in. The level of the system is not for any of them.
    fn create_token(&self, wanted: Wanted) -> Result<Arc<Token>> {
        const MOST: u32 = 0x1_0000;
        if wanted.groups_size > MOST || wanted.level > integrity::HIGH {
            return Err(Status::INVALID_PARAMETER);
        }
        let head: [u8; 8] = self.read(wanted.user)?;
        let user: Vec<u8> = self.read_many(wanted.user, 8 + head[1].min(15) as usize * 4)?;
        let groups: Vec<u8> = self.read_many(wanted.groups, wanted.groups_size as usize)?;
        let known: usize = access::Sids(&groups).map(<[u8]>::len).sum();
        if access::sid(&user) != Some(&user[..]) || known != groups.len() {
            return Err(Status::INVALID_SID);
        }
        // Those are not of an account, but what it is at the time.
        let is_reserved = |sid: &[u8]| {
            sid == access::SYSTEM || sid == access::INSTALLER || access::IMPLICIT.contains(&sid)
        };
        if is_reserved(&user) || access::Sids(&groups).any(is_reserved) {
            return Err(Status::INVALID_PARAMETER);
        }
        // Nobody has more than the system.
        let most = comun::privilege::of_level(integrity::SYSTEM);
        let rights = (wanted.rights != u64::MAX).then_some(wanted.rights & most);
        Ok(Token::of(Account::new(user, groups, rights), wanted.level))
    }

    /// Makes the credentials of a confined program out of others.
    fn confine(&self, token: &Token, wanted: Confinement, target: u64) -> Result {
        const MOST: u32 = 1024;
        /// `SECURITY_APP_PACKAGE_AUTHORITY`, and what follows it.
        const AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 15];
        const PACKAGE: u8 = 2;
        /// Those of a program, and those of one that it confines in turn.
        const COUNTS: [u8; 2] = [8, 12];
        const CAPABILITY: u8 = 3;
        if wanted.capability_count > MOST || wanted.handle_count > MOST {
            return Err(Status::INVALID_PARAMETER);
        }
        let sid = |at: u64| -> Result<Vec<u8>> {
            let head: [u8; 8] = self.read(at)?;
            let whole = self.read_many(at, 8 + head[1].min(15) as usize * 4)?;
            match access::sid(&whole) {
                Some(_) => Ok(whole),
                None => Err(Status::INVALID_SID),
            }
        };
        let is_a = |sid: &[u8], kind: u8| {
            sid.len() > 12 && sid[2..8] == AUTHORITY && sid[8..12] == [kind, 0, 0, 0]
        };
        // Whoever is inside does not come out by being confined to something else.
        let package = sid(wanted.package)?;
        if let Some(own) = token.container()
            && package.get(8..40) != own.what().package().get(8..40)
        {
            return Err(Status::ACCESS_DENIED);
        }
        if !is_a(&package, PACKAGE) || !COUNTS.contains(&package[1]) {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut data = Vec::new();
        for number in [0, u32::from(wanted.is_less != 0), wanted.capability_count] {
            data.extend_from_slice(&number.to_le_bytes());
        }
        data.extend(package);
        for index in 0..wanted.capability_count as u64 {
            let [at, options]: [u64; 2] = self.read(wanted.capabilities + index * 16)?;
            let capability = sid(at)?;
            if !is_a(&capability, CAPABILITY) {
                return Err(Status::INVALID_PARAMETER);
            }
            if token
                .container()
                .is_some_and(|own| !own.what().can(&capability))
            {
                return Err(Status::ACCESS_DENIED);
            }
            data.extend_from_slice(&(options as u32).to_le_bytes());
            data.extend(capability);
        }
        let handles: Vec<u64> = self.read_many(wanted.handles, wanted.handle_count as usize)?;
        let mut table = self.process.handles.lock();
        let kept = handles.iter().map(|&handle| table.get(handle));
        let kept = kept.collect::<Result<_>>()?;
        drop(table);
        let new = token.confined(integrity::LOW, Some(Container::new(data, kept)));
        let new = Object::Token(new);
        let access = match wanted.access {
            0 => rights::EVERYTHING,
            wanted => security::grant(&new, wanted, 0)?,
        };
        self.insert_with(target, new, access, 0)
    }

    /// Gives a thread some credentials, or takes them away with a zero.
    pub fn impersonate(&self, thread: &UserThread, token: u64) -> Result {
        let new = match token {
            0 => None,
            _ => Some(self.token(token, rights::token::IMPERSONATE)?),
        };
        // It is for doing less than its process can, not more.
        if let Some(new) = &new
            && (new.level() > thread.process.level() || thread.process.token.escapes(new))
        {
            return Err(Status::ACCESS_DENIED);
        }
        if let Some(new) = &new {
            thread.process.token.may_act_as(new.account())?;
        }
        let old = core::mem::replace(&mut *thread.token.lock(), new);
        drop(old);
        Ok(())
    }
}
