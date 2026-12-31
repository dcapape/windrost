//! What debuggers ask for, and the registers of other threads.

use super::*;
use crate::debug::{self, DebugObject};
use comun::nt::{StateChange, control};

/// The rights of a debug object: to collect what happens, to be given to a program and to change
/// what becomes of it.
const COLLECT: u32 = 1;
pub const ATTACH: u32 = 2;
const SET: u32 = 4;

impl Call<'_> {
    pub fn debug_control(&self) -> Result<Status> {
        let operation = self.arg(0)? as u32;
        let object = |needed| names::cast::<DebugObject>(self.object_for(1, needed)?);
        match operation {
            control::DEBUG_PROCESS => {
                let debugger = object(ATTACH)?;
                let process = self.memory_owner(2, rights::process::SUSPEND)?;
                if Arc::ptr_eq(&process, self.process) {
                    return Err(Status::ACCESS_DENIED);
                }
                debugger.0.attach(&process)?;
            }
            control::LEAVE_PROCESS => {
                let process = self.process_arg(2, rights::process::SUSPEND)?;
                object(ATTACH)?.0.leave(&process)?;
            }
            control::WAIT_DEBUG_EVENT => {
                let debugger = object(COLLECT)?;
                let (target, is_alertable) = (self.arg(2)?, self.arg(3)? as u8 != 0);
                let until = self.deadline(self.arg(4)?)?;
                // If it has nowhere to go, it had better be known before collecting it.
                self.write(target, StateChange::default())?;
                loop {
                    let ready = [debugger.0.waitable()];
                    match wait::wait(self.thread, &ready, false, is_alertable, until) {
                        Status::SUCCESS => {}
                        other => return Ok(other),
                    }
                    if let Some((thread, what)) = debugger.0.take() {
                        let change = debug::describe(&self.process.handles, &thread, what)?;
                        self.write(target, change)?;
                        return Ok(Status::SUCCESS);
                    }
                }
            }
            control::ANSWER_DEBUG_EVENT => {
                let who: ClientId = self.read(self.arg(2)?)?;
                let answer = Status(self.arg(3)? as u32);
                object(COLLECT)?.0.answer(who, answer)?;
            }
            control::SET_DEBUG_FLAGS => object(SET)?.0.set_ends_with_it(self.arg(2)? as u32 != 0),
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    // NtSetContextThread(thread, *registers)
    pub fn set_thread_context(&self) -> Result<Status> {
        let thread = self.thread_arg(0, rights::thread::SET_CONTEXT)?;
        let given = exception::Given::read(self.process, self.arg(1)?)?;
        if thread.id == self.thread.id {
            // Its general registers are those of this very call: `NtContinue` is for that.
            if let Some(debug) = given.debug() {
                exception::set_debug(&thread, debug);
            }
            let mut float = FpuState::current();
            given.apply_float(&mut float);
            float.restore();
            return Ok(Status::SUCCESS);
        }
        let stopped = thread.suspend().is_ok();
        let result = loop {
            match scheduler::set_context(&thread, &given) {
                Ok(false) if self.thread.is_doomed() => break Err(Status::THREAD_IS_TERMINATING),
                Ok(false) => scheduler::sleep_ms(1),
                Ok(true) => break Ok(Status::SUCCESS),
                Err(error) => break Err(error),
            }
        };
        if stopped {
            thread.resume();
        }
        result
    }

    // Specific to windrost: (thread, or zero to know whether the current one had been alerted)
    pub fn alert_thread(&self) -> Result<Status> {
        if self.arg(0)? == 0 {
            return Ok(match self.thread.take_alert() {
                true => Status::ALERTED,
                false => Status::SUCCESS,
            });
        }
        const ALERT: u32 = 4;
        self.thread_arg(0, ALERT)?.alert();
        Ok(Status::SUCCESS)
    }
}
