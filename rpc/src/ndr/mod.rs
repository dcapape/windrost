//! The format of the arguments of a call (NDR 2.0, chapter 14 of C706), read from the tables that
//! MIDL leaves in each program: «RPC NDR Format Strings» in the documentation of Microsoft.
//!
//! Everything here works with the memory of a C program, described by those tables. That they say the
//! truth is up to whoever calls; what comes in a message, on the other hand, is never trusted.

#![allow(unsafe_op_in_unsafe_fn)]
// The only requirement of all of them: that the tables and the memory are of the program, and match.
#![allow(clippy::missing_safety_doc)]

mod call;
mod free;
mod read;
#[cfg(test)]
mod tests;
mod write;

pub use call::{Arena, Procedure, attribute, client_read, client_write, server};

use crate::{Result, error};
use alloc::vec::Vec;

/// The names of the format characters (`FC_*`).
pub mod fc {
    pub const BYTE: u8 = 0x01;
    pub const USMALL: u8 = 0x04;
    pub const WCHAR: u8 = 0x05;
    pub const SHORT: u8 = 0x06;
    pub const USHORT: u8 = 0x07;
    pub const LONG: u8 = 0x08;
    pub const ULONG: u8 = 0x09;
    pub const FLOAT: u8 = 0x0A;
    pub const HYPER: u8 = 0x0B;
    pub const DOUBLE: u8 = 0x0C;
    pub const ENUM16: u8 = 0x0D;
    pub const ENUM32: u8 = 0x0E;
    pub const IGNORE: u8 = 0x0F;
    pub const ERROR_STATUS: u8 = 0x10;
    pub const RP: u8 = 0x11;
    pub const UP: u8 = 0x12;
    pub const OP: u8 = 0x13;
    pub const FP: u8 = 0x14;
    pub const STRUCT: u8 = 0x15;
    pub const CSTRUCT: u8 = 0x17;
    pub const CVSTRUCT: u8 = 0x19;
    pub const BOGUS_STRUCT: u8 = 0x1A;
    pub const CARRAY: u8 = 0x1B;
    pub const CVARRAY: u8 = 0x1C;
    pub const SMFARRAY: u8 = 0x1D;
    pub const LGFARRAY: u8 = 0x1E;
    pub const SMVARRAY: u8 = 0x1F;
    pub const LGVARRAY: u8 = 0x20;
    pub const BOGUS_ARRAY: u8 = 0x21;
    pub const C_CSTRING: u8 = 0x22;
    pub const C_WSTRING: u8 = 0x25;
    pub const CSTRING: u8 = 0x26;
    pub const WSTRING: u8 = 0x29;
    pub const ENCAPSULATED_UNION: u8 = 0x2A;
    pub const UNION: u8 = 0x2B;
    pub const BYTE_COUNT_POINTER: u8 = 0x2C;
    pub const TRANSMIT_AS: u8 = 0x2D;
    pub const REPRESENT_AS: u8 = 0x2E;
    pub const INTERFACE: u8 = 0x2F;
    pub const BIND_CONTEXT: u8 = 0x30;
    pub const BIND_GENERIC: u8 = 0x31;
    pub const BIND_PRIMITIVE: u8 = 0x32;
    pub const AUTO_HANDLE: u8 = 0x33;
    pub const CALLBACK_HANDLE: u8 = 0x34;
    pub const POINTER: u8 = 0x36;
    pub const ALIGN_2: u8 = 0x37;
    pub const ALIGN_8: u8 = 0x39;
    pub const PAD_1: u8 = 0x3D;
    pub const PAD_7: u8 = 0x43;
    pub const STRING_SIZED: u8 = 0x44;
    pub const EMBEDDED: u8 = 0x4C;
    pub const DEREFERENCE: u8 = 0x54;
    pub const HALF: u8 = 0x55;
    pub const DOUBLED: u8 = 0x56;
    pub const ADD_1: u8 = 0x57;
    pub const SUBTRACT_1: u8 = 0x58;
    pub const CALLBACK: u8 = 0x59;
    pub const CONSTANT_IID: u8 = 0x5A;
    pub const END: u8 = 0x5B;
    pub const PAD: u8 = 0x5C;
    pub const HARD_STRUCT: u8 = 0xB1;
    pub const USER_MARSHAL: u8 = 0xB4;
    pub const RANGE: u8 = 0xB7;
    pub const INT3264: u8 = 0xB8;
    pub const UINT3264: u8 = 0xB9;
}

