//! The windowless control (`CreateTextServices`): the test acts as the host. With
//! `ENRIQUECIDO_DETALLE`, it also writes everything that is asked of it.

use crate::control::*;
use std::cell::{Cell, RefCell};
use std::ptr::{self, null, null_mut};

type Object = unsafe extern "system" fn(u64, &[u8; 16], *mut u64) -> i32;

/// A function of an object, by its place in the table.
unsafe fn method<F: Copy>(object: u64, index: usize) -> F {
    unsafe {
        let table = *(object as *const *const u64);
        std::mem::transmute_copy(&*table.add(index))
    }
}

unsafe fn release(object: u64) -> u32 {
    unsafe { method::<unsafe extern "system" fn(u64) -> u32>(object, 2)(object) }
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateDIBSection(
        context: u64,
        header: *const [u32; 10],
        usage: u32,
        bits: *mut *mut u32,
        section: u64,
        offset: u32,
    ) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn DeleteDC(context: u64) -> i32;
    fn GdiFlush() -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
}

/// `CHARFORMATW`, which is half of the one used by `EM_SETCHARFORMAT`.
#[repr(C)]
struct Letter {
    size: u32,
    mask: u32,
    effects: u32,
    height: i32,
    offset: i32,
    color: u32,
    charset: u8,
    pitch: u8,
    name: [u16; 32],
}

/// `PARAFORMAT`.
#[repr(C)]
struct Paragraph {
    size: u32,
    mask: u32,
    numbering: u16,
    reserved: u16,
    left: i32,
    right: i32,
    offset: i32,
    alignment: u16,
    tab_count: u16,
    tabs: [i32; 32],
}

/// `ITextHost`.
#[repr(C)]
struct Host {
    table: *const [*const (); 42],
    references: Cell<u32>,
    window: u64,
    letter: Letter,
    paragraph: Paragraph,
    bits: Cell<u32>,
    bars: Cell<u32>,
    is_clear: Cell<i32>,
    area: Cell<Rect>,
    /// What has been asked of it since the last time.
    calls: RefCell<Vec<String>>,
}

mod bit {
    pub const RICH: u32 = 1;
    pub const MULTILINE: u32 = 2;
    pub const READ_ONLY: u32 = 4;
    pub const PASSWORD: u32 = 0x10;
    pub const HIDES: u32 = 0x20;
    pub const WRAPS: u32 = 0x400;
    pub const BACK_CHANGED: u32 = 0x4000;
}

fn host<'a>(this: u64) -> &'a Host {
    unsafe { &*(this as *const Host) }
}

fn note(this: u64, text: String) {
    host(this).calls.borrow_mut().push(text);
}

const OK: i32 = 0;

