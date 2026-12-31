//! How what it has to open is recorded at the end of a copy of `lanzador.exe`. It is also used by
//! `xtask`, for the Windows names, and by `shell32.dll`, for its icons. Windows and windrost ignore
//! whatever comes after an executable.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

const MARK: &[u8] = b"mi-os: orden";

/// The commands `coreutils.exe` contains.
#[allow(dead_code)]
pub const COREUTILS: &str = "arch b2sum base32 base64 basename basenc cat cksum comm cp csplit cut date dd df \
    dir dircolors dirname du echo env expand expr factor false fmt fold head hostid \
    hostname join kill link ln ls md5sum mkdir mktemp more mv nice nl nohup nproc \
    numfmt od paste pathchk pr printenv printf ptx pwd readlink realpath rm rmdir \
    seq sha1sum sha224sum sha256sum sha384sum sha512sum shred shuf sleep sort split \
    stdbuf sum sync tac tail tee test timeout touch tr true truncate tsort tty uname \
    unexpand uniq unlink uptime vdir wc whoami yes";

/// The ones `unix.exe` contains, which is ours.
#[allow(dead_code)]
pub const OUR_UNIX: &str = "awk bunzip2 bzcat bzip2 column cygpath dos2unix envsubst file gawk getopt \
    gunzip gzip iconv less patch ps tput unix2dos unxz unzip which xxd xz xzcat zcat";

pub struct Target {
    /// Full path of the program.
    pub program: String,
    /// The first thing passed to it, before whatever is typed.
    pub argument: Option<String>,
}

/// A copy of `launcher` that opens `target`.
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