/// What the second byte of a pointer says.
pub mod pointer {
    pub const DONT_FREE: u8 = 2;
    pub const ON_STACK: u8 = 4;
    pub const SIMPLE: u8 = 8;
}

/// `MIDL_STUB_MESSAGE`. The code of the programs reads and writes some of it, so its shape is that of
/// Windows; what has no name here is not used by anybody else.
#[repr(C)]
pub struct Message {
    pub rpc: *mut u8,
    pub buffer: [*mut u8; 4],
    pub buffer_length: u32,
    pub memory_size: u32,
    /// The structure that is being looked at.
    pub memory: *mut u8,
    pub is_client: u8,
    _flags: [u8; 7],
    _nodes: [u64; 4],
    _marks: u64,
    pub max_count: u64,
    pub offset: u32,
    pub actual_count: u32,
    pub allocate: Option<Allocate>,
    pub free: Option<Free>,
    /// Where the arguments are.
    pub stack: *mut u8,
    pub presented: *mut u8,
    pub transmitted: *mut u8,
    pub handle: u64,
    pub description: *const Description,
    _full: [u64; 2],
    _bits: u32,
    pub destination: u32,
    pub destination_context: u64,
    _contexts: [u64; 2],
    pub channel: u64,
    _rest: [u64; 21],
}

const _: () = assert!(size_of::<Message>() == 0x190);
const _: () = assert!(core::mem::offset_of!(Message, stack) == 0x88);
const _: () = assert!(core::mem::offset_of!(Message, max_count) == 0x68);
const _: () = assert!(core::mem::offset_of!(Message, description) == 0xA8);
const _: () = assert!(core::mem::offset_of!(Message, destination) == 0xC4);
const _: () = assert!(core::mem::offset_of!(Message, channel) == 0xE0);

pub type Allocate = unsafe extern "system" fn(usize) -> *mut u8;
pub type Free = unsafe extern "system" fn(*mut u8);
type Evaluate = unsafe extern "system" fn(*mut Message);
type Xmit = unsafe extern "system" fn(*mut Message);

/// The four functions of a type that the program writes itself.
#[repr(C)]
pub struct UserFunctions {
    pub size: unsafe extern "system" fn(*mut u32, u32, *mut u8) -> u32,
    pub write: unsafe extern "system" fn(*mut u32, *mut u8, *mut u8) -> *mut u8,
    pub read: unsafe extern "system" fn(*mut u32, *mut u8, *mut u8) -> *mut u8,
    pub free: unsafe extern "system" fn(*mut u32, *mut u8),
}

/// And those of one that travels as another one.
#[repr(C)]
pub struct XmitFunctions {
    pub to_transmitted: Xmit,
    pub from_transmitted: Xmit,
    pub free_transmitted: Xmit,
    pub free_presented: Xmit,
}

/// `USER_MARSHAL_CB`: what those functions get, seen from its first field.
#[repr(C)]
pub struct UserCall {
    pub flags: u32,
    pub message: *mut Message,
    reserved: *const u8,
    signature: u32,
    kind: u32,
    format: *const u8,
    types: *const u8,
}