unsafe extern "system" fn query(_: u64, id: *const [u8; 16], target: *mut u64) -> i32 {
    if std::env::var_os("ENRIQUECIDO_DETALLE").is_some() {
        println!("    pide {:02x?}", unsafe { *id });
    }
    unsafe { *target = 0 };
    0x8000_4002_u32 as i32
}
unsafe extern "system" fn hold(this: u64) -> u32 {
    let count = host(this).references.get() + 1;
    host(this).references.set(count);
    count
}
unsafe extern "system" fn drop_one(this: u64) -> u32 {
    let count = host(this).references.get() - 1;
    host(this).references.set(count);
    count
}
unsafe extern "system" fn get_context(this: u64) -> u64 {
    unsafe { GetDC(host(this).window) }
}
unsafe extern "system" fn give_context(this: u64, context: u64) -> i32 {
    unsafe { ReleaseDC(host(this).window, context) }
}
unsafe extern "system" fn show_bar(this: u64, bar: i32, on: i32) -> i32 {
    note(this, format!("barra {bar} {on}"));
    1
}
unsafe extern "system" fn enable_bar(this: u64, bar: u32, arrows: u32) -> i32 {
    note(this, format!("activa {bar} {arrows}"));
    1
}
unsafe extern "system" fn bar_range(this: u64, bar: i32, from: i32, to: i32, _: i32) -> i32 {
    note(this, format!("tope {bar} {from} {to}"));
    1
}
unsafe extern "system" fn bar_place(this: u64, bar: i32, at: i32, _: i32) -> i32 {
    note(this, format!("sitio {bar} {at}"));
    1
}
unsafe extern "system" fn invalidate(this: u64, area: *const Rect, erase: i32) {
    let area = unsafe { area.as_ref() };
    note(this, format!("dibujar {area:?} {erase}"));
}
unsafe extern "system" fn view_change(this: u64, update: i32) {
    note(this, format!("vista {update}"));
}
unsafe extern "system" fn create_caret(this: u64, _: u64, width: i32, height: i32) -> i32 {
    note(this, format!("cursor nuevo {width} {height}"));
    1
}
unsafe extern "system" fn show_caret(this: u64, on: i32) -> i32 {
    note(this, format!("cursor visto {on}"));
    1
}
unsafe extern "system" fn place_caret(this: u64, x: i32, y: i32) -> i32 {
    note(this, format!("cursor en {x} {y}"));
    1
}
unsafe extern "system" fn set_timer(this: u64, id: u32, _: u32) -> i32 {
    note(this, format!("reloj {id}"));
    1
}
unsafe extern "system" fn kill_timer(this: u64, id: u32) {
    note(this, format!("sin reloj {id}"));
}
unsafe extern "system" fn scroll(
    this: u64,
    x: i32,
    y: i32,
    _: *const Rect,
    _: *const Rect,
    _: u64,
    _: *mut Rect,
    _: u32,
) {
    note(this, format!("mover {x} {y}"));
}
unsafe extern "system" fn capture(this: u64, on: i32) {
    note(this, format!("captura {on}"));
}
unsafe extern "system" fn focus(this: u64) {
    note(this, "foco".into());
}
unsafe extern "system" fn cursor(this: u64, _: u64, is_text: i32) {
    note(this, format!("puntero {is_text}"));
}
unsafe extern "system" fn to_client(_: u64, point: *mut [i32; 2]) -> i32 {
    unsafe { *point = [(*point)[0] - 500, (*point)[1] - 400] };
    1
}
unsafe extern "system" fn to_screen(_: u64, point: *mut [i32; 2]) -> i32 {
    unsafe { *point = [(*point)[0] + 500, (*point)[1] + 400] };
    1
}
unsafe extern "system" fn activate(this: u64, old: *mut i32) -> i32 {
    note(this, "activar".into());
    unsafe { *old = 0 };
    OK
}
unsafe extern "system" fn deactivate(this: u64, _: i32) -> i32 {
    note(this, "desactivar".into());
    OK
}
unsafe extern "system" fn client(this: u64, area: *mut Rect) -> i32 {
    note(this, "sitio".into());
    unsafe { *area = host(this).area.get() };
    OK
}
unsafe extern "system" fn inset(_: u64, area: *mut Rect) -> i32 {
    // Two screen points, in hundredths of a millimetre.
    let inset = Rect {
        left: 53,
        top: 53,
        right: 53,
        bottom: 53,
    };
    unsafe { *area = inset };
    OK
}
unsafe extern "system" fn letter(this: u64, target: *mut *const Letter) -> i32 {
    unsafe { *target = &host(this).letter };
    OK
}
unsafe extern "system" fn paragraph(this: u64, target: *mut *const Paragraph) -> i32 {
    unsafe { *target = &host(this).paragraph };
    OK
}
unsafe extern "system" fn color(_: u64, index: i32) -> u32 {
    match index {
        5 => 0xF0_FFFF,
        8 => 0x00_0080,
        13 => 0xD7_7800,
        14 => 0xFF_FFFF,
        _ => 0x12_3456,
    }
}
unsafe extern "system" fn back(this: u64, target: *mut i32) -> i32 {
    unsafe { *target = 1 - host(this).is_clear.get() };
    OK
}
unsafe extern "system" fn most(_: u64, target: *mut u32) -> i32 {
    unsafe { *target = 200 };
    OK
}
unsafe extern "system" fn bars(this: u64, target: *mut u32) -> i32 {
    unsafe { *target = host(this).bars.get() };
    OK
}
unsafe extern "system" fn password(_: u64, target: *mut u16) -> i32 {
    unsafe { *target = b'*' as u16 };
    1
}
unsafe extern "system" fn accelerator(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = -1 };
    OK
}
unsafe extern "system" fn extent(this: u64, size: *mut [i32; 2]) -> i32 {
    note(this, "tamaño".into());
    let area = host(this).area.get();
    let units = |pixels: i32| pixels * 2540 / 96;
    unsafe { *size = [units(area.right - area.left), units(area.bottom - area.top)] };
    OK
}
unsafe extern "system" fn ignore(_: u64, _: u64) -> i32 {
    OK
}
unsafe extern "system" fn property_bits(this: u64, mask: u32, target: *mut u32) -> i32 {
    unsafe { *target = host(this).bits.get() & mask };
    OK
}
unsafe extern "system" fn notify(this: u64, code: u32, data: *const u8) -> i32 {
    const SELECTION: u32 = 0x702;
    const FILTER: u32 = 0x700;
    let more = match code {
        // `SELCHANGE` and `MSGFILTER`, after their header.
        SELECTION => format!(" {:?}", unsafe {
            data.add(24).cast::<[i32; 2]>().read_unaligned()
        }),
        FILTER => format!(" {:#x}", unsafe {
            data.add(24).cast::<u32>().read_unaligned()
        }),
        _ => format!(" {}", data.is_null()),
    };
    note(this, format!("aviso {code:#x}{more}"));
    OK
}
unsafe extern "system" fn nothing(_: u64) -> u64 {
    0
}
unsafe extern "system" fn bar_width(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = 0 };
    OK
}

