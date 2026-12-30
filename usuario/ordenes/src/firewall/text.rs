//! The rules of the firewall in writing: ports, addresses and protocols, as `netsh.exe` and
//! `firewall.exe` show them and as they are typed.

use crate::either;
use comun::firewall::{self, NEAR, Network, Ports, UNUSED};
use std::net::IpAddr;

type Result<T> = std::result::Result<T, String>;

const PROTOCOLS: [(&str, u32); 4] = [
    ("TCP", firewall::TCP),
    ("UDP", firewall::UDP),
    ("ICMPv4", firewall::ICMP),
    ("ICMPv6", firewall::LONG_ICMP),
];

pub fn any() -> &'static str {
    either!("Cualquiera", "Any")
}

/// The addresses of the same network.
pub fn near() -> &'static str {
    either!("Subred local", "Local subnet")
}

/// Without anything to choose, it can be any.
fn is_any(text: &str) -> bool {
    ["", "any", "cualquiera", "*"].contains(&text.trim().to_lowercase().as_str())
}

pub fn protocol(number: u32) -> String {
    if number == firewall::ANY {
        return any().into();
    }
    let known = PROTOCOLS.iter().find(|one| one.1 == number);
    known.map_or_else(|| number.to_string(), |one| one.0.into())
}

pub fn read_protocol(text: &str) -> Result<u32> {
    let text = text.trim();
    if is_any(text) {
        return Ok(firewall::ANY);
    }
    // That is how Windows says "of any kind".
    let name = text.strip_suffix(":any,any").unwrap_or(text);
    let known = PROTOCOLS
        .iter()
        .find(|one| one.0.eq_ignore_ascii_case(name));
    known
        .map(|one| one.1)
        .or_else(|| text.parse().ok().filter(|number| *number < firewall::ANY))
        .ok_or_else(|| {
            either!(
                format!("«{text}» no es un protocolo que se pueda elegir."),
                format!("“{text}” is not a protocol that can be chosen.")
            )
        })
}

pub fn ports(all: &[Ports]) -> String {
    let used = all.iter().filter(|one| !one.is_unused());
    let used: Vec<String> = used
        .map(|one| match one.first == one.last {
            true => one.first.to_string(),
            false => format!("{}-{}", one.first, one.last),
        })
        .collect();
    match used.is_empty() {
        true => any().into(),
        false => used.join(", "),
    }
}

/// Puts what is separated by commas in an array where it may not fit.
fn collect<T: Copy, const N: usize>(
    text: &str,
    nothing: T,
    read: impl Fn(&str) -> Result<T>,
) -> Result<[T; N]> {
    let mut all = [nothing; N];
    if is_any(text) {
        return Ok(all);
    }
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    if parts.len() > N {
        return Err(either!(
            format!("Caben {N} como mucho en cada regla: «{text}»."),
            format!("There can be {N} at most in each rule: “{text}”.")
        ));
    }
    for (place, part) in all.iter_mut().zip(parts) {
        *place = read(part)?;
    }
    Ok(all)
}

pub fn read_ports(text: &str) -> Result<[Ports; firewall::PORTS]> {
    collect(text, Ports::default(), |part| {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let number = |text: &str| text.trim().parse::<u16>().ok().filter(|port| *port != 0);
        match (number(first), number(last)) {
            (Some(first), Some(last)) if first <= last => Ok(Ports { first, last }),
            _ => Err(either!(
                format!(
                    "«{part}» no es un puerto. Valen números del 1 al 65535 e intervalos: 80, \
                     5000-5010."
                ),
                format!(
                    "“{part}” is not a port. Numbers from 1 to 65535 and ranges are valid: 80, \
                     5000-5010."
                )
            )),
        }
    })
}

pub fn networks(all: &[Network]) -> String {
    let used = all.iter().filter(|one| one.kind != UNUSED);
    let used: Vec<String> = used
        .map(|one| match (one.kind, one.parts()) {
            (NEAR, _) => near().into(),
            (_, (IpAddr::V4(address), 32)) => address.to_string(),
            (_, (IpAddr::V6(address), 128)) => address.to_string(),
            (_, (address, length)) => format!("{address}/{length}"),
        })
        .collect();
    match used.is_empty() {
        true => any().into(),
        false => used.join(", "),
    }
}

