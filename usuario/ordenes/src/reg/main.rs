//! `reg.exe`: consulta y cambia el registro desde la línea de órdenes, con las opciones, los
//! textos y los códigos del de Windows.

mod compare;
mod query;

use ordenes::registry::{self, ACCESS_DENIED, FILE_NOT_FOUND, Key, Path, READ, Value, WRITE};
use ordenes::{Failure, Result, confirm, failure, regfile, say};
use std::process::ExitCode;
use std::{env, fs};

const USAGE: &str = r#"REG operación [parámetros]

  QUERY    enseña los valores y las claves de una clave, o los busca
  ADD      crea una clave o un valor
  DELETE   borra una clave o valores
  COPY     copia una clave en otra
  COMPARE  compara dos claves
  EXPORT   guarda una clave en un archivo .reg
  IMPORT   hace lo que dice un archivo .reg

Las claves empiezan por HKLM, HKCU, HKCR, HKU o HKCC. Termina con 0 si va bien, con 1 si
falla y, COMPARE, con 2 si no son iguales. Con REG operación /? se explica cada una."#;

const QUERY: &str = r#"REG QUERY clave [/v [valor] | /ve] [/s] [/f texto [/k] [/d] [/c] [/e]]
          [/t tipos] [/z] [/se separador] [/reg:32 | /reg:64]

  /v valor   solo ese valor; con /f y sin nombre, busca en los nombres de los valores
  /ve        solo el valor predeterminado
  /s         también las claves de dentro
  /f texto   busca un texto, que puede llevar * y ?
  /k  /d     busca solo en los nombres de las claves, o solo en los datos
  /c  /e     distingue las mayúsculas; tiene que coincidir entero
  /t tipos   solo de esos tipos, separados por comas
  /z         enseña también el número del tipo
  /se        lo que separa los textos de REG_MULTI_SZ, en vez de \0"#;

const ADD: &str = r#"REG ADD clave [/v valor | /ve] [/t tipo] [/s separador] [/d datos] [/f]
        [/reg:32 | /reg:64]

  /t tipo    REG_SZ si no se dice; REG_MULTI_SZ, REG_EXPAND_SZ, REG_DWORD, REG_QWORD,
             REG_BINARY o REG_NONE
  /s         lo que separa los textos de REG_MULTI_SZ, en vez de \0
  /f         no pregunta si ya existe"#;

const DELETE: &str = r#"REG DELETE clave [/v valor | /ve | /va] [/f] [/reg:32 | /reg:64]

  Sin decir qué valor, borra la clave con todo lo que tiene dentro.
  /va        todos los valores, pero no las claves de dentro
  /f         no pregunta"#;

const COPY: &str = r#"REG COPY clave1 clave2 [/s] [/f] [/reg:32 | /reg:64]

  /s         también las claves de dentro
  /f         no pregunta si ya existe"#;

const COMPARE: &str = r#"REG COMPARE clave1 clave2 [/v valor | /ve] [/oa | /od | /os | /on] [/s]
            [/reg:32 | /reg:64]

  /oa /od    enseña todo, o solo las diferencias, que es lo normal
  /os /on    enseña solo lo que coincide, o nada
  /s         también las claves de dentro"#;

const EXPORT: &str = r#"REG EXPORT clave archivo [/y] [/reg:32 | /reg:64]

  /y         no pregunta si el archivo ya existe"#;

const IMPORT: &str = "REG IMPORT archivo [/reg:32 | /reg:64]";

const DONE: &str = "La operación se completó correctamente.";
const CANCELLED: &str = "El usuario ha cancelado la operación.";
/// Cómo se enseña el nombre del predeterminado, que no lo tiene.
const DEFAULT: &str = "(Predeterminado)";

fn error(text: &str) -> Failure {
    failure(1, format!("ERROR: {text}"))
}

/// Un error de Win32.
fn failed(code: u32) -> Failure {
    match code {
        FILE_NOT_FOUND => error(
            "El sistema no ha podido encontrar la clave o el valor del Registro\r\nespecificados.",
        ),
        ACCESS_DENIED => error("Acceso denegado."),
        code => error(&std::io::Error::from_raw_os_error(code as i32).to_string()),
    }
}

/// Lo que se ha escrito tras el nombre de la operación.
struct Words<'a> {
    operation: &'a str,
    rest: std::iter::Peekable<std::slice::Iter<'a, String>>,
    seen: Vec<String>,
    /// La vista de 32 o de 64 bits, para añadir a los permisos.
    view: u32,
}

