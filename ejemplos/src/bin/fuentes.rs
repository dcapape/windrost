//! Test of the font pack and of `fontview.exe`. Only on windrost: it installs a font in the system.
//!
//! It asks for the fonts of the pack with GDI, DirectWrite and GDI+, puts another one and removes it,
//! and opens the viewer for `cargo xtask test` to go through its pages.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::time::Duration;
use std::{fs, thread};

const VIEWER: &str = r"C:\Windows\System32\fontview.exe";
const FOLDER: &str = r"C:\Windows\Fonts";
const COPY: &str = r"C:\Temp\Mi fuente.ttf";
const INSTALLED: &str = r"C:\Windows\Fonts\Mi fuente.ttf";

/// What programs ask for, and the one that gives its widths.
const SUBSTITUTES: [(&str, &str); 3] = [
    ("Calibri", "Carlito"),
    ("Cambria", "Caladea"),
    ("Georgia", "Gelasio"),
];

/// `LOGFONTW`.
#[repr(C)]
#[derive(Clone, Copy)]
struct LogFont {
    sizes: [i32; 5],
    options: [u8; 8],
    name: [u16; 32],
}

#[repr(C)]
#[derive(Default)]
struct Size {
    width: i32,
    height: i32,
}

type Found = unsafe extern "system" fn(*const LogFont, *const c_void, u32, isize) -> i32;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: usize) -> usize;
    fn CreateFontIndirectW(font: *const LogFont) -> usize;
    fn SelectObject(context: usize, object: usize) -> usize;
    fn GetTextFaceW(context: usize, size: i32, name: *mut u16) -> i32;
    fn GetTextExtentPoint32W(context: usize, text: *const u16, count: i32, size: *mut Size) -> i32;
    fn GetGlyphIndicesW(
        context: usize,
        text: *const u16,
        count: i32,
        glyphs: *mut u16,
        flags: u32,
    ) -> u32;
    fn EnumFontFamiliesExW(
        context: usize,
        font: *const LogFont,
        found: Found,
        data: isize,
        flags: u32,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
}

