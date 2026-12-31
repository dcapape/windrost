//! The services as they are shown, and what can be done with them.

use crate::native::{Window, wm};
use comun::service::{self as wire, kind, right, start, state};
use ordenes::either;
use ordenes::services::{self, Answer, Manager, Status};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

/// How long each step is waited for.
const LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, PartialEq)]
pub struct Info {
    pub name: String,
    pub display: String,
    pub description: String,
    pub status: Status,
    pub start: u32,
    pub is_delayed: bool,
    pub account: String,
}

/// All of them. Of those that were already known, only the state is read, unless `again`.
pub fn list(known: &[Info], again: bool) -> Answer<Vec<Info>> {
    const ALL: u32 = 3;
    let manager = Manager::open(right::CONNECT | right::ENUMERATE)?;
    let entries = manager.list(kind::OWN | kind::SHARED, ALL, None)?;
    let of = |entry: services::Entry| {
        let old = known.iter().find(|one| one.name == entry.name);
        if let Some(old) = old.filter(|_| !again) {
            return Info {
                display: entry.display,
                status: entry.status,
                ..old.clone()
            };
        }
        // It can have been deleted meanwhile.
        let service = manager.service(&entry.name, right::QUERY_CONFIG).ok();
        let read = service.as_ref().and_then(|one| one.configuration().ok());
        let configuration = read.unwrap_or_default();
        let more = |what| service.as_ref().and_then(|one| one.number(what).ok());
        Info {
            description: service
                .as_ref()
                .and_then(|one| one.description().ok())
                .unwrap_or_default(),
            is_delayed: more(wire::DELAYED) == Some(1),
            name: entry.name,
            display: entry.display,
            status: entry.status,
            start: configuration.start,
            account: configuration.account,
        }
    };
    Ok(entries.into_iter().map(of).collect())
}

// --- Texts ---

/// Nothing if it is stopped, as in Windows.
pub fn state_text(state: u32) -> &'static str {
    match state {
        state::RUNNING => either!("En ejecución", "Running"),
        state::STARTING => either!("Iniciándose", "Starting"),
        state::STOPPING => either!("Deteniéndose", "Stopping"),
        state::PAUSED => either!("En pausa", "Paused"),
        state::PAUSING => either!("Pausándose", "Pausing"),
        state::CONTINUING => either!("Reanudándose", "Resuming"),
        _ => "",
    }
}

pub fn start_text(start: u32, is_delayed: bool) -> &'static str {
    match start {
        start::AUTOMATIC if is_delayed => {
            either!("Automático (inicio retrasado)", "Automatic (Delayed Start)")
        }
        start::AUTOMATIC => either!("Automático", "Automatic"),
        start::DEMAND => either!("Manual", "Manual"),
        start::DISABLED => either!("Deshabilitado", "Disabled"),
        _ => "",
    }
}

/// How the accounts that the system has are written, and their names.
pub fn accounts() -> [(&'static str, &'static str); 4] {
    [
        ("LocalSystem", either!("Sistema local", "Local System")),
        (
            r"NT AUTHORITY\LocalService",
            either!("Servicio local", "Local Service"),
        ),
        (
            r"NT AUTHORITY\NetworkService",
            either!("Servicio de red", "Network Service"),
        ),
        (r".\usuario", r".\usuario"),
    ]
}

/// Which of them it is.
pub fn account_at(account: &str) -> Option<usize> {
    let plain = account.to_lowercase().replace(' ', "");
    match plain.as_str() {
        "localsystem" | r".\localsystem" | r"ntauthority\system" => Some(0),
        r"ntauthority\localservice" => Some(1),
        r"ntauthority\networkservice" => Some(2),
        r".\usuario" | "usuario" | r"windrost\usuario" | r"mi-os\usuario" => Some(3),
        _ => None,
    }
}

pub fn account_text(account: &str) -> String {
    match account_at(account) {
        Some(at) => accounts()[at].1.into(),
        None => account.into(),
    }
}

