//! What kept some of the most used programs from starting: functions where they were not expected,
//! more DLLs than fitted and DLLs that were missing.

use crate::{check, hex, read, wide};
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::{env, fs, thread};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ActivateActCtx(context: u64, cookie: *mut u64) -> i32;
    fn CreateActCtxW(request: *const Request) -> u64;
    fn DeactivateActCtx(flags: u32, cookie: u64) -> i32;
    fn GetLastError() -> u32;
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn LoadLibraryW(name: *const u16) -> u64;
    fn QueryActCtxW(
        flags: u32,
        handle: u64,
        part: u64,
        class: u32,
        target: *mut [u64; 2],
        size: usize,
        written: *mut usize,
    ) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegGetValueW(
        root: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: u64,
        target: *mut u16,
        size: *mut u32,
    ) -> u32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWindowExW(
        extra: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        menu: u64,
        instance: u64,
        parameter: u64,
    ) -> u64;
    fn DestroyWindow(window: u64) -> i32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoCreateInstance(
        class: *const Guid,
        outer: u64,
        context: u32,
        id: *const Guid,
        object: *mut u64,
    ) -> i32;
    fn CoInitializeEx(reserved: u64, model: u32) -> i32;
}

#[link(name = "msi", kind = "raw-dylib")]
unsafe extern "system" {
    fn MsiEnumProductsW(index: u32, target: *mut u16) -> u32;
    fn MsiGetProductInfoW(
        product: *const u16,
        property: *const u16,
        target: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn MsiQueryProductStateW(product: *const u16) -> i32;
}

#[link(name = "traffic", kind = "raw-dylib")]
unsafe extern "system" {
    fn TcRegisterClient(version: u32, context: u64, handlers: u64, client: *mut u64) -> u32;
}

#[link(name = "windowscodecs", kind = "raw-dylib")]
unsafe extern "system" {
    fn WICConvertBitmapSource(wanted: *const [u8; 16], source: u64, target: *mut u64) -> i32;
}

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `ACTCTXW`.
#[repr(C)]
struct Request {
    size: u32,
    flags: u32,
    source: *const u16,
    processor: u16,
    language: u16,
    folder: *const u16,
    resource: u64,
    application: *const u16,
    module: u64,
}

pub unsafe fn run() {
    unsafe {
        // The first one: nobody has loaded `comctl32.dll` yet.
        controls();
        contexts();
        waits();
        many_libraries();
        folders();
        taskbar();
        products();
        absent();
    }
}

/// A progress bar exists for whoever asks for the new controls, without loading their DLL.
unsafe fn controls() {
    const CLASS_NOT_FOUND: u32 = 1407;
    let manifest = env::temp_dir().join("controls.manifest");
    let text = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>"#;
    fs::write(&manifest, text).unwrap();
    let source = wide(manifest.to_str().unwrap());
    let request = Request {
        size: size_of::<Request>() as u32,
        flags: 0,
        source: source.as_ptr(),
        processor: 0,
        language: 0,
        folder: null(),
        resource: 0,
        application: null(),
        module: 0,
    };
    unsafe {
        let library = wide("comctl32.dll");
        check("comctl32 sin cargar", GetModuleHandleW(library.as_ptr()), 0);
        let create = || {
            let class = wide("msctls_progress32");
            CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 50, 10, 0, 0, 0, 0)
        };
        let window = create();
        let found = (window, GetLastError());
        check("barra sin pedirla", found, (0, CLASS_NOT_FOUND));
        let context = CreateActCtxW(&request);
        let mut cookie = 0;
        check("contexto", ActivateActCtx(context, &mut cookie), 1);
        let window = create();
        check("barra pedida en el manifiesto", window != 0, true);
        DestroyWindow(window);
        DeactivateActCtx(0, cookie);
    }
    let _ = fs::remove_file(manifest);
}

/// The context with which the DLL of an address was loaded: none, and not the address.
unsafe fn contexts() {
    const OF_ADDRESS: u32 = 0x10;
    const BASIC: u32 = 1;
    let mut answer = [7; 2];
    unsafe {
        let address = run as *const () as u64;
        let done = QueryActCtxW(OF_ADDRESS, address, 0, BASIC, &mut answer, 16, null_mut());
        check("contexto de una dirección", (done, answer[0]), (1, 0));
        let mut cookie = 0;
        check("se activa", ActivateActCtx(answer[0], &mut cookie), 1);
        check("y se desactiva", DeactivateActCtx(0, cookie), 1);
    }
}

