//! The tree of devices, made from what the kernel says that there is (`comun::device`). As in
//! Windows, each one has its instance ID, which says which one it is, and a number, which in a
//! program is always the same one.

use super::drivers::read_date;
use super::ejection;
use super::install::{CLASS, DISABLED, ENUM};
use super::names::{self, Class, Guid, Words};
use super::saved::{self, Key};
use crate::native::NtQuerySystemInformation;
use crate::processes::ask;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::device::{self, Device, HID_INTERFACE, Id, InterfaceId, Region, function, kind, state};
use comun::driver::Place;
use comun::nt::system;
use comun::user::Lock;
use core::arch::x86_64::__cpuid;

/// Why one does not work, as in the Device Manager of Windows.
pub mod problem {
    pub const CANNOT_START: u32 = 10;
    pub const DISABLED: u32 = 22;
    pub const NO_DRIVER: u32 = 28;
    /// It says that it does not work, or it does not even say who it is.
    pub const REPORTED: u32 = 43;
}

pub const ROOT: &str = r"HTREE\ROOT\0";
const MACHINE: &str = r"ACPI_HAL\PNP0C08\0";
const FIRMWARE: &str = r"ACPI\PNP0C08\0";
const PCI: &str = r"ACPI\PNP0A08\0";

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Node {
    pub id: String,
    /// The ID of the one it hangs from.
    pub parent: String,
    /// `None` without a driver, as in Windows.
    pub class: Option<&'static Class>,
    pub description: String,
    /// Its own name, if it has one.
    pub name: String,
    pub maker: String,
    /// What the device calls itself.
    pub reported: String,
    pub hardware: Vec<String>,
    pub compatible: Vec<String>,
    pub location: String,
    pub path: String,
    pub service: String,
    pub bus: Option<u32>,
    pub address: Option<u32>,
    pub problem: u32,
    pub regions: Vec<Region>,
    pub line: Option<u32>,
    /// The class by which programs find it to open it, and by what name they do.
    pub interfaces: Vec<(Guid, String)>,
    /// Of those of PCI and USB that windrost does not drive: where it is.
    pub place: Option<Place>,
    /// Of those of USB: it has been plugged in and no driver has tried to start it yet.
    pub is_new: bool,
    /// The driver of what it is in has found it, and what it is called is in the registry.
    pub is_child: bool,
    /// The driver of Windows that it has.
    pub installed: Option<Installed>,
    /// Of those that windrost drives and can leave: the kind, the place and the controller, as the kernel
    /// wants them.
    pub own: Option<[u32; 3]>,
}

/// A driver of Windows, as its key in the class of the device says.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Installed {
    /// The class and a number.
    pub key: String,
    /// The `.inf`, by its name in the store, and the section that installs it.
    pub inf: String,
    pub section: String,
    pub extension: String,
    pub matching: String,
    pub provider: String,
    pub version: String,
    pub date: i64,
}

impl Node {
    /// `PCI`, `USB`…
    pub fn bus_name(&self) -> &str {
        self.id.split('\\').next().unwrap_or_default()
    }

    pub fn is_root(&self) -> bool {
        self.id == ROOT
    }

    /// What it is shown as.
    pub fn shown(&self) -> &str {
        match self.name.is_empty() {
            true => &self.description,
            false => &self.name,
        }
    }
}

/// The nodes that there have been since the program started, and whether they are still there. The
/// number of each one is its place, plus one.
static TABLE: Lock<Vec<(Arc<Node>, bool)>> = Lock::new(Vec::new());

/// Looks again at what there is.
pub fn refresh() {
    let mut new = build(&from_kernel(), crate::ui_languages::is_spanish());
    for node in new.iter_mut().filter(|node| node.place.is_some()) {
        put_driver(node);
    }
    new.iter_mut()
        .filter(|node| node.is_child)
        .for_each(put_texts);
    let mut table = TABLE.lock();
    table.iter_mut().for_each(|one| one.1 = false);
    for node in new {
        match table.iter_mut().find(|one| one.0.id == node.id) {
            Some(known) => *known = (Arc::new(node), true),
            None => table.push((Arc::new(node), true)),
        }
    }
}

/// Those that there are now, with their numbers.
pub fn all() -> Vec<(u32, Arc<Node>)> {
    if TABLE.lock().is_empty() {
        refresh();
    }
    let table = TABLE.lock();
    let present = (1..).zip(table.iter()).filter(|(_, one)| one.1);
    present
        .map(|(number, one)| (number, one.0.clone()))
        .collect()
}

pub fn get(number: u32) -> Option<Arc<Node>> {
    if TABLE.lock().is_empty() {
        refresh();
    }
    let table = TABLE.lock();
    let (node, is_present) = table.get(number.checked_sub(1)? as usize)?;
    is_present.then(|| node.clone())
}

pub fn find(id: &str) -> Option<u32> {
    let mut all = all().into_iter();
    all.find(|(_, node)| node.id.eq_ignore_ascii_case(id))
        .map(|(number, _)| number)
}

/// Those that hang from one, in order.
pub fn children(id: &str) -> Vec<(u32, Arc<Node>)> {
    let mut all = all();
    all.retain(|(_, node)| node.parent == id);
    all
}