fn table() -> &'static [*const (); 42] {
    Box::leak(Box::new([
        query as *const (),
        hold as *const (),
        drop_one as *const (),
        get_context as *const (),
        give_context as *const (),
        show_bar as *const (),
        enable_bar as *const (),
        bar_range as *const (),
        bar_place as *const (),
        invalidate as *const (),
        view_change as *const (),
        create_caret as *const (),
        show_caret as *const (),
        place_caret as *const (),
        set_timer as *const (),
        kill_timer as *const (),
        scroll as *const (),
        capture as *const (),
        focus as *const (),
        cursor as *const (),
        to_client as *const (),
        to_screen as *const (),
        activate as *const (),
        deactivate as *const (),
        client as *const (),
        inset as *const (),
        letter as *const (),
        paragraph as *const (),
        color as *const (),
        back as *const (),
        most as *const (),
        bars as *const (),
        password as *const (),
        accelerator as *const (),
        extent as *const (),
        ignore as *const (),
        ignore as *const (),
        property_bits as *const (),
        notify as *const (),
        nothing as *const (),
        ignore as *const (),
        bar_width as *const (),
    ]))
}

type Create = unsafe extern "system" fn(u64, *const Host, *mut u64) -> i32;
type Send = unsafe extern "system" fn(u64, u32, u64, u64, *mut u64) -> i32;
type Draw = unsafe extern "system" fn(
    u64,
    u32,
    i32,
    u64,
    u64,
    u64,
    u64,
    *const Rect,
    *const Rect,
    *const Rect,
    u64,
    u32,
    i32,
) -> i32;
type Bar = unsafe extern "system" fn(u64, *mut i32, *mut i32, *mut i32, *mut i32, *mut i32) -> i32;
type SetCursor =
    unsafe extern "system" fn(u64, u32, i32, u64, u64, u64, u64, *const Rect, i32, i32) -> i32;
type Hit = unsafe extern "system" fn(
    u64,
    u32,
    i32,
    u64,
    u64,
    u64,
    u64,
    *const Rect,
    i32,
    i32,
    *mut u32,
) -> i32;
type Natural = unsafe extern "system" fn(
    u64,
    u32,
    u64,
    u64,
    u64,
    u32,
    *const [i32; 2],
    *mut i32,
    *mut i32,
) -> i32;

struct Services {
    object: u64,
    host: &'static Host,
}

