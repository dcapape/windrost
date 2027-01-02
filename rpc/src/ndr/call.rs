//! All the arguments of a function, which the description of each procedure lists (`-Oicf`).

use super::*;
use core::alloc::Layout;

/// What is said of each argument (`PARAM_ATTRIBUTES`).
pub mod attribute {
    pub const MUST_FREE: u16 = 2;
    pub const PIPE: u16 = 4;
    pub const IN: u16 = 8;
    pub const OUT: u16 = 0x10;
    pub const RETURN: u16 = 0x20;
    pub const BASE: u16 = 0x40;
    pub const BY_VALUE: u16 = 0x80;
    pub const SIMPLE_REFERENCE: u16 = 0x100;
    pub const DONT_FREE: u16 = 0x200;
    pub const IGNORED: u16 = 0x800;
}

/// The description of a procedure.
pub struct Procedure {
    /// Zero, or which one is used if no argument says it.
    pub implicit_handle: u8,
    pub flags: u8,
    pub rpc_flags: u32,
    pub number: u16,
    /// Of all the arguments, and of what it returns.
    pub stack: usize,
    /// How the argument that says who to call is, when there is one.
    pub handle: Option<*const u8>,
    pub more_flags: u8,
    pub extensions: u8,
    parameters: *const u8,
    pub count: u8,
}

impl Procedure {
    /// It belongs to an object.
    pub const OBJECT: u8 = 4;
    const RPC_FLAGS: u8 = 8;
    pub const FAULTS: u8 = 0x20;
    pub const RETURNS: u8 = 4;
    pub const PIPES: u8 = 8;
    pub const ASYNC: u8 = 0x40;
    const EXTENDED: u8 = 0x20;

    pub unsafe fn read(format: *const u8) -> Result<Self> {
        let (implicit_handle, flags) = (*format, *format.add(1));
        let mut at = 2;
        let mut rpc_flags = 0;
        if flags & Self::RPC_FLAGS != 0 {
            rpc_flags = number(format, at);
            at += 4;
        }
        let (number_of, stack): (u16, u16) = (number(format, at), number(format, at + 2));
        at += 4;
        let mut handle = None;
        if implicit_handle == 0 {
            let described = format.add(at);
            at += match *described {
                fc::BIND_PRIMITIVE => 4,
                fc::BIND_GENERIC | fc::BIND_CONTEXT => 6,
                // That of an object is not described.
                _ => 0,
            };
            handle = matches!(
                *described,
                fc::BIND_PRIMITIVE | fc::BIND_GENERIC | fc::BIND_CONTEXT
            )
            .then_some(described);
        }
        // Two numbers go before: what the arguments of a fixed size take.
        let (more_flags, count) = (*format.add(at + 4), *format.add(at + 5));
        at += 6;
        let mut extensions = 0;
        if more_flags & Self::EXTENDED != 0 {
            extensions = *format.add(at + 1);
            at += usize::from(*format.add(at));
        }
        Ok(Self {
            implicit_handle,
            flags,
            rpc_flags,
            number: number_of,
            stack: stack.into(),
            handle,
            more_flags,
            extensions,
            parameters: format.add(at),
            count,
        })
    }

    pub fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    /// What the function returns takes this, in memory, or zero if it returns nothing.
    pub unsafe fn returned(&self) -> usize {
        for at in 0..self.count {
            let format = self.parameters.add(6 * usize::from(at));
            if number::<u16>(format, 0) & attribute::RETURN != 0 {
                return match number::<u16>(format, 0) & attribute::BASE {
                    0 => 8,
                    _ => base(*format.add(4)).map_or(0, |one| one.1),
                };
            }
        }
        0
    }

    unsafe fn parameter(&self, at: u8, types: *const u8) -> Parameter {
        let format = self.parameters.add(6 * usize::from(at));
        let attributes: u16 = number(format, 0);
        Parameter {
            attributes,
            offset: number::<u16>(format, 2).into(),
            kind: match attributes & attribute::BASE {
                0 => Type::Complex(types.add(number::<u16>(format, 4).into())),
                _ => Type::Base(*format.add(4)),
            },
        }
    }
}

struct Parameter {
    attributes: u16,
    offset: usize,
    kind: Type,
}

