//! What each view shows.

use crate::icons;
use comun::firewall::{BLOCKS, Blocked, ENABLED, OUTBOUND, Ports, Rule};
use comun::nt::{ConnectionInformation, Endpoint, network};
use ordenes::firewall::{self, Rules, text, written};
use ordenes::folders::date;
use std::cmp::Ordering;
use std::collections::HashMap;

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

    /// The name of each column and how wide it is.
    pub fn columns(self) -> &'static [(&'static str, i32)] {
        match self {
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
    Connection(ConnectionInformation, String),
    Blocked(Blocked),
}

impl Thing {
    /// The same thing, even if some detail of it is no longer the same.
    pub fn is_same(&self, other: &Self) -> bool {
        let ends = |a: [Endpoint; 2], b: [Endpoint; 2]| {
            a.map(|end| end.socket()) == b.map(|end| end.socket())
        };
        match (self, other) {
            (Self::Rule(a), Self::Rule(b)) => a == b,
            (Self::Connection(a, _), Self::Connection(b, _)) => {
                (a.process, a.kind) == (b.process, b.kind)
                    && ends([a.local, a.peer], [b.local, b.peer])
            }
            (Self::Blocked(a), Self::Blocked(b)) => {
                // Each attempt comes from another port, and is counted in the same one.
                let what = |one: &Blocked| {
                    let port = match one.flags {
                        0 => one.local.port,
                        _ => one.peer.port,
                    };
                    (one.flags, one.protocol, port, one.peer.ip())
                };
                what(a) == what(b) && a.program == b.program
            }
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

fn ports(all: &[Ports]) -> Cell {
    Cell(text::ports(all), all[0].first.into())
}

/// Nothing if there is no port, as with ICMP.
fn port(number: u16) -> Cell {
    match number {
        0 => plain(""),
        port => Cell(port.to_string(), port.into()),
    }
}

/// Nothing if it is not connected to anyone.
fn address(end: &Endpoint) -> Cell {
    match end.ip() {
        ip if ip.is_unspecified() => plain("Cualquiera"),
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

fn of_rule(rule: &Rule) -> Row {
    let path = written(&rule.program);
    let has_ports = Rule::has_ports(rule.protocol);
    let shown = |all| if has_ports { ports(all) } else { plain("") };
    Row {
        cells: vec![
            plain(written(&rule.name)),
            plain(text::yes_or_no(rule.is(ENABLED))),
            plain(action(rule)),
            plain(if path.is_empty() {
                "Cualquiera".into()
            } else {
                path
            }),
            plain(text::protocol(rule.protocol)),
            shown(&rule.local_ports),
            shown(&rule.remote_ports),
            plain(text::networks(&rule.remotes)),
        ],
        image: match (rule.is(BLOCKS), rule.is(ENABLED)) {
            (false, true) => icons::ALLOWS,
            (true, true) => icons::BLOCKS,
            (false, false) => icons::ALLOWS_OFF,
            (true, false) => icons::BLOCKS_OFF,
        },
        thing: Thing::Rule(*rule),
    }
}

pub fn action(rule: &Rule) -> &'static str {
    if rule.is(BLOCKS) {
        "Bloquear"
    } else {
        "Permitir"
    }
}

/// Those of `MIB_TCP_STATE`.
fn state(number: u32) -> &'static str {
    const LISTENING: usize = 2;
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
    // UDP has no states: it only waits.
    let at = if number == 0 {
        LISTENING
    } else {
        number as usize
    };
    NAMES.get(at).copied().unwrap_or_default()
}

fn of_connection(connection: &ConnectionInformation, path: &str) -> Row {
    let is_tcp = connection.kind == network::TCP;
    let is_waiting = connection.peer.port == 0;
    Row {
        cells: vec![
            program(path.into()),
            number(connection.process),
            plain(if is_tcp { "TCP" } else { "UDP" }),
            address(&connection.local),
            port(connection.local.port),
            match is_waiting {
                true => plain(""),
                false => address(&connection.peer),
            },
            port(connection.peer.port),
            plain(state(connection.state)),
        ],
        image: icons::CONNECTIONS,
        thing: Thing::Connection(*connection, path.into()),
    }
}

fn of_blocked(one: &Blocked) -> Row {
    let is_outbound = one.flags & OUTBOUND != 0;
    Row {
        cells: vec![
            Cell(date(one.when as u64), one.when as u64),
            number(one.count.into()),
            plain(if is_outbound { "Salida" } else { "Entrada" }),
            program(written(&one.program)),
            plain(text::protocol(one.protocol)),
            port(one.local.port),
            address(&one.peer),
            port(one.peer.port),
        ],
        image: icons::BLOCKS,
        thing: Thing::Blocked(*one),
    }
}

/// The rows of a view, in the order in which the kernel has them.
pub fn read(view: View, rules: &Rules) -> ordenes::Result<Vec<Row>> {
    Ok(match view {
        View::Overview => Vec::new(),
        View::Inbound | View::Outbound => {
            let is_outbound = view == View::Outbound;
            let mine = rules.all.iter().filter(|r| r.is(OUTBOUND) == is_outbound);
            mine.map(of_rule).collect()
        }
        View::Connections => {
            let mut paths = HashMap::new();
            let all = firewall::connections()?;
            let row = |one: &ConnectionInformation| {
                let path = paths
                    .entry(one.process)
                    .or_insert_with(|| firewall::program_of(one.process));
                of_connection(one, path)
            };
            all.iter().map(row).collect()
        }
        View::Blocked => firewall::blocked()?.iter().map(of_blocked).collect(),
    })
}

/// The name of a program without its folder.
pub fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}
