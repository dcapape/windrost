//! Copiar, mover, renombrar y borrar archivos y carpetas (`SHFileOperationW`), con las
//! preguntas que haga falta hacer, y crear carpetas.

use crate::items::Found;
use crate::lazy::lazy;
use crate::paths;
use crate::text::*;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CopyFileW(from: *const u16, to: *const u16, keep_existing: i32) -> i32;
    fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn FindClose(search: u64) -> i32;
    fn FindFirstFileW(path: *const u16, target: *mut Found) -> u64;
    fn FindNextFileW(search: u64, target: *mut Found) -> i32;
    fn GetFileAttributesW(path: *const u16) -> u32;
    fn GetFullPathNameW(path: *const u16, size: u32, target: *mut u16, name: *mut *mut u16) -> u32;
    fn GetLastError() -> u32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn RemoveDirectoryW(path: *const u16) -> i32;
    fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
}

lazy! { c"user32.dll":
    fn MessageBoxW(window: u64, text: *const u16, title: *const u16, kind: u32) -> i32;
}

comun::numbered! {
    SHCreateDirectory: SHCreateDirectory = 165;
}

const READ_ONLY: u32 = 1;
const DIRECTORY: u32 = 0x10;
const NORMAL: u32 = 0x80;
/// Un enlace: se borra él, no lo que hay al otro lado.
const REPARSE: u32 = 0x400;

const FILE_NOT_FOUND: u32 = 2;
const PATH_NOT_FOUND: u32 = 3;
const NOT_SAME_DEVICE: u32 = 17;
const NO_MORE_FILES: u32 = 18;
const INVALID_PARAMETER: u32 = 87;
const BAD_PATH: u32 = 161;
const ALREADY_EXISTS: u32 = 183;
const CANCELLED: u32 = 1223;

// Los propios de esta función, que están documentados con ella.
const SAME_FILE: u32 = 0x71;
const MANY_TO_ONE: u32 = 0x72;
const DIFFERENT_FOLDER: u32 = 0x73;
const ROOT: u32 = 0x74;
const INSIDE_ITSELF: u32 = 0x76;
const INVALID_FILES: u32 = 0x7C;
const TARGET_IS_FILE: u32 = 0x7E;
const TARGET_IS_FOLDER: u32 = 0x80;

/// `SHFILEOPSTRUCTW`.
#[repr(C)]
pub struct FileOperation {
    window: u64,
    action: u32,
    from: *const u16,
    to: *const u16,
    flags: u16,
    aborted: i32,
    mappings: u64,
    title: *const u16,
}

type Done<T = ()> = Result<T, u32>;

fn last_error() -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { GetLastError() }
}

fn check(result: i32) -> Done {
    if result != 0 {
        Ok(())
    } else {
        Err(last_error())
    }
}

fn attributes(path: &[u16]) -> Option<u32> {
    // SAFETY: el texto acaba en nulo.
    let found = unsafe { GetFileAttributesW(terminated(path).as_ptr()) };
    (found != u32::MAX).then_some(found)
}

fn is_folder(path: &[u16]) -> bool {
    attributes(path).is_some_and(|found| found & DIRECTORY != 0)
}

fn is_root(path: &[u16]) -> bool {
    matches!(path, [_, COLON] | [_, COLON, BACKSLASH])
}

fn within(folder: &[u16], name: &[u16]) -> Vec<u16> {
    let separator: &[u16] = match folder.last() {
        Some(&BACKSLASH) => &[],
        _ => &[BACKSLASH],
    };
    [folder, separator, name].concat()
}

/// La carpeta en la que está, y su nombre.
fn split(path: &[u16]) -> (&[u16], &[u16]) {
    match path.iter().rposition(|&c| c == BACKSLASH) {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => (&[], path),
    }
}

