//! What each view shows.

use crate::connections::{self, Connection};
use crate::icons;
use crate::model::{ANY, Blocked, Policy, Rule, System};
use ordenes::firewall::{self, text};
use ordenes::folders::date;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::net::IpAddr;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    Overview,
    Inbound,
    Outbound,
    Connections,
    Blocked,
}

impl View {
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Firewall de este equipo",
            Self::Inbound => "Reglas de entrada",
            Self::Outbound => "Reglas de salida",
            Self::Connections => "Conexiones",
            Self::Blocked => "Bloqueos",
        }
    }

    pub fn has_rules(self) -> bool {
        matches!(self, Self::Inbound | Self::Outbound)
    }

    /// The name of each column and how wide it is. `has_profiles`: whether there are several kinds of
    /// network, as in Windows, where the rules have more things.
    pub fn columns(self, has_profiles: bool) -> &'static [(&'static str, i32)] {
        match self {
            Self::Inbound | Self::Outbound if has_profiles => &[
                ("Nombre", 230),
                ("Grupo", 130),
                ("Redes", 110),
                ("Habilitada", 70),
                ("Acción", 62),
                ("Programa", 150),
                ("Protocolo", 66),
                ("Puerto local", 90),
                ("Puerto remoto", 90),
                ("Dirección remota", 110),
                ("Además", 200),
            ],
            Self::Overview => &[],
            Self::Inbound | Self::Outbound => &[
                ("Nombre", 180),
                ("Habilitada", 70),
                ("Acción", 62),
                ("Programa", 126),
                ("Protocolo", 66),
                ("Puerto local", 80),
                ("Puerto remoto", 88),
                ("Dirección remota", 106),
            ],
            Self::Connections => &[
                ("Programa", 178),
                ("Proceso", 58),
                ("Protocolo", 66),
                ("Dirección local", 100),
                ("Puerto local", 78),
                ("Dirección remota", 106),
                ("Puerto remoto", 88),
                ("Estado", 100),
            ],
            Self::Blocked => &[
                ("Última vez", 120),
                ("Veces", 50),
                ("Sentido", 60),
                ("Programa", 190),
                ("Protocolo", 68),
                ("Puerto local", 80),
                ("Dirección remota", 120),
                ("Puerto remoto", 90),
            ],
        }
    }
}

/// What a row is about.
// There are never many.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub enum Thing {
    Rule(Rule),
    Connection(Connection, String),
    Blocked(Blocked),
}

impl Thing {
    /// The same thing, even if some detail of it is no longer the same.
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Rule(a), Self::Rule(b)) => a.is_same(b),
            (Self::Connection(a, _), Self::Connection(b, _)) => {
                let what = |one: &Connection| (one.process, one.is_tcp, one.local, one.peer);
                what(a) == what(b)
            }
            (Self::Blocked(a), Self::Blocked(b)) => a.is_same(b),
            _ => false,
        }
    }
}

/// A text and the number it is sorted by first.
#[derive(Clone, PartialEq)]
pub struct Cell(pub String, u64);

fn plain(text: impl Into<String>) -> Cell {
    Cell(text.into(), 0)
}

fn number(number: u64) -> Cell {
    Cell(number.to_string(), number)
}

/// By the first one.
fn ports(all: &str) -> Cell {
    let digits = all.split(|c: char| !c.is_ascii_digit()).next();
    let first = digits.and_then(|digits| digits.parse().ok());
    Cell(all.into(), first.unwrap_or(0))
}

/// Nothing if there is no port, as with ICMP.
fn port(number: u16) -> Cell {
    match number {
        0 => plain(""),
        port => Cell(port.to_string(), port.into()),
    }
}

fn address(ip: IpAddr) -> Cell {
    match ip {
        ip if ip.is_unspecified() => plain(ANY),
        ip => plain(ip.to_string()),
    }
}

fn program(path: String) -> Cell {
    plain(if path.is_empty() {
        "Sistema".into()
    } else {
        path
    })
}

#[derive(Clone)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub image: i32,
    pub thing: Thing,
}

impl Row {
    pub fn compare(&self, other: &Self, column: usize) -> Ordering {
        let (a, b) = (&self.cells[column], &other.cells[column]);
        let text = |cell: &Cell| cell.0.to_lowercase();
        a.1.cmp(&b.1).then_with(|| text(a).cmp(&text(b)))
    }
}

