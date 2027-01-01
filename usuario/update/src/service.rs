//! The service. It searches and installs with `gestor`, which is the one that checks what it
//! downloads, and answers the window.

use crate::pipe::Client;
use ordenes::manager::Answer;
use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, thread};
use updates::{Job, Outcome, Report, State};

const GESTOR: &str = r"C:\Windows\System32\gestor.exe";
/// Only the system can write there.
const FOLDER: &str = r"C:\Windows\System32\config";
const FILE: &str = r"C:\Windows\System32\config\windrost-update.txt";
/// The code with which `gestor` says that the app is open.
const IS_OPEN: i32 = 32;

struct Service {
    state: Mutex<State>,
    has_requests: Condvar,
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// Runs `gestor` and returns its code and what it has written, which `follow` sees as it arrives.
fn gestor(arguments: &[&str], mut follow: impl FnMut(&str)) -> io::Result<(i32, String)> {
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut child = Command::new(GESTOR)
        .args(arguments)
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut output = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        let mut part = [0; 4096];
        while let Ok(count @ 1..) = pipe.read(&mut part) {
            output.extend(&part[..count]);
            follow(&String::from_utf8_lossy(&output));
        }
    }
    let code = child.wait()?.code().unwrap_or(1);
    Ok((code, String::from_utf8_lossy(&output).into_owned()))
}

fn explain(output: &str, code: i32) -> String {
    updates::failure(output).unwrap_or_else(|| format!("gestor ha terminado con el código {code}"))
}

fn search() -> Result<Report, String> {
    match gestor(&["pending"], |_| {}) {
        Ok((0, output)) => Ok(Report::read(&output)),
        Ok((code, output)) => Err(explain(&output, code)),
        Err(error) => Err(format!("no se puede abrir gestor: {error}")),
    }
}

impl Service {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn install(&self, id: &str) -> Outcome {
        let follow = |output: &str| {
            if let Some(percentage) = updates::percentage(output) {
                self.state().advance(id, percentage);
            }
        };
        match gestor(&["apply", id], follow) {
            Ok((0, output)) => Outcome::Installed(updates::downloaded(&output, id)),
            Ok((IS_OPEN, _)) => Outcome::Open,
            Ok((code, output)) => Outcome::Failed(explain(&output, code)),
            Err(error) => Outcome::Failed(format!("no se puede abrir gestor: {error}")),
        }
    }

    /// Does what there is to do, one thing at a time.
    fn work(&self) {
        /// The clock may be changed: it is looked at now and then.
        const PAUSE: Duration = Duration::from_secs(30);
        loop {
            let mut state = self.state();
            match state.next_job(now()) {
                Job::Nothing => {
                    drop(self.has_requests.wait_timeout(state, PAUSE));
                    continue;
                }
                Job::Search => {
                    drop(state);
                    let result = search();
                    self.state().found(result, now());
                }
                Job::Install(id) => {
                    drop(state);
                    let outcome = self.install(&id);
                    self.state().finish(&id, outcome, now());
                }
            }
            save(&self.state());
        }
    }

    fn attend(&self, client: &Client) {
        let Some(request) = client.read() else {
            return;
        };
        let answer = {
            let mut state = self.state();
            let is_allowed = !request.needs_administrator() || client.is_administrator();
            let changes = is_allowed && request != updates::Request::Status;
            if changes {
                state.ask(request, now());
                save(&state);
                self.has_requests.notify_all();
            }
            state.write()
        };
        client.answer(&answer);
    }
}

/// If the power is cut halfway, the previous one is still there.
fn save(state: &State) {
    let new = format!("{FILE}.nuevo");
    let result = fs::write(&new, state.write()).and_then(|()| fs::rename(&new, FILE));
    if let Err(error) = result {
        eprintln!("Windrost Update: no se puede guardar: {error}");
    }
}

/// Opens it. If it is stopped halfway through an installation, `gestor` finishes it on its own.
pub fn start() -> Answer {
    let mut state = State::read(&fs::read_to_string(FILE).unwrap_or_default());
    state.restart();
    let _ = fs::create_dir_all(FOLDER);
    let service: &Service = Box::leak(Box::new(Service {
        state: Mutex::new(state),
        has_requests: Condvar::new(),
    }));
    thread::spawn(move || {
        loop {
            match Client::wait() {
                // Without memory for a thread, that program is left without an answer.
                Ok(client) => {
                    _ = thread::Builder::new().spawn(move || service.attend(&client));
                }
                Err(error) => {
                    eprintln!("Windrost Update: no se puede escuchar a los programas: {error}");
                    thread::sleep(Duration::from_secs(5));
                }
            }
        }
    });
    thread::spawn(|| service.work());
    Ok(())
}
