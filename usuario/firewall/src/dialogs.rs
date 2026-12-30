//! The dialog of a rule: the same one for making it and for changing it.

use crate::form::*;
use crate::native::*;
use crate::paint::set_enabled;
use comun::firewall::{self, BLOCKS, ENABLED, OUTBOUND, Rule};
use ordenes::firewall::{set_name, set_program, text, written};

const COMBO: u16 = 0x85;
const ADD_STRING: u32 = 0x143;
const GET_CHOSEN: u32 = 0x147;
const SET_CHOSEN: u32 = 0x14E;

const NAME: u16 = 100;
const IS_ENABLED: u16 = 101;
const ALLOW: u16 = 102;
const BLOCK: u16 = 103;
const PROGRAM: u16 = 104;
const BROWSE: u16 = 105;
const PROTOCOL: u16 = 106;
const LOCAL_PORTS: u16 = 107;
const REMOTE_PORTS: u16 = 108;
const REMOTES: u16 = 109;

/// Those that it asks for.
const PROGRAMS: (&str, &str) = ("Programas (*.exe)\0*.exe\0Todos los archivos\0*.*\0", "exe");

const fn radio(text: &'static str, id: u16, style: u32, area: [i16; 4]) -> Item {
    item(BUTTON, AUTO_RADIO | style, id, text, area)
}

const SIZE: [i16; 2] = [290, 204];

const ITEMS: [Item; 22] = [
    label("&Nombre:", [8, 10, 62, 10]),
    field(ws::TAB_STOP, NAME, [72, 8, 210, 13]),
    label("Acción:", [8, 28, 62, 10]),
    radio(
        "&Permitir",
        ALLOW,
        ws::TAB_STOP | ws::GROUP,
        [72, 27, 56, 11],
    ),
    radio("&Bloquear", BLOCK, 0, [132, 27, 56, 11]),
    item(
        BUTTON,
        ws::TAB_STOP | ws::GROUP | AUTO_CHECK,
        IS_ENABLED,
        "&Habilitada",
        [214, 27, 68, 11],
    ),
    label("P&rograma:", [8, 48, 62, 10]),
    field(ws::TAB_STOP, PROGRAM, [72, 46, 150, 13]),
    item(
        BUTTON,
        ws::TAB_STOP,
        BROWSE,
        "&Examinar…",
        [226, 45, 56, 15],
    ),
    label(
        "Vacío, la regla vale para todos los programas.",
        [72, 61, 210, 10],
    ),
    label("Pro&tocolo:", [8, 80, 62, 10]),
    item(
        COMBO,
        ws::TAB_STOP | ws::VSCROLL | 3,
        PROTOCOL,
        "",
        [72, 78, 90, 90],
    ),
    label("Puerto &local:", [8, 100, 62, 10]),
    field(ws::TAB_STOP, LOCAL_PORTS, [72, 98, 210, 13]),
    label("Puerto re&moto:", [8, 118, 62, 10]),
    field(ws::TAB_STOP, REMOTE_PORTS, [72, 116, 210, 13]),
    label(
        "Con comas y guiones: 80, 443, 5000-5010. Solo con TCP y UDP.",
        [72, 131, 214, 10],
    ),
    label("&Dirección remota:", [8, 150, 62, 10]),
    field(ws::TAB_STOP, REMOTES, [72, 148, 210, 13]),
    label(
        "Cualquiera, Subred local, 10.0.0.5 o 10.0.0.0/24, con comas.",
        [72, 163, 214, 10],
    ),
    accept("Aceptar", [176, 183, 50, 14]),
    cancel([232, 183, 50, 14]),
];

/// The ones that can be chosen. The one of the rule, if it is another, goes at the end.
fn protocols(rule: &Rule) -> Vec<u32> {
    let mut all = vec![
        firewall::ANY,
        firewall::TCP,
        firewall::UDP,
        firewall::ICMP,
        firewall::LONG_ICMP,
    ];
    if !all.contains(&rule.protocol) {
        all.push(rule.protocol);
    }
    all
}