/// How a complex argument is in its place of the stack.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// It is there.
    Here,
    /// There is where it is.
    There,
    /// There is a reference, which the message does not say.
    Reference,
    Context,
}

impl Parameter {
    fn is(&self, flag: u16) -> bool {
        self.attributes & flag != 0
    }

    unsafe fn place(&self, stub: &Stub) -> Result<Place> {
        let is_reference = self.is(attribute::SIMPLE_REFERENCE);
        Ok(match self.kind {
            Type::Complex(format) => match *format {
                fc::BIND_CONTEXT => Place::Context,
                _ if is_reference => Place::There,
                fc::RP => Place::Reference,
                code if is_pointer(code) => Place::Here,
                fc::INTERFACE | fc::RANGE => Place::Here,
                // What does not fit in a register goes by its address.
                _ if self.is(attribute::BY_VALUE) => match stub.size(format)? {
                    1 | 2 | 4 | 8 => Place::Here,
                    _ => Place::There,
                },
                _ => Place::There,
            },
            _ if is_reference => Place::There,
            _ => Place::Here,
        })
    }
}

/// How the argument of a handle that a server keeps is.
mod context {
    pub const BY_POINTER: u8 = 0x80;
    pub const MAY_BE_NULL: u8 = 1;
}

/// The memory that only lasts as long as the call, with zeros.
#[derive(Default)]
pub struct Arena(Vec<(*mut u8, Layout)>);

impl Arena {
    pub fn give(&mut self, size: usize) -> Result<*mut u8> {
        const MOST: usize = i32::MAX as usize;
        const ALIGNMENT: usize = 16;
        if size > MOST {
            return Err(error::BAD_STUB_DATA);
        }
        let layout = Layout::from_size_align(size.max(1), ALIGNMENT);
        let layout = layout.map_err(|_| error::BAD_STUB_DATA)?;
        // SAFETY: the size is not zero.
        let block = unsafe { alloc::alloc::alloc_zeroed(layout) };
        if block.is_null() {
            return Err(error::OUT_OF_MEMORY);
        }
        self.0.push((block, layout));
        Ok(block)
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        for (block, layout) in self.0.drain(..) {
            // SAFETY: it comes from above, with that layout.
            unsafe { alloc::alloc::dealloc(block, layout) };
        }
    }
}

/// The arguments that go to the server. `floats_are_double` is for what comes from a function of
/// variable arguments, where C turns them into the larger ones.
pub unsafe fn client_write(
    stub: &mut Stub,
    procedure: &Procedure,
    floats_are_double: bool,
) -> Result {
    let (stack, types) = (stub.message.stack, stub.description.types);
    for at in 0..procedure.count {
        let one = procedure.parameter(at, types);
        let slot = stack.add(one.offset);
        if one.is(attribute::PIPE) {
            return Err(error::CANNOT_SUPPORT);
        }
        // What only comes back has no value yet, and the program may not have set it to zero.
        if !one.is(attribute::IN) || one.is(attribute::RETURN) {
            if one.is(attribute::OUT) && !one.is(attribute::RETURN) {
                clear(stub, procedure, &one, slot)?;
            }
            continue;
        }
        if one.is(attribute::IGNORED) {
            let value: u64 = number(slot, 0);
            let id = u64::from(value != 0);
            stub.write_base(fc::ULONG, (&raw const id).cast())?;
            continue;
        }
        write_one(stub, &one, slot, floats_are_double)?;
    }
    Ok(())
}

unsafe fn clear(stub: &Stub, procedure: &Procedure, one: &Parameter, slot: *mut u8) -> Result {
    let target: *mut u8 = number(slot, 0);
    if target.is_null() {
        // The ones that are not references can be.
        return Ok(());
    }
    // Outside COM, what is already there is used.
    if !procedure.has(Procedure::OBJECT) {
        return Ok(());
    }
    let size = match (one.place(stub)?, one.kind) {
        (Place::There, Type::Complex(format)) => stub.size(format)?,
        (Place::Reference, Type::Complex(format)) => match pointee(format)? {
            Type::Complex(format) => stub.size(format)?,
            Type::Base(code) => base(code).map_or(0, |one| one.1),
            Type::Empty => 0,
        },
        _ => 0,
    };
    target.write_bytes(0, size);
    Ok(())
}

