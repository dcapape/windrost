//! The less common controls: calendar, dates, IP addresses, hot keys, drop-down with icons,
//! animations and pager. First they are queried and their replies are checked; then the window
//! stays open to try them with the mouse.

use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

type Time = [u16; 8];

static FAILURES: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(name: &str, found: T, expected: T) {
    if found == expected {
        println!("  bien: {name}");
    } else {
        FAILURES.fetch_add(1, Ordering::Relaxed);
        println!("  MAL: {name}: {found:?}, y no {expected:?}");
    }
}

/// The last notifications that have arrived: who and which.
fn notices(action: impl FnOnce()) -> Vec<(u64, i32)> {
    NOTICES.with_borrow_mut(Vec::clear);
    action();
    NOTICES.with_borrow(Vec::clone)
}

thread_local! {
    static NOTICES: RefCell<Vec<(u64, i32)>> = const { RefCell::new(Vec::new()) };
}

const CALENDAR: u64 = 1;
const DATE: u64 = 2;
const TIME: u64 = 3;
const ADDRESS: u64 = 4;
const SHORTCUT: u64 = 5;
const ICONS: u64 = 6;
const MOVIE: u64 = 7;
const PAGER: u64 = 8;
const CHECKED: u64 = 9;
const WRITABLE: u64 = 10;

fn day(year: u16, month: u16, day: u16) -> Time {
    [year, month, 0, day, 0, 0, 0, 0]
}

/// Without the day of the week or the time.
fn date(time: Time) -> (u16, u16, u16) {
    (time[0], time[1], time[3])
}

