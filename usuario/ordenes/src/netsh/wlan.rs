//! `netsh wlan`: the wifi networks.

use super::{Values, word};
use ordenes::wlan::{self, Card, network_name, text};
use ordenes::{Result, failure, network, say};
use std::fs;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

const USAGE: &str = r#"Redes wifi.

  netsh wlan show interfaces
  netsh wlan show networks [mode=bssid]
  netsh wlan show profiles [name="Perfil"] [key=clear]
  netsh wlan connect name="Perfil"
  netsh wlan disconnect
  netsh wlan add profile filename="archivo.xml"
  netsh wlan delete profile name="Perfil"
  netsh wlan export profile [name="Perfil"] [folder="carpeta"] [key=clear]
  netsh wlan set profileorder name="Perfil" priority=número
  netsh wlan set autoconfig enabled=yes|no"#;

fn line(name: &str, value: impl std::fmt::Display) {
    say!("    {name:<23}: {value}");
}

fn authentication(number: u32) -> &'static str {
    match number {
        1 => "Abierta",
        2 => "Compartida",
        3 | 4 => "WPA",
        6 => "WPA2-Empresa",
        7 => "WPA2-Personal",
        9 => "WPA3-Personal",
        10 => "OWE",
        _ => "Desconocida",
    }
}

fn cipher(number: u32) -> &'static str {
    match number {
        0 => "Ninguna",
        1 | 5 | 257 => "WEP",
        2 => "TKIP",
        4 => "CCMP",
        _ => "Desconocida",
    }
}

fn way(number: u32) -> &'static str {
    match number {
        4 => "802.11a",
        5 => "802.11b",
        6 => "802.11g",
        7 => "802.11n",
        8 => "802.11ac",
        10 => "802.11ax",
        11 => "802.11be",
        _ => "Desconocido",
    }
}

fn mac(address: &[u8]) -> String {
    let all: Vec<String> = address.iter().map(|byte| format!("{byte:02x}")).collect();
    all.join(":")
}

/// From the frequency, in kHz: the channel and the band.
fn channel(frequency: u32) -> (u32, &'static str) {
    match frequency / 1000 {
        2484 => (14, "2,4 GHz"),
        low @ ..2500 => (low.saturating_sub(2407) / 5, "2,4 GHz"),
        middle @ ..5950 => ((middle - 5000) / 5, "5 GHz"),
        high => ((high - 5950) / 5, "6 GHz"),
    }
}

/// How the user calls the card.
fn card_name() -> Result<String> {
    let found = network::information()?.filter(network::is_wireless);
    Ok(found.map_or("Wi-Fi".into(), |found| network::name(&found)))
}

fn show_interfaces(card: &Card) -> Result {
    let is_on = card.is_on()?;
    let current = card.current()?;
    say!("");
    say!("Hay 1 interfaz en el sistema:");
    say!("");
    line("Nombre", card_name()?);
    line("Descripción", &card.description);
    let state = match (is_on, card.state) {
        (false, _) => "apagado",
        (_, 1) => "conectado",
        (_, 5) => "asociando",
        (_, 7) => "autenticando",
        _ => "desconectado",
    };
    line("Estado", state);
    if let Some(current) = current {
        let points = card.points()?;
        let point = points.iter().find(|one| one.mac == current.mac);
        line("SSID", network_name(current.name_size, &current.name));
        line("BSSID", mac(&current.mac));
        line("Tipo de radio", way(current.way));
        line("Autenticación", authentication(current.authentication));
        line("Cifrado", cipher(current.cipher));
        if let Some(point) = point {
            let (channel, band) = channel(point.frequency);
            line("Banda", band);
            line("Canal", channel);
        }
        line("Señal", format!("{}%", current.quality));
        line("Perfil", text(&current.profile));
    }
    say!("");
    Ok(())
}