/// `MIDL_STUB_DESC`
#[repr(C)]
pub struct Description {
    pub interface: *const u8,
    pub allocate: Option<Allocate>,
    pub free: Option<Free>,
    pub implicit: *mut u64,
    pub rundown: *const u64,
    pub generic: *const u8,
    pub expressions: *const Option<Evaluate>,
    pub xmit: *const XmitFunctions,
    pub types: *const u8,
    pub checks_bounds: i32,
    pub version: u32,
    pub malloc_free: *const u8,
    pub midl: i32,
    pub faults: *const [i16; 2],
    pub user: *const UserFunctions,
    pub notify: *const u8,
    pub flags: u64,
    pub sets: *const u8,
    pub proxies: *const u8,
    pub expression_info: *const u8,
}

const _: () = assert!(size_of::<Description>() == 0x98);

/// What is not only format: COM objects, and what a server keeps for its clients.
pub trait Hooks {
    fn write_interface(&self, object: u64, id: &[u8; 16]) -> Result<Vec<u8>>;
    fn read_interface(&self, data: &[u8], id: &[u8; 16]) -> Result<u64>;
    fn release_interface(&self, object: u64);

    /// What is sent of one that the client has, which may be null.
    fn client_context(&self, handle: u64) -> Result<[u8; 20]>;
    /// What the server says, for the handle that is there.
    unsafe fn update_client_context(&self, place: *mut u64, wire: &[u8; 20]) -> Result;
    /// The place where the server keeps what it has of a client. All zeros asks for a new one.
    fn server_context(&self, wire: &[u8; 20], rundown: u64) -> Result<*mut u64>;
    /// The call has ended: what is told to the client of it.
    fn keep_server_context(&self, place: *mut u64) -> [u8; 20];
}

pub unsafe fn number<T: Copy>(at: *const u8, offset: usize) -> T {
    at.add(offset).cast::<T>().read_unaligned()
}

/// The format that a number of two bytes says, counting from itself. Zero is none.
unsafe fn follow(at: *const u8, offset: usize) -> Option<*const u8> {
    let distance: i16 = number(at, offset);
    (distance != 0).then(|| at.add(offset).offset(distance.into()))
}

fn is_pointer(code: u8) -> bool {
    (fc::RP..=fc::FP).contains(&code)
}

/// Size in the message, which is also how it is aligned, and in memory.
fn base(code: u8) -> Option<(usize, usize)> {
    Some(match code {
        fc::BYTE..=fc::USMALL => (1, 1),
        fc::WCHAR..=fc::USHORT => (2, 2),
        fc::ENUM16 => (2, 4),
        fc::LONG | fc::ULONG | fc::FLOAT | fc::ENUM32 | fc::ERROR_STATUS => (4, 4),
        fc::HYPER | fc::DOUBLE => (8, 8),
        fc::INT3264 | fc::UINT3264 | fc::IGNORE => (4, 8),
        _ => return None,
    })
}

/// A pointee, or what is in one of the cases of a union.
#[derive(Clone, Copy)]
enum Type {
    Empty,
    Base(u8),
    Complex(*const u8),
}

/// What a pointer points to.
unsafe fn pointee(format: *const u8) -> Result<Type> {
    if *format.add(1) & pointer::SIMPLE == 0 {
        let to = follow(format, 2).ok_or(error::CANNOT_SUPPORT)?;
        return Ok(match base(*to) {
            Some(_) => Type::Base(*to),
            None => Type::Complex(to),
        });
    }
    match *format.add(2) {
        code if base(code).is_some() => Ok(Type::Base(code)),
        // Without a size, they are only their two bytes.
        fc::C_CSTRING | fc::C_WSTRING => Ok(Type::Complex(format.add(2))),
        _ => Err(error::CANNOT_SUPPORT),
    }
}

/// The parts of a description of an array.
struct Array {
    align: u8,
    /// Without a description that says it.
    count: usize,
    element: usize,
    conformance: Option<*const u8>,
    variance: Option<*const u8>,
    /// What each element has, if it cannot be copied as it is.
    layout: Option<*const u8>,
}