/// `SHELLEXECUTEINFOW`.
#[repr(C)]
struct Opening {
    size: u32,
    flags: u32,
    window: usize,
    verb: *const u16,
    file: *const u16,
    texts: [usize; 2],
    show: i32,
    others: [usize; 6],
    process: *mut c_void,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteExW(what: *mut Opening) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn LoadLibraryA(name: *const u8) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn asked(name: &str) -> LogFont {
    let mut font = LogFont {
        sizes: [-32, 0, 0, 0, 400],
        options: [0, 0, 0, 1, 0, 0, 0, 0],
        name: [0; 32],
    };
    font.name[..name.len()].copy_from_slice(&wide(name)[..name.len()]);
    font
}

unsafe extern "system" fn note(font: *const LogFont, _: *const c_void, _: u32, to: isize) -> i32 {
    // SAFETY: Windows gives a valid font, and the other one is the list of `families`.
    let (font, names) = unsafe { (&*font, &mut *(to as *mut Vec<String>)) };
    let name = font.name.split(|&unit| unit == 0).next().unwrap();
    names.push(String::from_utf16_lossy(name));
    1
}

/// Those that GDI lists.
fn families(context: usize) -> Vec<String> {
    let mut names = Vec::new();
    let to = &raw mut names as isize;
    // SAFETY: the font and the list are valid during the call.
    unsafe { EnumFontFamiliesExW(context, &asked(""), note, to, 0) };
    names.sort();
    names.dedup();
    names
}

/// With what font GDI writes when that one is asked for, and how much a text takes up.
fn with_gdi(context: usize, name: &str) -> (String, i32, i32) {
    let text = wide("Hamburgefonstiv 0123456789 ñ Ω Ж");
    let mut face = [0; 32];
    let mut size = Size::default();
    // SAFETY: the texts are valid during the calls, with their sizes.
    unsafe {
        SelectObject(context, CreateFontIndirectW(&asked(name)));
        let count = GetTextFaceW(context, 32, face.as_mut_ptr()).max(1) as usize;
        GetTextExtentPoint32W(context, text.as_ptr(), text.len() as i32 - 1, &mut size);
        let face = String::from_utf16_lossy(&face[..count - 1]);
        (face, size.width, size.height)
    }
}

/// How much a text takes up with a font.
fn width(context: usize, name: &str, text: &str) -> i32 {
    let text = wide(text);
    let mut size = Size::default();
    // SAFETY: the text is valid during the call, with its size.
    unsafe {
        SelectObject(context, CreateFontIndirectW(&asked(name)));
        GetTextExtentPoint32W(context, text.as_ptr(), text.len() as i32 - 1, &mut size);
    }
    size.width
}

/// The letters of a text that a font does not have.
fn missing(context: usize, name: &str, text: &str) -> String {
    const MARK_MISSING: u32 = 1;
    let units = wide(text);
    let mut glyphs = vec![0; units.len() - 1];
    // SAFETY: there is a glyph for each unit of the text.
    unsafe {
        SelectObject(context, CreateFontIndirectW(&asked(name)));
        let count = glyphs.len() as i32;
        GetGlyphIndicesW(
            context,
            units.as_ptr(),
            count,
            glyphs.as_mut_ptr(),
            MARK_MISSING,
        );
    }
    let letters = text.chars().zip(glyphs);
    letters
        .filter_map(|(c, glyph)| (glyph == 0xFFFF).then_some(c))
        .collect()
}

/// The function of a DLL.
fn function(library: &std::ffi::CStr, name: &std::ffi::CStr) -> usize {
    // SAFETY: both names end in a null.
    let found =
        unsafe { GetProcAddress(LoadLibraryA(library.as_ptr().cast()), name.as_ptr().cast()) };
    assert!(found != 0, "falta {name:?}");
    found
}

type Object = *mut *const usize;

/// Whether DirectWrite has a family in the system collection.
fn with_directwrite(names: &[&str]) -> Vec<bool> {
    type Create = unsafe extern "system" fn(u32, *const [u8; 16], *mut Object) -> i32;
    type Collection = unsafe extern "system" fn(Object, *mut Object, i32) -> i32;
    type Find = unsafe extern "system" fn(Object, *const u16, *mut u32, *mut i32) -> i32;
    /// `IDWriteFactory`.
    const FACTORY: [u8; 16] = [
        0x5A, 0xEE, 0x59, 0xB8, 0x38, 0xD8, 0x5B, 0x4B, 0xA2, 0xE8, 0x1A, 0xDC, 0x7D, 0x93, 0xDB,
        0x48,
    ];
    let create = function(c"dwrite.dll", c"DWriteCreateFactory");
    // SAFETY: they are the signatures of those functions, by their place in each interface.
    unsafe {
        let create: Create = std::mem::transmute(create);
        let (mut factory, mut collection) = (null_mut(), null_mut());
        assert_eq!(create(0, &FACTORY, &mut factory), 0);
        let get: Collection = std::mem::transmute(*(*factory).add(3));
        assert_eq!(get(factory, &mut collection, 0), 0);
        let find: Find = std::mem::transmute(*(*collection).add(5));
        let has = |name: &&str| {
            let (mut index, mut exists) = (0, 0);
            let name = wide(name);
            find(collection, name.as_ptr(), &mut index, &mut exists);
            exists != 0
        };
        names.iter().map(has).collect()
    }
}

/// The same with GDI+.
fn with_gdi_plus(names: &[&str]) -> Vec<bool> {
    type Start = unsafe extern "system" fn(*mut usize, *const [u64; 3], *mut c_void) -> i32;
    type Create = unsafe extern "system" fn(*const u16, usize, *mut usize) -> i32;
    let start = function(c"gdiplus.dll", c"GdiplusStartup");
    let create = function(c"gdiplus.dll", c"GdipCreateFontFamilyFromName");
    // SAFETY: they are the signatures of those functions.
    unsafe {
        let start: Start = std::mem::transmute(start);
        let create: Create = std::mem::transmute(create);
        let mut token = 0;
        assert_eq!(start(&mut token, &[1, 0, 0], null_mut()), 0);
        let has = |name: &&str| {
            let mut family = 0;
            create(wide(name).as_ptr(), 0, &mut family) == 0
        };
        names.iter().map(has).collect()
    }
}

/// Opens a file with its program, as the double click does.
fn open(path: &str) -> io::Result<OwnedHandle> {
    const KEEP_PROCESS: u32 = 0x40;
    const NORMAL: i32 = 1;
    let path = wide(path);
    let mut what = Opening {
        size: size_of::<Opening>() as u32,
        flags: KEEP_PROCESS,
        window: 0,
        verb: null(),
        file: path.as_ptr(),
        texts: [0; 2],
        show: NORMAL,
        others: [0; 6],
        process: null_mut(),
    };
    // SAFETY: the path ends in a null, and the process it gives is for whoever asks.
    unsafe {
        match ShellExecuteExW(&mut what) {
            0 => Err(io::Error::last_os_error()),
            _ if what.process.is_null() => Err(io::Error::other("no se ha abierto nada")),
            _ => Ok(OwnedHandle::from_raw_handle(what.process)),
        }
    }
}

fn viewer(arguments: &[&str]) -> io::Result<Option<i32>> {
    Ok(Command::new(VIEWER).args(arguments).status()?.code())
}

fn run() -> io::Result<()> {
    // SAFETY: it is the one of the screen.
    let context = unsafe { CreateCompatibleDC(0) };
    let names = families(context);
    println!("familias: {} {names:?}", names.len());
    for (windows, own) in SUBSTITUTES {
        let (face, width, height) = with_gdi(context, windows);
        let (_, own_width, _) = with_gdi(context, own);
        println!(
            "{windows}: {face}, mide como {own}: {}, línea de {height}",
            width == own_width
        );
    }
    // The letters of Spanish. Those of Segoe UI that its font does not have come from another one.
    const LETTERS: &str = "áéíóúüñÁÉÍÓÚÜÑ¿¡«»€";
    let without: Vec<_> = names
        .iter()
        .filter(|name| !name.contains("Icons") && !name.contains("MDL2"))
        .map(|name| (name, missing(context, name, LETTERS)))
        .filter(|(_, letters)| !letters.is_empty())
        .collect();
    println!("sin alguna letra del español: {without:?}");
    let wide_as = |one, other| width(context, "Segoe UI", one) == width(context, "Segoe UI", other);
    println!("espacio que no se parte: {}", wide_as("\u{A0}", " "));
    println!(
        "no son los del Mac: {}",
        !wide_as("ª", "™") && !wide_as("º", "∫")
    );
    println!("faltan: {:?}", missing(context, "Segoe UI", "\u{A0}ªº"));
    let asked = [
        "Lobster",
        "VT323",
        "Gentium Plus",
        "Calibri",
        "Georgia",
        "No existe",
    ];
    for name in &asked[..3] {
        let (face, width, _) = with_gdi(context, name);
        println!("{name}: {face}, {width}");
    }
    println!("DirectWrite: {:?}", with_directwrite(&asked));
    println!("GDI+: {:?}", with_gdi_plus(&asked));
    let licenses = fs::read_dir(format!(r"{FOLDER}\Licenses"))?.count();
    println!("licencias: {licenses}");

    fs::create_dir_all(r"C:\Temp")?;
    fs::copy(format!(r"{FOLDER}\Lobster-Regular.ttf"), COPY)?;
    println!(
        "no es una fuente: {:?}",
        viewer(&["/instalar", r"C:\Windows\regedit.exe"])?
    );
    println!("instalar: {:?}", viewer(&["/instalar", COPY])?);
    println!("está: {}", fs::read(INSTALLED)? == fs::read(COPY)?);
    println!("otra vez: {:?}", viewer(&["/instalar", COPY])?);
    println!("quitar: {:?}", viewer(&["/quitar", "Mi fuente.ttf"])?);
    println!("sigue: {}", fs::exists(INSTALLED)?);
    println!(
        "quitar una del sistema: {:?}",
        viewer(&["/quitar", "arial.ttf"])?
    );
    println!(
        "fuera de la carpeta: {:?}",
        viewer(&["/quitar", r"..\Fonts\arial.ttf"])?
    );

    let program = open(COPY)?;
    let class = wide("MiOsFuentes");
    // SAFETY: the name ends in a null, and the process is open.
    let code = unsafe {
        while FindWindowW(class.as_ptr(), null()) == 0 {
            if WaitForSingleObject(program.as_raw_handle(), 20) == 0 {
                return Err(io::Error::other("el visor se ha cerrado"));
            }
        }
        thread::sleep(Duration::from_millis(1500));
        println!("visor abierto");
        WaitForSingleObject(program.as_raw_handle(), u32::MAX);
        let mut code = 1;
        GetExitCodeProcess(program.as_raw_handle(), &mut code);
        code
    };
    println!("visor cerrado: {code}");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            println!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
