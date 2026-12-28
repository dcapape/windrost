//! Timers that call a function, what is known about the processor, links to folders and folders as
//! objects (`IShellFolder`).

use crate::{check, wide};
use std::fs;
use std::mem::transmute;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

type Routine = extern "system" fn(u64, u32, u32);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CancelWaitableTimer(timer: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: u64,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn CreateWaitableTimerW(security: u64, manual: i32, name: *const u16) -> u64;
    fn DeviceIoControl(
        file: u64,
        order: u32,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
        done: *mut u32,
        overlapped: u64,
    ) -> i32;
    fn GetLastError() -> u32;
    fn GetLogicalProcessorInformationEx(wanted: u32, target: *mut u8, size: *mut u32) -> i32;
    fn ReOpenFile(file: u64, access: u32, sharing: u32, flags: u32) -> u64;
    fn ReadFile(file: u64, target: *mut u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn SetWaitableTimer(
        timer: u64,
        due: *const i64,
        period: i32,
        routine: Option<Routine>,
        argument: u64,
        resume: i32,
    ) -> i32;
    fn SleepEx(ms: u32, alertable: i32) -> u32;
    fn WaitForSingleObject(object: u64, ms: u32) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetDesktopFolder(target: *mut u64) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(block: *const u16);
}

#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn StrRetToStrW(value: *mut [u64; 34], item: *const u8, target: *mut *mut u16) -> i32;
}

static CALLS: AtomicU32 = AtomicU32::new(0);
static ARGUMENT: AtomicU64 = AtomicU64::new(0);
static TIME: AtomicU64 = AtomicU64::new(0);

extern "system" fn count(argument: u64, low: u32, high: u32) {
    CALLS.fetch_add(1, Relaxed);
    ARGUMENT.store(argument, Relaxed);
    TIME.store((high as u64) << 32 | low as u64, Relaxed);
}

/// `WAIT_IO_COMPLETION`: it has called a function.
const CALLED: u32 = 0xC0;
const MS: i64 = -10_000;

unsafe fn timers() {
    unsafe {
        let timer = CreateWaitableTimerW(0, 0, null());
        let set =
            |ms: i64, period: i32| SetWaitableTimer(timer, &(ms * MS), period, Some(count), 77, 0);
        check("con función", set(50, 0), 1);
        check("sin avisar no llama", SleepEx(200, 0), 0);
        check("ninguna", CALLS.load(Relaxed), 0);
        check("ahora sí", SleepEx(1000, 1), CALLED);
        check(
            "una",
            (CALLS.load(Relaxed), ARGUMENT.load(Relaxed)),
            (1, 77),
        );
        check(
            "con la hora",
            TIME.load(Relaxed) > 134_000_000_000_000_000,
            true,
        );
        check("y se activa", WaitForSingleObject(timer, 0), 0);
        check("se repite", set(20, 30), 1);
        for _ in 0..3 {
            check("otra vez", SleepEx(1000, 1), CALLED);
        }
        check("al menos cuatro", CALLS.load(Relaxed) >= 4, true);
        check("se para", CancelWaitableTimer(timer), 1);
        SleepEx(50, 1);
        let before = CALLS.load(Relaxed);
        check("ya no llama", SleepEx(150, 1), 0);
        check("ninguna más", CALLS.load(Relaxed), before);
        check("puesto", set(50, 0), 1);
        CloseHandle(timer);
        check("cerrado no llama", SleepEx(150, 1), 0);
    }
}

unsafe fn processors() {
    unsafe {
        let mut size = 0;
        let status = GetLogicalProcessorInformationEx(0xFFFF, null_mut(), &mut size);
        check("cuánto ocupa", (status, GetLastError()), (0, 122));
        let mut data = vec![0; size as usize];
        let status = GetLogicalProcessorInformationEx(0xFFFF, data.as_mut_ptr(), &mut size);
        check("procesadores", (status, size as usize), (1, data.len()));
        let mut kinds = [0; 5];
        let mut at = 0;
        while at < data.len() {
            let number = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
            kinds[number(at) as usize] += 1;
            at += number(at + 4) as usize;
        }
        println!("procesadores: {kinds:?}");
        let cores = std::thread::available_parallelism().unwrap().get();
        check("uno por núcleo", kinds[0], cores);
        check("lo demás", (kinds[1], kinds[3], kinds[4]), (1, 1, 1));
    }
}

