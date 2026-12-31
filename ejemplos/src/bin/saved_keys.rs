//! Test of the guardian of the private keys: who can use them, what it asks and what nobody else
//! can touch. It keeps keys, so it is only for windrost: it must never be among the ones that are
//! compared with Windows. Whoever runs it answers the questions with the keyboard.

#[path = "../question.rs"]
mod question;

use std::ffi::c_void;
use std::fmt::Debug;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[repr(C)]
struct Blob {
    size: u32,
    data: *const u8,
}

/// `NCRYPT_UI_POLICY`.
#[repr(C)]
struct Policy {
    version: u32,
    flags: u32,
    title: *const u16,
    name: *const u16,
    description: *const u16,
}

#[link(name = "ncrypt", kind = "raw-dylib")]
unsafe extern "system" {
    fn NCryptOpenStorageProvider(target: *mut u64, name: *const u16, flags: u32) -> i32;
    fn NCryptCreatePersistedKey(
        provider: u64,
        target: *mut u64,
        algorithm: *const u16,
        name: *const u16,
        kind: u32,
        flags: u32,
    ) -> i32;
    fn NCryptOpenKey(p: u64, target: *mut u64, name: *const u16, kind: u32, flags: u32) -> i32;
    fn NCryptSetProperty(
        key: u64,
        name: *const u16,
        data: *const c_void,
        size: u32,
        flags: u32,
    ) -> i32;
    fn NCryptFinalizeKey(key: u64, flags: u32) -> i32;
    fn NCryptDeleteKey(key: u64, flags: u32) -> i32;
    fn NCryptSignHash(
        key: u64,
        padding: *const u8,
        hash: *const u8,
        hash_size: u32,
        target: *mut u8,
        room: u32,
        size: *mut u32,
        flags: u32,
    ) -> i32;
    fn NCryptVerifySignature(
        key: u64,
        padding: *const u8,
        hash: *const u8,
        hash_size: u32,
        signature: *const u8,
        size: u32,
        flags: u32,
    ) -> i32;
    fn NCryptExportKey(
        key: u64,
        export_key: u64,
        kind: *const u16,
        parameters: usize,
        target: *mut u8,
        room: u32,
        size: *mut u32,
        flags: u32,
    ) -> i32;
}

#[link(name = "crypt32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptProtectData(
        data: *const Blob,
        description: *const u16,
        entropy: *const Blob,
        reserved: usize,
        prompt: usize,
        flags: u32,
        target: *mut Blob,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        most: u32,
        outgoing: u32,
        incoming: u32,
        timeout: u32,
        security: usize,
    ) -> isize;
    fn GetNamedPipeServerProcessId(pipe: isize, id: *mut u32) -> i32;
    fn OpenProcess(access: u32, inherits: i32, id: u32) -> usize;
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        return println!("  {what}: ok");
    }
    WRONG.fetch_add(1, Relaxed);
    println!("  {what}: WRONG, {found:?} instead of {expected:?}");
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

const SILENT: u32 = 0x40;

const PERMISSION: u32 = 0x8009_0010;
const EXISTS: u32 = 0x8009_000F;
const NO_KEY_SET: u32 = 0x8009_0016;
const IS_SILENT: u32 = 0x8009_0022;
const CANCELLED: u32 = 0x8007_04C7;

const PLAIN: &str = "mi-os propia";
const LEAVES: &str = "mi-os que sale";
const CAREFUL: &str = "mi-os con cuidado";
const OLD: &str = "mi-os antigua";
const CURVE: &str = "ECDSA_P256";
const HASH: [u8; 32] = [7; 32];

fn provider() -> u64 {
    let mut provider = 0;
    // SAFETY: a null name is the usual one.
    unsafe { NCryptOpenStorageProvider(&mut provider, null(), 0) };
    provider
}

fn open(name: &str) -> Result<u64, u32> {
    let mut key = 0;
    // SAFETY: the name ends in a null.
    match unsafe { NCryptOpenKey(provider(), &mut key, wide(name).as_ptr(), 0, 0) } {
        0 => Ok(key),
        code => Err(code as u32),
    }
}

