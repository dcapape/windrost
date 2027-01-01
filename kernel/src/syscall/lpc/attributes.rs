//! What travels in the attributes of messages, and what is asked of ports about it.

use super::*;
use crate::lpc::{Carried, Given, code_of, token_of};
use comun::lpc::attribute::{self, Context, Handle, Listed, Security, Token, View as Seen};
use comun::lpc::{Associate, Claim, MessageKnown, Options, Section, Sender};

/// Handles that a message can carry.
const MOST_HANDLES: u32 = 1024;
const NOTHING_CREDITED: Status = Status(0xC000_00A5);

/// What there is to say of a message to whoever gets it.
pub struct Delivery<'a> {
    pub id: u32,
    pub callback: u32,
    /// Those of the port and of the message.
    pub contexts: [u64; 2],
    pub carried: &'a Arc<Carried>,
    pub token: Option<&'a security::Token>,
    /// Nobody waits for something to be said to it.
    pub may_leave: bool,
}

/// Whether the old view has to go, besides what the message takes.
type Captured = (Arc<Carried>, bool);

impl Call<'_> {
    /// Takes what goes with a message, before anyone can change it. `port` is the one that has the
    /// sections, if there is one, and `target` says what the other end accepts.
    pub fn capture(
        &self,
        port: Option<&Port>,
        place: u64,
        target: Option<Options>,
    ) -> Result<Captured> {
        let mut carried = Carried::default();
        let mut removes_view = false;
        if place == 0 {
            return Ok((Arc::new(carried), false));
        }
        let [room, valid]: [u32; 2] = self.read(place)?;
        if valid & !room != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        if valid & (attribute::DIRECT | attribute::ON_BEHALF) != 0 {
            return Err(Status::NOT_SUPPORTED);
        }
        let place_of = |flag: u32| {
            let start = attribute::place(room & valid, flag).and(attribute::place(room, flag));
            start.map(|start| place + start as u64)
        };
        if let Some(place) = place_of(attribute::CONTEXT) {
            carried.context = self.read::<Context>(place)?.message;
        }
        if let Some(place) = place_of(attribute::SECURITY) {
            carried.security = Some(self.capture_security(port, place)?);
        }
        if let Some(place) = place_of(attribute::HANDLE) {
            carried.handles = self.capture_handles(place)?;
            if let Some(target) = target {
                carried.check(&target)?;
            }
        }
        // The last one: the view may not be here any more after it.
        if let Some(place) = place_of(attribute::VIEW) {
            let view: Seen = self.read(place)?;
            removes_view = view.flags & Seen::REMOVES_OLD != 0;
            if view.base != 0 {
                let port = port.ok_or(Status::NOT_MAPPED_VIEW)?;
                let has = |flag: u32| view.flags & flag != 0;
                let (leaves, is_secure) = (has(Seen::LEAVES), has(Seen::IS_SECURE));
                carried.view = Some(port.offer_view(view.base, leaves, is_secure)?);
            } else if !removes_view {
                return Err(Status::INVALID_PARAMETER);
            }
        }
        Ok((Arc::new(carried), removes_view))
    }

    /// How far it lets the other end go, from a `SECURITY_QUALITY_OF_SERVICE`.
    fn impersonation(&self, quality: u64) -> Result<u32> {
        const DELEGATION: u32 = 3;
        if quality == 0 {
            return Err(NOTHING_CREDITED);
        }
        let [_, level]: [u32; 2] = self.read(quality)?;
        match level <= DELEGATION {
            true => Ok(level),
            false => Err(NOTHING_CREDITED),
        }
    }

    fn capture_security(
        &self,
        port: Option<&Port>,
        place: u64,
    ) -> Result<Arc<crate::lpc::Security>> {
        let given: Security = self.read(place)?;
        let port = || port.ok_or(Status::INVALID_HANDLE);
        if given.flags & Security::CREATES != 0 {
            let id = self.create_security(port()?, place)?;
            return port()?.security(id);
        }
        if given.handle != 0 {
            return port()?.security(given.handle);
        }
        let level = self.impersonation(given.quality)?;
        Ok(crate::lpc::Security::new(token_of(self.thread), level))
    }

    fn create_security(&self, port: &Port, place: u64) -> Result<u64> {
        let given: Security = self.read(place)?;
        let level = self.impersonation(given.quality)?;
        let id = port.create_security(token_of(self.thread), level)?;
        self.write(place + offset_of!(Security, handle) as u64, id)?;
        Ok(id)
    }

    fn capture_handles(&self, place: u64) -> Result<Vec<Given>> {
        let one: Handle = self.read(place)?;
        if one.flags & Handle::IS_LIST == 0 {
            return Ok(alloc::vec![
                self.capture_handle(one.flags, one.handle, one.kind, one.access,)?
            ]);
        }
        if one.kind == 0 || one.kind > MOST_HANDLES {
            return Err(Status::INVALID_PARAMETER);
        }
        let each = (0..one.kind as u64).map(|index| {
            let at = one.handle + index * size_of::<Listed>() as u64;
            let one: Listed = self.read(at)?;
            self.capture_handle(one.flags, one.handle.into(), one.kind, one.access)
        });
        each.collect()
    }

    /// Nobody can give more than they have.
    fn capture_handle(&self, flags: u32, handle: u64, kind: u32, wanted: u32) -> Result<Given> {
        let (object, has, inherits) = {
            let mut handles = self.process.handles.lock();
            let (object, has) = handles.get_with(handle)?;
            (object, has, handles.inherit(handle, None)?)
        };
        let real = code_of(&object).ok_or(Status::OBJECT_TYPE_MISMATCH)?;
        if kind != 0 && kind != real {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        }
        let is_same = flags & Handle::SAME_ACCESS != 0 || !security::is_checked(&object);
        let access = match is_same {
            true => has,
            false => self.narrowed(&object, has, wanted)?,
        };
        if access & !has != 0 {
            return Err(Status::ACCESS_DENIED);
        }
        let keeps = flags & Handle::SAME_ATTRIBUTES != 0 && inherits;
        Ok(Given {
            object,
            access,
            kind: real,
            inherit: keeps || flags & Handle::INHERITS != 0,
        })
    }

    /// Says in the attributes what has arrived. Returns whether the message stays until something
    /// is said to it.
    pub fn deliver(&self, port: &Port, place: u64, what: &Delivery) -> Result<bool> {
        let mut stays = !what.may_leave || what.carried.stays();
        if place == 0 {
            return Ok(stays);
        }
        let room: u32 = self.read(place)?;
        let place_of = |flag: u32| {
            let start = attribute::place(room, flag);
            start.map(|start| place + start as u64)
        };
        let mut valid = 0;
        if let Some(place) = place_of(attribute::VIEW)
            && let Ok(Some((view, is_secure))) = port.show_view(self.process, what.id, what.carried)
        {
            let seen = Seen {
                flags: if is_secure { Seen::IS_SECURE } else { 0 },
                base: view.base,
                size: view.size(),
                ..Seen::default()
            };
            self.write(place, seen)?;
            valid |= attribute::VIEW;
        }
        if let Some(place) = place_of(attribute::CONTEXT) {
            let context = Context {
                port: what.contexts[0],
                message: what.contexts[1],
                sequence: port.sequence(),
                id: what.id,
                callback: what.callback,
                fill: 0,
            };
            self.write(place, context)?;
            valid |= attribute::CONTEXT;
        }
        if let Some(place) = place_of(attribute::TOKEN)
            && let Some(token) = what.token
        {
            let shown = Token {
                id: token.id,
                session: token.logon(),
                modified: token.modified(),
            };
            self.write(place, shown)?;
            valid |= attribute::TOKEN;
        }
        if let Some(place) = place_of(attribute::HANDLE)
            && let Some(first) = what.carried.handles.first()
        {
            let count = what.carried.handles.len();
            let are_asked_for = port.options().flags & Options::ALLOWS_SEVERAL != 0;
            if count > 1 || are_asked_for {
                let shown = Handle {
                    kind: count as u32,
                    ..Handle::default()
                };
                self.write(place, shown)?;
            } else {
                let shown = Handle {
                    kind: first.kind,
                    access: first.access,
                    ..Handle::default()
                };
                self.write(place, shown)?;
                self.give_handle(place + offset_of!(Handle, handle) as u64, first)?;
                if what.may_leave && what.carried.view.is_none() {
                    port.let_go(what.id);
                    stays = false;
                }
            }
            valid |= attribute::HANDLE;
        }
        self.write(place, [room, valid])?;
        Ok(stays)
    }

    fn give_handle(&self, place: u64, given: &Given) -> Result {
        let attributes = match given.inherit {
            true => nt::object::INHERIT,
            false => 0,
        };
        self.insert_with(place, given.object.clone(), given.access, attributes)
    }

    /// The new operations of ports.
    pub fn port_resources(&self, wanted: u32, port: &Arc<Port>, place: u64) -> Result {
        match wanted {
            operation::CREATE_SECTION => {
                let section: Section = self.read(place)?;
                let given = match section.handle {
                    0 => None,
                    handle => Some(self.section_of(handle)?),
                };
                let is_secure = section.is_secure != 0;
                let (id, size) = port.create_section(given, section.size, is_secure)?;
                self.write(
                    place,
                    Section {
                        id,
                        size,
                        ..section
                    },
                )
            }
            operation::DELETE_SECTION => port.delete_section(place),
            operation::CREATE_VIEW => {
                let view: Seen = self.read(place)?;
                let (base, size) = port.create_view(self.process, view.section, view.size)?;
                self.write(place, Seen { base, size, ..view })
            }
            operation::DELETE_VIEW => port.delete_view(place),
            operation::CANCEL => port.cancel(place as u32),
            operation::CLAIM => {
                let claim: Claim = self.read(place)?;
                let message = port.asked(claim.id)?;
                let given = message.carried.handles.get(claim.index as usize);
                let given = given.ok_or(Status::INVALID_PARAMETER)?;
                // Numbers of handles fit in half of this.
                let mut handles = self.process.handles.lock();
                let object = given.object.clone();
                let handle = handles.insert_with(object, given.access, given.inherit)?;
                drop(handles);
                let answer = Claim {
                    flags: 0,
                    handle: handle as u32,
                    kind: given.kind,
                    access: given.access,
                    ..claim
                };
                self.write(place, answer).inspect_err(|_| {
                    let gone = self.process.handles.lock().remove(handle);
                    drop(gone);
                })
            }
            operation::OPEN_SENDER => {
                let wanted: Sender = self.read(place)?;
                let message = port.asked(wanted.id)?;
                let process = message.process.upgrade();
                let process = process.filter(|process| !process.is_finished());
                let process = process.ok_or(Status::INVALID_CID)?;
                let level = process.level();
                let object = match wanted.is_thread {
                    0 => Object::Process(process),
                    _ => {
                        let thread = scheduler::find(message.header.who[1]);
                        let thread = thread.filter(|one| Arc::ptr_eq(&one.process, &process));
                        Object::Thread(thread.ok_or(Status::INVALID_CID)?)
                    }
                };
                let access = security::grant(&object, wanted.access, level)?;
                let target = place + offset_of!(Sender, handle) as u64;
                self.insert_with(target, object, access, wanted.attributes)
            }
            operation::CREATE_SECURITY => self.create_security(port, place).map(drop),
            operation::DELETE_SECURITY => port.delete_security(place),
            operation::REVOKE_SECURITY => port.revoke_security(place),
            operation::ASSOCIATE => {
                let wanted: Associate = self.read(place)?;
                let object = self.process.handles.lock().get(wanted.port)?;
                let Object::Port(target) = object else {
                    return Err(Status::OBJECT_TYPE_MISMATCH);
                };
                port.associate(target, wanted.key);
                Ok(())
            }
            operation::SET_OPTIONS => {
                port.set_options(self.read(place)?);
                Ok(())
            }
            operation::QUERY_MESSAGE => {
                let known: MessageKnown = self.read(place)?;
                let modified = port.asked(known.id)?.token.modified();
                self.write(place, MessageKnown { modified, ..known })
            }
            _ => Err(Status::INVALID_PARAMETER),
        }
    }
}
