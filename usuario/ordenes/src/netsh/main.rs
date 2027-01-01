//! `netsh.exe`: changes the address, whom to ask for names, the name of the card and whether it is
//! on, and the firewall, with the words of the Windows one. Of the rest of what that one does there is
//! nothing.

mod advfirewall;

mod wlan;

use comun::nt::{NetworkInformation, NetworkSettings};
use ordenes::network::{self, card, long, short};
use ordenes::{Result, failure, say};
use std::env;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::process::ExitCode;

const USAGE: &str = r#"Cambia la configuración de la red.

  netsh interface show interface
  netsh interface set interface "Ethernet" admin=enabled|disabled
  netsh interface set interface "Ethernet" newname="Otro nombre"
  netsh interface set interface "Ethernet" category=private|public
  netsh interface show category

  netsh interface ipv4 show config
  netsh interface ipv4 set address "Ethernet" dhcp
  netsh interface ipv4 set address "Ethernet" static dirección máscara [puerta]
  netsh interface ipv4 set dnsservers "Ethernet" dhcp
  netsh interface ipv4 set dnsservers "Ethernet" static dirección
  netsh interface ipv4 add dnsservers "Ethernet" dirección [index=2]
  netsh interface ipv4 delete dnsservers "Ethernet" dirección|all

  netsh interface ipv6 add address "Ethernet" dirección/64
  netsh interface ipv6 delete address "Ethernet" dirección
  netsh interface ipv6 add route ::/0 "Ethernet" puerta
  netsh interface ipv6 delete route ::/0 "Ethernet"
  netsh interface ipv6 set|add|delete dnsservers, como en ipv4

  netsh advfirewall, para el firewall
  netsh wlan, para las redes wifi"#;

/// What comes after the words, by its position or as `name=value`.
struct Values<'a> {
    all: &'a [String],
}

impl Values<'_> {
    /// `position` is among those that have no name.
    fn get(&self, position: usize, names: &[&str]) -> Option<&str> {
        let named = |argument: &'_ &String| argument.split_once('=').is_some();
        for argument in self.all {
            if let Some((name, value)) = argument.split_once('=')
                && names.iter().any(|one| one.eq_ignore_ascii_case(name))
            {
                return Some(value);
            }
        }
        let mut others = self.all.iter().filter(|argument| !named(argument));
        others.nth(position).map(String::as_str)
    }

    fn need(&self, position: usize, names: &[&str]) -> Result<&str> {
        let found = self.get(position, names).filter(|value| !value.is_empty());
        found.ok_or_else(|| failure(1, USAGE))
    }
}

fn parse<T: std::str::FromStr>(text: &str) -> Result<T> {
    let found = text.trim().parse();
    found.map_err(|_| failure(1, format!("«{text}» no es una dirección válida.")))
}

/// Written as an address, or how many ones it has.
fn mask(text: &str) -> Result<[u8; 4]> {
    let bits = match text.trim().trim_start_matches('/').parse::<u32>() {
        Ok(length @ 1..=32) => u32::MAX << (32 - length),
        _ => parse::<Ipv4Addr>(text)?.to_bits(),
    };
    if bits == 0 || bits.leading_ones() + bits.trailing_zeros() != 32 {
        return Err(failure(1, format!("«{text}» no es una máscara válida.")));
    }
    Ok(bits.to_be_bytes())
}

/// The one of the usual networks with that address.
fn usual_mask(address: Ipv4Addr) -> [u8; 4] {
    match address.octets()[0] {
        0..128 => [255, 0, 0, 0],
        128..192 => [255, 255, 0, 0],
        _ => [255, 255, 255, 0],
    }
}

/// `dirección/64`.
fn with_length(text: &str) -> Result<([u8; 16], u32)> {
    let (address, length) = text.split_once('/').unwrap_or((text, "64"));
    let length = length
        .parse()
        .ok()
        .filter(|length| (1..=128).contains(length));
    let length = length.ok_or_else(|| failure(1, format!("«{text}» no es válida.")))?;
    Ok((parse::<Ipv6Addr>(address)?.octets(), length))
}

