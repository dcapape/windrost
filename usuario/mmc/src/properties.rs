//! The properties of a service: what it is, who it runs as, what is done when it fails and what it
//! needs. The four pages are in the same dialog, and only one is seen.

use crate::form::*;
use crate::model::{self, Action, Work};
use crate::native::*;
use crate::paint::{set_enabled, set_visible};
use crate::tabs::Tabs;
use comun::service::{self as wire, right, start};
use ordenes::either;
use ordenes::services::{Answer, Change, Configuration, Failures, Manager, Service, Status};
use std::cell::Cell;

pub const COMBO: u16 = 0x85;
pub const LIST: u16 = 0x83;
pub const DROP_DOWN: u32 = ws::TAB_STOP | ws::VSCROLL | 3;
pub const ADD_STRING: u32 = 0x143;
pub const GET_CHOSEN: u32 = 0x147;
pub const SET_CHOSEN: u32 = 0x14E;
pub const LIST_ADD: u32 = 0x180;

const TABS: u16 = 50;
const APPLY: u16 = 51;
/// Each page has a hundred numbers.
const PAGE: u16 = 100;
const GENERAL: u16 = PAGE;
const DISPLAY: u16 = GENERAL + 20;
const DESCRIPTION: u16 = GENERAL + 21;
const PATH: u16 = GENERAL + 22;
const START: u16 = GENERAL + 23;
const STATE: u16 = GENERAL + 24;
const PARAMETERS: u16 = GENERAL + 25;
/// Plus its place in `BUTTONS`.
const ACTION: u16 = GENERAL + 30;
const LOG_ON: u16 = 2 * PAGE;
/// Plus its place in `model::accounts`.
const ACCOUNT: u16 = LOG_ON + 20;
const RECOVERY: u16 = 3 * PAGE;
/// Plus which failure it is for.
const FAILURE: u16 = RECOVERY + 20;
const RESET_DAYS: u16 = RECOVERY + 30;
const RESTART_MINUTES: u16 = RECOVERY + 31;
const COMMAND: u16 = RECOVERY + 32;
const ON_ERRORS: u16 = RECOVERY + 33;
const DEPENDENCIES: u16 = 4 * PAGE;
const NEEDS: u16 = DEPENDENCIES + 20;
const NEEDED_BY: u16 = DEPENDENCIES + 21;

const BUTTONS: [Action; 4] = [Action::Start, Action::Stop, Action::Pause, Action::Resume];
/// The start types, in the order in which they are offered: the number and whether it is delayed.
const STARTS: [(u32, bool); 4] = [
    (start::AUTOMATIC, true),
    (start::AUTOMATIC, false),
    (start::DEMAND, false),
    (start::DISABLED, false),
];
/// What can be done after a failure: `SC_ACTION_NONE`, `RESTART`, `RUN_COMMAND` and `REBOOT`.
const AFTER: [u32; 4] = [0, 1, 3, 2];
const RESTART: u32 = 1;

const DAY: u32 = 24 * 60 * 60;
const MINUTE: u32 = 60 * 1000;

const SIZE: [i16; 2] = [262, 268];

/// Everything that is read of a service.
struct Whole {
    configuration: Configuration,
    description: String,
    is_delayed: bool,
    failures: Failures,
    on_errors: bool,
    dependents: Vec<String>,
}

fn open_service(name: &str, access: u32) -> Answer<(Manager, Service)> {
    let manager = Manager::open(right::CONNECT)?;
    let service = manager.service(name, access)?;
    Ok((manager, service))
}

fn read(name: &str) -> Answer<Whole> {
    const ALL: u32 = 3;
    let (_manager, service) =
        open_service(name, right::QUERY_CONFIG | right::ENUMERATE_DEPENDENTS)?;
    let dependents = service.dependents(ALL)?.into_iter();
    Ok(Whole {
        configuration: service.configuration()?,
        description: service.description().unwrap_or_default(),
        is_delayed: service.number(wire::DELAYED)? == 1,
        failures: service.failures()?,
        on_errors: service.number(wire::FAILURE_FLAG)? == 1,
        dependents: dependents.map(|one| one.display).collect(),
    })
}

fn status(name: &str) -> Answer<Status> {
    open_service(name, right::QUERY_STATUS)?.1.status()
}

pub fn text(id: u16, text: &str, area: [i16; 4]) -> Item<'_> {
    item(STATIC, 0, id, text, area)
}

