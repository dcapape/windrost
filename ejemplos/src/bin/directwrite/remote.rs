//! Fonts downloaded from a server. The server is this same program, on `127.0.0.1`.

use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

/// Gives the files of the folder, whole or the piece requested.
fn answer(stream: TcpStream, folder: &str) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let mut stream = stream;
    while let Some(first) = lines.next() {
        let first = first?;
        let mut range = None;
        let mut has_mark = false;
        for line in lines.by_ref() {
            let line = line?;
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(": ").unwrap_or((&line, ""));
            if name.eq_ignore_ascii_case("range") {
                let ends = value.strip_prefix("bytes=").and_then(|v| v.split_once('-'));
                range = ends.map(|(a, b)| (a.parse::<usize>(), b.parse::<usize>()));
            }
            has_mark |= name.eq_ignore_ascii_case("x-prueba") && value == "si";
        }
        let name = first
            .split(' ')
            .nth(1)
            .unwrap_or("")
            .trim_start_matches('/');
        let name = name.split('?').next().unwrap_or(name);
        let is_plain = !name.contains(['\\', '/', ':']);
        let data = match name {
            "marcada.ttf" if !has_mark => None,
            "marcada.ttf" => fs::read(format!("{folder}\\selawk.ttf")).ok(),
            "letra.woff2" => Some(crate::woff2::packed(folder)),
            "texto.ttf" => Some(b"esto no es una letra".to_vec()),
            _ if is_plain => fs::read(format!("{folder}\\{name}")).ok(),
            _ => None,
        };
        let head = first.starts_with("HEAD");
        let (status, extra, body) = match &data {
            None => ("404 Not Found", String::new(), &[][..]),
            Some(data) => match range {
                Some((Ok(from), to)) if from < data.len() => {
                    let to = to.unwrap_or(usize::MAX).min(data.len() - 1);
                    let extra = format!("Content-Range: bytes {from}-{to}/{}\r\n", data.len());
                    ("206 Partial Content", extra, &data[from..=to])
                }
                _ => ("200 OK", String::new(), &data[..]),
            },
        };
        let length = body.len();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\n\
             Content-Type: font/ttf\r\n\
             Last-Modified: Mon, 05 Oct 2015 10:00:00 GMT\r\n\
             Cache-Control: max-age=3600\r\n\
             Access-Control-Allow-Origin: *\r\n{extra}\r\n"
        )?;
        if !head {
            stream.write_all(body)?;
        }
    }
    Ok(())
}

type Told = (Object, i32);
struct Shared<T>(T);
// SAFETY: the pointers are only compared.
unsafe impl<T> Send for Shared<T> {}
static TOLD: Mutex<Option<Sender<Shared<Told>>>> = Mutex::new(None);

unsafe extern "system" fn itself(this: Object, _: *const c_void, target: *mut Object) -> i32 {
    unsafe { *target = this };
    0
}

extern "system" fn counted(_: Object) -> u32 {
    1
}

unsafe extern "system" fn completed(_: Object, _queue: Object, context: Object, status: i32) {
    if let Some(sender) = &*TOLD.lock().unwrap() {
        let _ = sender.send(Shared((context, status)));
    }
}

#[allow(dead_code)]
struct Table([*const (); 4]);
// SAFETY: they are functions.
unsafe impl Sync for Table {}
static LISTENER: Table = Table([
    itself as *const (),
    counted as *const (),
    counted as *const (),
    completed as *const (),
]);

/// All the notifications, until a while goes by without any.
unsafe extern "system" fn refuses(_: Object, _: *const c_void, target: *mut Object) -> i32 {
    unsafe { *target = ptr::null_mut() };
    0x8000_4002_u32 as i32
}

/// Something that is no use for notifying.
static CONTEXT: Table = Table([
    refuses as *const (),
    counted as *const (),
    counted as *const (),
    counted as *const (),
]);

fn heard(told: &Receiver<Shared<Told>>) -> String {
    let mut all = Vec::new();
    let mut time = Duration::from_secs(5);
    while let Ok(Shared((context, status))) = told.recv_timeout(time) {
        all.push(format!("{status:#x} {}", !context.is_null()));
        time = Duration::from_millis(1000);
    }
    format!("{all:?}")
}

unsafe fn state(queue: Object, name: &str) {
    unsafe {
        println!(
            "  cola {name}: vacía {}, va por la {}",
            call!(queue, 5, => i32),
            call!(queue, 8, => u64)
        );
    }
}

