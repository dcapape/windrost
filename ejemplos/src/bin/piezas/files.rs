//! Los accesos directos (`IShellLink`) y las listas con los archivos de una carpeta
//! (`DlgDirList`), y los iconos del sistema a la vista en la ventana.

use crate::{Control, Handle, check, field, narrow, wide};
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::ptr::null;

type Pointer = *mut c_void;

#[repr(C)]
struct Id(u32, u16, u16, [u8; 8]);

/// `PROPERTYKEY`.
#[repr(C)]
struct Key(Id, u32);

const fn ole(first: u32) -> Id {
    Id(first, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46])
}

const SHELL_LINK: Id = ole(0x0002_1401);
const LINK_WIDE: Id = ole(0x0002_14F9);
const LINK_NARROW: Id = ole(0x0002_14EE);
const PERSIST_FILE: Id = ole(0x10B);
const PROPERTY_STORE: Id = Id(
    0x886D_8EEB,
    0x8CF2,
    0x4446,
    [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
);
/// `PKEY_AppUserModel_ID`.
static APPLICATION: Key = Key(
    Id(
        0x9F4C_2855,
        0x9F79,
        0x4B39,
        [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
    ),
    5,
);

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: u64, model: u32) -> i32;
    fn CoCreateInstance(
        class: *const Id,
        outer: u64,
        context: u32,
        id: *const Id,
        target: *mut Pointer,
    ) -> i32;
    fn CoTaskMemFree(block: *const u16);
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteExW(information: *mut Execute) -> i32;
    fn SHGetPathFromIDListW(list: Pointer, target: *mut u16) -> i32;
    fn ILFree(list: Pointer);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: Handle, time: u32) -> u32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn DlgDirListW(dialog: Handle, path: *mut u16, id: i32, label: i32, kind: u32) -> i32;
    fn DlgDirSelectExW(dialog: Handle, target: *mut u16, room: i32, id: i32) -> i32;
    fn DlgDirListComboBoxA(dialog: Handle, path: *mut u8, id: i32, label: i32, kind: u32) -> i32;
    fn DlgDirSelectComboBoxExA(dialog: Handle, target: *mut u8, room: i32, id: i32) -> i32;
    fn LoadIconW(instance: Handle, name: u64) -> Handle;
    fn GetWindowTextW(window: Handle, target: *mut u16, room: i32) -> i32;
}

/// `SHELLEXECUTEINFOW`.
#[repr(C)]
struct Execute {
    size: u32,
    mask: u32,
    window: Handle,
    verb: *const u16,
    file: *const u16,
    arguments: *const u16,
    folder: *const u16,
    show: i32,
    instance: u64,
    others: [u64; 5],
    process: Handle,
}

/// Llama a la función `$at` de un objeto.
macro_rules! call {
    ($object:expr, $at:expr $(, $value:expr => $kind:ty)*) => {{
        let object: Pointer = $object;
        // SAFETY: es la función de ese hueco de la interfaz, con sus parámetros.
        unsafe {
            let table = *(object as *const *const Pointer);
            let method: unsafe extern "system" fn(Pointer $(, $kind)*) -> i32 =
                std::mem::transmute(*table.add($at));
            method(object $(, $value)*)
        }
    }};
}

fn other(object: Pointer, id: &Id) -> Pointer {
    let mut found = std::ptr::null_mut();
    let result = call!(object, 0, id => *const Id, &mut found => *mut Pointer);
    check("la interfaz está", result, 0);
    found
}

fn new_link() -> Pointer {
    let mut link = std::ptr::null_mut();
    // SAFETY: los punteros son válidos durante la llamada.
    let result = unsafe { CoCreateInstance(&SHELL_LINK, 0, 1, &LINK_WIDE, &mut link) };
    check("se crea un acceso directo", result, 0);
    link
}

fn text(link: Pointer, at: usize) -> String {
    let mut text = [0u16; 300];
    call!(link, at, text.as_mut_ptr() => *mut u16, 300 => i32);
    narrow(&text)
}

