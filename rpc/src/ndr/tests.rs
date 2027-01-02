//! The tables are written by hand as MIDL writes them, and the messages are compared with what the
//! specification says.

use super::*;
use core::cell::RefCell;
use core::mem::{offset_of, zeroed};
use core::ptr::{null, null_mut};
use std::collections::HashMap;
use std::vec;

std::thread_local! {
    /// What has been allocated and not freed yet.
    static BLOCKS: RefCell<HashMap<usize, Vec<u64>>> = RefCell::default();
}

unsafe extern "system" fn allocate(size: usize) -> *mut u8 {
    // More than any of these tests need.
    if size > 1 << 14 {
        return null_mut();
    }
    // With rubbish, as a program gives it.
    let mut block = vec![0xABAB_ABAB_ABAB_ABAB_u64; size / 8 + 1];
    let at = block.as_mut_ptr();
    BLOCKS.with_borrow_mut(|all| all.insert(at as usize, block));
    at.cast()
}

unsafe extern "system" fn free(block: *mut u8) {
    let found = BLOCKS.with_borrow_mut(|all| all.remove(&(block as usize)));
    assert!(found.is_some(), "freed twice, or not allocated");
}

fn left() -> usize {
    BLOCKS.with_borrow(HashMap::len)
}

/// Contexts are numbers, and the interfaces, their address.
#[derive(Default)]
struct Test {
    /// Each one stays where it is, although there are more.
    #[allow(clippy::vec_box)]
    contexts: RefCell<Vec<alloc::boxed::Box<u64>>>,
}

impl Hooks for Test {
    fn write_interface(&self, object: u64, id: &[u8; 16]) -> Result<Vec<u8>> {
        Ok([&object.to_le_bytes()[..], id].concat())
    }

    fn read_interface(&self, data: &[u8], id: &[u8; 16]) -> Result<u64> {
        let (object, written) = data.split_at_checked(8).ok_or(error::BAD_STUB_DATA)?;
        match written == id {
            true => Ok(u64::from_le_bytes(object.try_into().unwrap())),
            false => Err(error::BAD_STUB_DATA),
        }
    }

    fn release_interface(&self, _: u64) {}

    fn client_context(&self, handle: u64) -> Result<[u8; 20]> {
        let mut wire = [0; 20];
        wire[4..12].copy_from_slice(&handle.to_le_bytes());
        Ok(wire)
    }

    unsafe fn update_client_context(&self, place: *mut u64, wire: &[u8; 20]) -> Result {
        *place = number(wire.as_ptr(), 4);
        Ok(())
    }

    fn server_context(&self, wire: &[u8; 20], _: u64) -> Result<*mut u64> {
        let value = u64::from_le_bytes(wire[4..12].try_into().unwrap());
        let mut all = self.contexts.borrow_mut();
        all.push(alloc::boxed::Box::new(value));
        Ok(&raw mut **all.last_mut().unwrap())
    }

    fn keep_server_context(&self, place: *mut u64) -> [u8; 20] {
        self.client_context(unsafe { *place }).unwrap()
    }
}

/// Writes a table. The offsets between types are filled in when it is known where they are.
#[derive(Default)]
struct Table(Vec<u8>);

impl Table {
    fn here(&self) -> usize {
        self.0.len()
    }

    fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend(bytes);
        self
    }

    fn short(&mut self, value: i32) -> &mut Self {
        self.bytes(&(value as u16).to_le_bytes())
    }

    fn to(&mut self, target: usize) -> &mut Self {
        let distance = target as i32 - self.here() as i32;
        self.short(distance)
    }

    /// A size, as the newer versions of MIDL say it: with its flags.
    fn size(&mut self, kind: u8, operation: u8, offset: i32) -> &mut Self {
        self.bytes(&[kind, operation]).short(offset).short(1)
    }

    fn none(&mut self) -> &mut Self {
        self.bytes(&[0xFF; 4]).short(0)
    }
}

const TOP: u8 = 0x20;
const IN_MEMORY: u8 = 0x10;