/// What can be said of a member of a structure, or of an element.
#[derive(Clone, Copy)]
enum Member {
    Base(u8),
    /// Its format is the next one of the list of pointers.
    Pointer,
    Inline(*const u8),
    Embedded(*const u8),
}

/// Something that came in the message and has to agree with another argument.
struct Check {
    format: *const u8,
    object: *const u8,
    memory: *mut u8,
    value: u64,
}

/// What a call needs to go over its arguments.
pub struct Stub<'a> {
    pub message: Message,
    description: &'a Description,
    hooks: &'a dyn Hooks,
    /// How much a description of a size takes.
    correlation: usize,
    /// Each one with its number, the first is 1.
    full: Vec<(u32, *mut u8)>,
    /// What is written, or what there is to read and up to where it has been read.
    pub data: Vec<u8>,
    at: usize,
    written: Vec<write::Deferred>,
    pending: Vec<read::Deferred>,
    checks: Vec<Check>,
    allocated: Vec<*mut u8>,
    /// Whether what a pointer already points to is used: the client's.
    reuses: bool,
    depth: u32,
}

/// So that nobody finishes the stack with types that have themselves inside.
const DEEPEST: u32 = 400;

impl<'a> Stub<'a> {
    /// `extensions` are the flags that come with the description of the function.
    pub fn new(
        description: &'a Description,
        hooks: &'a dyn Hooks,
        stack: *mut u8,
        extensions: u8,
        is_client: bool,
    ) -> Self {
        const NEW_CORRELATION: u8 = 1;
        const WITH_RANGE: u8 = 0x40;
        // SAFETY: it only has numbers and pointers that may be null.
        let mut message: Message = unsafe { core::mem::zeroed() };
        message.stack = stack;
        message.description = description;
        message.allocate = description.allocate;
        message.free = description.free;
        message.is_client = is_client.into();
        Self {
            message,
            description,
            hooks,
            correlation: match extensions & (NEW_CORRELATION | WITH_RANGE) {
                0 => 4,
                NEW_CORRELATION => 6,
                _ => 16,
            },
            full: Vec::new(),
            data: Vec::new(),
            at: 0,
            written: Vec::new(),
            pending: Vec::new(),
            checks: Vec::new(),
            allocated: Vec::new(),
            reuses: is_client,
            depth: 0,
        }
    }

    /// Goes into something that may have itself inside.
    fn deeper(&mut self) -> Result {
        self.depth += 1;
        match self.depth > DEEPEST {
            true => Err(error::BAD_STUB_DATA),
            false => Ok(()),
        }
    }

    unsafe fn array(&self, format: *const u8) -> Result<Array> {
        let size = self.correlation;
        let described = |offset: usize| {
            let at = format.add(offset);
            (number::<u32>(at, 0) != u32::MAX).then_some(at)
        };
        let mut array = Array {
            align: *format.add(1),
            count: 1,
            element: 0,
            conformance: None,
            variance: None,
            layout: None,
        };
        match *format {
            fc::SMFARRAY => array.element = number::<u16>(format, 2).into(),
            fc::LGFARRAY => array.element = number::<u32>(format, 2) as usize,
            fc::CARRAY | fc::CVARRAY => {
                array.element = number::<u16>(format, 2).into();
                array.conformance = described(4);
                if *format == fc::CVARRAY {
                    array.variance = described(4 + size);
                }
            }
            fc::SMVARRAY => {
                array.count = number::<u16>(format, 4).into();
                array.element = number::<u16>(format, 6).into();
                array.variance = described(8);
            }
            fc::LGVARRAY => {
                array.count = number::<u32>(format, 6) as usize;
                array.element = number::<u16>(format, 10).into();
                array.variance = described(12);
            }
            fc::BOGUS_ARRAY => {
                let layout = format.add(4 + 2 * size);
                array.count = number::<u16>(format, 2).into();
                array.conformance = described(4);
                array.variance = described(4 + size);
                array.element = self.layout(layout, |_, _| Ok(()))?;
                array.layout = Some(layout);
            }
            _ => return Err(error::CANNOT_SUPPORT),
        }
        Ok(array)
    }