impl<'a> Words<'a> {
    fn new(operation: &'a str, arguments: &'a [String]) -> Self {
        Self {
            operation,
            rest: arguments.iter().peekable(),
            seen: Vec::new(),
            view: 0,
        }
    }

    fn wrong(&self, text: &str) -> Failure {
        error(&format!(
            "{text}\r\nEscriba \"REG {} /?\" para obtener detalles de uso.",
            self.operation
        ))
    }

    fn syntax(&self) -> Failure {
        self.wrong("sintaxis incorrecta.")
    }

    fn word(&mut self) -> Result<&'a str> {
        self.rest
            .next()
            .map(String::as_str)
            .ok_or_else(|| self.syntax())
    }

    fn key(&mut self) -> Result<Path> {
        let word = self.word()?;
        Path::parse(word).ok_or_else(|| self.wrong("nombre de clave no válido."))
    }

    /// La siguiente opción, en minúsculas y sin la barra. No se pueden repetir.
    fn option(&mut self) -> Result<Option<String>> {
        const VIEW_64: u32 = 0x100;
        const VIEW_32: u32 = 0x200;
        while let Some(word) = self.rest.next() {
            let option = word.strip_prefix(['/', '-']).map(str::to_lowercase);
            let option = option.ok_or_else(|| self.syntax())?;
            if self.seen.contains(&option) {
                return Err(self.syntax());
            }
            self.seen.push(option.clone());
            self.view = match &option[..] {
                "reg:32" if self.view == 0 => VIEW_32,
                "reg:64" if self.view == 0 => VIEW_64,
                _ => return Ok(Some(option)),
            };
        }
        Ok(None)
    }

    /// Lo que sigue a una opción, si no es otra.
    fn optional(&mut self) -> Option<&'a str> {
        let next = self.rest.next_if(|word| !word.starts_with('/'));
        next.map(String::as_str)
    }

    /// `/v valor` y `/ve`, que no pueden ir juntas.
    fn name(&mut self, option: &str, name: &mut Option<String>) -> Result {
        let new = match option {
            "v" => self.word()?.to_owned(),
            _ => String::new(),
        };
        match name.replace(new) {
            None => Ok(()),
            Some(_) => Err(self.syntax()),
        }
    }
}

/// Los datos de un valor como los enseñan `query` y `compare`.
fn shown(value: &Value, separator: &str) -> String {
    let (kind, data) = (value.kind, &value.data);
    if let Some(number) = registry::number(kind, data) {
        return format!("{number:#x}");
    }
    match kind {
        registry::MULTI_SZ => registry::multi_texts(data).join(separator),
        kind if registry::is_text(kind) => registry::until_null(&registry::units(data)),
        _ => data.iter().map(|byte| format!("{byte:02X}")).collect(),
    }
}

/// Nombre de un tipo. A los que no lo tienen, Windows los llama así.
fn kind_name(kind: u32) -> &'static str {
    registry::kind_name(kind).unwrap_or("REG_NONE")
}

fn display_name(name: &str) -> &str {
    match name {
        "" => DEFAULT,
        name => name,
    }
}

