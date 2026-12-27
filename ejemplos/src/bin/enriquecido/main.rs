//! Cuadro de texto con formato (`msftedit.dll`). Con `comparar`, escribe cómo contesta y qué
//! avisos manda, para compararlo con Windows sin que se vea nada en la pantalla. Sin nada,
//! abre un editor pequeño y cuenta lo que hace el usuario con él.
//!
//! La variable `ENRIQUECIDO_DLL` elige otra DLL: así se prueba en Windows la de mi-os.

mod control;
mod formats;
mod keys;
mod places;
mod streams;
mod texts;
mod undoing;
mod window;

pub use control::*;

fn main() {
    let library = std::env::var("ENRIQUECIDO_DLL").unwrap_or("msftedit.dll".into());
    // SAFETY: el nombre es válido durante la llamada.
    if unsafe { LoadLibraryW(wide(&library).as_ptr()) } == 0 {
        println!("no se puede cargar {library}: {}", error());
        std::process::exit(1);
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let only = arguments.get(1).map(String::as_str);
    if arguments.first().map(String::as_str) != Some("comparar") {
        return window::interactive();
    }
    register("madre", listener);
    for (name, test) in [
        ("texto", texts::compare as fn()),
        ("formato", formats::compare),
        ("deshacer", undoing::compare),
        ("teclado", keys::compare),
        ("sitios", places::compare),
        ("archivos", streams::compare),
    ] {
        if only.is_none_or(|only| only == name) {
            println!("== {name}");
            test();
        }
    }
}
