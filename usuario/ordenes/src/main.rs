//! `ordenes.exe`: hace la orden que dice su primer argumento. En `C:\Windows\System32` hay una
//! copia de `lanzador.exe` por cada nombre, que se lo pone.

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