/// Escribe uno con todo, lo lee con otro objeto y lo abre.
fn links(folder: &Path) {
    let program = std::env::current_exe().unwrap().display().to_string();
    let file = folder.join("Prueba ñ.lnk");
    let name = wide(&file.display().to_string());
    let link = new_link();
    for (at, value) in [
        (20, program.as_str()),
        (11, "código 7"),
        (7, "Una prueba con eñe"),
        (9, r"C:\Pruebas"),
    ] {
        let value = wide(value);
        check(
            "se pone un texto",
            call!(link, at, value.as_ptr() => *const u16),
            0,
        );
    }
    let icon = wide(r"%SystemRoot%\System32\shell32.dll");
    call!(link, 17, icon.as_ptr() => *const u16, -4 => i32);
    call!(link, 13, 0x0641 => u16);
    call!(link, 15, 3 => i32);

    let store = other(link, &PROPERTY_STORE);
    let application = wide("mi-os.Piezas");
    let value = [31, application.as_ptr() as u64, 0];
    let key = &APPLICATION;
    let result = call!(store, 6, key => *const Key, &value => *const [u64; 3]);
    check("se pone una propiedad", result, 0);
    check("se confirma", call!(store, 7), 0);
    call!(store, 2);

    let writer = other(link, &PERSIST_FILE);
    check("hay cambios", call!(writer, 4), 0);
    let result = call!(writer, 6, name.as_ptr() => *const u16, 1 => i32);
    check("se guarda", result, 0);
    check("ya no hay cambios", call!(writer, 4), 1);
    let mut current: *const u16 = null();
    call!(writer, 8, &mut current => *mut *const u16);
    // SAFETY: es un texto con su nulo, que hay que soltar.
    let found = unsafe {
        let length = (0..).take_while(|&at| *current.add(at) != 0).count();
        let found = String::from_utf16_lossy(std::slice::from_raw_parts(current, length));
        CoTaskMemFree(current);
        found
    };
    check("sabe su archivo", found, file.display().to_string());
    call!(writer, 2);
    check("se suelta entero", call!(link, 2), 0);

    let link = new_link();
    let reader = other(link, &PERSIST_FILE);
    let missing = wide(&folder.join("no está.lnk").display().to_string());
    let result = call!(reader, 5, missing.as_ptr() => *const u16, 0 => u32);
    check("el que no existe", result, 0x8007_0002_u32 as i32);
    let result = call!(reader, 5, name.as_ptr() => *const u16, 0 => u32);
    check("se lee", result, 0);
    call!(reader, 2);
    let mut path = [0u16; 300];
    let mut about = [0u8; 592];
    let result = call!(
        link, 3, path.as_mut_ptr() => *mut u16, 300 => i32,
        about.as_mut_ptr() => *mut u8, 0 => u32
    );
    check("da la ruta", (result, narrow(&path)), (0, program.clone()));
    // SAFETY: es un `WIN32_FIND_DATAW`.
    let size: u32 = unsafe { field(about.as_ptr() as u64, 32) };
    let real = fs::metadata(&program).unwrap().len() as u32;
    check("y lo que mide el archivo", size, real);
    check("argumentos", text(link, 10), "código 7".into());
    check("descripción", text(link, 6), "Una prueba con eñe".into());
    check("carpeta", text(link, 8), r"C:\Pruebas".into());
    let mut icon = [0u16; 300];
    let mut index = 0;
    call!(link, 16, icon.as_mut_ptr() => *mut u16, 300 => i32, &mut index => *mut i32);
    let expected = r"%SystemRoot%\System32\shell32.dll".to_string();
    check("icono", (narrow(&icon), index), (expected, -4));
    let (mut key, mut show) = (0u16, 0i32);
    call!(link, 12, &mut key => *mut u16);
    call!(link, 14, &mut show => *mut i32);
    check("teclas y ventana", (key, show), (0x0641, 3));

    let mut list = std::ptr::null_mut();
    call!(link, 4, &mut list => *mut Pointer);
    // SAFETY: es la lista que ha dado, y en `path` cabe una ruta.
    unsafe {
        SHGetPathFromIDListW(list, path.as_mut_ptr());
        ILFree(list);
    }
    check("da su lista", narrow(&path), program.clone());

    let store = other(link, &PROPERTY_STORE);
    let mut value = [0u64; 3];
    call!(store, 5, &APPLICATION => *const Key, &mut value => *mut [u64; 3]);
    // SAFETY: si es un texto, acaba en nulo.
    let found = unsafe { std::slice::from_raw_parts(value[1] as *const u16, 13) };
    check(
        "propiedad",
        (value[0], narrow(found)),
        (31, "mi-os.Piezas".into()),
    );
    // SAFETY: lo ha reservado el objeto.
    unsafe { CoTaskMemFree(value[1] as *const u16) };
    call!(store, 2);

    let old = other(link, &LINK_NARROW);
    let mut bytes = [0u8; 300];
    call!(old, 6, bytes.as_mut_ptr() => *mut u8, 300 => i32);
    let end = bytes.iter().position(|&byte| byte == 0).unwrap();
    let found = String::from_utf8_lossy(&bytes[..end]).into_owned();
    check("con letras de un byte", found, "Una prueba con eñe".into());
    call!(old, 2);

    // Con variables se guardan las dos formas.
    let path_with_variables = wide(r"%SystemRoot%\System32\shell32.dll");
    call!(link, 20, path_with_variables.as_ptr() => *const u16);
    let mut raw = [0u16; 300];
    call!(link, 3, raw.as_mut_ptr() => *mut u16, 300 => i32, 0 => u64, 4 => u32);
    let expected = r"%SystemRoot%\System32\shell32.dll".to_string();
    check("la ruta sin cambiar", narrow(&raw), expected);
    let whole = text_path(link).to_lowercase();
    check(
        "y la entera",
        whole.ends_with(r"\system32\shell32.dll") && !whole.contains('%'),
        true,
    );
    call!(link, 2);
    open(&name);
}

