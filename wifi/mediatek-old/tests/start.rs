//! Turning the chip on: its program, what it has written inside and its registers.

mod fake;

use fake::board::{BY_PCI, Board};
use fake::{BY_USB, Card, OWN, Reach, Wire, off, patch, program, started};
use std::fmt::Debug;
use wifi_mediatek_old::pci::Pci;
use wifi_mediatek_old::usb::Usb;
use wifi_mediatek_old::{CONFIG, Failure, Step, Way};

fn starts_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let (mut chip, fake) = started::<L>(card);
        assert_eq!((chip.step(), chip.mac()), (Step::Ready, OWN));
        chip.identify().unwrap();
        let own = fake.borrow();
        assert_eq!((own.times_on, own.times_corrected), (1, 1), "{card:x?}");
        assert!(!own.is_taken);
        assert_eq!(own.channels, [(false, 1, 0)]);
        // Who it is, and that nobody else is known.
        let mac = [0x1008, 0x100C, 0x1010, 0x1014].map(|at| own.register(at));
        assert_eq!(mac, [0, 0x00FF_0100, 0, 0x003F_0100]);
        assert_eq!(own.network(), [0; 4]);
        assert_eq!(own.register(0x1004), 0b1100);
        assert_eq!(own.register(0x1400), 0x1_5F97);
        assert_eq!(
            own.configs,
            1 << 31 | u32::from(card.first >> 8) | u32::from(card.second & 0xFF) << 8
        );
        // Only looking, it does not adjust what is sent.
        assert_eq!(own.measured, [(1, 0), (3, 1), (4, 0)]);
        assert_eq!(own.gains, Some((1, 0x8585_8384)));
        let place = if L::WAY == Way::Usb { CONFIG } else { 0 };
        assert_eq!(own.register(place | 0x114) >> 8 & 0x7F, 0x22 - 3);
        assert_eq!(own.register(0x11C), 0x5C1F_EE80);
        drop(own);

        let abilities = chip.abilities();
        assert_eq!(abilities.len(), 1 + usize::from(card.has_five()));
        assert_eq!(abilities[0].1[..2], [45, 26]);
        // Two antennas.
        assert_eq!(abilities[0].1[5..8], [0xFF, 0xFF, 0]);
        if let Some((_, five)) = abilities.get(1) {
            let has_ac = five.windows(2).any(|two| two == [191, 12]);
            assert_eq!(has_ac, card.has_ac());
        }
        chip.stop();
        assert_eq!(fake.borrow().register(0x80) & 0b11, 0);
        assert!(!fake.borrow().is_working);
        // And again.
        chip.start(&patch(), &program()).unwrap();
        assert_eq!(fake.borrow().times_on, 2);
        // What corrects it was still there.
        let again = u32::from(card.is_7612());
        assert_eq!(fake.borrow().times_corrected, 1 + again);
    }
}

#[test]
fn starts() {
    starts_by::<Usb<Wire>>();
    starts_by::<Pci<Board>>();
}

fn what_is_not_right_by<L: Reach>()
where
    L::Error: Debug,
{
    let card = L::CARDS[0];
    let (patch, program) = (patch(), program());
    for (one, other) in [
        (&[][..], &program[..]),
        (&patch, &[]),
        (&program, &patch),
        (&patch[..patch.len() - 1], &program),
        (&patch, &program[..program.len() - 4]),
        (&patch[..30], &program),
    ] {
        let (mut chip, fake) = off::<L>(card);
        let failure = chip.start(one, other).unwrap_err();
        assert!(matches!(failure, Failure::File), "{failure:?}");
        assert_eq!(fake.borrow().times_corrected, 0);
    }

    // Those of another family, and those that nobody knows, are not touched.
    for who in [
        0x7610_0044,
        0x7630_0011,
        0x7650_0011,
        0x7603_0011,
        0x7961_0000,
    ] {
        let (mut chip, fake) = off::<L>(card);
        fake.borrow_mut().card.who = who;
        let failure = chip.start(&patch, &program).unwrap_err();
        assert!(matches!(failure, Failure::Model(value) if value == who));
        assert!(
            fake.borrow()
                .registers
                .keys()
                .all(|at| [0x204].contains(at))
        );
    }
    for who in [0, !0] {
        let (mut chip, fake) = off::<L>(card);
        fake.borrow_mut().card.who = who;
        assert!(matches!(chip.identify(), Err(Failure::Silent)));
    }

    // Nobody wrote anything inside.
    for value in [0, 0xFF] {
        let (mut chip, fake) = off::<L>(card);
        fake.borrow_mut().inside = [value; 512];
        let failure = chip.start(&patch, &program).unwrap_err();
        assert!(matches!(failure, Failure::Nonsense), "{failure:?}");
        assert_eq!(chip.step(), Step::FindOut);
    }

    // It does what it is told, but it never says it.
    let (mut chip, fake) = off::<L>(card);
    fake.borrow_mut().is_mute = true;
    assert!(matches!(chip.start(&patch, &program), Err(Failure::Silent)));
    assert_eq!(chip.step(), Step::Radio);
    fake.borrow_mut().is_mute = false;
    chip.start(&patch, &program).unwrap();

    // It is taken out.
    fake.borrow_mut().is_gone = true;
    assert!(chip.receive().is_err());
    chip.stop();
    assert!(chip.start(&patch, &program).is_err());
}