/// What has been installed for one that windrost does not drive.
fn put_driver(node: &mut Node) {
    let own = Key::open(saved::MACHINE, &format!(r"{ENUM}\{}", node.id));
    let name = own.as_ref().map_or(String::new(), |own| own.text("Driver"));
    let key = Key::open(saved::MACHINE, &format!(r"{CLASS}\{name}"));
    let (Ok(own), Some(key)) = (own, key.ok().filter(|_| !name.is_empty())) else {
        // The kernel remembers that the last one that it had did not start.
        if node.problem == problem::CANNOT_START {
            node.problem = problem::NO_DRIVER;
            node.service.clear();
        }
        return;
    };
    let text = |value: &str| key.text(value);
    node.installed = Some(Installed {
        inf: text("InfPath"),
        section: text("InfSection"),
        extension: text("InfSectionExt"),
        matching: text("MatchingDeviceId"),
        provider: text("ProviderName"),
        version: text("DriverVersion"),
        date: read_date(&text("DriverDate")),
        key: name,
    });
    node.class = Guid::read(&own.text("ClassGUID")).and_then(names::find);
    node.description = own.text("DeviceDesc");
    node.maker = own.text("Mfg");
    node.service = own.text("Service");
    if own.number("ConfigFlags") & DISABLED != 0 {
        node.problem = problem::DISABLED;
    } else if node.problem == problem::NO_DRIVER || node.is_new {
        node.problem = problem::CANNOT_START;
    }
}

/// What the kernel has written down of one that a driver has found.
fn put_texts(node: &mut Node) {
    let Ok(own) = Key::open(saved::MACHINE, &format!(r"{ENUM}\{}", node.id)) else {
        return;
    };
    let description = own.text("DeviceDesc");
    if !description.is_empty() {
        node.description = description;
    }
    node.location = own.text("LocationInformation");
    node.hardware = own.texts("HardwareID");
    node.compatible = own.texts("CompatibleIDs");
}

