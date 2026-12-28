//! Un dibujo en una ventana, para verlo.

use crate::com::*;
use crate::paint::{Properties, Stop, solid, stops};
use crate::shapes::{self, Stroke};

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        more: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        menu: u64,
        module: u64,
        data: u64,
    ) -> u64;
    fn DefWindowProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn DispatchMessageW(message: *const [u64; 6]) -> u64;
    fn GetMessageW(message: *mut [u64; 6], window: u64, first: u32, last: u32) -> i32;
    fn PostQuitMessage(code: i32);
    fn RegisterClassW(class: *const Class) -> u16;
}

#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(u64, u32, u64, u64) -> u64,
    extra: [i32; 2],
    module: u64,
    icon: u64,
    cursor: u64,
    background: u64,
    menu: *const u16,
    name: *const u16,
}

unsafe extern "system" fn procedure(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const DESTROY: u32 = 2;
    if message == DESTROY {
        // SAFETY: no tiene requisitos.
        unsafe { PostQuitMessage(0) };
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

pub fn run(factory: Object) {
    const VISIBLE_WINDOW: u32 = 0x10CF_0000;
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (name, title) = (wide("Direct2D"), wide("Direct2D"));
    // SAFETY: los punteros duran toda la llamada.
    unsafe {
        RegisterClassW(&Class {
            style: 0,
            procedure,
            extra: [0; 2],
            module: 0,
            icon: 0,
            cursor: 0,
            background: 0,
            menu: std::ptr::null(),
            name: name.as_ptr(),
        });
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            title.as_ptr(),
            VISIBLE_WINDOW,
            50,
            50,
            640,
            440,
            0,
            0,
            0,
            0,
        );
        let properties = Properties {
            kind: 0,
            format: [0; 2],
            dpi: [0.0; 2],
            usage: 0,
            level: 0,
        };
        #[repr(C)]
        struct Window(u64, [u32; 2], u32);
        let own = Window(window, [0; 2], 0);
        let target = make!(factory, 14, *const Properties: &properties, *const Window: &own);
        let mut size = [0_u32; 2];
        call!(target, 54, *mut [u32; 2]: &mut size => u64);
        println!(
            "ventana: {} {size:?} {}",
            call!(target, 59 => u64) == window,
            call!(target, 57 => u32)
        );
        call!(target, 48 => ());
        draw(factory, target);
        println!("dibujado: {:#x}", call!(target, 49, u64: 0, u64: 0 => i32));
        let mut message = [0; 6];
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            DispatchMessageW(&message);
        }
        println!("quedan {}", release(target));
    }
}

unsafe fn draw(factory: Object, target: Object) {
    unsafe {
        call!(target, 47, *const Color: &[0.95, 0.96, 0.98, 1.0] => ());
        let blue = solid(target, [0.0, 0.47, 0.84, 1.0]);
        let dark = solid(target, [0.12, 0.13, 0.16, 1.0]);
        // Una tarjeta con los colores fundidos y el borde redondeado.
        let all = [
            Stop(0.0, [0.0, 0.47, 0.84, 1.0]),
            Stop(1.0, [0.55, 0.2, 0.75, 1.0]),
        ];
        let colors = stops(target, &all, 0, 0);
        let line = [20.0_f32, 20.0, 300.0, 180.0];
        let faded = make!(target, 10, *const [f32; 4]: &line, u64: 0, u64: colors);
        let card = [20.0_f32, 20.0, 300.0, 180.0, 16.0, 16.0];
        call!(target, 19, *const [f32; 6]: &card, u64: faded => ());
        // Unos círculos que se transparentan.
        for (at, color) in [[1.0, 0.3, 0.2], [0.2, 0.8, 0.3], [1.0, 0.8, 0.0]]
            .into_iter()
            .enumerate()
        {
            let [red, green, blue] = color;
            let brush = solid(target, [red, green, blue, 0.6]);
            let round = [380.0 + at as f32 * 50.0, 90.0, 50.0, 50.0];
            call!(target, 21, *const [f32; 4]: &round, u64: brush => ());
            release(brush);
        }
        // Las líneas, con sus remates y sus trazos.
        for (at, (cap, pattern)) in [(2, 0), (2, 2), (0, 1), (3, 3)].into_iter().enumerate() {
            let stroke = Stroke {
                start: cap,
                end: cap,
                dash: cap,
                join: 0,
                miter: 10.0,
                pattern,
                offset: 0.0,
            };
            let style = shapes::style(factory, &stroke, &[]);
            let y = 215.0 + at as f32 * 22.0;
            call!(target, 15, Spot: Spot(30.0, y), Spot: Spot(290.0, y), u64: blue, f32: 8.0,
                u64: style => ());
            release(style);
        }
        let star = [
            [470.0, 180.0],
            [500.0, 275.0],
            [420.0, 215.0],
            [520.0, 215.0],
            [440.0, 275.0],
        ];
        let star = shapes::polygon(factory, &star);
        call!(target, 23, u64: star, u64: faded, u64: 0 => ());
        call!(target, 22, u64: star, u64: dark, f32: 2.0, u64: 0 => ());
        release(star);
        text(target, dark);
        for object in [blue, dark, faded, colors] {
            release(object);
        }
    }
}

unsafe fn text(target: Object, brush: Object) {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (family, locale) = (wide("Segoe UI"), wide("es-es"));
    let letters = letters();
    unsafe {
        for (y, size, text) in [
            (305.0, 28.0, "Letras de Direct2D"),
            (
                345.0,
                14.0,
                "El veloz murciélago hindú comía feliz cardillo y kiwi.",
            ),
            (
                368.0,
                11.0,
                "La cigüeña tocaba el saxofón detrás del palenque de paja.",
            ),
        ] {
            let text = wide(text);
            let format = make!(letters, 15, *const u16: family.as_ptr(), u64: 0, u32: 400,
                u32: 0, u32: 5, f32: size, *const u16: locale.as_ptr());
            let area = [20.0, y, 600.0, y + 50.0];
            call!(target, 27, *const u16: text.as_ptr(), u32: text.len() as u32 - 1,
                u64: format, *const Rect: &area, u64: brush, u32: 0, u32: 0 => ());
            release(format);
        }
        // Girado, y con el color de otro pincel.
        let text = wide("Girado");
        let format = make!(letters, 15, *const u16: family.as_ptr(), u64: 0, u32: 400, u32: 0,
            u32: 5, f32: 30.0, *const u16: locale.as_ptr());
        let turn = [0.94, -0.34, 0.34, 0.94, 500.0, 390.0];
        call!(target, 30, *const Matrix: &turn => ());
        call!(target, 27, *const u16: text.as_ptr(), u32: 6, u64: format,
            *const Rect: &[0.0, -50.0, 200.0, 0.0], u64: brush, u32: 0, u32: 0 => ());
        call!(target, 30, *const Matrix: &SAME => ());
        release(format);
    }
    release(letters);
}
