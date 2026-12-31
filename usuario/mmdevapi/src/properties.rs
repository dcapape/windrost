//! What is known of a device: `IPropertyStore`. It cannot be changed.

use crate::device::{Flow, INPUT, OUTPUT, identifier};
use crate::object::{Object, Table, UNKNOWN, guid, query};
use crate::{E_INVALIDARG, E_OUTOFMEMORY, E_POINTER, S_OK, give_bytes, give_text};

const STORE: u128 = 0x886D8EEB_8CF2_4446_8D02_CDBA1DBDCF99;

/// `PROPERTYKEY`, with its identifier as a number.
type Key = (u128, u32);

const DEVICE: u128 = 0xA45C254E_DF1C_4EFD_8020_67D146A850E0;
const INTERFACE: u128 = 0x026E516E_B814_414B_83CD_856D6FEF4822;
const ENDPOINT: u128 = 0x1DA5D803_D492_4EDD_8C23_E0C0FFEE7F0E;
const ENGINE: u128 = 0xF19F064D_082C_4E27_BC73_6882A1BB8E4C;

#[derive(Clone, Copy)]
enum Value {
    Text(&'static str),
    Number(u32),
    Bytes(&'static [u8]),
}

/// `WAVEFORMATEXTENSIBLE` of what the card is given, which is not that of the mix: 48 kHz, two
/// channels, 16 bits.
const CARD_FORMAT: [u8; 40] = [
    0xFE, 0xFF, 2, 0, 0x80, 0xBB, 0, 0, 0, 0xEE, 2, 0, 4, 0, 16, 0, 22, 0, 16, 0, 3, 0, 0, 0, 1, 0,
    0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71,
];

/// `Speakers` and `Microphone`, and that there are two: on the left and on the right.
const SPEAKERS: u32 = 1;
const MICROPHONE: u32 = 4;
const LEFT_AND_RIGHT: u32 = 3;

type Properties = [(Key, Value); 8];

const fn all(flow: Flow, name: &'static str, whole: &'static str, kind: u32) -> Properties {
    [
        // The kind of device, its card and both names together, which is what is shown.
        ((DEVICE, 2), Value::Text(name)),
        ((INTERFACE, 2), Value::Text("windrost")),
        ((DEVICE, 14), Value::Text(whole)),
        ((DEVICE, 24), Value::Text("HDAUDIO")),
        ((ENDPOINT, 0), Value::Number(kind)),
        ((ENDPOINT, 3), Value::Number(LEFT_AND_RIGHT)),
        ((ENDPOINT, 4), Value::Text(identifier(flow))),
        ((ENGINE, 0), Value::Bytes(&CARD_FORMAT)),
    ]
}

static OF_OUTPUT: Properties = all(OUTPUT, "Altavoces", "Altavoces (windrost)", SPEAKERS);
static OF_INPUT: Properties = all(INPUT, "Micrófono", "Micrófono (windrost)", MICROPHONE);

unsafe fn properties(this: u64) -> &'static Properties {
    match unsafe { Object::<Flow>::at(this).data } {
        INPUT => &OF_INPUT,
        _ => &OF_OUTPUT,
    }
}

static TABLE: Table<8> = Table([
    store_query as *const (),
    Object::<Flow>::add_reference as *const (),
    Object::<Flow>::release as *const (),
    count as *const (),
    key_at as *const (),
    value_of as *const (),
    set as *const (),
    commit as *const (),
]);

pub fn create(flow: Flow) -> u64 {
    Object::create(&TABLE, flow)
}

unsafe extern "system" fn store_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[UNKNOWN, STORE]) }
}

unsafe extern "system" fn count(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = properties(this).len() as u32 };
    S_OK
}

unsafe extern "system" fn key_at(this: u64, index: u32, target: *mut u8) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    let Some(&((set, number), _)) = (unsafe { properties(this) }).get(index as usize) else {
        return E_INVALIDARG;
    };
    unsafe {
        target.cast::<u32>().write_unaligned((set >> 96) as u32);
        target
            .add(4)
            .cast::<u16>()
            .write_unaligned((set >> 80) as u16);
        target
            .add(6)
            .cast::<u16>()
            .write_unaligned((set >> 64) as u16);
        target
            .add(8)
            .cast::<[u8; 8]>()
            .write((set as u64).to_be_bytes());
        target.add(16).cast::<u32>().write_unaligned(number);
    }
    S_OK
}

/// `PROPVARIANT`: the type, and a number or a size and an address.
unsafe extern "system" fn value_of(this: u64, key: *const u8, target: *mut [u64; 3]) -> i32 {
    const EMPTY: u64 = 0;
    const NUMBER: u64 = 19;
    const TEXT: u64 = 31;
    const BYTES: u64 = 65;
    if target.is_null() || key.is_null() {
        return E_POINTER;
    }
    unsafe {
        let key = (guid(key), key.add(16).cast::<u32>().read_unaligned());
        let found = properties(this).iter().find(|(known, _)| *known == key);
        *target = match found.map(|(_, value)| *value) {
            None => [EMPTY; 3],
            Some(Value::Number(number)) => [NUMBER, number as u64, 0],
            Some(Value::Text(text)) => [TEXT, give_text(text), 0],
            Some(Value::Bytes(bytes)) => [BYTES, bytes.len() as u64, give_bytes(bytes)],
        };
        let has_failed = match (*target)[0] {
            TEXT => (*target)[1] == 0,
            BYTES => (*target)[2] == 0,
            _ => false,
        };
        if has_failed {
            *target = [EMPTY; 3];
            return E_OUTOFMEMORY;
        }
    }
    S_OK
}

const ACCESS_DENIED: i32 = 0x8003_0005_u32 as i32;

extern "system" fn set(_this: u64, _key: u64, _value: u64) -> i32 {
    ACCESS_DENIED
}

extern "system" fn commit(_this: u64) -> i32 {
    ACCESS_DENIED
}
