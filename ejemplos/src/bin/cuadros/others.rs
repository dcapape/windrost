//! `ChooseColor`, `ChooseFont`, `FindText` and `ReplaceText`.

use crate::*;
use std::cell::{Cell, RefCell};

/// `CHOOSECOLORW`.
#[repr(C)]
struct Color {
    size: u32,
    owner: Handle,
    instance: Handle,
    result: u32,
    custom: u64,
    flags: u32,
    data: u64,
    hook: Option<Hook>,
    template: u64,
}

/// `LOGFONTW`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct LogFont {
    height: i32,
    width: i32,
    escapement: i32,
    orientation: i32,
    weight: i32,
    italic: u8,
    underline: u8,
    strike_out: u8,
    charset: u8,
    rest: [u8; 4],
    face: [u16; 32],
}

/// `CHOOSEFONTW`.
#[repr(C)]
struct Font {
    size: u32,
    owner: Handle,
    context: Handle,
    font: u64,
    points: i32,
    flags: u32,
    color: u32,
    data: u64,
    hook: Option<Hook>,
    template: u64,
    instance: Handle,
    style: u64,
    kind: u16,
    reserved: u16,
    least: i32,
    most: i32,
}

/// `FINDREPLACEW`.
#[repr(C)]
struct Find {
    size: u32,
    owner: Handle,
    instance: Handle,
    flags: u32,
    find: u64,
    replace: u64,
    find_size: u16,
    replace_size: u16,
    data: u64,
    hook: Option<Hook>,
    template: u64,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn ChooseColorW(asked: *mut Color) -> i32;
    fn ChooseFontW(asked: *mut Font) -> i32;
    fn FindTextW(asked: *mut Find) -> Handle;
    fn ReplaceTextW(asked: *mut Find) -> Handle;
}