fn add(words: &mut Words) -> Result {
    let path = words.key()?;
    let (mut name, mut kind, mut data) = (None, registry::SZ, None);
    let (mut separator, mut force) = (r"\0".to_owned(), false);
    while let Some(option) = words.option()? {
        match &option[..] {
            "v" | "ve" => words.name(&option, &mut name)?,
            "t" => {
                let word = words.word()?;
                kind = registry::parse_kind(word).ok_or_else(|| words.syntax())?;
            }
            "s" => {
                separator = words.word()?.to_owned();
                if separator.chars().count() != 1 {
                    return Err(words.syntax());
                }
            }
            "d" => data = Some(words.word()?),
            "f" => force = true,
            _ => return Err(words.syntax()),
        }
    }
    let text = data.unwrap_or_default();
    let number = |limit: u64| {
        let number = match text.to_lowercase().strip_prefix("0x") {
            Some(digits) => u64::from_str_radix(digits, 16).ok(),
            // Sin signo, ni siquiera el de más.
            None if text.starts_with('+') => None,
            None => text.parse().ok(),
        };
        let number = number.filter(|&number| number <= limit);
        number.ok_or_else(|| {
            words.wrong("sintaxis incorrecta. Especifique un valor numérico válido para '/d'.")
        })
    };
    let small = |number: u64| number as u32;
    let data = match kind {
        registry::DWORD => small(number(u32::MAX.into())?).to_le_bytes().to_vec(),
        registry::DWORD_BIG_ENDIAN => small(number(u32::MAX.into())?).to_be_bytes().to_vec(),
        registry::QWORD => number(u64::MAX)?.to_le_bytes().to_vec(),
        registry::BINARY => registry::parse_bytes(text).ok_or_else(|| {
            words.wrong("sintaxis incorrecta. Especifique un valor hexadecimal válido para '/d'.")
        })?,
        registry::MULTI_SZ => {
            let texts: Vec<&str> = text.split(&separator).collect();
            // Uno vacío terminaría la lista antes de tiempo. Al final no importa.
            let texts = match texts.split_last() {
                Some((&"", rest)) => rest,
                _ => &texts,
            };
            if texts.contains(&"") {
                return Err(words.wrong("se especificó un valor incorrecto para '/d'."));
            }
            registry::multi_data(texts.iter().copied())
        }
        _ => registry::text_data(text),
    };
    let (key, _) = path.create(READ | WRITE | words.view).map_err(failed)?;
    let name = name.unwrap_or_default();
    if !force && key.value(&name).is_ok() {
        let question = format!("El valor {name} ya existe. ¿Desea sobrescribirlo (Sí/No)? ");
        if !confirm(&question) {
            say!("{CANCELLED}");
            return Ok(());
        }
    }
    key.set(&name, kind, &data).map_err(failed)?;
    say!("{DONE}");
    Ok(())
}

fn delete(words: &mut Words) -> Result {
    let path = words.key()?;
    let (mut name, mut all, mut force) = (None, false, false);
    while let Some(option) = words.option()? {
        match &option[..] {
            "v" | "ve" if !all => words.name(&option, &mut name)?,
            "va" if name.is_none() => all = true,
            "f" => force = true,
            _ => return Err(words.syntax()),
        }
    }
    // Con lo que termina si se dice que no: Windows distingue la clave de los valores.
    let (question, cancelled) = match &name {
        Some(name) => {
            let name = display_name(name);
            (format!("¿Desea eliminar el valor del Registro {name}"), 1)
        }
        None if all => (
            format!("¿Desea eliminar todos los valores bajo la clave del Registro {path}"),
            1,
        ),
        None => (
            format!("¿Desea eliminar permanentemente la clave del Registro {path}"),
            0,
        ),
    };
    if !force && !confirm(&format!("{question} (Sí/No)? ")) {
        say!("{CANCELLED}");
        return match cancelled {
            0 => Ok(()),
            code => Err(failure(code, "")),
        };
    }
    let open = || path.open(READ | WRITE | words.view).map_err(failed);
    match name {
        Some(name) => open()?.delete_value(&name).map_err(failed)?,
        None if all => {
            let key = open()?;
            for value in key.values().map_err(failed)? {
                key.delete_value(&value.name).map_err(failed)?;
            }
        }
        None => registry::delete(&path, words.view).map_err(failed)?,
    }
    say!("{DONE}");
    Ok(())
}

/// Copia los valores de una clave y, si se pide, las claves de dentro.
fn copy_key(from: (&Key, &Path), to: &Key, view: u32, deep: bool, force: &mut bool) -> Result {
    let (from, path) = from;
    for value in from.values().map_err(failed)? {
        if !*force && to.value(&value.name).is_ok() {
            let name = path.child(&value.name).rest;
            match ordenes::ask_letter(&format!(
                "El valor {name} ya existe. ¿Desea sobrescribirlo (Sí/No/Todo)? "
            )) {
                'S' => {}
                'T' => *force = true,
                _ => continue,
            }
        }
        to.set(&value.name, value.kind, &value.data)
            .map_err(failed)?;
    }
    // Antes de crear nada: el destino puede estar dentro de lo que se copia.
    for name in deep
        .then(|| from.children())
        .transpose()
        .map_err(failed)?
        .unwrap_or_default()
    {
        let child = from.open(&name, READ | view).map_err(failed)?;
        let (target, _) = to.create(&name, READ | WRITE | view).map_err(failed)?;
        copy_key((&child, &path.child(&name)), &target, view, deep, force)?;
    }
    Ok(())
}