/// The names servers of a version, as they are in the settings.
trait Names: Sized {
    fn list(settings: &mut NetworkSettings) -> &mut [Self; 2];
    fn read(text: &str) -> Result<Self>;
    fn none() -> Self;
}

impl Names for [u8; 4] {
    fn list(settings: &mut NetworkSettings) -> &mut [Self; 2] {
        &mut settings.dns
    }

    fn read(text: &str) -> Result<Self> {
        Ok(parse::<Ipv4Addr>(text)?.octets())
    }

    fn none() -> Self {
        [0; 4]
    }
}

impl Names for [u8; 16] {
    fn list(settings: &mut NetworkSettings) -> &mut [Self; 2] {
        &mut settings.long_dns
    }

    fn read(text: &str) -> Result<Self> {
        Ok(parse::<Ipv6Addr>(text)?.octets())
    }

    fn none() -> Self {
        [0; 16]
    }
}

fn change_names<T: Names + Copy + PartialEq>(
    order: &str,
    values: &Values,
    settings: &mut NetworkSettings,
) -> Result {
    let list = T::list(settings);
    let mut all: Vec<T> = list
        .iter()
        .copied()
        .filter(|one| *one != T::none())
        .collect();
    match order {
        "set" => {
            let source = values.need(1, &["source"])?;
            all.clear();
            if source.eq_ignore_ascii_case("static") {
                let address = values.need(2, &["address"])?;
                if !address.eq_ignore_ascii_case("none") {
                    all.push(T::read(address)?);
                }
            } else if !source.eq_ignore_ascii_case("dhcp") {
                return Err(failure(1, USAGE));
            }
        }
        "add" => {
            let address = T::read(values.need(1, &["address"])?)?;
            let index = values.get(2, &["index"]).map(str::parse::<usize>);
            let index = match index {
                Some(Ok(index @ 1..)) => index - 1,
                Some(_) => return Err(failure(1, USAGE)),
                None => all.len(),
            };
            all.retain(|one| *one != address);
            all.insert(index.min(all.len()), address);
        }
        "delete" => match values.need(1, &["address"])? {
            all_of_them if all_of_them.eq_ignore_ascii_case("all") => all.clear(),
            address => {
                let address = T::read(address)?;
                all.retain(|one| *one != address);
            }
        },
        _ => return Err(failure(1, USAGE)),
    }
    if all.len() > 2 {
        return Err(failure(1, "Solo se pueden elegir dos servidores DNS."));
    }
    let mut all = all.into_iter();
    *list = [(); 2].map(|()| all.next().unwrap_or(T::none()));
    Ok(())
}

fn set_address(values: &Values, settings: &mut NetworkSettings) -> Result {
    let source = values.need(1, &["source"])?;
    let nothing = [0; 4];
    if source.eq_ignore_ascii_case("dhcp") {
        (settings.address, settings.mask) = (nothing, nothing);
        settings.gateway = nothing;
        return Ok(());
    }
    if !source.eq_ignore_ascii_case("static") {
        return Err(failure(1, USAGE));
    }
    let address = values.need(2, &["address", "addr"])?;
    // `10.0.0.2/24` is also valid.
    let (address, length) = match address.split_once('/') {
        Some((address, length)) => (address, Some(length)),
        None => (address, None),
    };
    let address = parse::<Ipv4Addr>(address)?;
    settings.address = address.octets();
    settings.mask = match length.or(values.get(3, &["mask"])) {
        Some(text) => mask(text)?,
        None => usual_mask(address),
    };
    settings.gateway = match values.get(4, &["gateway", "gw"]) {
        None => nothing,
        Some(text) if text.eq_ignore_ascii_case("none") => nothing,
        Some(text) => parse::<Ipv4Addr>(text)?.octets(),
    };
    Ok(())
}

