//! The credentials of processes and threads.

use super::*;
use crate::security::Token;
use comun::nt::token::*;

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
        let give = |token: Arc<Token>, owner: u32| {
            let object = Object::Token(token);
            let access = security::grant(&object, a as u32, owner)?;
            self.insert_with(b, object, access, 0)
        };
        match self.arg(0)? as u32 {
            OPEN_PROCESS => {
                let process = self.process_arg(1, rights::process::QUERY_LIMITED)?;
                give(process.token.clone(), process.level())?;
            }
            OPEN_THREAD => {
                let thread = self.thread_arg(1, rights::thread::QUERY_LIMITED)?;
                let token = thread.token.lock().clone().ok_or(Status::NO_TOKEN)?;
                give(token, thread.process.level())?;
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
            LINKED => {
                let token = self.token(self.arg(1)?, rights::token::QUERY)?;
                let (level, access) = match token.level() >= integrity::HIGH {
                    true => (integrity::MEDIUM, rights::EVERYTHING),
                    false => (integrity::HIGH, rights::token::QUERY),
                };
                self.insert_with(b, Object::Token(Token::new(level)), access, 0)?;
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
                let token = self.token(self.arg(1)?, rights::token::QUERY)?;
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
    /// Gives a thread some credentials, or takes them away with a zero.
    pub fn impersonate(&self, thread: &UserThread, token: u64) -> Result {
        let new = match token {
            0 => None,
            _ => Some(self.token(token, rights::token::IMPERSONATE)?),
        };
        // It is for doing less than its process can, not more.
        if let Some(new) = &new
            && new.level() > thread.process.level()
        {
            return Err(Status::ACCESS_DENIED);
        }
        let old = core::mem::replace(&mut *thread.token.lock(), new);
        drop(old);
        Ok(())
    }
}