/// The rule with what is written, or the field that is wrong and why.
fn read(dialog: Window, old: &Rule) -> Result<Rule, (u16, String)> {
    let text = |id: u16| dialog.item(id).text();
    let mut rule = *old;
    let mut flag = |flag: u32, value: bool| match value {
        true => rule.flags |= flag,
        false => rule.flags &= !flag,
    };
    flag(ENABLED, is_checked(dialog, IS_ENABLED));
    flag(BLOCKS, is_checked(dialog, BLOCK));
    set_name(&mut rule, &text(NAME)).map_err(|error| (NAME, error.text))?;
    set_program(&mut rule, &text(PROGRAM)).map_err(|error| (PROGRAM, error.text))?;
    rule.protocol = chosen_protocol(dialog, old);
    (rule.local_ports, rule.remote_ports) = (Rule::EMPTY.local_ports, Rule::EMPTY.remote_ports);
    if Rule::has_ports(rule.protocol) {
        let ports = |id| text::read_ports(&text(id)).map_err(|error| (id, error));
        rule.local_ports = ports(LOCAL_PORTS)?;
        rule.remote_ports = ports(REMOTE_PORTS)?;
    }
    rule.remotes = text::read_networks(&text(REMOTES)).map_err(|error| (REMOTES, error))?;
    Ok(rule)
}

fn chosen_protocol(dialog: Window, rule: &Rule) -> u32 {
    let at = dialog.item(PROTOCOL).send(GET_CHOSEN, 0, 0);
    let all = protocols(rule);
    *all.get(at as usize).unwrap_or(&rule.protocol)
}

/// The ports only make sense with some protocols.
fn follow_protocol(dialog: Window, rule: &Rule) {
    let has_ports = Rule::has_ports(chosen_protocol(dialog, rule));
    for id in [LOCAL_PORTS, REMOTE_PORTS] {
        set_enabled(dialog.item(id), has_ports);
    }
}

/// Shows a rule and returns how it is left. `None` if it is canceled.
pub fn edit(owner: Window, rule: &Rule, is_new: bool) -> Option<Rule> {
    let title = match (is_new, rule.is(OUTBOUND)) {
        (true, false) => "Nueva regla de entrada",
        (true, true) => "Nueva regla de salida",
        (false, false) => "Propiedades de la regla de entrada",
        (false, true) => "Propiedades de la regla de salida",
    };
    let start = |dialog: Window| {
        let put = |id: u16, text: &str| dialog.item(id).set_text(text);
        put(NAME, &written(&rule.name));
        put(PROGRAM, &written(&rule.program));
        put(LOCAL_PORTS, &text::ports(&rule.local_ports));
        put(REMOTE_PORTS, &text::ports(&rule.remote_ports));
        put(REMOTES, &text::networks(&rule.remotes));
        set_checked(dialog, IS_ENABLED, rule.is(ENABLED));
        set_checked(dialog, if rule.is(BLOCKS) { BLOCK } else { ALLOW }, true);
        let list = dialog.item(PROTOCOL);
        let all = protocols(rule);
        for number in &all {
            let name = ordenes::registry::wide(&text::protocol(*number));
            list.send(ADD_STRING, 0, name.as_ptr() as isize);
        }
        let at = all.iter().position(|number| *number == rule.protocol);
        list.send(SET_CHOSEN, at.unwrap_or(0), 0);
        follow_protocol(dialog, rule);
    };
    let mut result = None;
    let mut act = |dialog: Window, id: u16| {
        match id {
            PROTOCOL => follow_protocol(dialog, rule),
            BROWSE => {
                if let Some(file) = dialog.ask_file("Elegir un programa", PROGRAMS, false) {
                    dialog.item(PROGRAM).set_text(&file);
                }
            }
            OK => match read(dialog, rule) {
                Ok(rule) => {
                    result = Some(rule);
                    return Some(1);
                }
                Err((id, problem)) => {
                    dialog.error(&problem);
                    let wrong = dialog.item(id);
                    wrong.focus();
                    wrong.send(EM_SET_SELECTION, 0, -1);
                }
            },
            _ => {}
        }
        None
    };
    open(owner, title, SIZE, &ITEMS, &start, &mut act);
    result
}
