//! Lo que se sabe de cada cosa de una carpeta, por columnas. Es lo que enseña la vista de
//! detalles y lo que cuenta `IShellFolder2`.

use crate::bin;
use crate::info;
use crate::items::{Found, find};
use crate::logical::StrCmpLogicalW;
use crate::text::*;
use crate::wininet::dates::SystemTime;
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;

/// Las columnas, por su número. En el equipo, la cuarta es lo que queda libre.
pub const NAME: usize = 0;
pub const SIZE: usize = 1;
pub const KIND: usize = 2;
pub const TIME: usize = 3;
/// Solo en la papelera: de qué carpeta era cada cosa.
pub const ORIGIN: usize = 4;
pub const COUNT: usize = 5;

/// Dónde están las columnas.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Folder,
    Computer,
    Bin,
}

const DIRECTORY: u32 = 0x10;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToLocalFileTime(time: *const u64, local: *mut u64) -> i32;
    fn FileTimeToSystemTime(time: *const u64, parts: *mut SystemTime) -> i32;
    fn GetDiskFreeSpaceExW(
        path: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
}

/// Cómo se titula cada columna, sus letras de ancho y si va a la derecha.
pub fn header(kind: Kind, column: usize) -> Option<(&'static str, i32, bool)> {
    Some(match (column, kind) {
        (NAME, _) => ("Nombre", 32, false),
        (SIZE, Kind::Computer) => ("Tamaño total", 14, true),
        (SIZE, _) => ("Tamaño", 12, true),
        (KIND, _) => ("Tipo", 20, false),
        (TIME, Kind::Folder) => ("Fecha de modificación", 22, false),
        (TIME, Kind::Computer) => ("Espacio disponible", 18, true),
        (TIME, Kind::Bin) => ("Fecha de eliminación", 22, false),
        (ORIGIN, Kind::Bin) => ("Ubicación original", 40, false),
        _ => return None,
    })
}

#[derive(Clone)]
pub struct Facts {
    pub attributes: u32,
    pub size: u64,
    /// La fecha, o lo que queda libre en una unidad. En la papelera, cuándo se borró.
    pub time: u64,
    is_drive: bool,
    /// Dónde estaba lo de la papelera.
    pub origin: Option<Vec<u16>>,
}

impl Facts {
    pub fn new(found: &Found) -> Self {
        Self {
            attributes: found.attributes,
            size: (found.size[0] as u64) << 32 | found.size[1] as u64,
            time: (found.times[5] as u64) << 32 | found.times[4] as u64,
            is_drive: false,
            origin: None,
        }
    }

    /// Lo que se sabe de una ruta, si existe.
    pub fn of(path: &[u16]) -> Option<Self> {
        if !matches!(path, [_, COLON] | [_, COLON, BACKSLASH]) {
            let facts = Self::new(&find(path)?);
            return Some(match bin::about(path) {
                Some(deleted) => Self {
                    size: deleted.size,
                    time: deleted.time,
                    origin: Some(deleted.folder()),
                    ..facts
                },
                None => facts,
            });
        }
        let (mut size, mut free) = (0, 0);
        // SAFETY: el texto acaba en nulo. Una unidad vacía deja los ceros.
        unsafe {
            let path = terminated(path);
            GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut size, core::ptr::null_mut());
        }
        Some(Self {
            attributes: DIRECTORY,
            size,
            time: free,
            is_drive: true,
            origin: None,
        })
    }

    pub fn is_folder(&self) -> bool {
        self.attributes & DIRECTORY != 0
    }

    pub fn is_drive(&self) -> bool {
        self.is_drive
    }

    /// Lo que se lee en una columna que no es la del nombre.
    pub fn text(&self, path: &[u16], column: usize) -> Vec<u16> {
        match column {
            KIND => info::kind_name(path, self.attributes),
            SIZE if self.is_drive => gigabytes(self.size),
            TIME if self.is_drive => gigabytes(self.time),
            // De una carpeta borrada se apuntó lo que ocupaba.
            SIZE if !self.is_folder() || self.origin.is_some() => kilobytes(self.size),
            TIME if self.time != 0 => date(self.time),
            ORIGIN => self.origin.clone().unwrap_or_default(),
            _ => Vec::new(),
        }
    }
}

pub fn by_name(a: &[u16], b: &[u16]) -> Ordering {
    let (a, b) = (terminated(a), terminated(b));
    // SAFETY: los textos acaban en nulo.
    unsafe { StrCmpLogicalW(a.as_ptr(), b.as_ptr()) }.cmp(&0)
}

/// Cuál va antes en una columna, sin mirar cuáles son carpetas. Si da igual, por el nombre.
pub fn compare(a: (&[u16], &Facts), b: (&[u16], &Facts), column: usize) -> Ordering {
    let order = match column {
        SIZE => a.1.size.cmp(&b.1.size),
        TIME => a.1.time.cmp(&b.1.time),
        KIND | ORIGIN => by_name(&a.1.text(a.0, column), &b.1.text(b.0, column)),
        _ => Ordering::Equal,
    };
    order.then_with(|| by_name(a.0, b.0))
}

/// Una fecha del disco, en la hora de aquí.
pub fn local(time: u64) -> SystemTime {
    let (mut local, mut parts) = (0, SystemTime::default());
    // SAFETY: los punteros son válidos.
    unsafe {
        FileTimeToLocalFileTime(&time, &mut local);
        FileTimeToSystemTime(&local, &mut parts);
    }
    parts
}

pub fn date(time: u64) -> Vec<u16> {
    let SystemTime {
        year,
        month,
        day,
        hour,
        minute,
        ..
    } = local(time);
    wide(&alloc::format!(
        "{day:02}/{month:02}/{year} {hour}:{minute:02}"
    ))
}

/// Un número con puntos cada tres cifras.
fn grouped(number: u64) -> String {
    let digits = alloc::format!("{number}");
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text
}

/// Hacia arriba, como los cuenta el explorador.
fn kilobytes(bytes: u64) -> Vec<u16> {
    wide(&(grouped(bytes.div_ceil(1024)) + " KB"))
}

/// Lo que ocupa algo, en lo que se lea mejor.
pub fn size(bytes: u64) -> Vec<u16> {
    match bytes {
        0..1024 => wide(&alloc::format!("{bytes} bytes")),
        1024..0x10_0000 => kilobytes(bytes),
        _ => gigabytes(bytes),
    }
}

fn gigabytes(bytes: u64) -> Vec<u16> {
    const MEGABYTE: u64 = 1 << 20;
    let megabytes = bytes / MEGABYTE;
    if megabytes < 1024 {
        return wide(&(grouped(megabytes) + " MB"));
    }
    let tenths = megabytes * 10 / 1024;
    let text = match tenths < 1000 {
        true => alloc::format!("{},{} GB", tenths / 10, tenths % 10),
        false => grouped(tenths / 10) + " GB",
    };
    wide(&text)
}
