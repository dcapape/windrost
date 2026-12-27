//! Ganchos del propio hilo: en qué orden se llaman y qué pueden cambiar.

use crate::*;

type Procedure = unsafe extern "system" fn(i32, u64, u64) -> u64;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWindowsHookExW(
        kind: i32,
        procedure: Option<Procedure>,
        module: Handle,
        thread: u32,
    ) -> Handle;
    fn UnhookWindowsHookEx(hook: Handle) -> i32;
    fn CallNextHookEx(hook: Handle, code: i32, wparam: u64, lparam: u64) -> u64;
    fn PeekMessageW(message: *mut Message, window: Handle, first: u32, last: u32, how: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

const GET_MESSAGE: i32 = 3;
const SENT: i32 = 4;
const MOUSE: i32 = 7;
const ANSWERED: i32 = 12;
const FIRST: u32 = 0x8001;
const LAST: u32 = 0x8010;

/// Cuenta los mensajes de esta prueba. Los demás los manda el sistema cuando quiere.
unsafe fn told(name: &str, code: i32, wparam: u64, lparam: u64) {
    // SAFETY: es lo que recibe un gancho de este tipo.
    let message = unsafe { &*(lparam as *const Message) };
    if (FIRST..=LAST).contains(&message.message) {
        println!(
            "  {name}: {code} {wparam} {:#x} {}",
            message.message, message.wparam
        );
    }
}

unsafe extern "system" fn older(code: i32, wparam: u64, lparam: u64) -> u64 {
    // SAFETY: como arriba.
    unsafe {
        told("el primero", code, wparam, lparam);
        CallNextHookEx(0, code, wparam, lparam)
    }
}

/// Suma cien a lo que lleva el mensaje antes de pasarlo.
unsafe extern "system" fn newer(code: i32, wparam: u64, lparam: u64) -> u64 {
    // SAFETY: como arriba.
    unsafe {
        told("el segundo", code, wparam, lparam);
        let message = &mut *(lparam as *mut Message);
        if (FIRST..=LAST).contains(&message.message) {
            message.wparam += 100;
        }
        CallNextHookEx(0, code, wparam, lparam)
    }
}

unsafe extern "system" fn mouse(code: i32, wparam: u64, lparam: u64) -> u64 {
    println!("  ratón {code} {wparam:#x}");
    // SAFETY: se pasa lo recibido.
    unsafe { CallNextHookEx(0, code, wparam, lparam) }
}

/// `CWPSTRUCT`: `lParam`, `wParam`, mensaje y ventana.
unsafe extern "system" fn sent(code: i32, wparam: u64, lparam: u64) -> u64 {
    // SAFETY: es lo que recibe un gancho de este tipo.
    unsafe {
        let data = *(lparam as *const [u64; 4]);
        println!(
            "  mandado {code} {} {:#x} {} {}, ventana {}",
            wparam != 0,
            data[2] as u32,
            data[1],
            data[0],
            data[3] != 0
        );
        CallNextHookEx(0, code, wparam, lparam)
    }
}

/// `CWPRETSTRUCT`: la respuesta y, detrás, lo mismo.
unsafe extern "system" fn answered(code: i32, wparam: u64, lparam: u64) -> u64 {
    // SAFETY: como arriba.
    unsafe {
        let data = *(lparam as *const [u64; 5]);
        println!("  contestado {code} {:#x} {}", data[3] as u32, data[0]);
        CallNextHookEx(0, code, wparam, lparam)
    }
}

fn take(kind: u32, how: u32) {
    let mut message = Message::default();
    // SAFETY: el mensaje vive durante la llamada.
    let found = unsafe { PeekMessageW(&mut message, 0, kind, kind, how) };
    println!(
        "  recogido {found} {:#x} {}",
        message.message, message.wparam
    );
}

pub fn compare() {
    let class = wide("Static");
    // SAFETY: los ganchos son funciones de este programa, para su propio hilo.
    unsafe {
        let window = CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 9, 9, 0, 0, 0, 0);
        let thread = GetCurrentThreadId();
        println!(
            "sin función {}",
            SetWindowsHookExW(GET_MESSAGE, None, 0, thread)
        );
        println!("error {}", error());
        let first = SetWindowsHookExW(GET_MESSAGE, Some(older), 0, thread);
        let second = SetWindowsHookExW(GET_MESSAGE, Some(newer), 0, thread);
        println!("puestos {} {}", first != 0, second != 0);
        PostMessageW(window, FIRST, 1, 0);
        take(FIRST, 0);
        take(FIRST, 1);
        println!("sin el segundo {}", UnhookWindowsHookEx(second));
        PostMessageW(window, LAST, 2, 0);
        take(LAST, 1);
        println!("sin el primero {}", UnhookWindowsHookEx(first));
        PostMessageW(window, FIRST, 3, 0);
        take(FIRST, 1);
        println!("otra vez {}", UnhookWindowsHookEx(first));
        println!("error {}", error());
        // Lo que manda un programa no pasa por el gancho del ratón.
        let hook = SetWindowsHookExW(MOUSE, Some(mouse), 0, thread);
        PostMessageW(window, 0x201, 1, 0);
        take(0x201, 1);
        println!("sin el del ratón {}", UnhookWindowsHookEx(hook));
        let text = wide("hola");
        SetWindowTextW(window, text.as_ptr());
        let hooks = [
            SetWindowsHookExW(SENT, Some(sent), 0, thread),
            SetWindowsHookExW(ANSWERED, Some(answered), 0, thread),
        ];
        const TEXT_LENGTH: u32 = 0xE;
        println!("largo {}", SendMessageW(window, TEXT_LENGTH, 0, 0));
        println!("propio {}", SendMessageW(window, FIRST, 5, 6));
        for hook in hooks {
            println!("quitado {}", UnhookWindowsHookEx(hook));
        }
        println!("suelto {}", CallNextHookEx(0, 0, 0, 0));
        DestroyWindow(window);
    }
}
