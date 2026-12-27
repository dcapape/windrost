//! Funciones de Windows que usan Notepad++ y SumatraPDF y que no son de un tema concreto. Con
//! `comparar`, escribe lo que hacen para compararlo con Windows. Sin nada, prueba además
//! lo que en un Windows de verdad cambiaría cosas del usuario, como el portapapeles o el
//! ratón, o lo que mi-os hace a su manera. Con `visor`, solo lo que pide SumatraPDF. Con
//! `firma` y un archivo, comprueba el suyo. Con `ventana`, solo abre una, para la prueba que
//! la maneja desde fuera.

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

/// Hasta el nulo, o entero si no lo hay.
fn narrow(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [command, file] = &arguments[..]
        && command == "firma"
    {
        println!("{}", firmas::trust(file.as_ref()));
        return;
    }
    if arguments == ["ventana"] {
        propias::wait_with_window();
    }
    let compared = arguments == ["comparar"];
    let folder = std::env::temp_dir().join(format!("sueltas-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    if arguments == ["visor"] {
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
