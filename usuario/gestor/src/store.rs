//! Apps instaladas. Cada una ocupa una carpeta, con una ficha que se escribe lo
//! último: sin ella, la instalación no llegó a terminar.

use crate::catalog::App;
use crate::{Result, system};
use alloc::string::{String, ToString};

const RECORD: &str = "gestor.txt";

pub struct Installed {
    pub version: String,
    pub asset: String,
    pub hash: String,
    /// Ruta completa del ejecutable.
    pub program: String,
}

/// Carpeta de las apps. Para probar el gestor fuera de mi-os se puede cambiar.
pub fn root() -> String {
    system::variable("GESTOR_CARPETA").unwrap_or_else(|| "C:\\Apps".into())
}

pub fn folder(app: &App) -> String {
    alloc::format!("{}\\{}", root(), app.id)
}

pub fn installed(app: &App) -> Option<Installed> {
    let folder = folder(app);
    let path = alloc::format!("{folder}\\{RECORD}");
    if !system::exists(&path) {
        return None;
    }
    let text = String::from_utf8(system::read(&path).ok()?).ok()?;
    let field = |name: &str| {
        let mut fields = text.lines().filter_map(|line| line.split_once('='));
        fields
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.to_string())
    };
    Some(Installed {
        version: field("version")?,
        asset: field("archivo")?,
        hash: field("sha256")?,
        program: alloc::format!("{folder}\\{}", field("programa")?),
    })
}

/// Escribe la ficha en `folder`. `program` es relativo a ella.
pub fn record(
    app: &App,
    folder: &str,
    version: &str,
    asset: &str,
    hash: &str,
    program: &str,
) -> Result {
    let text = alloc::format!(
        "version={version}\r\narchivo={asset}\r\nsha256={hash}\r\nprograma={program}\r\n\
         origen=https://github.com/{}\r\nlicencia={}\r\n",
        app.repository,
        app.license
    );
    system::write(&alloc::format!("{folder}\\{RECORD}"), text.as_bytes())
}

/// Borra una app, o los restos de una instalación a medias.
pub fn remove(app: &App) -> Result {
    let folder = folder(app);
    if !system::exists(&folder) {
        return Ok(());
    }
    // La ficha, lo primero: si se corta, no parecerá instalada.
    let record = alloc::format!("{folder}\\{RECORD}");
    if system::exists(&record) {
        system::delete_file(&record)?;
    }
    system::delete_folder(&folder)
}
