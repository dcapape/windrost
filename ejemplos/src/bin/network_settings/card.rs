//! The address, the servers of names, the name of the card and switching it off.

use crate::{check, read, wide};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetAdaptersAddresses(
        family: u32,
        flags: u32,
        reserved: u64,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn GetIfTable2(target: *mut *mut u8) -> u32;
    fn FreeMibTable(table: *mut u8);
    fn GetInterfaceDnsSettings(guid: *const [u8; 16], target: *mut Names) -> u32;
    fn SetInterfaceDnsSettings(guid: *const [u8; 16], source: *const Names) -> u32;
    fn FreeInterfaceDnsSettings(settings: *mut Names);
    fn NotifyIpInterfaceChange(
        family: u16,
        callback: extern "system" fn(u64, *const u8, u32),
        context: u64,
        now: u8,
        handle: *mut u64,
    ) -> u32;
    fn CancelMibChangeNotify2(handle: u64) -> u32;
}

/// `DNS_INTERFACE_SETTINGS`.
#[repr(C)]
struct Names {
    version: u32,
    flags: u64,
    domain: *mut u16,
    servers: *mut u16,
    search: *mut u16,
    others: [u32; 4],
    profile: *mut u16,
}

impl Names {
    fn new(flags: u64) -> Self {
        let none = std::ptr::null_mut();
        Self {
            version: 1,
            flags,
            domain: none,
            servers: none,
            search: none,
            others: [0; 4],
            profile: none,
        }
    }
}

/// The one of the only card.
const GUID: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2];

#[derive(Debug, Default, PartialEq)]
struct Card {
    name: String,
    is_automatic: bool,
    short: Option<(IpAddr, u8)>,
    long: Vec<IpAddr>,
    names: Vec<IpAddr>,
    gateways: Vec<IpAddr>,
}

unsafe fn at<T: Copy>(place: u64, offset: u64) -> T {
    unsafe { ((place + offset) as *const T).read_unaligned() }
}

/// `SOCKET_ADDRESS`.
unsafe fn address(place: u64) -> IpAddr {
    unsafe {
        let address: u64 = at(place, 0);
        match at::<u16>(address, 0) {
            2 => Ipv4Addr::from(at::<[u8; 4]>(address, 4)).into(),
            _ => Ipv6Addr::from(at::<[u8; 16]>(address, 8)).into(),
        }
    }
}

/// The places of a linked list.
unsafe fn list(first: u64) -> Vec<u64> {
    let mut all = Vec::new();
    let mut next = first;
    while next != 0 {
        all.push(next);
        next = unsafe { at(next, 8) };
    }
    all
}

/// The real card, if it is on.
fn card() -> Option<Card> {
    const WITH_GATEWAYS: u32 = 0x80;
    const ETHERNET: u32 = 6;
    const DHCP: u32 = 4;
    let mut data = vec![0u64; 4096];
    let mut size = 8 * data.len() as u32;
    unsafe {
        let target = data.as_mut_ptr().cast();
        let status = GetAdaptersAddresses(0, WITH_GATEWAYS, 0, target, &mut size);
        if status != 0 {
            return None;
        }
        let all = list(data.as_ptr() as u64);
        let place = all
            .into_iter()
            .find(|&place| at::<u32>(place, 100) == ETHERNET)?;
        let mut card = Card {
            name: read(at::<u64>(place, 72) as *const u16),
            is_automatic: at::<u32>(place, 92) & DHCP != 0,
            ..Card::default()
        };
        for one in list(at(place, 24)) {
            match address(one + 16) {
                short @ IpAddr::V4(_) => card.short = Some((short, at(one, 56))),
                long => card.long.push(long),
            }
        }
        let addresses = |first| list(first).into_iter().map(|one| address(one + 16));
        card.names = addresses(at(place, 48)).collect();
        card.gateways = addresses(at(place, 208)).collect();
        Some(card)
    }
}

/// The name of the card and whether it is there, in the table that also has the ones that are off.
fn in_table() -> (String, bool) {
    const SIZE: u64 = 1352;
    const ETHERNET: u32 = 6;
    const UP: u32 = 1;
    unsafe {
        let mut table = std::ptr::null_mut();
        GetIfTable2(&mut table);
        let first = table as u64 + 8;
        let rows = (0..at::<u32>(table as u64, 0) as u64).map(|row| first + row * SIZE);
        let mut found = (String::new(), false);
        for row in rows {
            // After the name (28), the description, the two physical addresses and the largest size.
            if at::<u32>(row, 1128) == ETHERNET {
                found = (read((row + 28) as *const u16), at::<u32>(row, 1156) == UP);
            }
        }
        FreeMibTable(table);
        found
    }
}

