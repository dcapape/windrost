//! `GetOpenFileName` and `GetSaveFileName`.

use crate::*;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

/// `OPENFILENAMEW`; with single-byte texts it is the same.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Asked {
    size: u32,
    owner: Handle,
    instance: Handle,
    filter: u64,
    custom_filter: u64,
    custom_size: u32,
    filter_index: u32,
    file: u64,
    file_size: u32,
    title: u64,
    title_size: u32,
    folder: u64,
    caption: u64,
    flags: u32,
    file_offset: u16,
    extension_offset: u16,
    extension: u64,
    data: u64,
    hook: Option<Hook>,
    template: u64,
    reserved: [u64; 1],
    reserved_number: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(asked: *mut Asked) -> i32;
    fn GetSaveFileNameW(asked: *mut Asked) -> i32;
    fn GetOpenFileNameA(asked: *mut Asked) -> i32;
    fn GetFileTitleW(path: *const u16, title: *mut u16, size: u16) -> i16;
}

mod flag {
    pub const READ_ONLY: u32 = 0x1;
    pub const OVERWRITE: u32 = 0x2;
    pub const HIDE_READ_ONLY: u32 = 0x4;
    pub const KEEP_FOLDER: u32 = 0x8;
    pub const HOOK: u32 = 0x20;
    pub const NO_VALIDATE: u32 = 0x100;
    pub const MULTIPLE: u32 = 0x200;
    pub const PATH_EXISTS: u32 = 0x800;
    pub const FILE_EXISTS: u32 = 0x1000;
    pub const CREATE: u32 = 0x2000;
    pub const NO_READ_ONLY: u32 = 0x8000;
    pub const EXPLORER: u32 = 0x8_0000;
}

const ZERO: Asked = Asked {
    size: size_of::<Asked>() as u32,
    owner: 0,
    instance: 0,
    filter: 0,
    custom_filter: 0,
    custom_size: 0,
    filter_index: 0,
    file: 0,
    file_size: 0,
    title: 0,
    title_size: 0,
    folder: 0,
    caption: 0,
    flags: 0,
    file_offset: 0,
    extension_offset: 0,
    extension: 0,
    data: 0,
    hook: None,
    template: 0,
    reserved: [0],
    reserved_number: 0,
    flags_ex: 0,
};

const FILTER: &str = "Textos\0*.txt\0Imágenes\0*.png;*.bmp\0Todos\0*.*\0";

mod cdm {
    pub const SPEC: u32 = 0x464;
    pub const FILE: u32 = 0x465;
    pub const FOLDER: u32 = 0x466;
    pub const SET_TEXT: u32 = 0x468;
}
const NAME: u64 = 0x480;

thread_local! {
    pub static STEPS: RefCell<Vec<Vec<u16>>> = const { RefCell::new(Vec::new()) };
    pub static ANSWER: Cell<u64> = const { Cell::new(0) };
    /// Timer ticks without anything happening.
    pub static QUIET: Cell<u32> = const { Cell::new(0) };
    static LAST_ASKED: Cell<Handle> = const { Cell::new(0) };
    static REFUSE: Cell<bool> = const { Cell::new(false) };
}

pub fn base() -> PathBuf {
    let own = format!("mi-os {}", std::process::id());
    std::env::temp_dir().join(own).join("mi-os cuadros")
}

/// The paths, without the part that changes from one system to another.
pub fn short(path: &str) -> String {
    let base = base();
    let path = path.replace(&base.display().to_string(), "<base>");
    let above = base.parent().unwrap_or(&base).display().to_string();
    path.replace(&above, "<encima>")
}

fn given(dialog: Handle, message: u32) -> String {
    let mut text = [0u16; 400];
    // SAFETY: what is stated fits.
    let count = unsafe { SendMessageW(dialog, message, 400, text.as_mut_ptr() as u64) } as i32;
    match count {
        ..0 => format!("({count})"),
        _ => format!("«{}»", short(&narrow(&text))),
    }
}

/// Answers the question that the dialog box has open.
pub unsafe fn answer(dialog: Handle) {
    const CLICK_BUTTON: u32 = 0x466;
    // SAFETY: no llevan punteros.
    unsafe {
        let asked = GetLastActivePopup(dialog);
        if asked != dialog && asked != 0 && IsWindow(asked) != 0 {
            QUIET.set(0);
            // The first time the answer is chosen; if it is still open, it is just a notice.
            if LAST_ASKED.replace(asked) != asked {
                hide(asked);
                println!("    pregunta");
                match GetDlgItem(asked, ANSWER.get() as i32) {
                    // This is how the buttons of a `TaskDialog` are pressed, which is what Windows
                    // uses.
                    0 => SendMessageW(asked, CLICK_BUTTON, ANSWER.get(), 0),
                    _ => PostMessageW(asked, COMMAND, ANSWER.get(), 0) as u64,
                };
            } else {
                PostMessageW(asked, COMMAND, OK, 0);
            }
        }
    }
}