/// What is done in a dialog box before accepting.
#[derive(Clone, Copy)]
enum Act {
    /// Types in a field.
    Write(i32, &'static str),
    /// Chooses a text in a drop-down list.
    Choose(i32, &'static str),
    Press(i32),
    /// Writes out what a field says.
    Read(i32),
    /// Whether it can be used.
    Usable(i32),
}
use Act::*;

thread_local! {
    static ACTS: RefCell<Vec<Act>> = const { RefCell::new(Vec::new()) };
}

unsafe fn perform(dialog: Handle, act: Act) {
    // SAFETY: the texts live until each call returns.
    unsafe {
        match act {
            Write(id, text) => {
                SetWindowTextW(GetDlgItem(dialog, id), wide(text).as_ptr());
            }
            Choose(id, text) => {
                const SELECT_STRING: u32 = 0x14D;
                const CHANGED: u64 = 1;
                let list = GetDlgItem(dialog, id);
                let text = wide(text);
                let found = SendMessageW(list, SELECT_STRING, u64::MAX, text.as_ptr() as u64);
                println!("  elegir en {id:#x}: {}", found != u64::MAX);
                SendMessageW(dialog, COMMAND, CHANGED << 16 | id as u64, list);
            }
            Press(id) => {
                let button = GetDlgItem(dialog, id);
                const CLICK: u32 = 0xF5;
                SendMessageW(button, CLICK, 0, 0);
            }
            Read(id) => {
                let mut text = [0u16; 100];
                GetWindowTextW(GetDlgItem(dialog, id), text.as_mut_ptr(), 100);
                println!("  {id:#x}: «{}»", narrow(&text));
            }
            Usable(id) => {
                let control = GetDlgItem(dialog, id);
                println!("  {id:#x}: {} {}", control != 0, IsWindowEnabled(control));
            }
        }
    }
}

unsafe extern "system" fn hook(window: Handle, message: u32, w: u64, _: u64) -> u64 {
    const START: u32 = 0x8000 + 55;
    const POLL: u64 = 0x5550;
    // SAFETY: no llevan punteros.
    unsafe {
        match message {
            INIT_DIALOG => {
                hide(window);
                PostMessageW(window, START, 0, 0);
                return 1;
            }
            START => {
                hide(window);
                for act in ACTS.take() {
                    perform(window, act);
                }
                SetTimer(window, POLL, 60, 0);
                PostMessageW(window, COMMAND, OK, 0);
            }
            TIMER if w == POLL => {
                // If it does not allow accepting, it asks; it is answered and canceled.
                let asked = GetLastActivePopup(window);
                if asked != window && asked != 0 {
                    println!("  pregunta");
                    hide(asked);
                    KillTimer(window, POLL);
                    // When there is only one button, its number is the cancel one.
                    let only = if GetDlgItem(asked, OK as i32) != 0 {
                        OK
                    } else {
                        CANCEL
                    };
                    PostMessageW(asked, COMMAND, only, 0);
                    SetTimer(window, POLL + 1, 200, 0);
                }
            }
            TIMER if w == POLL + 1 => {
                KillTimer(window, w);
                println!("  se cancela");
                PostMessageW(window, COMMAND, CANCEL, 0);
            }
            _ => {}
        }
    }
    0
}

fn color(name: &str, start: u32, flags: u32, acts: &[Act]) {
    const HOOK: u32 = 0x10;
    println!("{name}");
    ACTS.set(acts.to_vec());
    let mut custom = [0xFFFFFFu32; 16];
    custom[1] = 0x112233;
    let mut asked = Color {
        size: size_of::<Color>() as u32,
        owner: 0,
        instance: 0,
        result: start,
        custom: custom.as_mut_ptr() as u64,
        flags: flags | HOOK,
        data: 0,
        hook: Some(hook),
        template: 0,
    };
    // SAFETY: everything it carries lives until it returns.
    let result = unsafe { ChooseColorW(&mut asked) };
    println!(
        "  = {result} {} {:#08x} {:#x}",
        error(),
        asked.result,
        asked.flags
    );
    println!("  {:x?}", &custom[..4]);
}

fn font(name: &str, start: LogFont, flags: u32, acts: &[Act]) {
    const HOOK: u32 = 0x8;
    const SCREEN: u32 = 1;
    println!("{name}");
    ACTS.set(acts.to_vec());
    let mut chosen = start;
    let mut asked = Font {
        size: size_of::<Font>() as u32,
        owner: 0,
        context: 0,
        font: &raw mut chosen as u64,
        points: 0,
        flags: flags | HOOK | SCREEN,
        color: 0xFF,
        data: 0,
        hook: Some(hook),
        template: 0,
        instance: 0,
        style: 0,
        kind: 0,
        reserved: 0,
        least: 8,
        most: 30,
    };
    // SAFETY: everything it carries lives until it returns.
    let result = unsafe { ChooseFontW(&mut asked) };
    println!(
        "  = {result} {} puntos {} color {:#x}",
        error(),
        asked.points,
        asked.color
    );
    let LogFont {
        height,
        weight,
        italic,
        underline,
        strike_out,
        ..
    } = chosen;
    println!(
        "  «{}» {height} {weight} {italic} {underline} {strike_out}",
        narrow(&chosen.face)
    );
}

fn named(face: &str, height: i32) -> LogFont {
    let mut font = LogFont {
        height,
        weight: 400,
        ..LogFont::default()
    };
    for (target, unit) in font.face.iter_mut().zip(wide(face)) {
        *target = unit;
    }
    font
}

thread_local! {
    static FIND_MESSAGE: Cell<u32> = const { Cell::new(0) };
}

/// Lets messages out until there are none left.
fn pump(owner: Handle) {
    let mut message = Message::default();
    // SAFETY: the pointer is valid.
    unsafe {
        while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
            if message.message == FIND_MESSAGE.get() && message.window == owner {
                println!("en la cola");
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// The window that the find dialog box notifies.
unsafe extern "system" fn owner(
    window: Handle,
    message: u32,
    w: u64,
    l: u64,
    _: u64,
    _: u64,
) -> u64 {
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn DefSubclassProc(window: Handle, message: u32, w: u64, l: u64) -> u64;
    }
    // SAFETY: it is the structure given when it was opened.
    unsafe {
        if message == FIND_MESSAGE.get() {
            let asked = &*(l as *const Find);
            let text = |at: u64| narrow(std::slice::from_raw_parts(at as *const u16, 20));
            println!(
                "  aviso {:#x} «{}» «{}»",
                asked.flags,
                text(asked.find),
                if asked.replace != 0 {
                    text(asked.replace)
                } else {
                    String::new()
                }
            );
            return 0;
        }
        DefSubclassProc(window, message, w, l)
    }
}

fn find(name: &str, replaces: bool, flags: u32, start: &str, acts: &[Act]) {
    type Added = unsafe extern "system" fn(Handle, u32, u64, u64, u64, u64) -> u64;
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(window: Handle, added: Added, id: u64, data: u64) -> i32;
    }
    println!("{name}");
    let (mut what, mut with) = ([0u16; 20], [0u16; 20]);
    for (target, unit) in what.iter_mut().zip(wide(start)) {
        *target = unit;
    }
    let class = wide("Static");
    // SAFETY: everything it carries lives until the dialog box closes.
    unsafe {
        FIND_MESSAGE.set(RegisterWindowMessageW(wide("commdlg_FindReplace").as_ptr()));
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x8000_0000,
            -4000,
            -3000,
            300,
            200,
            0,
            0,
            0,
            0,
        );
        SetWindowSubclass(window, owner, 1, 0);
        let mut asked = Find {
            size: size_of::<Find>() as u32,
            owner: window,
            instance: 0,
            flags,
            find: what.as_mut_ptr() as u64,
            replace: with.as_mut_ptr() as u64,
            find_size: 40,
            replace_size: 40,
            data: 0,
            hook: None,
            template: 0,
        };
        let dialog = match replaces {
            true => ReplaceTextW(&mut asked),
            false => FindTextW(&mut asked),
        };
        println!("  {} {} {}", dialog != 0, error(), IsWindowVisible(dialog));
        hide(dialog);
        for act in acts {
            perform(dialog, *act);
            pump(window);
        }
        SendMessageW(dialog, COMMAND, CANCEL, 0);
        pump(window);
        println!("  cerrado: {}", IsWindow(dialog) == 0);
    }
}

const RED: i32 = 706;
const GREEN: i32 = 707;
const BLUE: i32 = 708;
const HUE: i32 = 703;
const SATURATION: i32 = 704;
const LIGHT: i32 = 705;

const FACES: i32 = 0x470;
const SIZES: i32 = 0x472;
const STRIKE_OUT: i32 = 0x410;

const WHAT: i32 = 0x480;
const WITH: i32 = 0x481;
const REPLACE: i32 = 0x400;
const REPLACE_ALL: i32 = 0x401;
const WHOLE: i32 = 0x410;
const NEXT: i32 = 1;
const UP: i32 = 0x420;

pub fn compare() {
    const START: u32 = 1;
    const OPEN: u32 = 2;
    color("color: el de partida", 0x4080FF, START, &[]);
    color("color: sin partida", 0x4080FF, 0, &[]);
    color(
        "color: escrito",
        0,
        START | OPEN,
        &[
            Write(RED, "10"),
            Write(GREEN, "200"),
            Write(BLUE, "90"),
            Read(HUE),
            Read(SATURATION),
            Read(LIGHT),
        ],
    );
    color(
        "color: por tono",
        0x8080FF,
        START | OPEN,
        &[
            Read(HUE),
            Read(SATURATION),
            Read(LIGHT),
            Write(HUE, "80"),
            Write(SATURATION, "240"),
            Write(LIGHT, "120"),
            Read(RED),
            Read(GREEN),
            Read(BLUE),
        ],
    );
    color("color: guardado", 0x030201, START | OPEN, &[Press(712)]);
    color(
        "color: demasiado",
        0,
        START | OPEN,
        &[Write(RED, "999"), Read(RED)],
    );

    const FROM_FONT: u32 = 0x40;
    const EFFECTS: u32 = 0x100;
    const LIMITED: u32 = 0x2000;
    font(
        "letra: la de partida",
        named("Courier New", -16),
        FROM_FONT,
        &[Read(SIZES)],
    );
    font(
        "letra: otra",
        named("Courier New", -16),
        FROM_FONT,
        &[Choose(FACES, "Segoe UI"), Write(SIZES, "24")],
    );
    font(
        "letra: tachada",
        named("Segoe UI", -12),
        FROM_FONT | EFFECTS,
        &[Press(STRIKE_OUT)],
    );
    font(
        "letra: fuera de medida",
        named("Segoe UI", -12),
        FROM_FONT | LIMITED,
        &[Write(SIZES, "7")],
    );

    const DOWN: u32 = 1;
    let checks = [Usable(NEXT), Usable(REPLACE), Usable(WHOLE), Usable(WITH)];
    find("buscar vacío", false, DOWN, "", &checks);
    find(
        "buscar",
        false,
        DOWN,
        "algo",
        &[
            Usable(NEXT),
            Read(WHAT),
            Press(NEXT),
            Write(WHAT, "otra cosa"),
            Press(NEXT),
        ],
    );
    find(
        "buscar sin algunas cosas",
        false,
        0x4000 | 0x1_0000 | 0x800,
        "algo",
        &[Usable(WHOLE), Usable(UP), Press(NEXT)],
    );
    find("reemplazar vacío", true, 0, "", &checks);
    find(
        "reemplazar",
        true,
        DOWN,
        "uno",
        &[
            Write(WITH, "dos"),
            Press(NEXT),
            Press(REPLACE),
            Press(REPLACE_ALL),
        ],
    );
}

pub fn interactive(which: &str) {
    match which {
        "color" => {
            let mut custom = [0xFFFFFFu32; 16];
            let mut asked = Color {
                size: size_of::<Color>() as u32,
                owner: 0,
                instance: 0,
                result: 0x4080FF,
                custom: custom.as_mut_ptr() as u64,
                flags: 3,
                data: 0,
                hook: None,
                template: 0,
            };
            println!("cuadro de color");
            // SAFETY: everything it carries lives until it returns.
            let result = unsafe { ChooseColorW(&mut asked) };
            println!("{result} {:#08x}", asked.result);
        }
        "font" => {
            let mut chosen = named("Segoe UI", -16);
            let mut asked = Font {
                size: size_of::<Font>() as u32,
                owner: 0,
                context: 0,
                font: &raw mut chosen as u64,
                points: 0,
                flags: 0x141,
                color: 0,
                data: 0,
                hook: None,
                template: 0,
                instance: 0,
                style: 0,
                kind: 0,
                reserved: 0,
                least: 0,
                most: 0,
            };
            println!("cuadro de letra");
            // SAFETY: everything it carries lives until it returns.
            let result = unsafe { ChooseFontW(&mut asked) };
            println!(
                "{result} «{}» {} {}",
                narrow(&chosen.face),
                chosen.height,
                chosen.weight
            );
        }
        _ => search(which == "replace"),
    }
}

/// Opens the find or the replace dialog box, which do not stop the program, and tells what they ask
/// for until it is closed.
fn search(replaces: bool) {
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(window: Handle, added: Added, id: u64, data: u64) -> i32;
    }
    type Added = unsafe extern "system" fn(Handle, u32, u64, u64, u64, u64) -> u64;
    const OVERLAPPED: u32 = 0x10CF_0000;
    let (mut what, mut with) = ([0u16; 20], [0u16; 20]);
    let (class, title) = (wide("Static"), wide("Texto"));
    // SAFETY: everything it carries lives until the dialog box closes.
    unsafe {
        FIND_MESSAGE.set(RegisterWindowMessageW(wide("commdlg_FindReplace").as_ptr()));
        let (class, title) = (class.as_ptr(), title.as_ptr());
        let window = CreateWindowExW(0, class, title, OVERLAPPED, 80, 60, 700, 500, 0, 0, 0, 0);
        SetWindowSubclass(window, owner, 1, 0);
        let mut asked = Find {
            size: size_of::<Find>() as u32,
            owner: window,
            instance: 0,
            flags: 1,
            find: what.as_mut_ptr() as u64,
            replace: with.as_mut_ptr() as u64,
            find_size: 40,
            replace_size: 40,
            data: 0,
            hook: None,
            template: 0,
        };
        let dialog = match replaces {
            true => ReplaceTextW(&mut asked),
            false => FindTextW(&mut asked),
        };
        println!(
            "cuadro de {}",
            if replaces { "reemplazar" } else { "buscar" }
        );
        let mut message = Message::default();
        while IsWindow(dialog) != 0 && GetMessageW(&mut message, 0, 0, 0) > 0 {
            if IsDialogMessageW(dialog, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        println!("cuadro cerrado");
    }
}