/// What each error of the services means.
pub fn words(code: u32) -> String {
    let text = match code {
        5 => either!("Acceso denegado.", "Access is denied."),
        2 | 3 => either!(
            "No se encuentra el programa del servicio.",
            "The program of the service cannot be found."
        ),
        193 => either!(
            "Lo que tiene que abrir no es un programa de Windows.",
            "What it has to open is not a Windows program."
        ),
        1051 => either!(
            "Otros servicios en ejecución dependen de él.",
            "Other running services depend on it."
        ),
        1052 => either!(
            "El servicio no admite esa orden.",
            "The service does not accept that control."
        ),
        1053 => either!(
            "El servicio no respondió a tiempo.",
            "The service did not respond in a timely fashion."
        ),
        1056 => either!(
            "El servicio ya se está ejecutando.",
            "The service is already running."
        ),
        1057 => either!("No existe esa cuenta.", "That account does not exist."),
        1058 => either!(
            "El servicio está deshabilitado.",
            "The service is disabled."
        ),
        1059 => either!(
            "Los servicios dependen unos de otros en círculo.",
            "The services depend on each other in a circle."
        ),
        1060 => either!("El servicio ya no existe.", "The service no longer exists."),
        1061 => either!(
            "El servicio no puede atender órdenes en este momento.",
            "The service cannot accept controls at this time."
        ),
        1062 => either!(
            "El servicio no se ha iniciado.",
            "The service has not been started."
        ),
        1067 => either!(
            "El programa del servicio terminó de forma inesperada.",
            "The program of the service ended unexpectedly."
        ),
        1068 => either!(
            "No se pudo iniciar un servicio del que depende.",
            "A service that it depends on could not be started."
        ),
        1069 => either!(
            "No se pudo iniciar sesión con su cuenta.",
            "It could not log on with its account."
        ),
        1072 => either!(
            "El servicio está marcado para eliminarse.",
            "The service is marked for deletion."
        ),
        1075 => either!(
            "No existe un servicio del que depende.",
            "A service that it depends on does not exist."
        ),
        _ => return std::io::Error::from_raw_os_error(code as i32).to_string(),
    };
    format!("Error {code}: {text}")
}

// --- What can be done ---

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Start,
    Stop,
    Pause,
    Resume,
    Restart,
}

impl Action {
    pub const ALL: [Self; 5] = [
        Self::Start,
        Self::Stop,
        Self::Pause,
        Self::Resume,
        Self::Restart,
    ];

    pub fn text(self) -> &'static str {
        match self {
            Self::Start => either!("Iniciar", "Start"),
            Self::Stop => either!("Detener", "Stop"),
            Self::Pause => either!("Pausar", "Pause"),
            Self::Resume => either!("Reanudar", "Resume"),
            Self::Restart => either!("Reiniciar", "Restart"),
        }
    }

    pub fn fits(self, status: &Status, start: u32) -> bool {
        let accepts = |what| status.accepted & what != 0;
        match self {
            Self::Start => status.state == state::STOPPED && start != start::DISABLED,
            Self::Stop => {
                matches!(status.state, state::RUNNING | state::PAUSED)
                    && accepts(wire::accepts::STOP)
            }
            Self::Pause => status.state == state::RUNNING && accepts(wire::accepts::PAUSE),
            Self::Resume => status.state == state::PAUSED,
            Self::Restart => Self::Stop.fits(status, start) && start != start::DISABLED,
        }
    }

    /// Whether the services that depend on it have to stop too.
    pub fn stops(self) -> bool {
        matches!(self, Self::Stop | Self::Restart)
    }
}

/// Why something could not be done.
pub enum Problem {
    Code(u32),
    /// The error is one that only the service knows.
    Own(u32),
    /// It started and then it stopped, without any error.
    Stopped,
}

impl From<u32> for Problem {
    fn from(code: u32) -> Self {
        Self::Code(code)
    }
}

type Done = Result<(), Problem>;