/// Types the next name and presses the accept button. When there are none left, it cancels.
unsafe fn step(dialog: Handle) {
    QUIET.set(0);
    let next = STEPS.with_borrow_mut(|steps| match steps.len() {
        0 => None,
        _ => Some(steps.remove(0)),
    });
    // SAFETY: the text lives until it returns.
    unsafe {
        match next {
            Some(text) => {
                println!("   se escribe «{}»", short(&narrow(&text)));
                SendMessageW(dialog, cdm::SET_TEXT, NAME, text.as_ptr() as u64);
                PostMessageW(dialog, COMMAND, OK, 0);
            }
            None => {
                println!("   se cancela");
                PostMessageW(dialog, COMMAND, CANCEL, 0);
            }
        }
    }
}

unsafe extern "system" fn hook(window: Handle, message: u32, _: u64, l: u64) -> u64 {
    const POLL: u64 = 5;
    // SAFETY: it is the data that Windows sends.
    unsafe {
        let dialog = GetParent(window);
        match message {
            INIT_DIALOG => {
                hide(dialog);
                println!("  empieza");
                SetTimer(window, POLL, 40, 0);
            }
            TIMER => {
                answer(dialog);
                // What is typed takes a while to be handled: it waits until it is idle.
                if QUIET.replace(QUIET.get() + 1) == 5 {
                    step(dialog);
                }
            }
            NOTIFY => {
                let code = ((l + 16) as *const i32).read();
                QUIET.set(0);
                // CDN_SELCHANGE arrives when the list is filled, and exactly when is not defined.
                match code {
                    -601 => {
                        hide(dialog);
                        println!("    listo");
                    }
                    -602 => {}
                    -603 => println!("    carpeta: {}", given(dialog, cdm::FOLDER)),
                    -606 => {
                        println!(
                            "    aceptar: {} {}",
                            given(dialog, cdm::SPEC),
                            given(dialog, cdm::FILE)
                        );
                        if REFUSE.replace(false) {
                            // DWLP_MSGRESULT.
                            SetWindowLongPtrW(window, 0, 1);
                            return 1;
                        }
                    }
                    _ => println!("    aviso {code}"),
                }
            }
            _ => {}
        }
        0
    }
}

/// What the chosen path takes up, with its null.
fn narrow_length(asked: &Asked, title: &[u16]) -> usize {
    asked.file_offset as usize + narrow(title).encode_utf16().count() + 1
}

struct Case {
    name: &'static str,
    save: bool,
    flags: u32,
    file: &'static str,
    index: u32,
    extension: &'static str,
    typed: &'static [&'static str],
}

const PLAIN: Case = Case {
    name: "",
    save: false,
    flags: 0,
    file: "",
    index: 1,
    extension: "",
    typed: &[],
};

fn try_case(case: &Case, room: u32) {
    println!("{}", case.name);
    let filter = wide(FILTER);
    let folder = wide(&base().display().to_string());
    let extension = wide(case.extension);
    let mut file = vec![0u16; 1000];
    for (target, unit) in file.iter_mut().zip(wide(case.file)) {
        *target = unit;
    }
    let mut title = [0u16; 100];
    STEPS.set(
        case.typed
            .iter()
            .map(|text| wide(&text.replace("<base>", &base().display().to_string())))
            .collect(),
    );
    let mut asked = Asked {
        filter: filter.as_ptr() as u64,
        filter_index: case.index,
        file: file.as_mut_ptr() as u64,
        file_size: room,
        title: title.as_mut_ptr() as u64,
        title_size: 100,
        folder: folder.as_ptr() as u64,
        flags: case.flags | flag::HOOK | flag::EXPLORER,
        extension: if case.extension.is_empty() {
            0
        } else {
            extension.as_ptr() as u64
        },
        hook: Some(hook),
        ..ZERO
    };
    // SAFETY: everything it carries lives until it returns.
    let result = unsafe {
        match case.save {
            true => GetSaveFileNameW(&mut asked),
            false => GetOpenFileNameW(&mut asked),
        }
    };
    println!("  = {result} {}", error());
    if room < 100 {
        // It leaves in the first two bytes how much is needed, which depends on the folder.
        println!(
            "  {}",
            file[0] as usize == narrow_length(&asked, &title) && file[1] == 0
        );
    } else if result != 0 {
        let end = file.windows(2).position(|pair| pair == [0, 0]).unwrap_or(0);
        let all = String::from_utf16_lossy(&file[..end]).replace('\0', "|");
        println!("  «{}»", short(&all));
        // From the end, since what comes before changes from one system to another.
        let length = narrow(&file).encode_utf16().count() as i32;
        let from_end = |at: u16| if at == 0 { 0 } else { at as i32 - length };
        println!(
            "  {} {} filtro {} señales {:#x} «{}»",
            from_end(asked.file_offset),
            from_end(asked.extension_offset),
            asked.filter_index,
            asked.flags,
            narrow(&title)
        );
    } else {
        println!(
            "  queda {:?}",
            narrow(&file).chars().take(20).collect::<String>()
        );
    }
}