fn copy(words: &mut Words) -> Result {
    let (from, to) = (words.key()?, words.key()?);
    let (mut deep, mut force) = (false, false);
    while let Some(option) = words.option()? {
        match &option[..] {
            "s" => deep = true,
            "f" => force = true,
            _ => return Err(words.syntax()),
        }
    }
    if from.same(&to) {
        return Err(words.wrong("la entrada del Registro no se puede copiar sobre sí misma."));
    }
    // Copiar una clave dentro de sí misma no acabaría nunca.
    let parent = |path: &Path| path.split().map(|(parent, _)| parent);
    let is_inside = std::iter::successors(parent(&to), parent).any(|path| path.same(&from));
    if deep && is_inside {
        return Err(error("no se puede copiar una clave dentro de sí misma."));
    }
    let source = from.open(READ | words.view).map_err(failed)?;
    let (target, _) = to.create(READ | WRITE | words.view).map_err(failed)?;
    copy_key((&source, &from), &target, words.view, deep, &mut force)?;
    say!("{DONE}");
    Ok(())
}

fn export(words: &mut Words) -> Result {
    let path = words.key()?;
    let file = words.word()?;
    let mut force = false;
    while let Some(option) = words.option()? {
        match &option[..] {
            "y" => force = true,
            _ => return Err(words.syntax()),
        }
    }
    let exists = fs::exists(file).unwrap_or(false);
    let question = format!("Ya existe el archivo {file}. ¿Desea sobrescribirlo (Sí/No)?");
    if exists && !force && !confirm(&question) {
        say!("{CANCELLED}");
        return Ok(());
    }
    let text = regfile::export(&path, words.view).map_err(failed)?;
    fs::write(file, regfile::encode(&text)).map_err(|_| bad_file())?;
    say!("{DONE}");
    Ok(())
}

fn bad_file() -> Failure {
    error(
        "Error al abrir el archivo. Puede tratarse de un error de disco o del\r\nsistema de archivos.",
    )
}

fn import(words: &mut Words) -> Result {
    let file = words.word()?;
    if words.option()?.is_some() {
        return Err(words.syntax());
    }
    let data = fs::read(file).map_err(|_| bad_file())?;
    let script = regfile::parse(&regfile::decode(&data)).ok_or_else(|| {
        error(
            "El archivo especificado no es un archivo del Registro. Solamente se pueden\r\n\
             importar archivos del Registro.",
        )
    })?;
    if let (_, Some(code)) = regfile::run(&script, words.view) {
        return Err(failed(code));
    }
    // Windows lo dice por la salida de errores.
    eprint!("{DONE}\r\n");
    Ok(())
}

fn run(arguments: &[String]) -> Result<u8> {
    let help = |text: &str| {
        text.lines().for_each(|line| say!("{line}"));
        Ok(0)
    };
    let wrong = |text: &str| {
        error(&format!(
            "{text}\r\nEscriba \"REG /?\" para obtener detalles de uso."
        ))
    };
    let Some((first, rest)) = arguments.split_first() else {
        return Err(wrong("sintaxis incorrecta."));
    };
    let operation = first.to_uppercase();
    let (action, usage): (fn(&mut Words) -> Result<u8>, &str) = match &operation[..] {
        "/?" | "-?" | "/H" | "-H" => return help(USAGE),
        "QUERY" => (|words| query::run(words), QUERY),
        "ADD" => (|words| add(words).map(|()| 0), ADD),
        "DELETE" => (|words| delete(words).map(|()| 0), DELETE),
        "COPY" => (|words| copy(words).map(|()| 0), COPY),
        "COMPARE" => (|words| compare::run(words), COMPARE),
        "EXPORT" => (|words| export(words).map(|()| 0), EXPORT),
        "IMPORT" => (|words| import(words).map(|()| 0), IMPORT),
        "SAVE" | "RESTORE" | "LOAD" | "UNLOAD" | "FLAGS" => {
            return Err(error(&format!("mi-os no admite REG {operation}.")));
        }
        _ => {
            return Err(wrong(&format!(
                "argumento u opción no válidos - '{first}'."
            )));
        }
    };
    if rest.iter().any(|word| word == "/?" || word == "-?") {
        return help(usage);
    }
    action(&mut Words::new(&operation, rest))
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args_os()
        .skip(1)
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    ExitCode::from(ordenes::report(run(&arguments)))
}