fn calendar(parent: Handle) {
    const MULTIPLE: u32 = 2;
    println!("== calendario");
    let one = Control::new("SysMonthCal32", 0, [0, 0, 10, 10], parent, CALENDAR);
    let mut size = Rect::default();
    check("medida", one.with(0x1009, 0, &mut size), 1);
    check("cabe algo", size.right > 100 && size.bottom > 100, true);
    // SAFETY: no lleva punteros.
    unsafe { MoveWindow(one.0, 0, 0, size.right, size.bottom, 1) };
    check(
        "poner un día",
        one.with(0x1002, 0, &mut day(2024, 2, 29)),
        1,
    );
    let mut now = Time::default();
    check("leerlo", one.with(0x1001, 0, &mut now), 1);
    check("es el que era", date(now), (2024, 2, 29));
    check("fue jueves", now[2], 4);
    check(
        "un día que no existe",
        one.with(0x1002, 0, &mut day(2023, 2, 29)),
        0,
    );
    check("un mes", one.send(0x1017, 0, 0), 1);
    let mut range = [Time::default(); 2];
    check("con los que asoman", one.with(0x1007, 1, &mut range), 3);
    check("desde enero", date(range[0]), (2024, 1, 1));
    check("hasta marzo", date(range[1]), (2024, 3, 31));
    // The keyboard: the same day a month later, and the last one of the month.
    let told = notices(|| {
        one.send(KEY_DOWN, 0x22, 1);
    });
    check("avisa del cambio", told, vec![(CALENDAR, -749)]);
    one.with(0x1001, 0, &mut now);
    check("página abajo", date(now), (2024, 3, 29));
    one.send(KEY_DOWN, 0x23, 1);
    one.with(0x1001, 0, &mut now);
    check("fin", date(now), (2024, 3, 31));
    // Limits.
    let mut limits = [day(2024, 1, 10), day(2024, 3, 20)];
    check("poner límites", one.with(0x1012, 3, &mut limits), 1);
    one.with(0x1001, 0, &mut now);
    check("entra en ellos", date(now), (2024, 3, 20));
    check(
        "fuera no se puede",
        one.with(0x1002, 0, &mut day(2024, 4, 1)),
        0,
    );
    check("los límites", one.with(0x1011, 0, &mut range), 3);
    check("quitarlos", one.with(0x1012, 0, &mut limits), 1);
    // The other views.
    let told = notices(|| {
        one.send(0x1020, 0, 1);
    });
    check("ver el año", told, vec![(CALENDAR, -750)]);
    check("es la del año", one.send(0x1016, 0, 0), 1);
    one.send(0x1020, 0, 0);
    // The first day of the week: Sunday, and what is in the first cell.
    one.with(0x1002, 0, &mut day(2024, 9, 1));
    one.send(0x100F, 0, 6);
    check("empieza en domingo", one.send(0x1010, 0, 0) & 0xFFFF, 6);
    let mut grid = vec![0u8; 96];
    let at = grid.as_mut_ptr() as u64;
    // SAFETY: it is an `MCGRIDINFO`: size, a cell, its date and its position.
    let cell: Rect = unsafe {
        for (place, value) in [(0, 96), (4, 8), (8, 3), (12, 0), (16, 0), (20, 0)] {
            put(at, place, value);
        }
        check("la primera casilla", one.send(0x1018, 0, at), 1);
        check("es el día 1", date(field(at, 28)), (2024, 9, 1));
        field(at, 60)
    };
    let mut hit = vec![0u8; 60];
    let at = hit.as_mut_ptr() as u64;
    // SAFETY: it is an `MCHITTESTINFO`.
    unsafe {
        put(at, 0, 60u32);
        put(at, 4, cell.left + 2);
        put(at, 8, cell.top + 2);
        check("lo que hay en ella", one.send(0x100E, 0, at), 0x2_0001);
        check("la misma fecha", date(field(at, 16)), (2024, 9, 1));
    }
    let told = notices(|| {
        one.click(cell.left + 2, cell.top + 2, 0);
    });
    check("un clic elige", told.contains(&(CALENDAR, -746)), true);

    // Several days.
    let many = Control::new(
        "SysMonthCal32",
        MULTIPLE,
        [0, 0, 600, 200],
        parent,
        CALENDAR,
    );
    check("caben varios meses", many.send(0x1017, 0, 0) > 1, true);
    many.send(0x1004, 5, 0);
    let mut days = [day(2024, 5, 30), day(2024, 6, 2)];
    check("elegir cuatro", many.with(0x1006, 0, &mut days), 1);
    check(
        "elegir de más",
        many.with(0x1006, 0, &mut [day(2024, 5, 1), day(2024, 5, 9)]),
        0,
    );
    many.with(0x1005, 0, &mut range);
    let days = [date(range[0]), date(range[1])];
    check("los cuatro", days, [(2024, 5, 30), (2024, 6, 2)]);
    // SAFETY: they are from here.
    unsafe {
        DestroyWindow(one.0);
        DestroyWindow(many.0);
    }
}

fn dates(parent: Handle) {
    println!("== fechas");
    let one = Control::new("SysDateTimePick32", 0, [0, 0, 200, 24], parent, DATE);
    let mut time: Time = [2025, 1, 0, 31, 13, 45, 59, 0];
    check("poner", one.with(0x1002, 0, &mut time), 1);
    check("sin fecha no puede", one.send(0x1002, 1, 0), 0);
    let format = wide("yyyy'-'MM'-'dd HH':'mm");
    check("formato", one.send(0x1032, 0, format.as_ptr() as u64), 1);
    let mut now = Time::default();
    // It is on the year. To the right, the month: February has no 31st.
    one.send(KEY_DOWN, 0x27, 1);
    let told = notices(|| {
        one.send(KEY_DOWN, 0x26, 1);
    });
    check("avisa", told, vec![(DATE, -759)]);
    check("con fecha", one.with(0x1001, 0, &mut now), 0);
    check("fin de mes", now, [2025, 2, 5, 28, 13, 45, 59, 0]);
    // The day is typed.
    one.send(KEY_DOWN, 0x27, 1);
    for digit in *b"07" {
        one.send(CHARACTER, digit as u64, 1);
    }
    one.with(0x1001, 0, &mut now);
    check("escrito", date(now), (2025, 2, 7));
    // And the hour, which wraps around without changing the day.
    one.send(KEY_DOWN, 0x27, 1);
    one.send(KEY_DOWN, 0x23, 1);
    one.send(KEY_DOWN, 0x26, 1);
    one.with(0x1001, 0, &mut now);
    check("da la vuelta", now, [2025, 2, 5, 7, 0, 45, 59, 0]);
    let mut limits = [day(2025, 1, 1), day(2025, 12, 31)];
    check("límites", one.with(0x1004, 3, &mut limits), 1);
    check("fuera", one.with(0x1002, 0, &mut day(2026, 1, 1)), 0);
    let mut ideal = Point::default();
    check("medida", one.with(0x100F, 0, &mut ideal), 1);
    check("cabe", ideal.x > 60 && ideal.y > 10, true);
    let checked = Control::new("SysDateTimePick32", 2, [0, 0, 200, 24], parent, DATE);
    check("sin fecha", checked.send(0x1002, 1, 0), 1);
    check("lo dice", checked.with(0x1001, 0, &mut now), 1);
    // SAFETY: they are from here.
    unsafe {
        DestroyWindow(one.0);
        DestroyWindow(checked.0);
    }
}