fn create(name: &str, exports: u32, asks: bool) -> u32 {
    let mut key = 0;
    // SAFETY: the texts end in a null, and each property has its size.
    unsafe {
        let (kind, name) = (wide(CURVE), wide(name));
        let made =
            NCryptCreatePersistedKey(provider(), &mut key, kind.as_ptr(), name.as_ptr(), 0, 0);
        if made != 0 {
            return made as u32;
        }
        let exports = (&raw const exports).cast();
        NCryptSetProperty(key, wide("Export Policy").as_ptr(), exports, 4, 0);
        if asks {
            let about = wide("Prueba de mi-os");
            let policy = Policy {
                version: 1,
                flags: 1,
                title: null(),
                name: about.as_ptr(),
                description: null(),
            };
            let (policy, size) = ((&raw const policy).cast(), size_of::<Policy>() as u32);
            let set = NCryptSetProperty(key, wide("UI Policy").as_ptr(), policy, size, 0);
            check("asks each time", set, 0);
        }
        NCryptFinalizeKey(key, 0) as u32
    }
}

/// Zero, or the error. What it signs is checked.
fn sign(key: u64, flags: u32) -> u32 {
    let (mut signature, mut size) = ([0; 64], 0);
    // SAFETY: the sizes are those of each thing.
    unsafe {
        let target = signature.as_mut_ptr();
        let code = NCryptSignHash(key, null(), HASH.as_ptr(), 32, target, 64, &mut size, flags);
        match code {
            0 => NCryptVerifySignature(key, null(), HASH.as_ptr(), 32, target, size, 0) as u32,
            code => code as u32,
        }
    }
}

fn export(key: u64) -> Result<Vec<u8>, u32> {
    let (kind, mut size) = (wide("ECCPRIVATEBLOB"), 0);
    let mut blob = vec![0; 200];
    // SAFETY: what fits is stated.
    unsafe {
        let ask = |target, room, size: &mut u32| {
            NCryptExportKey(key, 0, kind.as_ptr(), 0, target, room, size, 0) as u32
        };
        // The second time it is not asked again.
        match ask(null_mut(), 0, &mut size) {
            0 => {}
            code => return Err(code),
        }
        match ask(blob.as_mut_ptr(), 200, &mut size) {
            0 => {}
            code => return Err(code),
        }
    }
    blob.truncate(size as usize);
    Ok(blob)
}

/// What another program does, by the names of what it is asked: it says how each one goes.
fn act(steps: &[String]) {
    for step in steps {
        let (action, name) = step.split_once(':').expect("falta el nombre");
        if action == "create" {
            println!("{:x}", create(name, 0, false));
            continue;
        }
        let code = open(name).map_or_else(
            |code| code,
            |key| match action {
                "silent" => sign(key, SILENT),
                "sign" => sign(key, 0),
                "export" => export(key).err().unwrap_or(0),
                // SAFETY: nobody uses it afterwards.
                "delete" => unsafe { NCryptDeleteKey(key, 0) as u32 },
                _ => panic!("no se sabe qué es {action}"),
            },
        );
        println!("{code:x}");
    }
}

/// The same program from another place is another one.
fn other(program: &Path, steps: &[(&str, &str)]) -> Vec<u32> {
    let mut command = Command::new(program);
    command.arg("act");
    command.args(
        steps
            .iter()
            .map(|(action, name)| format!("{action}:{name}")),
    );
    let output = command.output().expect("no se pudo abrir");
    let text = String::from_utf8_lossy(&output.stdout);
    let codes = text.lines().map(|line| u32::from_str_radix(line, 16));
    codes.map(|code| code.unwrap_or(u32::MAX)).collect()
}