unsafe fn write_one(
    stub: &mut Stub,
    one: &Parameter,
    slot: *mut u8,
    floats_are_double: bool,
) -> Result {
    let place = one.place(stub)?;
    let target: *mut u8 = match place {
        Place::There => number(slot, 0),
        _ => slot,
    };
    if target.is_null() {
        return Err(error::NULL_REFERENCE);
    }
    match (place, one.kind) {
        (Place::Here, Type::Base(fc::FLOAT)) if floats_are_double => {
            let small = number::<f64>(slot, 0) as f32;
            stub.write_base(fc::FLOAT, (&raw const small).cast())
        }
        (_, Type::Base(code)) => stub.write_base(code, target),
        (Place::Reference, Type::Complex(format)) => stub.write_reference(format, slot),
        (Place::Context, Type::Complex(format)) => {
            let mut handle: u64 = number(slot, 0);
            if *format.add(1) & context::BY_POINTER != 0 {
                if handle == 0 {
                    return Err(error::NULL_REFERENCE);
                }
                handle = number(handle as *const u8, 0);
            }
            let wire = stub.hooks.client_context(handle)?;
            stub.write_context(&wire);
            Ok(())
        }
        (_, Type::Complex(format)) => stub.write(format, target),
        (_, Type::Empty) => Ok(()),
    }
}

/// What the server has answered, in the places that the arguments say, and what it returns in
/// `returned`.
pub unsafe fn client_read(
    stub: &mut Stub,
    procedure: &Procedure,
    answer: Vec<u8>,
    returned: *mut u64,
) -> Result {
    let (stack, types) = (stub.message.stack, stub.description.types);
    stub.data = answer;
    stub.at = 0;
    stub.full.clear();
    for at in 0..procedure.count {
        let one = procedure.parameter(at, types);
        if !one.is(attribute::OUT | attribute::RETURN) {
            continue;
        }
        let slot = match one.is(attribute::RETURN) {
            true => returned.cast(),
            false => stack.add(one.offset),
        };
        let place = one.place(stub)?;
        let target: *mut u8 = match place {
            Place::There => number(slot, 0),
            _ => slot,
        };
        if target.is_null() {
            return Err(error::NULL_REFERENCE);
        }
        match (place, one.kind) {
            (_, Type::Base(code)) => stub.read_base(code, target)?,
            (Place::Reference, Type::Complex(format)) => {
                if number::<u64>(slot, 0) == 0 && !one.is(attribute::RETURN) {
                    return Err(error::NULL_REFERENCE);
                }
                stub.read_reference(format, slot)?;
            }
            (Place::Context, Type::Complex(_)) => {
                let wire = stub.read_context()?;
                let place = match one.is(attribute::RETURN) {
                    true => slot,
                    false => number(slot, 0),
                };
                if place.is_null() {
                    return Err(error::NULL_REFERENCE);
                }
                stub.hooks.update_client_context(place.cast(), &wire)?;
            }
            (_, Type::Complex(format)) => stub.read(format, target)?,
            (_, Type::Empty) => {}
        }
    }
    stub.verify()
}

/// Attends a call: reads its arguments, calls the function with them and writes what it leaves. The
/// answer is left in `stub.data`. `invoke` gets the arguments and the size of them all, and gives
/// what the function returns, as an integer and as a number with decimals.
pub unsafe fn server(
    stub: &mut Stub,
    procedure: &Procedure,
    request: Vec<u8>,
    invoke: &mut dyn FnMut(&mut [u64]) -> Result<[u64; 2]>,
) -> Result {
    // One more, in case the description forgets what is returned.
    let mut arguments = alloc::vec![0u64; procedure.stack / 8 + 4];
    stub.message.stack = arguments.as_mut_ptr().cast();
    stub.data = request;
    stub.at = 0;
    let mut arena = Arena::default();
    let mut kept = Vec::new();
    if let Err(error) = server_read(stub, procedure, &mut arena, &mut kept) {
        // What is halfway cannot be gone over.
        stub.free_allocated();
        return Err(error);
    }
    stub.allocated.clear();
    stub.pending.clear();
    let count = procedure.stack.div_ceil(8);
    let result = match invoke(&mut arguments[..count.max(4)]) {
        Ok(returned) => {
            stub.data = Vec::new();
            stub.full.clear();
            stub.depth = 0;
            server_write(stub, procedure, returned, &kept)
        }
        Err(error) => Err(error),
    };
    stub.full.clear();
    stub.depth = 0;
    server_free(stub, procedure);
    result
}