fn addresses(parent: Handle) {
    println!("== direcciones IP");
    let one = Control::new("SysIPAddress32", 0, [0, 0, 150, 22], parent, ADDRESS);
    check("vacía", one.send(0x469, 0, 0), 1);
    let told = notices(|| {
        one.send(0x465, 0, 0xC0A8_0122);
    });
    check("avisa", told, vec![(ADDRESS, 0x300)]);
    let mut value = 0u32;
    check("los cuatro números", one.with(0x466, 0, &mut value), 4);
    check("la dirección", value, 0xC0A8_0122);
    check("como texto", title(one.0), "192.168.1.34".to_owned());
    check("límites al revés", one.send(0x467, 0, 0x0A14), 0);
    check("límites", one.send(0x467, 0, 0xC80A), 1);
    one.send(0x464, 0, 0);
    check("borrada", one.with(0x466, 0, &mut value), 0);
    // SAFETY: it is from here.
    unsafe { DestroyWindow(one.0) };
}

fn shortcuts(parent: Handle) {
    println!("== teclas rápidas");
    let one = Control::new("msctls_hotkey32", 0, [0, 0, 150, 22], parent, SHORTCUT);
    check("ninguna", one.send(0x402, 0, 0), 0);
    // Ctrl + Alt + K.
    one.send(0x401, 0x64B, 0);
    check("puesta", one.send(0x402, 0, 0), 0x64B);
    // Without any control key it is not valid, and Ctrl is set.
    one.send(0x403, 1, 2);
    one.send(KEY_DOWN, b'J' as u64, 1);
    check("con la regla", one.send(0x402, 0, 0), 0x24A);
    // SAFETY: it is from here.
    unsafe { DestroyWindow(one.0) };
}

/// `COMBOBOXEXITEMW`.
#[repr(C)]
#[derive(Default)]
struct Item {
    mask: u32,
    at: i64,
    text: u64,
    room: i32,
    image: i32,
    selected: i32,
    overlay: i32,
    indent: i32,
    data: u64,
}

const TEXT: u32 = 1;
const EVERY: u32 = 0x37;

fn add(control: &Control, at: i64, name: &str, image: i32, indent: i32) -> i64 {
    let name = wide(name);
    let mut item = Item {
        mask: EVERY,
        at,
        text: name.as_ptr() as u64,
        image,
        selected: image,
        indent,
        data: 100 + image as u64,
        ..Item::default()
    };
    control.with(0x40B, 0, &mut item)
}

fn read(control: &Control, at: i64) -> (String, i32, i32, u64) {
    let mut text = [0u16; 64];
    let mut item = Item {
        mask: EVERY,
        at,
        text: text.as_mut_ptr() as u64,
        room: 64,
        ..Item::default()
    };
    control.with(0x40D, 0, &mut item);
    (narrow(&text), item.image, item.indent, item.data)
}