/// The only route that can be chosen is the one to everywhere.
fn change_route(is_new: bool, values: &Values, settings: &mut NetworkSettings) -> Result {
    if values.need(0, &["prefix"])? != "::/0" {
        return Err(failure(1, "Solo se puede elegir la ruta ::/0."));
    }
    settings.long_gateway = match is_new {
        true => parse::<Ipv6Addr>(values.need(2, &["nexthop"])?)?.octets(),
        false => [0; 16],
    };
    Ok(())
}

/// Whether the network is to be a private one. It is specific to windrost: in Windows it is not done
/// here.
fn read_category(values: &Values) -> Result<Option<bool>> {
    let category = values.get(usize::MAX, &["category"]);
    match category.map(str::to_lowercase).as_deref() {
        Some("private") => Ok(Some(true)),
        Some("public") => Ok(Some(false)),
        None => Ok(None),
        _ => Err(failure(1, USAGE)),
    }
}

fn change_card(values: &Values, settings: &mut NetworkSettings) -> Result {
    let is_on = values.get(1, &["admin"]);
    let name = values.get(usize::MAX, &["newname"]);
    match is_on.map(str::to_lowercase).as_deref() {
        Some("enabled" | "enable") => settings.is_off = 0,
        Some("disabled" | "disable") => settings.is_off = 1,
        None if name.is_some() => {}
        _ => return Err(failure(1, USAGE)),
    }
    if let Some(name) = name {
        network::set_name(settings, name.trim())?;
    }
    Ok(())
}

fn show_cards() -> Result {
    say!("");
    say!("Estado adm.    Estado         Tipo           Nombre interfaz");
    say!("{}", "-".repeat(73));
    if let Some(found) = network::information()? {
        let (wanted, state) = match (found.settings.is_off, network::is_down(&found)) {
            (0, false) => ("Habilitado", "Conectado"),
            (0, true) => ("Habilitado", "Desconectado"),
            _ => ("Deshabilitado", "Desconectado"),
        };
        let name = network::name(&found);
        say!("{wanted:<15}{state:<15}{:<15}{name}", "Dedicado");
    }
    say!("");
    Ok(())
}

/// Of which kind the network is, for the firewall and for confined programs.
fn show_category() -> Result {
    let found = card()?;
    let category = match found.flags & comun::nt::network::IS_PRIVATE {
        0 => "pública",
        _ => "privada",
    };
    say!("");
    say!("{}: red {category}", network::name(&found));
    say!("");
    Ok(())
}

fn show(found: &NetworkInformation, is_long: bool) {
    let settings = &found.settings;
    say!("");
    say!("Configuración de \"{}\"", network::name(found));
    let line = |name: &str, values: Vec<String>| {
        for (at, value) in values.iter().enumerate() {
            let name = if at == 0 { name } else { "" };
            say!("    {name:<38}{value}");
        }
    };
    let origin = |is_chosen| match is_chosen {
        true => "Elegidos a mano:",
        false => "De la red:",
    };
    if is_long {
        let all = found.long.addresses.iter().filter(|one| one.length != 0);
        let all = all.map(|one| format!("{}/{}", Ipv6Addr::from(one.address), one.length));
        line("Direcciones IP:", all.collect());
        line(
            "Puerta de enlace predeterminada:",
            long(&[found.long.gateway]),
        );
        let is_chosen = settings.long_dns[0] != [0; 16];
        say!("    Servidores DNS. {}", origin(is_chosen));
        line("", long(&[found.long.dns, found.long.other_dns]));
    } else {
        let is_automatic = settings.address == [0; 4];
        let is_automatic = if is_automatic { "Sí" } else { "No" };
        line("DHCP habilitado:", vec![is_automatic.into()]);
        line("Dirección IP:", short(&[found.address]));
        line("Máscara de subred:", short(&[found.mask]));
        line("Puerta de enlace predeterminada:", short(&[found.gateway]));
        say!("    Servidores DNS. {}", origin(settings.dns[0] != [0; 4]));
        line("", short(&[found.dns, found.other_dns]));
    }
    say!("");
}

