//! What the drivers say that they are for is what they know how to use.

use inf::{Inf, System};
use usb::configuration::{Setting, settings};
use wifi_card::ends::Ends;
use wifi_packages::{ALL, Driver, find};

const ENGLISH: u16 = 0x409;
const SPANISH: u16 = 0xC0A;
const SYSTEM: System = System {
    major: 10,
    minor: 0,
    build: 26100,
};

#[test]
fn files_are_up_to_date() {
    for (driver, ids) in ALL.iter().zip(find()) {
        let written = std::fs::read_to_string(driver.path()).unwrap();
        let is_same = written.replace("\r\n", "\n") == Driver::write(&ids, driver);
        assert!(
            is_same,
            "{}: cargo run --release -p wifi-packages",
            driver.name
        );
    }
}

fn open(driver: &Driver, language: u16) -> Inf {
    Inf::read(&std::fs::read(driver.path()).unwrap(), language)
}

/// Those that are good for a device.
fn those_for(id: &str) -> Vec<&'static str> {
    let is_for = |driver: &&Driver| {
        let inf = open(driver, ENGLISH);
        inf.best(&[id.into()], &[], SYSTEM).is_some()
    };
    ALL.iter()
        .filter(is_for)
        .map(|driver| driver.name)
        .collect()
}

#[test]
fn each_device_has_one_driver() {
    for (id, driver) in [
        (r"PCI\VEN_8086&DEV_2723", "intel_wifi"),
        (r"PCI\VEN_14C3&DEV_7961", "mediatek_wifi"),
        (r"PCI\VEN_10EC&DEV_C821", "realtek_wifi"),
        (r"PCI\VEN_10EC&DEV_8852", "realtekax_wifi"),
        (r"PCI\VEN_168C&DEV_003E", "qualcomm_wifi"),
        (r"USB\VID_148F&PID_7601", "mt7601_wifi"),
        (r"USB\VID_0CF3&PID_9271", "atheros_wifi"),
        (r"USB\VID_0E8D&PID_7961&MI_03", "mediatek_wifi"),
    ] {
        assert_eq!(those_for(id), [driver], "{id}");
    }
    assert_eq!(those_for(r"USB\VID_148F&PID_3070"), ["ralink_wifi"]);
    // A network card with a cable, and the disc drive of VirtualBox.
    for id in [r"PCI\VEN_8086&DEV_100E", r"USB\VID_80EE&PID_0030"] {
        assert!(those_for(id).is_empty(), "{id}");
    }
}

#[test]
fn they_are_in_both_languages() {
    for driver in &ALL {
        for (language, word) in [(ENGLISH, "Wireless"), (SPANISH, "inalámbrica")] {
            let inf = open(driver, language);
            let id = inf.class_id().to_string();
            assert_eq!(id.to_uppercase(), "{4D36E972-E325-11CE-BFC1-08002BE10318}");
            let text = std::fs::read_to_string(driver.path()).unwrap();
            let ids = text
                .lines()
                .filter_map(|line| line.strip_prefix("%Device% = Card, "));
            let first = ids.into_iter().next().unwrap().to_string();
            let (_, model, _) = inf.best(&[first], &[], SYSTEM).unwrap();
            assert!(model.description.contains(word), "{}", model.description);
            assert_eq!(inf.files(), [format!("{}.sys", driver.name)]);
        }
    }
}

const BULK: u8 = 2;
const INTERRUPT: u8 = 3;

/// An interface as an adapter says it, with its endpoints.
fn interface(class: [u8; 3], endpoints: &[(u8, u8)]) -> Setting {
    let [a, b, c] = class;
    let mut all = Vec::from([9, 2, 0, 0, 1, 1, 0, 0xE0, 50]);
    all.extend([9, 4, 0, 0, endpoints.len() as u8, a, b, c, 0]);
    for &(address, kind) in endpoints {
        all.extend([7, 5, address, kind, 0, 2, 1]);
        // What only the fastest ones add.
        all.extend([6, 0x30, 0, 0, 0, 0]);
    }
    settings(&all).remove(0)
}

fn addresses(ends: Option<Ends>) -> Option<Vec<u8>> {
    let ends = ends?;
    let all = ends.inputs.iter().chain(&ends.outputs);
    Some(all.map(|one| one.address).collect())
}

#[test]
fn of_each_adapter_only_what_is_known_is_used() {
    const OF_MAKER: [u8; 3] = [0xFF; 3];
    let mediatek = [
        (0x84, BULK),
        (0x85, BULK),
        (0x08, BULK),
        (0x86, INTERRUPT),
        (0x04, BULK),
        (0x05, BULK),
        (0x06, BULK),
        (0x07, BULK),
        (0x09, BULK),
    ];
    let whole = wifi_mediatek::usb::ends(&interface(OF_MAKER, &mediatek));
    assert_eq!(addresses(whole).unwrap(), [0x84, 0x85, 8, 4, 5, 6, 7, 9]);
    let bluetooth = [(0x81, INTERRUPT), (0x82, BULK), (0x02, BULK)];
    for wrong in [&mediatek[..8], &mediatek[1..], &bluetooth] {
        assert!(wifi_mediatek::usb::ends(&interface(OF_MAKER, wrong)).is_none());
    }
    let realtek = [
        (0x84, BULK),
        (0x05, BULK),
        (0x06, BULK),
        (0x87, INTERRUPT),
        (0x08, BULK),
    ];
    let realtek = interface(OF_MAKER, &realtek);
    let used = addresses(wifi_realtek::usb::ends(&realtek));
    assert_eq!(used.unwrap(), [0x84, 5, 6, 8]);
    assert!(wifi_mediatek::usb::ends(&realtek).is_none());
    // One of Atheros, which gives its orders through one of interrupts, and has two that are not used.
    let atheros = [
        (0x01, BULK),
        (0x82, BULK),
        (0x83, INTERRUPT),
        (0x04, INTERRUPT),
        (0x05, BULK),
        (0x06, BULK),
    ];
    let used = wifi_atheros::usb::ends(&interface([0xFF, 0, 0], &atheros));
    assert_eq!(addresses(used).unwrap(), [0x82, 0x83, 1, 4]);
    // One of Broadcom, of which only the first ones are.
    let broadcom = [(0x81, INTERRUPT), (0x82, BULK), (0x02, BULK), (0x03, BULK)];
    let used = wifi_broadcom::usb::ends(&interface([0xFF, 2, 0xFF], &broadcom));
    assert_eq!(addresses(used).unwrap(), [0x82, 2]);
    assert!(wifi_broadcom::usb::ends(&interface(OF_MAKER, &broadcom)).is_none());
    // One of Marvell with its program, and without it.
    let marvell = [
        (0x81, INTERRUPT),
        (0x01, INTERRUPT),
        (0x82, BULK),
        (0x02, BULK),
    ];
    for (endpoints, product, expected) in [
        (&marvell[..], 0x2044, [0x82, 0x81, 2, 1].as_slice()),
        (&marvell[..2], 0x2043, &[0x81, 1]),
    ] {
        let model = wifi_marvell::usb::find(0x1286, product).unwrap();
        let used = wifi_marvell::usb::ends(&interface(OF_MAKER, endpoints), model);
        assert_eq!(addresses(used).unwrap(), expected);
    }
}