    /// Goes over the members, with where each one is, and gives the size of all of them.
    unsafe fn layout(
        &self,
        format: *const u8,
        mut each: impl FnMut(Member, usize) -> Result,
    ) -> Result<usize> {
        let (mut at, mut offset) = (format, 0);
        loop {
            let code = *at;
            let (member, size) = match code {
                fc::END => return Ok(offset),
                fc::PAD => {
                    at = at.add(1);
                    continue;
                }
                fc::ALIGN_2..=fc::ALIGN_8 => {
                    offset = offset.next_multiple_of(2 << (code - fc::ALIGN_2));
                    at = at.add(1);
                    continue;
                }
                fc::PAD_1..=fc::PAD_7 => {
                    offset += usize::from(code - fc::PAD_1) + 1;
                    at = at.add(1);
                    continue;
                }
                fc::POINTER => (Member::Pointer, 8),
                fc::EMBEDDED => {
                    offset += usize::from(*at.add(1));
                    let to = follow(at, 2).ok_or(error::CANNOT_SUPPORT)?;
                    (Member::Embedded(to), self.size(to)?)
                }
                code if is_pointer(code) => (Member::Inline(at), 8),
                code => match base(code) {
                    Some((_, size)) => (Member::Base(code), size),
                    None => return Err(error::CANNOT_SUPPORT),
                },
            };
            each(member, offset)?;
            offset += size;
            at = at.add(match member {
                Member::Inline(_) | Member::Embedded(_) => 4,
                _ => 1,
            });
        }
    }

    /// The cases of a union: where they start, and the size that it takes in memory.
    unsafe fn cases(&self, format: *const u8) -> Result<(*const u8, usize)> {
        let cases = match *format {
            fc::ENCAPSULATED_UNION => format.add(2),
            _ => follow(format, 2 + self.correlation).ok_or(error::CANNOT_SUPPORT)?,
        };
        Ok((cases.add(2), number::<u16>(cases, 0).into()))
    }

    /// What it takes in memory. What the array at its end takes is not counted.
    pub unsafe fn size(&self, format: *const u8) -> Result<usize> {
        let code = *format;
        if let Some((_, size)) = base(code) {
            return Ok(size);
        }
        Ok(match code {
            fc::STRUCT | fc::CSTRUCT | fc::CVSTRUCT | fc::BOGUS_STRUCT | fc::HARD_STRUCT => {
                number::<u16>(format, 2).into()
            }
            fc::SMVARRAY => number::<u16>(format, 2).into(),
            fc::LGVARRAY => number::<u32>(format, 2) as usize,
            fc::SMFARRAY | fc::LGFARRAY | fc::BOGUS_ARRAY | fc::CARRAY | fc::CVARRAY => {
                let array = self.array(format)?;
                match array.conformance {
                    Some(_) => 0,
                    None => array.count * array.element,
                }
            }
            fc::CSTRING => number::<u16>(format, 2).into(),
            fc::WSTRING => usize::from(number::<u16>(format, 2)) * 2,
            fc::C_CSTRING | fc::C_WSTRING => 0,
            fc::ENCAPSULATED_UNION => usize::from(*format.add(1) >> 4) + self.cases(format)?.1,
            fc::UNION => self.cases(format)?.1,
            fc::TRANSMIT_AS | fc::REPRESENT_AS | fc::USER_MARSHAL => {
                number::<u16>(format, 4).into()
            }
            fc::RANGE => base(*format.add(1) & 0x0F).ok_or(error::CANNOT_SUPPORT)?.1,
            fc::INTERFACE | fc::BIND_CONTEXT => 8,
            code if is_pointer(code) => 8,
            _ => return Err(error::CANNOT_SUPPORT),
        })
    }

