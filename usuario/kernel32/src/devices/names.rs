//! The classes of devices, with the numbers that Microsoft documents, and how things are called: by
//! what drives them, by who makes them or by what they say that they are.

use super::install::CLASS;
use super::saved::{Key, MACHINE};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

/// `GUID`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

impl Guid {
    pub const NONE: Self = Self(0, 0, 0, [0; 8]);

    /// From `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`.
    pub fn read(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('{')?.strip_suffix('}')?.replace('-', "");
        let whole = u128::from_str_radix(&digits, 16).ok();
        let whole = whole.filter(|_| digits.len() == 32)?;
        let mut rest = [0; 8];
        rest.copy_from_slice(&whole.to_be_bytes()[8..]);
        Some(Self(
            (whole >> 96) as u32,
            (whole >> 80) as u16,
            (whole >> 64) as u16,
            rest,
        ))
    }
}

pub const STANDARD_HID: Words = ("(Dispositivos HID estándar)", "(Standard HID devices)");

/// The class with that number, which may be one that a driver has brought.
pub fn find(id: Guid) -> Option<&'static Class> {
    let known = CLASSES.into_iter().find(|class| class.id == id);
    known.or_else(|| brought(id))
}

/// All of them.
pub fn all() -> Vec<&'static Class> {
    let mut all = CLASSES.to_vec();
    let keys = Key::open(MACHINE, CLASS).map(|key| key.children());
    for id in keys
        .unwrap_or_default()
        .iter()
        .filter_map(|id| Guid::read(id))
    {
        if !all.iter().any(|class| class.id == id) {
            all.extend(brought(id));
        }
    }
    all
}

/// Those of the registry. They last as long as the program, as the others do.
fn brought(id: Guid) -> Option<&'static Class> {
    static KNOWN: Lock<Vec<&'static Class>> = Lock::new(Vec::new());
    let known = KNOWN.lock().iter().find(|class| class.id == id).copied();
    if known.is_some() {
        return known;
    }
    let path = alloc::format!(r"{CLASS}\{}", super::properties::id_text(&id));
    let key = Key::open(MACHINE, &path).ok()?;
    let name = key.text("Class");
    if name.is_empty() {
        return None;
    }
    let shown = Some(key.text("")).filter(|text| !text.is_empty());
    let keep = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    let shown = keep(shown.unwrap_or_else(|| name.clone()));
    let class: &'static Class = Box::leak(Box::new(Class {
        id,
        name: keep(name),
        words: (shown, shown),
    }));
    KNOWN.lock().push(class);
    Some(class)
}

/// In Spanish and in English.
pub type Words = (&'static str, &'static str);

#[derive(PartialEq, Debug)]
pub struct Class {
    pub id: Guid,
    pub name: &'static str,
    pub words: Words,
}

/// Most of them only differ in the first number.
const fn usual(first: u32, name: &'static str, words: Words) -> Class {
    const REST: [u8; 8] = [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18];
    Class {
        id: Guid(first, 0xE325, 0x11CE, REST),
        name,
        words,
    }
}

const fn class(id: Guid, name: &'static str, words: Words) -> Class {
    Class { id, name, words }
}

