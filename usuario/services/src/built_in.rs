//! The services of Windows whose work is done here by the kernel, by the libraries, by
//! `lsass.exe` or by `services.exe` itself. There is nothing to start or to stop, but programs look for them, and
//! their own services say that they need them: they are always running, and cannot be changed.
//!
//! They are not in the registry. Their names, paths and groups are those of Windows, also where
//! there is no such file here.

use crate::store::Settings;
use comun::service::{kind, start};

/// Name, what it is called for a person, and what it does.
const SERVICES: [(&str, &str, &str); 21] = [
    (
        "Schedule",
        "Task Scheduler",
        "Runs programs at the times and in the cases that the scheduled tasks say. It is part of \
         the service manager and cannot be stopped.",
    ),
    (
        "AudioEndpointBuilder",
        "Windows Audio Endpoint Builder",
        "Knows the sound devices. The kernel does it.",
    ),
    (
        "Audiosrv",
        "Windows Audio",
        "Mixes the sound of the programs. The kernel does it.",
    ),
    (
        "BFE",
        "Base Filtering Engine",
        "Applies the rules of the firewall. The kernel does it.",
    ),
    (
        "CryptSvc",
        "Cryptographic Services",
        "Checks signatures and certificates. The libraries of each program do it.",
    ),
    (
        "DcomLaunch",
        "DCOM Server Process Launcher",
        "Is here for the services that need it. COM objects that are a program of their own are \
         not opened yet.",
    ),
    (
        "Dhcp",
        "DHCP Client",
        "Asks the network for the address of this computer. The kernel does it.",
    ),
    (
        "Dnscache",
        "DNS Client",
        "Finds the addresses of the names. The libraries of each program do it, and the service \
         manager for confined ones.",
    ),
    (
        "DeviceInstall",
        "Device Install Service",
        "Gives its driver to what is connected, if it has been installed. The service manager does it.",
    ),
    (
        "EventSystem",
        "COM+ Event System",
        "Is here for the services that need it.",
    ),
    (
        "KeyIso",
        "CNG Key Isolation",
        "Keeps the keys of the programs. The libraries of each program do it.",
    ),
    (
        "mpssvc",
        "Windows Defender Firewall",
        "Decides what can come in from the network. The kernel does it.",
    ),
    (
        "NlaSvc",
        "Network Location Awareness",
        "Knows which network the computer is in. The service manager does it.",
    ),
    (
        "nsi",
        "Network Store Interface Service",
        "Tells the programs how the network is. The kernel does it.",
    ),
    (
        "PlugPlay",
        "Plug and Play",
        "Finds the devices that are connected. The kernel does it.",
    ),
    (
        "Power",
        "Power",
        "Turns the computer off and restarts it. The kernel does it.",
    ),
    (
        "ProfSvc",
        "User Profile Service",
        "Prepares the folders and the registry of the user.",
    ),
    (
        "RpcSs",
        "Remote Procedure Call (RPC)",
        "Is here for the services that need it. There are no remote procedure calls yet.",
    ),
    (
        "SamSs",
        "Security Accounts Manager",
        "Keeps the accounts of this computer and the local policy, and checks the passwords.",
    ),
    (
        "Spooler",
        "Print Spooler",
        "Prints to PDF files, which is the only printer. The libraries of each program do it, without \
         a queue.",
    ),
    (
        "SysMain",
        "SysMain",
        "Brings the programs that are used the most to the memory that is free. The service manager \
         does it.",
    ),
];

/// Those that are in `lsass.exe`, as in Windows.
const OF_LSASS: [&str; 2] = ["KeyIso", "SamSs"];

/// Name, what it is called for a person, when it starts and its group. All of them are in the kernel,
/// except `ndis.sys`, which is loaded with the first driver that needs it.
const DRIVERS: [(&str, &str, u32, &str); 4] = [
    (
        "AFD",
        "Ancillary Function Driver for Winsock",
        start::SYSTEM,
        "PNP_TDI",
    ),
    ("NDIS", "NDIS System Driver", start::BOOT, "NDIS Wrapper"),
    ("NetBT", "NetBT", start::SYSTEM, "PNP_TDI"),
    ("Tcpip", "TCP/IP Protocol Driver", start::BOOT, "PNP_TDI"),
];

pub fn all() -> impl Iterator<Item = Settings> {
    let services = SERVICES.map(|(name, display, description)| Settings {
        display: display.into(),
        description: description.into(),
        path: match OF_LSASS.contains(&name) {
            true => r"%SystemRoot%\System32\lsass.exe".into(),
            false => r"%SystemRoot%\System32\services.exe".into(),
        },
        start: start::AUTOMATIC,
        kind: kind::SHARED,
        ..Settings::new(name)
    });
    let drivers = DRIVERS.map(|(name, display, start, group)| Settings {
        display: display.into(),
        path: format!(r"System32\drivers\{}.sys", name.to_lowercase()),
        group: group.into(),
        start,
        kind: kind::KERNEL,
        account: String::new(),
        ..Settings::new(name)
    });
    services.into_iter().chain(drivers)
}