/// Ruta completa, sin barra al final.
fn full(path: &[u16]) -> Done<Vec<u16>> {
    let path = terminated(path);
    // SAFETY: se dice cuánto cabe.
    unsafe {
        let size = GetFullPathNameW(
            path.as_ptr(),
            0,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        );
        let mut result = alloc::vec![0; size as usize];
        let target = result.as_mut_ptr();
        let length = GetFullPathNameW(path.as_ptr(), size, target, core::ptr::null_mut());
        if length == 0 || length >= size {
            return Err(BAD_PATH);
        }
        result.truncate(length as usize);
        while result.last() == Some(&BACKSLASH) && !is_root(&result) {
            result.pop();
        }
        Ok(result)
    }
}

/// Rutas separadas por nulos y acabadas en dos.
unsafe fn list(mut start: *const u16) -> Vec<Vec<u16>> {
    let mut all = Vec::new();
    loop {
        let path = unsafe { units(start) };
        if path.is_empty() {
            return all;
        }
        all.push(path.to_vec());
        start = start.wrapping_add(path.len() + 1);
    }
}

/// Nombre y atributos de lo que coincide con un modelo.
fn search(pattern: &[u16]) -> Done<Vec<(Vec<u16>, u32)>> {
    let mut all = Vec::new();
    let mut found = Found::new();
    // SAFETY: el texto acaba en nulo y `found` tiene el tamaño de la estructura.
    unsafe {
        let search = FindFirstFileW(terminated(pattern).as_ptr(), &mut found);
        if search == u64::MAX {
            return match last_error() {
                FILE_NOT_FOUND => Ok(all),
                error => Err(error),
            };
        }
        loop {
            let name = found.name();
            if !matches!(name, [DOT] | [DOT, DOT]) {
                all.push((name.to_vec(), found.attributes));
            }
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        let error = last_error();
        FindClose(search);
        // Una lista a medias no vale: con ella se perderían archivos al mover.
        if error == NO_MORE_FILES {
            Ok(all)
        } else {
            Err(error)
        }
    }
}

fn children(folder: &[u16]) -> Done<Vec<(Vec<u16>, u32)>> {
    search(&within(folder, &[b'*' as u16]))
}

/// Crea una carpeta y las que le falten por encima.
fn create_folders(path: &[u16]) -> Done {
    if path.is_empty() || is_root(path) || is_folder(path) {
        return Ok(());
    }
    create_folders(split(path).0)?;
    // SAFETY: el texto acaba en nulo.
    check(unsafe { CreateDirectoryW(terminated(path).as_ptr(), 0) })
}

fn allow_changes(path: &[u16], found: u32) {
    if found & READ_ONLY != 0 {
        let rest = match found & !(READ_ONLY | DIRECTORY | REPARSE) {
            0 => NORMAL,
            rest => rest,
        };
        // SAFETY: el texto acaba en nulo. Si no se puede, fallará lo que venga después.
        unsafe { SetFileAttributesW(terminated(path).as_ptr(), rest) };
    }
}

/// Otro nombre que no esté ocupado, como los que pone el explorador.
fn free_name(path: &[u16]) -> Vec<u16> {
    let end = paths::extension_start(path);
    let (name, extension) = path.split_at(end);
    for number in 1u64.. {
        let suffix = match number {
            1 => String::from(" - copia"),
            _ => format!(" - copia ({number})"),
        };
        let other = [name, &wide(&suffix), extension].concat();
        if attributes(&other).is_none() {
            return other;
        }
    }
    unreachable!()
}

struct Operation<'a> {
    window: u64,
    title: &'a [u16],
    flags: u16,
    /// Se ha dejado algo sin hacer porque lo ha dicho el usuario.
    aborted: bool,
}

