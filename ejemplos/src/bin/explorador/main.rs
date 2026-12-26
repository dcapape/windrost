//! Recorre `shlwapi`, `shell32` y `ole32`. Sin argumentos debe dar el mismo resultado en
//! Windows y en mi-os. Solo toca una carpeta suya dentro de la de archivos temporales, que
//! borra al acabar, y no usa el portapapeles.
//!
//! Con `arrastrar`, que es solo para mi-os, abre una ventana y prueba lo que en Windows
//! molestaría a quien estuviera delante: arrastrar con el ratón, el portapapeles y los
//! iconos.

mod api;
mod com;
mod files;
mod items;
#[path = "../../../../usuario/combase/src/lazy.rs"]
mod lazy;
mod paths;
mod window;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("arrastrar") {
        window::run();
        return;
    }
    // Antes que nada: las carpetas de Windows inician COM por su cuenta.
    com::run();
    paths::run();
    files::run();
    items::run();
}
