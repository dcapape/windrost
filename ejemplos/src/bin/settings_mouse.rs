//! The mouse: what programs can change of it, its page of the settings window, and that it is all kept
//! after a restart. Who moves it is `cargo xtask test settings-mouse`.

#![allow(non_snake_case)]

#[path = "settings/window.rs"]
mod window;

use std::ffi::c_void;
use std::io::{Write, stdout};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::thread::sleep;
use std::time::Duration;
use window::{Result, after, choose, drag, is_checked, open, power, press, wait, wide};

/// It is there when this has already restarted the machine.
const MARK: &str = r"C:\Temp\settings-mouse";

const GET_ACCELERATION: u32 = 0x03;
const SET_ACCELERATION: u32 = 0x04;
const SET_DOUBLE_CLICK: u32 = 0x20;
const SET_SWAPPED: u32 = 0x21;
const GET_LINES: u32 = 0x68;
const SET_LINES: u32 = 0x69;
const GET_CHARACTERS: u32 = 0x6C;
const SET_CHARACTERS: u32 = 0x6D;
const GET_SPEED: u32 = 0x70;
const SET_SPEED: u32 = 0x71;

const PRECISE: &str = "Más rápido cuanto más deprisa se mueve";

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: usize,
        menu: usize,
        module: usize,
        data: *const c_void,
    ) -> usize;
    fn DestroyWindow(window: usize) -> i32;
    fn GetDoubleClickTime() -> u32;
    fn GetSystemMetrics(what: i32) -> i32;
    fn SendMessageW(window: usize, message: u32, w: usize, l: usize) -> isize;
    fn SetDoubleClickTime(time: u32) -> i32;
    fn SwapMouseButton(swap: i32) -> i32;
    fn SystemParametersInfoW(action: u32, value: u32, target: *mut c_void, flags: u32) -> i32;
}

fn number(action: u32) -> u32 {
    let mut value = 77;
    unsafe { SystemParametersInfoW(action, 0, (&raw mut value).cast(), 0) };
    value
}

fn set(action: u32, value: u32) -> i32 {
    unsafe { SystemParametersInfoW(action, value, null_mut(), 0) }
}

fn set_speed(speed: usize) -> i32 {
    unsafe { SystemParametersInfoW(SET_SPEED, 0, speed as *mut c_void, 0) }
}

fn acceleration() -> [i32; 3] {
    let mut all = [77; 3];
    unsafe { SystemParametersInfoW(GET_ACCELERATION, 0, all.as_mut_ptr().cast(), 0) };
    all
}

fn is_swapped() -> bool {
    unsafe { GetSystemMetrics(23) != 0 }
}

fn all() -> String {
    format!(
        "velocidad {}, aceleración {:?}, rueda {} y {}, doble clic {}, cambiados {}",
        number(GET_SPEED),
        acceleration(),
        number(GET_LINES) as i32,
        number(GET_CHARACTERS) as i32,
        unsafe { GetDoubleClickTime() },
        is_swapped()
    )
}

/// The first row that is seen of a list, after a notch of the wheel.
fn turned() -> isize {
    const ADD: u32 = 0x180;
    const GET_TOP: u32 = 0x18E;
    const WHEEL: u32 = 0x20A;
    const DOWN: usize = -120i32 as u32 as usize & 0xFFFF;
    const SCROLLS: u32 = 0x20_0000;
    let class = wide("LISTBOX");
    unsafe {
        let title = null();
        let list = CreateWindowExW(
            0,
            class.as_ptr(),
            title,
            SCROLLS,
            0,
            0,
            100,
            100,
            0,
            0,
            0,
            null(),
        );
        for row in 0..100 {
            let text = wide(&row.to_string());
            SendMessageW(list, ADD, 0, text.as_ptr() as usize);
        }
        SendMessageW(list, WHEEL, DOWN << 16, 0);
        let top = SendMessageW(list, GET_TOP, 0, 0);
        DestroyWindow(list);
        top
    }
}

fn functions() {
    println!("al empezar: {}", all());
    println!("una muesca: {}", turned());
    let mut precise = [6, 10, 1];
    let speeds = [0, 21, 20, 1].map(set_speed);
    let lines = [101, 7].map(|lines| set(SET_LINES, lines));
    let rest = [set(SET_CHARACTERS, 5), set(SET_SWAPPED, 1), unsafe {
        SystemParametersInfoW(SET_ACCELERATION, 0, precise.as_mut_ptr().cast(), 0)
    }];
    println!("cambiar: {speeds:?} {lines:?} {rest:?}");
    println!(
        "doble clic: {} {}",
        unsafe { SetDoubleClickTime(9000) },
        unsafe { GetDoubleClickTime() }
    );
    println!("otro: {}", set(SET_DOUBLE_CLICK, 300));
    println!("cambiado: {}", all());
    println!("otra muesca: {}", turned());
    println!("una página: {}", set(SET_LINES, u32::MAX));
    println!("y otra: {}", turned() > 10);
    println!("ya estaban: {}", unsafe { SwapMouseButton(0) });
    println!("ya no: {}", unsafe { SwapMouseButton(0) });
    set_speed(10);
    set(SET_LINES, 3);
    set(SET_CHARACTERS, 3);
    unsafe {
        SetDoubleClickTime(0);
        SystemParametersInfoW(SET_ACCELERATION, 0, [0; 3].as_mut_ptr().cast(), 0);
    }
    println!("como al principio: {}", all());
}

fn say(text: &str) {
    println!("{text}");
    stdout().flush().ok();
}

fn main() -> Result {
    if Path::new(MARK).exists() {
        std::fs::remove_file(MARK)?;
        println!("tras reiniciar: {}", all());
        return power("/s");
    }
    functions();

    let mut settings = open("ms-settings:mousetouchpad", "Ratón")?;
    let texts = || ["Velocidad", "Rueda", "Doble clic"].map(|name| after(name, 2).1);
    println!("se ve: {:?}", texts());
    println!("sin panel: {}", after("Panel táctil", 0).0 == 0);
    say("pulsa la casilla.");
    println!("casilla: {}", wait(|| acceleration()[2] != 0));
    drag(after("Velocidad", 1).0, 105, 250);
    drag(after("Rueda", 1).0, 37, 250);
    drag(after("Doble clic", 1).0, 92, 5);
    println!("arrastrado: {:?} {}", texts(), all());
    choose(("Botón principal", 281), 1);
    println!("botón: {}", wait(is_swapped));
    sleep(Duration::from_millis(1500));
    say("pulsa con el izquierdo.");
    sleep(Duration::from_millis(3000));
    println!("con el izquierdo: {}", is_checked(PRECISE, 0));
    say("pulsa con el derecho.");
    println!("con el derecho: {}", wait(|| acceleration()[2] == 0));
    // What another program changes is seen at once.
    set_speed(4);
    println!("desde fuera: {}", wait(|| after("Velocidad", 2).1 == "4"));
    press(after(PRECISE, 0).0);
    say("foto del ratón.");
    sleep(Duration::from_millis(2500));
    let mut second = open("red", "Red")?;
    second.wait()?;
    say("foto de la red.");
    sleep(Duration::from_millis(2500));
    settings.kill()?;
    std::fs::write(MARK, "")?;
    // It is written a moment later.
    sleep(Duration::from_secs(3));
    power("/r")
}