fn general<'a>(name: &'a str) -> Vec<Item<'a>> {
    let mut items = vec![
        text(
            GENERAL,
            either!("Nombre del servicio:", "Service name:"),
            [10, 26, 78, 10],
        ),
        text(GENERAL + 1, name, [90, 26, 162, 10]),
        text(
            GENERAL + 2,
            either!("Nombre para mostrar:", "Display name:"),
            [10, 41, 78, 10],
        ),
        field(ws::TAB_STOP | READ_ONLY, DISPLAY, [90, 39, 162, 13]),
        text(
            GENERAL + 3,
            either!("Descripción:", "Description:"),
            [10, 57, 78, 10],
        ),
        item(
            EDIT,
            // Several lines, which are read whole.
            ws::BORDER | ws::VSCROLL | ws::TAB_STOP | READ_ONLY | 0x4,
            DESCRIPTION,
            "",
            [90, 55, 162, 30],
        ),
        text(
            GENERAL + 4,
            either!("Ruta de acceso al ejecutable:", "Path to executable:"),
            [10, 90, 242, 10],
        ),
        field(ws::TAB_STOP | READ_ONLY, PATH, [10, 100, 242, 13]),
        text(
            GENERAL + 5,
            either!("&Tipo de inicio:", "Startup typ&e:"),
            [10, 121, 78, 10],
        ),
        item(COMBO, DROP_DOWN, START, "", [90, 119, 162, 80]),
        text(
            GENERAL + 6,
            either!("Estado del servicio:", "Service status:"),
            [10, 144, 78, 10],
        ),
        text(STATE, "", [90, 144, 162, 10]),
    ];
    for (at, action) in (0..).zip(BUTTONS) {
        let area = [10 + 61 * at, 159, 57, 15];
        let id = ACTION + at as u16;
        items.push(item(BUTTON, ws::TAB_STOP, id, action.text(), area));
    }
    items.extend([
        text(
            GENERAL + 7,
            either!(
                "Lo que escribas aquí se le pasa al servicio cuando lo inicies desde esta ventana.",
                "What you write here is given to the service when you start it from this window."
            ),
            [10, 184, 242, 20],
        ),
        text(
            GENERAL + 8,
            either!("&Parámetros de inicio:", "Start para&meters:"),
            [10, 208, 78, 10],
        ),
        field(ws::TAB_STOP, PARAMETERS, [90, 206, 162, 13]),
    ]);
    items
}

fn log_on() -> Vec<Item<'static>> {
    let mut items = vec![text(
        LOG_ON,
        either!("Iniciar sesión como:", "Log on as:"),
        [10, 28, 242, 10],
    )];
    for (at, (_, name)) in (0..).zip(model::accounts()) {
        let group = if at == 0 { ws::GROUP | ws::TAB_STOP } else { 0 };
        let area = [18, 44 + 15 * at, 200, 11];
        items.push(item(
            BUTTON,
            AUTO_RADIO | group,
            ACCOUNT + at as u16,
            name,
            area,
        ));
    }
    items.push(text(
        LOG_ON + 1,
        either!(
            "El sistema local y el usuario tienen los derechos de un administrador. El servicio \
             local y el servicio de red, los de un programa cualquiera. En windrost las cuentas no \
             tienen contraseña.",
            "The local system and the user have the rights of an administrator. The local \
             service and the network service have those of any program. In windrost the accounts \
             have no password."
        ),
        [10, 112, 242, 40],
    ));
    items
}

fn recovery() -> Vec<Item<'static>> {
    let mut items = vec![text(
        RECOVERY,
        either!(
            "Qué se hace si el servicio falla:",
            "What is done if the service fails:"
        ),
        [10, 28, 242, 10],
    )];
    let names = [
        either!("&Primer error:", "&First failure:"),
        either!("&Segundo error:", "&Second failure:"),
        either!("Errores &siguientes:", "S&ubsequent failures:"),
    ];
    for (at, name) in (0..).zip(names) {
        let top = 44 + 18 * at;
        items.push(text(RECOVERY + 1 + at as u16, name, [10, top + 2, 88, 10]));
        let area = [102, top, 150, 80];
        items.push(item(COMBO, DROP_DOWN, FAILURE + at as u16, "", area));
    }
    items.extend([
        text(
            RECOVERY + 5,
            either!(
                "Olvidar los errores tras (días):",
                "Reset fail count after (days):"
            ),
            [10, 104, 130, 10],
        ),
        field(ws::TAB_STOP, RESET_DAYS, [142, 102, 40, 13]),
        text(
            RECOVERY + 6,
            either!(
                "Reiniciar el servicio tras (minutos):",
                "Restart service after (minutes):"
            ),
            [10, 121, 130, 10],
        ),
        field(ws::TAB_STOP, RESTART_MINUTES, [142, 119, 40, 13]),
        check(
            either!(
                "&También cuando se detiene con un error",
                "&Also for stops with errors"
            ),
            ON_ERRORS,
            [10, 138, 242, 11],
        ),
        text(
            RECOVERY + 7,
            either!("P&rograma que se ejecuta:", "P&rogram to run:"),
            [10, 158, 242, 10],
        ),
        field(ws::TAB_STOP, COMMAND, [10, 169, 242, 13]),
    ]);
    items
}

