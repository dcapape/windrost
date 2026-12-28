//! `ordenes.exe`: runs the command given by its first argument. In `C:\Windows\System32` there is a
//! copy of `lanzador.exe` for each name, which supplies it.

use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1);
    let mut next = || Some(arguments.next()?.to_string_lossy().into_owned());
    let order = next().unwrap_or_default().to_lowercase();
    let arguments: Vec<String> = std::iter::from_fn(next).collect();
    if order == "winget" {
        match ordenes::winget::run(&arguments) {
            Ok(code) => std::process::exit(code as i32),
            Err(failure) => return ordenes::report(Err(failure)).into(),
        }
    }
    ordenes::report(ordenes::run(&order, &arguments)).into()
}