fn icons(parent: Handle) {
    println!("== desplegable con iconos");
    let one = Control::new("ComboBoxEx32", 2, [0, 0, 200, 200], parent, ICONS);
    let told = notices(|| {
        add(&one, -1, "Disco", 0, 0);
    });
    check("avisa", told, vec![(ICONS, -801)]);
    check("al final", add(&one, -1, "Música", 1, 1), 1);
    check("en medio", add(&one, 1, "Fotos", 2, 1), 1);
    check("más allá", add(&one, 9, "Nada", 2, 1), -1);
    check("cuántos", one.send(0x146, 0, 0), 3);
    check("el segundo", read(&one, 1), ("Fotos".into(), 2, 1, 102));
    check("su dato", one.send(0x150, 2, 0), 101);
    check("elegir", one.send(0x14E, 2, 0), 2);
    check("se ve", title(one.0), "Música".to_owned());
    let wanted = wide("fotos");
    let found = one.send(0x158, u64::MAX, wanted.as_ptr() as u64);
    check("buscar", found, 1);
    one.send(0x40E, 0x10, 0x10);
    let found = one.send(0x158, u64::MAX, wanted.as_ptr() as u64);
    check("con mayúsculas no", found, -1);
    check("borrar", one.send(0x144, 0, 0), 2);
    check("quedan", read(&one, 0).0, "Fotos".to_owned());
    // A text that is requested every time.
    let mut item = Item {
        mask: TEXT,
        text: u64::MAX,
        ..Item::default()
    };
    check("texto a pedir", one.with(0x40C, 0, &mut item), 1);
    ANSWER.replace(Some(Box::new(|code, l| {
        // SAFETY: it is an `NMCOMBOBOXEX`, and the text fits.
        (code == -807).then(|| unsafe {
            let target: u64 = field(l, 24 + 16);
            for (at, unit) in wide("Pedido").into_iter().enumerate() {
                put(target, at * 2, unit);
            }
            0
        })
    })));
    check("lo contesta", read(&one, 0).0, "Pedido".to_owned());
    ANSWER.replace(None);
    check("tiene cuadro", one.send(0x407, 0, 0) != 0, true);
    check("y desplegable", one.send(0x406, 0, 0) != 0, true);
    let height = one.place().bottom;
    check(
        "mide lo del desplegable cerrado",
        (15..60).contains(&height),
        true,
    );
    one.send(0x14B, 0, 0);
    check("vacío", one.send(0x146, 0, 0), 0);
    // SAFETY: it is from here.
    unsafe { DestroyWindow(one.0) };
}

/// A film of four 32×32 frames with a moving square.
fn movie(is_packed: bool) -> Vec<u8> {
    const SIDE: usize = 32;
    const FRAMES: usize = 4;
    let chunk = |name: &[u8], data: &[u8]| {
        let mut whole = name.to_vec();
        whole.extend((data.len() as u32).to_le_bytes());
        whole.extend(data);
        if data.len() % 2 == 1 {
            whole.push(0);
        }
        whole
    };
    let numbers = |values: &[u32]| -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    };
    let (side, frames) = (SIDE as u32, FRAMES as u32);
    let header = numbers(&[
        100_000, 0, 0, 0x10, frames, 0, 1, 4096, side, side, 0, 0, 0, 0,
    ]);
    let mut stream = b"vids\0\0\0\0".to_vec();
    stream.extend(numbers(&[0, 0, 0, 1, 10, 0, frames, 4096, 0, 0, 0, 0]));
    let mut format = numbers(&[40, side, side]);
    format.extend([1, 0, 8, 0]);
    format.extend(numbers(&[is_packed as u32, 0, 0, 0, 3, 3]));
    format.extend(numbers(&[0xFF_00FF, 0x00_78D7, 0xE8_1123]));
    let mut streams = b"strl".to_vec();
    streams.extend(chunk(b"strh", &stream));
    streams.extend(chunk(b"strf", &format));
    let mut head = b"hdrl".to_vec();
    head.extend(chunk(b"avih", &header));
    head.extend(chunk(b"LIST", &streams));
    let mut pictures = b"movi".to_vec();
    for frame in 0..FRAMES {
        let mut data = Vec::new();
        for y in 0..SIDE {
            let color = |x: usize| match (x / 8 == frame, y / 8 == frame) {
                (true, true) => 1,
                (false, false) if x / 8 == 3 - frame && y / 8 == 3 - frame => 2,
                _ => 0u8,
            };
            match is_packed {
                true => {
                    for part in 0..4 {
                        data.extend([8, color(part * 8)]);
                    }
                    data.extend([0, 0]);
                }
                false => data.extend((0..SIDE).map(color)),
            }
        }
        if is_packed {
            data.extend([0, 1]);
        }
        pictures.extend(chunk(b"00db", &data));
    }
    let mut all = b"AVI ".to_vec();
    all.extend(chunk(b"LIST", &head));
    all.extend(chunk(b"LIST", &pictures));
    chunk(b"RIFF", &all)
}