/// The words, whole. They can be cut short as long as it is clear which one it is.
fn word<'a>(text: Option<&String>, all: &[&'a str]) -> Result<&'a str> {
    let text = text.map(|text| text.to_lowercase()).unwrap_or_default();
    if let Some(whole) = all.iter().find(|one| **one == text) {
        return Ok(whole);
    }
    let mut like = all
        .iter()
        .filter(|one| !text.is_empty() && one.starts_with(&text));
    match (like.next(), like.next()) {
        (Some(only), None) => Ok(only),
        _ => Err(failure(1, USAGE)),
    }
}

/// The card has to be the one named, by its name or its number.
fn check_card(name: &str, found: &NetworkInformation) -> Result {
    let number = comun::nt::network::CARD.to_string();
    if name == number || name.to_lowercase() == network::name(found).to_lowercase() {
        return Ok(());
    }
    Err(failure(
        1,
        format!("No hay ninguna tarjeta que se llame «{name}»."),
    ))
}

fn change(is_long: Option<bool>, order: &str, what: &[String]) -> Result {
    const INTERFACE: [&str; 2] = ["interface", "name"];
    let found = card()?;
    let mut settings = found.settings;
    let values = Values { all: &what[1..] };
    let whats = ["address", "dnsservers", "route", "interface"];
    // The old name, `dns`, is the start of the new one.
    let what = match what[0].to_lowercase().as_str() {
        "dnsserver" => "dnsservers",
        _ => word(what.first(), &whats)?,
    };
    let place = if what == "route" { 1 } else { 0 };
    check_card(values.need(place, &INTERFACE)?, &found)?;
    match (is_long, order, what) {
        (None, "set", "interface") => {
            let category = read_category(&values)?;
            if let Some(is_private) = category {
                network::set_category(is_private)?;
            }
            let has_more = ["admin", "newname"].iter().any(|name| {
                let named = values.get(usize::MAX, &[name]);
                named.is_some()
            });
            if category.is_some() && !has_more {
                return Ok(());
            }
            change_card(&values, &mut settings)?
        }
        (Some(false), "set", "address") => set_address(&values, &mut settings)?,
        (Some(true), "add" | "set", "address") => {
            let address = with_length(values.need(1, &["address"])?)?;
            (settings.long_address, settings.long_length) = address;
        }
        (Some(true), "delete", "address") => {
            if with_length(values.need(1, &["address"])?)?.0 != settings.long_address {
                return Err(failure(1, "Esa dirección no se ha elegido a mano."));
            }
            (settings.long_address, settings.long_length) = ([0; 16], 0);
        }
        (Some(true), "add" | "set" | "delete", "route") => {
            change_route(order != "delete", &values, &mut settings)?
        }
        (Some(false), _, "dnsservers") => change_names::<[u8; 4]>(order, &values, &mut settings)?,
        (Some(true), _, "dnsservers") => change_names::<[u8; 16]>(order, &values, &mut settings)?,
        _ => return Err(failure(1, USAGE)),
    }
    network::set(&settings)
}

