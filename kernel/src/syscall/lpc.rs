//! What is asked of ports.

mod attributes;

use self::attributes::Delivery;
use super::*;
use crate::lpc::{self, LARGEST, Message, Port, Shown};
use comun::lpc::{
    Accept, Connect, Exchange, Header, Known, Options, Piece, View, attribute, kind, operation,
};
use core::mem::offset_of;
use core::sync::atomic::Ordering::Relaxed;

/// To connect to a port and to use it.
const USE: u32 = 1;
const WRONG_SERVER: Status = Status(0xC000_02A0);

impl Call<'_> {
    pub fn port_control(&self) -> Result<Status> {
        let place = self.arg(2)?;
        let port = || names::cast::<Port>(self.object_for(1, USE)?);
        match self.arg(0)? as u32 {
            operation::CONNECT => return self.connect_port(place),
            operation::ACCEPT => self.accept_port(place)?,
            operation::COMPLETE => port()?.complete()?,
            operation::EXCHANGE => return self.exchange(&port()?, place),
            operation::COPY => self.copy_piece(&*port()?, place)?,
            operation::IMPERSONATE => {
                let message = port()?.asked(place as u32)?;
                let token = message.credentials(message.impersonation())?;
                // It is for doing less than its process can, not more.
                let own = &self.process.token;
                own.may_act_as(token.account())?;
                let token = match own.escapes(&token) {
                    true => own.copy(token.level()),
                    false => token.copy(own.level()),
                };
                let old = self.thread.token.lock().replace(token);
                drop(old);
            }
            operation::DISCONNECT => port()?.close()?,
            operation::TELL_END => {
                let port = Arc::downgrade(&port()?);
                self.thread.end_ports.lock().push(port);
            }
            operation::QUERY => {
                let port = port()?;
                let known = Known {
                    context: port.context.load(Relaxed),
                    sequence: port.sequence(),
                    is_connected: port.is_connected() as u32,
                    flags: port.options().flags & !Options::IS_OLD,
                    other: port.other_process().map_or(0, |process| process.id as u32),
                };
                self.write(place, known)?;
            }
            other => self.port_resources(other, &port()?, place)?,
        }
        Ok(Status::SUCCESS)
    }

    fn bytes(&self, address: u64, size: usize) -> Result<Vec<u8>> {
        let mut data = alloc::vec![0; size];
        self.process.space.lock().read(address, &mut data)?;
        Ok(data)
    }

    /// A section that is shown to the other end.
    fn shown(&self, view: &View) -> Result<Option<Shown>> {
        if view.section == 0 {
            return Ok(None);
        }
        let (section, may_write) = self.section_of(view.section)?;
        Ok(Some(Shown {
            section,
            offset: view.offset,
            size: view.size,
            may_write,
        }))
    }

    /// It, and whether it can be written to.
    fn section_of(&self, handle: u64) -> Result<(Arc<Section>, bool)> {
        let mut handles = self.process.handles.lock();
        let object = handles.get_for(handle, rights::section::READ)?;
        let Object::Section(section) = object else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        let (_, access) = handles.get_with(handle)?;
        Ok((section, access & rights::section::WRITE != 0))
    }

    fn options(&self, address: u64) -> Result<Option<Options>> {
        match address {
            0 => Ok(None),
            address => self.read(address).map(Some),
        }
    }

    /// The handle goes where the second argument says.
    fn connect_port(&self, place: u64) -> Result<Status> {
        let handle_at = self.arg(1)?;
        let mut wanted: Connect = self.read(place)?;
        self.write(handle_at, 0_u64)?;
        let name = match wanted.name {
            0 => {
                let (name, _) = self.object_name(wanted.attributes, Purpose::Existing)?;
                name.ok_or(Status::INVALID_PARAMETER)?
            }
            name => security::own_name(names::resolve(&self.read_string(name)?, true)?),
        };
        let (object, _) = object::find(&name, nt::object::PORT)?;
        let listener = names::cast::<Port>(object)?;
        let is_right = match wanted.server {
            Connect::ANYONE => true,
            Connect::SYSTEM => listener.is_of_system(),
            _ => !listener.is_of_system(),
        };
        if !is_right {
            return Err(WRONG_SERVER);
        }
        if wanted.size as usize > LARGEST - Header::SIZE {
            return Err(Status::INVALID_PARAMETER);
        }
        let data = self.bytes(wanted.data, wanted.size as usize)?;
        let shown = self.shown(&wanted.view)?;
        let options = self.options(wanted.options)?;
        let (carried, _) = self.capture(None, wanted.sent, Some(listener.options()))?;
        let until = match wanted.is_asynchronous {
            0 => Some(self.deadline(wanted.timeout)?),
            _ => None,
        };
        let (result, answer) = listener.connect(self.thread, data, carried, shown, options, until);
        if let Some(answer) = &answer {
            let size = answer.data.len().min(wanted.room as usize);
            self.process
                .space
                .lock()
                .write(wanted.data, &answer.data[..size])?;
            wanted.size = answer.data.len() as u32;
            wanted.largest = answer.largest;
            wanted.id = answer.id;
            [wanted.view, wanted.other_view] = answer.views;
        } else {
            wanted.size = 0;
        }
        self.write(place, wanted)?;
        let client = result?;
        client.context.store(wanted.context, Relaxed);
        self.insert(handle_at, Object::Extra(client.clone()), 0)?;
        if let Some(answer) = answer {
            let what = Delivery {
                id: answer.id,
                callback: 0,
                contexts: [wanted.context, 0],
                carried: &answer.carried,
                token: None,
                may_leave: true,
            };
            self.deliver(&client, wanted.received, &what)?;
        }
        Ok(Status::SUCCESS)
    }

    fn accept_port(&self, place: u64) -> Result {
        let handle_at = self.arg(1)?;
        let mut wanted: Accept = self.read(place)?;
        if wanted.size as usize > LARGEST - Header::SIZE {
            return Err(Status::INVALID_PARAMETER);
        }
        let data = self.bytes(wanted.data, wanted.size as usize)?;
        let own = self.shown(&wanted.view)?;
        let (listener, connection) = lpc::request(self.process, wanted.id)?;
        if wanted.is_accepted == 0 {
            connection.reject(data);
            return Ok(());
        }
        let options = self.options(wanted.options)?;
        let allowed = connection.client_options();
        let (carried, _) = self.capture(Some(&listener), wanted.sent, allowed)?;
        // Each one sees what the other one shows.
        let client = connection.client().filter(|client| !client.is_finished());
        let views = client
            .ok_or(lpc::DISCONNECTED)
            .and_then(|client| self.show(&client, [connection.shown.as_ref(), own.as_ref()]));
        let ([of_client, of_server], for_client) = views.inspect_err(|_| {
            connection.reject(Vec::new());
        })?;
        (wanted.view, wanted.other_view) = (
            View {
                section: wanted.view.section,
                ..of_server
            },
            of_client,
        );
        let (context, data) = (wanted.context, (data, carried));
        let port = connection.accept(&listener, context, data, for_client, options)?;
        // If something fails from here on, the port is closed and the client finds out.
        self.write(place, wanted)?;
        let is_complete = wanted.is_complete != 0;
        self.insert(handle_at, Object::Extra(port.clone()), 0)?;
        if is_complete {
            port.complete()?;
        }
        Ok(())
    }

    /// Puts what the client and the server show in both. Returns where it is, first as the server
    /// sees it and then as the client does.
    fn show(
        &self,
        client: &Arc<Process>,
        shown: [Option<&Shown>; 2],
    ) -> Result<([View; 2], [View; 2])> {
        let mut placed: Vec<(&Arc<Process>, u64)> = Vec::new();
        let mut views = [View::default(); 2];
        for (view, shown) in views.iter_mut().zip(shown) {
            let Some(shown) = shown else { continue };
            for (place, process) in [
                (&mut view.base, self.process),
                (&mut view.other_base, client),
            ] {
                let protection = match shown.may_write {
                    true => memory::READ_WRITE,
                    false => memory::READ_ONLY,
                };
                let attached = process.space.lock().attach_section(
                    None,
                    &shown.section,
                    shown.offset,
                    shown.size,
                    protection,
                    shown.may_write,
                    false,
                );
                match attached {
                    Ok((base, size)) => {
                        placed.push((process, base));
                        (*place, view.size) = (base, size);
                    }
                    Err(status) => {
                        for (process, base) in placed {
                            let _ = process.space.lock().release(base);
                        }
                        return Err(status);
                    }
                }
            }
            view.offset = shown.offset;
        }
        let turned = views.map(|view| View {
            base: view.other_base,
            other_base: view.base,
            ..view
        });
        Ok((views, turned))
    }

    fn exchange(&self, port: &Arc<Port>, place: u64) -> Result<Status> {
        let mut wanted: Exchange = self.read(place)?;
        let until = self.deadline(wanted.timeout)?;
        let has = |flag: u32| wanted.flags & flag != 0;
        let (is_new, is_alertable) = (has(Exchange::IS_NEW), has(Exchange::IS_ALERTABLE));
        let (goes_to, comes_to) = match is_new {
            true => (wanted.sent_attributes, wanted.received_attributes),
            false => (0, 0),
        };
        let mut answer = None;
        if wanted.sent != 0 {
            let header: Header = self.read(wanted.sent)?;
            if header.total as usize != header.data as usize + Header::SIZE {
                return Err(Status::INVALID_PARAMETER);
            }
            let data = self.bytes(wanted.sent + Header::SIZE as u64, header.data as usize)?;
            system::message(header.id, true);
            if wanted.flags & Exchange::REPLY != 0 {
                let sender = port.asked(header.id)?.sender();
                let target = sender.map(|sender| sender.options());
                let (carried, removes) = self.capture(Some(port), goes_to, target)?;
                port.answer(self.thread, header, data, carried, removes)?;
            } else if wanted.flags & Exchange::REQUEST != 0 {
                let header = Header {
                    kind: kind::REQUEST,
                    ..header
                };
                let target = port.other_options()?;
                let (carried, _) = self.capture(Some(port), goes_to, Some(target))?;
                answer = Some(port.ask(self.thread, header, data, carried, until)?);
            } else {
                let is_answered = wanted.flags & Exchange::ASYNC != 0;
                let header = Header {
                    kind: match is_answered {
                        true => kind::REQUEST,
                        false => kind::DATAGRAM,
                    },
                    ..header
                };
                let target = port.other_options()?;
                let (carried, _) = self.capture(Some(port), goes_to, Some(target))?;
                let id = port.send(self.thread, header, data, carried, is_answered)?;
                self.tell_number(port, goes_to, id)?;
            }
        }
        if answer.is_none() && wanted.flags & Exchange::RECEIVE != 0 {
            match port.receive(self.thread, wanted.room as usize, is_alertable, until) {
                Ok((message, context)) => {
                    wanted.context = context;
                    answer = Some(message);
                }
                Err((status, needed)) => {
                    wanted.room = needed as u32;
                    self.write(place, wanted)?;
                    return Ok(status);
                }
            }
        }
        if let Some(message) = answer {
            let size = message.header.total as usize;
            if size > wanted.room as usize {
                return Err(Status::BUFFER_TOO_SMALL);
            }
            system::message(message.header.id, false);
            let data_at = wanted.received + Header::SIZE as u64;
            self.process.space.lock().write(data_at, &message.data)?;
            let mut header = message.header;
            if is_new {
                let is_made = matches!(header.kind, kind::CANCELED | kind::PORT_CLOSED);
                let what = Delivery {
                    id: header.id,
                    callback: header.view as u32,
                    contexts: [wanted.context, message.context],
                    carried: &message.carried,
                    token: (!is_made).then_some(&*message.token),
                    may_leave: !message.is_answered() && !message.is_connection(),
                };
                if self.deliver(port, comes_to, &what)? {
                    header.kind |= kind::IS_HELD;
                }
            } else if message.carried.stays() {
                port.let_go(header.id);
            }
            self.write(wanted.received, header)?;
            wanted.room = size as u32;
            wanted.sequence = port.sequence();
            self.write(place, wanted)?;
        }
        Ok(Status::SUCCESS)
    }

    /// To be able to take back what has just been sent.
    fn tell_number(&self, port: &Port, attributes: u64, id: u32) -> Result {
        if attributes == 0 {
            return Ok(());
        }
        let room: u32 = self.read(attributes)?;
        let Some(start) = attribute::place(room, attribute::CONTEXT) else {
            return Ok(());
        };
        let place = attributes + start as u64;
        let mut context: attribute::Context = self.read(place)?;
        (context.id, context.sequence) = (id, port.sequence());
        self.write(place, context)
    }

    fn copy_piece(&self, port: &Port, place: u64) -> Result {
        const MOST: u64 = 16 << 20;
        let mut piece: Piece = self.read(place)?;
        let message = port.asked(piece.id)?;
        let (base, size) = piece_of(&message, piece.index).ok_or(Status::INVALID_PARAMETER)?;
        if piece.size > size || piece.size > MOST {
            return Err(Status::INVALID_PARAMETER);
        }
        let other = message.process.upgrade();
        let other = other.filter(|other| !other.is_finished());
        let other = other.ok_or(lpc::DISCONNECTED)?;
        let mut data = alloc::vec![0; piece.size as usize];
        let (source, from, target, to) = match piece.is_write {
            0 => (&other, base, self.process, piece.own),
            _ => (self.process, piece.own, &other, base),
        };
        source.space.lock().read(from, &mut data)?;
        target.space.lock().write(to, &data)?;
        piece.size = data.len() as u64;
        self.write(place + offset_of!(Piece, size) as u64, piece.size)
    }
}

/// `PORT_DATA_INFORMATION`: how many there are, and the address and the size of each one.
fn piece_of(message: &Message, index: u32) -> Option<(u64, u64)> {
    const ENTRY: usize = 16;
    let start = (message.header.pieces as usize).checked_sub(Header::SIZE)?;
    let list = message.data.get(start..)?;
    let count = u32::from_le_bytes(*list.first_chunk()?);
    if index >= count {
        return None;
    }
    let entry = list.get(8 + index as usize * ENTRY..)?;
    let base = u64::from_le_bytes(*entry.first_chunk()?);
    let size = u32::from_le_bytes(*entry.get(8..)?.first_chunk()?);
    Some((base, size as u64))
}

const _: () = assert!(size_of::<Header>() == 40);
