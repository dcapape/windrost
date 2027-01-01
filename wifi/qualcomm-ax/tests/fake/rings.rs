//! The rings, as the chip sees them: where each one is set and where its pointers are.

use super::{Fake, Kind, bytes, words};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Name {
    In(u32),
    Wrong,
    Again,
    Orders,
    OrdersDone,
    Out,
    OutOrders,
    OutOrdersDone,
    Idle,
    GivenBack,
    Released(u32),
    EngineOut(u32),
    EngineRoom(u32),
    EngineIn(u32),
    Room,
    RadioRoom(u32),
    RadioWrong(u32),
}

/// Where the computer says how far it has gone.
#[derive(Clone, Copy, Debug)]
pub enum Pointer {
    Register(u32),
    Memory(u32),
}

/// One that has been set. Everything is counted in numbers of four bytes.
#[derive(Clone, Debug)]
pub struct Ring {
    pub at: u32,
    pub size: u32,
    pub entry: u32,
    /// How far the chip has gone, and where it says it.
    pub own: u32,
    pub says: Option<u32>,
    pub pointer: Pointer,
    pub is_out: bool,
}

/// Where a ring is set and where its pointers are, how big its elements are, and whether it is the
/// computer that puts.
struct Place {
    name: Name,
    set: u32,
    pointer: u32,
    entry: u32,
    is_out: bool,
    number: u32,
}

/// The registers of the guide, for each one of them.
fn places(kind: Kind) -> Vec<Place> {
    if kind == Kind::Last {
        return last_places();
    }
    const ORDER: u32 = 0xA3_8000;
    const OUT: u32 = 0xA4_4000;
    const KEEPER: u32 = 0xA3_4000;
    let is_first = kind == Kind::First;
    let of = |first: u32, second: u32| if is_first { first } else { second };
    let mut all = Vec::new();
    let mut add = |name, set, pointer, entry, is_out, number| {
        all.push(Place {
            name,
            set,
            pointer,
            entry,
            is_out,
            number,
        });
    };
    for one in 0..4 {
        let set = ORDER + 0x244 + one * 0x58;
        add(Name::In(one), set, ORDER + 0x3030 + one * 8, 16, false, one);
    }
    let (wrong, done) = (of(0x3A4, 0x454), of(0x4AC, 0x55C));
    let wrong_pointer = ORDER + of(0x3050, 0x3060);
    add(Name::Wrong, ORDER + wrong, wrong_pointer, 16, false, 4);
    add(Name::Again, ORDER + 0x1EC, ORDER + 0x3028, 8, true, 5);
    add(Name::Orders, ORDER + 0x194, ORDER + 0x3020, 10, true, 8);
    let done_pointer = ORDER + of(0x3068, 0x3078);
    add(Name::OrdersDone, ORDER + done, done_pointer, 26, false, 9);
    let out = [of(0x684, 0x690), of(0x78C, 0x798), of(0x894, 0x8A0)].map(|one| OUT + one);
    add(Name::Out, out[0], OUT + 0x2000, 8, true, 16);
    add(Name::OutOrders, out[1], OUT + 0x2018, 8, true, 24);
    add(Name::OutOrdersDone, out[2], OUT + 0x2030, 9, false, 25);
    let idle = KEEPER + of(0x860, 0x870);
    add(Name::Idle, idle, KEEPER + 0x30B0, 2, true, 104);
    let given_back = KEEPER + of(0x1D8, 0x1E8);
    add(Name::GivenBack, given_back, KEEPER + 0x3018, 8, true, 105);
    for one in 0..5 {
        let set = KEEPER + of(0x910, 0x920) + one * 0x58;
        let pointer = KEEPER + 0x30C0 + one * 8;
        add(Name::Released(one), set, pointer, 8, false, 106 + one);
    }
    for one in 0..9 {
        let out = of(0xA0_0000, 0x1B8_0000) + one * 0x2000;
        let into = out + 0x1000;
        add(Name::EngineOut(one), out, out + 0x400, 4, true, 32 + one);
        let room = Name::EngineRoom(one);
        add(room, into, into + 0x400, 2, true, 56 + one);
        let done = Name::EngineIn(one);
        add(done, into + 0x58, into + 0x408, 4, false, 80 + one);
    }
    all
}

/// Those of the last one: where it is set, where its pointers are, the size of its elements, whether it
/// is the computer that puts, and its number.
fn last_places() -> Vec<Place> {
    let mut all = vec![
        (Name::Wrong, 0xA3_88A4, 0xA3_B088, 8, false, 0),
        (Name::Again, 0xA3_8304, 0xA3_B028, 8, true, 16),
        (Name::Orders, 0xA3_828C, 0xA3_B020, 12, true, 20),
        (Name::OrdersDone, 0xA3_8A84, 0xA3_B0A8, 28, false, 21),
        (Name::Out, 0xA4_4900, 0xA4_6000, 8, true, 24),
        (Name::Idle, 0xA3_4D3C, 0xA3_70B8, 2, true, 120),
        (Name::GivenBack, 0xA3_437C, 0xA3_7010, 8, true, 121),
    ];
    for one in 0..8 {
        let set = 0xA3_84E4 + one * 0x78;
        let pointer = 0xA3_B048 + one * 8;
        all.push((Name::In(one), set, pointer, 8, false, 1 + one));
        let set = 0xA3_4E08 + one * 0x78;
        let pointer = 0xA3_70C8 + one * 8;
        all.push((Name::Released(one), set, pointer, 8, false, 128 + one));
    }
    for one in 0..9 {
        let out = 0x1B8_0000 + one * 0x2000;
        let into = out + 0x1000;
        all.push((Name::EngineOut(one), out, out + 0x400, 4, true, 64 + one));
        let room = Name::EngineRoom(one);
        all.push((room, into, into + 0x400, 2, true, 81 + one));
        let done = Name::EngineIn(one);
        all.push((done, into + 0x58, into + 0x408, 4, false, 100 + one));
    }
    let all = all.into_iter();
    all.map(|(name, set, pointer, entry, is_out, number)| Place {
        name,
        set,
        pointer,
        entry,
        is_out,
        number,
    })
    .collect()
}

