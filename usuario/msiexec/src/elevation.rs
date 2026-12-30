//! What is for the whole computer needs the rights of an administrator. Whoever opens the package
//! does not have them: they are asked for once it is known that it is going to be installed, and the
//! rest is done by another `msiexec`.

use crate::{FAILED, Mode, Order, Result, Stop, Windows};
use ordenes::elevation::{open, quoted, wait};
use std::path::Path;

/// The option that says that the user has already been asked whether to install it.
pub const CONFIRMED: &str = "confirmed";

/// Does it, and returns its code.
pub fn run(order: &Order, mode: Mode) -> Result<u32> {
    const REFUSED: i32 = 1223;
    let fail = |code, text: String| Stop { code, text };
    let own = std::env::current_exe().map_err(|error| fail(FAILED, error.to_string()))?;
    let absolute = |path: &str| match std::path::absolute(Path::new(path)) {
        Ok(path) => path.display().to_string(),
        Err(_) => path.into(),
    };
    let mut line = vec![own.display().to_string()];
    line.push(if mode == Mode::Remove { "/x" } else { "/i" }.into());
    line.push(match order.what.starts_with('{') {
        true => order.what.clone(),
        false => absolute(&order.what),
    });
    let windows = match order.windows {
        Windows::None => "/qn",
        Windows::Basic => "/qb",
        Windows::All => "/qf",
    };
    line.extend([windows.into(), format!("/{CONFIRMED}")]);
    if let Some(log) = &order.log {
        line.extend(["/log".into(), absolute(log)]);
    }
    let properties = order.properties.iter();
    // What to do has already been decided.
    let properties = properties.filter(|(name, _)| name != "REMOVE" || mode == Mode::Install);
    line.extend(properties.map(|(name, value)| format!("{name}={value}")));
    let line: Vec<String> = line.iter().map(|word| quoted(word)).collect();
    // In this console, if there is one, it writes what went wrong.
    match open(&line.join(" "), true) {
        Ok(process) => Ok(wait(&process)),
        Err(error) if error.raw_os_error() == Some(REFUSED) => Err(Stop::cancelled()),
        Err(error) => Err(fail(
            FAILED,
            format!("No se ha podido pedir permiso: {error}"),
        )),
    }
}
