//! What can be allowed in a file and in a folder, with the names that Windows gives it.

use crate::rules::Kind;
use comun::access::{self, ALL, EXECUTE, FILES, FOLDERS, MODIFY, ONLY_INHERITED, READ, WRITE};
use comun::nt::file;

const READ_AND_RUN: u32 = READ | EXECUTE;
const BOTH: u8 = FILES | FOLDERS;

pub static FOLDER: Kind = Kind {
    title: "Permisos de la carpeta",
    this: "esta carpeta",
    above: "la carpeta que la contiene",
    rights: &[
        (file::EXECUTE, "Atravesar carpeta / ejecutar archivo"),
        (file::READ_DATA, "Mostrar carpeta / leer datos"),
        (file::READ_ATTRIBUTES, "Leer atributos"),
        (0x8, "Leer atributos extendidos"),
        (file::WRITE_DATA, "Crear archivos / escribir datos"),
        (file::APPEND_DATA, "Crear carpetas / anexar datos"),
        (file::WRITE_ATTRIBUTES, "Escribir atributos"),
        (0x10, "Escribir atributos extendidos"),
        (file::DELETE_CHILD, "Eliminar subcarpetas y archivos"),
        (file::DELETE, "Eliminar"),
        (file::READ_CONTROL, "Leer permisos"),
        (file::WRITE_DAC, "Cambiar permisos"),
        (file::WRITE_OWNER, "Tomar posesión"),
    ],
    names: &[
        (MODIFY, "Modificar"),
        (READ_AND_RUN, "Lectura y ejecución"),
        (READ, "Lectura"),
        (WRITE, "Escritura"),
        (WRITE & !file::READ_CONTROL, "Escritura"),
    ],
    presets: &[
        (ALL, "Control &total", 60),
        (MODIFY, "&Modificar", 50),
        (READ_AND_RUN, "Lectura y &ejecución", 80),
        (READ, "Solo &lectura", 60),
    ],
    usual: READ_AND_RUN,
    hidden: file::SYNCHRONIZE,
    scopes: &[
        (BOTH, "Esta carpeta, subcarpetas y archivos"),
        (0, "Solo esta carpeta"),
        (FOLDERS, "Esta carpeta y subcarpetas"),
        (FILES, "Esta carpeta y archivos"),
        (BOTH | ONLY_INHERITED, "Solo subcarpetas y archivos"),
        (FOLDERS | ONLY_INHERITED, "Solo subcarpetas"),
        (FILES | ONLY_INHERITED, "Solo archivos"),
    ],
    widths: [450, 330],
    stops: [40, 275, 415, 440],
    map: access::map_generic,
};

pub static FILE: Kind = Kind {
    title: "Permisos del archivo",
    this: "este archivo",
    above: "la carpeta que lo contiene",
    scopes: &[(0, "Solo este archivo")],
    ..FOLDER
};

#[cfg(test)]
mod tests {
    use super::*;
    use comun::access::INHERITED;

    #[test]
    fn names() {
        assert_eq!(FOLDER.everything(), ALL);
        assert_eq!(FOLDER.show_rights(ALL), "Control total");
        assert_eq!(FOLDER.show_rights(file::GENERIC_ALL), "Control total");
        assert_eq!(FOLDER.show_rights(MODIFY), "Modificar");
        // What denies does not include waiting for it.
        assert_eq!(FILE.show_rights(READ & !file::SYNCHRONIZE), "Lectura");
        assert_eq!(FILE.show_rights(file::DELETE), "Eliminar");
        assert_eq!(FOLDER.scope_of(BOTH | INHERITED), 0);
        assert_eq!(FILE.scope_of(INHERITED), 0);
    }
}