impl Operation<'_> {
    const RENAME: u16 = 8;
    const NO_QUESTIONS: u16 = 0x10;
    const FILES_ONLY: u16 = 0x80;
    const NO_ERRORS: u16 = 0x400;
    const WARN_IF_LOST: u16 = 0x4000;
    const MANY_TARGETS: u16 = 1;

    fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }

    fn message(&self, default_title: &str, text: &[u16], kind: u32) -> i32 {
        let title = match self.title {
            [] => &wide(default_title),
            title => title,
        };
        let (text, title) = (terminated(text), terminated(title));
        // SAFETY: los dos textos acaban en nulo.
        unsafe { MessageBoxW(self.window, text.as_ptr(), title.as_ptr(), kind) }
    }

    /// Pregunta antes de escribir encima. Falso si hay que dejarlo como está.
    fn may_replace(&mut self, path: &[u16]) -> Done<bool> {
        const YES_NO_CANCEL: u32 = 3;
        const WARNING: u32 = 0x30;
        const YES: i32 = 6;
        const NO: i32 = 7;
        if self.has(Self::NO_QUESTIONS) {
            return Ok(true);
        }
        let name = split(path).1;
        let text = [
            &wide("Ya hay un archivo «")[..],
            name,
            &wide("» en el destino. ¿Quiere reemplazarlo?"),
        ];
        match self.message(
            "Reemplazar archivos",
            &text.concat(),
            YES_NO_CANCEL | WARNING,
        ) {
            YES => Ok(true),
            answer => {
                self.aborted = true;
                if answer == NO {
                    Ok(false)
                } else {
                    Err(CANCELLED)
                }
            }
        }
    }

    /// Copia o mueve una cosa. `target` es su nombre definitivo. Falso si se ha dejado
    /// algo donde estaba.
    fn transfer(&mut self, source: &[u16], target: &[u16], keep_source: bool) -> Done<bool> {
        let Some(found) = attributes(source) else {
            return Err(FILE_NOT_FOUND);
        };
        let existing = attributes(target);
        let (from, to) = (terminated(source), terminated(target));
        if !keep_source && existing.is_none() {
            // SAFETY: los dos textos acaban en nulo.
            match check(unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) }) {
                Err(NOT_SAME_DEVICE) => {}
                result => return result.map(|()| true),
            }
        }
        let folder = found & DIRECTORY != 0;
        match existing {
            Some(existing) if folder && existing & DIRECTORY == 0 => return Err(TARGET_IS_FILE),
            Some(existing) if !folder && existing & DIRECTORY != 0 => return Err(TARGET_IS_FOLDER),
            Some(existing) if !folder => {
                if !self.may_replace(target)? {
                    return Ok(false);
                }
                allow_changes(target, existing);
            }
            _ => {}
        }
        if !folder {
            // SAFETY: los dos textos acaban en nulo.
            check(unsafe { CopyFileW(from.as_ptr(), to.as_ptr(), 0) })?;
            if !keep_source {
                remove(source, found)?;
            }
            return Ok(true);
        }
        // Se mira antes de crear nada, para no copiar lo que se va creando.
        let inside = children(source)?;
        if existing.is_none() {
            // SAFETY: el texto acaba en nulo.
            check(unsafe { CreateDirectoryW(to.as_ptr(), 0) })?;
        }
        let mut whole = true;
        for (name, _) in inside {
            let (source, target) = (within(source, &name), within(target, &name));
            whole &= self.transfer(&source, &target, keep_source)?;
        }
        if !keep_source && whole {
            allow_changes(source, found);
            // SAFETY: el texto acaba en nulo. Solo borra la carpeta si está vacía.
            check(unsafe { RemoveDirectoryW(from.as_ptr()) })?;
        }
        Ok(whole)
    }

    /// Mira que se pueda, busca otro nombre si hace falta y lo hace.
    fn put(&mut self, source: &[u16], mut target: Vec<u16>, keep_source: bool) -> Done {
        if attributes(source).is_none() {
            return Err(FILE_NOT_FOUND);
        }
        if is_root(source) {
            return Err(ROOT);
        }
        if self.has(Self::RENAME) && attributes(&target).is_some() {
            target = free_name(&target);
        }
        if same(source, &target) {
            // Cambiar solo las mayúsculas del nombre sí es hacer algo.
            if keep_source || source == target {
                return Err(SAME_FILE);
            }
            let (from, to) = (terminated(source), terminated(&target));
            // SAFETY: los dos textos acaban en nulo.
            return check(unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) });
        }
        let itself = within(source, &[]);
        if target
            .get(..itself.len())
            .is_some_and(|start| same(start, &itself))
        {
            return Err(INSIDE_ITSELF);
        }
        create_folders(split(&target).0)?;
        self.transfer(source, &target, keep_source).map(|_| ())
    }

    /// Lo que dice el programa, con los modelos cambiados por lo que hay. Dice también si
    /// había alguno.
    fn sources(&self, from: &[Vec<u16>]) -> Done<(Vec<Vec<u16>>, bool)> {
        let (mut all, mut patterns) = (Vec::new(), false);
        for path in from {
            let path = full(path)?;
            let (folder, name) = split(&path);
            let is_wild = |&c: &u16| c == b'*' as u16 || c == b'?' as u16;
            if !name.iter().any(is_wild) {
                all.push(path);
                continue;
            }
            patterns = true;
            for (name, found) in search(&path)? {
                if found & DIRECTORY == 0 || !self.has(Self::FILES_ONLY) {
                    all.push(within(folder, &name));
                }
            }
        }
        Ok((all, patterns))
    }

    fn copy_or_move(&mut self, from: &[Vec<u16>], to: &[Vec<u16>], keep_source: bool) -> Done {
        let (sources, patterns) = self.sources(from)?;
        if self.has(Self::MANY_TARGETS) && !patterns && to.len() == sources.len() {
            for (source, target) in sources.iter().zip(to) {
                self.put(source, full(target)?, keep_source)?;
            }
            return Ok(());
        }
        let [target, ..] = to else {
            return Err(INVALID_FILES);
        };
        let target = full(target)?;
        let into = patterns || sources.len() > 1 || is_folder(&target);
        for source in &sources {
            let target = match into {
                true => within(&target, split(source).1),
                false => target.clone(),
            };
            self.put(source, target, keep_source)?;
        }
        Ok(())
    }

    fn rename(&mut self, from: &[Vec<u16>], to: &[Vec<u16>]) -> Done {
        let (sources, _) = self.sources(from)?;
        let ([source], [target, ..]) = (&sources[..], to) else {
            return Err(MANY_TO_ONE);
        };
        let target = full(target)?;
        if attributes(source).is_some() && !same(split(source).0, split(&target).0) {
            return Err(DIFFERENT_FOLDER);
        }
        self.put(source, target, false)
    }

    fn delete(&mut self, from: &[Vec<u16>]) -> Done {
        const YES_NO: u32 = 4;
        const WARNING: u32 = 0x30;
        const YES: i32 = 6;
        let (sources, _) = self.sources(from)?;
        if sources.iter().any(|path| is_root(path)) {
            return Err(ROOT);
        }
        if !sources.iter().all(|path| attributes(path).is_some()) {
            return Err(FILE_NOT_FOUND);
        }
        // No hay papelera, así que no se puede deshacer aunque lo pida el programa.
        let ask = !self.has(Self::NO_QUESTIONS) || self.has(Self::WARN_IF_LOST);
        if ask && !sources.is_empty() {
            let what = match &sources[..] {
                [one] => [&wide("«")[..], split(one).1, &wide("»")].concat(),
                many => wide(&format!("estos {} elementos", many.len())),
            };
            let text = [
                &wide("¿Quiere eliminar definitivamente ")[..],
                &what,
                &wide("?"),
            ];
            if self.message("Eliminar", &text.concat(), YES_NO | WARNING) != YES {
                self.aborted = true;
                return Err(CANCELLED);
            }
        }
        for path in &sources {
            // Puede haberse ido ya con una carpeta de las anteriores.
            if let Some(found) = attributes(path) {
                remove(path, found)?;
            }
        }
        Ok(())
    }
}