fn movie_path(is_packed: bool) -> std::path::PathBuf {
    let name = if is_packed { "junta.avi" } else { "suelta.avi" };
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, movie(is_packed)).expect("no se ha podido escribir la película");
    path
}

fn open_movie(control: &Control, is_packed: bool) -> i64 {
    let path = wide(&movie_path(is_packed).to_string_lossy());
    control.send(0x467, 0, path.as_ptr() as u64)
}

fn movies(parent: Handle) {
    println!("== animaciones");
    for is_packed in [false, true] {
        let one = Control::new("SysAnimate32", 0, [0, 0, 10, 10], parent, MOVIE);
        check("abrir", open_movie(&one, is_packed), 1);
        check("toma su medida", one.client().right, 32);
        check("parada", one.send(0x468, 0, 0), 0);
        let told = notices(|| {
            one.send(0x465, 1, 0xFFFF_0000);
        });
        check("empieza", told, vec![(MOVIE, 1)]);
        check("en marcha", one.send(0x468, 0, 0), 1);
        let told = notices(|| {
            for _ in 0..4 {
                one.send(0x113, 1, 0);
            }
        });
        check("acaba sola", told, vec![(MOVIE, 2)]);
        // The last frame, and then the first: the compressed ones are rebuilt.
        for (frame, inside) in [(3u64, (28, 4)), (0, (4, 28))] {
            one.send(0x465, 1, frame << 16 | frame);
            // SAFETY: what is created is deleted here.
            let color = unsafe {
                let screen = GetDC(0);
                let context = CreateCompatibleDC(screen);
                let bitmap = CreateCompatibleBitmap(screen, 32, 32);
                let old = SelectObject(context, bitmap);
                one.send(0x318, context, 4);
                let color = GetPixel(context, inside.0, inside.1);
                SelectObject(context, old);
                DeleteObject(bitmap);
                DeleteDC(context);
                ReleaseDC(0, screen);
                color
            };
            check("el dibujo", color, 0xD7_7800);
        }
        // SAFETY: it is from here.
        unsafe { DestroyWindow(one.0) };
    }
    let one = Control::new("SysAnimate32", 1, [0, 0, 60, 60], parent, MOVIE);
    let missing = wide(r"C:\no\existe.avi");
    check(
        "la que no hay",
        one.send(0x467, 0, missing.as_ptr() as u64),
        0,
    );
    // SAFETY: it is from here.
    unsafe { DestroyWindow(one.0) };
}