pub static BLUETOOTH: Class = class(
    Guid(
        0xE0CB_F06C,
        0xCD8B,
        0x4647,
        [0xBB, 0x8A, 0x26, 0x3B, 0x43, 0xF0, 0xF9, 0x74],
    ),
    "Bluetooth",
    ("Bluetooth", "Bluetooth"),
);
pub static COMPUTER: Class = usual(0x4D36_E966, "Computer", ("Equipo", "Computer"));
pub static DISK: Class = usual(
    0x4D36_E967,
    "DiskDrive",
    ("Unidades de disco", "Disk drives"),
);
pub static DISPLAY: Class = usual(
    0x4D36_E968,
    "Display",
    ("Adaptadores de pantalla", "Display adapters"),
);
pub static IDE: Class = usual(
    0x4D36_E96A,
    "HDC",
    ("Controladoras IDE ATA/ATAPI", "IDE ATA/ATAPI controllers"),
);
pub static HID: Class = class(
    Guid(
        0x745A_17A0,
        0x74D3,
        0x11D0,
        [0xB6, 0xFE, 0x00, 0xA0, 0xC9, 0x0F, 0x57, 0xDA],
    ),
    "HIDClass",
    (
        "Dispositivos de interfaz humana (HID)",
        "Human Interface Devices",
    ),
);
pub static KEYBOARD: Class = usual(0x4D36_E96B, "Keyboard", ("Teclados", "Keyboards"));
pub static MEDIA: Class = usual(
    0x4D36_E96C,
    "MEDIA",
    (
        "Controladoras de sonido y vídeo y dispositivos de juego",
        "Sound, video and game controllers",
    ),
);
pub static MONITOR: Class = usual(0x4D36_E96E, "Monitor", ("Monitores", "Monitors"));
pub static MOUSE: Class = usual(
    0x4D36_E96F,
    "Mouse",
    (
        "Mouse y otros dispositivos señaladores",
        "Mice and other pointing devices",
    ),
);
pub static NET: Class = usual(
    0x4D36_E972,
    "Net",
    ("Adaptadores de red", "Network adapters"),
);
pub static PORTS: Class = usual(
    0x4D36_E978,
    "Ports",
    ("Puertos (COM y LPT)", "Ports (COM & LPT)"),
);
pub static PROCESSOR: Class = class(
    Guid(
        0x5012_7DC3,
        0x0F36,
        0x415E,
        [0xA6, 0xCC, 0x4C, 0xB3, 0xBE, 0x91, 0x0B, 0x65],
    ),
    "Processor",
    ("Procesadores", "Processors"),
);
pub static STORAGE: Class = usual(
    0x4D36_E97B,
    "SCSIAdapter",
    ("Controladoras de almacenamiento", "Storage controllers"),
);
pub static SYSTEM: Class = usual(
    0x4D36_E97D,
    "System",
    ("Dispositivos del sistema", "System devices"),
);
pub static USB: Class = class(
    Guid(
        0x36FC_9E60,
        0xC465,
        0x11CF,
        [0x80, 0x56, 0x44, 0x45, 0x53, 0x54, 0x00, 0x00],
    ),
    "USB",
    (
        "Controladoras de bus serie universal",
        "Universal Serial Bus controllers",
    ),
);
/// Those that programs use on their own.
pub static USB_DEVICE: Class = class(
    Guid(
        0x88BA_E032,
        0x5A81,
        0x49F0,
        [0xBC, 0x3D, 0xA4, 0xFF, 0x13, 0x82, 0x16, 0xD6],
    ),
    "USBDevice",
    (
        "Dispositivos de bus serie universal",
        "Universal Serial Bus devices",
    ),
);
/// Nothing is of this one: those without a driver have no class.
pub static UNKNOWN: Class = usual(
    0x4D36_E97E,
    "Unknown",
    ("Otros dispositivos", "Other devices"),
);

pub static CLASSES: [&Class; 18] = [
    &BLUETOOTH,
    &COMPUTER,
    &DISK,
    &DISPLAY,
    &IDE,
    &HID,
    &KEYBOARD,
    &MEDIA,
    &MONITOR,
    &MOUSE,
    &NET,
    &PORTS,
    &PROCESSOR,
    &STORAGE,
    &SYSTEM,
    &USB,
    &USB_DEVICE,
    &UNKNOWN,
];