fn dependencies() -> Vec<Item<'static>> {
    const FREE_HEIGHT: u32 = 0x100;
    let style = ws::BORDER | ws::VSCROLL | ws::TAB_STOP | FREE_HEIGHT;
    vec![
        text(
            DEPENDENCIES,
            either!(
                "Este servicio depende de:",
                "This service depends on the following:"
            ),
            [10, 28, 242, 10],
        ),
        item(LIST, style, NEEDS, "", [10, 39, 242, 80]),
        text(
            DEPENDENCIES + 1,
            either!(
                "Estos servicios dependen de él:",
                "The following services depend on it:"
            ),
            [10, 128, 242, 10],
        ),
        item(LIST, style, NEEDED_BY, "", [10, 139, 242, 80]),
    ]
}

pub fn chosen(dialog: Window, id: u16) -> usize {
    dialog.item(id).send(GET_CHOSEN, 0, 0).max(0) as usize
}

pub fn put_choices<'a>(list: Window, names: impl Iterator<Item = &'a str>, at: usize) {
    for name in names {
        let name = ordenes::registry::wide(name);
        list.send(ADD_STRING, 0, name.as_ptr() as isize);
    }
    list.send(SET_CHOSEN, at, 0);
}

/// Shows only one of the pages.
pub fn show_page(dialog: Window, pages: &[Vec<u16>], at: usize) {
    for (page, ids) in pages.iter().enumerate() {
        for id in ids {
            set_visible(dialog.item(*id), page == at);
        }
    }
}

/// What is chosen in the dialog, in the form in which it is kept.
#[derive(PartialEq, Clone)]
struct Chosen {
    start: usize,
    account: Option<usize>,
    after: [usize; 3],
    days: String,
    minutes: String,
    command: String,
    on_errors: bool,
}

impl Chosen {
    fn of(whole: &Whole) -> Self {
        let Configuration { start, account, .. } = &whole.configuration;
        let failures = &whole.failures;
        // The last one is for all those that follow.
        let kinds = [0, 1, 2].map(|at| {
            let action = failures.actions.get(at).or(failures.actions.last());
            let kind = action.map_or(0, |action| action[0]);
            AFTER.iter().position(|one| *one == kind).unwrap_or(0)
        });
        let restart = failures.actions.iter().find(|one| one[0] == RESTART);
        let mine = (*start, whole.is_delayed && *start == start::AUTOMATIC);
        Self {
            start: STARTS.iter().position(|one| *one == mine).unwrap_or(2),
            account: model::account_at(account),
            after: kinds,
            days: (failures.reset / DAY).to_string(),
            minutes: restart.map_or(1, |one| one[1] / MINUTE).to_string(),
            command: failures.command.clone(),
            on_errors: whole.on_errors,
        }
    }

    fn read(dialog: Window) -> Self {
        let accounts = 0..model::accounts().len();
        let text = |id: u16| dialog.item(id).text().trim().to_owned();
        Self {
            start: chosen(dialog, START),
            account: accounts
                .into_iter()
                .find(|at| is_checked(dialog, ACCOUNT + *at as u16)),
            after: [0, 1, 2].map(|at| chosen(dialog, FAILURE + at)),
            days: text(RESET_DAYS),
            minutes: text(RESTART_MINUTES),
            command: text(COMMAND),
            on_errors: is_checked(dialog, ON_ERRORS),
        }
    }

    fn put(&self, dialog: Window) {
        let starts = STARTS.map(|(start, delayed)| model::start_text(start, delayed));
        put_choices(dialog.item(START), starts.into_iter(), self.start);
        if let Some(at) = self.account {
            set_checked(dialog, ACCOUNT + at as u16, true);
        }
        let names = [
            either!("No hacer nada", "Take No Action"),
            either!("Reiniciar el servicio", "Restart the Service"),
            either!("Ejecutar un programa", "Run a Program"),
            either!("Reiniciar el equipo", "Restart the Computer"),
        ];
        for (at, after) in (0..).zip(self.after) {
            put_choices(dialog.item(FAILURE + at), names.into_iter(), after);
        }
        dialog.item(RESET_DAYS).set_text(&self.days);
        dialog.item(RESTART_MINUTES).set_text(&self.minutes);
        dialog.item(COMMAND).set_text(&self.command);
        set_checked(dialog, ON_ERRORS, self.on_errors);
    }