/// The description of a procedure. Each argument with its attributes, and its type, or its base.
fn procedure(arguments: &[(u16, u16)]) -> Vec<u8> {
    let mut table = Table::default();
    table.bytes(&[fc::BIND_PRIMITIVE, 0]);
    table.short(3).short(8 * arguments.len() as i32);
    table.short(0).short(0);
    table.bytes(&[0x20 | 4, arguments.len() as u8]);
    // With the newer sizes.
    table.bytes(&[10, 1]).short(0).short(0).short(0).short(0);
    for (at, (attributes, kind)) in arguments.iter().enumerate() {
        table.short((*attributes).into()).short(8 * at as i32);
        table.short((*kind).into());
    }
    table.0
}

fn description(types: &Table) -> Description {
    let mut description: Description = unsafe { zeroed() };
    description.allocate = Some(allocate);
    description.free = Some(free);
    description.types = types.0.as_ptr();
    description
}

struct Call {
    request: Vec<u8>,
    answer: Vec<u8>,
    returned: u64,
}

/// A whole call, without a network in between.
fn call(
    types: &Table,
    format: &[u8],
    arguments: &mut [u64],
    mut function: impl FnMut(&mut [u64]) -> [u64; 2],
) -> Result<Call> {
    let (description, hooks) = (description(types), Test::default());
    unsafe {
        let procedure = Procedure::read(format.as_ptr())?;
        let stack = arguments.as_mut_ptr().cast();
        let mut client = Stub::new(&description, &hooks, stack, procedure.extensions, true);
        client_write(&mut client, &procedure, false)?;
        let request = core::mem::take(&mut client.data);
        let mut attended = Stub::new(
            &description,
            &hooks,
            null_mut(),
            procedure.extensions,
            false,
        );
        server(&mut attended, &procedure, request.clone(), &mut |all| {
            Ok(function(all))
        })?;
        let answer = attended.data;
        let mut returned = 0;
        client_read(&mut client, &procedure, answer.clone(), &mut returned)?;
        Ok(Call {
            request,
            answer,
            returned,
        })
    }
}

