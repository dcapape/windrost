//! What the program of the chip is told. The sizes and the places are those of the structures of the
//! guide.

use super::{half, word, words};
use wifi::Mac;

/// A channel: its frequency, that of the middle, how it is used, what it allows, and the power.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Channel {
    pub frequency: u32,
    pub middle: u32,
    pub mode: u32,
    pub allows: u32,
    pub power: u32,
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
    pub fastest_speeds: [u32; 5],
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
        antennas: u32,
    },
    UseBoth,
    Maker(u32),
    MindRadars,
    GiveApart,
    SetCard(u32, u32),
    SetOwn(u32, u32),
    SetPeer(Mac, u32, u32),
    Channels(Vec<Channel>),
    Create(Mac, Vec<[u32; 3]>),
    SavePower(bool),
    SavePowerHow(u32, u32),
    Start {
        is_again: bool,
        interval: u32,
        every: u32,
        flags: u32,
        antennas: [u32; 2],
        channel: Channel,
    },
    Up(u32, Mac),
    Down,
    Stop,
    CreatePeer(Mac),
    DeletePeer(Mac),
    Queue {
        mac: Mac,
        priority: u32,
        place: u32,
        size: u32,
    },
    Enter(Entered),
    Waits([[u32; 4]; 4]),
    Install(Installed),
    Search(Search),
    StopSearch(u32),
    Send {
        number: u32,
        place: u32,
        size: u32,
        seen: Vec<u8>,
    },
}

fn address(data: &[u8]) -> Mac {
    assert_eq!(data[6..8], [0, 0]);
    data[..6].try_into().unwrap()
}

fn channel(data: &[u8]) -> Channel {
    let all = words(data);
    assert_eq!((all.len(), all[2]), (6, 0));
    // The most, and the most of the country.
    let power = all[4] >> 8 & 0xFF;
    assert_eq!((all[4], all[5]), (power << 8 | power << 16, power << 8));
    Channel {
        frequency: all[0],
        middle: all[1],
        // They share the same number.
        mode: all[3] & 0x3F,
        allows: all[3] >> 6 << 6,
        power,
    }
}

/// The parts of something, which have to be exact.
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

fn entered(is_last: bool, data: &[u8], rest: [&[u8]; 3]) -> Entered {
    assert_eq!(data.len(), if is_last { 244 } else { 160 });
    let mut all = words(&data[8..]);
    if is_last {
        // No part of the channel is left out.
        assert_eq!(all[42], !0);
        all[42] = 0;
    }
    // The interface, and that it has not been there before.
    assert_eq!(all[..2], [0, 1]);
    // Nothing of 802.11ax.
    assert_eq!(all[13..15], [0, 0]);
    assert!(all[17..].iter().all(|&one| one == 0));
    let list = |bytes: &[u8], count: u32| {
        assert_eq!(bytes.len(), (count as usize).next_multiple_of(4));
        bytes[..count as usize].to_vec()
    };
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
        antennas: all[10],
        fastest: all[11],
        mode: all[12],
        speeds: list(rest[0], all[15]),
        faster_speeds: list(rest[1], all[16]),
        fastest_speeds: words(rest[2]).try_into().unwrap(),
    }
}

fn key(data: &[u8], key: &[u8]) -> Installed {
    assert_eq!(data.len(), 100);
    let data = own(data);
    // The counts are left at zero.
    assert!(data[20..76].iter().all(|&one| one == 0));
    assert_eq!(word(data, 76), key.len() as u32);
    assert_eq!(data[88..], [0; 8]);
    Installed {
        mac: address(data),
        number: word(data, 8),
        flags: word(data, 12),
        cipher: word(data, 16),
        signatures: [word(data, 80), word(data, 84)],
        data: key.into(),
    }
}

fn name(data: &[u8]) -> Vec<u8> {
    assert_eq!(data.len(), 36);
    let (name, rest) = data[4..].split_at(word(data, 0) as usize);
    assert!(rest.iter().all(|&one| one == 0));
    name.into()
}