    /// Changes only what is different. The error is for showing it.
    fn save(&self, old: &Self, name: &str, before: &Failures) -> Result<(), String> {
        let is_wrong = || {
            either!(
                "Los días y los minutos tienen que ser números.",
                "The days and the minutes have to be numbers."
            )
            .to_owned()
        };
        // What does not fit in Windows' own numbers does not either.
        let number = |text: &str, unit: u32| {
            let number = text.parse::<u32>().ok();
            let number = number.and_then(|number| number.checked_mul(unit));
            number.ok_or_else(is_wrong)
        };
        let failures = Failures {
            reset: number(&self.days, DAY)?,
            command: self.command.clone(),
            message: before.message.clone(),
            actions: {
                let delay = number(&self.minutes, MINUTE)?;
                let of = |at: usize| {
                    let kind = AFTER[at];
                    [kind, if kind == RESTART { delay } else { 0 }]
                };
                self.after.map(of).into()
            },
        };
        let access = right::CHANGE_CONFIG | right::START;
        let save = || -> Answer {
            let (_manager, service) = open_service(name, access)?;
            if (self.start, self.account) != (old.start, old.account) {
                let (start, delayed) = STARTS[self.start];
                service.change(&Change {
                    start: (self.start != old.start).then_some(start),
                    account: self
                        .account
                        .filter(|_| self.account != old.account)
                        .map(|at| model::accounts()[at].0.into()),
                    ..Change::default()
                })?;
                if self.start != old.start && start == start::AUTOMATIC {
                    service.set_number(wire::DELAYED, delayed.into())?;
                }
            }
            let recovery = |one: &Self| {
                let Self { after, days, .. } = one;
                (
                    *after,
                    days.clone(),
                    one.minutes.clone(),
                    one.command.clone(),
                )
            };
            if recovery(self) != recovery(old) {
                service.set_failures(&failures)?;
            }
            if self.on_errors != old.on_errors {
                service.set_number(wire::FAILURE_FLAG, self.on_errors.into())?;
            }
            Ok(())
        };
        save().map_err(model::words)
    }
}

/// Splits what is written as the programs do: by spaces, unless there are quotes.
fn split(text: &str) -> Vec<String> {
    let (mut all, mut one, mut is_quoted, mut has) = (Vec::new(), String::new(), false, false);
    for letter in text.chars() {
        match letter {
            '"' => (is_quoted, has) = (!is_quoted, true),
            ' ' if !is_quoted => {
                if has {
                    all.push(std::mem::take(&mut one));
                }
                has = false;
            }
            letter => {
                one.push(letter);
                has = true;
            }
        }
    }
    if has {
        all.push(one);
    }
    all
}