/// What is only for the guardian.
fn walls() {
    println!("what is only for the guardian:");
    const DENIED: Option<i32> = Some(5);
    const FOLDER: &str = r"C:\Windows\Keeper";
    /// To open folders.
    const BACKUP: u32 = 0x0200_0000;
    let error = |result: std::io::Result<()>| result.err().and_then(|error| error.raw_os_error());
    check(
        "its folder cannot be listed",
        error(fs::read_dir(FOLDER).map(drop)),
        DENIED,
    );
    check(
        "nor its files read",
        error(fs::read(r"C:\Windows\..\WINDOWS\keeper\clave.bin").map(drop)),
        DENIED,
    );
    check(
        "nor written",
        error(fs::write(format!(r"{FOLDER}\roots"), "x")),
        DENIED,
    );
    let mut about = fs::OpenOptions::new();
    about.access_mode(0x80).custom_flags(BACKUP);
    check("nor looked at", error(about.open(FOLDER).map(drop)), DENIED);
    check(
        "nor renamed",
        error(fs::rename(FOLDER, r"C:\Windows\Other")),
        DENIED,
    );
    check(
        "nor the one it is in",
        error(fs::rename(r"C:\Windows", r"C:\Other")),
        DENIED,
    );
    check("nor deleted", error(fs::remove_dir_all(FOLDER)), DENIED);
    let mut writing = fs::OpenOptions::new();
    writing.write(true);
    for file in ["keeper.exe", "crypt32.dll", "ntdll.dll"] {
        let path = Path::new(r"C:\Windows\System32").join(file);
        check(file, error(writing.open(&path).map(drop)), DENIED);
        check(
            "not renamed either",
            error(fs::rename(&path, path.with_extension("old"))),
            DENIED,
        );
    }
    check(
        "nor their folder",
        error(fs::rename(r"C:\Windows\System32", r"C:\Windows\Other")),
        DENIED,
    );
    const PIPE: &str = r"\\.\pipe\ProtectedPrefix\mi-os\keeper";
    const PROCESS_WRITE: u32 = 0x20;
    const TERMINATE: u32 = 1;
    let mut id = 0;
    // SAFETY: the names end in a null.
    unsafe {
        let own = CreateNamedPipeW(wide(PIPE).as_ptr(), 3, 0, 255, 100, 100, 0, 0);
        check("its pipe cannot be made by others", own, -1);
        let last = std::io::Error::last_os_error().raw_os_error();
        check("because it is not allowed", last, DENIED);
        let pipe = fs::OpenOptions::new().read(true).write(true).open(PIPE);
        let pipe = pipe.expect("no se pudo abrir la tubería");
        let handle = std::os::windows::io::AsRawHandle::as_raw_handle(&pipe) as isize;
        GetNamedPipeServerProcessId(handle, &mut id);
        for access in [PROCESS_WRITE, TERMINATE] {
            check("its process is out of reach", OpenProcess(access, 0, id), 0);
        }
    }
}