fn show_networks(card: &Card, has_points: bool) -> Result {
    let networks = card.networks()?;
    let points = card.points()?;
    say!("");
    say!("Nombre de interfaz : {}", card_name()?);
    say!("Actualmente hay {} redes visibles.", networks.len());
    for (number, one) in (1..).zip(&networks) {
        say!("");
        say!("SSID {number} : {}", network_name(one.name_size, &one.name));
        line("Tipo de red", "Infraestructura");
        line("Autenticación", authentication(one.authentication));
        line("Cifrado", cipher(one.cipher));
        if one.can_connect == 0 {
            line("No admitida", wlan::reason(one.why_not)?);
        }
        if !has_points {
            continue;
        }
        let is_in =
            |point: &&wlan::Point| (point.name_size, point.name) == (one.name_size, one.name);
        for (number, point) in (1..).zip(points.iter().filter(is_in)) {
            let (channel, band) = channel(point.frequency);
            line(&format!("BSSID {number}"), mac(&point.mac));
            line("     Señal", format!("{}%", point.quality));
            line("     Tipo de radio", way(point.way));
            line("     Banda", band);
            line("     Canal", channel);
        }
    }
    say!("");
    Ok(())
}

/// The text of an element of the XML of a profile, which `wlanapi.dll` has just written.
fn part<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = xml.split_once(&format!("<{name}>"))?;
    Some(rest.split_once("</")?.0)
}

fn plain(text: &str) -> String {
    let text = text.replace("&lt;", "<").replace("&gt;", ">");
    text.replace("&quot;", "\"").replace("&amp;", "&")
}

fn show_profiles(card: &Card, values: &Values) -> Result {
    let Some(name) = values.get(0, &["name"]) else {
        say!("");
        say!("Perfiles en la interfaz {}:", card_name()?);
        say!("");
        for name in card.profiles()? {
            say!("    Perfil de todos los usuarios     : {name}");
        }
        say!("");
        return Ok(());
    };
    let is_plain = is_clear(values);
    let xml = card.profile(name, is_plain)?;
    let of = |name| part(&xml, name).unwrap_or_default();
    let yes = |is_so| if is_so { "Sí" } else { "No" };
    say!("");
    line("Nombre", name);
    line("Conectar solo", yes(of("connectionMode") == "auto"));
    line("Oculta", yes(of("nonBroadcast") == "true"));
    line("Autenticación", of("authentication"));
    line("Cifrado", of("encryption"));
    line(
        "Clave",
        if xml.contains("<sharedKey>") {
            "Presente"
        } else {
            "Ausente"
        },
    );
    if is_plain && xml.contains("<keyMaterial>") {
        line("Contenido de la clave", plain(of("keyMaterial")));
    }
    say!("");
    Ok(())
}

fn is_clear(values: &Values) -> bool {
    // It has no place without its name.
    let key = values.get(usize::MAX, &["key"]);
    key.is_some_and(|key| key.eq_ignore_ascii_case("clear"))
}

/// Waits for it to end, for whoever writes the order to know. Windows does not wait.
fn connect(card: &Card, name: &str) -> Result {
    const PATIENCE: Duration = Duration::from_secs(20);
    card.connect(name)?;
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        sleep(Duration::from_millis(250));
        let now = Card::open()?;
        let current = now.current()?;
        if now.state == 1 && current.is_some_and(|one| text(&one.profile) == name) {
            say!("Conectado a «{name}».");
            return Ok(());
        }
    }
    Err(failure(1, format!("No se ha podido conectar a «{name}».")))
}

fn export(card: &Card, values: &Values) -> Result {
    let folder = Path::new(values.get(1, &["folder"]).unwrap_or("."));
    let names = match values.get(0, &["name"]) {
        Some(name) => vec![name.to_string()],
        None => card.profiles()?,
    };
    for name in names {
        let xml = card.profile(&name, is_clear(values))?;
        let is_bad = |c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c);
        let file = folder.join(format!("Wi-Fi-{}.xml", name.replace(is_bad, "_")));
        fs::write(&file, xml)?;
        say!("Perfil «{name}» guardado en «{}».", file.display());
    }
    Ok(())
}