pub fn read_networks(text: &str) -> Result<[Network; firewall::NETWORKS]> {
    collect(text, Network::default(), |part| {
        if ["localsubnet", "subred local", "local subnet"].contains(&part.to_lowercase().as_str()) {
            return Ok(Network::NEAR);
        }
        let (address, length) = match part.split_once('/') {
            Some((address, length)) => (address.trim(), Some(length.trim())),
            None => (part, None),
        };
        let wrong = || {
            either!(
                format!(
                    "«{part}» no es una dirección. Valen 10.0.0.5, 10.0.0.0/24 y «Subred local»."
                ),
                format!(
                    "“{part}” is not an address. 10.0.0.5, 10.0.0.0/24 and “Local subnet” are \
                     valid."
                )
            )
        };
        let address: IpAddr = address.parse().map_err(|_| wrong())?;
        let address = address.to_canonical();
        let length = match length {
            None if address.is_ipv4() => 32,
            None => 128,
            Some(length) => read_length(length, address).ok_or_else(wrong)?,
        };
        Network::new(address, length).ok_or_else(wrong)
    })
}

/// How many bits, or the mask written as an address.
fn read_length(text: &str, address: IpAddr) -> Option<u32> {
    if let (IpAddr::V4(_), Ok(IpAddr::V4(mask))) = (address, text.parse()) {
        let bits = mask.to_bits();
        return (bits.leading_ones() + bits.trailing_zeros() == 32).then(|| bits.leading_ones());
    }
    text.parse().ok()
}

pub fn yes_or_no(value: bool) -> &'static str {
    if value { either!("Sí", "Yes") } else { "No" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_ports() {
        let same = |text: &str| read_ports(text).map(|all| ports(&all));
        assert_eq!(same("80"), Ok("80".into()));
        assert_eq!(same("80,443, 5000-5010"), Ok("80, 443, 5000-5010".into()));
        for any in ["", "any", " Cualquiera "] {
            assert_eq!(same(any), Ok("Cualquiera".into()));
        }
        for bad in ["0", "65536", "9-3", "80,", "http", "1,2,3,4,5,6,7,8,9"] {
            assert!(read_ports(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn all_networks() {
        let same = |text: &str| read_networks(text).map(|all| networks(&all));
        assert_eq!(same("10.0.2.2"), Ok("10.0.2.2".into()));
        assert_eq!(same("10.0.2.2/24"), Ok("10.0.2.0/24".into()));
        assert_eq!(same("10.0.2.2/255.255.0.0"), Ok("10.0.0.0/16".into()));
        assert_eq!(same("0.0.0.0/0"), Ok("0.0.0.0/0".into()));
        assert_eq!(
            same("LocalSubnet,2001:db8::1, fe80::/10"),
            Ok("Subred local, 2001:db8::1, fe80::/10".into())
        );
        assert_eq!(same("any"), Ok("Cualquiera".into()));
        for bad in [
            "10.0.0",
            "10.0.0.1/33",
            "::1/129",
            "10.0.0.1/255.0.255.0",
            "a",
        ] {
            assert!(read_networks(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_a_network_has() {
        let has = |text: &str, address: &str| {
            let all = read_networks(text).unwrap();
            all[0].contains(address.parse().unwrap(), false)
        };
        assert!(has("10.0.2.0/24", "10.0.2.77") && !has("10.0.2.0/24", "10.0.3.77"));
        assert!(has("0.0.0.0/0", "8.8.8.8") && !has("0.0.0.0/0", "2001:db8::1"));
        assert!(has("::/0", "2001:db8::1") && !has("::/0", "8.8.8.8"));
        assert!(!has("LocalSubnet", "10.0.2.2"));
    }

    #[test]
    fn protocols() {
        for (name, number) in PROTOCOLS {
            assert_eq!(read_protocol(name), Ok(number));
            assert_eq!(protocol(number), name);
        }
        assert_eq!(read_protocol("tcp"), Ok(firewall::TCP));
        assert_eq!(read_protocol("any"), Ok(firewall::ANY));
        assert_eq!(read_protocol("icmpv4:any,any"), Ok(firewall::ICMP));
        assert_eq!(read_protocol("47"), Ok(47));
        for bad in ["256", "icmpv4:8,any", "http"] {
            assert!(read_protocol(bad).is_err(), "{bad}");
        }
    }
}