    /// The array of unknown size at the end of a structure, perhaps inside another one that is its
    /// last member. Its size goes before everything else. It gives its format and where it starts.
    unsafe fn trailing(&self, format: *const u8) -> Result<Option<(*const u8, usize)>> {
        let own = match *format {
            fc::CSTRUCT | fc::CVSTRUCT | fc::BOGUS_STRUCT => follow(format, 4),
            _ => None,
        };
        if *format == fc::BOGUS_STRUCT
            && let (Some((last, offset)), _) = self.last_member(format)?
            && let Some((array, inside)) = self.trailing(last)?
        {
            return Ok(Some((array, offset + inside)));
        }
        Ok(own.map(|array| (array, usize::from(number::<u16>(format, 2)))))
    }

    /// The last member, if it is a structure.
    unsafe fn last_member(&self, format: *const u8) -> Result<(Option<(*const u8, usize)>, usize)> {
        let mut last = None;
        let size = self.layout(format.add(8), |member, offset| {
            last = match member {
                Member::Embedded(to)
                    if matches!(*to, fc::CSTRUCT | fc::CVSTRUCT | fc::BOGUS_STRUCT) =>
                {
                    Some((to, offset))
                }
                _ => None,
            };
            Ok(())
        })?;
        Ok((last, size))
    }

    /// Where the number that says a size is, or the one that chooses the case of a union.
    unsafe fn correlated(&mut self, format: *const u8, object: *const u8) -> Result<*const u8> {
        let base = match *format & 0xF0 {
            0x00 => object,
            0x10 => self.message.memory,
            0x20 => self.message.stack,
            _ => return Err(error::CANNOT_SUPPORT),
        };
        if base.is_null() {
            return Err(error::BAD_STUB_DATA);
        }
        let place = base.offset(number::<i16>(format, 2).into());
        match *format.add(1) {
            fc::DEREFERENCE => {
                let place = place.cast::<*const u8>().read_unaligned();
                match place.is_null() {
                    true => Err(error::NULL_REFERENCE),
                    false => Ok(place),
                }
            }
            _ => Ok(place),
        }
    }

    /// The value that another argument, or another member, says.
    unsafe fn correlate(&mut self, format: *const u8, object: *const u8) -> Result<u64> {
        const CONSTANT: u8 = 0x40;
        self.message.offset = 0;
        let (kind, operation) = (*format, *format.add(1));
        if kind & 0xF0 == CONSTANT {
            let low: u16 = number(format, 2);
            return Ok(u64::from(operation) << 16 | u64::from(low));
        }
        if operation == fc::CALLBACK {
            return self.evaluate(format, object);
        }
        let place = self.correlated(format, object)?;
        let value = read_integer(kind & 0x0F, place).ok_or(error::CANNOT_SUPPORT)?;
        Ok(match operation {
            0 | fc::DEREFERENCE => value,
            fc::HALF => value / 2,
            fc::DOUBLED => value.wrapping_mul(2),
            fc::ADD_1 => value.wrapping_add(1),
            fc::SUBTRACT_1 => value.wrapping_sub(1),
            _ => return Err(error::CANNOT_SUPPORT),
        } as u64)
    }

    /// One that is not so simple: the program has a function that calculates it.
    unsafe fn evaluate(&mut self, format: *const u8, object: *const u8) -> Result<u64> {
        if self.description.expressions.is_null() {
            return Err(error::CANNOT_SUPPORT);
        }
        let at: u16 = number(format, 2);
        let function = *self.description.expressions.add(at.into());
        let function = function.ok_or(error::CANNOT_SUPPORT)?;
        let stack = self.message.stack;
        // It looks from there.
        match *format & 0xF0 {
            0x00 => self.message.stack = object.cast_mut(),
            0x10 => self.message.stack = self.message.memory,
            _ => {}
        }
        function(&mut self.message);
        self.message.stack = stack;
        Ok(self.message.max_count)
    }

