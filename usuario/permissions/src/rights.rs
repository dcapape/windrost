//! The rights that a file or a folder has, with the names that Windows gives them. The properties
//! (`shell32/src/effective_page.rs`) use them too.

use comun::nt::file;

pub const RIGHTS: [(u32, &str); 13] = [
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
];
