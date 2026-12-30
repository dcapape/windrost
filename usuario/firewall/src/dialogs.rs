//! The dialog of a rule: the same one for making it and for changing it.

use crate::form::*;
use crate::model::{Field, Policy, Rule, System};
use crate::native::*;
use crate::paint::set_enabled;
use comun::firewall;
use ordenes::either;
use ordenes::firewall::text;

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
/// Plus its place among the kinds of network.
const PROFILE: u16 = 110;

/// Those that it asks for.
fn programs() -> (&'static str, &'static str) {
    (
        either!(
            "Programas (*.exe)\0*.exe\0Todos los archivos\0*.*\0",
            "Programs (*.exe)\0*.exe\0All files\0*.*\0"
        ),
        "exe",
    )
}

const fn radio(text: &'static str, id: u16, style: u32, area: [i16; 4]) -> Item<'static> {
    item(BUTTON, AUTO_RADIO | style, id, text, area)
}

const WIDTH: i16 = 290;
/// Where what is only in Windows starts, or the buttons.
const END: i16 = 178;

fn first_items() -> [Item<'static>; 20] {
    [
        label(either!("&Nombre:", "&Name:"), [8, 10, 62, 10]),
        field(ws::TAB_STOP, NAME, [72, 8, 210, 13]),
        label(either!("Acción:", "Action:"), [8, 28, 62, 10]),
        radio(
            either!("&Permitir", "&Allow"),
            ALLOW,
            ws::TAB_STOP | ws::GROUP,
            [72, 27, 56, 11],
        ),
        radio(either!("&Bloquear", "&Block"), BLOCK, 0, [132, 27, 56, 11]),
        item(
            BUTTON,
            ws::TAB_STOP | ws::GROUP | AUTO_CHECK,
            IS_ENABLED,
            either!("&Habilitada", "&Enabled"),
            [214, 27, 68, 11],
        ),
        label(either!("P&rograma:", "P&rogram:"), [8, 48, 62, 10]),
        field(ws::TAB_STOP, PROGRAM, [72, 46, 150, 13]),
        item(
            BUTTON,
            ws::TAB_STOP,
            BROWSE,
            either!("&Examinar…", "Bro&wse…"),
            [226, 45, 56, 15],
        ),
        label(
            either!(
                "Vacío, la regla vale para todos los programas.",
                "If empty, the rule is for every program."
            ),
            [72, 61, 210, 10],
        ),
        label(either!("Pro&tocolo:", "Pro&tocol:"), [8, 80, 62, 10]),
        item(
            COMBO,
            ws::TAB_STOP | ws::VSCROLL | 3,
            PROTOCOL,
            "",
            [72, 78, 90, 90],
        ),
        label(either!("Puerto &local:", "&Local port:"), [8, 100, 62, 10]),
        field(ws::TAB_STOP, LOCAL_PORTS, [72, 98, 210, 13]),
        label(
            either!("Puerto re&moto:", "Re&mote port:"),
            [8, 118, 62, 10],
        ),
        field(ws::TAB_STOP, REMOTE_PORTS, [72, 116, 210, 13]),
        label(
            either!(
                "Con comas y guiones: 80, 443, 5000-5010. Solo con TCP y UDP.",
                "With commas and hyphens: 80, 443, 5000-5010. Only for TCP and UDP."
            ),
            [72, 131, 214, 10],
        ),
        label(
            either!("&Dirección remota:", "Remote a&ddress:"),
            [8, 150, 62, 10],
        ),
        field(ws::TAB_STOP, REMOTES, [72, 148, 210, 13]),
        label(
            either!(
                "Cualquiera, Subred local, 10.0.0.5 o 10.0.0.0/24, con comas.",
                "Any, Local subnet, 10.0.0.5 or 10.0.0.0/24, with commas."
            ),
            [72, 163, 214, 10],
        ),
    ]
}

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

/// The kinds of network, if there are several, what else the rule asks for and the buttons. It also
/// returns the height.
fn last_items<'a>(policy: &Policy, extra: &'a str) -> (Vec<Item<'a>>, i16) {
    let mut items = Vec::new();
    let mut top = END;
    if policy.profiles.len() > 1 {
        items.push(label(either!("Redes:", "Networks:"), [8, top + 1, 62, 10]));
        for (at, profile) in (0..).zip(&policy.profiles) {
            let left = 72 + 70 * at;
            items.push(check(
                profile.name,
                PROFILE + at as u16,
                [left, top, 70, 11],
            ));
        }
        top += 17;
    }
    if !extra.is_empty() {
        items.push(label(either!("Además:", "Also:"), [8, top, 62, 10]));
        items.push(label(extra, [72, top, 210, 28]));
        top += 32;
    }
    items.push(accept(either!("Aceptar", "OK"), [176, top + 5, 50, 14]));
    items.push(item(
        BUTTON,
        ws::TAB_STOP,
        CANCEL,
        either!("Cancelar", "Cancel"),
        [232, top + 5, 50, 14],
    ));
    (items, top + 26)
}

