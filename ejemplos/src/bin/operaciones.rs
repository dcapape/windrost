//! Copy, move, rename and delete with `IFileOperation`, like today's file explorers, noting each
//! notification that arrives. On Windows it writes the same. It opens no windows, does not use the
//! Recycle Bin and only touches its folder, which it deletes at the end.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::null;

const UNKNOWN: u128 = 0x4600_0000_0000_00C0_0000_0000_0000_0000;
const CLASS: u128 = 0x098E_DB5B_B811_7792_4850_8857_3AD0_5575;
const OPERATION: u128 = 0xF8C9_6F83_F74B_D6B4_4C13_0A5C_947A_AB5F;
const SINK: u128 = 0xE252_12A3_9642_E196_44BC_9490_04B0_F1A7;
const ITEM: u128 = 0xFE7B_C361_E2A1_55BC_42EE_E718_4382_6D1E;

/// No windows, no questions, no errors on screen.
const NO_UI: u32 = 0x614;
const NO_CONFIRMATION: u32 = 0x10;
const RENAME: u32 = 8;
const EARLY_FAILURE: u32 = 0x10_0000;

const FOLDER: u32 = 0x10;
const NORMAL: u32 = 0x80;

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: u64, how: u32) -> i32;
    fn CoCreateInstance(class: &u128, outer: u64, how: u32, id: &u128, object: &mut u64) -> i32;
    fn CoTaskMemFree(block: *mut u16);
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(path: *const u16, bind: u64, id: &u128, item: &mut u64) -> i32;
    fn SHCreateShellItemArrayFromShellItem(item: u64, id: &u128, array: &mut u64) -> i32;
}

unsafe fn method<F: Copy>(object: u64, index: usize) -> F {
    unsafe { std::mem::transmute_copy(&*(*(object as *const *const u64)).add(index)) }
}