/// One as they were kept before there was a guardian, in a file that any program could read.
fn leave_old_one() -> PathBuf {
    let mut whole = b"mios1".to_vec();
    let mut put = |part: &[u8]| {
        whole.extend((part.len() as u32).to_le_bytes());
        whole.extend(part);
    };
    // `PrivateKeyInfo` of P-256, with a private part that is any number.
    let start =
        b"\x30\x41\x02\x01\x00\x30\x13\x06\x07\x2A\x86\x48\xCE\x3D\x02\x01\x06\x08\x2A\x86\x48\
                  \xCE\x3D\x03\x01\x07\x04\x27\x30\x25\x02\x01\x01\x04\x20";
    put(OLD.as_bytes());
    put(CURVE.as_bytes());
    put(&1u32.to_le_bytes());
    put(&0xFF_FFFFu32.to_le_bytes());
    put(&[&start[..], &[9; 32]].concat());
    let blob = |data: &[u8]| Blob {
        size: data.len() as u32,
        data: data.as_ptr(),
    };
    let mut target = blob(&[]);
    let (data, purpose) = (blob(&whole), blob(b"ncrypt.dll"));
    // SAFETY: the sizes are those of each thing.
    let data = unsafe {
        CryptProtectData(&data, null(), &purpose, 0, 0, 0, &mut target);
        std::slice::from_raw_parts(target.data, target.size as usize)
    };
    let folder = PathBuf::from(std::env::var("APPDATA").expect("no hay carpeta"));
    let folder = folder.join(r"Microsoft\Crypto\Keys");
    fs::create_dir_all(&folder).expect("no se pudo crear la carpeta");
    let path = folder.join("0123456789abcdef");
    fs::write(&path, data).expect("no se pudo escribir");
    path
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|first| first == "act") {
        return act(&arguments[1..]);
    }
    question::watch();
    let expect = |count: u32| check("questions so far", question::asked(), count);
    let old = leave_old_one();
    let program = std::env::temp_dir().join("otro programa.exe");
    fs::copy(std::env::current_exe().expect("sin nombre"), &program).expect("no se pudo copiar");

    println!("whoever makes a key uses it:");
    check("made", create(PLAIN, 0, false), 0);
    check("not twice", create(PLAIN, 0, false), EXISTS);
    let key = open(PLAIN).unwrap_or(0);
    check("signs", sign(key, SILENT), 0);
    check("does not leave", export(key), Err(PERMISSION));
    walls();
    expect(0);

    println!("another program:");
    let use_it = |steps: &[(&str, &str)]| other(&program, steps);
    check("silent", use_it(&[("silent", PLAIN)]), vec![IS_SILENT]);
    expect(0);
    // 1: no.
    check(
        "refused, and it does not insist",
        use_it(&[("sign", PLAIN), ("sign", PLAIN)]),
        vec![CANCELLED; 2],
    );
    expect(1);
    // 2: until it is closed.
    check(
        "until it is closed",
        use_it(&[("sign", PLAIN), ("sign", PLAIN), ("silent", PLAIN)]),
        vec![0; 3],
    );
    expect(2);
    check(
        "it was closed",
        use_it(&[("silent", PLAIN)]),
        vec![IS_SILENT],
    );
    // 3: no.
    check("deleting", use_it(&[("delete", PLAIN)]), vec![CANCELLED]);
    // 4: always.
    check("always", use_it(&[("sign", PLAIN)]), vec![0]);
    check("from now on", use_it(&[("silent", PLAIN)]), vec![0]);
    check(
        "it still does not leave",
        use_it(&[("export", PLAIN)]),
        vec![PERMISSION],
    );
    expect(4);

    println!("taking it out:");
    check("made", create(LEAVES, 3, false), 0);
    let key = open(LEAVES).unwrap_or(0);
    // 5: no. The one that made it is also asked.
    check("refused", export(key), Err(CANCELLED));
    // 6: yes, from the other one.
    check("accepted", use_it(&[("export", LEAVES)]), vec![0]);
    expect(6);

    println!("asking each time:");
    check("made", create(CAREFUL, 0, true), 0);
    let key = open(CAREFUL).unwrap_or(0);
    check("silent", sign(key, SILENT), IS_SILENT);
    // 7 and 8: yes.
    check("once", sign(key, 0), 0);
    check("twice", sign(key, 0), 0);
    expect(8);

    println!("one from before:");
    let key = open(OLD).unwrap_or(0);
    check("it is no longer in its file", old.exists(), false);
    check("it belongs to nobody", sign(key, SILENT), IS_SILENT);
    // 9: always.
    check("always", sign(key, 0), 0);
    check("from now on", sign(key, SILENT), 0);
    expect(9);

    for name in [PLAIN, LEAVES, CAREFUL, OLD] {
        let key = open(name).unwrap_or(0);
        // SAFETY: nobody uses it afterwards.
        check("deleted", unsafe { NCryptDeleteKey(key, 0) }, 0);
        check("it is not there", open(name).err(), Some(NO_KEY_SET));
    }
    expect(9);
    let wrong = WRONG.load(Relaxed) + question::is_broken() as u32;
    println!("saved keys: {wrong} wrong");
}