/// Opens them. `can_change`: whether it is an administrator.
pub fn open_for(owner: Window, name: &str, display: &str, font: usize, can_change: bool) {
    let whole = match read(name) {
        Ok(whole) => whole,
        Err(code) => return owner.error(&model::words(code)),
    };
    let old = std::cell::RefCell::new(Chosen::of(&whole));
    let pages = [general(name), log_on(), recovery(), dependencies()];
    let ids: Vec<Vec<u16>> = pages
        .iter()
        .map(|page| page.iter().map(|one| one.id).collect())
        .collect();
    let mut items: Vec<Item> = pages.into_iter().flatten().collect();
    let warning = match can_change {
        true => "",
        false => either!(
            "Para cambiar algo, abre la ventana como administrador.",
            "To change something, open the window as an administrator."
        ),
    };
    items.push(label(warning, [10, 230, 242, 10]));
    items.push(accept(either!("Aceptar", "OK"), [80, 246, 54, 15]));
    let button = |id, text, left| item(BUTTON, ws::TAB_STOP, id, text, [left, 246, 54, 15]);
    items.push(button(CANCEL, either!("Cancelar", "Cancel"), 139));
    items.push(button(APPLY, either!("A&plicar", "&Apply"), 198));

    let tabs = Cell::new(None);
    let work: Cell<Option<Work>> = Cell::new(None);
    let last = Cell::new(None);
    let show_state = |dialog: Window| {
        let now = status(name).unwrap_or_default();
        let is_busy = {
            let current = work.take();
            let is_busy = current.is_some();
            work.set(current);
            is_busy
        };
        if last.replace(Some((now, is_busy))) == Some((now, is_busy)) {
            return;
        }
        let state = match model::state_text(now.state) {
            "" => either!("Detenido", "Stopped"),
            text => text,
        };
        dialog.item(STATE).set_text(state);
        let start = STARTS[old.borrow().start].0;
        for (at, action) in (0..).zip(BUTTONS) {
            let is_on = can_change && !is_busy && action.fits(&now, start);
            set_enabled(dialog.item(ACTION + at), is_on);
        }
        let can_start = can_change && Action::Start.fits(&now, start);
        set_enabled(dialog.item(PARAMETERS), can_start && !is_busy);
    };
    let begin = |dialog: Window| {
        const EVERY: u32 = 300;
        let names = [
            either!("General", "General"),
            either!("Iniciar sesión", "Log On"),
            either!("Recuperación", "Recovery"),
            either!("Dependencias", "Dependencies"),
        ];
        let row = Tabs::create(dialog, TABS, &names, false, font);
        row.0.place(Rect {
            left: 8,
            top: 6,
            right: dialog.client().right - 8,
            bottom: 32,
        });
        tabs.set(Some(row));
        dialog.item(DISPLAY).set_text(display);
        dialog.item(DESCRIPTION).set_text(&whole.description);
        dialog.item(PATH).set_text(&whole.configuration.path);
        old.borrow().put(dialog);
        let none = [either!("(ninguno)", "(none)").to_owned()];
        let add = |id: u16, all: &[String]| {
            for one in if all.is_empty() { &none[..] } else { all } {
                let one = ordenes::registry::wide(one);
                dialog.item(id).send(LIST_ADD, 0, one.as_ptr() as isize);
            }
        };
        add(NEEDS, &whole.configuration.dependencies);
        add(NEEDED_BY, &whole.dependents);
        if !can_change {
            let accounts = (0..model::accounts().len() as u16).map(|at| ACCOUNT + at);
            let failures = (0..3).map(|at| FAILURE + at);
            let others = [
                START,
                RESET_DAYS,
                RESTART_MINUTES,
                COMMAND,
                ON_ERRORS,
                APPLY,
            ];
            for id in accounts.chain(failures).chain(others) {
                set_enabled(dialog.item(id), false);
            }
        }
        show_page(dialog, &ids, 0);
        show_state(dialog);
        // SAFETY: the dialog is from here.
        unsafe { SetTimer(dialog.0, 1, EVERY, 0) };
    };
    let save = |dialog: Window| {
        let new = Chosen::read(dialog);
        if new == *old.borrow() || !can_change {
            return true;
        }
        let result = new.save(&old.borrow(), name, &whole.failures);
        match result {
            Ok(()) => {
                *old.borrow_mut() = new;
                // The start type changes what can be done.
                last.set(None);
                show_state(dialog);
                true
            }
            Err(problem) => {
                dialog.error(&problem);
                false
            }
        }
    };
    let mut act = |dialog: Window, id: u16| {
        match id {
            TABS => {
                let at = tabs.get().map_or(0, Tabs::chosen);
                show_page(dialog, &ids, at);
            }
            TICK => {
                if let Some(current) = work.take() {
                    match current.result() {
                        None => work.set(Some(current)),
                        Some(Ok(())) => {}
                        Some(Err(problem)) => {
                            show_state(dialog);
                            dialog.error(&problem.text(current.action, &current.display));
                        }
                    }
                }
                show_state(dialog);
            }
            OK if save(dialog) => return Some(1),
            APPLY => {
                save(dialog);
            }
            _ => {
                let at = id.checked_sub(ACTION).map(usize::from);
                if let Some(action) = at.and_then(|at| BUTTONS.get(at)).copied()
                    && model::confirm(dialog, name, display, action)
                {
                    let arguments = split(&dialog.item(PARAMETERS).text());
                    let new = Work::begin(owner, name, display, action, arguments);
                    work.set(Some(new));
                    show_state(dialog);
                }
            }
        }
        None
    };
    let title = either!(
        format!("Propiedades: {display}"),
        format!("{display} Properties")
    );
    open(owner, &title, SIZE, &items, &begin, &mut act);
}

#[cfg(test)]
mod tests {
    #[test]
    fn parameters() {
        let split = super::split(r#"one  "two three" "" four"#);
        assert_eq!(split, ["one", "two three", "", "four"]);
    }
}