/// The rule with what is written.
fn read(dialog: Window, old: &Rule, policy: &Policy) -> Rule {
    let text = |id: u16| dialog.item(id).text();
    let profiles = (0..).zip(&policy.profiles);
    let chosen =
        profiles.filter(|(at, _)| policy.profiles.len() > 1 && is_checked(dialog, PROFILE + at));
    Rule {
        name: text(NAME),
        is_enabled: is_checked(dialog, IS_ENABLED),
        blocks: is_checked(dialog, BLOCK),
        program: text(PROGRAM),
        protocol: chosen_protocol(dialog, old),
        local_ports: text(LOCAL_PORTS),
        remote_ports: text(REMOTE_PORTS),
        remotes: text(REMOTES),
        profiles: chosen.map(|(_, one)| one.bit).sum(),
        ..old.clone()
    }
}

fn place_of(field: Field) -> u16 {
    match field {
        Field::Name => NAME,
        Field::Program => PROGRAM,
        Field::LocalPorts => LOCAL_PORTS,
        Field::RemotePorts => REMOTE_PORTS,
        Field::Remotes => REMOTES,
        Field::Profiles => PROFILE,
    }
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
pub fn edit(
    owner: Window,
    system: &dyn System,
    policy: &Policy,
    rule: &Rule,
    is_new: bool,
) -> Option<Rule> {
    let title = match (is_new, rule.is_outbound) {
        (true, false) => either!("Nueva regla de entrada", "New inbound rule"),
        (true, true) => either!("Nueva regla de salida", "New outbound rule"),
        (false, false) => either!(
            "Propiedades de la regla de entrada",
            "Properties of the inbound rule"
        ),
        (false, true) => either!(
            "Propiedades de la regla de salida",
            "Properties of the outbound rule"
        ),
    };
    let start = |dialog: Window| {
        let put = |id: u16, text: &str| dialog.item(id).set_text(text);
        put(NAME, &rule.name);
        put(PROGRAM, &rule.program);
        put(LOCAL_PORTS, &rule.local_ports);
        put(REMOTE_PORTS, &rule.remote_ports);
        put(REMOTES, &rule.remotes);
        set_checked(dialog, IS_ENABLED, rule.is_enabled);
        set_checked(dialog, if rule.blocks { BLOCK } else { ALLOW }, true);
        let list = dialog.item(PROTOCOL);
        let all = protocols(rule);
        for number in &all {
            let name = ordenes::registry::wide(&text::protocol(*number));
            list.send(ADD_STRING, 0, name.as_ptr() as isize);
        }
        let at = all.iter().position(|number| *number == rule.protocol);
        list.send(SET_CHOSEN, at.unwrap_or(0), 0);
        follow_protocol(dialog, rule);
        if policy.profiles.len() > 1 {
            for (at, profile) in (0..).zip(&policy.profiles) {
                set_checked(dialog, PROFILE + at, rule.profiles & profile.bit != 0);
            }
        }
    };
    let mut result = None;
    let mut act = |dialog: Window, id: u16| {
        match id {
            PROTOCOL => follow_protocol(dialog, rule),
            BROWSE => {
                if let Some(file) = dialog.ask_file(
                    either!("Elegir un programa", "Choose a program"),
                    programs(),
                    false,
                ) {
                    dialog.item(PROGRAM).set_text(&file);
                }
            }
            OK => match system.check(&read(dialog, rule, policy)) {
                Ok(rule) => {
                    result = Some(rule);
                    return Some(1);
                }
                Err((field, problem)) => {
                    dialog.error(&problem);
                    let wrong = dialog.item(place_of(field));
                    wrong.focus();
                    wrong.send(EM_SET_SELECTION, 0, -1);
                }
            },
            _ => {}
        }
        None
    };
    let (last, height) = last_items(policy, &rule.extra);
    let items: Vec<Item> = first_items().into_iter().chain(last).collect();
    open(owner, title, [WIDTH, height], &items, &start, &mut act);
    result
}