fn text_path(link: Pointer) -> String {
    let mut path = [0u16; 300];
    call!(link, 3, path.as_mut_ptr() => *mut u16, 300 => i32, 0 => u64, 0 => u32);
    narrow(&path)
}

/// El acceso directo abre este mismo programa, que acaba con el número que se le da.
fn open(name: &[u16]) {
    const KEEP_PROCESS: u32 = 0x40;
    let mut information = Execute {
        size: size_of::<Execute>() as u32,
        mask: KEEP_PROCESS,
        window: 0,
        verb: null(),
        file: name.as_ptr(),
        arguments: null(),
        folder: null(),
        show: 1,
        instance: 0,
        others: [0; 5],
        process: 0,
    };
    let mut code = 0;
    // SAFETY: la estructura es válida, y el proceso se cierra una vez.
    unsafe {
        check("se abre", ShellExecuteExW(&mut information), 1);
        WaitForSingleObject(information.process, 10_000);
        GetExitCodeProcess(information.process, &mut code);
        CloseHandle(information.process);
    }
    check("con sus argumentos", code, 7);
}

const LISTED: i32 = 60;
const LABEL: i32 = 61;
const COMBO: i32 = 62;

fn listed(list: &Control) -> Vec<String> {
    let count = list.send(0x18B, 0, 0);
    let read = |at| {
        let mut text = [0u16; 300];
        list.with(0x189, at as u64, &mut text);
        narrow(&text)
    };
    (0..count).map(read).collect()
}

