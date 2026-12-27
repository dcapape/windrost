//! El catálogo: qué apps hay, de dónde salen y qué archivo baja cada una.

use alloc::string::String;
use alloc::vec::Vec;

const TEXT: &str = include_str!("../catalogo.txt");

#[derive(Clone, Copy)]
pub struct App {
    pub id: &'static str,
    pub group: &'static str,
    /// `dueño/proyecto` en GitHub.
    pub repository: &'static str,
    /// Ejecutable principal, o por qué no se puede instalar.
    pub program: Result<&'static str, &'static str>,
    /// Si es una biblioteca y no un programa, el nombre con el que la buscan los demás. Detrás
    /// pueden ir otras que la acompañan (ver `libraries`).
    pub library: Option<&'static str>,
    /// Trozos del nombre del archivo que hay que bajar; vacío si no hay dudas.
    pub asset: &'static str,
    pub license: &'static str,
    pub purpose: &'static str,
}

impl App {
    /// Si no publica versiones y lo que se baja es un archivo de su código.
    pub fn is_source(&self) -> bool {
        self.asset.contains('/')
    }

    /// Si es una letra, que se convierte al instalarla (ver `icons.rs`).
    pub fn is_font(&self) -> bool {
        self.program.is_ok_and(|program| program.ends_with(".ttf"))
    }

    /// Los nombres con los que se buscan sus DLL: la principal y las que están a su lado.
    pub fn libraries(&self) -> impl Iterator<Item = &'static str> {
        self.library.unwrap_or_default().split_whitespace()
    }
}

pub fn apps() -> impl Iterator<Item = App> {
    let mut group = "";
    TEXT.lines().filter_map(move |line| {
        if let Some(name) = line.strip_prefix('[') {
            group = name.trim_end_matches(']');
        }
        let mut fields = line.split('|').map(str::trim);
        let mut next = || fields.next();
        let id = next().filter(|id| !id.starts_with(['#', '[']))?;
        let (repository, program, asset) = (next()?, next()?, next()?);
        let (program, library) = match program.split_once(" = ") {
            Some((file, name)) => (file, Some(name)),
            None => (program, None),
        };
        Some(App {
            id,
            group,
            repository,
            program: if program == "-" {
                Err(asset)
            } else {
                Ok(program)
            },
            library,
            asset,
            license: next()?,
            purpose: next()?,
        })
    })
}

/// Busca una app por su nombre o por el de su programa.
pub fn find(name: &str) -> Option<App> {
    let same = |other: &str| other.eq_ignore_ascii_case(name);
    apps().find(|app| same(app.id)).or_else(|| {
        apps().find(|app| {
            let program = app.program.unwrap_or_default();
            same(program) || same(program.trim_end_matches(".exe"))
        })
    })
}

/// De los archivos publicados, el que sirve para mi-os: Windows de 64 bits, en un
/// `.zip`, en un `.7z` o como programa suelto, que no sea un instalador. Un `.tar.gz` hay que
/// pedirlo: casi siempre es lo de otro sistema.
pub fn choose<'a>(app: &App, names: impl Iterator<Item = &'a str>) -> Option<usize> {
    const WRONG: [&str; 9] = [
        "aarch64",
        "arm64",
        "i686",
        "i586",
        "setup",
        "installer",
        "darwin",
        "linux",
        "symbols",
    ];
    if app.is_source() {
        let wanted = app.asset.rsplit('/').next();
        return names
            .enumerate()
            .find_map(|(at, name)| (Some(name) == wanted).then_some(at));
    }
    let hint = app.asset.to_ascii_lowercase();
    let mut candidates: Vec<(u32, usize, usize)> = names
        .enumerate()
        .filter_map(|(index, name)| {
            let name: String = name.to_ascii_lowercase();
            let seven = name.ends_with(".7z");
            let tar = name.ends_with(".tar.gz") && hint.ends_with(".tar.gz");
            let packed = seven || tar || name.ends_with(".zip") || name.ends_with(".exe");
            let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
            let fits = match hint.is_empty() {
                true => has(&["windows", "win64", "-win-"]) && has(&["x86_64", "x64", "win64"]),
                false => hint.split_whitespace().all(|part| name.contains(part)),
            };
            if !packed || !fits || has(&WRONG) {
                return None;
            }
            // Las de MSVC suelen llevar dentro la biblioteca de C, y piden menos DLL.
            // Y abrir un `.7z` cuesta mucha más memoria.
            let order = seven as u32 * 2 + !name.contains("msvc") as u32;
            Some((order, name.len(), index))
        })
        .collect();
    candidates.sort_unstable();
    candidates.first().map(|&(.., index)| index)
}