/// Those who make what is known here, by their number in PCI.
pub fn maker(vendor: u16) -> Option<&'static str> {
    Some(match vendor {
        0x1002 | 0x1022 => "Advanced Micro Devices, Inc.",
        0x106B => "Apple Inc.",
        0x10DE => "NVIDIA",
        0x10EC => "Realtek",
        0x1106 => "VIA Technologies, Inc.",
        0x1234 | 0x1B36 | 0x1AF4 => "Red Hat, Inc.",
        0x1414 => "Microsoft",
        0x144D => "Samsung",
        0x14C3 => "MediaTek, Inc.",
        0x14E4 => "Broadcom",
        0x15AD => "VMware, Inc.",
        0x15B7 => "SanDisk",
        0x168C | 0x17CB => "Qualcomm",
        0x1987 => "Phison",
        0x1B21 => "ASMedia Technology Inc.",
        0x1B73 => "Fresco Logic",
        0x1C5C => "SK hynix",
        0x1CC1 => "ADATA",
        0x1344 => "Micron",
        0x2646 => "Kingston",
        0x80EE => "Oracle Corporation",
        0x8086 => "Intel Corporation",
        _ => return None,
    })
}

/// The cards that the virtual machines have, and those that are seen most. For the rest, its class is
/// enough.
pub fn product(vendor: u16, product: u16) -> Option<&'static str> {
    Some(match (vendor, product) {
        (0x8086, 0x100E) => "Intel(R) PRO/1000 MT Desktop Adapter",
        (0x8086, 0x100F) => "Intel(R) PRO/1000 MT Server Adapter",
        (0x8086, 0x1004) => "Intel(R) PRO/1000 T Server Adapter",
        (0x8086, 0x10D3) => "Intel(R) 82574L Gigabit Network Connection",
        (0x8086, 0x1237) => "Intel(R) 82440FX PCI Host Bridge",
        (0x8086, 0x7000) => "Intel(R) 82371SB PCI to ISA Bridge",
        (0x8086, 0x7010) => "Intel(R) 82371SB PCI Bus Master IDE Controller",
        (0x8086, 0x7111) => "Intel(R) 82371AB/EB PCI Bus Master IDE Controller",
        (0x8086, 0x7113) => "Intel(R) 82371AB/EB Power Management Controller",
        (0x8086, 0x29C0) => "Intel(R) Q35 Express DRAM Controller",
        (0x8086, 0x2918) => "Intel(R) ICH9 LPC Interface Controller",
        (0x8086, 0x2922) => "Intel(R) ICH9 SATA AHCI Controller",
        (0x8086, 0x2829) => "Intel(R) ICH8M SATA AHCI Controller",
        (0x8086, 0x2930) => "Intel(R) ICH9 SMBus Controller",
        (0x8086, 0x1E31) => "Intel(R) USB 3.0 eXtensible Host Controller",
        (0x1022, 0x2000) => "AMD PCNET Family PCI Ethernet Adapter",
        (0x1AF4, 0x1000 | 0x1041) => "Red Hat VirtIO Ethernet Adapter",
        (0x1AF4, 0x1004 | 0x1048) => "Red Hat VirtIO SCSI controller",
        (0x1B36, 0x000D) => "QEMU USB 3.0 eXtensible Host Controller",
        (0x1B36, 0x000C) => "QEMU PCI Express Root Port",
        (0x1B36, 0x0010) => "QEMU NVM Express Controller",
        (0x1234, 0x1111) => "QEMU Standard VGA",
        (0x15AD, 0x0405) => "VMware SVGA II Adapter",
        (0x80EE, 0xBEEF) => "VirtualBox Graphics Adapter",
        (0x80EE, 0xCAFE) => "VirtualBox Guest Device",
        (0x80EE, 0x4E56) => "VirtualBox NVM Express Controller",
        _ => return None,
    })
}