impl Fake {
    pub(super) fn write_ring(&mut self, register: u32, value: u32) {
        const WORKS: u32 = 1 << 6;
        assert!(self.has_program(), "nobody listens to {register:#x}");
        self.registers.insert(register, value);
        let places = places(self.kind);
        for place in places {
            if register == place.set + 0x10 {
                assert_eq!(value & WORKS, WORKS);
                return self.open_ring(&place, value);
            }
            let pointer = place.pointer + if place.is_out { 0 } else { 4 };
            if register == pointer {
                if let Some(ring) = self.rings.get(&place.name) {
                    assert!(value < ring.size && value.is_multiple_of(ring.entry));
                    self.ring(place.name);
                } else {
                    assert_eq!(value, 0, "{:?} is not there yet", place.name);
                }
                return;
            }
        }
    }

    fn open_ring(&mut self, place: &Place, how: u32) {
        const WITHOUT_COUNT: u32 = 1 << 1;
        let register = |at: u32| self.register(place.set + at);
        let (at, size) = (register(0), register(4) >> 8);
        assert_eq!(register(4) & 0xFF, 0, "it does not have so much memory");
        assert_eq!(at % 8, 0);
        assert!(size != 0 && size % place.entry == 0 && size < 1 << 20);
        let about = if place.is_out {
            place.entry
        } else {
            place.number << 8 | place.entry
        };
        assert_eq!(register(8), about, "{:?}", place.name);
        assert_eq!(how & WITHOUT_COUNT != 0, place.is_out);
        let has_no_number = self.kind == Kind::Last && place.name == Name::Idle;
        assert_eq!(how & 1 != 0, has_no_number, "{:?}", place.name);
        let says = if place.is_out { 0x1C } else { 0x14 };
        let says = match place.name {
            Name::Idle => None,
            _ => {
                assert_eq!(register(says + 4), 0);
                Some(register(says))
            }
        };
        let pointer = place.pointer + if place.is_out { 0 } else { 4 };
        assert_eq!(self.register(place.pointer), 0);
        assert_eq!(self.register(place.pointer + 4), 0);
        let ring = Ring {
            at,
            size,
            entry: place.entry,
            own: 0,
            says,
            pointer: Pointer::Register(pointer),
            is_out: place.is_out,
        };
        self.add_ring(place.name, ring);
    }

    pub fn add_ring(&mut self, name: Name, ring: Ring) {
        // It has to be empty, and not to share its place with another one.
        let all = self.load(ring.at, ring.size as usize * 4);
        assert!(all.iter().all(|&one| one == 0), "{name:?} is not clean");
        let end = |one: &Ring| one.at + one.size * 4;
        for (other, one) in &self.rings {
            assert!(
                end(one) <= ring.at || end(&ring) <= one.at,
                "{name:?} over {other:?}"
            );
            assert!(one.says.is_none() || one.says != ring.says);
        }
        if let Some(says) = ring.says {
            assert_eq!(self.known(says), 0);
        }
        assert!(
            self.rings.insert(name, ring).is_none(),
            "{name:?} was there"
        );
    }

    fn pointer(&self, ring: &Ring) -> u32 {
        match ring.pointer {
            Pointer::Register(register) => self.register(register),
            Pointer::Memory(address) => self.known(address),
        }
    }

    /// The next thing that the computer has put.
    pub fn take(&mut self, name: Name) -> Option<Vec<u32>> {
        let ring = self.rings.get(&name)?.clone();
        assert!(ring.is_out);
        if self.pointer(&ring) == ring.own {
            return None;
        }
        let element = self.load(ring.at + ring.own * 4, ring.entry as usize * 4);
        let own = (ring.own + ring.entry) % ring.size;
        self.rings.get_mut(&name).unwrap().own = own;
        if let Some(says) = ring.says {
            self.save(says, &own.to_le_bytes());
        }
        Some(words(&element))
    }

    /// Puts something for the computer. False if there is no room.
    pub fn put(&mut self, name: Name, element: &[u32]) -> bool {
        let Some(ring) = self.rings.get(&name).cloned() else {
            return false;
        };
        assert!(!ring.is_out);
        let own = (ring.own + ring.entry) % ring.size;
        if self.pointer(&ring) == own {
            return false;
        }
        let mut element = element.to_vec();
        element.resize(ring.entry as usize, 0);
        self.save(ring.at + ring.own * 4, &bytes(&element));
        self.rings.get_mut(&name).unwrap().own = own;
        self.save(ring.says.unwrap(), &own.to_le_bytes());
        true
    }
}