type Kept = Vec<(u8, *mut u64)>;

unsafe fn server_read(
    stub: &mut Stub,
    procedure: &Procedure,
    arena: &mut Arena,
    kept: &mut Kept,
) -> Result {
    let (stack, types) = (stub.message.stack, stub.description.types);
    for at in 0..procedure.count {
        let one = procedure.parameter(at, types);
        let slot = stack.add(one.offset);
        if one.is(attribute::PIPE) {
            return Err(error::CANNOT_SUPPORT);
        }
        if !one.is(attribute::IN) || one.is(attribute::RETURN) {
            continue;
        }
        if one.is(attribute::IGNORED) {
            stub.read_base(fc::IGNORE, slot)?;
            continue;
        }
        let place = one.place(stub)?;
        match (place, one.kind) {
            (Place::Here, Type::Base(code)) => stub.read_base(code, slot)?,
            (_, Type::Base(code)) => {
                let target = arena.give(8)?;
                slot.cast::<*mut u8>().write(target);
                stub.read_base(code, target)?;
            }
            (Place::Reference, Type::Complex(format)) => {
                if *format.add(1) & pointer::ON_STACK != 0 {
                    let size = match pointee(format)? {
                        Type::Complex(format) => stub.measure(format)?,
                        _ => 8,
                    };
                    slot.cast::<*mut u8>().write(arena.give(size)?);
                    stub.reuses = true;
                    // Only that one: what is inside has zeros.
                    stub.read_reference(format, slot)?;
                    stub.reuses = false;
                } else {
                    stub.read_reference(format, slot)?;
                }
            }
            (Place::Context, Type::Complex(format)) => {
                let wire = stub.read_context()?;
                let flags = *format.add(1);
                let is_null = wire == [0; 20];
                if is_null && flags & (context::BY_POINTER | context::MAY_BE_NULL) == 0 {
                    return Err(error::NULL_REFERENCE);
                }
                set_context(stub, format, slot, &wire, at, kept)?;
            }
            (Place::There, Type::Complex(format)) => {
                let target = arena.give(stub.measure(format)?)?;
                slot.cast::<*mut u8>().write(target);
                stub.read(format, target)?;
            }
            (Place::Here, Type::Complex(format)) => stub.read(format, slot)?,
            (_, Type::Empty) => {}
        }
    }
    stub.verify()?;
    // Now that the sizes are known, room for what only goes back.
    for at in 0..procedure.count {
        let one = procedure.parameter(at, types);
        if one.is(attribute::IN | attribute::RETURN) || !one.is(attribute::OUT) {
            continue;
        }
        let slot = stack.add(one.offset);
        let place = one.place(stub)?;
        match (place, one.kind) {
            (Place::Context, Type::Complex(format)) => {
                set_context(stub, format, slot, &[0; 20], at, kept)?;
            }
            (_, kind) => {
                let kind = match (place, kind) {
                    (Place::Reference, Type::Complex(format)) => pointee(format)?,
                    _ => kind,
                };
                let size = stub.room(kind)?;
                let target = match (place, one.kind) {
                    // It will be freed as what the program itself allocates.
                    (Place::Reference, Type::Complex(format))
                        if *format.add(1) & pointer::ON_STACK == 0 =>
                    {
                        let allocate = stub.message.allocate.ok_or(error::CANNOT_SUPPORT)?;
                        let block = allocate(size.max(1));
                        if block.is_null() {
                            return Err(error::OUT_OF_MEMORY);
                        }
                        block.write_bytes(0, size);
                        stub.allocated.push(block);
                        block
                    }
                    _ => arena.give(size)?,
                };
                slot.cast::<*mut u8>().write(target);
            }
        }
    }
    Ok(())
}

