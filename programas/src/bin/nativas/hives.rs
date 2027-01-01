//! The registry as files, the queries with a table, the notices of two keys and the changes that
//! are all made or none. Only for windrost: it changes the registry.

use super::*;
use alloc::string::ToString;
use core::mem::take;
use programas::comun::user::Lock;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegDeleteTreeW(key: u64, path: *const u16) -> u32;
}

const SZ: u32 = 1;
const EXPAND_SZ: u32 = 2;
const BINARY: u32 = 3;
const DWORD: u32 = 4;
const MULTI_SZ: u32 = 7;
const ALL: u32 = 0xF_003F;
const NOT_HELD: u32 = 0xC000_0061;
const MISSING: u32 = 0xC000_0034;
const FOLDER: &str = r"\Registry\Machine\SOFTWARE\Prueba de colmenas";

fn text(value: &str) -> Vec<u8> {
    let units = value.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

/// A string for the native functions, with its attributes.
struct Name {
    units: Vec<u16>,
    string: [u64; 2],
    attributes: [u64; 6],
}

fn name(value: &str) -> Box<Name> {
    let units: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let size = units.len() as u64 * 2;
    let mut name = Box::new(Name {
        string: [size - 2 | size << 16, units.as_ptr() as u64],
        units,
        attributes: [48, 0, 0, 0x40, 0, 0],
    });
    name.attributes[2] = at(&mut name.string);
    name
}

impl Name {
    fn at(&mut self) -> u64 {
        at(&mut self.attributes)
    }

    fn string(&mut self) -> u64 {
        at(&mut self.string)
    }
}

fn create(path: &str) -> u64 {
    let mut key = 0_u64;
    let place = name(path).at_leaked();
    let status = number!(NtCreateKey, at(&mut key), ALL, place, 0, 0, 0, 0);
    check!(status, 0);
    key
}

impl Name {
    /// For the calls in a single line: the test ends right away.
    fn at_leaked(self: Box<Self>) -> u64 {
        Box::leak(self).at()
    }

    fn string_leaked(self: Box<Self>) -> u64 {
        Box::leak(self).string()
    }
}

fn open(path: &str) -> (u32, u64) {
    let mut key = 0_u64;
    let place = name(path).at_leaked();
    (number!(NtOpenKey, at(&mut key), 0x2_0019, place), key)
}

fn set(key: u64, value: &str, kind: u32, data: &[u8]) {
    let value = name(value).string_leaked();
    let status = number!(
        NtSetValueKey,
        key,
        value,
        0,
        kind,
        data.as_ptr(),
        data.len()
    );
    check!(status, 0);
}

/// `KEY_VALUE_PARTIAL_INFORMATION`.
fn get(key: u64, value: &str) -> Option<(u32, Vec<u8>)> {
    let mut data = vec![0_u32; 0x8000];
    let mut size = 0_u32;
    let value = name(value).string_leaked();
    let place = data.as_mut_ptr() as u64;
    let status = number!(
        NtQueryValueKey,
        key,
        value,
        2,
        place,
        0x2_0000,
        at(&mut size)
    );
    let data: Vec<u8> = data.iter().flat_map(|part| part.to_le_bytes()).collect();
    let length = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
    let kind = u32::from_le_bytes(data[4..8].try_into().unwrap());
    (status == 0).then(|| (kind, data[12..12 + length].to_vec()))
}

fn close(handle: u64) {
    // SAFETY: it is one of ours.
    unsafe { CloseHandle(handle) };
}

fn privilege(number: u32, on: bool) {
    let mut was = 0_u8;
    check!(number!(RtlAdjustPrivilege, number, on, 0, at(&mut was)), 0);
}

fn new_file(path: &str) -> u64 {
    const OVERWRITE: u32 = 5;
    let (mut handle, mut io) = (0_u64, [0_u64; 2]);
    let place = name(path).at_leaked();
    let status = number!(
        NtCreateFile,
        at(&mut handle),
        0x12_019F,
        place,
        at(&mut io),
        0,
        0,
        0,
        OVERWRITE,
        0x20,
        0,
        0
    );
    check!(status, 0);
    handle
}

/// The whole name of a key or of an object.
fn name_of(function: &str, handle: u64) -> String {
    let mut data = [0_u16; 300];
    let mut size = 0_u32;
    let place = at(&mut data);
    let (class, start) = match function {
        "NtQueryKey" => (3, 2),
        _ => (1, 8),
    };
    let status = call(function, &[handle, class, place, 600, at(&mut size)]) as u32;
    check!(status, 0);
    String::from_utf16_lossy(&data[start..])
        .trim_end_matches('\0')
        .to_string()
}

fn files() {
    let key = create(FOLDER);
    let inner = create(&format!(r"{FOLDER}\Dentro"));
    let whole = format!(
        r"{}\Dentro",
        FOLDER.replace(r"\Registry\Machine", r"\REGISTRY\MACHINE")
    );
    check!(name_of("NtQueryKey", inner), whole);
    check!(name_of("NtQueryObject", inner), whole);
    // More than fits in one piece, and more keys than fit in one list.
    let large: Vec<u8> = (0..40_000_u32).map(|at| (at * 7) as u8).collect();
    set(key, "Grande", BINARY, &large);
    set(key, "Número", DWORD, &5_u32.to_le_bytes());
    set(key, "日本", SZ, &text("東京"));
    set(inner, "", SZ, &text("sin nombre"));
    for index in 0..30 {
        close(create(&format!(r"{FOLDER}\Dentro\{index}")));
    }

    let path = r"\??\C:\Pruebas\colmena.dat";
    let file = new_file(path);
    check!(number!(NtSaveKeyEx, key, file, 2), NOT_HELD);
    privilege(17, true);
    check!(number!(NtSaveKeyEx, key, file, 9), 0xC000_000D);
    check!(number!(NtSaveKeyEx, key, file, 2), 0);
    close(file);

    // It is brought back over something else.
    set(key, "Sobra", DWORD, &[0; 4]);
    set(key, "Grande", DWORD, &[0; 4]);
    close(create(&format!(r"{FOLDER}\Sobra")));
    let (mut handle, mut io) = (0_u64, [0_u64; 2]);
    let place = name(path).at_leaked();
    let state = at(&mut io);
    let status = number!(
        NtOpenFile,
        at(&mut handle),
        0x12_0089,
        place,
        state,
        1,
        0x20
    );
    check!(status, 0);
    check!(number!(NtRestoreKey, key, handle, 0), NOT_HELD);
    privilege(18, true);
    // Not while something inside is open.
    check!(number!(NtRestoreKey, key, handle, 0), 0xC000_0121);
    close(inner);
    check!(number!(NtRestoreKey, key, handle, 0), 0);
    close(handle);
    check!(get(key, "Sobra"), None);
    check!(get(key, "Grande") == Some((BINARY, large.clone())), true);
    check!(get(key, "日本"), Some((SZ, text("東京"))));
    check!(open(&format!(r"{FOLDER}\Sobra")).0, MISSING);
    check!(open(&format!(r"{FOLDER}\Dentro\29")).0, 0);

    // Hung from the machine: what changes there ends up in the file.
    let hung = r"\Registry\Machine\Colmena de prueba";
    let load = || {
        let (target, source) = (name(hung).at_leaked(), name(path).at_leaked());
        number!(NtLoadKey, target, source)
    };
    // Twice is the same as once.
    check!((load(), load()), (0, 0));
    let (status, loaded) = open(hung);
    check!(
        (status, get(loaded, "Número")),
        (0, Some((DWORD, vec![5, 0, 0, 0])))
    );
    close(loaded);
    let (_, list) = open(r"\Registry\Machine\SYSTEM\CurrentControlSet\Control\hivelist");
    let noted = get(list, r"\REGISTRY\MACHINE\Colmena de prueba");
    // The number of the volume depends on the disk.
    let is_it = (1..10).any(|volume| {
        let device = format!("\\Device\\HarddiskVolume{volume}\\Pruebas\\colmena.dat\0");
        noted == Some((SZ, text(&device)))
    });
    check!(is_it, true);
    // The one that contains it has to be there.
    let (mut new, inside) = (0_u64, format!(r"{hung}\Nueva\Más"));
    let place = name(&inside).at_leaked();
    let status = number!(NtCreateKey, at(&mut new), ALL, place, 0, 0, 0, 0);
    check!(status, MISSING);
    close(create(&format!(r"{hung}\Nueva")));
    let new = create(&inside);
    set(new, "Varios", MULTI_SZ, &text("uno\0dos\0"));
    close(new);
    check!(number!(NtUnloadKey, name(hung).at_leaked()), 0);
    check!(
        (
            open(hung).0,
            get(list, r"\REGISTRY\MACHINE\Colmena de prueba")
        ),
        (MISSING, None)
    );
    check!(load(), 0);
    let (_, new) = open(&format!(r"{hung}\Nueva\Más"));
    check!(get(new, "Varios"), Some((MULTI_SZ, text("uno\0dos\0"))));
    // Not while it is being used.
    check!(number!(NtUnloadKey, name(hung).at_leaked()), 0xC000_0121);
    close(new);
    check!(number!(NtUnloadKey, name(hung).at_leaked()), 0);
    // One that is not hung cannot be taken down, and not everything is one of these files.
    check!(number!(NtUnloadKey, name(FOLDER).at_leaked()), 0xC000_000D);
    let mut junk = *b"regf no es nada de esto";
    let (file, mut io) = (new_file(r"\??\C:\Pruebas\colmena.dat"), [0_u64; 2]);
    let status = number!(
        NtWriteFile,
        file,
        0,
        0,
        0,
        at(&mut io),
        at(&mut junk),
        junk.len(),
        0,
        0
    );
    check!(status, 0);
    close(file);
    check!(load(), 0xC000_014D);
    let file = name(r"\??\C:\Pruebas\colmena.dat").at_leaked();
    check!(number!(NtDeleteFile, file), 0);
    privilege(17, false);
    privilege(18, false);
    close(key);
}

type Seen = Vec<(String, u32, Vec<u8>, u64)>;

/// What has been received by `note`.
static SEEN: Lock<Seen> = Lock::new(Vec::new());

unsafe extern "system" fn note(
    name: *const u16,
    kind: u32,
    data: *const u8,
    size: u32,
    _context: u64,
    own: u64,
) -> u32 {
    let mut units = Vec::new();
    // SAFETY: it ends in zero, and the data has that size.
    let data = unsafe {
        while !name.is_null() && *name.add(units.len()) != 0 {
            units.push(*name.add(units.len()));
        }
        match size {
            0 => &[],
            size => core::slice::from_raw_parts(data, size as usize),
        }
    };
    let name = String::from_utf16_lossy(&units);
    SEEN.lock().push((name, kind, data.to_vec(), own));
    0
}

fn tables() {
    let key = create(FOLDER);
    set(key, "Variable", EXPAND_SZ, &text("%Lugar%!"));
    set(key, "Varios", MULTI_SZ, &text("uno\0dos\0"));
    let inner = create(&format!(r"{FOLDER}\Tabla"));
    set(inner, "Uno", DWORD, &1_u32.to_le_bytes());
    set(inner, "Dos", DWORD, &2_u32.to_le_bytes());
    let mut list: Vec<u16> = "Lugar=aquí\0\0".encode_utf16().collect();
    let routine = note as *const () as u64;
    let mut all: Vec<Box<Name>> = Vec::new();
    let mut named = |value: &str| {
        all.push(name(value));
        all[all.len() - 1].units.as_ptr() as u64
    };
    let (mut value, mut string) = (0_u32, [0_u64; 2]);
    let other = 7_u32.to_le_bytes();
    let mut table = vec![
        [routine, 0, named("Variable"), 1, 0, 0, 0],
        [routine, 0, named("Varios"), 2, 0, 0, 0],
        [routine, 0x10, named("Varios"), 3, 0, 0, 0],
        // One that is not there, with what it is worth then.
        [
            routine,
            0,
            named("Falta"),
            4,
            DWORD as u64,
            other.as_ptr() as u64,
            4,
        ],
        [routine, 0, named("Tampoco"), 5, 0, 0, 0],
        [0, 1, named("Tabla"), 0, 0, 0, 0],
        [0, 0x20, named("Uno"), at(&mut value), 0, 0, 0],
        [routine, 0x40, 0, 6, 0, 0, 0],
        [0, 0x22, named("Variable"), at(&mut string), 0, 0, 0],
        [0; 7],
    ];
    let path = named(FOLDER);
    let place = table.as_mut_ptr() as u64;
    let list = list.as_mut_ptr() as u64;
    check!(number!(RtlQueryRegistryValues, 0, path, place, 0, list), 0);
    let expected = [
        ("Variable", SZ, text("aquí!"), 1),
        ("Varios", SZ, text("uno"), 2),
        ("Varios", SZ, text("dos"), 2),
        ("Varios", MULTI_SZ, text("uno\0dos\0\0"), 3),
        ("Falta", DWORD, vec![7, 0, 0, 0], 4),
        ("Uno", DWORD, vec![1, 0, 0, 0], 6),
        ("Dos", DWORD, vec![2, 0, 0, 0], 6),
    ];
    let expected = expected.map(|(name, kind, data, own)| (name.to_string(), kind, data, own));
    check!(take(&mut *SEEN.lock()), expected);
    check!((value, string[0] as u16), (1, 10));
    // The ones that have been seen have been deleted.
    check!((get(inner, "Uno"), get(inner, "Dos")), (None, None));
    let mut table = [[routine, 4, named("Falta"), 0, 0, 0, 0], [0; 7]];
    let place = at(&mut table);
    check!(
        number!(RtlQueryRegistryValues, 0, path, place, 0, 0),
        MISSING
    );
    close(inner);
    close(key);
}

fn notices() {
    // They have to be in different parts of the registry.
    const OTHER: &str = r"\Registry\Machine\SYSTEM\Prueba de avisos";
    let (first, second) = (create(FOLDER), create(OTHER));
    // SAFETY: without a name or permissions.
    let event = unsafe { CreateEventW(0, 1, 0, 0 as _) };
    let mut io = [0_u64; 2];
    let same = name(&format!(r"{FOLDER}\Tabla")).at_leaked();
    let mut watch = |other| {
        let io = at(&mut io);
        number!(
            NtNotifyChangeMultipleKeys,
            first,
            1,
            other,
            event,
            0,
            0,
            io,
            5,
            0,
            0,
            0,
            1
        )
    };
    check!(watch(same), 0xC000_000D);
    let other = name(OTHER).at_leaked();
    check!(watch(other), 0x103);
    // SAFETY: it is a valid event.
    let wait = |time| unsafe { WaitForSingleObject(event, time) };
    check!(wait(50), 258);
    set(second, "Cambio", DWORD, &[1; 4]);
    check!(wait(5000), 0);
    // Or by interrupting the thread, with the first key or with both.
    static TOLD: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    unsafe extern "system" fn told(context: u64, state: *const u64, _: u64) {
        TOLD[0].store(context, Relaxed);
        // SAFETY: it is that of who asked.
        TOLD[1].store(unsafe { *state }, Relaxed);
    }
    let routine = told as *const () as u64;
    for count in [0, 1] {
        let other = if count == 0 { 0 } else { other };
        let (key, state) = (if count == 0 { second } else { first }, at(&mut io));
        let status = number!(
            NtNotifyChangeMultipleKeys,
            key,
            count,
            other,
            0,
            routine,
            77,
            state,
            5,
            0,
            0,
            0,
            1
        );
        check!(status, 0x103);
        set(second, "Cambio", DWORD, &[2 + count as u8; 4]);
        let mut time = -50_000_000_i64;
        check!(number!(NtDelayExecution, 1, at(&mut time)), 0xC0);
        check!(
            [&TOLD[0], &TOLD[1]].map(|one| one.swap(0, Relaxed) as u32),
            [77, 0x10C]
        );
    }
    // The date can be given.
    let mut time = 0x01D0_0000_0000_0000_u64;
    check!(number!(NtSetInformationKey, second, 0, at(&mut time), 8), 0);
    let (mut data, mut size) = ([0_u64; 30], 0_u32);
    let status = number!(NtQueryKey, second, 0, at(&mut data), 240, at(&mut size));
    check!((status, data[0], size), (0, time, 16 + 32));
    check!(number!(NtDeleteKey, second), 0);
    for handle in [first, second, event] {
        close(handle);
    }
}

fn together() {
    let root = create(FOLDER);
    let mut context = 0_u64;
    let result = at(&mut context);
    check!(number!(RtlInitializeRXact, root, 0, result), 0x4000_0004);
    let empty = name("").string_leaked();
    let mut wanted = 9_u32;
    // Without a key: from the root.
    let root_itself = u64::MAX;
    let add = |context, operation: u32, key: u64, path: &str, value: &str, data| {
        let (path, value) = (name(path).string_leaked(), name(value).string_leaked());
        number!(
            RtlAddAttributeActionToRXact,
            context,
            operation,
            path,
            key,
            value,
            DWORD,
            data,
            4
        )
    };
    check!(number!(RtlStartRXact, context), 0);
    check!(number!(RtlStartRXact, context), 0xC000_011C);
    close(create(&format!(r"{FOLDER}\Juntos")));
    check!(
        add(
            context,
            2,
            root_itself,
            r"Juntos\Dentro",
            "Valor",
            at(&mut wanted)
        ),
        0
    );
    check!(add(context, 1, root_itself, "Tabla", "", 0), 0);
    check!(open(&format!(r"{FOLDER}\Juntos\Dentro")).0, MISSING);
    check!(number!(RtlApplyRXact, context), 0);
    let (status, key) = open(&format!(r"{FOLDER}\Juntos\Dentro"));
    check!(
        (status, get(key, "Valor")),
        (0, Some((DWORD, vec![9, 0, 0, 0])))
    );
    check!(open(&format!(r"{FOLDER}\Tabla")).0, MISSING);
    check!(number!(RtlStartRXact, context), 0);
    // A handle of zero is not noticed until the end, and the list stays.
    check!(add(context, 2, 0, "Juntos", "Valor", at(&mut wanted)), 0);
    check!(number!(RtlApplyRXact, context), 0xC000_0008);
    check!(number!(RtlStartRXact, context), 0xC000_011C);
    check!(number!(RtlAbortRXact, context), 0);
    check!(number!(RtlStartRXact, context), 0);
    let data = at(&mut wanted);
    let status = number!(RtlAddActionToRXact, context, 2, empty, DWORD, data, 4);
    check!(status, 0);
    check!(number!(RtlAbortRXact, context), 0);
    check!(
        (get(root, ""), number!(RtlAbortRXact, context)),
        (None, 0xC000_011C)
    );
    check!(number!(RtlInitializeRXact, root, 0, result), 0);
    close(root);
}

pub fn all() {
    files();
    tables();
    notices();
    together();
    // SAFETY: the text ends in zero.
    let deleted = unsafe { RegDeleteTreeW(0x8000_0002, w(r"SOFTWARE\Prueba de colmenas").ptr()) };
    check!(deleted, 0);
}