unsafe fn reference_told(reference: Object, name: &str) {
    unsafe {
        let mut time = 9u64;
        let status = call!(reference, 11, *mut u64: &mut time => i32);
        println!(
            "  letra {name}: aquí hay {}, ocupa {}, fecha {status:#x} {}, sitio {}",
            call!(reference, 9, => u64) as i64,
            call!(reference, 10, => u64) as i64,
            time != 0,
            call!(reference, 12, => u32),
        );
        let mut face: Object = ptr::null_mut();
        let status = call!(reference, 3, *mut Object: &mut face => i32);
        println!("    abrir: {status:#x} {}", !face.is_null());
        if !face.is_null() {
            println!("    {:?}", crate::made::glyphs(face, "Ag"));
        }
    }
}

unsafe fn file_told(file: Object, name: &str) {
    unsafe {
        let (mut is_known, mut kind, mut face, mut count) = (9i32, 9u32, 9u32, 9u32);
        let status = call!(file, 5, *mut i32: &mut is_known, *mut u32: &mut kind,
            *mut u32: &mut face, *mut u32: &mut count => i32);
        println!("  archivo {name}: {status:#x} {is_known} {kind} {face} {count}");
    }
}

unsafe fn stream_told(stream: Object, name: &str) {
    unsafe {
        let (mut size, mut own, mut time) = (9u64, 9u64, 9u64);
        let first = call!(stream, 5, *mut u64: &mut size => i32);
        let second = call!(stream, 7, *mut u64: &mut own => i32);
        let third = call!(stream, 6, *mut u64: &mut time => i32);
        println!(
            "  lector {name}: {first:#x} {size}, {second:#x} {own}, {third:#x}, sitio {}",
            call!(stream, 9, => u32)
        );
        for (at, length) in [(0u64, 12u64), (0, 100), (30000, 100), (1 << 40, 4)] {
            let (mut is_here, mut part) = (9i32, 9u64);
            let status = call!(stream, 8, u64: at, u64: length, *mut i32: &mut is_here,
                *mut u64: &mut part => i32);
            let mut start: *const u8 = ptr::null();
            let mut context: Object = ptr::null_mut();
            let read = call!(stream, 3, *mut *const u8: &mut start, u64: at, u64: length,
                *mut Object: &mut context => i32);
            println!("    trozo {at} {length}: {status:#x} {is_here} {part}, leer {read:#x}");
            if read >= 0 {
                let bytes = std::slice::from_raw_parts(start, 4);
                println!("      {bytes:?}");
                call!(stream, 4, Object: context => ());
            }
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: Object, time: u32) -> u32;
}

pub unsafe fn run(factory: Object, folder: &str) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let own = folder.to_string();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let own = own.clone();
            thread::spawn(move || answer(stream, &own));
        }
    });
    let (sender, told) = channel();
    *TOLD.lock().unwrap() = Some(sender);
    let base = format!("http://127.0.0.1:{port}/");
    unsafe {
        let made = |refers: Option<&str>, headers: Option<&str>| {
            let (refers, headers) = (refers.map(wide), headers.map(wide));
            let text = |text: &Option<Vec<u16>>| text.as_ref().map_or(ptr::null(), |t| t.as_ptr());
            let mut loader: Object = ptr::null_mut();
            let status = call!(factory, 45, *const u16: text(&refers), *const u16: text(&headers),
                *mut Object: &mut loader => i32);
            println!("quien baja: {status:#x} {}", !loader.is_null());
            loader
        };
        let loader = made(None, None);
        let url = |loader: Object, base: &str, name: &str| {
            let base = wide(base);
            let name_wide = wide(name);
            let mut file: Object = ptr::null_mut();
            let start = if base.len() > 1 {
                base.as_ptr()
            } else {
                ptr::null()
            };
            let status = call!(loader, 6, Object: factory, *const u16: start,
                *const u16: name_wide.as_ptr(), *mut Object: &mut file => i32);
            println!("dirección {name}: {status:#x} {}", !file.is_null());
            file
        };
        url(loader, &base, "selawk.ttf");
        println!("apuntar: {:#x}", call!(factory, 13, Object: loader => i32));
        url(loader, "", "selawk.ttf");
        url(
            loader,
            "",
            &format!("{base}selawk.ttf").replace(&port.to_string(), "80"),
        );
        url(loader, "", "ftp://127.0.0.1/a.ttf");
        url(loader, "", "");
        let queue = make!(factory, 39);
        state(queue, "al empezar");
        let other = make!(factory, 39);
        println!("la misma cola: {}", queue == other);
        let listener: &'static *const Table = Box::leak(Box::new(&raw const LISTENER));
        let mut token = 0u32;
        let object: Object = ptr::from_ref(listener).cast_mut().cast();
        println!(
            "avisar: {:#x}",
            call!(queue, 3, Object: object, *mut u32: &mut token => i32)
        );
        println!(
            "bajar nada: {:#x}",
            call!(queue, 6, Object: ptr::null_mut() => i32)
        );
        println!(
            "  avisa {}",
            match told.recv_timeout(Duration::from_millis(500)) {
                Ok(Shared((_, status))) => format!("{status:#x}"),
                Err(_) => "nadie".into(),
            }
        );
        for name in ["selawk.ttf", "no-hay.ttf", "texto.ttf", "letra.woff2"] {
            println!("--- {name}");
            let file = url(loader, &base, name);
            let mut key: *const c_void = ptr::null();
            let mut length = 0u32;
            call!(file, 3, *mut *const c_void: &mut key, *mut u32: &mut length => i32);
            let mut place = 9u32;
            let status = call!(loader, 5, *const c_void: key, u32: length, *mut u32: &mut place
                => i32);
            println!("  sitio de la clave: {status:#x} {place}");
            file_told(file, "sin bajar");
            state(queue, "tras mirarlo");
            let reference = make!(factory, 33, Object: file, u32: 0, u32: 0);
            reference_told(reference, "sin bajar");
            state(queue, "tras abrirla");
            let status = call!(reference, 13, => i32);
            println!("  pedirla: {status:#x}");
            state(queue, "tras pedirla");
            let status = call!(queue, 6, Object: object => i32);
            println!("  bajar: {status:#x}, avisa {}", heard(&told));
            state(queue, "al acabar");
            reference_told(reference, "bajada");
            file_told(file, "bajado");
            let status = call!(loader, 5, *const c_void: key, u32: length, *mut u32: &mut place
                => i32);
            println!("  sitio de la clave: {status:#x} {place}");
        }
        println!("--- quién se entera");
        let context: &'static *const Table = Box::leak(Box::new(&raw const CONTEXT));
        let context: Object = ptr::from_ref(context).cast_mut().cast();
        println!(
            "  bajar: {:#x}, avisa {}",
            call!(queue, 6, Object: context => i32),
            heard(&told)
        );
        state(queue, "sin nada");
        println!("--- trozo suelto");
        let file = url(loader, &base, "Cousine-Bold.ttf");
        let mut key: *const c_void = ptr::null();
        let mut length = 0u32;
        call!(file, 3, *mut *const c_void: &mut key, *mut u32: &mut length => i32);
        for part in [[0u64, 12u64], [0, 1000], [30000, 100]] {
            let stream = make!(loader, 4, *const c_void: key, u32: length);
            let mut result: Object = ptr::null_mut();
            let status = call!(stream, 10, *const [u8; 16]: &[1; 16], *const [u64; 2]: &part,
                u32: 1, *mut Object: &mut result => i32);
            println!("  bajar {part:?}: {status:#x} {}", !result.is_null());
            if !result.is_null() {
                WaitForSingleObject(call!(result, 3, => Object), 10_000);
                println!("    acaba {:#x}", call!(result, 4, => i32));
                stream_told(stream, "después");
            }
        }
        println!("--- lector suelto");
        let file = url(loader, &base, "Cousine-Regular.ttf");
        let mut key: *const c_void = ptr::null();
        let mut length = 0u32;
        call!(file, 3, *mut *const c_void: &mut key, *mut u32: &mut length => i32);
        let mut stream: Object = ptr::null_mut();
        let status = call!(loader, 4, *const c_void: key, u32: length, *mut Object: &mut stream
            => i32);
        println!("  crearlo: {status:#x} {}", !stream.is_null());
        if !stream.is_null() {
            stream_told(stream, "sin bajar");
            let id = [7u8; 16];
            let parts: [&[[u64; 2]]; 7] = [
                &[],
                &[[0, 0]],
                &[[0, 12]],
                &[[30000, 100]],
                &[[0, 100], [30000, 100]],
                &[[0, 1 << 30]],
                &[[0, u64::MAX]],
            ];
            for part in parts {
                let mut result: Object = ptr::null_mut();
                let status = call!(stream, 10, *const [u8; 16]: &id,
                    *const [u64; 2]: part.as_ptr(), u32: part.len() as u32,
                    *mut Object: &mut result => i32);
                println!("  bajar {part:?}: {status:#x} {}", !result.is_null());
                if !result.is_null() {
                    let wait = call!(result, 3, => Object);
                    println!("    esperar {:#x}", WaitForSingleObject(wait, 10_000));
                    println!("    acaba {:#x}", call!(result, 4, => i32));
                    stream_told(stream, "después");
                }
            }
        }
        println!("--- con cabeceras");
        let loader = made(Some("http://ejemplo.invalid/"), Some("X-Prueba: si\r\n"));
        println!("apuntar: {:#x}", call!(factory, 13, Object: loader => i32));
        let file = url(loader, &base, "marcada.ttf");
        let reference = make!(factory, 33, Object: file, u32: 0, u32: 0);
        println!(
            "pedir una letra: {:#x}",
            call!(reference, 14, *const u16: wide("A").as_ptr(), u32: 1 => i32)
        );
        println!(
            "bajar: {:#x}, avisa {}",
            call!(queue, 6, Object: ptr::null_mut() => i32),
            heard(&told)
        );
        reference_told(reference, "de marcada");
        println!("--- en un conjunto");
        let file = url(loader, &base, "selawkb.ttf");
        let builder = make!(factory, 43);
        println!(
            "añadir archivo: {:#x}",
            call!(builder, 7, Object: file => i32)
        );
        let reference = make!(factory, 33, Object: file, u32: 0, u32: 0);
        println!(
            "añadir letra: {:#x}",
            call!(builder, 4, Object: reference => i32)
        );
        let mut set: Object = ptr::null_mut();
        let status = call!(builder, 6, *mut Object: &mut set => i32);
        println!("conjunto: {status:#x} {}", !set.is_null());
        state(queue, "con el conjunto");
        let builder = make!(factory, 43);
        let family = wide("Lejana");
        let property = (1u32, family.as_ptr(), ptr::null::<u16>());
        #[repr(C)]
        struct Property(u32, *const u16, *const u16);
        let property = Property(property.0, property.1, property.2);
        println!(
            "con nombre: {:#x}",
            call!(builder, 3, Object: reference,
            *const Property: &property, u32: 1 => i32)
        );
        let set = make!(builder, 6);
        println!("conjunto de {}", call!(set, 3, => u32));
        let collection = make!(factory, 37, Object: set);
        let family = make!(collection, 4, u32: 0);
        println!("familia de {}", call!(family, 4, => u32));
        for at in 0..call!(family, 4, => u32) {
            println!("  letra {at}: sitio {}", call!(family, 9, u32: at => u32));
            let mut font: Object = ptr::null_mut();
            let status = call!(family, 5, u32: at, *mut Object: &mut font => i32);
            println!("  pedirla: {status:#x} {}", !font.is_null());
            if !font.is_null() {
                let mut face: Object = ptr::null_mut();
                let status = call!(font, 13, *mut Object: &mut face => i32);
                println!(
                    "  peso {}, abrir {status:#x}, sitio {}",
                    call!(font, 4, => u32),
                    call!(font, 19, => u32)
                );
            }
        }
        state(queue, "con la colección");
        call!(queue, 7, => i32);
        let mut font: Object = ptr::null_mut();
        let status = call!(family, 7, u32: 400, u32: 5, u32: 0, *mut Object: &mut font => i32);
        println!("  la más parecida: {status:#x} {}", !font.is_null());
        let written = |name: &str| {
            let (name, locale, text) = (wide(name), wide("es-es"), wide("Aguas"));
            let format = make!(factory, 15, *const u16: name.as_ptr(), Object: collection,
                u32: 400, u32: 0, u32: 5, f32: 20.0, *const u16: locale.as_ptr());
            let layout = make!(factory, 18, *const u16: text.as_ptr(), u32: 5, Object: format,
                f32: 500.0, f32: 500.0);
            let mut size = [0f32; 9];
            let status = call!(layout, 60, *mut f32: size.as_mut_ptr() => i32);
            println!("  escribir: {status:#x} {:?}", &size[2..5]);
        };
        written("Lejana");
        state(queue, "tras escribir");
        println!(
            "bajar: {:#x}, avisa {}",
            call!(queue, 6, Object: ptr::null_mut() => i32),
            heard(&told)
        );
        println!("familia de {}", call!(family, 4, => u32));
        let mut font: Object = ptr::null_mut();
        let status = call!(family, 5, u32: 0, *mut Object: &mut font => i32);
        println!("  pedirla: {status:#x} {}", !font.is_null());
        reference_told(reference, "de la colección");
        written("Lejana");
        let file = url(loader, &base, "selawkb.ttf?otra");
        let reference = make!(factory, 33, Object: file, u32: 0, u32: 0);
        println!(
            "trozo: {:#x}",
            call!(reference, 16, u64: 0, u64: 100 => i32)
        );
        println!(
            "letra: {:#x}",
            call!(reference, 15, *const u16: &5, u32: 1 => i32)
        );
        println!(
            "nada: {:#x}",
            call!(reference, 14, *const u16: ptr::null(), u32: 0 => i32)
        );
        state(queue, "con otra");
        println!("cancelar: {:#x}", call!(queue, 7, => i32));
        state(queue, "cancelada");
        println!(
            "dejar de avisar: {:#x}, otra vez {:#x}",
            call!(queue, 4, u32: token => i32),
            call!(queue, 4, u32: token => i32)
        );
        println!("quitar: {:#x}", call!(factory, 14, Object: loader => i32));
    }
}