fn netsh(arguments: &[&str]) -> bool {
    let output = Command::new("netsh").args(arguments).output();
    let output = output.expect("no se puede abrir netsh");
    if !output.status.success() {
        println!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    output.status.success()
}

/// It takes a moment: the network has to answer.
fn wait(is_done: impl Fn(&Card) -> bool) -> Card {
    let start = Instant::now();
    loop {
        let card = card().unwrap_or_default();
        if is_done(&card) || start.elapsed() > Duration::from_secs(15) {
            return card;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

static NOTICES: AtomicU32 = AtomicU32::new(0);

extern "system" fn notice(_context: u64, _row: *const u8, _kind: u32) {
    NOTICES.fetch_add(1, Relaxed);
}

fn chosen_names() -> String {
    const SERVERS: u64 = 2;
    let mut names = Names::new(SERVERS);
    unsafe {
        GetInterfaceDnsSettings(&GUID, &mut names);
        let found = read(names.servers);
        FreeInterfaceDnsSettings(&mut names);
        found
    }
}

pub fn run() {
    let ip = |text: &str| text.parse::<IpAddr>().unwrap();
    // The servers of IPv6 come later than the address.
    let before = wait(|card| card.short.is_some() && card.names.iter().any(IpAddr::is_ipv6));
    check("automática al empezar", before.is_automatic, true);
    let mut handle = 0;
    unsafe { NotifyIpInterfaceChange(0, notice, 0, 0, &mut handle) };

    // Someone is talking when the address changes.
    let listener = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let own = before.short.unwrap().0;
    let talk = TcpStream::connect((own, port));
    check("conexión consigo mismo", talk.is_ok(), true);

    let ipv4 = ["interface", "ipv4"];
    let ipv6 = ["interface", "ipv6"];
    let name = "name=Ethernet";
    let set = [
        &ipv4[..],
        &["set", "address", name, "source=static", "address=10.0.2.77"],
        &["mask=255.255.255.0", "gateway=10.0.2.2"],
    ];
    check("netsh pone la dirección", netsh(&set.concat()), true);
    let now = wait(|card| card.short == Some((ip("10.0.2.77"), 24)));
    check("dirección elegida", now.short, Some((ip("10.0.2.77"), 24)));
    check("ya no es automática", now.is_automatic, false);
    check(
        "sin DNS de la red",
        now.names.iter().any(IpAddr::is_ipv4),
        false,
    );
    check(
        "puerta elegida",
        now.gateways.contains(&ip("10.0.2.2")),
        true,
    );

    let first = [
        "set",
        "dnsservers",
        name,
        "source=static",
        "address=10.0.2.3",
    ];
    let second = ["add", "dnsservers", name, "address=9.9.9.9", "index=2"];
    netsh(&[&ipv4[..], &first].concat());
    netsh(&[&ipv4[..], &second].concat());
    let names = card().unwrap_or_default().names;
    let short: Vec<&IpAddr> = names.iter().filter(|one| one.is_ipv4()).collect();
    check(
        "dos DNS elegidos",
        short,
        vec![&ip("10.0.2.3"), &ip("9.9.9.9")],
    );
    check(
        "los elegidos, aparte",
        chosen_names(),
        "10.0.2.3,9.9.9.9".into(),
    );

    let add = [
        "add",
        "address",
        "interface=Ethernet",
        "address=2001:db8::77/64",
    ];
    netsh(&[&ipv6[..], &add].concat());
    let long = ip("2001:db8::77");
    let now = wait(|card| card.long.contains(&long));
    check("dirección IPv6 elegida", now.long.contains(&long), true);

    let rename = ["interface", "set", "interface", name, "newname=Red de casa"];
    netsh(&rename);
    let now = card().unwrap_or_default();
    check("otro nombre", now.name, "Red de casa".into());
    let bad = [&ipv4[..], &["set", "address", name, "source=dhcp"]].concat();
    check("con el nombre de antes no", netsh(&bad), false);

    let name = "name=Red de casa";
    netsh(&["interface", "set", "interface", name, "admin=disabled"]);
    check("apagada, no está", card(), None);
    check(
        "pero sale en la tabla",
        in_table(),
        ("Red de casa".into(), false),
    );
    let start = Instant::now();
    let answer = std::net::ToSocketAddrs::to_socket_addrs("ejemplo.test:80");
    check("sin red no hay nombres", answer.is_err(), true);
    check(
        "y se sabe enseguida",
        start.elapsed() < Duration::from_secs(5),
        true,
    );

    netsh(&["interface", "set", "interface", name, "admin=enabled"]);
    let now = wait(|card| card.long.contains(&long));
    check(
        "encendida, como estaba",
        now.short,
        Some((ip("10.0.2.77"), 24)),
    );
    check("y con su IPv6", now.long.contains(&long), true);

    // Everything automatic again.
    let delete = [
        "delete",
        "address",
        "interface=Red de casa",
        "address=2001:db8::77",
    ];
    netsh(&[&ipv6[..], &delete].concat());
    netsh(&[&ipv4[..], &["set", "address", name, "source=dhcp"]].concat());
    let none = Names {
        servers: wide("").leak().as_mut_ptr(),
        ..Names::new(2)
    };
    let status = unsafe { SetInterfaceDnsSettings(&GUID, &none) };
    check("quitar los DNS", status, 0);
    netsh(&["interface", "set", "interface", name, "newname=Ethernet"]);
    let now = wait(|card| card.is_automatic && card.short.is_some() && card.names == before.names);
    check("la de la red otra vez", now.short, before.short);
    check("su nombre", now.name, "Ethernet".into());
    check("sus DNS", now.names, before.names);
    check("sin la elegida", now.long.contains(&long), false);

    let ipconfig = |argument: &str| Command::new("ipconfig").arg(argument).output();
    let renew = ipconfig("/renew").unwrap();
    check("ipconfig /renew", renew.status.success(), true);
    ipconfig("/release").unwrap();
    check("devuelta", card().and_then(|card| card.short), None);
    check(
        "pedirla otra vez",
        ipconfig("/renew").unwrap().status.success(),
        true,
    );
    let all = ipconfig("/all").unwrap();
    let all = String::from_utf8_lossy(&all.stdout).into_owned();
    println!("{all}");
    check("ipconfig /all", all.contains(&own.to_string()), true);

    std::thread::sleep(Duration::from_secs(1));
    check("han avisado", NOTICES.load(Relaxed) > 3, true);
    unsafe { CancelMibChangeNotify2(handle) };
}
