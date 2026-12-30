//! `UserAccountControlSettings.exe`: when the user is asked. It has the name of the Windows one,
//! and needs the rights of an administrator, which are asked for as always.

#![windows_subsystem = "windows"]

use ordenes::either;
use uac::policy::Policy;
use uac::task::{CANCEL, OK, Question, SHIELD, WARNING};

ordenes::manifest!("settings.xml");

const DARK: i32 = 101;
const PLAIN: i32 = 102;
const NEVER: i32 = 103;

fn main() {
    ordenes::language::follow_user();
    let title = either!(
        "Configuración de Control de cuentas de usuario",
        "User Account Control Settings"
    );
    let now = Policy::load();
    let asked = Question {
        title,
        icon: SHIELD,
        question: either!(
            "Elige cuándo quieres que se te pregunte antes de que una aplicación cambie el equipo",
            "Choose when to be asked before an app changes your computer"
        ),
        content: either!(
            "Los programas se abren sin permisos de administrador: no pueden cambiar el sistema ni \
             los programas instalados. Los que los necesitan los piden.",
            "Programs are opened without the rights of an administrator: they cannot change the \
             system or the installed programs. The ones that need them ask for them."
        ),
        buttons: &[
            (OK, either!("Aceptar", "OK")),
            (CANCEL, either!("Cancelar", "Cancel")),
        ],
        default_button: OK,
        radios: &[
            (
                DARK,
                either!(
                    "Preguntar siempre y oscurecer la pantalla (recomendado)",
                    "Always ask, and dim the screen (recommended)"
                ),
            ),
            (
                PLAIN,
                either!(
                    "Preguntar siempre, sin oscurecer la pantalla",
                    "Always ask, without dimming the screen"
                ),
            ),
            (
                NEVER,
                either!(
                    "No preguntar nunca: cualquier programa podrá cambiar el equipo",
                    "Never ask: any program will be able to change the computer"
                ),
            ),
        ],
        default_radio: match now {
            Policy { asks: false, .. } => NEVER,
            Policy { dims: false, .. } => PLAIN,
            _ => DARK,
        },
        ..Question::default()
    }
    .ask();
    let Some((OK, chosen)) = asked else {
        return;
    };
    let chosen = Policy {
        asks: chosen != NEVER,
        dims: chosen == DARK,
    };
    if let Err(error) = chosen.save() {
        Question {
            title,
            icon: WARNING,
            question: either!("No se ha podido guardar", "It could not be saved"),
            content: &error.to_string(),
            buttons: &[(OK, either!("Aceptar", "OK"))],
            default_button: OK,
            ..Question::default()
        }
        .ask();
    }
}
