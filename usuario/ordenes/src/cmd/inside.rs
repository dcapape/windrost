//! Las órdenes que hace el propio `cmd`: las que cambian algo suyo, como `cd` o `set`, y las
//! que comparte con `ordenes.exe`.

use crate::batch::Batch;
use crate::expand::{current_folder, date, time, unquoted};
use crate::parse::{self, Node, is_separator};
use crate::{Shell, arithmetic, complain, launch, put, split_name};
use ordenes::words::variable;
use ordenes::{folders, report, say};
use std::io::{self, Read, Write};
use std::path::Path;
use std::{env, ptr};

const BAD_SYNTAX: &str = "La sintaxis del comando no es correcta.";
const NO_PATH: &str = "El sistema no puede encontrar la ruta especificada.";

/// Las que hace la biblioteca común.
const SHARED: [&str; 14] = [
    "cls", "copy", "del", "dir", "erase", "md", "mkdir", "move", "rd", "ren", "rename", "rmdir",
    "type", "ver",
];
const OWN: [&str; 24] = [
    "break", "call", "cd", "chdir", "color", "date", "echo", "endlocal", "exit", "goto", "path",
    "pause", "popd", "prompt", "pushd", "rem", "set", "setlocal", "shift", "start", "time",
    "title", "verify", "vol",
];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetConsoleMode(console: usize, mode: *mut u32) -> i32;
    fn SetConsoleMode(console: usize, mode: u32) -> i32;
    fn GetConsoleScreenBufferInfo(console: usize, info: *mut ScreenInfo) -> i32;
    fn SetConsoleTextAttribute(console: usize, attribute: u16) -> i32;
    fn FillConsoleOutputAttribute(
        console: usize,
        attribute: u16,
        count: u32,
        from: u32,
        done: *mut u32,
    ) -> i32;
    fn SetConsoleTitleW(title: *const u16) -> i32;
    fn ReadConsoleW(
        console: usize,
        text: *mut u16,
        size: u32,
        read: *mut u32,
        control: *const u8,
    ) -> i32;
    fn FindFirstFileW(path: *const u16, data: *mut FindData) -> isize;
    fn FindClose(search: isize) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct ScreenInfo {
    size: [u16; 2],
    cursor: [u16; 2],
    attributes: u16,
    window: [u16; 4],
    largest: [u16; 2],
}

