//! Test of the pages of the properties that other programs add, and of the ones of `aclui.dll`. It
//! writes in the registry, so it is only for windrost: it must never be among the ones that are
//! compared with Windows.

use ordenes::descriptor::{from_text, to_text};
use ordenes::registry::{Path, WRITE, delete, text_data, wide};
use std::ffi::c_void;
use std::process::ExitCode;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, thread};
use windows::Win32::Foundation::{E_INVALIDARG, HINSTANCE, HWND};
use windows::Win32::Security::Authorization::UI::*;
use windows::Win32::Security::{ACE_FLAGS, OBJECT_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
use windows::Win32::UI::Controls::PSPCB_MESSAGE;
use windows::core::{BOOL, GUID, PWSTR, Result, implement, w};

const FOLDER: &str = r"C:\Users\usuario\property-pages";
const CLASS: &str = "{6D1F6E0A-52C4-4A37-9D0E-0C1D7A1B2C3D}";
const ID: [u8; 16] = [
    0x0A, 0x6E, 0x1F, 0x6D, 0xC4, 0x52, 0x37, 0x4A, 0x9D, 0x0E, 0x0C, 0x1D, 0x7A, 0x1B, 0x2C, 0x3D,
];
const NOT_REGISTERED: i32 = 0x8004_0154_u32 as i32;
const NOT_FOUND: i32 = 0x8007_007E_u32 as i32;
const WRONG_DLL: i32 = 0x8004_01F9_u32 as i32;
const DLL: &str = r"C:\Pruebas\page_handler.dll";
const MACHINE: &str = r"HKLM\Software\Classes";
const CLASSES: &str = r"HKCU\Software\Classes";

type Add = unsafe extern "system" fn(usize, usize) -> i32;

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ILCreateFromPathW(path: *const u16) -> *const u8;
    fn ILFindLastID(list: *const u8) -> *const u8;
    fn SHCreateDataObject(
        folder: *const u8,
        count: u32,
        children: *const *const u8,
        inner: usize,
        id: *const [u8; 16],
        target: *mut usize,
    ) -> i32;
    fn SHCreatePropSheetExtArray(key: usize, name: *const u16, most: u32) -> usize;
    fn SHDestroyPropSheetExtArray(all: usize);
    fn SHMultiFileProperties(data: usize, flags: u32) -> i32;
    fn SHObjectProperties(window: usize, kind: u32, name: *const u16, page: *const u16) -> i32;
    #[link_ordinal(167)]
    fn SHAddFromPropSheetExtArray(all: usize, add: Add, parameter: usize) -> u32;
    #[link_ordinal(170)]
    fn SHReplaceFromPropSheetExtArray(all: usize, page: u32, add: Add, parameter: usize) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn FindWindowExW(parent: usize, after: usize, class: *const u16, title: *const u16) -> usize;
    fn GetDlgItem(dialog: usize, id: i32) -> usize;
    fn IsWindowEnabled(window: usize) -> i32;
    fn SendMessageW(window: usize, message: u32, w: usize, l: isize) -> isize;
}

#[link(name = "comctl32", kind = "raw-dylib")]
unsafe extern "system" {
    fn DestroyPropertySheetPage(page: usize) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CLSIDFromProgID(name: *const u16, target: *mut [u8; 16]) -> i32;
    fn CoCreateInstance(
        class: *const [u8; 16],
        outer: usize,
        context: u32,
        id: *const [u8; 16],
        target: *mut Option<windows::core::IUnknown>,
    ) -> i32;
    fn CoInitialize(reserved: usize) -> i32;
    fn CoUninitialize();
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> Option<extern "system" fn() -> u32>;
    fn LocalAlloc(flags: u32, size: usize) -> *mut c_void;
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, value: T, expected: T) {
    if value != expected {
        WRONG.fetch_add(1, Relaxed);
        println!("WRONG {what}: {value:?}, not {expected:?}");
    }
}