/// `WaitOnAddress` is not in `kernel32.dll`. In `kernelbase.dll` it is, with all the others.
unsafe fn waits() {
    const TIMED_OUT: u32 = 1460;
    unsafe {
        let [kernel, base, set] = [
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-synch-l1-2-0.dll",
        ]
        .map(|name| GetModuleHandleW(wide(name).as_ptr()));
        let has = |module, name: &[u8]| GetProcAddress(module, name.as_ptr()) != 0;
        check("kernelbase siempre está", base != 0 && base != kernel, true);
        check("es la de los nombres virtuales", set == base, true);
        check("espera en kernel32", has(kernel, b"WaitOnAddress\0"), false);
        check(
            "despierta en kernel32",
            has(kernel, b"WakeByAddressAll\0"),
            false,
        );
        check(
            "despierta en kernelbase",
            has(base, b"WakeByAddressAll\0"),
            true,
        );
        check(
            "lo demás es lo de kernel32",
            GetProcAddress(base, b"CreateFileW\0".as_ptr()),
            GetProcAddress(kernel, b"CreateFileW\0".as_ptr()),
        );
        check("lo que no existe", has(base, b"NoExiste\0"), false);
        type Wait = unsafe extern "system" fn(*const u32, *const u32, usize, u32) -> i32;
        let wait = GetProcAddress(base, b"WaitOnAddress\0".as_ptr());
        if wait != 0 {
            let wait: Wait = std::mem::transmute(wait);
            let (value, other) = (1, 2);
            check("valor distinto", wait(&value, &other, 4, 10), 1);
            let done = wait(&value, &value, 4, 10);
            check("se acaba el tiempo", (done, GetLastError()), (0, TIMED_OUT));
        }
    }
}

/// More DLLs with their own memory for each thread than fitted in the first table, while another
/// thread is using its own.
unsafe fn many_libraries() {
    const MANY: usize = 300;
    let library = r"C:\Pruebas\dll_service.dll";
    check("con memoria de hilo", has_thread_memory(library), true);
    let folder = env::temp_dir().join("many_libraries");
    fs::create_dir_all(&folder).unwrap();
    let (ask, asked) = mpsc::channel::<()>();
    let (answer, answered) = mpsc::channel();
    let other = thread::spawn(move || {
        let count = |_| {
            thread_memory(|value| {
                *value += 1;
                *value
            })
        };
        asked
            .iter()
            .map(count)
            .for_each(|one| answer.send(one).unwrap());
    });
    let mut ask_other = || {
        ask.send(()).unwrap();
        answered.recv().unwrap()
    };
    let first = ask_other();
    let mut loaded = 0;
    for index in 0..MANY {
        let copy = folder.join(format!("copy{index}.dll"));
        fs::copy(library, &copy).unwrap();
        let name = wide(copy.to_str().unwrap());
        loaded += (unsafe { LoadLibraryW(name.as_ptr()) } != 0) as usize;
    }
    check("muchas DLL", loaded, MANY);
    check("el otro hilo sigue", (first, ask_other()), (1, 2));
    let fresh = thread::spawn(|| thread_memory(|value| *value)).join();
    check("y uno nuevo", fresh.ok(), Some(0));
    drop(ask);
    check("y termina", other.join().is_ok(), true);
    // They are in use until this program ends.
    let _ = fs::remove_dir_all(folder);
}