impl Services {
    unsafe fn method<F: Copy>(&self, index: usize) -> F {
        unsafe { method(self.object, index) }
    }

    /// `TxSendMessage`: whether it handles it, and what it replies.
    fn send(&self, message: u32, wparam: u64, lparam: u64) -> (String, u64) {
        let mut answer = 0;
        let result = unsafe {
            let send: Send = self.method(3);
            send(self.object, message, wparam, lparam, &mut answer)
        };
        (format!("{result:#x}"), answer)
    }

    /// What has reached the host. What is not a notification, only if the detail is requested.
    fn told(&self, title: &str) {
        let calls = self.host.calls.take();
        if std::env::var_os("ENRIQUECIDO_DETALLE").is_some() {
            println!("    {title}: {calls:?}");
        }
        // `EN_UPDATE` notifies of each drawing, and each one draws in its own way.
        let kept = ["aviso", "captura", "foco"];
        let is_kept = |call: &&String| {
            kept.iter().any(|kept| call.starts_with(kept)) && !call.starts_with("aviso 0x400")
        };
        let mut told: Vec<_> = calls.iter().filter(is_kept).collect();
        // Of the caret, only where it ends up.
        told.extend(calls.iter().rfind(|call| call.starts_with("cursor en")));
        println!("  {title}: {told:?}");
    }

    fn text(&self) -> String {
        let mut text = 0;
        unsafe {
            let get: unsafe extern "system" fn(u64, *mut u64) -> i32 = self.method(13);
            let result = get(self.object, &mut text);
            let shown = match text {
                0 => "(nulo)".into(),
                text => crate::model::take_text(text as *mut u16),
            };
            format!("{result:#x} {shown:?}")
        }
    }

    fn set_text(&self, text: &str) -> i32 {
        unsafe {
            let set: unsafe extern "system" fn(u64, *const u16) -> i32 = self.method(14);
            set(self.object, wide(text).as_ptr())
        }
    }

    fn call(&self, index: usize) -> i32 {
        unsafe {
            let call: unsafe extern "system" fn(u64) -> i32 = self.method(index);
            call(self.object)
        }
    }

    fn change_bits(&self, mask: u32, bits: u32) -> i32 {
        let host = self.host;
        host.bits.set(host.bits.get() & !mask | bits);
        unsafe {
            let change: unsafe extern "system" fn(u64, u32, u32) -> i32 = self.method(19);
            change(self.object, mask, bits)
        }
    }