fn remove(path: &[u16], found: u32) -> Done {
    allow_changes(path, found);
    let name = terminated(path);
    if found & DIRECTORY == 0 {
        // SAFETY: el texto acaba en nulo.
        return check(unsafe { DeleteFileW(name.as_ptr()) });
    }
    if found & REPARSE == 0 {
        for (name, found) in children(path)? {
            remove(&within(path, &name), found)?;
        }
    }
    // SAFETY: el texto acaba en nulo.
    check(unsafe { RemoveDirectoryW(name.as_ptr()) })
}

fn explain(error: u32) -> String {
    let reason = match error {
        FILE_NOT_FOUND | PATH_NOT_FOUND => "No se encuentra el archivo o la carpeta.",
        5 => "Acceso denegado.",
        32 => "Otro programa está usando el archivo.",
        112 => "No hay sitio en el disco.",
        SAME_FILE => "El origen y el destino son el mismo.",
        INSIDE_ITSELF => "El destino está dentro de la carpeta de origen.",
        TARGET_IS_FILE => "En el destino hay un archivo con el nombre de la carpeta.",
        TARGET_IS_FOLDER => "En el destino hay una carpeta con el nombre del archivo.",
        _ => return format!("No se ha podido terminar la operación (error {error})."),
    };
    String::from(reason)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHFileOperationW(request: *mut FileOperation) -> i32 {
    const MOVE: u32 = 1;
    const COPY: u32 = 2;
    const DELETE: u32 = 3;
    const RENAME: u32 = 4;
    const OK_ERROR: u32 = 0x10;
    if request.is_null() {
        return INVALID_PARAMETER as i32;
    }
    let request = unsafe { &mut *request };
    request.aborted = 0;
    request.mappings = 0;
    let (from, to) = unsafe {
        let to = match request.action {
            DELETE => Vec::new(),
            _ if request.to.is_null() => Vec::new(),
            _ => list(request.to),
        };
        match request.from.is_null() {
            true => (Vec::new(), to),
            false => (list(request.from), to),
        }
    };
    let mut operation = Operation {
        window: request.window,
        title: unsafe { units(request.title) },
        flags: request.flags,
        aborted: false,
    };
    let result = match request.action {
        MOVE..=RENAME if from.is_empty() => Err(INVALID_FILES),
        MOVE => operation.copy_or_move(&from, &to, false),
        COPY => operation.copy_or_move(&from, &to, true),
        DELETE => operation.delete(&from),
        RENAME => operation.rename(&from, &to),
        _ => return INVALID_PARAMETER as i32,
    };
    request.aborted = operation.aborted as i32;
    match result {
        Ok(()) => 0,
        Err(error) => {
            if error != CANCELLED && !operation.has(Operation::NO_ERRORS) {
                operation.message("Error", &wide(&explain(error)), OK_ERROR);
            }
            error as i32
        }
    }
}

/// Crea también las carpetas que falten por encima. Devuelve el error, no un sí o no.
unsafe extern "system" fn SHCreateDirectory(_window: u64, path: *const u16) -> i32 {
    let path = unsafe { units(path) };
    if !matches!(path, [_, COLON, BACKSLASH, ..] | [BACKSLASH, BACKSLASH, ..]) {
        return BAD_PATH as i32;
    }
    let path = match full(path) {
        Ok(path) => path,
        Err(error) => return error as i32,
    };
    if attributes(&path).is_some() {
        return ALREADY_EXISTS as i32;
    }
    let mut above = split(&path).0;
    while !above.is_empty() && attributes(above).is_none() {
        above = split(above).0;
    }
    if !is_root(above) && attributes(above).is_some() && !is_folder(above) {
        return PATH_NOT_FOUND as i32;
    }
    match create_folders(&path) {
        Ok(()) => 0,
        Err(error) => error as i32,
    }
}