impl Order {
    pub fn read(is_last: bool, number: u32, data: &[u8]) -> Self {
        let parts = parts(data);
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
                is(&[74, 75, 18]);
                assert_eq!((first.len(), word(first, 24)), (28, 0));
                let how = words(&parts[1].1);
                assert_eq!(how.len(), 72);
                // As many of each thing as it really has.
                assert_eq!((how[0], how[1], how[5]), (4, 16, 32));
                // The frames come as those of 802.11, and in the size of what is lent to it.
                assert_eq!((how[13], how[21]), (1, 1024));
                // More information of the channels, and the part of the card in each order.
                let more = if is_last { 1 << 18 } else { 0 };
                assert_eq!((how[43], how[53]), (1 << 5 | more, 1));
                assert_eq!(how[7], how[8]);
                let rest = if is_last {
                    // The way of saying who is there, and what it has said that it can do.
                    let flags = 1 << 9 | 1 << 18 | 1 << 4 | 1 << 22;
                    vec![
                        0,
                        0,
                        1,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        flags,
                        1 << 4,
                        0,
                        0,
                        0,
                    ]
                } else {
                    vec![0; 18]
                };
                assert_eq!(how[54..], rest);
                Self::Init { antennas: how[7] }
            }
            0x401E => {
                assert_eq!(one(515, 12), [0, 1, 0]);
                Self::UseBoth
            }
            0x3006 => Self::Maker(one(349, 4)[0]),
            0xA005 => {
                assert_eq!(one(592, 4), [0]);
                Self::MindRadars
            }
            0x1_D010 => {
                let all = one(426, 4 * 19);
                assert_eq!((all[0], all[1], all[18]), (0, 0, 0));
                Self::GiveApart
            }
            0x4003 => {
                let all = one(82, 12);
                assert_eq!(all[0], 0);
                Self::SetCard(all[1], all[2])
            }
            0x3003 => {
                is(&[79, 18]);
                let all = self::parts(&parts[1].1);
                assert_eq!(words(first), [all.len() as u32, 0, 0]);
                let all = all.iter().map(|(tag, one)| {
                    assert_eq!(*tag, 80);
                    channel(one)
                });
                Self::Channels(all.collect())
            }
            0x5001 => {
                is(&[86, 18]);
                let mut all = words(first);
                if is_last {
                    // It is alone, and it is counted in the first place.
                    assert_eq!(all[7..], [1, 0, 1, 0]);
                    all.truncate(9);
                    all[7] = 0;
                }
                assert_eq!((all.len(), &all[..3]), (9, &[0, 2, 0][..]));
                let antennas = self::parts(&parts[1].1);
                assert_eq!((all[5] as usize, &all[6..]), (antennas.len(), &[0; 3][..]));
                let antennas = antennas.iter().map(|(tag, one)| {
                    assert_eq!(*tag, 411);
                    words(one).try_into().unwrap()
                });
                Self::Create(address(&first[12..]), antennas.collect())
            }
            0x5003 | 0x5004 => {
                is(&[88, 80, 18]);
                let mut all = words(first);
                if is_last {
                    // It is alone, and it uses the whole channel.
                    assert_eq!(all[24..], [1, 0, 0, !0]);
                    all.truncate(26);
                    all[24] = 0;
                }
                assert_eq!((all.len(), all[0], all[1]), (26, 0, 0));
                assert_eq!((&all[5..18], &all[20..]), (&[0; 13][..], &[0; 6][..]));
                assert!(parts[2].1.is_empty());
                Self::Start {
                    is_again: number == 0x5004,
                    interval: all[2],
                    every: all[3],
                    flags: all[4],
                    antennas: [all[18], all[19]],
                    channel: channel(&parts[1].1),
                }
            }
            0x5005 => {
                let all = one(92, 32);
                assert_eq!(all[4..], [0; 4]);
                Self::Up(all[1], address(&own(first)[4..]))
            }
            0x5006 => {
                assert_eq!(one(93, 4), [0]);
                Self::Stop
            }
            0x5007 => {
                assert_eq!(one(94, 4), [0]);
                Self::Down
            }
            0x5008 => {
                let all = one(95, 12);
                assert_eq!(all[0], 0);
                Self::SetOwn(all[1], all[2])
            }
            0x5009 => {
                is(&[96, 17]);
                Self::Install(key(first, &parts[1].1))
            }
            0x500D => {
                let all = one(199, 120);
                assert_eq!((all[0], all[29]), (0, 0));
                let mut waits = [[0; 4]; 4];
                for (wait, own) in waits.iter_mut().zip(all[1..].chunks(7)) {
                    assert_eq!(own[0], 199 << 16 | 24);
                    wait.copy_from_slice(&own[1..5]);
                    assert_eq!(own[5..], [0, 0]);
                }
                Self::Waits(waits)
            }
            0x6001 => {
                if is_last {
                    is(&[97, 18]);
                    assert_eq!((first.len(), &first[12..]), (28, &[0; 16][..]));
                    // It does not use several channels at once.
                    assert_eq!(parts[1].1, part(981, &[0; 4]));
                } else {
                    assert_eq!(one(97, 16)[3], 0);
                }
                Self::CreatePeer(address(own(first)))
            }
            0x6002 => {
                one(98, 12);
                Self::DeletePeer(address(own(first)))
            }
            0x6004 => {
                let all = one(100, 20);
                Self::SetPeer(address(own(first)), all[3], all[4])
            }
            0x6005 => {
                if is_last {
                    is(&[101, 17, 17, 102, 18, 18, 18, 18, 18, 18, 18, 18, 18]);
                } else {
                    is(&[101, 17, 17, 102, 18]);
                }
                assert!(parts[4..].iter().all(|one| one.1.is_empty()));
                let rest = [1, 2, 3].map(|at| &parts[at].1[..]);
                Self::Enter(entered(is_last, first, rest))
            }
            0x6013 => {
                let all = one(549, 36);
                assert_eq!((all[5], all[6], all[7]), (0, all[3], 1));
                Self::Queue {
                    mac: address(own(first)),
                    priority: all[3],
                    place: all[4],
                    size: all[8],
                }
            }
            0x9001 => {
                let all = one(108, 8);
                assert!(all[0] == 0 && all[1] < 2);
                Self::SavePower(all[1] == 1)
            }
            0x9002 => {
                let all = one(109, 12);
                assert_eq!(all[0], 0);
                Self::SavePowerHow(all[1], all[2])
            }
            0x3001 => {
                is(&[77, 16, 19, 19, 17]);
                let all = words(first);
                assert_eq!((all.len(), all[2]), (39, 0));
                assert_eq!((all[0] >> 12, all[9], all[10], all[11]), (0xA, 0, 0, 0));
                let channels = words(&parts[1].1);
                assert_eq!(all[16..19], [channels.len() as u32, 1, 1]);
                // Neither another address nor what is of 6 GHz.
                assert!(all[21..36].iter().all(|&one| one == 0));
                assert_eq!(parts[3].1, [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0]);
                let size = all[19] as usize;
                assert_eq!(parts[4].1.len(), size.next_multiple_of(4));
                Self::Search(Search {
                    number: all[0],
                    events: all[4],
                    times: all[5..9].try_into().unwrap(),
                    longest: all[12],
                    how: all[14],
                    channels,
                    name: name(&parts[2].1),
                    elements: parts[4].1[..size].into(),
                })
            }
            0x3002 => {
                let all = one(78, 20);
                assert_eq!((all[0], &all[2..]), (1, &[0, 0, 0][..]));
                Self::StopSearch(all[1])
            }
            0x7008 => {
                is(&[422, 17]);
                let all = words(first);
                assert_eq!((all.len(), all[0], all[2], all[4]), (8, 0, 0, 0));
                assert_eq!((all[6], all[7]), (all[5].min(64), 0));
                let size = all[6] as usize;
                assert_eq!(parts[1].1.len(), size.next_multiple_of(4));
                Self::Send {
                    number: all[1],
                    place: all[3],
                    size: all[5],
                    seen: parts[1].1[..size].into(),
                }
            }
            _ => panic!("{number:#x} is not known"),
        }
    }
}