fn folders(window: Handle, folder: &Path) {
    const DIRECTORIES: u32 = 0x10;
    const EXCLUSIVE: u32 = 0x8000;
    fs::create_dir(folder.join("Dentro")).unwrap();
    for name in ["uno.txt", "dos.txt", "tres.dat", "sin"] {
        fs::write(folder.join(name), name).unwrap();
    }
    const SORTED: u32 = 2;
    let area = [0, 0, 10, 10];
    let list = Control::new("ListBox", SORTED, area, window, LISTED as u64);
    let label = Control::new("Static", 0, area, window, LABEL as u64);
    let combo = Control::new("ComboBox", 0x103, [0, 0, 10, 90], window, COMBO as u64);

    let before = std::env::current_dir().unwrap();
    let here = folder.display().to_string();
    let mut path = wide(&format!(r"{here}\*.txt"));
    // SAFETY: los textos acaban en nulo y se dice cuánto cabe.
    unsafe {
        let done = DlgDirListW(window, path.as_mut_ptr(), LISTED, LABEL, DIRECTORIES);
        check("se llena la lista", done, 1);
        check("queda el patrón", narrow(&path), "*.txt".into());
        let expected = ["[..]", "[Dentro]", "dos.txt", "uno.txt"];
        check(
            "con las carpetas",
            listed(&list),
            expected.map(String::from).to_vec(),
        );
        let mut text = [0u16; 300];
        GetWindowTextW(label.0, text.as_mut_ptr(), 300);
        check("dice la carpeta", narrow(&text), here.clone());
        list.send(0x186, 1, 0);
        let is_folder = DlgDirSelectExW(window, text.as_mut_ptr(), 300, LISTED);
        check(
            "lo elegido",
            (is_folder, narrow(&text)),
            (1, r"Dentro\".into()),
        );
        list.send(0x186, 2, 0);
        let is_folder = DlgDirSelectExW(window, text.as_mut_ptr(), 300, LISTED);
        check(
            "un archivo",
            (is_folder, narrow(&text)),
            (0, "dos.txt".into()),
        );

        let mut path = *b"*.dat\0";
        let done = DlgDirListComboBoxA(window, path.as_mut_ptr(), COMBO, 0, 0);
        check(
            "se llena el desplegable",
            (done, combo.send(0x146, 0, 0)),
            (1, 1),
        );
        combo.send(0x14E, 0, 0);
        let mut text = [0u8; 20];
        DlgDirSelectComboBoxExA(window, text.as_mut_ptr(), 20, COMBO);
        check("lo elegido en él", &text[..9], b"tres.dat\0");
    }
    list.send(0x184, 0, 0);
    let all = wide(&format!(r"{here}\*"));
    list.send(0x18D, (DIRECTORIES | EXCLUSIVE) as u64, all.as_ptr() as u64);
    let expected = ["[..]", "[Dentro]"].map(String::from).to_vec();
    check("solo carpetas", listed(&list), expected);
    let file = wide(&format!(r"{here}\sin"));
    list.send(0x196, 0, file.as_ptr() as u64);
    check(
        "LB_ADDFILE",
        listed(&list).last().cloned(),
        Some("sin".into()),
    );
    std::env::set_current_dir(before).unwrap();
    [list, label, combo].into_iter().for_each(Control::destroy);
}

/// Los iconos de aviso, uno al lado de otro.
fn icons(window: Handle) {
    const ICON: u32 = 3;
    const SET_ICON: u32 = 0x170;
    for (at, name) in [32513, 32514, 32515, 32516, 32518].into_iter().enumerate() {
        let area = [500 + 44 * at as i32, 26, 32, 32];
        let place = Control::new("Static", ICON, area, window, 70 + at as u64);
        // SAFETY: es el número de un icono del sistema.
        let icon = unsafe { LoadIconW(0, name) };
        place.send(SET_ICON, icon, 0);
    }
}

pub fn build(window: Handle) {
    // SAFETY: no lleva punteros.
    unsafe { CoInitializeEx(0, 2) };
    let folder = std::env::temp_dir().join("piezas de prueba");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    println!("accesos directos");
    links(&folder);
    println!("listas de archivos");
    fs::remove_file(folder.join("Prueba ñ.lnk")).unwrap();
    folders(window, &folder);
    let _ = fs::remove_dir_all(&folder);
    icons(window);
}

const FILE_DIALOG_2: Id = Id(
    0x6174_4FC7,
    0x85B5,
    0x4791,
    [0xA9, 0xB0, 0x27, 0x22, 0x76, 0x30, 0x9B, 0x13],
);
const OPEN_DIALOG: Id = Id(
    0xDC1C_5A9C,
    0xE88A,
    0x4DDE,
    [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
);
const ITEM: Id = Id(
    0x4382_6D1E,
    0xE718,
    0x42EE,
    [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
);

/// `IFileDialog2`: un cuadro que no deja salir de una carpeta y con otro texto en «Cancelar».
pub fn second_dialog() {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHCreateItemFromParsingName(
            path: *const u16,
            context: u64,
            id: *const Id,
            target: *mut Pointer,
        ) -> i32;
    }
    let folder = Path::new(r"C:\Pruebas\raíz");
    fs::create_dir_all(folder.join("dentro")).unwrap();
    fs::write(folder.join("uno.txt"), "uno").unwrap();
    let mut dialog = std::ptr::null_mut();
    let mut root = std::ptr::null_mut();
    let path = wide(&folder.display().to_string());
    // SAFETY: los punteros son válidos durante cada llamada.
    unsafe {
        CoInitializeEx(0, 2);
        let made = CoCreateInstance(&OPEN_DIALOG, 0, 1, &FILE_DIALOG_2, &mut dialog);
        check("hay IFileDialog2", made, 0);
        SHCreateItemFromParsingName(path.as_ptr(), 0, &ITEM, &mut root);
    }
    let client = Id(1, 2, 3, [4; 8]);
    check("sin nada que olvidar", call!(dialog, 25) < 0, true);
    check("para qué es", call!(dialog, 24, &client => *const Id), 0);
    check("se olvida", call!(dialog, 25), 0);
    let label = wide("Mejor no");
    check(
        "el botón",
        call!(dialog, 27, label.as_ptr() => *const u16),
        0,
    );
    check("la raíz", call!(dialog, 28, root => Pointer), 0);
    println!("eligiendo");
    let result = call!(dialog, 3, 0 => u64);
    println!("cuadro nuevo cerrado: {result:#x}");
    let mut item = std::ptr::null_mut();
    if call!(dialog, 20, &mut item => *mut Pointer) == 0 {
        let mut name: *const u16 = null();
        const PATH: u32 = 0x8005_8000;
        call!(item, 5, PATH => u32, &mut name => *mut *const u16);
        // SAFETY: es un texto con su nulo, que hay que soltar.
        unsafe {
            let length = (0..).take_while(|&at| *name.add(at) != 0).count();
            let name = std::slice::from_raw_parts(name, length);
            println!("elegido: {}", String::from_utf16_lossy(name));
        }
        call!(item, 2);
    }
    call!(root, 2);
    check("se suelta el cuadro", call!(dialog, 2), 0);
}
