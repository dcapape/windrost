//! The permissions of the keys, for the dialogs of `rules.rs`.

use crate::rules::{Kind, Object};
use comun::access::{FOLDERS, ONLY_INHERITED, OWNER_PART};
use comun::nt::rights::SYSTEM_SECURITY;
use ordenes::descriptor::Descriptor;
use ordenes::elevation;
use ordenes::registry::{Answer, Path};

const READ_CONTROL: u32 = 0x2_0000;
const WRITE_DAC: u32 = 0x4_0000;
const WRITE_OWNER: u32 = 0x8_0000;
const ALL: u32 = 0xF_003F;
const READ: u32 = 0x2_0019;
const WRITE: u32 = 0x2_0006;

static KEY: Kind = Kind {
    title: "Permisos de la clave",
    this: "esta clave",
    above: "la clave superior",
    rights: &[
        (0x1, "Consultar valor"),
        (0x2, "Establecer valor"),
        (0x4, "Crear subclave"),
        (0x8, "Enumerar subclaves"),
        (0x10, "Notificar"),
        (0x20, "Crear vínculo"),
        (0x1_0000, "Eliminar"),
        (WRITE_DAC, "Escribir permisos"),
        (WRITE_OWNER, "Cambiar propietario"),
        (READ_CONTROL, "Leer permisos"),
    ],
    names: &[(READ, "Lectura"), (WRITE, "Escritura")],
    presets: &[(ALL, "Control &total", 60), (READ, "Solo &lectura", 60)],
    usual: READ,
    hidden: 0,
    scopes: &[
        (FOLDERS, "Esta clave y sus subclaves"),
        (0, "Solo esta clave"),
        (FOLDERS | ONLY_INHERITED, "Solo las subclaves"),
    ],
    widths: [360, 252],
    stops: [40, 170, 235, 260],
    map: &|rights| rights,
    has_owner: true,
    has_inheritance: true,
};

impl Object for Path {
    fn kind(&self) -> &'static Kind {
        &KEY
    }

    fn name(&self) -> String {
        self.to_string()
    }

    fn read(&self) -> Answer<Descriptor> {
        self.open(READ_CONTROL)?.security()
    }

    fn write(&self, parts: u32, new: &Descriptor) -> Answer {
        let access = match parts & OWNER_PART {
            0 => WRITE_DAC,
            _ => {
                // Only an administrator has them: for the rest, what they can do is enough.
                _ = elevation::turn_on(elevation::TAKE);
                _ = elevation::turn_on(elevation::RESTORE);
                WRITE_OWNER
            }
        };
        self.open(access)?.set_security(parts, new)
    }

    fn has_audit(&self) -> bool {
        true
    }

    fn read_audit(&self) -> Answer<Descriptor> {
        self.open(SYSTEM_SECURITY | READ_CONTROL)?.audit()
    }

    fn write_audit(&self, parts: u32, new: &Descriptor) -> Answer {
        self.open(SYSTEM_SECURITY)?.set_audit(parts, new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comun::access::{INHERITED, ONLY_CHILDREN};

    #[test]
    fn names() {
        assert_eq!(KEY.everything(), ALL);
        assert_eq!(KEY.show_rights(ALL), "Control total");
        assert_eq!(KEY.show_rights(2), "Establecer valor");
        assert_eq!(KEY.show_rights(3), "Especial");
        assert_eq!(KEY.scope_of(FOLDERS | ONLY_CHILDREN | INHERITED), 0);
        assert_eq!(KEY.scope_of(FOLDERS | ONLY_INHERITED), 2);
    }
}