fn pagers(parent: Handle) {
    println!("== paginador");
    let one = Control::new("SysPager", 1, [0, 0, 100, 30], parent, PAGER);
    let inside = Control::new("Static", 0, [0, 0, 10, 10], one.0, 1);
    ANSWER.replace(Some(Box::new(|code, l| {
        // `PGN_CALCSIZE`: the content is 300 wide. SAFETY: it is an `NMPGCALCSIZE`.
        (code == -902).then(|| unsafe {
            put(l, 28, 300);
            0
        })
    })));
    one.send(0x1401, 0, inside.0);
    one.send(0x1402, 0, 0);
    check("al principio", one.send(0x1409, 0, 0), 0);
    check("a la derecha hay más", one.send(0x140C, 0, 1), 1);
    check("a la izquierda no", one.send(0x140C, 0, 0), 2);
    one.send(0x1408, 0, 50);
    check("en medio", one.send(0x1409, 0, 0), 50);
    check("ya hay a la izquierda", one.send(0x140C, 0, 0), 1);
    one.send(0x1408, 0, 5000);
    check("no pasa del final", one.send(0x1409, 0, 0) < 300, true);
    ANSWER.replace(None);
    // SAFETY: it is from here.
    unsafe { DestroyWindow(one.0) };
}

/// What has been chosen in the controls of the window.
unsafe extern "system" fn procedure(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    const DESTROY: u32 = 2;
    let own = |id: u64| Control(CONTROLS.with_borrow(|all| all[id as usize]));
    match message {
        DESTROY => {
            // SAFETY: no lleva punteros.
            unsafe { PostQuitMessage(0) };
            0
        }
        NOTIFY => {
            // SAFETY: it is the data that the control sends.
            let (id, code): (u64, i32) = unsafe { (field(l, 8), field(l, 16)) };
            NOTICES.with_borrow_mut(|all| all.push((id, code)));
            let answer = ANSWER.with_borrow(|answer| answer.as_ref().and_then(|f| f(code, l)));
            if let Some(answer) = answer {
                return answer;
            }
            match (id, code) {
                // SAFETY: it is an `NMSELCHANGE`.
                (CALENDAR, -746) if READY.get() => unsafe {
                    let (start, end) = (date(field(l, 24)), date(field(l, 40)));
                    println!("días {start:?} a {end:?}");
                },
                // SAFETY: it is an `NMDATETIMECHANGE`.
                (DATE | TIME | CHECKED, -759) if READY.get() => unsafe {
                    let time: Time = field(l, 28);
                    let is_valid = field::<u32>(l, 24) == 0;
                    let [_, _, _, _, hour, minute, ..] = time;
                    println!("fecha {id}: {is_valid} {:?} {hour}:{minute:02}", date(time));
                },
                (DATE, -754) => println!("se abre el calendario"),
                (DATE, -753) => println!("se cierra el calendario"),
                // SAFETY: it is an `NMCBEENDEDITW`.
                (WRITABLE, -806) => unsafe {
                    println!("escrito «{}»", text_at(l + 32));
                },
                // `PGN_CALCSIZE`. SAFETY: it is an `NMPGCALCSIZE`.
                (PAGER, -902) => unsafe { put(l, 28, 420) },
                _ => {}
            }
            0
        }
        COMMAND => {
            let (id, code) = (w & 0xFFFF, w >> 16 & 0xFFFF);
            NOTICES.with_borrow_mut(|all| all.push((id, code as i32)));
            if !READY.get() {
                return 0;
            }
            match (id, code) {
                (ADDRESS, 0x300) => println!("dirección {}", title(l)),
                (SHORTCUT, 0x300) => {
                    println!("tecla rápida {:#x}", own(SHORTCUT).send(0x402, 0, 0));
                }
                (ICONS | WRITABLE, 1) => {
                    let control = Control(l);
                    let at = control.send(0x147, 0, 0);
                    println!("icono «{}»", read(&control, at).0);
                }
                _ => {}
            }
            0
        }
        // SAFETY: it is the data that has arrived.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

thread_local! {
    static CONTROLS: RefCell<[Handle; 11]> = const { RefCell::new([0; 11]) };
    /// The window is ready, and whatever happens is the user's doing.
    static READY: Cell<bool> = const { Cell::new(false) };
}

/// Three 16×16 images.
fn images() -> Handle {
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn ImageList_Create(w: i32, h: i32, flags: u32, count: i32, grow: i32) -> Handle;
        fn ImageList_ReplaceIcon(list: Handle, at: i32, icon: Handle) -> i32;
    }
    const COLOR_32: u32 = 0x20;
    // SAFETY: the system icons always exist.
    unsafe {
        let list = ImageList_Create(16, 16, COLOR_32, 3, 1);
        for name in [32512, 32516, 32515] {
            ImageList_ReplaceIcon(list, -1, LoadIconW(0, name));
        }
        list
    }
}

pub fn run() {
    register("otros", procedure, 16);
    const OVERLAPPED: u32 = 0x00CF_0000;
    let area = [40, 40, 640, 460];
    let window = create("otros", "Los demás controles", OVERLAPPED, area, 0, 0);
    for test in [calendar, dates, addresses, shortcuts, icons, movies, pagers] {
        test(window);
    }
    println!("fallos: {}", FAILURES.load(Ordering::Relaxed));

    let new = |class: &str, style: u32, area: [i32; 4], id: u64| {
        const STOP: u32 = 0x1_0000;
        let control = Control::new(class, style | STOP, area, window, id);
        CONTROLS.with_borrow_mut(|all| all[id as usize] = control.0);
        control
    };
    let calendar = new("SysMonthCal32", 2 | 4, [10, 10, 260, 200], CALENDAR);
    let mut size = Rect::default();
    calendar.with(0x1009, 0, &mut size);
    // SAFETY: no lleva punteros.
    unsafe { MoveWindow(calendar.0, 0, 0, size.right, size.bottom, 1) };
    calendar.with(0x100C, 0, &mut day(2026, 12, 27));
    calendar.with(0x1006, 0, &mut [day(2026, 12, 9), day(2026, 12, 11)]);
    let mut time: Time = [2026, 12, 0, 27, 17, 5, 0, 0];
    new("SysDateTimePick32", 0, [300, 10, 200, 24], DATE).with(0x1002, 0, &mut time);
    new("SysDateTimePick32", 9, [300, 44, 200, 24], TIME).with(0x1002, 0, &mut time);
    new("SysDateTimePick32", 2 | 4, [300, 78, 300, 24], CHECKED).with(0x1002, 0, &mut time);
    new("SysIPAddress32", 0, [300, 112, 200, 24], ADDRESS).send(0x465, 0, 0x0A00_020F);
    new("msctls_hotkey32", 0, [300, 146, 200, 24], SHORTCUT).send(0x401, 0x64B, 0);
    let list = images();
    for (id, style, top) in [(ICONS, 3, 180), (WRITABLE, 2, 214)] {
        let combo = new("ComboBoxEx32", style, [300, top, 200, 160], id);
        combo.send(0x402, 0, list);
        add(&combo, -1, "Este equipo", 0, 0);
        add(&combo, -1, "Documentos", 1, 1);
        add(&combo, -1, "Imágenes", 2, 2);
        combo.send(0x14E, 0, 0);
    }
    let movie = new("SysAnimate32", 2, [300, 250, 32, 32], MOVIE);
    open_movie(&movie, true);
    let pager = new("SysPager", 1, [10, 320, 260, 30], PAGER);
    let inside = Control::new("Static", 0, [0, 0, 420, 30], pager.0, 1);
    let text = wide("Uno  Dos  Tres  Cuatro  Cinco  Seis  Siete  Ocho  Nueve  Diez  Once  Doce");
    // SAFETY: the text is valid during the call.
    unsafe { SetWindowTextW(inside.0, text.as_ptr()) };
    pager.send(0x1401, 0, inside.0);
    pager.send(0x1402, 0, 0);
    // SAFETY: they carry no pointers, and the one in the message is valid.
    unsafe {
        ShowWindow(window, 5);
        SetFocus(calendar.0);
        READY.set(true);
        println!("ventana lista");
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    println!("adiós");
}