/// Lets the searches that there may be end, so that the list is of now.
fn search(card: &Card) -> Result {
    const TIME: Duration = Duration::from_secs(4);
    card.scan()?;
    sleep(TIME);
    Ok(())
}

pub fn run(arguments: &[String]) -> Result {
    let orders = [
        "show",
        "connect",
        "disconnect",
        "add",
        "delete",
        "export",
        "set",
    ];
    let usage = || failure(1, USAGE);
    let order = word(arguments.first(), &orders).map_err(|_| usage())?;
    let what = |all: &[&'static str]| word(arguments.get(1), all).map_err(|_| usage());
    let after = |count| Values {
        all: arguments.get(count..).unwrap_or_default(),
    };
    let need = |values: &Values, name| {
        let found = values.get(0, &[name]).filter(|value| !value.is_empty());
        found.map(String::from).ok_or_else(usage)
    };
    match order {
        "show" => {
            let what = what(&["interfaces", "networks", "profiles"])?;
            let card = Card::open()?;
            let values = after(2);
            match what {
                "interfaces" => show_interfaces(&card),
                "networks" => {
                    search(&card)?;
                    let mode = values.get(0, &["mode"]);
                    show_networks(
                        &card,
                        mode.is_some_and(|mode| mode.eq_ignore_ascii_case("bssid")),
                    )
                }
                _ => show_profiles(&card, &values),
            }
        }
        "connect" => connect(&Card::open()?, &need(&after(1), "name")?),
        "disconnect" => {
            Card::open()?.disconnect()?;
            say!("Desconectado.");
            Ok(())
        }
        "set" => {
            let what = what(&["autoconfig", "profileorder"])?;
            let (card, values) = (Card::open()?, after(2));
            if what == "autoconfig" {
                let is_on = match need(&values, "enabled")?.to_lowercase().as_str() {
                    "yes" => true,
                    "no" => false,
                    _ => return Err(usage()),
                };
                return card.set_automatic(is_on);
            }
            let position = values
                .get(1, &["priority"])
                .and_then(|text| text.parse::<u32>().ok());
            let position = position.filter(|one| *one > 0).ok_or_else(usage)?;
            card.place_profile(&need(&values, "name")?, position - 1)
        }
        order => {
            what(&["profile"])?;
            let (card, values) = (Card::open()?, after(2));
            match order {
                "add" => {
                    let xml = fs::read(need(&values, "filename")?)?;
                    card.set_profile(&decode(&xml))?;
                    say!("Perfil añadido.");
                }
                "delete" => {
                    let name = need(&values, "name")?;
                    card.delete_profile(&name)?;
                    say!("Perfil «{name}» eliminado.");
                }
                _ => export(&card, &values)?,
            }
            Ok(())
        }
    }
}

/// Those of Windows are in UTF-8 or, if they say so at the start, in UTF-16.
fn decode(bytes: &[u8]) -> String {
    match bytes.strip_prefix(&[0xFF, 0xFE]) {
        Some(rest) => {
            let units = rest.as_chunks::<2>().0.iter();
            let units: Vec<u16> = units.map(|pair| u16::from_le_bytes(*pair)).collect();
            String::from_utf16_lossy(&units)
        }
        None => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels() {
        let expected = [
            (2_437_000, (6, "2,4 GHz")),
            (2_484_000, (14, "2,4 GHz")),
            (5_180_000, (36, "5 GHz")),
            (5_955_000, (1, "6 GHz")),
        ];
        for (frequency, found) in expected {
            assert_eq!(channel(frequency), found);
        }
    }

    #[test]
    fn files() {
        assert_eq!(decode("año".as_bytes()), "año");
        assert_eq!(decode(&[0xFF, 0xFE, b'a', 0, 0xF1, 0]), "añ");
        let xml = "<keyMaterial>a&lt;&amp;lt;</keyMaterial>";
        assert_eq!(plain(part(xml, "keyMaterial").unwrap()), "a<&lt;");
        assert_eq!(part(xml, "name"), None);
    }
}
