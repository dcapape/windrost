//! The services of the packages: the ones that they bring, and the ones that they start, stop or
//! delete.

use crate::install::{Install, failed};
use crate::journal::Item;
use crate::package::Row;
use crate::{Result, Stop};
use comun::service::{kind, right, start, state};
use ordenes::services::{Answer, Change, Manager, stop};
use std::collections::HashMap;
use std::io;
use std::thread::sleep;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(30);
const EVERYTHING: u32 = 0xF_01FF;
const ALREADY_RUNNING: u32 = 1056;
const DOES_NOT_EXIST: u32 = 1060;
const NOT_ACTIVE: u32 = 1062;
const EXISTS: u32 = 1073;

/// What `ServiceControl` does, when installing. When removing, it is four bits higher.
mod event {
    pub const START: i32 = 1;
    pub const STOP: i32 = 2;
    pub const DELETE: i32 = 8;
}

fn problem(name: &str, code: u32) -> Stop {
    failed(name, &io::Error::from_raw_os_error(code as i32))
}

/// Stops it if it is running, and waits.
fn halt(manager: &Manager, name: &str) -> Answer {
    match stop(manager, name, PATIENCE) {
        Ok(status) if status.state == state::STOPPED => Ok(()),
        Ok(_) => Err(1053),
        Err(DOES_NOT_EXIST | NOT_ACTIVE) => Ok(()),
        Err(error) => Err(error),
    }
}

fn delete(manager: &Manager, name: &str) -> Answer {
    // Its file can only be deleted afterwards.
    let stopped = halt(manager, name);
    match manager.service(name, right::DELETE) {
        Ok(service) => service.delete()?,
        Err(DOES_NOT_EXIST) => return Ok(()),
        Err(error) => return Err(error),
    }
    let start = Instant::now();
    while stopped.is_ok() && manager.service(name, right::QUERY_STATUS).is_ok() {
        if start.elapsed() > PATIENCE {
            break;
        }
        sleep(Duration::from_millis(50));
    }
    stopped
}

/// Does those events, in the order in which they make sense.
fn carry_out(name: &str, events: i32, arguments: &[String], waits: bool) -> Answer {
    let manager = Manager::open(right::CONNECT)?;
    if events & event::STOP != 0 {
        halt(&manager, name)?;
    }
    if events & event::DELETE != 0 {
        delete(&manager, name)?;
    }
    if events & event::START != 0 {
        let service = manager.service(name, right::START | right::QUERY_STATUS)?;
        match service.start(arguments) {
            Err(ALREADY_RUNNING) => {}
            result => result?,
        }
        if waits && service.settle(PATIENCE, || ())?.state != state::RUNNING {
            return Err(1053);
        }
    }
    Ok(())
}

/// When the product is removed. Whatever cannot be done does not stop the rest.
pub fn undo(name: &str, events: i32) {
    _ = carry_out(name, events, &[], true);
}

impl Install<'_> {
    pub fn install_services(&mut self) -> Result {
        /// It has to be there for the package to work, which is always asked here.
        const VITAL: i32 = 0x8000;
        let mut keys = HashMap::new();
        for row in self.package.rows("Component")? {
            keys.insert(
                row.text("Component").to_owned(),
                row.text("KeyPath").to_owned(),
            );
        }
        for row in self.package.rows("ServiceInstall")? {
            let component = row.text("Component_");
            if !self.state.chosen(component) {
                continue;
            }
            let text =
                |column| Some(self.state.text(row.text(column))).filter(|text| !text.is_empty());
            let name = text("Name").unwrap_or_default();
            let file = keys
                .get(component)
                .and_then(|key| self.state.files.get(key));
            let file = file.ok_or_else(|| failed(&name, &"no dice qué programa es"))?;
            let path = match text("Arguments") {
                Some(arguments) => format!("\"{file}\" {arguments}"),
                None => format!("\"{file}\""),
            };
            let number = |column| row.number(column).map(|number| number as u32);
            let dependencies = text("Dependencies").unwrap_or_default();
            let dependencies = dependencies.split('\0').filter(|one| !one.is_empty());
            let change = Change {
                kind: Some(number("ServiceType").unwrap_or(kind::OWN)),
                start: Some(number("StartType").unwrap_or(start::DEMAND)),
                severity: row.number("ErrorControl").map(|one| (one & !VITAL) as u32),
                path: Some(path),
                group: text("LoadOrderGroup"),
                dependencies: Some(dependencies.map(str::to_owned).collect()),
                account: text("StartName"),
                display: text("DisplayName"),
            };
            let description = text("Description");
            let done = Manager::open(right::CONNECT | right::CREATE).and_then(|manager| {
                let service = match manager.create(&name, &change) {
                    // The one of another version.
                    Err(EXISTS) => {
                        let old = manager.service(&name, EVERYTHING)?;
                        old.change(&change)?;
                        old
                    }
                    result => result?,
                };
                match &description {
                    Some(text) => service.set_description(text),
                    None => Ok(()),
                }
            });
            done.map_err(|code| problem(&name, code))?;
            self.log.push(format!("  Servicio {name}"));
            self.journal.add(Item::Service(name, event::DELETE));
        }
        Ok(())
    }

    pub fn stop_services(&mut self) -> Result {
        self.control_services(event::STOP)
    }

    pub fn delete_services(&mut self) -> Result {
        self.control_services(event::DELETE)
    }

    /// And notes what has to be done with them when removing the product.
    pub fn start_services(&mut self) -> Result {
        self.control_services(event::START)?;
        for row in self.chosen_controls()? {
            let events = row.number("Event").unwrap_or(0) >> 4;
            if events != 0 {
                let name = self.state.text(row.text("Name"));
                self.journal.add(Item::Service(name, events));
            }
        }
        Ok(())
    }

    fn chosen_controls(&mut self) -> Result<Vec<Row>> {
        let mut rows = self.package.rows("ServiceControl")?;
        rows.retain(|row| self.state.chosen(row.text("Component_")));
        Ok(rows)
    }

    fn control_services(&mut self, event: i32) -> Result {
        for row in self.chosen_controls()? {
            if row.number("Event").unwrap_or(0) & event == 0 {
                continue;
            }
            let name = self.state.text(row.text("Name"));
            let arguments = self.state.text(row.text("Arguments"));
            let arguments = arguments.split('\0').filter(|one| !one.is_empty());
            let arguments: Vec<String> = arguments.map(str::to_owned).collect();
            // Whether it matters that it does not work is what this says.
            let waits = row.number("Wait") != Some(0);
            if let Err(code) = carry_out(&name, event, &arguments, waits) {
                self.log.push(format!("  Servicio {name}: error {code}"));
                if waits {
                    return Err(problem(&name, code));
                }
            }
        }
        Ok(())
    }
}