unsafe fn release(object: u64) -> u32 {
    unsafe { method::<unsafe extern "system" fn(u64) -> u32>(object, 2)(object) }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe fn text(units: *const u16) -> String {
    if units.is_null() {
        return "-".into();
    }
    let length = (0..).take_while(|&at| unsafe { *units.add(at) } != 0);
    let units = unsafe { std::slice::from_raw_parts(units, length.count()) };
    format!("«{}»", String::from_utf16_lossy(units))
}

thread_local! {
    static ROOT: RefCell<PathBuf> = const { RefCell::new(PathBuf::new()) };
    /// What the notifications before each thing answer.
    static ANSWER: RefCell<i32> = const { RefCell::new(0) };
}

fn root() -> PathBuf {
    ROOT.with_borrow(Clone::clone)
}

/// The path of an item, from the test folder.
unsafe fn path_of(item: u64) -> String {
    const PATH: u32 = 0x8005_8000;
    if item == 0 {
        return "-".into();
    }
    let mut name = std::ptr::null_mut();
    unsafe {
        type Name = unsafe extern "system" fn(u64, u32, &mut *mut u16) -> i32;
        let status = method::<Name>(item, 5)(item, PATH, &mut name);
        if status != 0 {
            return format!("{status:08x}");
        }
        let path = text(name);
        CoTaskMemFree(name);
        let path = path.trim_matches(['«', '»']).to_string();
        match Path::new(&path).strip_prefix(root()) {
            Ok(rest) => format!("·\\{}", rest.display()),
            Err(_) => path,
        }
    }
}

// --- The receiver of the notifications ---

unsafe extern "system" fn query(this: u64, id: *const u128, target: &mut u64) -> i32 {
    let is_own = [UNKNOWN, SINK].contains(&unsafe { id.read_unaligned() });
    *target = if is_own { this } else { 0 };
    if is_own { 0 } else { 0x8000_4002_u32 as i32 }
}

extern "system" fn count(_: u64) -> u32 {
    1
}

extern "system" fn start(_: u64) -> i32 {
    println!("  empieza");
    0
}

extern "system" fn finish(_: u64, status: i32) -> i32 {
    println!("  acaba: {status:08x}");
    0
}

fn answer() -> i32 {
    ANSWER.with_borrow(|answer| *answer)
}

unsafe extern "system" fn before_rename(_: u64, _: u32, item: u64, name: *const u16) -> i32 {
    unsafe { println!("  va a renombrar {} {}", path_of(item), text(name)) };
    answer()
}

unsafe extern "system" fn renamed(
    _: u64,
    _: u32,
    item: u64,
    name: *const u16,
    status: i32,
    made: u64,
) -> i32 {
    unsafe {
        let (item, name, made) = (path_of(item), text(name), path_of(made));
        println!("  renombrado {item} {name}: {status:08x} {made}");
    }
    0
}

macro_rules! transfers {
    ($($before:ident $after:ident $will:literal $done:literal)*) => { $(
        unsafe extern "system" fn $before(
            _: u64,
            _: u32,
            item: u64,
            folder: u64,
            name: *const u16,
        ) -> i32 {
            unsafe {
                let (item, folder, name) = (path_of(item), path_of(folder), text(name));
                println!("  va a {} {item} a {folder} {name}", $will);
            }
            answer()
        }

        unsafe extern "system" fn $after(
            _: u64,
            _: u32,
            item: u64,
            folder: u64,
            name: *const u16,
            status: i32,
            made: u64,
        ) -> i32 {
            unsafe {
                let (item, folder, name) = (path_of(item), path_of(folder), text(name));
                println!("  {} {item} a {folder} {name}: {status:08x} {}", $done, path_of(made));
            }
            0
        }
    )* };
}

transfers! {
    before_move moved "mover" "movido"
    before_copy copied "copiar" "copiado"
}

unsafe extern "system" fn before_delete(_: u64, _: u32, item: u64) -> i32 {
    println!("  va a borrar {}", unsafe { path_of(item) });
    answer()
}

unsafe extern "system" fn deleted(_: u64, _: u32, item: u64, status: i32, made: u64) -> i32 {
    let (item, made) = unsafe { (path_of(item), path_of(made)) };
    println!("  borrado {item}: {status:08x} {made}");
    0
}

unsafe extern "system" fn before_new(_: u64, _: u32, folder: u64, name: *const u16) -> i32 {
    unsafe { println!("  va a crear en {} {}", path_of(folder), text(name)) };
    answer()
}

unsafe extern "system" fn created(
    _: u64,
    _: u32,
    folder: u64,
    name: *const u16,
    template: *const u16,
    attributes: u32,
    status: i32,
    made: u64,
) -> i32 {
    unsafe {
        let (folder, name, template) = (path_of(folder), text(name), text(template));
        let made = path_of(made);
        println!("  creado en {folder} {name} {template} {attributes:x}: {status:08x} {made}");
    }
    0
}

/// The numbers are specific to each system.
extern "system" fn progress(_: u64, _total: u32, _done: u32) -> i32 {
    0
}

extern "system" fn timer(_: u64) -> i32 {
    0
}

struct Functions(#[expect(dead_code, reason = "las usa quien llama")] [*const (); 19]);

// SAFETY: they are addresses of functions.
unsafe impl Sync for Functions {}

static FUNCTIONS: Functions = Functions([
    query as *const (),
    count as *const (),
    count as *const (),
    start as *const (),
    finish as *const (),
    before_rename as *const (),
    renamed as *const (),
    before_move as *const (),
    moved as *const (),
    before_copy as *const (),
    copied as *const (),
    before_delete as *const (),
    deleted as *const (),
    before_new as *const (),
    created as *const (),
    progress as *const (),
    timer as *const (),
    timer as *const (),
    timer as *const (),
]);

static SINK_OBJECT: &Functions = &FUNCTIONS;

// --- The operations ---

fn item(path: &str) -> u64 {
    let path = wide(&root().join(path).display().to_string());
    let mut item = 0;
    let status = unsafe { SHCreateItemFromParsingName(path.as_ptr(), 0, &ITEM, &mut item) };
    assert_eq!(status, 0, "no está {}", String::from_utf16_lossy(&path));
    item
}

struct Operation(u64);

type Named = unsafe extern "system" fn(u64, u64, *const u16, u64) -> i32;
type Placed = unsafe extern "system" fn(u64, u64, u64, *const u16, u64) -> i32;
type Many = unsafe extern "system" fn(u64, u64, u64) -> i32;

impl Operation {
    fn new(what: &str, flags: u32) -> Self {
        println!("{what}:");
        let mut operation = 0;
        unsafe {
            let status = CoCreateInstance(&CLASS, 0, 0x17, &OPERATION, &mut operation);
            assert_eq!(status, 0, "no hay IFileOperation: {status:08x}");
            let mut cookie = 0;
            type Advise = unsafe extern "system" fn(u64, u64, &mut u32) -> i32;
            let sink = &raw const SINK_OBJECT as u64;
            let status = method::<Advise>(operation, 3)(operation, sink, &mut cookie);
            assert_eq!(status, 0);
            type Flags = unsafe extern "system" fn(u64, u32) -> i32;
            method::<Flags>(operation, 5)(operation, NO_UI & !NO_CONFIRMATION | flags);
        }
        Self(operation)
    }

    fn note(status: i32) {
        if status != 0 {
            println!("  no se apunta: {status:08x}");
        }
    }

    fn rename(self, what: &str, name: &str) -> Self {
        let (what, name) = (item(what), wide(name));
        unsafe {
            Self::note(method::<Named>(self.0, 12)(self.0, what, name.as_ptr(), 0));
            release(what);
        }
        self
    }

    fn transfer(self, index: usize, what: &str, folder: &str, name: Option<&str>) -> Self {
        let (what, folder, name) = (item(what), item(folder), name.map(wide));
        let name = name.as_ref().map_or(null(), |name| name.as_ptr());
        unsafe {
            Self::note(method::<Placed>(self.0, index)(
                self.0, what, folder, name, 0,
            ));
            release(what);
            release(folder);
        }
        self
    }

    fn move_to(self, what: &str, folder: &str, name: Option<&str>) -> Self {
        self.transfer(14, what, folder, name)
    }

    fn copy(self, what: &str, folder: &str, name: Option<&str>) -> Self {
        self.transfer(16, what, folder, name)
    }

    /// With a list of items, which here has just one.
    fn copy_many(self, what: &str, folder: &str) -> Self {
        const ARRAY: u128 = 0x8B85_FA9E_1548_9CA1_456F_1F85_B63E_A76D;
        let (what, folder, mut array) = (item(what), item(folder), 0);
        unsafe {
            SHCreateShellItemArrayFromShellItem(what, &ARRAY, &mut array);
            Self::note(method::<Many>(self.0, 17)(self.0, array, folder));
            [what, folder, array].iter().for_each(|&object| {
                release(object);
            });
        }
        self
    }

    fn delete(self, what: &str) -> Self {
        let what = item(what);
        unsafe {
            Self::note(method::<Many>(self.0, 18)(self.0, what, 0));
            release(what);
        }
        self
    }

    fn create(self, folder: &str, name: &str, attributes: u32) -> Self {
        type New = unsafe extern "system" fn(u64, u64, u32, *const u16, *const u16, u64) -> i32;
        let (folder, name) = (item(folder), wide(name));
        unsafe {
            let new = method::<New>(self.0, 20);
            Self::note(new(self.0, folder, attributes, name.as_ptr(), null(), 0));
            release(folder);
        }
        self
    }

    fn run(self) {
        let mut aborted = 7;
        unsafe {
            let status = method::<unsafe extern "system" fn(u64) -> i32>(self.0, 21)(self.0);
            type Aborted = unsafe extern "system" fn(u64, &mut i32) -> i32;
            method::<Aborted>(self.0, 22)(self.0, &mut aborted);
            println!("  resultado {status:08x}, dejado a medias {aborted}");
            release(self.0);
        }
    }
}

fn show(folder: &Path, depth: usize) {
    let mut inside: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().collect();
    inside.sort_by_key(std::fs::DirEntry::file_name);
    for entry in inside {
        let (path, name) = (entry.path(), entry.file_name());
        let (space, name) = ("  ".repeat(depth), name.display());
        if path.is_dir() {
            println!("{space}{name}\\");
            show(&path, depth + 1);
        } else {
            println!("{space}{name}: {}", std::fs::read_to_string(&path).unwrap());
        }
    }
}

fn main() {
    let folder = std::env::temp_dir().join(format!("operaciones-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    ROOT.set(folder.canonicalize().map_or(folder.clone(), |path| {
        PathBuf::from(path.display().to_string().trim_start_matches(r"\\?\"))
    }));
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(folder.join(name), name).unwrap();
    }
    for (name, inside) in [("uno", "x.txt"), ("dos", "x.txt"), ("uno\\dentro", "y.txt")] {
        std::fs::create_dir(folder.join(name)).unwrap();
        std::fs::write(folder.join(name).join(inside), name).unwrap();
    }
    assert!(unsafe { CoInitializeEx(0, 2) } >= 0);

    Operation::new("nada", 0).run();
    Operation::new("carpeta nueva", 0)
        .create("", "nueva", FOLDER)
        .run();
    Operation::new("archivo nuevo", 0)
        .create("nueva", "vacío.txt", NORMAL)
        .run();
    Operation::new("carpeta que ya está", 0)
        .create("", "nueva", FOLDER)
        .run();
    Operation::new("carpeta que ya está, con otro nombre", RENAME)
        .create("", "nueva", FOLDER)
        .run();
    Operation::new("archivo que ya está, con otro nombre", RENAME)
        .create("nueva", "vacío.txt", NORMAL)
        .run();
    Operation::new("renombrar", 0)
        .rename("a.txt", "á.txt")
        .run();
    Operation::new("renombrar solo las mayúsculas", 0)
        .rename("á.txt", "Á.txt")
        .run();
    Operation::new("renombrar a uno que ya está", NO_CONFIRMATION)
        .rename("Á.txt", "b.txt")
        .run();
    Operation::new("renombrar a uno que ya está, con otro nombre", RENAME)
        .rename("b.txt", "c.txt")
        .run();
    std::fs::write(folder.join("b.txt"), "b.txt").unwrap();
    Operation::new("copiar", 0)
        .copy("b.txt", "nueva", None)
        .copy("b.txt", "nueva", Some("otra.txt"))
        .run();
    Operation::new("copiar encima", NO_CONFIRMATION)
        .copy("c.txt", "nueva", Some("b.txt"))
        .run();
    Operation::new("copiar encima, con otro nombre", RENAME)
        .copy("b.txt", "nueva", None)
        .run();
    Operation::new("copiar al lado", RENAME)
        .copy("b.txt", "", None)
        .run();
    Operation::new("copiar al lado sin permiso para cambiar el nombre", 0)
        .copy("b.txt", "", None)
        .run();
    Operation::new("copiar una carpeta", 0)
        .copy("uno", "nueva", None)
        .run();
    Operation::new("copiar una carpeta sobre otra", NO_CONFIRMATION)
        .copy("dos", "nueva", Some("uno"))
        .run();
    Operation::new("copiar una lista", 0)
        .copy_many("c.txt", "nueva")
        .run();
    Operation::new("copiar una carpeta dentro de ella", 0)
        .copy("uno", "uno\\dentro", None)
        .run();
    Operation::new("mover", 0)
        .move_to("c.txt", "dos", None)
        .move_to("uno", "dos", Some("tres"))
        .run();
    Operation::new("mover a donde hay otro, con otro nombre", RENAME)
        .move_to("b - copia.txt", "nueva", None)
        .run();
    Operation::new("mover encima", NO_CONFIRMATION)
        .move_to("nueva\\otra.txt", "nueva", Some("c.txt"))
        .run();
    Operation::new("mover al mismo sitio", 0)
        .move_to("b.txt", "", None)
        .run();
    Operation::new("borrar", NO_CONFIRMATION)
        .delete("dos\\tres")
        .delete("b.txt")
        .run();

    // Something that goes away before starting, with more things behind it.
    let gone = |flags| {
        std::fs::write(folder.join("d.txt"), "d").unwrap();
        std::fs::write(folder.join("e.txt"), "e").unwrap();
        let operation = Operation::new("borrar lo que ya no está", NO_CONFIRMATION | flags)
            .delete("d.txt")
            .delete("e.txt");
        std::fs::remove_file(folder.join("d.txt")).unwrap();
        operation.run();
    };
    gone(0);
    gone(EARLY_FAILURE);
    let copy = Operation::new("copiar lo que ya no está", 0).copy("e.txt", "nueva", None);
    let _ = std::fs::remove_file(folder.join("e.txt"));
    copy.run();

    // The receiver of the notifications says no.
    for (what, answer) in [("cancelar", 0x8007_04C7_u32), ("negarse", 0x8007_0050)] {
        ANSWER.set(answer as i32);
        Operation::new(what, NO_CONFIRMATION)
            .delete("nueva\\b.txt")
            .create("", "más", FOLDER)
            .run();
        Operation::new(what, 0)
            .rename("nueva\\b.txt", "f.txt")
            .copy("nueva\\uno", "dos", None)
            .run();
    }

    println!("queda:");
    show(&folder, 1);
    std::fs::remove_dir_all(&folder).unwrap();
    println!("operaciones: hecho");
}
