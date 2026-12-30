//! What each view shows.

use crate::connections::{self, Connection};
use crate::icons;
use crate::model::{Blocked, Policy, Rule, System};
use ordenes::either;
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
            Self::Overview => either!("Firewall de este equipo", "Firewall on this computer"),
            Self::Inbound => either!("Reglas de entrada", "Inbound rules"),
            Self::Outbound => either!("Reglas de salida", "Outbound rules"),
            Self::Connections => either!("Conexiones", "Connections"),
            Self::Blocked => either!("Bloqueos", "Blocked"),
        }
    }

    pub fn has_rules(self) -> bool {
        matches!(self, Self::Inbound | Self::Outbound)
    }

    /// The name of each column and how wide it is. `has_profiles`: whether there are several kinds of
    /// network, as in Windows, where the rules have more things.
    pub fn columns(self, has_profiles: bool) -> Vec<(&'static str, i32)> {
        match self {
            Self::Inbound | Self::Outbound if has_profiles => vec![
                (either!("Nombre", "Name"), 230),
                (either!("Grupo", "Group"), 130),
                (either!("Redes", "Networks"), 110),
                (either!("Habilitada", "Enabled"), 70),
                (either!("Acción", "Action"), 62),
                (either!("Programa", "Program"), 150),
                (either!("Protocolo", "Protocol"), 66),
                (either!("Puerto local", "Local port"), 90),
                (either!("Puerto remoto", "Remote port"), 90),
                (either!("Dirección remota", "Remote address"), 110),
                (either!("Además", "Also"), 200),
            ],
            Self::Overview => Vec::new(),
            Self::Inbound | Self::Outbound => vec![
                (either!("Nombre", "Name"), 180),
                (either!("Habilitada", "Enabled"), 70),
                (either!("Acción", "Action"), 62),
                (either!("Programa", "Program"), 126),
                (either!("Protocolo", "Protocol"), 66),
                (either!("Puerto local", "Local port"), 80),
                (either!("Puerto remoto", "Remote port"), 88),
                (either!("Dirección remota", "Remote address"), 106),
            ],
            Self::Connections => vec![
                (either!("Programa", "Program"), 178),
                (either!("Proceso", "Process"), 58),
                (either!("Protocolo", "Protocol"), 66),
                (either!("Dirección local", "Local address"), 100),
                (either!("Puerto local", "Local port"), 78),
                (either!("Dirección remota", "Remote address"), 106),
                (either!("Puerto remoto", "Remote port"), 88),
                (either!("Estado", "State"), 100),
            ],
            Self::Blocked => vec![
                (either!("Última vez", "Last time"), 120),
                (either!("Veces", "Times"), 50),
                (either!("Sentido", "Direction"), 60),
                (either!("Programa", "Program"), 190),
                (either!("Protocolo", "Protocol"), 68),
                (either!("Puerto local", "Local port"), 80),
                (either!("Dirección remota", "Remote address"), 120),
                (either!("Puerto remoto", "Remote port"), 90),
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
        ip if ip.is_unspecified() => plain(text::any()),
        ip => plain(ip.to_string()),
    }
}

fn program(path: String) -> Cell {
    plain(if path.is_empty() {
        either!("Sistema", "System").into()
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
        true => either!("Todas", "All").into(),
        false => all.join(", "),
    }
}

fn of_rule(rule: &Rule, policy: &Policy) -> Row {
    let name = plain(&rule.name);
    let program = plain(match rule.program.as_str() {
        "" => text::any(),
        path => path,
    });
    let mut cells = vec![
        plain(text::yes_or_no(rule.is_enabled)),
        plain(if rule.blocks {
            either!("Bloquear", "Block")
        } else {
            either!("Permitir", "Allow")
        }),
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
    let names = [
        "",
        either!("Cerrada", "Closed"),
        either!("Escuchando", "Listening"),
        either!("Llamando", "Calling"),
        either!("Contestando", "Answering"),
        either!("Establecida", "Established"),
        either!("Cerrándose", "Closing"),
        either!("Cerrándose", "Closing"),
        either!("Cerrada por el otro", "Closed by the other end"),
        either!("Cerrándose", "Closing"),
        either!("Cerrándose", "Closing"),
        either!("En espera", "Waiting"),
        either!("Cerrada", "Closed"),
    ];
    names.get(number as usize).copied().unwrap_or_default()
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
            plain(if one.is_outbound {
                either!("Salida", "Outbound")
            } else {
                either!("Entrada", "Inbound")
            }),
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