/// The files it is tested with.
pub fn prepare() {
    let base = base();
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("dentro")).unwrap();
    std::fs::create_dir_all(base.join("vacía")).unwrap();
    for name in [
        "uno.txt",
        "dos.txt",
        "foto.png",
        "sin",
        "dentro/tres.txt",
        "tres.tar.txt",
    ] {
        std::fs::write(base.join(name), name).unwrap();
    }
}

pub fn compare() {
    prepare();
    ANSWER.set(6);
    let must_exist = flag::PATH_EXISTS | flag::FILE_EXISTS;
    for case in [
        Case {
            name: "cancelar",
            ..PLAIN
        },
        Case {
            name: "un nombre",
            typed: &["uno.txt"],
            ..PLAIN
        },
        Case {
            name: "sin extensión, existe con la del filtro",
            flags: must_exist,
            typed: &["uno"],
            ..PLAIN
        },
        Case {
            name: "sin extensión, con otra por omisión",
            extension: "txt",
            typed: &["uno"],
            ..PLAIN
        },
        Case {
            name: "no existe y da igual",
            typed: &["nuevo"],
            ..PLAIN
        },
        Case {
            name: "no existe y da igual, con extensión",
            extension: "txt",
            typed: &["nuevo"],
            ..PLAIN
        },
        Case {
            name: "otra extensión",
            extension: "txt",
            typed: &["foto.png"],
            ..PLAIN
        },
        Case {
            name: "no existe",
            flags: must_exist,
            typed: &["nada", "foto.png"],
            ..PLAIN
        },
        Case {
            name: "carpeta que no existe",
            flags: must_exist,
            typed: &["nada\\uno.txt"],
            ..PLAIN
        },
        Case {
            name: "cambiar de carpeta",
            typed: &["dentro", "tres.txt"],
            ..PLAIN
        },
        Case {
            name: "subir",
            typed: &["dentro\\", "..\\uno.txt"],
            ..PLAIN
        },
        Case {
            name: "ruta relativa",
            typed: &["dentro\\tres.txt"],
            ..PLAIN
        },
        Case {
            name: "ruta entera",
            typed: &["<base>\\dentro\\tres.txt"],
            ..PLAIN
        },
        Case {
            name: "con comillas",
            typed: &["\"uno.txt\""],
            ..PLAIN
        },
        Case {
            name: "filtro escrito",
            typed: &["*.png", "foto.png"],
            ..PLAIN
        },
        Case {
            name: "varios",
            flags: flag::MULTIPLE,
            typed: &["\"uno.txt\" \"dos.txt\""],
            ..PLAIN
        },
        Case {
            name: "varios, uno solo",
            flags: flag::MULTIPLE,
            typed: &["uno.txt"],
            ..PLAIN
        },
        Case {
            name: "nombre inicial",
            file: "dos.txt",
            index: 2,
            ..PLAIN
        },
        Case {
            name: "sin nada escrito",
            typed: &["", "uno.txt"],
            ..PLAIN
        },
        Case {
            name: "letras que no valen",
            typed: &["u?o:<>.txt", "uno.txt"],
            ..PLAIN
        },
        Case {
            name: "sin comprobar",
            flags: flag::NO_VALIDATE,
            typed: &["u?o.txt"],
            ..PLAIN
        },
        Case {
            name: "dos puntos",
            extension: "txt",
            typed: &["tres.tar"],
            ..PLAIN
        },
        Case {
            name: "punto al final",
            extension: "txt",
            typed: &["sin."],
            ..PLAIN
        },
        Case {
            name: "crear",
            flags: flag::CREATE | flag::PATH_EXISTS,
            typed: &["nuevo.txt"],
            ..PLAIN
        },
        Case {
            name: "solo lectura",
            flags: flag::READ_ONLY,
            typed: &["uno.txt"],
            ..PLAIN
        },
        Case {
            name: "guardar",
            save: true,
            extension: "txt",
            typed: &["nuevo"],
            ..PLAIN
        },
        Case {
            name: "guardar sin extensión",
            save: true,
            typed: &["nuevo"],
            ..PLAIN
        },
        Case {
            name: "guardar con otra",
            save: true,
            extension: "txt",
            typed: &["nuevo.dat"],
            ..PLAIN
        },
        Case {
            name: "guardar con otro filtro",
            save: true,
            index: 2,
            extension: "txt",
            typed: &["nuevo"],
            ..PLAIN
        },
        Case {
            name: "guardar encima",
            save: true,
            flags: flag::OVERWRITE,
            extension: "txt",
            typed: &["uno"],
            ..PLAIN
        },
        Case {
            name: "guardar encima sin preguntar",
            save: true,
            extension: "txt",
            typed: &["uno"],
            ..PLAIN
        },
        Case {
            name: "guardar donde no hay carpeta",
            save: true,
            flags: flag::PATH_EXISTS,
            typed: &["nada\\uno.txt"],
            ..PLAIN
        },
    ] {
        try_case(&case, 1000);
    }
    ANSWER.set(7);
    try_case(
        &Case {
            name: "no guardar encima",
            save: true,
            flags: flag::OVERWRITE | flag::HIDE_READ_ONLY,
            typed: &["uno.txt", "nuevo.txt"],
            ..PLAIN
        },
        1000,
    );
    REFUSE.set(true);
    try_case(
        &Case {
            name: "el programa se niega",
            flags: flag::NO_READ_ONLY | flag::KEEP_FOLDER,
            typed: &["uno.txt", "dos.txt"],
            ..PLAIN
        },
        1000,
    );
    try_case(
        &Case {
            name: "no cabe",
            typed: &["uno.txt"],
            ..PLAIN
        },
        6,
    );
    try_case(
        &Case {
            name: "no guardar encima, sin comprobar",
            save: true,
            flags: flag::OVERWRITE | flag::HIDE_READ_ONLY | flag::NO_VALIDATE,
            typed: &["uno.txt", "nuevo.txt"],
            ..PLAIN
        },
        1000,
    );
    try_case(
        &Case {
            name: "tiene que existir, sin comprobar",
            flags: must_exist | flag::NO_VALIDATE,
            typed: &["no está.txt", "uno.txt"],
            ..PLAIN
        },
        1000,
    );
    try_case(
        &Case {
            name: "nombre inicial que no vale",
            file: "a|b?.txt",
            ..PLAIN
        },
        1000,
    );

    println!("sin cuadro");
    let mut wrong = Asked { size: 10, ..ZERO };
    // SAFETY: the structures are valid.
    unsafe {
        println!("  {} {}", GetOpenFileNameW(&mut wrong), error());
        println!("  {} {}", GetOpenFileNameA(&mut wrong), error());
        for path in [
            r"C:\a\b\uno.txt",
            "uno.txt",
            r"C:\a\",
            "",
            r"C:\a\sin",
            r"..\x.y.z",
        ] {
            let path_units = wide(path);
            let mut title = [0u16; 40];
            let result = GetFileTitleW(path_units.as_ptr(), title.as_mut_ptr(), 40);
            let small = GetFileTitleW(path_units.as_ptr(), [0; 3].as_mut_ptr(), 3);
            println!("  «{path}»: {result} {small} «{}»", narrow(&title));
        }
    }
    clean();
}