fn run(arguments: &[String]) -> Result {
    match arguments.first().map(String::as_str) {
        // When turning the computer on.
        Some("arranque") => return network::load(),
        None | Some("/?" | "-?" | "?" | "help") => {
            say!("{USAGE}");
            return Ok(());
        }
        _ => {}
    }
    match word(arguments.first(), &["interface", "advfirewall", "wlan"])? {
        "advfirewall" => return advfirewall::run(&arguments[1..]),
        "wlan" => return wlan::run(&arguments[1..]),
        _ => {}
    }
    let family = arguments.get(1).map(|word| word.to_lowercase());
    let (is_long, rest) = match family.as_deref() {
        Some("ip" | "ipv4") => (Some(false), &arguments[2..]),
        Some("ipv6") => (Some(true), &arguments[2..]),
        _ => (None, &arguments[1..]),
    };
    let order = word(rest.first(), &["show", "set", "add", "delete"])?;
    let Some(what) = rest.get(1..).filter(|what| !what.is_empty()) else {
        return Err(failure(1, USAGE));
    };
    if order != "show" {
        return change(is_long, order, what);
    }
    match is_long {
        None if what[0].eq_ignore_ascii_case("category") => show_category()?,
        None => show_cards()?,
        Some(is_long) => show(&card()?, is_long),
    }
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    ordenes::report(run(&arguments).map(|()| 0)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|&text| text.into()).collect()
    }

    fn address(texts: &[&str]) -> Option<NetworkSettings> {
        let mut settings = NetworkSettings::NONE;
        let all = list(texts);
        let done = set_address(&Values { all: &all }, &mut settings);
        done.ok().map(|()| settings)
    }

    #[test]
    fn addresses() {
        let by_position = [
            "Ethernet",
            "static",
            "10.0.0.2",
            "255.255.255.0",
            "10.0.0.1",
        ];
        let by_name = [
            "name=Ethernet",
            "source=static",
            "address=10.0.0.2",
            "mask=24",
            "gateway=10.0.0.1",
        ];
        for texts in [&by_position[..], &by_name] {
            let settings = address(texts).unwrap();
            assert_eq!(settings.address, [10, 0, 0, 2]);
            assert_eq!(settings.mask, [255, 255, 255, 0]);
            assert_eq!(settings.gateway, [10, 0, 0, 1]);
        }
        let short = address(&["Ethernet", "static", "192.168.1.7"]).unwrap();
        assert_eq!((short.mask, short.gateway), ([255, 255, 255, 0], [0; 4]));
        for bad in [
            &["Ethernet"][..],
            &["Ethernet", "static"],
            &["Ethernet", "static", "10.0.0"],
            &["Ethernet", "static", "10.0.0.2", "255.0.255.0"],
        ] {
            assert!(address(bad).is_none());
        }
        assert_eq!(address(&["Ethernet", "dhcp"]).unwrap().address, [0; 4]);
    }

    #[test]
    fn names() {
        let mut settings = NetworkSettings::NONE;
        let mut change = |order: &str, texts: &[&str]| {
            let all = list(texts);
            let done = change_names::<[u8; 4]>(order, &Values { all: &all }, &mut settings);
            done.ok().map(|()| short(&settings.dns).join(" "))
        };
        let of = |text: &str| Some(text.to_string());
        let first = ["Ethernet", "static", "1.1.1.1", "register=primary"];
        assert_eq!(change("set", &first), of("1.1.1.1"));
        assert_eq!(
            change("add", &["Ethernet", "8.8.8.8", "index=2"]),
            of("1.1.1.1 8.8.8.8")
        );
        assert_eq!(change("add", &["Ethernet", "9.9.9.9"]), None);
        assert_eq!(change("delete", &["Ethernet", "1.1.1.1"]), of("8.8.8.8"));
        assert_eq!(change("set", &["Ethernet", "dhcp"]), of(""));
    }

    #[test]
    fn long_addresses() {
        let (address, length) = with_length("2001:db8::5/56").ok().unwrap();
        assert_eq!(long(&[address]), ["2001:db8::5"]);
        assert_eq!(length, 56);
        assert!(with_length("2001:db8::5/129").is_err());
    }

    #[test]
    fn words() {
        let orders = ["show", "set", "add", "delete"];
        assert_eq!(word(Some(&"del".into()), &orders).ok(), Some("delete"));
        assert_eq!(word(Some(&"SET".into()), &orders).ok(), Some("set"));
        assert!(word(Some(&"s".into()), &orders).is_err());
        assert!(word(None, &orders).is_err());
    }
}