unsafe fn set_context(
    stub: &mut Stub,
    format: *const u8,
    slot: *mut u8,
    wire: &[u8; 20],
    at: u8,
    kept: &mut Kept,
) -> Result {
    let index: usize = (*format.add(2)).into();
    let rundown = match stub.description.rundown.is_null() {
        true => 0,
        false => *stub.description.rundown.add(index),
    };
    let place = stub.hooks.server_context(wire, rundown)?;
    kept.push((at, place));
    let value = match *format.add(1) & context::BY_POINTER {
        0 => *place,
        _ => place as u64,
    };
    slot.cast::<u64>().write(value);
    Ok(())
}

unsafe fn server_write(
    stub: &mut Stub,
    procedure: &Procedure,
    returned: [u64; 2],
    kept: &Kept,
) -> Result {
    let (stack, types) = (stub.message.stack, stub.description.types);
    for at in 0..procedure.count {
        let one = procedure.parameter(at, types);
        let is_return = one.is(attribute::RETURN);
        if !is_return && !one.is(attribute::OUT) {
            continue;
        }
        let mut value = match one.kind {
            Type::Base(fc::FLOAT | fc::DOUBLE) => returned[1],
            _ => returned[0],
        };
        let slot = match is_return {
            true => (&raw mut value).cast(),
            false => stack.add(one.offset),
        };
        if one.place(stub)? == Place::Context {
            let place = match kept.iter().find(|one| one.0 == at) {
                Some((_, place)) => *place,
                None => {
                    let Type::Complex(format) = one.kind else {
                        return Err(error::CANNOT_SUPPORT);
                    };
                    let mut own = Vec::new();
                    set_context(
                        stub,
                        format,
                        [0u64].as_mut_ptr().cast(),
                        &[0; 20],
                        at,
                        &mut own,
                    )?;
                    *own[0].1 = value;
                    own[0].1
                }
            };
            let wire = stub.hooks.keep_server_context(place);
            stub.write_context(&wire);
            continue;
        }
        write_one(stub, &one, slot, false)?;
    }
    Ok(())
}

unsafe fn server_free(stub: &mut Stub, procedure: &Procedure) {
    let (stack, types) = (stub.message.stack, stub.description.types);
    for at in 0..procedure.count {
        let one = procedure.parameter(at, types);
        if one.is(attribute::RETURN) || one.is(attribute::DONT_FREE) {
            continue;
        }
        let Type::Complex(format) = one.kind else {
            continue;
        };
        let slot = stack.add(one.offset);
        match one.place(stub) {
            Ok(Place::There) => stub.free(format, number(slot, 0)),
            Ok(Place::Here | Place::Reference) => stub.free(format, slot),
            _ => {}
        }
    }
}

impl Stub<'_> {
    fn write_context(&mut self, wire: &[u8; 20]) {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        self.data.extend(wire);
    }

    fn read_context(&mut self) -> Result<[u8; 20]> {
        self.at = self.at.next_multiple_of(4);
        let found = self.data.get(self.at..self.at + 20);
        let wire = found.and_then(|bytes| bytes.try_into().ok());
        self.at += 20;
        wire.ok_or(error::BAD_STUB_DATA)
    }

    /// What has to be there for the function to fill.
    unsafe fn room(&mut self, kind: Type) -> Result<usize> {
        let format = match kind {
            Type::Empty => return Ok(0),
            Type::Base(_) => return Ok(8),
            Type::Complex(format) => format,
        };
        let (described, element) = match *format {
            fc::C_CSTRING | fc::C_WSTRING => match *format.add(1) {
                fc::STRING_SIZED => (format.add(2), width(*format)),
                // Nobody has said how much fits.
                _ => return Err(error::CANNOT_SUPPORT),
            },
            fc::CARRAY..=fc::BOGUS_ARRAY => {
                let array = self.array(format)?;
                match array.conformance {
                    Some(described) => (described, array.element),
                    None => return self.size(format),
                }
            }
            _ => return self.size(format),
        };
        let count = self.correlate(described, core::ptr::null())?;
        let size = usize::try_from(count).ok();
        size.and_then(|count| count.checked_mul(element))
            .ok_or(error::INVALID_BOUND)
    }
}
