//! The `.inf` of each driver of `wifi/drivers`, which says what devices it is for. They are written from
//! what the libraries of the makers say, so that both are always the same:
//!
//! ```text
//! cargo run --release -p wifi-packages
//! ```
//!
//! After changing a driver, its version has to go up in its `Cargo.toml`, and its date here: the newest
//! one is the one that is used.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::thread;

type IsOne = fn(u16, u16) -> bool;

pub struct Driver {
    pub name: &'static str,
    /// The folder of the library that it uses.
    library: &'static str,
    /// As `mm/dd/yyyy`.
    date: &'static str,
    /// What is seen of its devices.
    maker: &'static str,
    chips: &'static str,
    pci: Option<IsOne>,
    usb: Option<IsOne>,
}

const DATE: &str = "01/02/2027";

/// If two say that they know the same device, it is of the first one.
pub const ALL: [Driver; 12] = [
    Driver {
        name: "mediatek_wifi",
        library: "mediatek",
        date: DATE,
        maker: "MediaTek",
        chips: "MT79xx",
        pci: Some(|vendor, product| wifi_mediatek::pci::registers(vendor, product).is_some()),
        usb: Some(wifi_mediatek::usb::is_one),
    },
    Driver {
        name: "mediatekold_wifi",
        library: "mediatek-old",
        date: DATE,
        maker: "MediaTek",
        chips: "MT76x0, MT76x2",
        pci: Some(wifi_mediatek_old::pci::is_one),
        usb: Some(wifi_mediatek_old::usb::is_one),
    },
    Driver {
        name: "mt7601_wifi",
        library: "mediatek-7601",
        date: DATE,
        maker: "MediaTek",
        chips: "MT7601U",
        pci: None,
        usb: Some(wifi_mediatek_7601::is_one),
    },
    Driver {
        name: "intel_wifi",
        library: "intel",
        date: DATE,
        maker: "Intel",
        chips: "Wireless, Wi-Fi 6, Wi-Fi 7",
        pci: Some(wifi_intel::is_one),
        usb: None,
    },
    Driver {
        name: "qualcomm_wifi",
        library: "qualcomm",
        date: DATE,
        maker: "Qualcomm Atheros",
        chips: "802.11ac",
        pci: Some(wifi_qualcomm::pci::is_one),
        usb: None,
    },
    Driver {
        name: "qualcommax_wifi",
        library: "qualcomm-ax",
        date: DATE,
        maker: "Qualcomm",
        chips: "802.11ax, 802.11be",
        pci: Some(wifi_qualcomm_ax::pci::is_one),
        usb: None,
    },
    Driver {
        name: "broadcom_wifi",
        library: "broadcom",
        date: DATE,
        maker: "Broadcom",
        chips: "FullMAC",
        pci: Some(wifi_broadcom::pci::is_one),
        usb: Some(wifi_broadcom::usb::is_one),
    },
    Driver {
        name: "atheros_wifi",
        library: "atheros",
        date: DATE,
        maker: "Atheros",
        chips: "AR9xxx",
        pci: Some(|vendor, product| wifi_atheros::pci::find(vendor, product).is_some()),
        usb: Some(|vendor, product| wifi_atheros::usb::find(vendor, product).is_some()),
    },
    Driver {
        name: "marvell_wifi",
        library: "marvell",
        date: DATE,
        maker: "Marvell",
        chips: "88W8xxx",
        pci: Some(|vendor, product| wifi_marvell::pci::find(vendor, product).is_some()),
        usb: Some(|vendor, product| wifi_marvell::usb::find(vendor, product).is_some()),
    },
    Driver {
        name: "ralink_wifi",
        library: "ralink",
        date: DATE,
        maker: "Ralink",
        chips: "RT2xxx, RT3xxx, RT5xxx",
        pci: Some(|vendor, product| wifi_ralink::pci::find(vendor, product).is_some()),
        usb: Some(|vendor, product| wifi_ralink::usb::find(vendor, product).is_some()),
    },
    Driver {
        name: "realtekax_wifi",
        library: "realtek-ax",
        date: DATE,
        maker: "Realtek",
        chips: "802.11ax, 802.11be",
        pci: Some(|vendor, product| wifi_realtek_ax::pci::find(vendor, product).is_some()),
        usb: Some(|vendor, product| wifi_realtek_ax::usb::find(vendor, product).is_some()),
    },
    Driver {
        name: "realtek_wifi",
        library: "realtek",
        date: DATE,
        maker: "Realtek",
        chips: "802.11ac",
        pci: Some(|vendor, product| wifi_realtek::pci::find(vendor, product).is_some()),
        usb: Some(|vendor, product| wifi_realtek::usb::find(vendor, product).is_some()),
    },
];

/// The devices of each driver, in the order of `ALL`: first those of PCI and then those of USB.
type Found = Vec<[Vec<(u16, u16)>; 2]>;