    /// Draws, and says which background colors there are and whether there are letters in each
    /// quarter.
    fn draw(&self, title: &str, bounds: Option<Rect>) {
        const SIZE: usize = 200;
        let header = [
            40,
            SIZE as u32,
            -(SIZE as i32) as u32,
            1 | 32 << 16,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        unsafe {
            let context = CreateCompatibleDC(0);
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(context, &header, 0, &mut bits, 0, 0);
            let old = SelectObject(context, bitmap);
            let pixels = std::slice::from_raw_parts_mut(bits, SIZE * SIZE);
            pixels.fill(0x00_FF00);
            let draw: Draw = self.method(4);
            let bounds = bounds.as_ref().map_or(null(), ptr::from_ref);
            const CONTENT: u32 = 1;
            const ACTIVE: i32 = 0;
            const INACTIVE: i32 = -1;
            let view = if bounds.is_null() { ACTIVE } else { INACTIVE };
            let none = null();
            let result = draw(
                self.object,
                CONTENT,
                0,
                0,
                0,
                context,
                0,
                bounds,
                none,
                none,
                0,
                0,
                view,
            );
            GdiFlush();
            let color = |x: usize, y: usize| pixels[y * SIZE + x] & 0xFF_FFFF;
            // Where there is something that is not background.
            let back = [0x00_FF00, 0xFF_FFF0];
            let mut ink = [SIZE, SIZE, 0, 0];
            for y in 0..SIZE {
                for x in 0..SIZE {
                    if !back.contains(&color(x, y)) {
                        ink = [ink[0].min(x), ink[1].min(y), ink[2].max(x), ink[3].max(y)];
                    }
                }
            }
            let near = |at: usize| at.div_ceil(16) * 16;
            println!(
                "  {title}: {result:#x} esquina {:06x} dentro {:06x} letras {:?}",
                color(0, 0),
                color(150, 110),
                &ink.map(near)[..2]
            );
            SelectObject(context, old);
            DeleteObject(bitmap);
            DeleteDC(context);
        }
    }

    fn bar(&self, title: &str, index: usize) {
        let mut values = [-7; 5];
        let [a, b, c, d, e] = &mut values;
        let result = unsafe {
            let get: Bar = self.method(index);
            get(self.object, a, b, c, d, e)
        };
        println!("  {title}: {result:#x} {values:?}");
    }

    fn natural(&self, title: &str, mode: u32, width: i32) {
        const HEIGHT: i32 = 100;
        let extent = [width * 2540 / 96, HEIGHT * 2540 / 96];
        let (mut width, mut height) = (width, HEIGHT);
        let result = unsafe {
            let get: Natural = self.method(17);
            let context = GetDC(0);
            let (w, h) = (&mut width, &mut height);
            let result = get(self.object, 1, context, 0, 0, mode, &extent, w, h);
            ReleaseDC(0, context);
            result
        };
        println!("  {title}: {result:#x} {width} {height}");
    }

    /// The baseline of the first line, and how far the caret goes up and down.
    fn numbers(&self) {
        for (title, index) in [("base", 16), ("columna", 15)] {
            let mut value = -7;
            let result = unsafe {
                let get: unsafe extern "system" fn(u64, *mut i32) -> i32 = self.method(index);
                get(self.object, &mut value)
            };
            println!("  {title}: {result:#x} {value}");
        }
        let (mut width, mut height) = (7, 7);
        let result = unsafe {
            let get: unsafe extern "system" fn(u64, *mut u32, *mut u32) -> i32 = self.method(20);
            get(self.object, &mut width, &mut height)
        };
        println!("  guardado: {result:#x} {width} {height}");
        let mut target = 7u64;
        let result = unsafe {
            let get: unsafe extern "system" fn(u64, *mut u64) -> i32 = self.method(18);
            get(self.object, &mut target)
        };
        println!("  destino: {result:#x} {}", target != 0);
        if target != 0 {
            unsafe { release(target) };
        }
    }

    fn hit(&self, x: i32, y: i32) -> (i32, u32) {
        let mut answer = 9;
        unsafe {
            let hit: Hit = self.method(8);
            let area = self.host.area.get();
            let context = GetDC(0);
            let result = hit(
                self.object,
                1,
                0,
                0,
                0,
                context,
                0,
                &area,
                x,
                y,
                &mut answer,
            );
            ReleaseDC(0, context);
            (result, answer)
        }
    }
}

const SERVICES: [u8; 16] = [
    0x40, 0xF7, 0x33, 0x8D, 0x58, 0xCF, 0xCE, 0x11, 0xA8, 0x9D, 0, 0xAA, 0, 0x6C, 0xAD, 0xC5,
];
const DOCUMENT: [u8; 16] = [
    0xC0, 0x97, 0xC4, 0x8C, 0xDF, 0xA1, 0xCE, 0x11, 0x80, 0x98, 0, 0xAA, 0, 0x47, 0xBE, 0x5D,
];

fn services(window: u64, bits: u32) -> Option<Services> {
    let mut name = [0; 32];
    for (to, unit) in name.iter_mut().zip("Segoe UI".encode_utf16()) {
        *to = unit;
    }
    let host: &'static Host = Box::leak(Box::new(Host {
        table: table(),
        references: Cell::new(1),
        window,
        letter: Letter {
            size: 92,
            mask: 0xE000_0000 | 0x4000_003F,
            effects: 0x4000_0000,
            height: 240,
            offset: 0,
            color: 0,
            charset: 0,
            pitch: 0,
            name,
        },
        paragraph: Paragraph {
            size: 156,
            mask: 0x8000_003F,
            numbering: 0,
            reserved: 0,
            left: 0,
            right: 0,
            offset: 0,
            alignment: 1,
            tab_count: 0,
            tabs: [0; 32],
        },
        bits: Cell::new(bits),
        bars: Cell::new(VERTICAL),
        is_clear: Cell::new(0),
        area: Cell::new(Rect {
            left: 10,
            top: 20,
            right: 170,
            bottom: 120,
        }),
        calls: RefCell::default(),
    }));
    unsafe {
        let create = GetProcAddress(library(), c"CreateTextServices".as_ptr().cast());
        let create: Create = std::mem::transmute(create);
        let mut unknown = 0;
        let result = create(0, host, &mut unknown);
        println!("  crear: {result:#x} {}", host.references.get());
        if unknown == 0 {
            return None;
        }
        let mut object = 0;
        let query: Object = method(unknown, 0);
        let result = query(unknown, &SERVICES, &mut object);
        println!("  ITextServices: {result:#x}");
        release(unknown);
        Some(Services { object, host })
    }
}