fn from_kernel() -> Vec<Device> {
    let mut size = 0;
    let answer = ask(|buffer, room, needed| {
        // SAFETY: `ask` gives a buffer of that size, and `needed` is its own.
        unsafe {
            let status = NtQuerySystemInformation(system::DEVICES, buffer, room, needed);
            size = *needed as usize;
            status
        }
    });
    let Ok(answer) = answer else {
        return Vec::new();
    };
    // SAFETY: the kernel has written those structures, which only have integers.
    unsafe {
        let first = answer.as_ptr().cast();
        core::slice::from_raw_parts(first, size / size_of::<Device>()).to_vec()
    }
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

/// What the kernel wants to disable it or to enable it, if it can be.
fn switch_of(one: &Device) -> Option<[u32; 3]> {
    let can_be = one.functions & function::DISABLEABLE != 0;
    can_be.then_some([one.kind, one.place, one.controller])
}

/// What can be part of an ID: neither spaces nor bars, and in capital letters.
fn for_id(text: &str) -> String {
    let clean = |c: char| match c {
        '!'..='~' if !matches!(c, '\\' | ',' | '&') => c.to_ascii_uppercase(),
        _ => '_',
    };
    text.chars().map(clean).collect()
}

struct Builder {
    is_spanish: bool,
    nodes: Vec<Node>,
}

fn build(all: &[Device], is_spanish: bool) -> Vec<Node> {
    let mut builder = Builder {
        is_spanish,
        nodes: Vec::new(),
    };
    builder.add_system();
    let of_kind = |wanted: u32| all.iter().filter(move |one| one.kind == wanted);
    for one in of_kind(kind::PCI) {
        builder.add_pci(one, all);
    }
    for (number, one) in of_kind(kind::DISK).enumerate() {
        builder.add_disk(one, number, all);
    }
    // First the hubs from which others hang.
    let mut plugged: Vec<&Device> = of_kind(kind::USB).collect();
    plugged.sort_by_key(|one| one.place >> 8);
    for one in plugged {
        builder.add_usb(one, all);
    }
    for one in of_kind(kind::CHILD) {
        builder.add_child(one, all);
    }
    for one in of_kind(kind::HID).filter(|one| one.controller == device::NONE) {
        builder.add_inner(one);
    }
    for one in all {
        builder.add_other(one, all);
    }
    builder.nodes
}

fn pci_id(one: &Device) -> String {
    format!(
        r"PCI\VEN_{:04X}&DEV_{:04X}&SUBSYS_{:08X}&REV_{:02X}\3&{:X}&0&{:02X}",
        one.vendor,
        one.product,
        one.subsystem,
        one.revision,
        one.place >> 8,
        one.place & 0xFF
    )
}

fn root_hub(controller: &Device) -> String {
    format!(r"USB\ROOT_HUB30\4&{:X}&0&0", controller.place)
}

/// The one in that place, of the PCI ones.
fn controller(all: &[Device], place: u32) -> Option<&Device> {
    let mut all = all.iter();
    all.find(|one| one.kind == kind::PCI && one.place == place)
}

/// The port of the last hub in which something is, and the place of that hub: zero for the computer.
fn hub_of(place: u32) -> (u32, u32) {
    let route = place >> 8;
    if route == 0 {
        return (place & 0xFF, 0);
    }
    let last = (31 - route.leading_zeros()) / 4 * 4;
    let hub = place & 0xFF | (route & ((1 << last) - 1)) << 8;
    (route >> last, hub)
}

fn usb_id(one: &Device) -> String {
    Id(one).to_string()
}

/// The name by which the kernel opens it, which has its ID and the class.
fn interface(one: &Device, id: &str) -> Option<(Guid, String)> {
    let path = format!(r"{}#{id}", Id(one)).replace('\\', "#");
    let path = format!(r"\\?\{}", path.to_ascii_lowercase());
    Some((Guid::read(id)?, path))
}

/// Those that its driver of Windows has given to a USB device, or to one of its functions.
fn of_usb(one: &Device, id: &str, all: &[Device]) -> Vec<(Guid, String)> {
    let line = match one.kind {
        kind::FUNCTION => one.line,
        _ => device::NONE,
    };
    let is_it = |other: &&Device| {
        (other.kind, other.reserved) == (kind::INTERFACE, 1)
            && (other.controller, other.place, other.line) == (one.controller, one.place, line)
    };
    let all = all.iter().filter(is_it);
    all.filter_map(|other| given_interface(other, id)).collect()
}

/// What Windows calls something by its class.
fn usb_classes(one: &Device) -> Vec<String> {
    let [_, a, b, c] = one.class.to_be_bytes();
    alloc::vec![
        format!(r"USB\Class_{a:02X}&SubClass_{b:02X}&Prot_{c:02X}"),
        format!(r"USB\Class_{a:02X}&SubClass_{b:02X}"),
        format!(r"USB\Class_{a:02X}"),
    ]
}

/// The same, of those that a driver of Windows gives to its device.
fn given_interface(one: &Device, id: &str) -> Option<(Guid, String)> {
    let (class, rest) = (text(&one.name), text(&one.serial));
    let path = format!(r"\\?\{}#{class}", id.replace('\\', "#")).to_ascii_lowercase();
    let path = match rest.is_empty() {
        true => path,
        false => format!(r"{path}\{rest}"),
    };
    Some((Guid::read(&class)?, path))
}

/// What a collection of an HID device is for, by its page and its usage.
fn input_of(functions: u32) -> (&'static Class, Words, &'static str) {
    let (page, usage) = (functions >> 16, functions & 0xFFFF);
    match (page, usage) {
        (1, 2) => (
            &names::MOUSE,
            ("Mouse compatible con HID", "HID-compliant mouse"),
            "HID_DEVICE_SYSTEM_MOUSE",
        ),
        (1, 6 | 7) => (
            &names::KEYBOARD,
            ("Dispositivo de teclado HID", "HID Keyboard Device"),
            "HID_DEVICE_SYSTEM_KEYBOARD",
        ),
        (1, 4 | 5) => (
            &names::HID,
            (
                "Dispositivo de juego compatible con HID",
                "HID-compliant game controller",
            ),
            "HID_DEVICE_SYSTEM_GAME",
        ),
        (1, 0x80) => (
            &names::HID,
            (
                "Controlador de sistema compatible con HID",
                "HID-compliant system controller",
            ),
            "HID_DEVICE_SYSTEM_CONTROL",
        ),
        (0x0C, 1) => (
            &names::HID,
            (
                "Dispositivo de control del consumidor compatible con HID",
                "HID-compliant consumer control device",
            ),
            "HID_DEVICE_SYSTEM_CONSUMER",
        ),
        (0x0D, 4) => (
            &names::HID,
            (
                "Pantalla táctil compatible con HID",
                "HID-compliant touch screen",
            ),
            "",
        ),
        (0xFF00.., _) => (
            &names::HID,
            (
                "Dispositivo compatible con HID definido por el proveedor",
                "HID-compliant vendor-defined device",
            ),
            "",
        ),
        _ => (
            &names::HID,
            ("Dispositivo compatible con HID", "HID-compliant device"),
            "",
        ),
    }
}

impl Builder {
    fn say(&self, (spanish, english): Words) -> String {
        match self.is_spanish {
            true => spanish,
            false => english,
        }
        .to_string()
    }

    /// Two sticks of the same brand may say that they have the same number.
    fn add(&mut self, mut node: Node) -> String {
        let is_taken = |id: &str| self.nodes.iter().any(|one| one.id == id);
        if is_taken(&node.id) {
            let mut others = (2..).map(|number| format!("{}&{number}", node.id));
            node.id = others.find(|id| !is_taken(id)).unwrap_or_default();
        }
        let id = node.id.clone();
        self.nodes.push(node);
        id
    }

    /// One of those that every computer has.
    fn standard(&self, id: &str, parent: &str, class: &'static Class, words: Words) -> Node {
        let hardware = id.rsplit_once('\\').map_or(id, |(start, _)| start);
        Node {
            id: id.into(),
            parent: parent.into(),
            class: Some(class),
            description: self.say(words),
            maker: self.say((
                "(Dispositivos de sistema estándar)",
                "(Standard system devices)",
            )),
            hardware: alloc::vec![hardware.into()],
            ..Node::default()
        }
    }

    fn add_system(&mut self) {
        self.nodes.push(Node {
            id: ROOT.into(),
            ..Node::default()
        });
        let words = ("Equipo basado en x64 ACPI", "ACPI x64-based PC");
        let mut machine = self.standard(MACHINE, ROOT, &names::COMPUTER, words);
        machine.maker = self.say(("(Equipos estándar)", "(Standard computers)"));
        machine.service = "acpi".into();
        self.add(machine);
        type Fixed<'a> = (&'a str, &'a str, Words, &'a str, &'a [Region], Option<u32>);
        let others: [Fixed; 5] = [
            (
                FIRMWARE,
                MACHINE,
                ("Sistema compatible con ACPI", "ACPI-Compliant System"),
                "acpi",
                &[],
                None,
            ),
            (
                PCI,
                FIRMWARE,
                ("Complejo raíz PCI Express", "PCI Express Root Complex"),
                "pci",
                &[ports(0xCF8, 8)],
                None,
            ),
            (
                r"ACPI\PNP0000\4&0&0",
                FIRMWARE,
                (
                    "Controladora de interrupciones programable",
                    "Programmable interrupt controller",
                ),
                "pic",
                &[ports(0x20, 2), ports(0xA0, 2)],
                None,
            ),
            (
                r"ACPI\PNP0100\4&0&0",
                FIRMWARE,
                ("Cronómetro del sistema", "System timer"),
                "timer",
                &[ports(0x40, 4)],
                Some(0),
            ),
            (
                r"ACPI\PNP0B00\4&0&0",
                FIRMWARE,
                (
                    "CMOS de sistema/reloj en tiempo real",
                    "System CMOS/real time clock",
                ),
                "rtc",
                &[ports(0x70, 2)],
                None,
            ),
        ];
        for (id, parent, words, service, regions, line) in others {
            let node = Node {
                service: service.into(),
                regions: regions.to_vec(),
                line,
                ..self.standard(id, parent, &names::SYSTEM, words)
            };
            self.add(node);
        }
        self.add_processors();
    }

    fn add_processors(&mut self) {
        let base = __cpuid(0);
        let maker: Vec<u8> = [base.ebx, base.edx, base.ecx]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        let maker = String::from_utf8_lossy(&maker).to_string();
        let version = __cpuid(1).eax;
        let field = |at: u32, mask: u32| version >> at & mask;
        let (mut family, mut model) = (field(8, 0xF), field(4, 0xF));
        if family == 6 || family == 15 {
            model |= field(16, 0xF) << 4;
        }
        if family == 15 {
            family += field(20, 0xFF);
        }
        const BRAND: u32 = 0x8000_0002;
        let brand = match __cpuid(0x8000_0000).eax >= BRAND + 2 {
            true => {
                let leaves = (BRAND..BRAND + 3).map(__cpuid);
                let bytes: Vec<u8> = leaves
                    .flat_map(|leaf| [leaf.eax, leaf.ebx, leaf.ecx, leaf.edx])
                    .flat_map(u32::to_le_bytes)
                    .take_while(|&byte| byte != 0)
                    .collect();
                String::from_utf8_lossy(&bytes).trim().to_string()
            }
            false => String::new(),
        };
        let words = match maker.as_str() {
            "GenuineIntel" => ("Procesador Intel", "Intel Processor"),
            "AuthenticAMD" => ("Procesador AMD", "AMD Processor"),
            _ => ("Procesador", "Processor"),
        };
        let start = format!(
            r"ACPI\{}_-_X64_FAMILY_{family}_MODEL_{model}",
            for_id(&maker)
        );
        for number in 0..crate::system::processors() {
            let id = format!(r"{start}_-_{}\_{number}", for_id(&brand));
            let node = Node {
                name: brand.clone(),
                maker: maker.clone(),
                service: "processor".into(),
                hardware: alloc::vec![start.clone(), r"ACPI\Processor".into()],
                ..self.standard(&id, FIRMWARE, &names::PROCESSOR, words)
            };
            self.add(node);
        }
    }

    fn add_pci(&mut self, one: &Device, all: &[Device]) {
        const BRIDGE: u32 = 0x06;
        let (vendor, product, class) = (one.vendor, one.product, one.class);
        let (bus, slot, part) = (one.place >> 8, one.place >> 3 & 0x1F, one.place & 7);
        let is_bridge = class >> 16 == BRIDGE;
        let is_foreign = one.functions & function::FOREIGN != 0;
        let is_unknown = (one.state == state::UNKNOWN || is_foreign) && !is_bridge;
        let (known, words) = names::by_class(class);
        let maker = names::maker(vendor).unwrap_or_default();
        let description = match names::product(vendor, product) {
            Some(name) if !is_unknown => name.into(),
            _ if one.driver() == "wifi" => match self.is_spanish {
                true => format!("Adaptador de red inalámbrica {maker}"),
                false => format!("{maker} Wireless Network Adapter"),
            },
            _ => self.say(words),
        };
        let start = format!(r"PCI\VEN_{vendor:04X}&DEV_{product:04X}");
        let long = format!("{:06X}", class);
        let short = &long[..4];
        let (subsystem, revision) = (one.subsystem, one.revision);
        let mut buses = all
            .iter()
            .filter(|other| bus != 0 && other.behind == bus && other.place != one.place);
        let parent = buses.next().map_or(PCI.into(), pci_id);
        let above = self.nodes.iter().find(|node| node.id == parent);
        let above = above.map(|node| node.path.clone()).unwrap_or_default();
        let above = if above.is_empty() {
            "PCIROOT(0)".into()
        } else {
            above
        };
        let path = format!("{above}#PCI({slot:02X}{part:02X})");
        let service = match one.driver() {
            "" if is_bridge => "pci",
            driver => driver,
        };
        let is_theirs = vendor == 0x80EE && product == 0xCAFE;
        let node = Node {
            id: pci_id(one),
            parent,
            class: (!is_unknown).then_some(if is_theirs { &names::SYSTEM } else { known }),
            description,
            maker: if is_unknown {
                String::new()
            } else {
                maker.into()
            },
            hardware: alloc::vec![
                format!("{start}&SUBSYS_{subsystem:08X}&REV_{revision:02X}"),
                format!("{start}&SUBSYS_{subsystem:08X}"),
                format!("{start}&CC_{long}"),
                format!("{start}&CC_{short}"),
            ],
            compatible: alloc::vec![
                format!("{start}&REV_{revision:02X}"),
                start.clone(),
                format!(r"PCI\VEN_{vendor:04X}&CC_{long}"),
                format!(r"PCI\VEN_{vendor:04X}&CC_{short}"),
                format!(r"PCI\VEN_{vendor:04X}"),
                format!(r"PCI\CC_{long}"),
                format!(r"PCI\CC_{short}"),
            ],
            location: match self.is_spanish {
                true => format!("Bus PCI {bus}, dispositivo {slot}, función {part}"),
                false => format!("PCI bus {bus}, device {slot}, function {part}"),
            },
            path,
            service: service.into(),
            bus: Some(bus),
            address: Some(slot << 16 | part),
            problem: match one.state {
                state::FAILED => problem::CANNOT_START,
                state::DISABLED => problem::DISABLED,
                state::WORKS if is_foreign => 0,
                _ if is_unknown => problem::NO_DRIVER,
                _ => 0,
            },
            place: is_unknown.then_some(Place::Pci(one.place)),
            interfaces: all
                .iter()
                .filter(|other| (other.kind, other.reserved) == (kind::INTERFACE, 0))
                .filter(|other| other.controller == one.place)
                .filter_map(|other| given_interface(other, &pci_id(one)))
                .collect(),
            regions: one
                .regions
                .iter()
                .filter(|one| one.size != 0)
                .copied()
                .collect(),
            line: (one.line != device::NONE).then_some(one.line),
            own: switch_of(one),
            ..Node::default()
        };
        self.add(node);
        if one.driver() == "xhci" && one.state != state::DISABLED {
            let hub = Node {
                maker: self.say(("(Concentradores USB estándar)", "(Standard USB HUBs)")),
                service: "usbhub".into(),
                path: format!(
                    "{}#USBROOT(0)",
                    self.nodes.last().map_or("", |node| &node.path)
                ),
                ..self.standard(
                    &root_hub(one),
                    &pci_id(one),
                    &names::USB,
                    ("Concentrador raíz USB (USB 3.0)", "USB Root Hub (USB 3.0)"),
                )
            };
            self.add(hub);
        }
    }

    fn disk(&self, id: String, parent: String, name: &str) -> Node {
        let words = ("Unidad de disco", "Disk drive");
        Node {
            name: name.into(),
            maker: self.say(("(Unidades de disco estándar)", "(Standard disk drives)")),
            service: "disk".into(),
            compatible: alloc::vec!["GenDisk".into()],
            ..self.standard(&id, &parent, &names::DISK, words)
        }
    }

    fn add_disk(&mut self, one: &Device, number: usize, all: &[Device]) {
        let above = controller(all, one.controller);
        let name = text(&one.name);
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let bus = match above.map(Device::driver) {
            Some("ahci" | "ide") => "IDE",
            _ => "SCSI",
        };
        let id = format!(r"{bus}\DISK{}\4&0&{number:X}", for_id(&name));
        let parent = above.map_or(FIRMWARE.into(), pci_id);
        let node = self.disk(id, parent, &name);
        self.add(node);
    }

    fn add_usb(&mut self, one: &Device, all: &[Device]) {
        let Some(controller) = controller(all, one.controller) else {
            return;
        };
        let (vendor, product, revision) = (one.vendor, one.product, one.revision);
        let (port, hub) = hub_of(one.place);
        let is_hub = |other: &&Device| {
            (other.kind, other.controller, other.place) == (kind::USB, one.controller, hub)
        };
        let parent = match all.iter().find(is_hub) {
            Some(hub) => usb_id(hub),
            None => root_hub(controller),
        };
        let above = self.nodes.iter().find(|node| node.id == parent);
        let path = above.map(|node| format!("{}#USB({port})", node.path));
        let (maker, name) = (text(&one.maker), text(&one.name));
        /// Those that windrost uses itself.
        const KNOWN: u32 = function::KEYBOARD
            | function::MOUSE
            | function::BLUETOOTH
            | function::STORAGE
            | function::WIFI
            | function::HUB;
        let has = |function: u32| one.functions & function != 0;
        // Those that programs use on their own.
        let parts: Vec<&Device> = all
            .iter()
            .filter(|part| {
                [kind::HID, kind::WINUSB].contains(&part.kind)
                    && (part.controller, part.place) == (one.controller, one.place)
            })
            .collect();
        let is_whole = parts.iter().all(|part| part.reserved == 0);
        // Of one that is disabled only the kinds of its parts are known.
        let is_composite = has(function::COMPOSITE) || !parts.is_empty() && !is_whole;
        let is_composite = is_composite && !has(KNOWN);
        let has_raw = parts.iter().any(|part| part.kind == kind::WINUSB);
        let is_free = (has_raw || has(function::WINUSB)) && is_whole && !has(function::COMPOSITE);
        let is_input = has(function::KEYBOARD | function::MOUSE | function::INPUT);
        let is_input = is_input || !parts.is_empty();
        let is_foreign = has(function::FOREIGN);
        // Nobody uses anything of it, or only some of its functions.
        let is_shell = is_composite && parts.is_empty() && one.state == state::WORKS;
        let is_unknown = one.state == state::UNKNOWN || is_shell;
        let named = |words: Words| match name.is_empty() {
            true => self.say(words),
            false => name.clone(),
        };
        let (class, description) = if (vendor, product) == (0, 0) {
            (
                Some(&names::USB),
                self.say((
                    "Dispositivo USB desconocido (error de solicitud de descriptor de dispositivo)",
                    "Unknown USB Device (Device Descriptor Request Failed)",
                )),
            )
        } else if has(function::HUB) {
            let words = ("Concentrador USB genérico", "Generic USB Hub");
            (Some(&names::USB), self.say(words))
        } else if has(function::STORAGE) {
            let words = (
                "Dispositivo de almacenamiento USB",
                "USB Mass Storage Device",
            );
            (Some(&names::USB), self.say(words))
        } else if has(function::BLUETOOTH) {
            let words = ("Adaptador Bluetooth genérico", "Generic Bluetooth Adapter");
            (Some(&names::BLUETOOTH), self.say(words))
        } else if has(function::WIFI) {
            let words = (
                "Adaptador de red inalámbrica USB",
                "USB Wireless Network Adapter",
            );
            (Some(&names::NET), named(words))
        } else if is_free {
            (
                Some(&names::USB_DEVICE),
                named(("Dispositivo WinUsb", "WinUsb Device")),
            )
        } else if is_composite {
            let words = ("Dispositivo compuesto USB", "USB Composite Device");
            (Some(&names::USB), self.say(words))
        } else if is_input {
            let words = ("Dispositivo de entrada USB", "USB Input Device");
            (Some(&names::HID), self.say(words))
        } else {
            (None, named(("Dispositivo USB", "USB Device")))
        };
        let service = match () {
            _ if has(function::HUB) => "usbhub",
            _ if has(function::STORAGE) => "usbstor",
            _ if has(function::BLUETOOTH) => "bthusb",
            _ if has(function::WIFI) => "wifi",
            _ if is_free => "WinUSB",
            _ if is_composite => "usbccgp",
            _ if is_input => "hidusb",
            _ => "",
        };
        let start = format!(r"USB\VID_{vendor:04X}&PID_{product:04X}");
        let standard = (
            "(Dispositivo de host USB estándar)",
            "(Standard USB Host Controller)",
        );
        let node = Node {
            id: usb_id(one),
            parent,
            class,
            description,
            maker: match class {
                None => String::new(),
                _ if maker.is_empty() => self.say(standard),
                _ => maker.clone(),
            },
            reported: name.clone(),
            hardware: alloc::vec![format!("{start}&REV_{revision:04X}"), start.clone()],
            compatible: usb_classes(one),
            location: format!("Port_#{port:04}.Hub_#{:04}", 1 + (hub & 0xFF)),
            path: path.unwrap_or_default(),
            service: service.into(),
            address: Some(port),
            problem: match one.state {
                _ if (vendor, product) == (0, 0) => problem::REPORTED,
                state::DISABLED => problem::DISABLED,
                state::FAILED => problem::CANNOT_START,
                state::UNKNOWN => problem::NO_DRIVER,
                _ => 0,
            },
            interfaces: match parts[..] {
                [part] if is_free => interface(part, &text(&part.name)).into_iter().collect(),
                _ => of_usb(one, &usb_id(one), all),
            },
            place: Place::of(one).filter(|_| is_foreign || is_unknown),
            is_new: is_unknown,
            own: switch_of(one),
            ..Node::default()
        };
        let place = (node.location.clone(), node.path.clone());
        let id = self.add(node);
        if one.state == state::DISABLED {
            // Nothing hangs from it.
            return;
        }
        let functions = all.iter().filter(|other| {
            (other.kind, other.controller, other.place)
                == (kind::FUNCTION, one.controller, one.place)
        });
        let functions: Vec<&Device> = functions.collect();
        for part in parts {
            // The one that has WinUSB because of what has been installed goes with the others.
            if !functions.iter().any(|one| one.line == part.line) {
                self.add_part(part, &id, &place);
            }
        }
        for function in functions {
            self.add_function(function, &id, &place, all);
        }
        let instance = format!("6&{:X}&{:X}&0", one.controller, one.place);
        if has(function::STORAGE) {
            let whole = format!("{maker} {name}");
            let whole = whole.split_whitespace().collect::<Vec<_>>().join(" ");
            let model = format!(
                r"USBSTOR\DISK&VEN_{}&PROD_{}\{instance}",
                for_id(&maker),
                for_id(&name)
            );
            let interfaces = ejection::interfaces(one, &model);
            let node = self.disk(model, id.clone(), &format!("{whole} USB Device"));
            let node = Node { interfaces, ..node };
            self.add(node);
        }
        let inputs = [
            (
                function::KEYBOARD,
                &names::KEYBOARD,
                ("Dispositivo de teclado HID", "HID Keyboard Device"),
                "kbdhid",
                "UP:0001_U:0006",
            ),
            (
                function::MOUSE,
                &names::MOUSE,
                ("Mouse compatible con HID", "HID-compliant mouse"),
                "mouhid",
                "UP:0001_U:0002",
            ),
        ];
        for (at, (what, class, words, service, usage)) in inputs.into_iter().enumerate() {
            if has(what) {
                let child = format!(
                    r"HID\VID_{vendor:04X}&PID_{product:04X}&COL{:02}\{instance}",
                    at + 1
                );
                let mut node = self.standard(&child, &id, class, words);
                node.hardware.push(format!("HID_DEVICE_{usage}"));
                node.maker = self.say(match what {
                    function::KEYBOARD => ("(Teclados estándar)", "(Standard keyboards)"),
                    _ => ("(Dispositivos de mouse estándar)", "(Standard mouse types)"),
                });
                node.service = service.into();
                self.add(node);
            }
        }
    }

    /// What a device with several functions has and windrost does not use.
    fn add_function(
        &mut self,
        one: &Device,
        whole: &str,
        (location, path): &(String, String),
        all: &[Device],
    ) {
        let (vendor, product, revision) = (one.vendor, one.product, one.revision);
        let start = format!(r"USB\VID_{vendor:04X}&PID_{product:04X}");
        let (name, line) = (text(&one.name), one.line);
        let id = InterfaceId(one).to_string();
        let node = Node {
            parent: whole.into(),
            description: match name.is_empty() {
                true => self.say(("Dispositivo USB", "USB Device")),
                false => name.clone(),
            },
            reported: name,
            hardware: alloc::vec![
                format!("{start}&REV_{revision:04X}&MI_{line:02X}"),
                format!("{start}&MI_{line:02X}"),
            ],
            compatible: usb_classes(one),
            location: location.clone(),
            path: format!("{path}#USBMI({line})"),
            service: one.driver().into(),
            address: Some(line),
            problem: match one.state {
                state::FAILED => problem::CANNOT_START,
                state::UNKNOWN => problem::NO_DRIVER,
                _ => 0,
            },
            interfaces: {
                let is_it = |part: &&Device| {
                    let place = (part.kind, part.controller, part.place);
                    place == (kind::WINUSB, one.controller, one.place) && part.line == line
                };
                let of_programs = all.iter().filter(is_it);
                let of_programs = of_programs.filter_map(|part| interface(part, &text(&part.name)));
                of_programs.chain(of_usb(one, &id, all)).collect()
            },
            place: Place::of(one),
            is_new: one.state == state::UNKNOWN,
            id,
            ..Node::default()
        };
        self.add(node);
    }

    /// One of those that programs use on their own, and the interface that it is in if the device has
    /// more.
    fn add_part(&mut self, part: &Device, whole: &str, (location, path): &(String, String)) {
        let is_hid = part.kind == kind::HID;
        let (vendor, product, revision) = (part.vendor, part.product, part.revision);
        let mut parent = whole.to_string();
        let start = match part.reserved {
            0 => format!("VID_{vendor:04X}&PID_{product:04X}"),
            _ => format!("VID_{vendor:04X}&PID_{product:04X}&MI_{:02X}", part.line),
        };
        if part.reserved != 0 {
            parent = InterfaceId(part).to_string();
            if !self.nodes.iter().any(|node| node.id == parent) {
                let words = match is_hid {
                    true => ("Dispositivo de entrada USB", "USB Input Device"),
                    false => ("Dispositivo WinUsb", "WinUsb Device"),
                };
                let class = if is_hid {
                    &names::HID
                } else {
                    &names::USB_DEVICE
                };
                let mut node = self.standard(&parent, whole, class, words);
                node.maker = match is_hid {
                    true => self.say(names::STANDARD_HID),
                    false => text(&part.maker),
                };
                node.service = if is_hid { "hidusb" } else { "WinUSB" }.into();
                node.location.clone_from(location);
                node.path = format!("{path}#USBMI({})", part.line);
                node.address = Some(part.line);
                if !is_hid {
                    node.interfaces.extend(interface(part, &text(&part.name)));
                }
                self.add(node);
            }
        }
        if !is_hid {
            return;
        }
        let (class, words, what) = input_of(part.functions);
        let mut node = self.standard(&Id(part).to_string(), &parent, class, words);
        let start = match part.behind {
            0 => start,
            one => format!("{start}&Col{one:02X}"),
        };
        let (page, usage) = (part.functions >> 16, part.functions & 0xFFFF);
        node.hardware = alloc::vec![
            format!(r"HID\{start}&REV_{revision:04X}"),
            format!(r"HID\{start}"),
            format!("HID_DEVICE_UP:{page:04X}_U:{usage:04X}"),
        ];
        if !what.is_empty() {
            node.hardware.push(what.into());
        }
        node.hardware.push("HID_DEVICE".into());
        node.maker = self.say(names::STANDARD_HID);
        node.service = match class.name {
            "Keyboard" => "kbdhid",
            "Mouse" => "mouhid",
            _ => "",
        }
        .into();
        node.interfaces.extend(interface(part, HID_INTERFACE));
        self.add(node);
    }

    /// One of those of an HID device that is not a USB one: it is inside the laptop, through I2C.
    fn add_inner(&mut self, part: &Device) {
        let (vendor, product) = (part.vendor, part.product);
        let id = format!(r"ACPI\I2C{vendor:04X}{product:04X}\4&1&{}", part.place);
        if !self.nodes.iter().any(|node| node.id == id) {
            let words = ("Dispositivo I2C HID", "I2C HID Device");
            let mut node = self.standard(&id, FIRMWARE, &names::HID, words);
            node.maker = self.say(names::STANDARD_HID);
            node.service = part.driver().into();
            self.add(node);
        }
        self.add_part(part, &id, &Default::default());
    }

    /// What the driver of another one has found in it.
    fn add_child(&mut self, one: &Device, all: &[Device]) {
        let is_parent = |other: &&Device| match one.reserved {
            0 => (other.kind, other.place) == (kind::PCI, one.controller),
            _ => {
                let line = match other.kind {
                    kind::USB => device::NONE,
                    kind::FUNCTION => other.line,
                    _ => return false,
                };
                (other.controller, other.place, line) == (one.controller, one.place, one.line)
            }
        };
        let Some(parent) = all.iter().find(is_parent) else {
            return;
        };
        let id = Id(one).to_string();
        let interfaces = all.iter().filter(|other| {
            (other.kind, other.reserved, other.controller) == (kind::INTERFACE, 2, one.behind)
        });
        let node = Node {
            parent: match parent.kind {
                kind::PCI => pci_id(parent),
                _ => usb_id(parent),
            },
            description: self.say(("Dispositivo desconocido", "Unknown device")),
            problem: match one.state {
                state::WORKS => 0,
                state::FAILED => problem::CANNOT_START,
                _ => problem::NO_DRIVER,
            },
            interfaces: interfaces
                .filter_map(|other| given_interface(other, &id))
                .collect(),
            is_child: true,
            id,
            ..Node::default()
        };
        self.add(node);
    }

    /// Those that are not found on any bus.
    fn add_other(&mut self, one: &Device, all: &[Device]) {
        let (id, class, words, maker, regions, line): (_, _, _, Words, Vec<Region>, _) =
            match one.kind {
                kind::KEYBOARD => (
                    r"ACPI\PNP0303\4&0&0".to_string(),
                    &names::KEYBOARD,
                    ("Teclado estándar PS/2", "Standard PS/2 Keyboard"),
                    ("(Teclados estándar)", "(Standard keyboards)"),
                    alloc::vec![ports(0x60, 1), ports(0x64, 1)],
                    Some(1),
                ),
                kind::MOUSE => (
                    r"ACPI\PNP0F13\4&0&0".into(),
                    &names::MOUSE,
                    ("Mouse compatible PS/2", "PS/2 Compatible Mouse"),
                    ("(Dispositivos de mouse estándar)", "(Standard mouse types)"),
                    Vec::new(),
                    Some(12),
                ),
                kind::SERIAL => {
                    let (base, line) = if one.place == 2 {
                        (0x2F8, 3)
                    } else {
                        (0x3F8, 4)
                    };
                    (
                        format!(r"ACPI\PNP0501\{}", one.place),
                        &names::PORTS,
                        ("Puerto de comunicaciones", "Communications Port"),
                        ("(Tipos de puerto estándar)", "(Standard port types)"),
                        alloc::vec![ports(base, 8)],
                        Some(line),
                    )
                }
                kind::TOUCHPAD => (
                    format!(r"ACPI\I2C{:04X}{:04X}\4&0&0", one.vendor, one.product),
                    &names::HID,
                    ("Dispositivo I2C HID", "I2C HID Device"),
                    names::STANDARD_HID,
                    Vec::new(),
                    None,
                ),
                kind::POWER_BUTTON => (
                    r"ACPI\PNP0C0C\4&0&0".into(),
                    &names::SYSTEM,
                    ("Botón de encendido ACPI", "ACPI Power Button"),
                    (
                        "(Dispositivos de sistema estándar)",
                        "(Standard system devices)",
                    ),
                    Vec::new(),
                    None,
                ),
                kind::SCREEN => (
                    r"DISPLAY\DEFAULT_MONITOR\4&0&0".into(),
                    &names::MONITOR,
                    ("Monitor genérico que no es PnP", "Generic Non-PnP Monitor"),
                    ("(Tipos de monitor estándar)", "(Standard monitor types)"),
                    Vec::new(),
                    None,
                ),
                _ => return,
            };
        const DISPLAY: u32 = 0x03;
        let card = all.iter().find(|other| {
            other.kind == kind::PCI && other.class >> 16 == DISPLAY && other.state == state::WORKS
        });
        let parent = match card {
            Some(card) if one.kind == kind::SCREEN => pci_id(card),
            _ => FIRMWARE.into(),
        };
        let mut node = Node {
            maker: self.say(maker),
            service: match one.kind {
                kind::SCREEN => "monitor",
                _ => one.driver(),
            }
            .into(),
            regions,
            line,
            ..self.standard(&id, &parent, class, words)
        };
        if one.kind == kind::SERIAL {
            node.name = format!("{} (COM{})", node.description, one.place);
        }
        let id = self.add(node);
        if one.kind == kind::TOUCHPAD {
            let child = format!(r"HID\VID_{:04X}&PID_{:04X}\5&0&0", one.vendor, one.product);
            let words = ("Panel táctil compatible con HID", "HID-compliant touch pad");
            let mut node = self.standard(&child, &id, &names::HID, words);
            node.hardware.push("HID_DEVICE_UP:000D_U:0005".into());
            node.service = "mouhid".into();
            self.add(node);
        }
    }
}

const fn ports(start: u64, size: u64) -> Region {
    Region {
        start,
        size,
        is_ports: 1,
    }
}
