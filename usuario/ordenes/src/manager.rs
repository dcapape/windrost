//! How to talk to `services.exe`, which has the services and the scheduled tasks. The requests are
//! those of `comun::service`: `services.exe` reads them with this same thing.

use comun::keeper;
use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Write};
use std::thread::sleep;
use std::time::Duration;

/// A Win32 error.
pub type Answer<T = ()> = Result<T, u32>;

const INVALID_DATA: u32 = 13;

/// Pieces one after another, each one with its size.
#[derive(Clone, Default)]
pub struct Parts(pub Vec<u8>);

impl Parts {
    pub fn put(mut self, part: &[u8]) -> Self {
        self.0.extend((part.len() as u32).to_le_bytes());
        self.0.extend(part);
        self
    }

    pub fn number(self, number: impl Into<u64>) -> Self {
        self.put(&number.into().to_le_bytes())
    }

    pub fn text(self, text: &str) -> Self {
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        self.put(&bytes)
    }

    /// Several texts, each one with its null.
    pub fn list(self, texts: &[String]) -> Self {
        let whole: String = texts.iter().flat_map(|text| [text, "\0"]).collect();
        self.text(&whole)
    }
}

/// The other way round. It fails if it is not what was expected.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self) -> Answer<&'a [u8]> {
        let (size, rest) = self.0.split_first_chunk::<4>().ok_or(INVALID_DATA)?;
        let size = u32::from_le_bytes(*size) as usize;
        let (part, rest) = rest.split_at_checked(size).ok_or(INVALID_DATA)?;
        self.0 = rest;
        Ok(part)
    }

    pub fn number(&mut self) -> Answer<u64> {
        let bytes = self.take()?.try_into().map_err(|_| INVALID_DATA)?;
        Ok(u64::from_le_bytes(bytes))
    }

    pub fn small(&mut self) -> Answer<u32> {
        self.number()?.try_into().map_err(|_| INVALID_DATA)
    }

    pub fn text(&mut self) -> Answer<String> {
        let units = self.take()?.as_chunks().0.iter();
        let units: Vec<u16> = units.map(|pair| u16::from_le_bytes(*pair)).collect();
        Ok(String::from_utf16_lossy(&units))
    }

    pub fn list(&mut self) -> Answer<Vec<String>> {
        let whole = self.text()?;
        let texts = whole.split('\0').filter(|text| !text.is_empty());
        Ok(texts.map(str::to_owned).collect())
    }

    /// Something that may be missing: a one or a zero in front of it.
    pub fn optional<T>(&mut self, read: impl FnOnce(&mut Self) -> Answer<T>) -> Answer<Option<T>> {
        match self.number()? {
            0 => Ok(None),
            _ => read(self).map(Some),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The first time, the kernel opens `services.exe` when its pipe is looked for.
fn connect() -> Result<File, Error> {
    const PIPE_BUSY: i32 = 231;
    const TRIES: u32 = 6000;
    let path = format!(r"\\.\pipe\{}", keeper::MANAGER);
    let mut tries = 0;
    loop {
        match OpenOptions::new().read(true).write(true).open(&path) {
            Err(error)
                if tries < TRIES
                    && (error.kind() == ErrorKind::NotFound
                        || error.raw_os_error() == Some(PIPE_BUSY)) =>
            {
                tries += 1;
                sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

/// What it answers to an operation.
pub fn ask(what: u64, parts: Parts) -> Answer<Vec<u8>> {
    let talk = || -> Result<Vec<u8>, Error> {
        let mut pipe = connect()?;
        let body = [Parts::default().number(what).0, parts.0.clone()].concat();
        pipe.write_all(&[&(body.len() as u32).to_le_bytes()[..], &body].concat())?;
        let mut size = [0; 4];
        pipe.read_exact(&mut size)?;
        let mut answer = vec![0; u32::from_le_bytes(size) as usize];
        pipe.read_exact(&mut answer)?;
        Ok(answer)
    };
    const BROKEN_PIPE: u32 = 109;
    let answer =
        talk().map_err(|error| error.raw_os_error().map_or(BROKEN_PIPE, |code| code as u32))?;
    let mut answer = Reader(&answer);
    match answer.small()? {
        0 => Ok(answer.0.to_vec()),
        error => Err(error),
    }
}