/// `WIN32_FIND_DATAW`: de todo esto solo interesa el nombre.
#[repr(C)]
struct FindData {
    before: [u32; 11],
    name: [u16; 260],
    short_name: [u16; 14],
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Separa el nombre de una orden interior de lo que lleva detrás, que puede ir pegado:
/// `cd..`, `echo.`, `dir/b`.
pub fn split(text: &str) -> Option<(&'static str, &str)> {
    let end = text.find(|c: char| !c.is_ascii_alphabetic());
    let (name, rest) = text.split_at(end.unwrap_or(text.len()));
    let mut all = SHARED.into_iter().chain(OWN);
    let name = all.find(|other| other.eq_ignore_ascii_case(name))?;
    match rest.chars().next() {
        None => {}
        Some(c) if is_separator(c) || "/\\:([]+".contains(c) => {}
        // `ver.exe` es un programa, y `cd..`, no.
        Some('.') if name == "echo" || launch::find(split_name(text).0).is_none() => {}
        _ => return None,
    }
    Some((name, rest))
}

/// Las palabras tras una orden. Cada `/` empieza otra: `/s/q` son dos opciones.
fn arguments(text: &str) -> Vec<String> {
    let mut list = Vec::new();
    for word in parse::words(text) {
        let mut argument = String::new();
        let mut quoted = false;
        for c in word.chars() {
            match c {
                '"' => {
                    quoted = !quoted;
                    continue;
                }
                '/' if !quoted && !argument.is_empty() => {
                    list.push(std::mem::take(&mut argument));
                }
                _ => {}
            }
            argument.push(c);
        }
        if !argument.is_empty() {
            list.push(argument);
        }
    }
    list
}

/// Lo que se enseña antes de cada orden, según `PROMPT`.
pub fn prompt() -> String {
    let format = match variable("PROMPT") {
        format if format.is_empty() => "$P$G".to_owned(),
        format => format,
    };
    let mut text = String::new();
    let mut letters = format.chars();
    while let Some(c) = letters.next() {
        if c != '$' {
            text.push(c);
            continue;
        }
        match letters.next().map(|c| c.to_ascii_uppercase()) {
            Some('P') => text += &current_folder(),
            Some('G') => text.push('>'),
            Some('L') => text.push('<'),
            Some('N') => text.extend(current_folder().chars().next()),
            Some('D') => text += &date(),
            Some('T') => text += &time(),
            Some('V') => text += concat!("mi-os ", env!("CARGO_PKG_VERSION")),
            Some('Q') => text.push('='),
            Some('B') => text.push('|'),
            Some('A') => text.push('&'),
            Some('C') => text.push('('),
            Some('F') => text.push(')'),
            Some('S') => text.push(' '),
            Some('E') => text.push('\x1b'),
            Some('H') => text += "\x08 \x08",
            Some('_') => text += "\r\n",
            Some('$') => text.push('$'),
            _ => {}
        }
    }
    text
}

/// Una ruta con las mayúsculas que tienen de verdad sus carpetas.
pub fn real_case(path: &str) -> String {
    let (mut result, rest) = match path.get(..3) {
        Some(root) if root.ends_with(":\\") => (root.to_uppercase(), &path[3..]),
        _ => return path.to_owned(),
    };
    for part in rest.split('\\').filter(|part| !part.is_empty()) {
        if !result.ends_with('\\') {
            result.push('\\');
        }
        let mut data = FindData {
            before: [0; 11],
            name: [0; 260],
            short_name: [0; 14],
        };
        // SAFETY: los punteros son válidos durante la llamada, y la búsqueda se cierra.
        let found = unsafe {
            let search = FindFirstFileW(wide(&format!("{result}{part}")).as_ptr(), &mut data);
            search != -1 && FindClose(search) != 0
        };
        let end = data.name.iter().position(|&c| c == 0).unwrap_or(0);
        match found {
            true => result += &String::from_utf16_lossy(&data.name[..end]),
            false => result += part,
        }
    }
    result
}

/// Cambia de carpeta. Con `drive`, también si está en otro disco.
fn enter(path: &str, drive: bool) -> Result<(), &'static str> {
    let path = path.replace('/', "\\");
    let current = current_folder();
    let other = path.get(1..2) == Some(":")
        && !path[..1].eq_ignore_ascii_case(current.get(..1).unwrap_or_default());
    if other && !drive {
        // Windows recuerda una carpeta por disco; aquí solo hay una, que no cambia.
        return match Path::new(&path).is_dir() {
            true => Ok(()),
            false => Err(NO_PATH),
        };
    }
    if !Path::new(&path).exists() {
        return Err(NO_PATH);
    }
    let path = real_case(&ordenes::words::full(&path));
    env::set_current_dir(path).map_err(|_| "El nombre del directorio no es válido.")
}

/// `D:`: pasa a ese disco.
pub fn change_drive(drive: &str) -> i32 {
    let current = current_folder();
    if current
        .get(..2)
        .is_some_and(|other| other.eq_ignore_ascii_case(drive))
    {
        return 0;
    }
    match env::set_current_dir(format!("{}\\", drive.to_uppercase())) {
        Ok(()) => 0,
        Err(_) => {
            complain("El sistema no puede encontrar la unidad especificada.");
            1
        }
    }
}

/// El atributo de una consola, si lo es.
fn screen() -> Option<(usize, ScreenInfo)> {
    let mut info = ScreenInfo::default();
    // SAFETY: el puntero es válido durante la llamada.
    unsafe {
        let console = launch::standard(1) as usize;
        (GetConsoleScreenBufferInfo(console, &mut info) != 0).then_some((console, info))
    }
}

/// `color 0a`: fondo y letra de toda la pantalla.
fn color(text: &str) -> i32 {
    let text = text.trim();
    let value = match text {
        "" => Some(7),
        _ if text.len() <= 2 => u16::from_str_radix(text, 16).ok(),
        _ => None,
    };
    let value = value.filter(|value| value >> 4 != value & 15);
    let (Some(value), Some((console, info))) = (value, screen()) else {
        return 1;
    };
    let count = info.size[0] as u32 * info.size[1] as u32;
    let mut done = 0;
    // SAFETY: el puntero es válido durante la llamada.
    unsafe {
        SetConsoleTextAttribute(console, value);
        FillConsoleOutputAttribute(console, value, count, 0, &mut done);
    }
    0
}

