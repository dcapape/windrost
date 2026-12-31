//! Windows functions that Notepad++ and SumatraPDF use and that are not of one specific theme. With
//! `compare`, it writes what they do to compare them with Windows. With nothing, it also tests what
//! on a real Windows would change things of the user, like the clipboard or the mouse, or what
//! windrost does its own way. With `viewer`, only what SumatraPDF asks for. With `signature` and a
//! file, it checks its own. With `window`, it only opens one, for the test that drives it from
//! outside.

mod accesos;
mod direcciones;
mod firmas;
mod propias;
mod sistema;
mod ventanas;
mod visor;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
}

fn error() -> u32 {
    unsafe { GetLastError() }
}

fn clear_error() {
    unsafe { SetLastError(0) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Up to the null, or whole if there is none.
fn narrow(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn main() {
    if std::env::var_os(propias::LOADING).is_some() {
        println!("ha arrancado dentro de otro programa");
        std::process::exit(1);
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [command, file] = &arguments[..]
        && command == "signature"
    {
        println!("{}", firmas::trust(file.as_ref()));
        return;
    }
    if arguments == ["window"] {
        propias::wait_with_window();
    }
    let compared = arguments == ["compare"];
    let folder = std::env::temp_dir().join(format!("sueltas-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    if arguments == ["viewer"] {
        visor::run(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        return;
    }
    println!("--- textos y sistema");
    sistema::run(&folder);
    println!("--- ventanas y dibujo");
    ventanas::run();
    println!("--- firmas");
    firmas::run(&folder);
    println!("--- direcciones");
    direcciones::run();
    println!("--- visor de PDF");
    visor::run(&folder);
    println!("--- accesos directos");
    accesos::run(&folder);
    std::fs::remove_dir_all(&folder).unwrap();
    if !compared {
        println!("--- propias");
        std::fs::create_dir_all(&folder).unwrap();
        propias::run(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