pub fn clean() {
    let base = base();
    let _ = std::fs::remove_dir_all(base.parent().unwrap_or(&base));
}

pub fn interactive(arguments: &[&str]) {
    let save = arguments.first() == Some(&"save");
    let filter = wide("Textos (*.txt)\0*.txt\0Imágenes\0*.png;*.bmp\0Todos los archivos\0*.*\0");
    let mut file = vec![0u16; 4000];
    let extension = wide("txt");
    let mut asked = Asked {
        filter: filter.as_ptr() as u64,
        filter_index: 3,
        file: file.as_mut_ptr() as u64,
        file_size: 4000,
        flags: flag::EXPLORER
            | flag::OVERWRITE
            | flag::PATH_EXISTS
            | if save {
                flag::HIDE_READ_ONLY
            } else {
                flag::FILE_EXISTS | flag::MULTIPLE | flag::HIDE_READ_ONLY
            },
        extension: extension.as_ptr() as u64,
        ..ZERO
    };
    println!("cuadro de {}", if save { "guardar" } else { "abrir" });
    // SAFETY: everything it carries lives until it returns.
    let result = unsafe {
        match save {
            true => GetSaveFileNameW(&mut asked),
            false => GetOpenFileNameW(&mut asked),
        }
    };
    let end = file.windows(2).position(|pair| pair == [0, 0]).unwrap_or(0);
    let all = String::from_utf16_lossy(&file[..end]).replace('\0', "|");
    println!(
        "{result} {}: «{all}», filtro {}",
        error(),
        asked.filter_index
    );
}