/// Espera a que se pulse una tecla.
fn pause() {
    put("Presione una tecla para continuar . . . ");
    let mut mode = 0;
    // SAFETY: los punteros son válidos durante las llamadas, y la consola queda como estaba.
    unsafe {
        let console = launch::standard(0) as usize;
        if GetConsoleMode(console, &mut mode) != 0 {
            let (mut key, mut read) = (0, 0);
            SetConsoleMode(console, 0);
            ReadConsoleW(console, &mut key, 1, &mut read, ptr::null());
            SetConsoleMode(console, mode);
        } else {
            let _ = io::stdin().read(&mut [0]);
        }
    }
    say!("");
}

/// Un interruptor: `on`, `off` o nada, que es preguntar.
fn switch(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

impl Shell {
    /// Hace una orden interior. Devuelve si ha ido bien, que no siempre es lo que queda en
    /// `ERRORLEVEL`: muchas no lo tocan.
    pub fn inside(&mut self, name: &str, rest: &str) -> i32 {
        if SHARED.contains(&name) {
            let code = report(ordenes::run(name, &arguments(rest))) as i32;
            if !matches!(name, "cls" | "rd" | "rmdir") {
                self.set(code);
            }
            return code;
        }
        // El primer separador no cuenta.
        let text = rest.strip_prefix(is_separator).unwrap_or(rest);
        let trimmed = text.trim();
        match name {
            "echo" => self.say(rest),
            "set" => return self.set_variable(text),
            "cd" | "chdir" => return self.change_folder(rest),
            "pushd" => return self.push_folder(trimmed),
            "popd" => {
                let Some(folder) = self.folders.pop() else {
                    return 1;
                };
                let done = env::set_current_dir(folder).is_ok();
                return self.set(!done as i32);
            }
            "exit" => return self.exit(trimmed),
            "call" => return self.call(rest),
            "start" => return self.start(text),
            "path" => match trimmed {
                "" => say!("PATH={}", variable("PATH")),
                // SAFETY: este programa solo tiene un hilo, igual que en los demás casos.
                ";" => unsafe { env::remove_var("PATH") },
                _ => unsafe { env::set_var("PATH", trimmed) },
            },
            "prompt" => match text {
                "" => unsafe { env::set_var("PROMPT", "$P$G") },
                _ => unsafe { env::set_var("PROMPT", text) },
            },
            "title" => {
                // SAFETY: el texto acaba en nulo.
                unsafe { SetConsoleTitleW(wide(text).as_ptr()) };
            }
            "color" => match color(text) {
                0 => {}
                code => return self.set(code),
            },
            "pause" => pause(),
            "date" => {
                match trimmed.to_ascii_lowercase().as_str() {
                    "/t" => say!("{} ", date()),
                    _ => say!("La fecha actual es: {}", date()),
                }
                self.set(0);
            }
            "time" => {
                let now = time();
                match trimmed.to_ascii_lowercase().as_str() {
                    "/t" => say!("{}", now[..5].replace(' ', "0")),
                    _ => say!("La hora actual es: {now}"),
                }
                self.set(0);
            }
            "verify" => {
                if trimmed.is_empty() {
                    say!("VERIFY está desactivado.");
                }
                self.set(0);
            }
            "vol" => {
                let folder = match trimmed {
                    "" => current_folder(),
                    drive => drive.to_owned(),
                };
                folders::show_volume(&folder);
                self.set(0);
            }
            "goto" => return self.goto(text),
            "shift" => return self.shift(trimmed),
            "setlocal" => return self.begin_local(trimmed),
            "endlocal" => {
                self.end_local();
                if !self.values.batches.is_empty() {
                    self.set(0);
                }
            }
            // `rem` y `break` no hacen nada.
            _ => {}
        }
        if matches!(name, "path" | "prompt") {
            self.clear_error();
        }
        0
    }

    fn say(&mut self, rest: &str) {
        // `echo.` y parecidos escriben una línea vacía.
        let text = rest.strip_prefix(|c: char| is_separator(c) || "./\\:([]+".contains(c));
        let text = text.unwrap_or(rest);
        let is_plain = rest.is_empty() || rest.starts_with([' ', '\t']);
        if is_plain && text.trim().is_empty() {
            let state = if self.echo { "activado" } else { "desactivado" };
            return say!("ECHO está {state}.");
        }
        match switch(text).filter(|_| is_plain) {
            Some(echo) => self.echo = echo,
            None => say!("{text}"),
        }
    }

    /// En un `.cmd`, las órdenes que cambian variables borran el error de la anterior.
    fn clear_error(&mut self) {
        if self.values.batches.last().is_some_and(Batch::is_cmd) {
            self.set(0);
        }
    }

    fn exit(&mut self, text: &str) -> i32 {
        let option = text.get(..2).filter(|text| text.eq_ignore_ascii_case("/b"));
        let text = text[option.map_or(0, str::len)..].trim();
        if option.is_some() && !self.values.batches.is_empty() {
            // Sin número, `ERRORLEVEL` se queda como está.
            let code = match text {
                "" => 0,
                _ => self.set(leading_number(text)),
            };
            return self.leave(code);
        }
        let code = match text {
            "" => self.values.error_level,
            _ => leading_number(text),
        };
        let _ = io::stdout().flush();
        std::process::exit(code)
    }

    fn change_folder(&mut self, rest: &str) -> i32 {
        let mut path = rest.trim_matches(is_separator);
        let option = path.get(..2).filter(|text| text.eq_ignore_ascii_case("/d"));
        let has_drive = option.is_some();
        path = path[option.map_or(0, str::len)..].trim();
        let path = path.replace('"', "");
        if path.is_empty() {
            say!("{}", current_folder());
            return self.set(0);
        }
        let done = enter(&path, has_drive).inspect_err(|error| complain(error));
        self.set(done.is_err() as i32)
    }

    fn push_folder(&mut self, path: &str) -> i32 {
        if path.is_empty() {
            for folder in self.folders.iter().rev() {
                say!("{}", folder.display());
            }
            return self.set(0);
        }
        let before = env::current_dir().unwrap_or_default();
        let done = enter(&path.replace('"', ""), true);
        match done {
            Ok(()) => self.folders.push(before),
            Err(error) => complain(error),
        }
        self.set(done.is_err() as i32)
    }

    fn set_variable(&mut self, text: &str) -> i32 {
        let text = text.trim_start();
        match text.get(..2).map(str::to_ascii_lowercase).as_deref() {
            Some("/a") => return self.calculate(&text[2..]),
            Some("/p") => return self.ask_variable(text[2..].trim_start()),
            _ => {}
        }
        // Con comillas delante, vale lo que hay hasta las últimas.
        let text = match text.strip_prefix('"') {
            Some(inside) => inside.rsplit_once('"').map_or(inside, |(inside, _)| inside),
            None => text,
        };
        let Some((name, value)) = text.split_once('=') else {
            return self.show_variables(text.trim_end());
        };
        if name.is_empty() {
            complain(BAD_SYNTAX);
            return self.set(1);
        }
        // SAFETY: este programa solo tiene un hilo.
        unsafe {
            match value {
                "" => env::remove_var(name),
                _ => env::set_var(name, value),
            }
        }
        self.clear_error();
        0
    }

    /// Enseña las variables que empiezan así.
    fn show_variables(&mut self, start: &str) -> i32 {
        let start = start.to_uppercase();
        let variables = env::vars_os().map(|(name, value)| {
            let text = |text: std::ffi::OsString| text.to_string_lossy().into_owned();
            (text(name), text(value))
        });
        let mut found: Vec<_> = variables
            .filter(|(name, _)| !name.starts_with('=') && name.to_uppercase().starts_with(&start))
            .collect();
        found.sort_by_key(|(name, _)| name.to_uppercase());
        for (name, value) in &found {
            say!("{name}={value}");
        }
        if found.is_empty() && !start.is_empty() {
            complain(&format!("La variable de entorno {start} no está definida"));
            return self.set(1);
        }
        0
    }

    fn calculate(&mut self, text: &str) -> i32 {
        if text.trim().is_empty() {
            complain(BAD_SYNTAX);
            return self.set(1);
        }
        match arithmetic::calculate(text) {
            Ok(result) => {
                // En un archivo por lotes no se enseña.
                if self.values.batches.is_empty() {
                    put(&result.to_string());
                }
                self.clear_error();
                0
            }
            Err(problem) => {
                complain(problem.text());
                self.set(problem as i32)
            }
        }
    }

    /// `set /p NOMBRE=pregunta`.
    fn ask_variable(&mut self, text: &str) -> i32 {
        let Some((name, question)) = unquoted_start(text).split_once('=') else {
            complain(BAD_SYNTAX);
            return self.set(1);
        };
        put(unquoted(question.trim_start()));
        let answer = ordenes::read_line().filter(|answer| !answer.is_empty());
        let Some(answer) = answer.filter(|_| !name.is_empty()) else {
            return self.set(1);
        };
        // SAFETY: este programa solo tiene un hilo.
        unsafe { env::set_var(name, answer) };
        0
    }

    /// Hace una orden cambiando otra vez sus variables. No admite varias a la vez.
    fn call(&mut self, rest: &str) -> i32 {
        if rest.is_empty() {
            return self.set(1);
        }
        if rest.trim().is_empty() {
            return self.set(0);
        }
        // Los `^` se quitan otra vez, así que Windows los dobla antes, también entre comillas.
        let text = match self.values.percent(rest) {
            Ok(text) => text.replace('^', "^^"),
            Err(problem) => {
                complain(&problem);
                return self.set(1);
            }
        };
        match parse::parse(&text) {
            // Las redirecciones que salgan ahora no cuentan.
            Ok(Node::Simple(text, _)) => match text.trim_start_matches(is_separator) {
                label if label.starts_with(':') => self.call_label(label),
                _ => self.simple(&text, true),
            },
            Ok(Node::If { .. } | Node::For { .. }) => {
                complain("call no puede hacer un if ni un for.");
                self.set(1)
            }
            Ok(_) => 0,
            Err(_) => {
                complain(BAD_SYNTAX);
                self.set(1)
            }
        }
    }

    /// Abre algo sin esperarlo, salvo con `/wait`.
    fn start(&mut self, text: &str) -> i32 {
        let mut rest = text.trim_start();
        let (mut waits, mut has_title) = (false, false);
        let mut folder = None;
        loop {
            rest = rest.trim_start_matches(is_separator);
            // Lo primero entre comillas, delante o detrás de las opciones, es el título de la
            // ventana.
            if !has_title && let Some(inside) = rest.strip_prefix('"') {
                rest = inside.split_once('"').map_or("", |(_, rest)| rest);
                has_title = true;
                continue;
            }
            let Some(option) = rest.strip_prefix('/') else {
                break;
            };
            let end = option.find(|c| is_separator(c) || c == '/' || c == '"');
            let (option, after) = option.split_at(end.unwrap_or(option.len()));
            rest = after;
            let option = option.to_ascii_lowercase();
            match option.as_str() {
                "w" | "wait" => waits = true,
                // Estas llevan un valor detrás, y `/d` puede llevarlo pegado.
                "d" | "node" | "affinity" | "machine" => {
                    rest = rest.trim_start_matches(is_separator);
                    let (value, after) = split_name(rest);
                    if option == "d" {
                        folder = Some(value.replace('"', ""));
                    }
                    rest = after;
                }
                _ => {}
            }
        }
        let child = match split(rest) {
            _ if rest.is_empty() => self.another("", "", None),
            Some(_) => self.another("/k ", rest, None),
            // Aquí no hay otra ventana donde quedarse al acabar un archivo por lotes.
            None => self.open(rest, folder.as_deref()),
        };
        match child {
            Ok(child) if waits => {
                let code = child.wait();
                self.set(code);
                0
            }
            Ok(_) => 0,
            Err(error) => {
                complain(&error.text);
                // El número de «no se encuentra» es otro que al abrirlo sin `start`.
                self.set(if error.level == 9009 {
                    9059
                } else {
                    error.level
                });
                1
            }
        }
    }
}

/// Lo que hay entre comillas, si empieza por ellas.
fn unquoted_start(text: &str) -> &str {
    match text.strip_prefix('"') {
        Some(inside) => inside.rsplit_once('"').map_or(inside, |(inside, _)| inside),
        None => text,
    }
}

/// El número con el que empieza un texto, o cero.
fn leading_number(text: &str) -> i32 {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit());
    let value = digits[..end.unwrap_or(digits.len())].parse::<i64>();
    (value.unwrap_or(0) * sign) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_can_go_stuck() {
        assert_eq!(split("cd.."), Some(("cd", "..")));
        assert_eq!(split("ECHO.hola"), Some(("echo", ".hola")));
        assert_eq!(split("dir/b sub"), Some(("dir", "/b sub")));
        assert_eq!(split("echoes"), None);
        assert_eq!(split("\"cd\""), None);
    }

    #[test]
    fn options_are_apart() {
        assert_eq!(arguments("/s/q \"a b\"/f"), ["/s", "/q", "a b", "/f"]);
        assert_eq!(arguments("\"a/b\""), ["a/b"]);
    }
}