fn wait(is_done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !is_done() {
        if start.elapsed() > Duration::from_secs(90) {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

fn at(name: &str) -> String {
    format!(r"{FOLDER}\{name}")
}

/// A sheet that is open.
struct Sheet(usize);

impl Sheet {
    fn find(title: &str) -> Self {
        let title = wide(title);
        // SAFETY: the text ends in a null.
        let find = || unsafe { FindWindowW(null(), title.as_ptr()) };
        check("the sheet opens", wait(|| find() != 0), true);
        Self(find())
    }

    fn tab_count(&self) -> isize {
        const GET_TABS: u32 = 0x474;
        const COUNT_TABS: u32 = 0x1304;
        // SAFETY: they carry no pointers.
        unsafe {
            let tabs = SendMessageW(self.0, GET_TABS, 0, 0) as usize;
            SendMessageW(tabs, COUNT_TABS, 0, 0)
        }
    }

    /// The page that has that control, after going to it.
    fn turn(&self, to: usize, control: i32) -> usize {
        const SET_CURRENT: u32 = 0x465;
        let mut page = 0;
        // SAFETY: they carry no pointers.
        unsafe {
            SendMessageW(self.0, SET_CURRENT, to, 0);
            loop {
                page = FindWindowExW(self.0, page, null(), null());
                if page == 0 || GetDlgItem(page, control) != 0 {
                    return page;
                }
            }
        }
    }

    fn close(self) {
        const CLOSE: u32 = 0x10;
        // SAFETY: it carries no pointers.
        unsafe { SendMessageW(self.0, CLOSE, 0, 0) };
    }
}

fn text(page: usize, control: i32) -> String {
    const GET_TEXT: u32 = 0xD;
    get(page, control, GET_TEXT, 512)
}

fn get(page: usize, control: i32, message: u32, w: usize) -> String {
    let mut text = [0u16; 512];
    // SAFETY: what is read is shorter.
    let length = unsafe {
        let target = text.as_mut_ptr() as isize;
        SendMessageW(GetDlgItem(page, control), message, w, target)
    };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
}

fn put(key: &str, name: &str, value: &str) {
    put_in(CLASSES, key, name, value);
}

fn put_in(root: &str, key: &str, name: &str, value: &str) {
    // With variables it is of another type.
    let kind = if value.contains('%') { 2 } else { 1 };
    let path = Path::parse(&format!(r"{root}\{key}")).unwrap();
    let (key, _) = path.create(WRITE).unwrap();
    key.set(name, kind, &text_data(value)).unwrap();
}

fn properties(name: &str) -> Sheet {
    const PATH: u32 = 2;
    // SAFETY: the text ends in a null.
    unsafe { SHObjectProperties(0, PATH, wide(&at(name)).as_ptr(), null()) };
    Sheet::find(&format!("Propiedades: {name}"))
}

/// What the page of the other program says, if it is there.
fn told(name: &str) -> Option<String> {
    let sheet = properties(name);
    let said = (sheet.tab_count() == 4).then(|| text(sheet.turn(3, 501), 501));
    if name == "one.paged" {
        println!("another program: open");
        thread::sleep(Duration::from_secs(6));
    }
    sheet.close();
    said
}

fn several(names: &[&str]) -> Option<String> {
    const DATA_OBJECT: [u8; 16] = [0xE, 1, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
    // SAFETY: the texts end in a null, and the lists are not freed.
    unsafe {
        let list = |path: &str| ILCreateFromPathW(wide(path).as_ptr());
        let children = names.iter().map(|name| ILFindLastID(list(&at(name))));
        let children: Vec<_> = children.collect();
        let (count, mut data) = (children.len() as u32, 0);
        let from = children.as_ptr();
        SHCreateDataObject(list(FOLDER), count, from, 0, &DATA_OBJECT, &mut data);
        SHMultiFileProperties(data, 0);
    }
    let sheet = Sheet::find(&format!("Propiedades: {}, …", names[0]));
    let said = (sheet.tab_count() == 3).then(|| text(sheet.turn(2, 501), 501));
    sheet.close();
    said
}

unsafe extern "system" fn keep(page: usize, all: usize) -> i32 {
    // SAFETY: it is the list of whoever calls.
    unsafe { (*(all as *mut Vec<usize>)).push(page) };
    1
}

fn arrays() {
    const ROOT: usize = 0xFFFF_FFFF_8000_0000;
    let key = wide("paged.file");
    let mut pages: Vec<usize> = Vec::new();
    let target = &raw mut pages as usize;
    // SAFETY: the texts end in a null, and what is created is released once.
    unsafe {
        CoInitialize(0);
        let none = SHCreatePropSheetExtArray(ROOT, wide("txtfile").as_ptr(), 9);
        check("a type without handlers", none, 0);
        let all = SHCreatePropSheetExtArray(ROOT, key.as_ptr(), 9);
        check("its handlers", all != 0, true);
        check("adding", SHAddFromPropSheetExtArray(all, keep, target), 1);
        let replace = |page| SHReplaceFromPropSheetExtArray(all, page, keep, target);
        check("replacing", (replace(7), replace(8)), (1, 0));
        check("the pages", pages.len(), 2);
        for page in &pages {
            check("releasing", DestroyPropertySheetPage(*page), 1);
        }
        SHDestroyPropSheetExtArray(all);
        CoUninitialize();
    }
}

/// What creating an object of the class says.
fn create() -> i32 {
    const IN_PROCESS: u32 = 1;
    const UNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
    let mut object: Option<windows::core::IUnknown> = None;
    // SAFETY: the pointers are valid, and it is released before closing COM.
    unsafe {
        CoInitialize(0);
        let status = CoCreateInstance(&ID, 0, IN_PROCESS, &UNKNOWN, &mut object);
        drop(object);
        CoUninitialize();
        status
    }
}

fn handlers() {
    let server = format!(r"CLSID\{CLASS}\InprocServer32");
    // This program is elevated, and does not trust what the user installs for itself.
    put(&server, "", DLL);
    check("of the user", create(), NOT_REGISTERED);
    put_in(MACHINE, &server, "", r"C:\Pruebas\nothing.dll");
    check("without its DLL", create(), NOT_FOUND);
    put_in(MACHINE, &server, "", r"%SystemRoot%\System32\version.dll");
    check("a DLL without classes", create(), WRONG_DLL);
    put_in(MACHINE, &server, "", DLL);
    put_in(MACHINE, &server, "ThreadingModel", "Apartment");
    check("of the machine", create(), 0);
    put_in(MACHINE, "Paged.Handler", "", "A name");
    put_in(MACHINE, r"Paged.Handler\CurVer", "", "Paged.Handler.1");
    put_in(MACHINE, r"Paged.Handler.1\CLSID", "", CLASS);
    let (mut class, name) = ([0u8; 16], wide("Paged.Handler"));
    // SAFETY: the text ends in a null.
    let named = unsafe { CLSIDFromProgID(name.as_ptr(), &mut class) };
    check("by its name", (named, class), (0, ID));
    put(".paged", "", "paged.file");
    // By its name, by its text, twice for the same type, and one that is not there.
    put(
        &format!(r"paged.file\shellex\PropertySheetHandlers\{CLASS}"),
        "",
        "",
    );
    let handlers = r"shellex\PropertySheetHandlers\Paged";
    put(&format!(r"Directory\{handlers}"), "", CLASS);
    put(
        &format!(r"SystemFileAssociations\.paged\{handlers}"),
        "",
        CLASS,
    );
    let missing = "{6D1F6E0A-52C4-4A37-9D0E-0C1D7A1B2C3E}";
    put(&format!(r"*\{handlers}"), "", missing);

    let said = |count, name| Some(format!("{count}: {}", at(name)));
    check("a file", told("one.paged"), said(1, "one.paged"));
    check("a folder", told("sub"), said(1, "sub"));
    check("another file", told("plain.txt"), None);
    let both = several(&["one.paged", "two.paged"]);
    check("two of them", both, said(2, "one.paged"));
    check(
        "two different ones",
        several(&["one.paged", "plain.txt"]),
        None,
    );
    arrays();
    // SAFETY: the texts end in a null.
    let left = unsafe {
        let module = GetModuleHandleW(wide("page_handler.dll").as_ptr());
        GetProcAddress(module, c"HandlersAlive".as_ptr().cast())
    };
    let is_free = || left.is_none_or(|left| left() == 0);
    check("all are released", wait(is_free), true);
    for key in [
        &format!(r"CLSID\{CLASS}"),
        ".paged",
        "paged.file",
        r"Directory\shellex",
        r"SystemFileAssociations\.paged",
        r"*\shellex",
    ] {
        let path = Path::parse(&format!(r"{CLASSES}\{key}")).unwrap();
        check(key, delete(&path, 0), Ok(()));
    }
    for key in [
        &format!(r"CLSID\{CLASS}"),
        "Paged.Handler",
        "Paged.Handler.1",
    ] {
        let path = Path::parse(&format!(r"{MACHINE}\{key}")).unwrap();
        check(key, delete(&path, 0), Ok(()));
    }
    check("no longer", told("two.paged"), None);
}

// --- aclui.dll ---

const EVERYTHING: u32 = 0xF_0007;
const LIST: u32 = 4;
const PARTS: u32 = 7;

/// Something that only this program has, with its permissions.
#[implement(ISecurityInformation)]
struct Lamp {
    descriptor: Arc<Mutex<Vec<u8>>>,
    rights: [SI_ACCESS; 5],
    scopes: [SI_INHERIT_TYPE; 2],
    flags: u32,
    name: Vec<u16>,
    told: Arc<Mutex<Vec<u32>>>,
}

impl Lamp {
    fn new(descriptor: &Arc<Mutex<Vec<u8>>>, told: &Arc<Mutex<Vec<u32>>>, flags: i32) -> Self {
        const GENERAL: i32 = SI_ACCESS_GENERAL;
        let right = |mask, name, flags: i32| SI_ACCESS {
            pguid: null(),
            mask,
            pszName: name,
            dwFlags: flags as u32,
        };
        let scope = |flags, name| SI_INHERIT_TYPE {
            pguid: null(),
            dwFlags: ACE_FLAGS(flags),
            pszName: name,
        };
        Self {
            descriptor: descriptor.clone(),
            rights: [
                right(EVERYTHING, w!("Todo"), GENERAL | SI_ACCESS_SPECIFIC),
                right(0x2_0001, w!("Mirar"), GENERAL),
                right(1, w!("Ver si está encendida"), SI_ACCESS_SPECIFIC),
                right(2, w!("Encender"), GENERAL | SI_ACCESS_SPECIFIC),
                right(4, w!("Cambiar la bombilla"), SI_ACCESS_SPECIFIC),
            ],
            scopes: [
                scope(3, w!("La lámpara y sus piezas")),
                scope(0, w!("Solo la lámpara")),
            ],
            flags: flags as u32,
            name: wide("Lámpara"),
            told: told.clone(),
        }
    }
}

impl ISecurityInformation_Impl for Lamp_Impl {
    fn GetObjectInformation(&self, target: *mut SI_OBJECT_INFO) -> Result<()> {
        let information = SI_OBJECT_INFO {
            dwFlags: SI_OBJECT_INFO_FLAGS(self.flags),
            hInstance: HINSTANCE::default(),
            pszServerName: PWSTR::null(),
            pszObjectName: PWSTR(self.name.as_ptr() as *mut _),
            pszPageTitle: PWSTR(w!("Quién la usa").as_ptr() as *mut _),
            guidObjectType: GUID::zeroed(),
        };
        // SAFETY: the pointer is valid.
        unsafe { target.write(information) };
        Ok(())
    }

    fn GetSecurity(
        &self,
        parts: OBJECT_SECURITY_INFORMATION,
        target: *mut PSECURITY_DESCRIPTOR,
        _: BOOL,
    ) -> Result<()> {
        check("what is asked for", parts.0 & !PARTS, 0);
        let own = self.descriptor.lock().unwrap();
        // SAFETY: the block has its size, and whoever asked releases it.
        unsafe {
            let block = LocalAlloc(0, own.len());
            block.cast::<u8>().copy_from(own.as_ptr(), own.len());
            target.write(PSECURITY_DESCRIPTOR(block));
        }
        Ok(())
    }

    fn SetSecurity(
        &self,
        parts: OBJECT_SECURITY_INFORMATION,
        descriptor: PSECURITY_DESCRIPTOR,
    ) -> Result<()> {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn GetSecurityDescriptorLength(descriptor: *const c_void) -> u32;
        }
        if parts.0 & LIST == 0 {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: the descriptor is valid and is in one piece.
        let new = unsafe {
            let size = GetSecurityDescriptorLength(descriptor.0) as usize;
            std::slice::from_raw_parts(descriptor.0.cast::<u8>(), size)
        };
        let list = to_text(new, LIST).map_err(windows::core::Error::from)?;
        let mut own = self.descriptor.lock().unwrap();
        let owner = to_text(&own, 1).map_err(windows::core::Error::from)?;
        *own = from_text(&format!("{owner}{list}")).map_err(windows::core::Error::from)?;
        Ok(())
    }

    fn GetAccessRights(
        &self,
        _: *const GUID,
        _: SECURITY_INFO_PAGE_FLAGS,
        rights: *mut *mut SI_ACCESS,
        count: *mut u32,
        usual: *mut u32,
    ) -> Result<()> {
        // SAFETY: the pointers are valid, and what is given lasts as long as the object.
        unsafe {
            rights.write(self.rights.as_ptr() as *mut _);
            count.write(self.rights.len() as u32);
            usual.write(1);
        }
        Ok(())
    }

    fn MapGeneric(&self, _: *const GUID, _: *mut u8, mask: *mut u32) -> Result<()> {
        // SAFETY: the pointer is valid.
        unsafe {
            for (generic, own) in [
                (0x8000_0000, 0x2_0001),
                (0x4000_0000, 2),
                (0x2000_0000, 4),
                (0x1000_0000, EVERYTHING),
            ] {
                if *mask & generic != 0 {
                    *mask = *mask & !generic | own;
                }
            }
        }
        Ok(())
    }

    fn GetInheritTypes(&self, types: *mut *mut SI_INHERIT_TYPE, count: *mut u32) -> Result<()> {
        // SAFETY: as in the rights.
        unsafe {
            types.write(self.scopes.as_ptr() as *mut _);
            count.write(self.scopes.len() as u32);
        }
        Ok(())
    }

    fn PropertySheetPageCallback(
        &self,
        _: HWND,
        what: PSPCB_MESSAGE,
        _: SI_PAGE_TYPE,
    ) -> Result<()> {
        self.told.lock().unwrap().push(what.0);
        Ok(())
    }
}

/// What is marked in the page for somebody: each row allowed (`+`), denied (`-`) or not (`.`).
fn marks(page: usize, who: &str, rows: i32) -> String {
    const COUNT: u32 = 0x18B;
    const GET_TEXT: u32 = 0x189;
    const CHOOSE: u32 = 0x186;
    const COMMAND: u32 = 0x111;
    const GET_CHECK: u32 = 0xF0;
    const GROUPS: i32 = 203;
    // SAFETY: they carry no pointers.
    unsafe {
        let list = GetDlgItem(page, GROUPS);
        let count = SendMessageW(list, COUNT, 0, 0).max(0) as usize;
        let Some(at) = (0..count).find(|&at| get(page, GROUPS, GET_TEXT, at) == who) else {
            return "missing".into();
        };
        SendMessageW(list, CHOOSE, at, 0);
        SendMessageW(page, COMMAND, 1 << 16 | GROUPS as usize, list as isize);
        let is_marked = |id| SendMessageW(GetDlgItem(page, id), GET_CHECK, 0, 0) == 1;
        let mark = |row| match (is_marked(210 + 2 * row), is_marked(211 + 2 * row)) {
            (false, false) => '.',
            (true, false) => '+',
            (false, true) => '-',
            (true, true) => '*',
        };
        (0..rows).map(mark).collect()
    }
}

fn permissions() {
    const CHANGE: i32 = 204;
    let start = "O:BAG:BAD:(D;;0x4;;;BU)(A;CIOI;GA;;;BA)(A;CIOI;0x20003;;;BU)";
    let descriptor = Arc::new(Mutex::new(from_text(start).unwrap()));
    let told = Arc::new(Mutex::new(Vec::new()));
    let now = || to_text(&descriptor.lock().unwrap(), LIST).unwrap();
    let flags = SI_EDIT_OWNER | SI_CONTAINER | SI_PAGE_TITLE;
    let edit = |flags| {
        let (descriptor, told) = (descriptor.clone(), told.clone());
        thread::spawn(move || {
            let lamp: ISecurityInformation = Lamp::new(&descriptor, &told, flags).into();
            // SAFETY: the object is valid.
            unsafe { EditSecurity(HWND::default(), &lamp).is_ok() }
        })
    };
    let opened = edit(flags);
    let sheet = Sheet::find("Permisos de Lámpara");
    let page = sheet.turn(0, CHANGE);
    check("its name", text(page, 201), "Lámpara".into());
    check(
        "its owner",
        text(page, 202),
        r"BUILTIN\Administrators".into(),
    );
    // "Todo", "Mirar", "Encender" and the special ones.
    let admins = marks(page, r"BUILTIN\Administrators", 4);
    check("the administrators", admins, "+++.".into());
    let users = marks(page, r"BUILTIN\Users", 4);
    check("the users", users, ".++-".into());
    println!("aclui page: open");
    // SAFETY: it carries no pointers.
    let is_free = || unsafe { IsWindowEnabled(sheet.0) != 0 };
    check("the editor opens", wait(|| !is_free()), true);
    check("and is closed", wait(is_free), true);
    thread::sleep(Duration::from_millis(500));
    check(
        "everyone can look",
        marks(page, "Everyone", 4),
        ".+..".into(),
    );
    sheet.close();
    check("the sheet has been shown", opened.join().unwrap(), true);
    println!("{}", now());
    check("the new rule", now().contains("(A;OICI;"), true);
    check("for everyone", now().contains(";;;WD)"), true);
    check(
        "when it is made and released",
        told.lock().unwrap().clone(),
        vec![0, 2, 1],
    );

    // Without changing it.
    let opened = edit(flags | SI_READONLY);
    let sheet = Sheet::find("Permisos de Lámpara");
    let page = sheet.turn(0, CHANGE);
    // SAFETY: it carries no pointers.
    let can_change = unsafe { IsWindowEnabled(GetDlgItem(page, CHANGE)) };
    check("only to read", can_change, 0);
    sheet.close();
    check("shown too", opened.join().unwrap(), true);

    // The dialog on its own.
    let before = now();
    let lamp = Lamp::new(
        &descriptor,
        &told,
        flags | SI_ADVANCED.0 as i32 | SI_NO_ACL_PROTECT,
    );
    let lamp: ISecurityInformation = lamp.into();
    println!("aclui dialog: open");
    // SAFETY: the object is valid.
    let done = unsafe { EditSecurityAdvanced(HWND::default(), &lamp, SI_PAGE_ADVPERM) };
    check("the dialog", done.is_ok(), true);
    println!("{}", now());
    check("one less", now().len() < before.len(), true);
    // SAFETY: the object is valid.
    let audit = unsafe { EditSecurityAdvanced(HWND::default(), &lamp, SI_PAGE_EFFECTIVE) };
    check("there is no such page", audit.is_err(), true);
    #[link(name = "aclui", kind = "raw-dylib")]
    unsafe extern "system" {
        fn CreateSecurityPage(information: *mut c_void) -> usize;
    }
    // SAFETY: without an object there is no page.
    check(
        "without an object",
        unsafe { CreateSecurityPage(null_mut()) },
        0,
    );
}

fn main() -> ExitCode {
    let _ = fs::remove_dir_all(FOLDER);
    fs::create_dir_all(at("sub")).unwrap();
    for name in ["one.paged", "two.paged", "plain.txt"] {
        fs::write(at(name), "text").unwrap();
    }
    handlers();
    permissions();
    let _ = fs::remove_dir_all(FOLDER);
    println!("property pages: {} wrong", WRONG.load(Relaxed));
    ExitCode::from(WRONG.load(Relaxed).min(1) as u8)
}