fn thread_memory<T>(use_it: impl FnOnce(&mut u32) -> T) -> T {
    thread_local! {
        static VALUE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    VALUE.with(|cell| {
        let mut value = cell.get();
        let result = use_it(&mut value);
        cell.set(value);
        result
    })
}

/// Whether a DLL has the table with what each thread needs of its own.
fn has_thread_memory(path: &str) -> bool {
    const TABLE: usize = 9;
    let data = fs::read(path).unwrap_or_default();
    let number = |at: usize| {
        let bytes = data.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
    };
    let table = number(0x3C).and_then(|header| number(header + 24 + 112 + TABLE * 8));
    table.is_some_and(|table| table != 0)
}

/// The folders of the programs, which some installers look for in the registry.
unsafe fn folders() {
    const LOCAL_MACHINE: u64 = 0xFFFF_FFFF_8000_0002;
    const TEXT: u32 = 2;
    let path = wide(r"SOFTWARE\Microsoft\Windows\CurrentVersion");
    for (name, expected) in [
        ("ProgramFilesDir", r"C:\Program Files"),
        ("CommonFilesDir", r"C:\Program Files\Common Files"),
        ("ProgramFilesDir (x86)", r"C:\Program Files (x86)"),
    ] {
        let (wide_name, mut text, mut size) = (wide(name), [0; 260], 520);
        let found = unsafe {
            let (path, name) = (path.as_ptr(), wide_name.as_ptr());
            let target = text.as_mut_ptr();
            let status = RegGetValueW(LOCAL_MACHINE, path, name, TEXT, 0, target, &mut size);
            (status, read(text.as_ptr()))
        };
        check(name, found, (0, expected.into()));
    }
}

unsafe fn taskbar() {
    const IN_PROCESS: u32 = 1;
    /// After the three of every object.
    const INITIALIZE: usize = 3;
    const SET_PROGRESS: usize = 9;
    let rest = [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90];
    let class = Guid(0x56FD_F344, 0xFD6D, 0x11D0, rest);
    let id = Guid(
        0xEA1A_FB91,
        0x9E28,
        0x4B86,
        [0x90, 0xE9, 0x9E, 0x9F, 0x8A, 0x5E, 0xEF, 0xAF],
    );
    unsafe {
        CoInitializeEx(0, 2);
        let mut object = 0;
        let status = CoCreateInstance(&class, 0, IN_PROCESS, &id, &mut object);
        check("barra de tareas", hex(status as u32), hex(0));
        if object != 0 {
            let table = *(object as *const *const u64);
            let start: extern "system" fn(u64) -> i32 = std::mem::transmute(*table.add(INITIALIZE));
            check("se prepara", start(object), 0);
            let set: extern "system" fn(u64, u64, u64, u64) -> i32 =
                std::mem::transmute(*table.add(SET_PROGRESS));
            check("admite el progreso", set(object, 0, 1, 2), 0);
        }
    }
}

unsafe fn products() {
    const INVALID_PARAMETER: u32 = 87;
    const NO_MORE_ITEMS: u32 = 259;
    const UNKNOWN_PRODUCT: u32 = 1605;
    let unknown = wide("{00000000-1111-2222-3333-444444444444}");
    let wrong = wide("nada");
    let property = wide("VersionString");
    unsafe {
        let ask = |product: &[u16]| {
            let (mut text, mut size) = ([0; 40], 40);
            let target = text.as_mut_ptr();
            MsiGetProductInfoW(product.as_ptr(), property.as_ptr(), target, &mut size)
        };
        check("producto sin instalar", ask(&unknown), UNKNOWN_PRODUCT);
        check("producto mal escrito", ask(&wrong), INVALID_PARAMETER);
        check("su estado", MsiQueryProductStateW(unknown.as_ptr()), -1);
        let mut code = [0; 39];
        let status = MsiEnumProductsW(5000, code.as_mut_ptr());
        check("no hay tantos", status, NO_MORE_ITEMS);
        // Some ask for it by its number.
        let library = GetModuleHandleW(wide("msi.dll").as_ptr());
        let numbered = GetProcAddress(library, 70 as *const u8);
        let named = GetProcAddress(library, b"MsiGetProductInfoW\0".as_ptr());
        check("por su número", numbered != 0 && numbered == named, true);
    }
}

unsafe fn absent() {
    const OPEN_FAILED: u32 = 110;
    const E_INVALIDARG: u32 = 0x8007_0057;
    unsafe {
        let mut client = 0;
        let status = TcRegisterClient(2, 0, 0, &mut client);
        check("sin prioridad en la red", status, OPEN_FAILED);
        let mut made = 1;
        let status = WICConvertBitmapSource(null(), 0, &mut made);
        let found = (hex(status as u32), made);
        check("sin imagen", found, (hex(E_INVALIDARG), 0));
    }
}