/// What a server does with a message that somebody has damaged: an error is fine, and losing memory
/// is not.
fn damage(types: &Table, format: &[u8], good: &[u8], mut function: impl FnMut(&mut [u64])) {
    let (description, hooks) = (description(types), Test::default());
    let mut seed = 1u32;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize
    };
    let before = left();
    for round in 0..6_000 {
        let mut message = good.to_vec();
        if round < good.len() {
            message.truncate(round);
        } else {
            for _ in 0..random() % 3 + 1 {
                let at = random() % message.len();
                message[at] = match random() % 4 {
                    0 => 0,
                    1 => 0xFF,
                    2 => message[at].wrapping_add(1),
                    _ => random() as u8,
                };
            }
        }
        unsafe {
            let procedure = Procedure::read(format.as_ptr()).unwrap();
            let mut stub = Stub::new(
                &description,
                &hooks,
                null_mut(),
                procedure.extensions,
                false,
            );
            _ = server(&mut stub, &procedure, message, &mut |all| {
                function(all);
                Ok([0; 2])
            });
        }
        assert_eq!(left(), before, "round {round}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe fn text(at: *const u16) -> std::string::String {
    let length = (0..).take_while(|&n| *at.add(n) != 0).count();
    std::string::String::from_utf16_lossy(core::slice::from_raw_parts(at, length))
}

use attribute::*;

#[test]
fn numbers() {
    // long f(small a, hyper b, [in, out] short *c, [out] long *d, double e)
    let types = Table::default();
    let format = procedure(&[
        (IN | BASE, 3),
        (IN | BASE, fc::HYPER.into()),
        (IN | OUT | BASE | SIMPLE_REFERENCE, fc::SHORT.into()),
        (OUT | BASE | SIMPLE_REFERENCE, fc::LONG.into()),
        (IN | BASE, fc::DOUBLE.into()),
        (OUT | RETURN | BASE, fc::LONG.into()),
    ]);
    let (mut c, mut d) = (-5i16, 0i32);
    let mut arguments = [
        0xFE,
        0x1122_3344_5566_7788,
        &raw mut c as u64,
        &raw mut d as u64,
        2.5f64.to_bits(),
        0,
    ];
    let done = call(&types, &format, &mut arguments, |all| unsafe {
        assert_eq!((all[0] as i8, all[1]), (-2, 0x1122_3344_5566_7788));
        assert_eq!(f64::from_bits(all[4]), 2.5);
        let c = all[2] as *mut i16;
        assert_eq!(*c, -5);
        *c = 7;
        *(all[3] as *mut i32) = -9;
        [123, 0]
    })
    .unwrap();
    assert_eq!((c, d, done.returned), (7, -9, 123));
    let expected: &[u8] = &[
        0xFE, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0xFB, 0xFF, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0x40,
    ];
    assert_eq!(done.request, expected);
    assert_eq!(
        done.answer,
        [7, 0, 0, 0, 0xF7, 0xFF, 0xFF, 0xFF, 123, 0, 0, 0]
    );
    assert_eq!(left(), 0);
}

#[test]
fn texts_and_arrays() {
    // f([in, string] wchar_t *a, long n, [in, size_is(n)] byte *b, [in, unique, string] wchar_t *c,
    //   long m, [out, size_is(m), length_is(*w)] long *d, [out] long *w, [out, string] wchar_t **e)
    let mut types = Table::default();
    types.short(0);
    let a = types.here();
    types.bytes(&[fc::C_WSTRING, fc::PAD]);
    let b = types.here();
    types
        .bytes(&[fc::CARRAY, 0])
        .short(1)
        .size(TOP | fc::LONG, 0, 8);
    types.bytes(&[fc::BYTE, fc::END]);
    let c = types.here();
    types.bytes(&[fc::UP, pointer::SIMPLE, fc::C_WSTRING, fc::PAD]);
    let d = types.here();
    types.bytes(&[fc::CVARRAY, 3]).short(4);
    types.size(TOP | fc::LONG, 0, 32);
    types.size(TOP | fc::LONG, fc::DEREFERENCE, 48);
    types.bytes(&[fc::LONG, fc::END]);
    let e = types.here();
    types.bytes(&[fc::RP, pointer::ON_STACK | 0x10]);
    types.short(2);
    types.bytes(&[fc::UP, pointer::SIMPLE, fc::C_WSTRING, fc::PAD]);
    let format = procedure(&[
        (IN | SIMPLE_REFERENCE, a as u16),
        (IN | BASE, fc::LONG.into()),
        (IN, b as u16),
        (IN, c as u16),
        (IN | BASE, fc::LONG.into()),
        (OUT, d as u16),
        (OUT | BASE | SIMPLE_REFERENCE, fc::LONG.into()),
        (OUT | MUST_FREE, e as u16),
    ]);
    let (first, bytes) = (wide("hóla"), [1u8, 2, 3]);
    let (mut numbers, mut count) = ([0i32; 4], 0i32);
    let mut answer: *mut u16 = null_mut();
    let mut arguments = [
        first.as_ptr() as u64,
        3,
        bytes.as_ptr() as u64,
        0,
        4,
        numbers.as_mut_ptr() as u64,
        &raw mut count as u64,
        &raw mut answer as u64,
    ];
    let attend = |all: &mut [u64]| unsafe {
        let (d, w) = (all[5] as *mut i32, all[6] as *mut i32);
        if all[4] as i32 >= 2 {
            *d = 11;
            *d.add(1) = 22;
            *w = 2;
        }
        let back = wide("adiós");
        let block = allocate(back.len() * 2).cast::<u16>();
        block.copy_from_nonoverlapping(back.as_ptr(), back.len());
        *(all[7] as *mut *mut u16) = block;
    };
    let done = call(&types, &format, &mut arguments, |all| unsafe {
        assert_eq!(text(all[0] as *const u16), "hóla");
        assert_eq!(*(all[2] as *const [u8; 3]), bytes);
        assert_eq!((all[3], all[4]), (0, 4));
        attend(all);
        [0; 2]
    })
    .unwrap();
    assert_eq!((numbers, count), ([11, 22, 0, 0], 2));
    unsafe {
        assert_eq!(text(answer), "adiós");
        free(answer.cast());
    }
    // The text: how many fit, from where, how many there are and the letters.
    assert_eq!(
        done.request[..14],
        [5, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, b'h', 0]
    );
    assert_eq!(left(), 0);
    damage(&types, &format, &done.request, attend);

    // A size that is not the one of the argument does not get to the function.
    let mut lie = done.request.clone();
    let at = lie.iter().rposition(|&byte| byte == 3).unwrap();
    assert_eq!(lie[at - 2..=at], [1, 2, 3]);
    lie[24] = 2;
    let (description, hooks) = (description(&types), Test::default());
    unsafe {
        let procedure = Procedure::read(format.as_ptr()).unwrap();
        let mut stub = Stub::new(
            &description,
            &hooks,
            null_mut(),
            procedure.extensions,
            false,
        );
        let result = server(&mut stub, &procedure, lie, &mut |_| unreachable!());
        assert!(result.is_err());
    }
}

#[repr(C)]
struct Node {
    next: *mut Node,
    name: *mut u16,
    kind: u32,
    tag: i32,
    /// A number if the tag is 1, another node if it is 2, nothing if it is 3.
    value: u64,
    pair: [i16; 2],
    count: u32,
    items: *mut *mut u16,
}

/// The type of `Node`, and a pointer to it.
fn node(types: &mut Table) -> (usize, usize) {
    types.short(0);
    let small = types.here();
    types.bytes(&[fc::SMFARRAY, 1]).short(4);
    types.bytes(&[fc::SHORT, fc::END]);
    let names = types.here();
    types.bytes(&[fc::BOGUS_ARRAY, 3]).short(0);
    types.size(IN_MEMORY | fc::ULONG, 0, offset_of!(Node, count) as i32);
    types.none();
    types.bytes(&[
        fc::UP,
        pointer::SIMPLE,
        fc::C_WSTRING,
        fc::PAD,
        fc::PAD,
        fc::END,
    ]);
    let choice = types.here();
    types.bytes(&[fc::UNION, fc::LONG]).size(fc::LONG, 0, -4);
    types.short(2);
    types.short(8).short(0x3003);
    types
        .bytes(&1i32.to_le_bytes())
        .short(0x8000 | i32::from(fc::LONG));
    types.bytes(&2i32.to_le_bytes());
    let hole = types.here();
    types.short(0);
    types.bytes(&3i32.to_le_bytes()).short(0);
    types.short(0xFFFF);
    let pointer = types.here();
    types.bytes(&[fc::UP, 0]).short(2);
    let own = types.here();
    types.0[hole..hole + 2].copy_from_slice(&((pointer - hole) as u16).to_le_bytes());
    types
        .bytes(&[fc::BOGUS_STRUCT, 3])
        .short(size_of::<Node>() as i32)
        .short(0);
    let list = types.here();
    types.short(0);
    types.bytes(&[fc::POINTER, fc::POINTER, fc::ENUM16, fc::LONG]);
    types.bytes(&[fc::EMBEDDED, 0]).to(choice);
    types.bytes(&[fc::EMBEDDED, 0]).to(small);
    types.bytes(&[fc::ULONG, fc::POINTER, fc::END]);
    if types.here() % 2 == 1 {
        types.bytes(&[fc::PAD]);
    }
    let distance = (types.here() - list) as u16;
    types.0[list..list + 2].copy_from_slice(&distance.to_le_bytes());
    types.bytes(&[fc::UP, 0]).to(own);
    types.bytes(&[fc::UP, pointer::SIMPLE, fc::C_WSTRING, fc::PAD]);
    types.bytes(&[fc::UP, 0]).to(names);
    (own, pointer)
}

#[test]
fn structures() {
    // long f([in] Node *a, [out] Node **b): with a list, a union and an array of texts.
    let mut types = Table::default();
    let (own, pointer) = node(&mut types);
    let out = types.here();
    types
        .bytes(&[fc::RP, super::pointer::ON_STACK | 0x10])
        .to(pointer);
    let format = procedure(&[
        (IN | SIMPLE_REFERENCE | MUST_FREE, own as u16),
        (OUT | MUST_FREE, out as u16),
        (OUT | RETURN | BASE, fc::LONG.into()),
    ]);
    let (mut one, mut other) = (wide("uno"), wide("dos"));
    let mut items = [one.as_mut_ptr(), null_mut(), other.as_mut_ptr()];
    let mut inside: Node = unsafe { zeroed() };
    (inside.tag, inside.value, inside.name) = (1, 77, other.as_mut_ptr());
    let mut second: Node = unsafe { zeroed() };
    (second.tag, second.value, second.pair) = (2, &raw mut inside as u64, [5, -6]);
    let mut first = Node {
        next: &mut second,
        name: one.as_mut_ptr(),
        kind: 9,
        tag: 3,
        value: 0,
        pair: [1, 2],
        count: 3,
        items: items.as_mut_ptr(),
    };
    let mut result: *mut Node = null_mut();
    let mut arguments = [&raw mut first as u64, &raw mut result as u64, 0];
    let done = call(&types, &format, &mut arguments, |all| unsafe {
        let first = &*(all[0] as *const Node);
        assert_eq!(
            (first.kind, first.tag, first.pair, first.count),
            (9, 3, [1, 2], 3)
        );
        assert_eq!(text(first.name), "uno");
        let items = core::slice::from_raw_parts(first.items, 3);
        assert_eq!((text(items[0]), items[1].is_null()), ("uno".into(), true));
        assert_eq!(text(items[2]), "dos");
        let second = &*first.next;
        assert_eq!((second.pair, second.next.is_null()), ([5, -6], true));
        let inside = &*(second.value as *const Node);
        assert_eq!((inside.tag, inside.value as i32), (1, 77));
        assert_eq!(text(inside.name), "dos");
        let back = allocate(size_of::<Node>()).cast::<Node>();
        back.write(zeroed());
        (*back).tag = 1;
        (*back).value = 1234;
        *(all[1] as *mut *mut Node) = back;
        [5, 0]
    })
    .unwrap();
    unsafe {
        assert_eq!(((*result).tag, (*result).value as i32), (1, 1234));
        assert_eq!(done.returned as i32, 5);
        free(result.cast());
    }
    assert_eq!(left(), 0);
    damage(&types, &format, &done.request, |all| unsafe {
        // Going over all of it, as the function would.
        let mut at = all[0] as *const Node;
        while !at.is_null() {
            if !(*at).name.is_null() {
                text((*at).name);
            }
            if !(*at).items.is_null() {
                for item in 0..(*at).count as usize {
                    let item = *(*at).items.add(item);
                    if !item.is_null() {
                        text(item);
                    }
                }
            }
            at = (*at).next;
        }
    });
}

#[test]
fn sizes_go_first() {
    // struct { long count; [size_is(count)] short all[]; }, and it is written after its size.
    let mut types = Table::default();
    types.short(0);
    let array = types.here();
    types.bytes(&[fc::CARRAY, 1]).short(2).size(fc::LONG, 0, -4);
    types.bytes(&[fc::SHORT, fc::END]);
    let own = types.here();
    types.bytes(&[fc::CSTRUCT, 3]).short(4).to(array);
    types.bytes(&[fc::LONG, fc::END]);
    let format = procedure(&[(IN | SIMPLE_REFERENCE, own as u16)]);
    let mut value = [3u32, 2 << 16 | 1, 3];
    let mut arguments = [value.as_mut_ptr() as u64, 0];
    let done = call(&types, &format, &mut arguments, |all| unsafe {
        assert_eq!(*(all[0] as *const [u16; 5]), [3, 0, 1, 2, 3]);
        [0; 2]
    })
    .unwrap();
    assert_eq!(done.request, [3, 0, 0, 0, 3, 0, 0, 0, 1, 0, 2, 0, 3, 0]);
    damage(&types, &format, &done.request, |_| {});
}

#[test]
fn by_value() {
    // f(struct { long a, b; } a, struct { long a, b, c; } b): the second one goes by its address.
    let mut types = Table::default();
    types.short(0);
    let small = types.here();
    types
        .bytes(&[fc::STRUCT, 3])
        .short(8)
        .bytes(&[fc::LONG, fc::LONG, fc::PAD, fc::END]);
    let large = types.here();
    types
        .bytes(&[fc::STRUCT, 3])
        .short(12)
        .bytes(&[fc::LONG, fc::LONG, fc::LONG, fc::END]);
    let format = procedure(&[(IN | BY_VALUE, small as u16), (IN | BY_VALUE, large as u16)]);
    let second = [3, 4, 5];
    let mut arguments = [2 << 32 | 1, second.as_ptr() as u64];
    let done = call(&types, &format, &mut arguments, |all| unsafe {
        assert_eq!(all[0], 2 << 32 | 1);
        assert_eq!(*(all[1] as *const [i32; 3]), second);
        [0; 2]
    })
    .unwrap();
    assert_eq!(done.request.len(), 20);
}

#[test]
fn contexts() {
    // open([out] context *a), use([in] context a), close([in, out] context *a)
    let mut types = Table::default();
    types.short(0);
    let out = types.here();
    types.bytes(&[fc::BIND_CONTEXT, 0xA0, 0, 0]);
    let used = types.here();
    types.bytes(&[fc::BIND_CONTEXT, 0x41, 0, 0]);
    let both = types.here();
    types.bytes(&[fc::BIND_CONTEXT, 0xE0, 0, 0]);
    let mut handle = 0u64;
    let place = &raw mut handle as u64;
    call(
        &types,
        &procedure(&[(OUT, out as u16)]),
        &mut [place, 0],
        |all| unsafe {
            *(all[0] as *mut u64) = 42;
            [0; 2]
        },
    )
    .unwrap();
    assert_eq!(handle, 42);
    call(
        &types,
        &procedure(&[(IN, used as u16)]),
        &mut [handle, 0],
        |all| {
            assert_eq!(all[0], 42);
            [0; 2]
        },
    )
    .unwrap();
    call(
        &types,
        &procedure(&[(IN | OUT, both as u16)]),
        &mut [place, 0],
        |all| unsafe {
            let place = all[0] as *mut u64;
            assert_eq!(place.replace(0), 42);
            [0; 2]
        },
    )
    .unwrap();
    assert_eq!(handle, 0);
}

#[test]
fn interfaces() {
    // f([in] IUnknown *a, [in] REFIID id, [out, iid_is(id)] void **b)
    let mut types = Table::default();
    types.short(0);
    let unknown = types.here();
    let id = [9u8; 16];
    types.bytes(&[fc::INTERFACE, fc::CONSTANT_IID]).bytes(&id);
    let guid = types.here();
    types
        .bytes(&[fc::STRUCT, 3])
        .short(16)
        .bytes(&[fc::BYTE; 16])
        .bytes(&[fc::PAD, fc::END]);
    let out = types.here();
    types.bytes(&[fc::RP, pointer::ON_STACK | 0x10]).short(2);
    types
        .bytes(&[fc::INTERFACE, fc::PAD])
        .size(TOP | fc::LONG, 0, 8);
    let format = procedure(&[
        (IN, unknown as u16),
        (IN | SIMPLE_REFERENCE, guid as u16),
        (OUT, out as u16),
    ]);
    let other = [3u8; 16];
    let mut result = 0u64;
    let mut arguments = [0x1234, other.as_ptr() as u64, &raw mut result as u64];
    call(&types, &format, &mut arguments, |all| unsafe {
        assert_eq!(all[0], 0x1234);
        *(all[2] as *mut u64) = 0x5678;
        [0; 2]
    })
    .unwrap();
    assert_eq!(result, 0x5678);
}

/// A type that the program writes itself: a counted text, as `BSTR`.
mod own_type {
    use super::*;

    pub unsafe extern "system" fn size(_: *mut u32, start: u32, at: *mut u8) -> u32 {
        let value = *at.cast::<*const u32>();
        start.next_multiple_of(4) + 4 + if value.is_null() { 0 } else { *value }
    }

    pub unsafe extern "system" fn write(_: *mut u32, to: *mut u8, at: *mut u8) -> *mut u8 {
        let to = to.add(to.align_offset(4));
        let value = *at.cast::<*const u32>();
        let count = if value.is_null() { 0 } else { *value };
        to.cast::<u32>().write(count);
        if count != 0 {
            to.add(4)
                .copy_from_nonoverlapping(value.add(1).cast(), count as usize);
        }
        to.add(4 + count as usize)
    }

    pub unsafe extern "system" fn read(flags: *mut u32, from: *mut u8, at: *mut u8) -> *mut u8 {
        let message = &*(*flags.cast::<UserCall>()).message;
        let from = from.add(from.align_offset(4));
        let end = message.buffer[2];
        if from as usize + 4 > end as usize {
            return null_mut();
        }
        let count = *from.cast::<u32>();
        if (end as usize - from as usize) < 4 + count as usize {
            return null_mut();
        }
        let block = allocate(4 + count as usize);
        block.copy_from_nonoverlapping(from, 4 + count as usize);
        at.cast::<*mut u8>().write(block);
        from.add(4 + count as usize)
    }

    pub unsafe extern "system" fn free(_: *mut u32, at: *mut u8) {
        let value = *at.cast::<*mut u8>();
        if !value.is_null() {
            super::free(value);
        }
    }
}

#[test]
fn types_of_the_program() {
    let mut types = Table::default();
    types.short(0);
    let inside = types.here();
    types
        .bytes(&[fc::UP, 0])
        .short(2)
        .bytes(&[fc::LONG, fc::PAD]);
    let own = types.here();
    types
        .bytes(&[fc::USER_MARSHAL, user::AS_UNIQUE | 3])
        .short(0)
        .short(8)
        .short(0)
        .to(inside);
    let format = procedure(&[(IN | SIMPLE_REFERENCE | MUST_FREE, own as u16)]);
    let functions = UserFunctions {
        size: own_type::size,
        write: own_type::write,
        read: own_type::read,
        free: own_type::free,
    };
    let mut description = description(&types);
    description.user = &functions;
    let value = [5u32, 0x6463_6261, 0x65];
    let mut place = value.as_ptr();
    let mut arguments = [&raw mut place as u64, 0];
    let hooks = Test::default();
    unsafe {
        let procedure = Procedure::read(format.as_ptr()).unwrap();
        let stack = arguments.as_mut_ptr().cast();
        let mut client = Stub::new(&description, &hooks, stack, procedure.extensions, true);
        client_write(&mut client, &procedure, false).unwrap();
        assert_eq!(client.data, b"User\0\0\0\0\x05\0\0\0abcde");
        let mut stub = Stub::new(
            &description,
            &hooks,
            null_mut(),
            procedure.extensions,
            false,
        );
        let mut seen = false;
        server(&mut stub, &procedure, client.data.clone(), &mut |all| {
            let value = **(all[0] as *const *const [u8; 9]);
            assert_eq!(&value, b"\x05\0\0\0abcde");
            seen = true;
            Ok([0; 2])
        })
        .unwrap();
        assert!(seen);
        for size in 0..client.data.len() {
            let request = client.data[..size].to_vec();
            let mut stub = Stub::new(&description, &hooks, null_mut(), 1, false);
            assert!(server(&mut stub, &procedure, request, &mut |_| unreachable!()).is_err());
        }
    }
    assert_eq!(left(), 0);
    _ = null::<u8>();
}
