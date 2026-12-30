//! `ipconfig.exe`: the addresses of the computer, and asking the DHCP server again.

use comun::nt::NetworkInformation;
use ordenes::network::{self, card, long, short};
use ordenes::{Result, failure, say};
use std::env;
use std::net::Ipv6Addr;
use std::process::ExitCode;

const USAGE: &str = "\
Muestra las direcciones del equipo.

  ipconfig              la dirección, la máscara y la puerta de enlace
  ipconfig /all         todo lo que se sabe de la red
  ipconfig /renew       vuelve a pedir la dirección al servidor DHCP
  ipconfig /release     devuelve la dirección que ha dado
  ipconfig /flushdns    olvida las respuestas de los servidores DNS";

/// The name and its value, with the dots in between.
fn line(name: &str, values: &[String]) {
    for (at, value) in values.iter().enumerate() {
        match at {
            0 => say!("   {}: {value}", dotted(name)),
            _ => say!("{}{value}", " ".repeat(41)),
        }
    }
}

fn dotted(name: &str) -> String {
    let mut text = String::from(name);
    while text.chars().count() < 36 {
        // The dots are always in the same columns.
        let is_odd = text.chars().count() % 2 == 1;
        text.push(if is_odd { '.' } else { ' ' });
    }
    text
}

fn show(found: &NetworkInformation, is_whole: bool) {
    let settings = &found.settings;
    say!("");
    say!("Configuración IP de Windows");
    if is_whole {
        let name = env::var("COMPUTERNAME").unwrap_or_default();
        say!("");
        line("Nombre de host", &[name]);
    }
    say!("");
    let kind = match network::is_wireless(found) {
        true => "LAN inalámbrica",
        false => "Ethernet",
    };
    say!("Adaptador de {kind} {}:", network::name(found));
    say!("");
    if settings.is_off != 0 {
        line("Estado de los medios", &["Deshabilitado".into()]);
        return;
    }
    if network::is_down(found) {
        line("Estado de los medios", &["medios desconectados".into()]);
    }
    if is_whole {
        let mac: Vec<String> = found.mac.iter().map(|byte| format!("{byte:02X}")).collect();
        let is_automatic = settings.address == [0; 4];
        let description = match network::is_wireless(found) {
            true => "Adaptador wifi",
            false => "Intel(R) PRO/1000",
        };
        line("Descripción", &[description.into()]);
        line("Dirección física", &[mac.join("-")]);
        line(
            "DHCP habilitado",
            &[if is_automatic { "sí" } else { "no" }.into()],
        );
    }
    if network::is_down(found) {
        return;
    }
    for one in found.long.addresses.iter().filter(|one| one.length != 0) {
        let address = Ipv6Addr::from(one.address);
        match address.is_unicast_link_local() {
            true => {
                let card = comun::nt::network::CARD;
                line(
                    "Vínculo: dirección IPv6 local",
                    &[format!("{address}%{card}")],
                );
            }
            false => line("Dirección IPv6", &[address.to_string()]),
        }
    }
    line("Dirección IPv4", &short(&[found.address]));
    line("Máscara de subred", &short(&[found.mask]));
    let gateways = [long(&[found.long.gateway]), short(&[found.gateway])].concat();
    line("Puerta de enlace predeterminada", &gateways);
    if is_whole {
        let names = long(&[found.long.dns, found.long.other_dns]);
        let names = [names, short(&[found.dns, found.other_dns])].concat();
        line("Servidores DNS", &names);
    }
}

fn run(arguments: &[String]) -> Result {
    let order = arguments.first().map(|order| order.to_lowercase());
    // Windows also accepts them with a hyphen.
    let order = order.map(|order| order.replacen('-', "/", 1));
    let renew = |is_release| {
        let settings = card()?.settings;
        if settings.is_off != 0 || settings.address != [0; 4] {
            return Err(failure(
                1,
                "La dirección no se pide a la red: se ha elegido a mano.",
            ));
        }
        network::renew(is_release)?;
        show(&card()?, false);
        Ok(())
    };
    match order.as_deref() {
        None => show(&card()?, false),
        Some("/all") => show(&card()?, true),
        Some("/renew") => renew(false)?,
        Some("/release") => renew(true)?,
        Some("/flushdns") => {
            network::forget_names()?;
            say!("Olvidadas las respuestas de los servidores DNS.");
        }
        Some("/?") => say!("{USAGE}"),
        _ => return Err(failure(1, USAGE)),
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

    #[test]
    fn dots() {
        assert_eq!(
            dotted("Dirección IPv4"),
            "Dirección IPv4 . . . . . . . . . . ."
        );
        assert_eq!(
            dotted("Máscara de subred"),
            "Máscara de subred. . . . . . . . . ."
        );
    }
}