impl Problem {
    pub fn text(&self, action: Action, display: &str) -> String {
        let what = match action {
            Action::Start => either!("iniciar", "start"),
            Action::Stop => either!("detener", "stop"),
            Action::Pause => either!("pausar", "pause"),
            Action::Resume => either!("reanudar", "resume"),
            Action::Restart => either!("reiniciar", "restart"),
        };
        let why = match self {
            Self::Code(code) => words(*code),
            Self::Own(code) => either!(
                format!("El servicio devolvió un error propio: {code}."),
                format!("The service returned an error of its own: {code}.")
            ),
            Self::Stopped => {
                return either!(
                    format!(
                        "El servicio {display} se inició y después se detuvo. Algunos servicios \
                         se detienen solos si no tienen nada que hacer."
                    ),
                    format!(
                        "The {display} service started and then stopped. Some services stop on \
                         their own if they have nothing to do."
                    )
                );
            }
        };
        either!(
            format!("No se pudo {what} el servicio {display}.\r\n\r\n{why}"),
            format!("Could not {what} the {display} service.\r\n\r\n{why}")
        )
    }
}

fn begin(manager: &Manager, name: &str, arguments: &[String]) -> Done {
    const SPECIFIC: u32 = 1066;
    let service = manager.service(name, right::START | right::QUERY_STATUS)?;
    service.start(arguments)?;
    let status = service.settle(LIMIT, || ())?;
    match (status.state, status.code) {
        (state::RUNNING | state::PAUSED, _) => Ok(()),
        (state::STOPPED, 0) => Err(Problem::Stopped),
        (state::STOPPED, SPECIFIC) => Err(Problem::Own(status.specific)),
        (state::STOPPED, code) => Err(code.into()),
        _ => Err(Problem::Code(1053)),
    }
}

/// The ones that are running and depend on it.
pub fn running_dependents(name: &str) -> Vec<services::Entry> {
    const ACTIVE: u32 = 1;
    let manager = Manager::open(right::CONNECT);
    let service = manager.and_then(|manager| manager.service(name, right::ENUMERATE_DEPENDENTS));
    let all = service.and_then(|service| service.dependents(ACTIVE));
    all.unwrap_or_default()
}

fn perform(name: &str, action: Action, arguments: &[String]) -> Done {
    let manager = Manager::open(right::CONNECT)?;
    let stop = || -> Done {
        match services::stop(&manager, name, LIMIT)?.state {
            state::STOPPED => Ok(()),
            _ => Err(Problem::Code(1053)),
        }
    };
    let control = |code| -> Done {
        let service = manager.service(name, right::PAUSE | right::QUERY_STATUS)?;
        service.control(code)?;
        service.settle(LIMIT, || ())?;
        Ok(())
    };
    match action {
        Action::Start => begin(&manager, name, arguments),
        Action::Stop => stop(),
        Action::Pause => control(wire::PAUSE),
        Action::Resume => control(wire::CONTINUE),
        Action::Restart => {
            let others = running_dependents(name);
            stop()?;
            begin(&manager, name, arguments)?;
            // They stop starting with those that nobody needs.
            for other in others.iter().rev() {
                begin(&manager, &other.name, &[])?;
            }
            Ok(())
        }
    }
}

/// Something that is being done meanwhile the window goes on.
pub struct Work {
    pub action: Action,
    pub display: String,
    result: Receiver<Done>,
}

impl Work {
    /// When it is over, `window` receives a `RELOAD`.
    pub fn begin(
        window: Window,
        name: &str,
        display: &str,
        action: Action,
        arguments: Vec<String>,
    ) -> Self {
        let (sender, result) = channel();
        let name = name.to_owned();
        thread::spawn(move || {
            let _ = sender.send(perform(&name, action, &arguments));
            window.post(wm::RELOAD, 0, 0);
        });
        Self {
            action,
            display: display.into(),
            result,
        }
    }

    /// `None` if it has not finished yet.
    pub fn result(&self) -> Option<Done> {
        self.result.try_recv().ok()
    }
}

/// Asks if there are others that would stop too.
pub fn confirm(window: Window, name: &str, display: &str, action: Action) -> bool {
    if !action.stops() {
        return true;
    }
    let others = running_dependents(name);
    if others.is_empty() {
        return true;
    }
    let names: Vec<&str> = others.iter().map(|one| one.display.as_str()).collect();
    let names = names.join("\r\n");
    window.ask(&either!(
        format!(
            "Al detenerse {display} se detendrán también estos servicios:\r\n\r\n{names}\r\n\r\n\
             ¿Quieres seguir?"
        ),
        format!(
            "When {display} stops, these services will also stop:\r\n\r\n{names}\r\n\r\nDo you \
             want to go on?"
        )
    ))
}