/// The numbers of four digits that start a pair, are compared with something or have a name, where a
/// library says which cards it knows. The makers are among them: asking for all those that there can be
/// takes too long.
fn candidates(library: &str) -> BTreeSet<u16> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(library);
    let mut all = BTreeSet::new();
    for name in ["lib.rs", "pci.rs", "usb.rs", "adapters.rs"] {
        // Not all of them have the four.
        let text = std::fs::read_to_string(folder.join("src").join(name)).unwrap_or_default();
        for (at, _) in text.match_indices("0x") {
            let (before, number) = (&text[..at], text.get(at + 2..at + 6));
            let after = text.get(at + 6..).unwrap_or_default();
            let is_maker = before.ends_with(['(', '|'])
                || before.ends_with("= ")
                || before.ends_with("| ")
                || after.starts_with(" =>")
                || after.starts_with(" |");
            let number = number.filter(|_| is_maker);
            all.extend(number.and_then(|one| u16::from_str_radix(one, 16).ok()));
        }
    }
    all
}

/// Which devices each one knows, with all the products of each maker.
pub fn find() -> Found {
    let look = |driver: &Driver| {
        let makers = candidates(driver.library);
        let all = |ask: Option<IsOne>| {
            let Some(ask) = ask else {
                return Vec::new();
            };
            let each = makers
                .iter()
                .flat_map(|&one| (0..=u16::MAX).map(move |other| (one, other)));
            each.filter(|&(vendor, product)| ask(vendor, product))
                .collect()
        };
        [all(driver.pci), all(driver.usb)]
    };
    let mut all: Found = thread::scope(|scope| {
        let threads = ALL
            .each_ref()
            .map(|driver| scope.spawn(move || look(driver)));
        let found = threads
            .into_iter()
            .map(|one| one.join().expect("it does not fail"));
        found.collect()
    });
    for bus in 0..2 {
        let mut known = BTreeSet::new();
        all.iter_mut()
            .for_each(|one| one[bus].retain(|&id| known.insert(id)));
    }
    all
}

impl Driver {
    pub fn folder(&self) -> PathBuf {
        let drivers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../drivers");
        drivers.join(self.name)
    }

    pub fn path(&self) -> PathBuf {
        self.folder().join(format!("{}.inf", self.name))
    }

    /// That of its `Cargo.toml`.
    fn version(&self) -> String {
        let text = std::fs::read_to_string(self.folder().join("Cargo.toml"));
        let text = text.expect("each driver has its own");
        let mut lines = text.lines();
        let own = lines.find_map(|line| line.strip_prefix("version = \""));
        own.expect("it says its version")
            .trim_end_matches('"')
            .into()
    }

    /// Its `.inf`, for those devices.
    pub fn write([pci, usb]: &[Vec<(u16, u16)>; 2], driver: &Self) -> String {
        /// Those of a device with several functions, as those that also have Bluetooth, are on their own.
        const PARTS: u8 = 4;
        let Self {
            name,
            date,
            maker,
            chips,
            ..
        } = driver;
        let version = driver.version();
        let mut models = String::new();
        let mut add = |id: String| _ = writeln!(models, "%Device% = Card, {id}");
        for (vendor, product) in pci {
            add(format!(r"PCI\VEN_{vendor:04X}&DEV_{product:04X}"));
        }
        for (vendor, product) in usb {
            let whole = format!(r"USB\VID_{vendor:04X}&PID_{product:04X}");
            add(whole.clone());
            (0..PARTS).for_each(|part| add(format!("{whole}&MI_{part:02X}")));
        }
        format!(
            r#"; Written by `cargo run --release -p wifi-packages`, in windrost: it is not changed by hand.

[Version]
Signature   = "$WINDOWS NT$"
Class       = Net
ClassGuid   = {{4D36E972-E325-11CE-BFC1-08002BE10318}}
Provider    = %Provider%
DriverVer   = {date},{version}.0
PnpLockdown = 1

[DestinationDirs]
DefaultDestDir = 12

[SourceDisksNames]
1 = %Disk%

[SourceDisksFiles]
{name}.sys = 1

[Manufacturer]
%Maker% = Models, NTamd64

[Models.NTamd64]
{models}
[Card.NTamd64]
CopyFiles = Card.Files

[Card.Files]
{name}.sys

[Card.NTamd64.Services]
AddService = {name}, 0x00000002, Card.Service

[Card.Service]
DisplayName   = %Service%
Description   = %About%
ServiceType   = 1
StartType     = 3
ErrorControl  = 1
ServiceBinary = %12%\{name}.sys

[Strings]
Provider = "windrost"
Maker    = "{maker}"
Disk     = "windrost drivers"
Device   = "{maker} Wireless Network Adapter ({chips})"
Service  = "{maker} wireless network driver ({chips})"
About    = "Drives the wireless network adapters of {maker} ({chips})."

[Strings.0C0A]
Provider = "windrost"
Maker    = "{maker}"
Disk     = "Controladores de windrost"
Device   = "Adaptador de red inalámbrica {maker} ({chips})"
Service  = "Controlador de red inalámbrica {maker} ({chips})"
About    = "Maneja los adaptadores de red inalámbrica de {maker} ({chips})."
"#
        )
    }
}