#[test]
fn what_is_not_right() {
    what_is_not_right_by::<Usb<Wire>>();
    what_is_not_right_by::<Pci<Board>>();
}

/// Somebody else has the program that it has inside, and does not let it go.
#[test]
fn whose_turn_it_is() {
    let (mut chip, fake) = off::<Usb<Wire>>(BY_USB[2]);
    fake.borrow_mut().is_taken = true;
    assert!(matches!(
        chip.start(&patch(), &program()),
        Err(Failure::Silent)
    ));
    assert_eq!(fake.borrow().times_corrected, 0);
}

/// Some of the registers, as Linux leaves them.
#[test]
fn registers_of_each_way() {
    let check = |fake: &fake::Fake, known: &[(u32, u32)]| {
        for &(at, value) in known {
            assert_eq!(fake.register(at), value, "{at:#x}");
        }
    };
    let both = [
        (0x408, 0xEFEF_3F1F),
        (0x40C, 0xFEBF),
        (0x1344, 0x00FF_FF20),
        (0x1364, 0x07F4_0003),
        (0x1368, 0x07F4_2004),
        (0x136C, 0x0175_2004),
        (0x1370, 0x03F5_2084),
        (0x108C, 0xFFFF),
        (0x1330, 0x0010_1001),
        (0x1334, 0x0002_1414),
        (0x1214, 0x0100_55FF),
        (0x1218, 0x0055_0055),
        (0x121C, 0x0100_55FF),
        (0x1220, 0x0055_0055),
        (0x13A8, 0x3516_0A00),
        (0x13AC, 0x3516_0A06),
        (0x1228, 0xF400_0200),
        (0x122C, 0xFA00_0200),
        (0x13A0, 0x0F3C_3C3C),
        (0x13C0, 0x606),
        (0x23F4, 0xFF64_A4E2),
        (0x1340, 0x0410_1B3F),
        (0x504, 0),
        (0x50C, 0x0880_0000),
        (0x110C, 0x15F),
    ];
    let (_, own) = started::<Usb<Wire>>(BY_USB[0]);
    let own = own.borrow();
    check(&own, &both);
    check(
        &own,
        &[
            (0x208, 0x30),
            (0x1350, 0x1020),
            (0x1404, 0x13),
            (0x1018, 0x2F00),
            (0x214, 0x2273),
            (0x218, 0x2344),
            (0x21C, 0x34AA),
            (0x1348, 0x000A_2290),
            (0x2A4, 0x1E),
            (0x41C, 0x4B32_1900),
            (0x420, 100),
            (0x2610, 1 << 25),
            (0x2934, 1 << 10 | 1 << 8),
        ],
    );
    let (_, own) = started::<Pci<Board>>(BY_PCI[1]);
    let own = own.borrow();
    check(&own, &both);
    check(
        &own,
        &[
            (0x204, 0),
            (0x208, 0b11_0101),
            (0x708, 0x1401),
            (0x1348, 0x000A_1690),
            (0x1018, 0x003E_3F00),
            (0x41C, 0x3020_1000),
            (0x420, 0x7060_5040),
            (0x2934, 1 << 10),
            (0xA800 + 4 * 254, 0),
            (0xA800 + 4 * 247, 0x70),
            (CONFIG | 0x5A10, 9 << 16),
            (CONFIG | 0x5A0C, 0xF << 28),
            (CONFIG | 0x5C58, 0xC0),
            (0x2A04, 0xF),
        ],
    );
}

/// What is said of how loud it speaks, by kinds of card. The sum of what each antenna has and what
/// each speed adds is never above 17 dBm, besides
/// what the antennas need in that channel.
#[test]
fn how_loud_it_speaks() {
    for card in BY_USB {
        let (_, fake) = started::<Usb<Wire>>(card);
        let own = fake.borrow();
        let senders = own.register(0x13B0);
        let (first, second) = (senders & 0x3F, senders >> 8 & 0x3F);
        // 10 dBm, and one more that both need in the first channels. The first one of each two speeds
        // of the slowest goes 3 dB above.
        assert_eq!((first, second), (22, 22), "{card:x?}");
        let all = [0x1314, 0x1318, 0x131C, 0x1320].map(|at| own.register(at));
        assert_eq!(all[0], 0x0006_0006, "{all:x?}");
    }
    // What was measured is above the limit.
    let (mut chip, fake) = off::<Usb<Wire>>(BY_USB[0]);
    for at in [0x58, 0x5E, 0xF7] {
        fake.borrow_mut().inside[at] = 50;
    }
    chip.start(&patch(), &program()).unwrap();
    let own = fake.borrow();
    assert_eq!(own.register(0x13B0) & 0x3F3F, 36 | 36 << 8);
    assert!((0x1314..=0x1324).step_by(4).all(|at| own.register(at) == 0));
}

/// The files of `linux-firmware`, if they are at hand.
#[test]
fn real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    let read = |name: &str| std::fs::read(std::path::Path::new(&folder).join(name)).unwrap();
    let [patch, program] = wifi_mediatek_old::NAMES.map(read);
    // The made-up chip only wants its own, so they get as far as being put in.
    let card: Card = BY_USB[0];
    let (mut chip, _) = off::<Usb<Wire>>(card);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        chip.start(&patch, &program)
    }));
    assert!(!matches!(result, Ok(Err(Failure::File))));
}