unsafe fn again() {
    unsafe {
        let path = r"C:\Pruebas\otra-vez.txt";
        fs::write(path, "de nuevo").unwrap();
        let first = CreateFileW(wide(path).as_ptr(), 0x8000_0000, 7, 0, 3, 0, 0);
        let second = ReOpenFile(first, 0x8000_0000, 7, 0);
        CloseHandle(first);
        let (mut text, mut done) = ([0; 20], 0);
        ReadFile(second, text.as_mut_ptr(), 20, &mut done, 0);
        check("abierto otra vez", &text[..done as usize], &b"de nuevo"[..]);
        CloseHandle(second);
        fs::remove_file(path).unwrap();
    }
}

/// A method of an object, by its position in the table.
macro_rules! call {
    ($object:expr, $slot:literal, $($kind:ty),*; $($argument:expr),*) => {{
        let table = *($object as *const *const u64);
        let method = transmute::<u64, unsafe extern "system" fn(u64, $($kind),*) -> i32>(*table.add($slot));
        method($object, $($argument),*)
    }};
}

const FOLDER: [u8; 16] = [0xE6, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const STREAM: [u8; 16] = [0x0C, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];

unsafe fn text(value: *const u16) -> String {
    unsafe {
        let length = (0..).take_while(|&at| *value.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(value, length))
    }
}

unsafe fn name(folder: u64, item: *const u8, how: u32) -> String {
    unsafe {
        let mut value = [0; 34];
        let status = call!(folder, 11, *const u8, u32, *mut [u64; 34]; item, how, &mut value);
        if status != 0 {
            return format!("{status:#x}");
        }
        let mut found = null_mut();
        StrRetToStrW(&mut value, item, &mut found);
        let name = text(found);
        CoTaskMemFree(found);
        name
    }
}

/// The names of what there is, in the order the folder puts them.
unsafe fn list(folder: u64, wanted: u32) -> Vec<String> {
    unsafe {
        let mut entries = 0;
        let status = call!(folder, 4, u64, u32, *mut u64; 0, wanted, &mut entries);
        if status != 0 {
            return vec![format!("{status:#x}")];
        }
        let mut items = Vec::new();
        let (mut item, mut done) = (null_mut::<u8>(), 0);
        while call!(entries, 3, u32, *mut *mut u8, *mut u32; 1, &mut item, &mut done) == 0 {
            items.push(item);
        }
        call!(entries, 2,;);
        items.sort_by(|&one, &other| {
            let order = call!(folder, 7, u64, *const u8, *const u8; 0, one, other);
            (order as i16).cmp(&0)
        });
        let names = items.iter().map(|&item| name(folder, item, 1));
        let names = names.collect();
        items.iter().for_each(|&item| CoTaskMemFree(item.cast()));
        names
    }
}

unsafe fn parse(folder: u64, name: &str) -> *mut u8 {
    unsafe {
        let mut item = null_mut();
        let status = call!(folder, 3, u64, u64, *const u16, u64, *mut *mut u8, *mut u32;
            0, 0, wide(name).as_ptr(), 0, &mut item, null_mut());
        check(name, status, 0);
        item
    }
}

unsafe fn folders() {
    unsafe {
        let root = r"C:\Pruebas\carpeta";
        fs::create_dir_all(format!(r"{root}\zeta")).unwrap();
        fs::write(format!(r"{root}\Beta.txt"), "texto").unwrap();
        fs::write(format!(r"{root}\alfa.txt"), "").unwrap();
        let mut desktop = 0;
        check("escritorio", SHGetDesktopFolder(&mut desktop), 0);
        let first = list(desktop, 0x60);
        check(
            "lo primero",
            first.first().map(String::as_str),
            Some("Este equipo"),
        );
        let whole = parse(desktop, root);
        let mut folder = 0;
        let status = call!(desktop, 5, *const u8, u64, *const u8, *mut u64;
            whole, 0, FOLDER.as_ptr(), &mut folder);
        check("carpeta", status, 0);
        check(
            "todo",
            list(folder, 0x60).join(" "),
            ["zeta", "alfa.txt", "Beta.txt"].join(" "),
        );
        check(
            "solo carpetas",
            list(folder, 0x20).join(" "),
            ["zeta"].join(" "),
        );
        check(
            "solo archivos",
            list(folder, 0x40).join(" "),
            ["alfa.txt", "Beta.txt"].join(" "),
        );

        let item = parse(folder, "beta.txt");
        check("nombre", name(folder, item, 0), "Beta.txt".into());
        check(
            "entero",
            name(folder, item, 0x8000),
            format!(r"{root}\Beta.txt"),
        );
        check("suelto", name(folder, item, 0x8001), "Beta.txt".into());
        let mut attributes = u32::MAX;
        let status = call!(folder, 9, u32, *const *const u8, *mut u32;
            1, &item.cast_const(), &mut attributes);
        check(
            "atributos",
            (status, attributes & 0x6000_0000),
            (0, 0x4000_0000),
        );
        let mut stream = 0;
        let status = call!(folder, 6, *const u8, u64, *const u8, *mut u64;
            item, 0, STREAM.as_ptr(), &mut stream);
        let (mut data, mut done) = ([0; 20], 0);
        call!(stream, 3, *mut u8, u32, *mut u32; data.as_mut_ptr(), 20, &mut done);
        check(
            "leído",
            (status, &data[..done as usize]),
            (0, &b"texto"[..]),
        );
        call!(stream, 2,;);
        let mut new = null_mut();
        let status = call!(folder, 12, u64, *const u8, *const u16, u32, *mut *mut u8;
            0, item, wide("gamma.txt").as_ptr(), 0, &mut new);
        check(
            "otro nombre",
            (status, name(folder, new, 0)),
            (0, "gamma.txt".into()),
        );
        check(
            "en el disco",
            fs::exists(format!(r"{root}\gamma.txt")).unwrap(),
            true,
        );
        call!(folder, 2,;);
        call!(desktop, 2,;);
        for block in [whole, item, new] {
            CoTaskMemFree(block.cast());
        }
        fs::remove_dir_all(root).unwrap();
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn DestroyWindow(window: u64) -> i32;
    fn DrawIconEx(
        context: u64,
        x: i32,
        y: i32,
        icon: u64,
        width: i32,
        height: i32,
        step: u32,
        brush: u64,
        flags: u32,
    ) -> i32;
    fn GetIconInfo(icon: u64, target: *mut [u64; 4]) -> i32;
    fn LoadCursorFromFileW(name: *const u16) -> u64;
    fn PeekMessageW(message: *mut [u64; 6], window: u64, from: u32, to: u32, how: u32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateBitmap(w: i32, h: i32, planes: u32, depth: u32, bits: *const u32) -> u64;
    fn CreateCompatibleDC(context: u64) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn GetPixel(context: u64, x: i32, y: i32) -> u32;
    fn SelectObject(context: u64, object: u64) -> u64;
}

/// `SHChangeNotifyEntry`.
#[repr(C, packed(1))]
struct Watched {
    folder: *const u8,
    with_folders: i32,
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHChangeNotification_Lock(
        change: u64,
        process: u32,
        lists: *mut *const [*const u8; 2],
        event: *mut u32,
    ) -> u64;
    fn SHChangeNotification_Unlock(lock: u64) -> i32;
    fn SHChangeNotify(event: u32, flags: u32, first: *const u16, second: *const u16);
    fn SHChangeNotifyDeregister(id: u32) -> i32;
    fn SHChangeNotifyRegister(
        window: u64,
        sources: u32,
        events: u32,
        message: u32,
        count: i32,
        entries: *const Watched,
    ) -> u32;
    fn SHGetPathFromIDListW(list: *mut std::ffi::c_void, target: *mut u16) -> i32;
    fn SHSimpleIDListFromPath(path: *const u16) -> *mut u8;
}

/// What a window is told about a folder: from the disk and from what is announced.
unsafe fn changes() {
    const MESSAGE: u32 = 0x8001;
    const BASE: &str = r"C:\Pruebas\vigilada";
    let _ = fs::remove_dir_all(BASE);
    fs::create_dir_all(format!(r"{BASE}\dentro")).unwrap();
    unsafe {
        let window = crate::create("STATIC", "", 0, [0, 0, 10, 10], 0, 0);
        let folder = SHSimpleIDListFromPath(wide(BASE).as_ptr());
        let id = SHChangeNotifyRegister(
            window,
            0x8003,
            0x7FFF_FFFF,
            MESSAGE,
            1,
            &Watched {
                folder,
                with_folders: 0,
            },
        );
        check("apuntada", id != 0, true);
        // The next ones to arrive, with the name of each thing.
        let next = |wanted: usize| {
            let mut seen: Vec<(u32, String, String)> = Vec::new();
            for _ in 0..200 {
                let mut message = [0; 6];
                while PeekMessageW(&mut message, window, MESSAGE, MESSAGE, 1) != 0 {
                    let (mut lists, mut event) = (null(), 0);
                    let [_, _, change, process, ..] = message;
                    let lock =
                        SHChangeNotification_Lock(change, process as u32, &mut lists, &mut event);
                    let [first, second] = (*lists).map(|list| {
                        let mut path = [0; 260];
                        if list.is_null()
                            || SHGetPathFromIDListW(list.cast_mut().cast(), path.as_mut_ptr()) == 0
                        {
                            return String::new();
                        }
                        text(path.as_ptr()).rsplit('\\').next().unwrap().into()
                    });
                    SHChangeNotification_Unlock(lock);
                    let one = (event, first, second);
                    // A write may be reported once or several times.
                    if seen.last() != Some(&one) {
                        seen.push(one);
                    }
                }
                if seen.len() >= wanted {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            seen
        };
        let one = |event, first: &str, second: &str| (event, first.into(), second.into());
        fs::write(format!(r"{BASE}\uno"), "").unwrap();
        check("archivo nuevo", next(1)[0].clone(), one(2, "uno", ""));
        fs::rename(format!(r"{BASE}\uno"), format!(r"{BASE}\dos")).unwrap();
        check(
            "otro nombre",
            next(1).last().cloned(),
            Some(one(1, "uno", "dos")),
        );
        fs::create_dir(format!(r"{BASE}\otra")).unwrap();
        check("carpeta nueva", next(1), vec![one(8, "otra", "")]);
        fs::remove_dir(format!(r"{BASE}\otra")).unwrap();
        check("carpeta borrada", next(1), vec![one(0x10, "otra", "")]);
        fs::write(format!(r"{BASE}\dentro\no"), "").unwrap();
        fs::remove_file(format!(r"{BASE}\dos")).unwrap();
        check("borrado", next(1), vec![one(4, "dos", "")]);

        const PATH: u32 = 5;
        let inside = wide(&format!(r"{BASE}\dentro"));
        let deeper = wide(&format!(r"{BASE}\dentro\no"));
        SHChangeNotify(0x1000, PATH, deeper.as_ptr(), null());
        SHChangeNotify(0x1000, PATH, inside.as_ptr(), null());
        check("anunciado", next(1), vec![one(0x1000, "dentro", "")]);
        SHChangeNotify(0x0800_0000, 0, null(), null());
        check("para todos", next(1), vec![one(0x0800_0000, "", "")]);
        check("borrada", SHChangeNotifyDeregister(id), 1);
        check("ya no está", SHChangeNotifyDeregister(id), 0);
        std::thread::sleep(std::time::Duration::from_millis(100));
        fs::write(format!(r"{BASE}\tres"), "").unwrap();
        SHChangeNotify(0x1000, PATH, inside.as_ptr(), null());
        check("nada más", next(1), vec![]);
        CoTaskMemFree(folder.cast());
        DestroyWindow(window);
    }
    // Its threads have already released the folder.
    check("suelta", fs::remove_dir_all(BASE).is_ok(), true);
}

/// An animated pointer of 32 × 32: squares of the given colors, and then the steps, each with its
/// image and its duration in sixtieths of a second.
pub fn make_animated(colors: &[u32], steps: &[[u32; 2]]) -> u64 {
    let chunk =
        |name: &[u8], data: &[u8]| [name, &(data.len() as u32).to_le_bytes(), data].concat();
    let words = |numbers: &[u32]| -> Vec<u8> {
        numbers
            .iter()
            .flat_map(|number| number.to_le_bytes())
            .collect()
    };
    let mut frames = b"fram".to_vec();
    for &color in colors {
        // One bit: the header, the two colors and the two masks.
        let mut image = words(&[40, 32, 64, 1 | 1 << 16, 0, 256, 0, 0, 2, 0, color, 0]);
        image.extend([0; 256]);
        let mut cursor = vec![0, 0, 2, 0, 1, 0, 32, 32, 0, 0, 7, 0, 9, 0];
        cursor.extend(words(&[image.len() as u32, 22]));
        cursor.extend(image);
        frames.extend(chunk(b"icon", &cursor));
    }
    let (count, all) = (colors.len() as u32, steps.len() as u32);
    let rates: Vec<u32> = steps.iter().map(|step| step[1]).collect();
    let order: Vec<u32> = steps.iter().map(|step| step[0]).collect();
    let body = [
        b"ACON".to_vec(),
        chunk(b"anih", &words(&[36, count, all, 0, 0, 0, 0, 10, 3])),
        chunk(b"rate", &words(&rates)),
        chunk(b"seq ", &words(&order)),
        chunk(b"LIST", &frames),
    ]
    .concat();
    let path = r"C:\Pruebas\animado.ani";
    fs::write(path, chunk(b"RIFF", &body)).unwrap();
    // SAFETY: the name ends in a null.
    let cursor = unsafe { LoadCursorFromFileW(wide(path).as_ptr()) };
    fs::remove_file(path).unwrap();
    cursor
}

/// What is known about an animated pointer, and its steps.
unsafe fn animated() {
    const RED: u32 = 0xFF_0000;
    const BLUE: u32 = 0xFF;
    let cursor = make_animated(&[RED, BLUE], &[[1, 5], [0, 5], [1, 5]]);
    unsafe {
        let mut about = [0u64; 4];
        let ok = GetIconInfo(cursor, &mut about);
        // Whether it is an icon, and the point it points with.
        let numbers = [about[0] as u32, (about[0] >> 32) as u32, about[1] as u32];
        check("animado", (ok, numbers), (1, [0, 7, 9]));
        let context = CreateCompatibleDC(0);
        SelectObject(context, CreateBitmap(32, 32, 1, 32, null()));
        // `GetPixel` gives red in the low byte.
        let colors = [0, 1, 2].map(|step| {
            DrawIconEx(context, 0, 0, cursor, 32, 32, step, 0, 3);
            GetPixel(context, 5, 5)
        });
        check("pasos", colors, [0xFF_0000, 0xFF, 0xFF_0000]);
        let past = DrawIconEx(context, 0, 0, cursor, 32, 32, 3, 0, 3);
        check("más pasos no", past, 0);
        DeleteDC(context);
    }
}

/// Links to folders, and the junctions of `mklink /J`.
unsafe fn links() {
    use std::os::windows::fs::{FileTypeExt, MetadataExt, symlink_dir};
    const BASE: &str = r"C:\Pruebas\enlazadas";
    let _ = fs::remove_dir_all(BASE);
    let path = |name: &str| format!(r"{BASE}\{name}");
    fs::create_dir_all(path(r"real\dentro")).unwrap();
    fs::write(path(r"real\uno.txt"), "uno").unwrap();
    let made = symlink_dir("real", path("relativo")).map_err(|error| error.kind());
    check("enlace relativo", made, Ok(()));
    let made = symlink_dir(path("real"), path("entero")).map_err(|error| error.kind());
    check("enlace entero", made, Ok(()));

    // As programs do it: an empty folder, and the command.
    const SET: u32 = 0x9_00A4;
    const WRITE: u32 = 0x4000_0000;
    const ITSELF: u32 = 0x0220_0000;
    fs::create_dir(path("union")).unwrap();
    let shown: Vec<u16> = path("real").encode_utf16().collect();
    let target: Vec<u16> = r"\??\".encode_utf16().chain(shown.clone()).collect();
    let (target_size, shown_size) = (target.len() as u16 * 2, shown.len() as u16 * 2);
    let mut data: Vec<u16> = vec![
        3,
        0xA000,
        8 + target_size + 2 + shown_size + 2,
        0,
        0,
        target_size,
        target_size + 2,
        shown_size,
    ];
    data.extend(target.iter().chain(&[0]).chain(&shown).chain(&[0]));
    unsafe {
        let name = wide(&path("union"));
        let folder = CreateFileW(name.as_ptr(), WRITE, 0, 0, 3, ITSELF, 0);
        let (input, size, mut done) = (data.as_ptr().cast(), data.len() as u32 * 2, 0);
        let ok = DeviceIoControl(folder, SET, input, size, null_mut(), 0, &mut done, 0);
        check("unión", (ok != 0, GetLastError()), (true, 0));
        CloseHandle(folder);
    }

    for name in ["relativo", "entero", "union"] {
        let link = path(name);
        let itself = fs::symlink_metadata(&link).unwrap();
        let kind = itself.file_type();
        check(
            name,
            (kind.is_symlink(), kind.is_symlink_dir()),
            (true, true),
        );
        check("  atributos", itself.file_attributes() & 0x410, 0x410);
        check("  seguido", fs::metadata(&link).unwrap().is_dir(), true);
        let inside = fs::read_to_string(format!(r"{link}\uno.txt"));
        check("  por dentro", inside.unwrap(), "uno".into());
        let mut names: Vec<_> = fs::read_dir(&link)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        check(
            "  lista",
            names,
            vec!["dentro".into(), "uno.txt".to_string()],
        );
        let real = fs::canonicalize(&link).unwrap();
        check("  de verdad", real.ends_with(r"enlazadas\real"), true);
        let expected = if name == "relativo" {
            "real".into()
        } else {
            path("real")
        };
        let found = fs::read_link(&link).unwrap().into_os_string();
        check("  a dónde", found.into_string().unwrap(), expected);
    }
    // What is created through a link is in the real folder, and deleting the link does not touch
    // it.
    fs::write(path(r"union\dos.txt"), "dos").unwrap();
    check(
        "creado",
        fs::read_to_string(path(r"real\dos.txt")).unwrap(),
        "dos".into(),
    );
    check(
        "no es un archivo",
        fs::remove_file(path("entero")).is_err(),
        true,
    );
    check("borrar", fs::remove_dir(path("entero")).is_ok(), true);
    fs::create_dir(path("fuera")).unwrap();
    fs::rename(path("union"), path(r"fuera\union")).unwrap();
    check(
        "borrar todo",
        fs::remove_dir_all(path("fuera")).is_ok(),
        true,
    );
    check("sigue", fs::read_dir(path("real")).unwrap().count(), 3);
    fs::remove_dir_all(BASE).unwrap();
}

pub fn run() {
    unsafe {
        links();
        changes();
        animated();
        timers();
        processors();
        again();
        folders();
    }
    crate::finish("sistema");
}
