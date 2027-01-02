//! What the list shows.

use crate::icons;
use crate::model::{self, Info};
use comun::service::state;
use ordenes::either;
use std::cmp::Ordering;

/// What the list has, which is the one of the firewall.
#[derive(Clone, Copy)]
pub enum View {
    Services,
    Tasks,
    /// What a task has done.
    History,
    /// What a device has reserved.
    Resources,
    /// What has happened to it.
    DeviceEvents,
    /// Those of a log.
    Events,
    /// The accounts of this computer.
    Users,
    Groups,
    /// What there is of both.
    Accounts,
}

impl View {
    /// Whether it is sorted by the first column.
    pub fn has_rules(self) -> bool {
        // The events come from the newest one.
        !matches!(
            self,
            Self::History | Self::Resources | Self::DeviceEvents | Self::Events
        )
    }

    pub fn columns(self, _: bool) -> Vec<(&'static str, i32)> {
        if let Self::Tasks = self {
            return vec![
                (either!("Nombre", "Name"), 150),
                (either!("Estado", "Status"), 100),
                (either!("Desencadenadores", "Triggers"), 190),
                (either!("Próxima ejecución", "Next Run Time"), 125),
                (either!("Última ejecución", "Last Run Time"), 125),
                (either!("Último resultado", "Last Run Result"), 150),
                (either!("Autor", "Author"), 100),
            ];
        }
        let name = (either!("Nombre", "Name"), 150);
        let description = (either!("Descripción", "Description"), 220);
        match self {
            Self::Users => {
                let full_name = (either!("Nombre completo", "Full Name"), 160);
                return vec![name, full_name, description];
            }
            Self::Groups => return vec![name, description],
            Self::Accounts => return vec![name],
            _ => {}
        }
        if let Self::Resources = self {
            return vec![
                (either!("Tipo de recurso", "Resource type"), 130),
                (either!("Configuración", "Setting"), 230),
            ];
        }
        if let Self::DeviceEvents = self {
            return vec![
                (either!("Marca de tiempo", "Timestamp"), 130),
                (either!("Descripción", "Description"), 230),
            ];
        }
        if let Self::Events = self {
            return vec![
                (either!("Nivel", "Level"), 130),
                (either!("Fecha y hora", "Date and Time"), 130),
                (either!("Origen", "Source"), 220),
                (either!("Id. del evento", "Event ID"), 90),
                (either!("Categoría de la tarea", "Task Category"), 150),
            ];
        }
        if let Self::History = self {
            return vec![
                (either!("Nivel", "Level"), 90),
                (either!("Fecha y hora", "Date and Time"), 130),
                (either!("Id.", "Event ID"), 50),
                (either!("Qué ocurrió", "What Happened"), 320),
            ];
        }
        vec![
            (either!("Nombre", "Name"), 190),
            (either!("Descripción", "Description"), 190),
            (either!("Estado", "Status"), 90),
            (either!("Tipo de inicio", "Startup Type"), 110),
            (either!("Iniciar sesión como", "Log On As"), 120),
        ]
    }
}

/// The name of a service or of an account, or the path of a task.
#[derive(Clone)]
pub struct Thing(pub String);

impl Thing {
    pub fn is_same(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

#[derive(Clone, PartialEq)]
pub struct Cell(pub String);

#[derive(Clone)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub image: i32,
    pub thing: Thing,
    /// When it was, if it has its date in `DATE`. Otherwise, zero.
    pub time: u64,
}

/// The column with the date of what has one.
const DATE: usize = 1;

impl Row {
    pub fn compare(&self, other: &Self, column: usize) -> Ordering {
        if column == DATE && self.time != 0 {
            return self.time.cmp(&other.time);
        }
        let text = |row: &Self| row.cells[column].0.to_lowercase();
        let number = |text: &str| text.parse::<u64>().ok();
        let (own, other) = (text(self), text(other));
        match (number(&own), number(&other)) {
            (Some(own), Some(other)) => own.cmp(&other),
            _ => own.cmp(&other),
        }
    }
}

pub fn of(info: &Info) -> Row {
    let cells = [
        info.display.clone(),
        info.description.replace(['\r', '\n'], " "),
        model::state_text(info.status.state).into(),
        model::start_text(info.start, info.is_delayed).into(),
        model::account_text(&info.account),
    ];
    Row {
        cells: cells.map(Cell).into(),
        image: match info.status.state {
            state::STOPPED => icons::STOPPED,
            _ => icons::SERVICE,
        },
        thing: Thing(info.name.clone()),
        time: 0,
    }
}
