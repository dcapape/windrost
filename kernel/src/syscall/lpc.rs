//! What is asked of ports.

use super::*;
use crate::lpc::{self, LARGEST, Message, Port, Shown};
use comun::lpc::{Accept, Connect, Exchange, Header, Known, Piece, View, operation};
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
                let token = port()?.asked(place as u32)?.token;
                // It is for doing less than its process can, not more.
                let own = &self.process.token;
                let token = match own.escapes(&token) {
                    true => own.copy(token.level()),
                    false => token.copy(own.level()),
                };
                let old = self.thread.token.lock().replace(token);
                drop(old);
            }
            operation::DISCONNECT => port()?.close(),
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
                };
                self.write(place, known)?;
            }
            _ => return Err(Status::INVALID_PARAMETER),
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
        let mut handles = self.process.handles.lock();
        let object = handles.get_for(view.section, rights::section::READ)?;
        let Object::Section(section) = object else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        let (_, access) = handles.get_with(view.section)?;
        Ok(Some(Shown {
            section,
            offset: view.offset,
            size: view.size,
            may_write: access & rights::section::WRITE != 0,
        }))
    }

    /// The handle goes where the second argument says.
    fn connect_port(&self, place: u64) -> Result<Status> {
        let handle_at = self.arg(1)?;
        let mut wanted: Connect = self.read(place)?;
        self.write(handle_at, 0_u64)?;
        let name = names::resolve(&self.read_string(wanted.name)?, true)?;
        let name = security::own_name(name);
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
        let until = self.deadline(wanted.timeout)?;
        let (result, answer) = listener.connect(self.thread, data, shown, until);
        if let Some(answer) = answer {
            let size = answer.data.len().min(wanted.room as usize);
            self.process
                .space
                .lock()
                .write(wanted.data, &answer.data[..size])?;
            wanted.size = answer.data.len() as u32;
            wanted.largest = answer.largest;
            [wanted.view, wanted.other_view] = answer.views;
        } else {
            wanted.size = 0;
        }
        self.write(place, wanted)?;
        let client = result?;
        client.context.store(wanted.context, Relaxed);
        self.insert(handle_at, Object::Extra(client), 0)?;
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
        let (context, largest) = (wanted.context, wanted.largest);
        let port = connection.accept(&listener, context, data, for_client, largest);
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
        let mut answer = None;
        if wanted.sent != 0 {
            let header: Header = self.read(wanted.sent)?;
            if header.total as usize != header.data as usize + Header::SIZE {
                return Err(Status::INVALID_PARAMETER);
            }
            let data = self.bytes(wanted.sent + Header::SIZE as u64, header.data as usize)?;
            system::message(header.id, true);
            if wanted.flags & Exchange::REPLY != 0 {
                port.answer(self.thread, header, data)?;
            } else if wanted.flags & Exchange::REQUEST != 0 {
                let header = Header {
                    kind: comun::lpc::kind::REQUEST,
                    ..header
                };
                answer = Some(port.ask(self.thread, header, data, until)?);
            } else {
                let is_answered = wanted.flags & Exchange::ASYNC != 0;
                let header = Header {
                    kind: match is_answered {
                        true => comun::lpc::kind::REQUEST,
                        false => comun::lpc::kind::DATAGRAM,
                    },
                    ..header
                };
                port.send(self.thread, header, data, is_answered)?;
            }
        }
        if answer.is_none() && wanted.flags & Exchange::RECEIVE != 0 {
            match port.receive(self.thread, wanted.room as usize, until) {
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
            self.write(wanted.received, message.header)?;
            let data_at = wanted.received + Header::SIZE as u64;
            self.process.space.lock().write(data_at, &message.data)?;
            wanted.room = size as u32;
            wanted.sequence = port.sequence();
            self.write(place, wanted)?;
        }
        Ok(Status::SUCCESS)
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