/// The kinds of network of a rule: "Privada, Pública".
fn networks(rule: &Rule, policy: &Policy) -> String {
    let mine = |one: &&crate::model::Profile| rule.profiles & one.bit != 0;
    let all: Vec<&str> = policy
        .profiles
        .iter()
        .filter(mine)
        .map(|one| one.name)
        .collect();
    match all.len() == policy.profiles.len() {
        true => "Todas".into(),
        false => all.join(", "),
    }
}

fn of_rule(rule: &Rule, policy: &Policy) -> Row {
    let name = plain(&rule.name);
    let program = plain(match rule.program.as_str() {
        "" => ANY,
        path => path,
    });
    let mut cells = vec![
        plain(text::yes_or_no(rule.is_enabled)),
        plain(if rule.blocks { "Bloquear" } else { "Permitir" }),
        program,
        plain(text::protocol(rule.protocol)),
        ports(&rule.local_ports),
        ports(&rule.remote_ports),
        plain(&rule.remotes),
    ];
    if policy.profiles.len() > 1 {
        let own = [name, plain(&rule.group), plain(networks(rule, policy))];
        cells.splice(..0, own);
        cells.push(plain(&rule.extra));
    } else {
        cells.insert(0, name);
    }
    Row {
        cells,
        image: match (rule.blocks, rule.is_enabled) {
            (false, true) => icons::ALLOWS,
            (true, true) => icons::BLOCKS,
            (false, false) => icons::ALLOWS_OFF,
            (true, false) => icons::BLOCKS_OFF,
        },
        thing: Thing::Rule(rule.clone()),
    }
}

/// Those of `MIB_TCP_STATE`.
fn state(number: u32) -> &'static str {
    const NAMES: [&str; 13] = [
        "",
        "Cerrada",
        "Escuchando",
        "Llamando",
        "Contestando",
        "Establecida",
        "Cerrándose",
        "Cerrándose",
        "Cerrada por el otro",
        "Cerrándose",
        "Cerrándose",
        "En espera",
        "Cerrada",
    ];
    NAMES.get(number as usize).copied().unwrap_or_default()
}

fn of_connection(connection: &Connection, path: &str) -> Row {
    let peer = connection.peer;
    Row {
        cells: vec![
            program(path.into()),
            number(connection.process.into()),
            plain(if connection.is_tcp { "TCP" } else { "UDP" }),
            address(connection.local.ip()),
            port(connection.local.port()),
            peer.map_or(plain(""), |peer| address(peer.ip())),
            port(peer.map_or(0, |peer| peer.port())),
            plain(state(connection.state)),
        ],
        image: icons::CONNECTIONS,
        thing: Thing::Connection(*connection, path.into()),
    }
}

fn of_blocked(one: &Blocked) -> Row {
    Row {
        cells: vec![
            Cell(date(one.when), one.when),
            number(one.count.into()),
            plain(if one.is_outbound { "Salida" } else { "Entrada" }),
            program(one.program.clone()),
            plain(text::protocol(one.protocol)),
            port(one.local_port),
            address(one.peer),
            port(one.peer_port),
        ],
        image: icons::BLOCKS,
        thing: Thing::Blocked(one.clone()),
    }
}

/// Those of a view with rules.
pub fn of_rules(view: View, rules: &[Rule], policy: &Policy) -> Vec<Row> {
    let is_outbound = view == View::Outbound;
    let mine = rules.iter().filter(|rule| rule.is_outbound == is_outbound);
    mine.map(|rule| of_rule(rule, policy)).collect()
}

pub fn of_connections() -> Vec<Row> {
    let mut paths = HashMap::new();
    let row = |one: &Connection| {
        let path = paths
            .entry(one.process)
            .or_insert_with(|| firewall::program_of(one.process.into()));
        of_connection(one, path)
    };
    connections::all().iter().map(row).collect()
}

pub fn of_everything_blocked(system: &dyn System) -> crate::model::Result<Vec<Row>> {
    Ok(system.blocked()?.iter().map(of_blocked).collect())
}

/// The name of a program without its folder.
pub fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}
