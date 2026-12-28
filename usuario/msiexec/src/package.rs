//! The package: its tables and the files it carries inside.

use crate::{BAD_PACKAGE, NO_PACKAGE, Result, Stop};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub struct Package {
    inner: msi::Package<Ahead>,
    /// Where it is, in case it comes with loose files.
    pub path: PathBuf,
}

pub struct Row(msi::Row);

impl Row {
    /// Empty if it has nothing, or if the table does not have that column.
    pub fn text(&self, column: &str) -> &str {
        match self.0.has_column(column) {
            true => self.0[column].as_str().unwrap_or(""),
            false => "",
        }
    }

    pub fn number(&self, column: &str) -> Option<i32> {
        self.0.has_column(column).then(|| self.0[column].as_int())?
    }
}

/// The long name of the two that are written together, `NOMBRE~1.TXT|nombre largo.txt`.
pub fn long_name(names: &str) -> &str {
    names.rsplit('|').next().unwrap_or(names)
}

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        let failed = |code, error: &dyn std::fmt::Display| Stop {
            code,
            text: format!("No se puede abrir «{}»: {error}", path.display()),
        };
        let path = std::path::absolute(path).map_err(|error| failed(NO_PACKAGE, &error))?;
        let file = File::open(&path).map_err(|error| failed(NO_PACKAGE, &error))?;
        let inner =
            msi::Package::open(Ahead::new(file)).map_err(|error| failed(BAD_PACKAGE, &error))?;
        Ok(Self { inner, path })
    }

    /// The rows of a table. None if the package does not have it.
    pub fn rows(&mut self, table: &str) -> Result<Vec<Row>> {
        if !self.inner.has_table(table) {
            return Ok(Vec::new());
        }
        let rows = self.inner.select_rows(msi::Select::table(table));
        let rows = rows.map_err(|error| Stop {
            code: BAD_PACKAGE,
            text: format!("La tabla {table} del paquete está dañada: {error}"),
        })?;
        Ok(rows.map(Row).collect())
    }

    pub fn has(&self, table: &str) -> bool {
        self.inner.has_table(table)
    }

    pub fn stream(&mut self, name: &str) -> std::io::Result<impl Read + Seek> {
        self.inner.read_stream(name)
    }

    /// Which processor it is for: `x64`, `Intel`, `Arm64`…
    pub fn processor(&self) -> &str {
        self.inner.summary_info().arch().unwrap_or("Intel")
    }
}

/// Reads ahead. The format library asks for sectors one at a time, which can be 512 bytes, and they
/// are almost always consecutive.
struct Ahead {
    file: File,
    data: Vec<u8>,
    /// Where the contents of `data` start.
    start: u64,
    at: u64,
}

impl Ahead {
    const SIZE: usize = 1 << 20;
    /// The first read at a new position, in case only that is wanted.
    const FIRST: usize = 1 << 14;

    fn new(file: File) -> Self {
        Self {
            file,
            data: Vec::new(),
            start: 0,
            at: 0,
        }
    }
}

impl Read for Ahead {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let end = self.start + self.data.len() as u64;
        if !(self.start..end).contains(&self.at) {
            let follows = self.at == end;
            self.data
                .resize(if follows { Self::SIZE } else { Self::FIRST }, 0);
            self.start = self.at;
            let read = self
                .file
                .seek(SeekFrom::Start(self.at))
                .and_then(|_| self.file.read(&mut self.data));
            self.data.truncate(*read.as_ref().unwrap_or(&0));
            read?;
        }
        let count = (&self.data[(self.at - self.start) as usize..]).read(buffer)?;
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for Ahead {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.file.metadata()?.len().checked_add_signed(by),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