/// The class and the name of a PCI device that does not say another one, by its three numbers.
pub fn by_class(class: u32) -> (&'static Class, Words) {
    let [_, base, sub, how] = class.to_be_bytes();
    match (base, sub, how) {
        (1, 1, _) => (
            &IDE,
            (
                "Controladora IDE de bus maestro PCI",
                "PCI Bus Master IDE Controller",
            ),
        ),
        (1, 6, 1) => (
            &IDE,
            (
                "Controladora AHCI SATA 1.0 estándar",
                "Standard SATA AHCI Controller",
            ),
        ),
        (1, 6, _) => (&IDE, ("Controladora SATA", "SATA Controller")),
        (1, 8, _) => (
            &STORAGE,
            (
                "Controladora NVM Express estándar",
                "Standard NVM Express Controller",
            ),
        ),
        (1, 4, _) => (&STORAGE, ("Controladora RAID", "RAID Controller")),
        (1, ..) => (
            &STORAGE,
            (
                "Controladora de almacenamiento masivo",
                "Mass Storage Controller",
            ),
        ),
        (2, 0, _) => (&NET, ("Controladora Ethernet", "Ethernet Controller")),
        (2, ..) => (&NET, ("Controladora de red", "Network Controller")),
        (3, ..) => (
            &DISPLAY,
            (
                "Controladora de vídeo (compatible con VGA)",
                "Video Controller (VGA Compatible)",
            ),
        ),
        (4, 3, _) => (
            &MEDIA,
            (
                "Dispositivo de High Definition Audio",
                "High Definition Audio Device",
            ),
        ),
        (4, ..) => (
            &MEDIA,
            (
                "Controladora de sonido multimedia",
                "Multimedia Audio Controller",
            ),
        ),
        (5, ..) => (
            &SYSTEM,
            ("Controladora de memoria PCI", "PCI Memory Controller"),
        ),
        (6, 0, _) => (
            &SYSTEM,
            (
                "Puente de CPU de host estándar PCI",
                "PCI standard host CPU bridge",
            ),
        ),
        (6, 1, _) => (
            &SYSTEM,
            ("Puente ISA estándar PCI", "PCI standard ISA bridge"),
        ),
        (6, 4, _) => (
            &SYSTEM,
            (
                "Puente PCI a PCI estándar PCI",
                "PCI standard PCI-to-PCI bridge",
            ),
        ),
        (6, ..) => (&SYSTEM, ("Dispositivo de puente PCI", "PCI Bridge Device")),
        (7, 0, _) => (&PORTS, ("Puerto serie PCI", "PCI Serial Port")),
        (7, ..) => (
            &SYSTEM,
            (
                "Controladora simple de comunicaciones PCI",
                "PCI Simple Communications Controller",
            ),
        ),
        (8, 5, _) => (&SYSTEM, ("Controladora de host SD", "SD Host Controller")),
        (8, ..) => (
            &SYSTEM,
            ("Dispositivo de sistema base", "Base System Device"),
        ),
        (9, ..) => (
            &HID,
            ("Controladora de entrada PCI", "PCI Input Controller"),
        ),
        (0xC, 3, 0x30) => (
            &USB,
            (
                "Controladora de host eXtensible USB",
                "USB eXtensible Host Controller",
            ),
        ),
        (0xC, 3, 0x20) => (
            &USB,
            (
                "Controladora de host USB mejorada (EHCI)",
                "USB Enhanced Host Controller (EHCI)",
            ),
        ),
        (0xC, 3, 0x40) => (&USB, ("Enrutador de host USB4", "USB4 Host Router")),
        (0xC, 3, _) => (
            &USB,
            (
                "Controladora de bus serie universal (USB)",
                "Universal Serial Bus (USB) Controller",
            ),
        ),
        (0xC, 5, _) => (&SYSTEM, ("Controladora de bus SM", "SM Bus Controller")),
        (0xD, ..) => (&NET, ("Controladora de red", "Network Controller")),
        (0x10, ..) => (
            &SYSTEM,
            (
                "Controladora de cifrado y descifrado PCI",
                "PCI Encryption/Decryption Controller",
            ),
        ),
        (0x11, ..) => (
            &SYSTEM,
            (
                "Controladora de procesamiento de señales y adquisición de datos PCI",
                "PCI Data Acquisition and Signal Processing Controller",
            ),
        ),
        _ => (&SYSTEM, ("Dispositivo PCI", "PCI Device")),
    }
}