fn library() -> u64 {
    let name = std::env::var("ENRIQUECIDO_DLL").unwrap_or("msftedit.dll".into());
    unsafe { LoadLibraryW(wide(&name).as_ptr()) }
}

const TIMER: u32 = 0x113;
const MOUSE_MOVE: u32 = 0x200;
const LEFT_DOWN: u32 = 0x201;
const LEFT_UP: u32 = 0x202;
const GOT_FOCUS: u32 = 7;
const LOST_FOCUS: u32 = 8;
const PAINT: u32 = 0xF;
const VERTICAL_SCROLL: u32 = 0x115;
const SET_EVENTS: u32 = 0x445;
const EVENTS: u64 = 0x8_0001;

const fn at(x: u64, y: u64) -> u64 {
    x | y << 16
}

pub fn compare() {
    let window = create("madre", "", POPUP, [0, 0, 300, 200], 0, 0);
    let all = bit::RICH | bit::MULTILINE | bit::WRAPS | bit::HIDES;
    let Some(services) = services(window, all) else {
        return;
    };
    services.told("al crear");
    println!("  avisos: {:?}", services.send(SET_EVENTS, 0, EVENTS));
    println!("  vacío: {}", services.text());
    println!(
        "  poner: {:#x}",
        services.set_text("hola a todo el mundo\nadiós")
    );
    println!("  texto: {}", services.text());
    services.told("al poner");
    println!("  largo: {:?}", services.send(GET_TEXT_LENGTH, 0, 0));
    println!("  tope: {:?}", services.send(em::GET_LIMIT, 0, 0));
    println!("  uno que no es suyo: {:?}", services.send(0x7123, 0, 0));
    println!("  dibujar por mensaje: {:?}", services.send(PAINT, 0, 0).1);

    // When not activated, it is drawn wherever it is told.
    let place = Rect {
        left: 40,
        top: 50,
        right: 190,
        bottom: 190,
    };
    services.draw("parado", Some(place));
    services.natural("lo que ocupa", 1, 1000);
    services.natural("con poco ancho", 1, 60);
    services.natural("líneas enteras", 2, 160);

    // Active, in the host's place.
    let area = services.host.area.get();
    let result = unsafe {
        let activate: unsafe extern "system" fn(u64, *const Rect) -> i32 = services.method(9);
        activate(services.object, &area)
    };
    println!("  activar: {result:#x} {:#x}", services.call(11));
    services.told("al activar");
    println!("  foco: {:?}", services.send(GOT_FOCUS, 0, 0));
    services.told("con el foco");
    services.draw("activo", None);
    println!("  línea: {:?}", services.send(em::LINE_COUNT, 0, 0).1);
    let mut point = [0i32; 2];
    services.send(em::PLACE_OF, &raw mut point as u64, 0);
    println!("  primera letra: {point:?}");
    println!("  escribir: {:?}", services.send(CHARACTER, b'A' as u64, 0));
    services.told("al escribir");
    println!("  tecla sin uso: {:?}", services.send(KEY_DOWN, 0x70, 0));
    println!("  fin: {:?}", services.send(KEY_DOWN, 0x23, 0));
    services.told("al ir al fin");
    println!("  pulsar: {:?}", services.send(LEFT_DOWN, 1, at(13, 26)));
    services.told("al pulsar");
    services.numbers();
    println!(
        "  arrastrar: {:?}",
        services.send(MOUSE_MOVE, 1, at(165, 26))
    );
    println!("  soltar: {:?}", services.send(LEFT_UP, 0, at(165, 26)));
    // Windows does not select anything if the button is not really pressed.
    let mut calls = services.host.calls.borrow_mut();
    calls.retain(|call| !call.starts_with("aviso 0x702"));
    drop(calls);
    services.told("al soltar");
    println!("  otro reloj: {:?}", services.send(TIMER, 77, 0));
    let (_, chosen) = services.send(em::GET_SELECTION, 0, 0);
    println!("  elegido desde: {}", chosen as u16);

    println!(
        "  dentro: {:?} fuera: {:?}",
        services.hit(100, 60),
        services.hit(5, 5)
    );
    services.host.is_clear.set(1);
    println!(
        "  transparente: {:#x}",
        services.change_bits(bit::BACK_CHANGED, 0)
    );
    println!(
        "  sobre letras: {:?} lejos: {:?}",
        services.hit(20, 30),
        services.hit(100, 110)
    );
    services.draw("transparente", None);
    services.host.is_clear.set(0);
    services.change_bits(bit::BACK_CHANGED, 0);
    let result = unsafe {
        let set: SetCursor = services.method(7);
        set(services.object, 1, 0, 0, 0, 0, 0, &area, 60, 60)
    };
    println!("  puntero: {result:#x}");

    let long: String = (1..=12).map(|line| format!("línea {line}\n")).collect();
    services.set_text(&long);
    services.host.calls.take();
    services.bar("vertical", 6);
    services.bar("horizontal", 5);
    println!("  bajar: {:?}", services.send(VERTICAL_SCROLL, 1, 0));
    services.bar("bajada", 6);
    println!(
        "  a un sitio: {:?}",
        services.send(VERTICAL_SCROLL, 4 | 50 << 16, 0)
    );
    services.bar("puesta", 6);

    let change = services.change_bits(bit::READ_ONLY, bit::READ_ONLY);
    let refused = services.send(CHARACTER, b'z' as u64, 0).0;
    println!("  solo leer: {change:#x} {refused}");
    services.host.calls.take();
    println!(
        "  una línea: {:#x}",
        services.change_bits(bit::MULTILINE | bit::READ_ONLY, 0)
    );
    services.set_text("una\ndos");
    println!("  texto: {}", services.text());
    println!("  sin foco: {:?}", services.send(LOST_FOCUS, 0, 0));
    services.told("sin el foco");
    println!(
        "  desactivar: {:#x} {:#x}",
        services.call(12),
        services.call(10)
    );

    // The object model is another face of the same object.
    unsafe {
        let mut document = 0;
        let query: Object = method(services.object, 0);
        println!(
            "  ITextDocument: {:#x}",
            query(services.object, &DOCUMENT, &mut document)
        );
        let mut back = 0;
        let query: Object = method(document, 0);
        println!("  de vuelta: {:#x}", query(document, &SERVICES, &mut back));
        println!("  el mismo: {}", back == services.object);
        release(back);
        println!("  soltar: {}", release(services.object));
        println!("  soltar: {}", release(document));
    }
    println!("  anfitrión: {}", services.host.references.get());

    println!("-- de texto sencillo");
    let Some(services) = self::services(window, 0) else {
        return;
    };
    println!("  vacío: {}", services.text());
    services.set_text("una\ndos");
    println!("  texto: {}", services.text());
    println!("  modo: {:?}", services.send(em::GET_MODE, 0, 0));
    println!("  opciones: {:?}", services.send(em::GET_OPTIONS, 0, 0));
    services.change_bits(bit::PASSWORD, bit::PASSWORD);
    println!("  secreto: {:?}", services.send(0xD2, 0, 0));
    println!("  soltar: {}", unsafe { release(services.object) });
    unsafe { DestroyWindow(window) };

    println!("-- subrayado");
    crate::formats::underlines();
}
