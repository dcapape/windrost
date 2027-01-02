//! The package: its tables and the files it carries inside.

use crate::database::{Cell, Column, Database, Form, Source, Storage};
use crate::summary::id;
use crate::{Result, Stop, error, transform};
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Package {
    pub database: Database,
    /// Where it is, in case it comes with loose files.
    pub path: PathBuf,
}

pub struct Row {
    columns: Arc<Vec<Column>>,
    cells: Vec<Cell>,
}

impl Row {
    fn cell(&self, column: &str) -> Option<&Cell> {
        let at = self.columns.iter().position(|one| one.name == column)?;
        self.cells.get(at)
    }

    /// Empty if it has nothing, or if the table does not have that column.
    pub fn text(&self, column: &str) -> &str {
        self.cell(column).and_then(Cell::as_text).unwrap_or("")
    }

    pub fn number(&self, column: &str) -> Option<i32> {
        match self.cell(column)? {
            Cell::Int(number) => Some(*number),
            _ => None,
        }
    }
}

/// The long name of the two that are written together, `NOMBRE~1.TXT|nombre largo.txt`.
pub fn long_name(names: &str) -> &str {
    names.rsplit('|').next().unwrap_or(names)
}

/// Whether a name matches one that may contain `*` and `?`. They are already in lowercase.
pub fn matches(pattern: &[char], name: &[char]) -> bool {
    match (pattern, name) {
        ([], []) => true,
        (['*', rest @ ..], _) => (0..=name.len()).any(|at| matches(rest, &name[at..])),
        (['?', rest @ ..], [_, after @ ..]) => matches(rest, after),
        ([a, rest @ ..], [b, after @ ..]) => a == b && matches(rest, after),
        _ => false,
    }
}

/// A file of the package, read where it is.
pub enum Stream {
    Kept(crate::database::Stream),
    Memory(Cursor<Vec<u8>>),
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Kept(stream) => stream.read(buffer),
            Self::Memory(data) => data.read(buffer),
        }
    }
}

impl Seek for Stream {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match self {
            Self::Kept(stream) => stream.seek(to),
            Self::Memory(data) => data.seek(to),
        }
    }
}

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        let failed = |code, error: &dyn std::fmt::Display| Stop {
            code,
            text: format!("No se puede abrir «{}»: {error}", path.display()),
        };
        let path = std::path::absolute(path)
            .map_err(|error| failed(error::PACKAGE_OPEN_FAILED, &error))?;
        // One that is not there is another thing than one that is damaged.
        std::fs::File::open(&path).map_err(|error| failed(error::PACKAGE_OPEN_FAILED, &error))?;
        let database =
            Database::open(&path).map_err(|error| failed(error::PACKAGE_INVALID, &error))?;
        if database.form != Form::Installer {
            return Err(failed(error::PACKAGE_INVALID, &"no es un paquete"));
        }
        Ok(Self { database, path })
    }

    /// The rows of a table. None if the package does not have it.
    pub fn rows(&mut self, table: &str) -> Result<Vec<Row>> {
        let Some(table) = self.database.tables.get(table) else {
            return Ok(Vec::new());
        };
        let columns = Arc::new(table.columns.clone());
        let row = |row: &crate::database::Row| Row {
            columns: columns.clone(),
            cells: row.cells.clone(),
        };
        Ok(table.rows.iter().map(row).collect())
    }

    pub fn has(&self, table: &str) -> bool {
        self.database.tables.contains_key(table)
    }

    pub fn stream(&mut self, name: &str) -> io::Result<Stream> {
        match self.database.stream(name) {
            Some(Source::Kept(container, path)) => Ok(Stream::Kept(container.stream(&path)?)),
            Some(Source::Memory(data)) => Ok(Stream::Memory(Cursor::new(data.to_vec()))),
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }

    /// Which processor it is for: `x64`, `Intel`, `Arm64`…
    pub fn processor(&self) -> &str {
        let template = self.database.summary.text(id::TEMPLATE);
        match template.split([';', ',']).next() {
            Some("") | None => "Intel",
            Some(processor) => processor,
        }
    }

    pub fn property(&self, name: &str) -> &str {
        let find = || {
            let table = self.database.tables.get("Property")?;
            let at = table.position(table.find(&[Cell::text(name)])?)?;
            table.rows[at].cells.get(1)?.as_text()
        };
        find().unwrap_or("")
    }

    /// One of the files given with `TRANSFORMS`. Those with `:` in front are in the package.
    pub fn transform(&mut self, name: &str) -> Result {
        let failed = |code| Stop {
            code,
            text: format!("No se puede aplicar la transformación «{name}»."),
        };
        let inner = name.strip_prefix(':');
        let storage: Storage = match inner {
            Some(inner) => {
                let found = self.database.storages.get(inner);
                found.cloned().ok_or(failed(error::INSTALL_TRANSFORM))?
            }
            None => {
                let (path, _) = (Path::new(name), ());
                let beside = self.path.parent().unwrap_or(Path::new("")).join(path);
                let path = if path.is_file() { path } else { &beside };
                let (summary, storage) =
                    transform::open(path).map_err(|_| failed(error::INSTALL_TRANSFORM))?;
                if !transform::is_for(&self.database, &summary) {
                    return Err(failed(error::INSTALL_TRANSFORM));
                }
                storage
            }
        };
        transform::apply(&mut self.database, &storage, transform::forgive::ALL)
            .map_err(|_| failed(error::INSTALL_TRANSFORM))
    }

    /// Applies what a patch has for this package, if it is for it. Gives the patch back open: its
    /// files are in it.
    pub fn patch(&mut self, path: &Path) -> Result<Database> {
        let failed = |code| Stop {
            code,
            text: format!("No se puede aplicar el parche «{}».", path.display()),
        };
        let patch = Database::open(path).map_err(|error| match error.kind() {
            io::ErrorKind::InvalidData => failed(error::PATCH_INVALID),
            _ => failed(error::PATCH_OPEN_FAILED),
        })?;
        if patch.form != Form::Patch {
            return Err(failed(error::PATCH_INVALID));
        }
        let code = self.property("ProductCode").to_string();
        let mut targets = patch.summary.text(id::TEMPLATE).split(';');
        if !targets.any(|one| one.eq_ignore_ascii_case(&code)) {
            return Err(failed(error::PATCH_TARGET));
        }
        // They go in pairs: what it changes, and what it notes down about the patch itself (`#`).
        let (mut applied, mut fits, mut is_any) = (self.database.clone(), false, false);
        for name in patch.summary.text(id::LAST_AUTHOR).split(';') {
            let name = name.trim_start_matches(':');
            let storage = patch.storages.get(name);
            let storage = storage.ok_or(failed(error::PATCH_INVALID))?;
            if name.starts_with('#') {
                if !fits {
                    continue;
                }
            } else {
                let summary = storage.summary();
                fits = summary.is_none_or(|one| transform::is_for(&applied, &one));
                if !fits {
                    continue;
                }
            }
            transform::apply(&mut applied, storage, transform::forgive::ALL)
                .map_err(|_| failed(error::PATCH_INVALID))?;
            self.database = applied.clone();
            self.database.is_changed = true;
            is_any = true;
        }
        if !is_any {
            return Err(failed(error::PATCH_TARGET));
        }
        Ok(patch)
    }
}
