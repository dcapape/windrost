//! What the program of the chip is told, in its two dialects, and what it answers.

use super::{Kind, half, word, words};
use wifi::Mac;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dialect {
    Tagged,
    Plain,
}

/// A channel: its frequency, that of the middle, how it is used, what it allows, and the power.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Channel {
    pub frequency: u32,
    pub middle: u32,
    pub mode: u8,
    pub allows: u32,
    pub power: [u8; 6],
}

#[derive(Clone, PartialEq, Debug)]
pub struct Entered {
    pub mac: Mac,
    pub number: u32,
    pub flags: u32,
    pub abilities: u32,
    pub listens: u32,
    pub faster: u32,
    pub in_a_row: u32,
    pub pause: u32,
    pub speed_flags: u32,
    pub speeds: Vec<u8>,
    pub faster_speeds: Vec<u8>,
    pub antennas: u32,
    pub fastest: u32,
    pub mode: u32,
    pub fastest_speeds: [u32; 4],
}

#[derive(Clone, PartialEq, Debug)]
pub struct Installed {
    pub mac: Mac,
    pub number: u32,
    pub flags: u32,
    pub cipher: u32,
    pub signatures: [u32; 2],
    pub data: Vec<u8>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Search {
    pub number: u32,
    pub events: u32,
    /// How long it is in each channel, asking and listening, and in its network.
    pub times: [u32; 4],
    pub longest: u32,
    pub how: u32,
    pub channels: Vec<u32>,
    pub name: Vec<u8>,
    pub elements: Vec<u8>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Order {
    Init {
        lent: Vec<[u32; 3]>,
        puts_in_order: bool,
    },
    OwnAddress(Mac),
    SetCard(u32, u32),
    SetOwn(u32, u32),
    SetPeer(Mac, u32, u32),
    Rules([u32; 5]),
    Channels(Vec<Channel>),
    Create(Mac),
    Delete,
    KeepQuiet,
    SavePower(bool),
    SavePowerHow(u32, u32),
    Start {
        is_again: bool,
        interval: u32,
        every: u32,
        channel: Channel,
    },
    Up(u32, Mac),
    Down,
    Stop,
    CreatePeer(Mac),
    DeletePeer(Mac),
    Enter(Entered),
    Waits([[u32; 4]; 4]),
    Install(Installed),
    Search(Search),
    StopSearch(u32),
    Echo(u32),
}

fn address(data: &[u8]) -> Mac {
    assert_eq!(data[6..8], [0, 0]);
    data[..6].try_into().unwrap()
}

fn channel(data: &[u8]) -> Channel {
    assert_eq!((data.len(), word(data, 8)), (24, 0));
    assert_eq!(data[22..], [0, 0]);
    Channel {
        frequency: word(data, 0),
        middle: word(data, 4),
        // They share the same number.
        mode: data[12] & 0x3F,
        allows: word(data, 12) >> 6 << 6,
        power: data[16..22].try_into().unwrap(),
    }
}

/// The parts of the first dialect, which have to be exact.
pub fn parts(mut data: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut all = Vec::new();
    while !data.is_empty() {
        let (size, tag) = (usize::from(half(data, 0)), half(data, 2));
        assert_eq!(size % 4, 0);
        all.push((tag, data[4..4 + size].to_vec()));
        data = &data[4 + size..];
    }
    all
}

pub fn part(tag: u16, body: &[u8]) -> Vec<u8> {
    let mut part = (body.len() as u16).to_le_bytes().to_vec();
    part.extend(tag.to_le_bytes());
    part.extend(body);
    part
}

/// The only network interface has the number zero, which is in the first place.
fn own(data: &[u8]) -> &[u8] {
    assert_eq!(word(data, 0), 0);
    &data[4..]
}

fn key(data: &[u8], key: &[u8]) -> Installed {
    let data = own(data);
    // The counts are left at zero.
    assert!(data[20..76].iter().all(|&one| one == 0));
    assert_eq!((data.len(), word(data, 76)), (88, key.len() as u32));
    Installed {
        mac: address(data),
        number: word(data, 8),
        flags: word(data, 12),
        cipher: word(data, 16),
        signatures: [word(data, 80), word(data, 84)],
        data: key.into(),
    }
}

fn entered(data: &[u8]) -> Entered {
    let all = words(&data[8..48]);
    // The interface, and that it has not been there before.
    assert_eq!(all[..2], [0, 1]);
    Entered {
        mac: address(data),
        number: all[2],
        flags: all[3],
        abilities: all[4],
        listens: all[5],
        faster: all[6],
        in_a_row: all[7],
        pause: all[8],
        speed_flags: all[9],
        speeds: Vec::new(),
        faster_speeds: Vec::new(),
        antennas: 0,
        fastest: 0,
        mode: 0,
        fastest_speeds: [0; 4],
    }
}

/// What is common to all the searches.
fn search(data: &[u8]) -> Search {
    let all = words(data);
    assert_eq!((all[0] >> 12, all[1] >> 12), (0xA, 0xA));
    assert_eq!(all[2..4], [0, 1]);
    assert_eq!(all[9..12], [0; 3]);
    Search {
        number: all[0],
        events: all[4],
        times: all[5..9].try_into().unwrap(),
        longest: all[12],
        how: all[14],
        channels: Vec::new(),
        name: Vec::new(),
        elements: Vec::new(),
    }
}

fn name(data: &[u8]) -> Vec<u8> {
    assert_eq!(data.len(), 36);
    let (name, rest) = data[4..].split_at(word(data, 0) as usize);
    assert!(rest.iter().all(|&one| one == 0));
    name.into()
}

fn waits(all: &[u32]) -> [[u32; 4]; 4] {
    let mut waits = [[0; 4]; 4];
    for (wait, own) in waits.iter_mut().zip(all.chunks(6)) {
        wait.copy_from_slice(&own[..4]);
        assert_eq!(own[4..], [0, 0]);
    }
    waits
}

impl Order {
    pub fn read(kind: Kind, number: u32, data: &[u8]) -> Self {
        match kind.dialect() {
            Dialect::Tagged => Self::read_tagged(number, &parts(data)),
            Dialect::Plain => Self::read_plain(number, data),
        }
    }

    fn read_tagged(number: u32, parts: &[(u16, Vec<u8>)]) -> Self {
        let tags: Vec<u16> = parts.iter().map(|one| one.0).collect();
        let is = |expected: &[u16]| assert_eq!(tags, expected, "in {number:#x}");
        let first = &parts[0].1;
        let one = |tag: u16, size: usize| {
            is(&[tag]);
            assert_eq!(first.len(), size, "in {number:#x}");
            words(first)
        };
        match number {
            0x1 => {
                is(&[0x4A, 0x4B, 0x12]);
                let start = words(first);
                assert_eq!(start[..6], [0x0100_0000, 53, 0x5F41_4351, 0x4C4D, 0, 0]);
                let how = words(&parts[1].1);
                assert_eq!(how.len(), 44);
                // The frames come as those of 802.11, and with places for all that it is asked.
                assert_eq!((how[13], how[0], how[1]), (1, 4, 33));
                assert_eq!((how[4], how[5], how[28]), (2, 66, 1024 + 32));
                let lent = self::parts(&parts[2].1);
                assert_eq!(lent.len(), start[6] as usize);
                let lent = lent.iter().map(|(tag, one)| {
                    let one = words(one);
                    assert_eq!((*tag, one.len(), one[3]), (0x4C, 4, 0));
                    [one[0], one[1], one[2]]
                });
                Self::Init {
                    lent: lent.collect(),
                    puts_in_order: how[2] == 4 && how[3] == 4,
                }
            }
            0x4003 => {
                let all = one(0x52, 12);
                assert_eq!(all[0], 0);
                Self::SetCard(all[1], all[2])
            }
            0x4001 => {
                let all = one(0x51, 24);
                assert_eq!(all[0], 0);
                Self::Rules(all[1..].try_into().unwrap())
            }
            0x3003 => {
                is(&[0x4F, 0x12]);
                let all = self::parts(&parts[1].1);
                assert_eq!(word(first, 0), all.len() as u32);
                let all = all.iter().map(|(tag, one)| {
                    assert_eq!(*tag, 0x50);
                    channel(one)
                });
                Self::Channels(all.collect())
            }
            0x5001 => {
                assert_eq!(one(0x56, 20)[..3], [0, 2, 0]);
                Self::Create(address(&first[12..]))
            }
            0x5002 => {
                assert_eq!(one(0x57, 4), [0]);
                Self::Delete
            }
            0x5003 | 0x5004 => {
                is(&[0x58, 0x50, 0x12]);
                let all = words(first);
                assert_eq!((all.len(), all[0], all[1], all[4]), (18, 0, 0, 0));
                assert_eq!(all[5..], [0; 13]);
                assert!(parts[2].1.is_empty());
                Self::Start {
                    is_again: number == 0x5004,
                    interval: all[2],
                    every: all[3],
                    channel: channel(&parts[1].1),
                }
            }
            0x5005 => {
                let all = one(0x5C, 16);
                Self::Up(all[1], address(&own(first)[4..]))
            }
            0x5006 => {
                assert_eq!(one(0x5D, 4), [0]);
                Self::Stop
            }
            0x5007 => {
                assert_eq!(one(0x5E, 4), [0]);
                Self::Down
            }
            0x5008 => {
                let all = one(0x5F, 12);
                assert_eq!(all[0], 0);
                Self::SetOwn(all[1], all[2])
            }
            0x5009 => {
                is(&[0x60, 0x11]);
                Self::Install(key(first, &parts[1].1))
            }
            0x500D => {
                let all = one(0xC7, 4 + 4 * 28);
                assert_eq!(all[0], 0);
                let each = all[1..].chunks(7).flat_map(|one| {
                    assert_eq!(one[0], 0);
                    one[1..].to_vec()
                });
                Self::Waits(waits(&each.collect::<Vec<_>>()))
            }
            0x6001 => {
                assert_eq!(one(0x61, 16)[3], 0);
                Self::CreatePeer(address(own(first)))
            }
            0x6002 => {
                one(0x62, 12);
                Self::DeletePeer(address(own(first)))
            }
            0x6004 => {
                let all = one(0x64, 20);
                Self::SetPeer(address(own(first)), all[3], all[4])
            }
            0x6005 => {
                is(&[0x65, 0x11, 0x11, 0x66]);
                assert_eq!(first.len(), 48 + 7 * 4);
                let rest = words(&first[48..]);
                assert_eq!(rest[3..5], [0, 0]);
                let list = |at: usize, count: u32| {
                    let all = &parts[at].1;
                    assert_eq!(all.len(), (count as usize).next_multiple_of(4));
                    all[..count as usize].to_vec()
                };
                Self::Enter(Entered {
                    speeds: list(1, rest[5]),
                    faster_speeds: list(2, rest[6]),
                    antennas: rest[0],
                    fastest: rest[1],
                    mode: rest[2],
                    fastest_speeds: words(&parts[3].1).try_into().unwrap(),
                    ..entered(first)
                })
            }
            0x9001 => {
                let all = one(0x6C, 8);
                assert!(all[0] == 0 && all[1] < 2);
                Self::SavePower(all[1] == 1)
            }
            0x9002 => {
                let all = one(0x6D, 12);
                assert_eq!(all[0], 0);
                Self::SavePowerHow(all[1], all[2])
            }
            0x1_C005 => {
                is(&[0x7F, 0x80]);
                // It is on, but it never says anything.
                assert_eq!(words(first), [0, 1, 1, 0]);
                assert_eq!(parts[1].1, [0; 16]);
                Self::KeepQuiet
            }
            0x1_D001 => Self::Echo(one(0x95, 4)[0]),
            0x3001 => {
                is(&[0x4D, 0x10, 0x13, 0x13, 0x11]);
                let rest = words(&first[60..84]);
                assert_eq!(first.len(), 100);
                assert_eq!(first[84..], [0; 16]);
                let channels = words(&parts[1].1);
                assert_eq!(rest[..4], [0, channels.len() as u32, 1, 1]);
                assert_eq!(rest[5], 3);
                assert_eq!(parts[3].1, [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0]);
                let size = rest[4] as usize;
                assert_eq!(parts[4].1.len(), size.next_multiple_of(4));
                Self::Search(Search {
                    channels,
                    name: name(&parts[2].1),
                    elements: parts[4].1[..size].into(),
                    ..search(&first[..60])
                })
            }
            0x3002 => {
                let all = one(0x4E, 16);
                assert_eq!((all[0], all[2], all[3]), (0xA001, 0, 0));
                Self::StopSearch(all[1])
            }
            _ => panic!("{number:#x} is not known"),
        }
    }

    fn read_plain(number: u32, data: &[u8]) -> Self {
        let all = || words(data);
        let is = |size: usize| assert_eq!(data.len(), size, "in {number:#x}");
        match number {
            0xA000 => {
                let all = all();
                assert_eq!((all[0], all[1], all[11]), (16, 144, 1));
                assert_eq!(all[33], 1);
                assert_eq!(all.len(), 35 + all[34] as usize * 3);
                let lent = all[35..].chunks(3).map(|one| one.try_into().unwrap());
                Self::Init {
                    lent: lent.collect(),
                    puts_in_order: false,
                }
            }
            0x900C => {
                is(8);
                Self::OwnAddress(address(data))
            }
            0x9006 => {
                is(8);
                Self::SetCard(all()[0], all()[1])
            }
            0x9004 => {
                is(24);
                assert_eq!(all()[5], 0);
                Self::Rules(all()[..5].try_into().unwrap())
            }
            0x9002 => {
                let count = word(data, 0) as usize;
                is(4 + count * 24);
                Self::Channels(data[4..].chunks(24).map(channel).collect())
            }
            0x9010 => {
                is(20);
                assert_eq!(all()[..3], [0, 2, 0]);
                Self::Create(address(&data[12..]))
            }
            0x9011 => {
                assert_eq!(all(), [0]);
                Self::Delete
            }
            0x9012 | 0x9013 => {
                is(24 + 72 + 32);
                let rest = words(&data[24..]);
                assert_eq!((rest[0], rest[1]), (0, 0));
                assert_eq!(rest[4..], [0; 22]);
                Self::Start {
                    is_again: number == 0x9013,
                    interval: rest[2],
                    every: rest[3],
                    channel: channel(&data[..24]),
                }
            }
            0x9014 => {
                is(16);
                Self::Up(all()[1], address(&own(data)[4..]))
            }
            0x9015 => {
                assert_eq!(all(), [0]);
                Self::Stop
            }
            0x9016 => {
                assert_eq!(all(), [0]);
                Self::Down
            }
            0x9019 => {
                is(12);
                assert_eq!(all()[0], 0);
                Self::SetOwn(all()[1], all()[2])
            }
            0x901A => Self::Install(key(&data[..92], &data[92..])),
            0x9009 => {
                is(4 * 24);
                Self::Waits(waits(&all()))
            }
            0x901C => {
                is(16);
                assert_eq!(all()[3], 0);
                Self::CreatePeer(address(own(data)))
            }
            0x901D => {
                is(12);
                Self::DeletePeer(address(own(data)))
            }
            0x901F => {
                is(20);
                Self::SetPeer(address(own(data)), all()[3], all()[4])
            }
            0x9020 => {
                const LIST: usize = 4 + 132;
                is(48 + 2 * LIST + 12 + 16 + 4);
                let list = |at: usize| {
                    let (own, rest) = data[at + 4..at + LIST].split_at(word(data, at) as usize);
                    assert!(rest.iter().all(|&one| one == 0));
                    own.to_vec()
                };
                let rest = words(&data[48 + 2 * LIST..]);
                Self::Enter(Entered {
                    speeds: list(48),
                    faster_speeds: list(48 + LIST),
                    antennas: rest[0],
                    fastest: rest[1],
                    mode: rest[2],
                    fastest_speeds: rest[3..7].try_into().unwrap(),
                    ..entered(data)
                })
            }
            0x9030 => {
                is(8);
                assert!(all()[0] == 0 && all()[1] < 2);
                Self::SavePower(all()[1] == 1)
            }
            0x9031 => {
                is(12);
                assert_eq!(all()[0], 0);
                Self::SavePowerHow(all()[1], all()[2])
            }
            0x9003 => {
                is(4);
                Self::Echo(all()[0])
            }
            0x9000 => {
                let mut one = search(&data[..60]);
                let mut rest = &data[60..];
                for expected in 1..=4 {
                    let (tag, count) = (word(rest, 0), word(rest, 4) as usize);
                    assert_eq!(tag, expected);
                    rest = &rest[8..];
                    let size = match tag {
                        1 => count * 4,
                        2 => count * 36,
                        3 => count * 8,
                        _ => count.next_multiple_of(4),
                    };
                    let (own, more) = rest.split_at(size);
                    rest = more;
                    match tag {
                        1 => one.channels = words(own),
                        2 => one.name = name(own),
                        3 => assert_eq!(own, [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0]),
                        _ => one.elements = own[..count].into(),
                    }
                }
                assert!(rest.is_empty());
                Self::Search(one)
            }
            0x9001 => {
                is(16);
                assert_eq!((all()[0], all()[2], all()[3]), (0xA001, 0, 0));
                Self::StopSearch(all()[1])
            }
            _ => panic!("{number:#x} is not known"),
        }
    }
}
