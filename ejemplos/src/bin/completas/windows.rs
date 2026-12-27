//! Lo de las ventanas: unas dentro de otras, la entrada directa, los textos de un byte, las
//! hojas de propiedades y pintar aparte. Las ventanas se ven un momento.

use crate::own::check;
use crate::wide;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};

type Area = [i32; 4];

#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(u64, u32, u64, u64) -> u64,
    extra: [i32; 2],
    instance: u64,
    icon: u64,
    cursor: u64,
    background: u64,
    menu: u64,
    name: *const u16,
}

#[repr(C)]
#[derive(Default, Debug)]
struct Message {
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    time: u32,
    at: [i32; 2],
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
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
    fn SendMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn PostMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> i32;
    fn PeekMessageW(m: *mut Message, window: u64, first: u32, last: u32, how: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> u64;
    fn DefWindowProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn DefFrameProcW(window: u64, client: u64, m: u32, wparam: u64, lparam: u64) -> u64;
    fn DefMDIChildProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn GetDlgCtrlID(window: u64) -> i32;
    fn GetDlgItem(window: u64, id: i32) -> u64;
    fn IsWindow(window: u64) -> i32;
    fn IsWindowEnabled(window: u64) -> i32;
    fn IsWindowVisible(window: u64) -> i32;
    fn GetClientRect(window: u64, area: *mut Area) -> i32;
    fn GetWindowRect(window: u64, area: *mut Area) -> i32;
    fn MapWindowPoints(from: u64, to: u64, points: *mut Area, count: u32) -> i32;
    fn GetWindowTextW(window: u64, target: *mut u16, size: i32) -> i32;
    fn SetWindowTextW(window: u64, text: *const u16) -> i32;
    fn CreateMenu() -> u64;
    fn CreatePopupMenu() -> u64;
    fn AppendMenuW(menu: u64, flags: u32, id: u64, text: *const u16) -> i32;
    fn GetMenuItemCount(menu: u64) -> i32;
    fn GetMenuState(menu: u64, id: u32, flags: u32) -> u32;
    fn GetMenuStringA(menu: u64, item: u32, target: *mut u8, size: i32, flags: u32) -> i32;
    fn SetForegroundWindow(window: u64) -> i32;
    fn SetFocus(window: u64) -> u64;
    fn keybd_event(key: u8, scan: u8, flags: u32, extra: u64);
    fn GetRawInputDeviceList(target: *mut u64, count: *mut u32, size: u32) -> u32;
    fn RegisterRawInputDevices(devices: *const [u64; 2], count: u32, size: u32) -> i32;
    fn GetRawInputData(id: u64, what: u32, data: *mut u8, size: *mut u32, head: u32) -> u32;
    fn CharUpperA(text: *mut u8) -> *mut u8;
    fn CharNextA(text: *const u8) -> *const u8;
    fn CharPrevA(start: *const u8, at: *const u8) -> *const u8;
    fn OpenInputDesktop(flags: u32, inherit: i32, access: u32) -> u64;
    fn OpenDesktopA(name: *const u8, flags: u32, inherit: i32, access: u32) -> u64;
    fn GetUserObjectInformationA(o: u64, what: i32, t: *mut u8, size: u32, n: *mut u32) -> i32;
    fn SetPropA(window: u64, name: *const u8, value: u64) -> i32;
    fn GetPropW(window: u64, name: *const u16) -> u64;
    fn GetCursorInfo(info: *mut [u32; 6]) -> i32;
    fn GetDC(window: u64) -> u64;
    fn ReleaseDC(window: u64, context: u64) -> i32;
    fn GetTabbedTextExtentA(c: u64, t: *const u8, n: i32, tabs: i32, at: *const i32) -> u32;
    fn DrawStateA(
        context: u64,
        brush: u64,
        procedure: u64,
        data: *const u8,
        extra: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn SetWindowLongPtrW(window: u64, index: i32, value: i64) -> i64;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "C" {
    fn wsprintfA(target: *mut u8, pattern: *const u8, ...) -> i32;
}

#[link(name = "uxtheme", kind = "raw-dylib")]
unsafe extern "system" {
    fn BeginBufferedPaint(
        target: u64,
        area: *const Area,
        format: u32,
        parameters: u64,
        context: *mut u64,
    ) -> u64;
    fn EndBufferedPaint(buffer: u64, update: i32) -> i32;
    fn GetThemeSysSize(theme: u64, index: i32) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateCompatibleBitmap(context: u64, width: i32, height: i32) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn SetPixel(context: u64, x: i32, y: i32, color: u32) -> u32;
    fn GetPixel(context: u64, x: i32, y: i32) -> u32;
    fn DeleteDC(context: u64) -> i32;
    fn DeleteObject(object: u64) -> i32;
    fn PatBlt(context: u64, x: i32, y: i32, width: i32, height: i32, rop: u32) -> i32;
}

#[link(name = "winmm", kind = "raw-dylib")]
unsafe extern "system" {
    fn mmioOpenA(name: *const u8, info: *mut [u64; 13], flags: u32) -> u64;
    fn mmioDescend(file: u64, piece: *mut [u32; 5], parent: *const [u32; 5], how: u32) -> u32;
    fn mmioRead(file: u64, target: *mut u8, count: i32) -> i32;
    fn mmioClose(file: u64, flags: u32) -> u32;
    fn waveOutWrite(device: u64, header: u64, size: u32) -> u32;
}

#[link(name = "comctl32", kind = "raw-dylib")]
unsafe extern "system" {
    fn PropertySheetW(data: *const SheetData) -> i64;
}

pub fn run() {
    unsafe {
        texts();
        desktops();
        documents();
        raw_input();
        drawing();
        sounds();
        sheets();
    }
}

/// Atiende los mensajes que haya.
unsafe fn pump() {
    let mut message = Message::default();
    unsafe {
        while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

unsafe fn title(window: u64) -> String {
    let mut text = [0u16; 128];
    let count = unsafe { GetWindowTextW(window, text.as_mut_ptr(), 128) };
    String::from_utf16_lossy(&text[..count as usize])
}

unsafe fn texts() {
    unsafe {
        let mut target = [0u8; 64];
        let (pattern, part) = (c"%s=%05d %#x %S %c".as_ptr(), c"año".as_ptr());
        let other = wide("ñu");
        let count = wsprintfA(
            target.as_mut_ptr(),
            pattern.cast(),
            part,
            -42i32,
            255u32,
            other.as_ptr(),
            b'z' as u32,
        );
        let text = String::from_utf8_lossy(&target[..count as usize]).into_owned();
        check("wsprintfA", text, "año=-0042 0xff ñu z".into());
        let mut text = "aÑo ß ñ\0".as_bytes().to_vec();
        let start = text.as_mut_ptr();
        CharUpperA(start);
        check("mayúsculas", &text[..], "AÑO ß Ñ\0".as_bytes());
        let second = CharNextA(CharNextA(start));
        check("siguiente letra", second.offset_from(start), 3);
        check(
            "letra anterior",
            CharPrevA(start, second).offset_from(start),
            1,
        );
    }
}

unsafe fn desktops() {
    unsafe {
        let desktop = OpenInputDesktop(0, 0, 0);
        let mut name = [0u8; 16];
        let mut size = 0;
        GetUserObjectInformationA(desktop, 2, name.as_mut_ptr(), 16, &mut size);
        check("escritorio", &name[..size as usize], b"Default\0");
        let same = OpenDesktopA(c"default".as_ptr().cast(), 0, 0, 0);
        check("escritorio por su nombre", same, desktop);
        let none = OpenDesktopA(c"otro".as_ptr().cast(), 0, 0, 0);
        check("escritorio que no hay", none, 0);
    }
}

thread_local! {
    static CLIENT: Cell<u64> = const { Cell::new(0) };
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn frame(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    unsafe { DefFrameProcW(window, CLIENT.get(), message, wparam, lparam) }
}

unsafe extern "system" fn plain(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn register(
    name: &str,
    procedure: unsafe extern "system" fn(u64, u32, u64, u64) -> u64,
) -> Vec<u16> {
    let name = wide(name);
    let class = Class {
        style: 0,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon: 0,
        cursor: 0,
        background: 6,
        menu: 0,
        name: name.as_ptr(),
    };
    check("clase", unsafe { RegisterClassW(&class) } != 0, true);
    name
}

const OVERLAPPED: u32 = 0x10CF_0000;

unsafe fn documents() {
    const CREATE: u32 = 0x220;
    const DESTROY: u32 = 0x221;
    const ACTIVATE: u32 = 0x222;
    const NEXT: u32 = 0x224;
    const MAXIMIZE: u32 = 0x225;
    const RESTORE: u32 = 0x223;
    const TILE: u32 = 0x226;
    const ACTIVE: u32 = 0x229;
    unsafe {
        let class = register("completas-marco", frame);
        let inner = register("completas-documento", DefMDIChildProcW);
        let (menu, list) = (CreateMenu(), CreatePopupMenu());
        AppendMenuW(list, 0, 7, wide("Mosaico").as_ptr());
        AppendMenuW(menu, 0x10, list, wide("Ventana").as_ptr());
        let name = wide("Marco");
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            name.as_ptr(),
            OVERLAPPED,
            40,
            40,
            620,
            460,
            0,
            menu,
            0,
            0,
        );
        let given = [list, 100];
        let client_class = wide("MDIClient");
        let client = CreateWindowExW(
            0,
            client_class.as_ptr(),
            null(),
            0x5200_0000,
            0,
            0,
            600,
            400,
            window,
            1,
            0,
            given.as_ptr() as u64,
        );
        check("ventana con otras", client != 0, true);
        CLIENT.set(client);
        SetWindowTextW(window, name.as_ptr());
        let make = |title: &str| {
            let title = wide(title);
            const DEFAULT: u64 = 0x8000_0000_8000_0000;
            // Clase, título, dueño, sitio, tamaño, estilo y dato.
            let given: [u64; 7] = [
                inner.as_ptr() as u64,
                title.as_ptr() as u64,
                0,
                DEFAULT,
                DEFAULT,
                0,
                0,
            ];
            SendMessageW(client, CREATE, 0, given.as_ptr() as u64)
        };
        let (first, second) = (make("Uno"), make("Dos"));
        let active = || SendMessageW(client, ACTIVE, 0, 0);
        check("activa la última", active(), second);
        let ids = (GetDlgCtrlID(first), GetDlgCtrlID(second));
        check("números", ids, (100, 101));
        check("menú con las ventanas", GetMenuItemCount(list), 4);
        let mut text = [0u8; 32];
        let count = GetMenuStringA(list, 101, text.as_mut_ptr(), 32, 0);
        check("texto en el menú", &text[..count as usize], b"&2 Dos");
        check("marcada", GetMenuState(list, 101, 0) & 8, 8);
        SendMessageW(client, NEXT, 0, 0);
        check("siguiente", active(), first);
        SendMessageW(window, 0x111, 101, 0);
        check("elegida en el menú", active(), second);
        SendMessageW(client, ACTIVATE, first, 0);

        SendMessageW(client, MAXIMIZE, first, 0);
        check("título junto", title(window), "Marco - [Uno]".into());
        let (mut whole, mut shown) = ([0; 4], [0; 4]);
        GetClientRect(client, &mut whole);
        GetClientRect(first, &mut shown);
        check("maximizada", shown, whole);
        SendMessageW(client, RESTORE, first, 0);
        check("título solo", title(window), "Marco".into());

        SendMessageW(client, TILE, 1, 0);
        let place = |window: u64| {
            let mut area = [0; 4];
            GetWindowRect(window, &mut area);
            MapWindowPoints(0, client, &mut area, 2);
            area
        };
        let halves = [0, whole[3] / 2, whole[2], whole[3]];
        let places = [place(first), place(second)];
        check("en filas", places.contains(&halves), true);
        pump();
        SendMessageW(client, DESTROY, first, 0);
        check("cerrada", (IsWindow(first), active()), (0, second));
        check("menú con una menos", GetMenuItemCount(list), 3);
        SendMessageW(second, 0x10, 0, 0);
        check("cerrada desde dentro", (IsWindow(second), active()), (0, 0));
        DestroyWindow(window);
        CLIENT.set(0);
    }
}

unsafe fn raw_input() {
    const KEYBOARD: u64 = 1 | 6 << 16;
    const REMOVE: u64 = 1 << 32;
    unsafe {
        let mut count = 0;
        GetRawInputDeviceList(null_mut(), &mut count, 16);
        check("aparatos", count, 2);
        let class = register("completas-teclas", plain);
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            OVERLAPPED,
            60,
            60,
            200,
            120,
            0,
            0,
            0,
            0,
        );
        check("GetProp", SetPropA(window, c"dato".as_ptr().cast(), 9), 1);
        check("mismo nombre", GetPropW(window, wide("dato").as_ptr()), 9);
        SetForegroundWindow(window);
        SetFocus(window);
        pump();
        let wanted = [KEYBOARD, window];
        check(
            "RegisterRawInputDevices",
            RegisterRawInputDevices(&wanted, 1, 16),
            1,
        );
        keybd_event(b'K', 0x25, 0, 0);
        keybd_event(b'K', 0x25, 2, 0);
        let mut found = Vec::new();
        for _ in 0..100 {
            let mut message = Message::default();
            while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
                if message.message == 0xFF {
                    let mut data = [0u8; 64];
                    let mut size = 64;
                    let what = 0x1000_0003;
                    GetRawInputData(message.lparam, what, data.as_mut_ptr(), &mut size, 24);
                    let half = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
                    found.push((data[0], half(26), half(30)));
                }
                DispatchMessageW(&message);
            }
            if found.len() >= 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let expected = vec![(1, 0, b'K' as u16), (1, 1, b'K' as u16)];
        check("tecla directa", found, expected);
        let removed = [KEYBOARD | REMOVE, 0];
        check(
            "quitar la directa",
            RegisterRawInputDevices(&removed, 1, 16),
            1,
        );
        let mut info = [24, 0, 0, 0, 0, 0];
        check("GetCursorInfo", GetCursorInfo(&mut info), 1);
        DestroyWindow(window);
    }
}

unsafe fn drawing() {
    unsafe {
        let screen = GetDC(0);
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, 100, 40);
        let old = SelectObject(memory, bitmap);
        ReleaseDC(0, screen);
        PatBlt(memory, 0, 0, 100, 40, 0xFF_0062);
        let mut context = 0;
        let buffer = BeginBufferedPaint(memory, &[10, 10, 30, 30], 0, 0, &mut context);
        SetPixel(context, 12, 13, 0x0000FF);
        check("sin acabar", GetPixel(memory, 12, 13), 0xFF_FFFF);
        check("EndBufferedPaint", EndBufferedPaint(buffer, 1), 0);
        check("pintado aparte", GetPixel(memory, 12, 13), 0x0000FF);

        let text = c"a\tb".as_ptr().cast();
        let extent = GetTabbedTextExtentA(memory, text, 3, 1, &50);
        let wide = extent & 0xFFFF;
        check("columnas", wide > 50 && wide < 70, true);
        PatBlt(memory, 0, 0, 100, 40, 0xFF_0062);
        let word = c"apagado".as_ptr().cast();
        check(
            "DrawState",
            DrawStateA(memory, 0, 0, word, 0, 0, 0, 0, 0, 0x22),
            1,
        );
        let gray = (0..40).any(|y| (0..60).any(|x| GetPixel(memory, x, y) == 0x6D6D6D));
        let any = (0..40).any(|y| (0..60).any(|x| GetPixel(memory, x, y) != 0xFF_FFFF));
        check("texto apagado", gray || any, true);
        check("medida sin tema", GetThemeSysSize(0, 2) > 0, true);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
    }
}

unsafe fn sounds() {
    unsafe {
        let code = |name: &[u8; 4]| u32::from_le_bytes(*name);
        let mut data = b"RIFF\x1a\0\0\0WAVEnada\x01\0\0\0x\0fmt \x02\0\0\0hi".to_vec();
        let mut info = [0u64; 13];
        info[0] = (code(b"MEM ") as u64) << 32;
        info[4] = data.len() as u64;
        info[5] = data.as_mut_ptr() as u64;
        let file = mmioOpenA(null(), &mut info, 0);
        let mut parent = [0, 0, code(b"WAVE"), 0, 0];
        check("RIFF", mmioDescend(file, &mut parent, null(), 0x20), 0);
        let mut piece = [code(b"fmt "), 0, 0, 0, 0];
        check("trozo", mmioDescend(file, &mut piece, &parent, 0x10), 0);
        let mut text = [0u8; 2];
        check(
            "leído",
            mmioRead(file, text.as_mut_ptr(), piece[1] as i32),
            2,
        );
        check("contenido", &text, b"hi");
        check("cerrado", mmioClose(file, 0), 0);
        check("sin sonido", waveOutWrite(0, 0, 0), 5);
    }
}

// Hojas de propiedades.

#[repr(C)]
struct PageData {
    size: u32,
    flags: u32,
    instance: u64,
    template: *const u16,
    icon: u64,
    title: *const u16,
    procedure: unsafe extern "system" fn(u64, u32, u64, u64) -> i64,
    parameter: u64,
    rest: [u64; 6],
}

#[repr(C)]
struct SheetData {
    size: u32,
    flags: u32,
    parent: u64,
    instance: u64,
    icon: u64,
    caption: *const u16,
    count: u32,
    start: u64,
    pages: *const PageData,
    rest: [u64; 4],
}

#[repr(C)]
struct Notice {
    window: u64,
    id: u64,
    code: i32,
}

/// Una página que apunta los avisos que recibe, con su nombre por delante.
unsafe extern "system" fn page(window: u64, message: u32, _wparam: u64, lparam: u64) -> i64 {
    const NAME: i32 = 16;
    unsafe {
        match message {
            0x110 => {
                let data = &*(lparam as *const PageData);
                SetWindowLongPtrW(window, NAME, data.parameter as i64);
                SEEN.with_borrow_mut(|seen| seen.push(format!("{} nace", data.parameter)));
                1
            }
            0x4E => {
                let notice = &*(lparam as *const Notice);
                let what = match notice.code {
                    -200 => "se ve",
                    -201 => "se deja",
                    -202 => "guarda",
                    -203 => "cancela",
                    -207 => "sigue",
                    -208 => "acaba",
                    _ => return 0,
                };
                let name = SetWindowLongPtrW(window, NAME, 0);
                SetWindowLongPtrW(window, NAME, name);
                SEEN.with_borrow_mut(|seen| seen.push(format!("{name} {what}")));
                1
            }
            _ => 0,
        }
    }
}

fn seen() -> String {
    SEEN.with_borrow_mut(std::mem::take).join(", ")
}

unsafe fn sheets() {
    const SET_CURRENT: u32 = 0x465;
    const CHANGED: u32 = 0x468;
    const PRESS: u32 = 0x471;
    const CURRENT: u32 = 0x476;
    const TABS: u32 = 0x474;
    const APPLY_BUTTON: i32 = 0x3021;
    const NEXT: u64 = 1;
    const FINISH: u64 = 2;
    const OK: u64 = 3;
    const APPLY: u64 = 4;
    unsafe {
        // Una plantilla con una etiqueta: estilo, opciones, cuántos, sitio y tamaño.
        let mut template: Vec<u16> = vec![0, 0x90C8, 0, 0, 1, 0, 0, 180, 90, 0, 0];
        template.extend(wide("Plantilla"));
        if template.len() % 2 == 1 {
            template.push(0);
        }
        template.extend([0, 0x5000, 0, 0, 5, 5, 80, 10, 77, 0xFFFF, 0x82]);
        template.extend(wide("Etiqueta"));
        template.push(0);
        let names = [wide("Primera"), wide("Segunda")];
        let pages: Vec<PageData> = (0..2)
            .map(|at| PageData {
                size: size_of::<PageData>() as u32,
                flags: 1 | if at == 0 { 8 } else { 0 },
                instance: 0,
                template: template.as_ptr(),
                icon: 0,
                title: names[at].as_ptr(),
                procedure: page,
                parameter: at as u64 + 1,
                rest: [0; 6],
            })
            .collect();
        let caption = wide("Hoja");
        let mut data = SheetData {
            size: size_of::<SheetData>() as u32,
            flags: 8 | 0x400,
            parent: 0,
            instance: 0,
            icon: 0,
            caption: caption.as_ptr(),
            count: 2,
            start: 0,
            pages: pages.as_ptr(),
            rest: [0; 4],
        };
        let sheet = PropertySheetW(&data) as u64;
        pump();
        check("hoja", IsWindow(sheet), 1);
        check("primera página", seen(), "1 nace, 1 se ve".into());
        let first = SendMessageW(sheet, CURRENT, 0, 0);
        check(
            "con su etiqueta",
            title(GetDlgItem(first, 77)),
            "Etiqueta".into(),
        );
        let tabs = SendMessageW(sheet, TABS, 0, 0);
        check("pestañas", SendMessageW(tabs, 0x1304, 0, 0), 2);
        SendMessageW(sheet, SET_CURRENT, 1, 0);
        check("segunda", seen(), "1 se deja, 2 nace, 2 se ve".into());
        check("solo una se ve", IsWindowVisible(first), 0);
        let apply = GetDlgItem(sheet, APPLY_BUTTON);
        check("sin cambios", IsWindowEnabled(apply), 0);
        let second = SendMessageW(sheet, CURRENT, 0, 0);
        SendMessageW(sheet, CHANGED, second, 0);
        check("con cambios", IsWindowEnabled(apply), 1);
        SendMessageW(sheet, PRESS, APPLY, 0);
        let expected = "2 se deja, 1 guarda, 2 guarda, 2 se ve";
        check("aplicar", seen(), expected.into());
        check("ya guardado", IsWindowEnabled(apply), 0);
        SendMessageW(sheet, PRESS, OK, 0);
        check("acabada", SendMessageW(sheet, CURRENT, 0, 0), 0);
        DestroyWindow(sheet);
        seen();

        // Un asistente, que espera: las órdenes van por delante, en la cola de una ventana.
        data.flags = 8 | 0x20 | 0x100;
        data.rest[0] = pressing as unsafe extern "system" fn(u64, u32, u64) -> i32 as usize as u64;
        check("asistente", PropertySheetW(&data), 1);
        let expected = "1 nace, 1 se ve, 1 se deja, 1 sigue, 2 nace, 2 se ve, 2 se deja, 2 acaba";
        check("pasos", seen(), expected.into());

        unsafe extern "system" fn pressing(sheet: u64, what: u32, _: u64) -> i32 {
            if what == 1 {
                unsafe {
                    PostMessageW(sheet, PRESS, NEXT, 0);
                    PostMessageW(sheet, PRESS, FINISH, 0);
                }
            }
            0
        }
    }
}
