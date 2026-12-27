//! Cómo se apunta, al final de una copia de `lanzador.exe`, qué tiene que abrir. También
//! lo usan `xtask`, para los nombres de Windows, y `shell32.dll`, para sus iconos.
//! Windows y mi-os no hacen caso de lo que haya detrás de un ejecutable.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

const MARK: &[u8] = b"mi-os: orden";

/// Las órdenes que lleva dentro `coreutils.exe`.
#[allow(dead_code)]
pub const COREUTILS: &str = "arch b2sum base32 base64 basename basenc cat cksum comm cp csplit cut date dd df \
    dir dircolors dirname du echo env expand expr factor false fmt fold head hostid \
    hostname join kill link ln ls md5sum mkdir mktemp more mv nice nl nohup nproc \
    numfmt od paste pathchk pr printenv printf ptx pwd readlink realpath rm rmdir \
    seq sha1sum sha224sum sha256sum sha384sum sha512sum shred shuf sleep sort split \
    stdbuf sum sync tac tail tee test timeout touch tr true truncate tsort tty uname \
    unexpand uniq unlink uptime vdir wc whoami yes";

pub struct Target {
    /// Ruta completa del programa.
    pub program: String,
    /// Lo primero que se le pasa, delante de lo que se escriba.
    pub argument: Option<String>,
}

/// Una copia de `launcher` que abre `target`.
#[allow(dead_code)]
pub fn create(launcher: &[u8], target: &Target) -> Vec<u8> {
    let argument = target.argument.as_deref().unwrap_or_default();
    let text = alloc::format!("{}\n{argument}", target.program);
    let length = (text.len() as u32).to_le_bytes();
    [launcher, text.as_bytes(), &length, MARK].concat()
}

pub fn target(file: &[u8]) -> Option<Target> {
    let (rest, length) = file.strip_suffix(MARK)?.split_last_chunk()?;
    let start = rest
        .len()
        .checked_sub(u32::from_le_bytes(*length) as usize)?;
    let text = core::str::from_utf8(&rest[start..]).ok()?;
    let (program, argument) = text.split_once('\n')?;
    Some(Target {
        program: program.to_string(),
        argument: (!argument.is_empty()).then(|| argument.to_string()),
    })
}