    /// The identifier of a COM interface.
    unsafe fn interface_id(&mut self, format: *const u8, object: *const u8) -> Result<[u8; 16]> {
        if *format.add(1) == fc::CONSTANT_IID {
            return Ok(number(format, 2));
        }
        let place = self.correlated(format.add(2), object)?;
        let id = place.cast::<*const [u8; 16]>().read_unaligned();
        match id.is_null() {
            true => Err(error::NULL_REFERENCE),
            false => Ok(id.read_unaligned()),
        }
    }

    /// Which case of a union it is.
    unsafe fn case(&self, cases: *const u8, tag: i64) -> Result<Type> {
        const NONE: u16 = 0xFFFF;
        let count = number::<u16>(cases, 0) & 0x0FFF;
        let mut at = cases.add(2);
        for _ in 0..count {
            let one: i32 = number(at, 0);
            if i64::from(one) == tag || i64::from(one as u32) == tag {
                return self.in_case(at.add(4));
            }
            at = at.add(6);
        }
        match number::<u16>(at, 0) {
            NONE => Err(error::INVALID_TAG),
            _ => self.in_case(at),
        }
    }

    unsafe fn in_case(&self, at: *const u8) -> Result<Type> {
        Ok(match number::<u16>(at, 0) {
            0 => Type::Empty,
            simple if simple >> 8 == 0x80 => match base(simple as u8) {
                Some(_) => Type::Base(simple as u8),
                None => return Err(error::CANNOT_SUPPORT),
            },
            _ => {
                let to = follow(at, 0).ok_or(error::CANNOT_SUPPORT)?;
                match base(*to) {
                    Some(_) => Type::Base(*to),
                    None => Type::Complex(to),
                }
            }
        })
    }

    fn user_call(&mut self, format: *const u8) -> UserCall {
        const SIGNATURE: u32 = u32::from_be_bytes(*b"USRC");
        UserCall {
            // In the top half, how the numbers of this computer are written.
            flags: 0x10 << 16 | self.message.destination,
            message: &mut self.message,
            reserved: core::ptr::null(),
            signature: SIGNATURE,
            kind: 0,
            format,
            types: self.description.types,
        }
    }

    unsafe fn user_functions(&self, format: *const u8) -> Result<&'a UserFunctions> {
        let at: u16 = number(format, 2);
        match self.description.user.is_null() {
            true => Err(error::CANNOT_SUPPORT),
            false => Ok(&*self.description.user.add(at.into())),
        }
    }

    unsafe fn xmit_functions(&self, format: *const u8) -> Result<&'a XmitFunctions> {
        let at: u16 = number(format, 2);
        match self.description.xmit.is_null() {
            true => Err(error::CANNOT_SUPPORT),
            false => Ok(&*self.description.xmit.add(at.into())),
        }
    }
}

unsafe fn read_integer(code: u8, at: *const u8) -> Option<i64> {
    Some(match code {
        fc::BYTE | 2 | fc::USMALL => i64::from(*at),
        3 => i64::from(*at as i8),
        fc::WCHAR | fc::USHORT => number::<u16>(at, 0).into(),
        fc::SHORT => number::<i16>(at, 0).into(),
        fc::LONG | fc::ENUM16 | fc::ENUM32 => number::<i32>(at, 0).into(),
        fc::ULONG => number::<u32>(at, 0).into(),
        fc::HYPER => number(at, 0),
        _ => return None,
    })
}

/// How wide the characters of a text are.
fn width(code: u8) -> usize {
    match code {
        fc::C_WSTRING | fc::WSTRING => 2,
        _ => 1,
    }
}

/// What goes before the type that the program writes itself, when it may be null.
mod user {
    pub const AS_UNIQUE: u8 = 0x80;
    pub const AS_REFERENCE: u8 = 0x40;
    pub const MARK: u32 = u32::from_le_bytes(*b"User");
}
