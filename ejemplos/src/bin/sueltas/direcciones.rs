//! `InternetCrackUrlW`, from `wininet.dll`.

use crate::{error, narrow, wide};
use std::ptr;

#[repr(C)]
struct Field<T> {
    text: *mut u16,
    length: u32,
    other: T,
}

/// `URL_COMPONENTSW`.
#[repr(C)]
struct Components {
    size: u32,
    scheme: Field<i32>,
    host: Field<u16>,
    user: Field<()>,
    password: Field<()>,
    path: Field<()>,
    extra: Field<()>,
}

const _: () = assert!(size_of::<Components>() == 104);

#[link(name = "wininet", kind = "raw-dylib")]
unsafe extern "system" {
    fn InternetCrackUrlW(url: *const u16, length: u32, flags: u32, parts: *mut Components) -> i32;
}

fn components(lengths: u32, mut place: impl FnMut() -> *mut u16) -> Components {
    macro_rules! field {
        ($other:expr) => {
            Field {
                text: place(),
                length: lengths,
                other: $other,
            }
        };
    }
    Components {
        size: size_of::<Components>() as u32,
        scheme: field!(0),
        host: field!(0),
        user: field!(()),
        password: field!(()),
        path: field!(()),
        extra: field!(()),
    }
}

impl Components {
    fn texts(&self) -> [(*mut u16, u32); 6] {
        [
            (self.scheme.text, self.scheme.length),
            (self.host.text, self.host.length),
            (self.user.text, self.user.length),
            (self.password.text, self.password.length),
            (self.path.text, self.path.length),
            (self.extra.text, self.extra.length),
        ]
    }

    fn show(&self, what: &str, done: i32) {
        if done == 0 {
            println!("{what}: error {}", error());
            return;
        }
        let texts = self.texts().map(|(text, length)| match text.is_null() {
            true => format!("nada {length}"),
            false => {
                let units = unsafe { std::slice::from_raw_parts(text, length as usize) };
                format!("{:?}", String::from_utf16_lossy(units))
            }
        });
        let (kind, port) = (self.scheme.other, self.host.other);
        println!("{what}: {kind} {port} {}", texts.join(" "));
    }
}

pub fn run() {
    let pointed = |url: &str, length: u32, flags: u32| {
        let text = wide(url);
        let mut parts = components(1, ptr::null_mut);
        let done = unsafe { InternetCrackUrlW(text.as_ptr(), length, flags, &mut parts) };
        parts.show(url, done);
    };
    for url in [
        "http://www.ejemplo.test/a/b.html?x=1#f",
        "https://u:p@h:8443/",
        "ftp://h",
        "http://h?x",
        "http://h#y",
        "HTTP://H.TEST/%20a",
        "http://h:/a",
        "http://h:99999/",
        "http://h:x/",
        "http:///a",
        "http:h",
        "file:///C:/a b.txt",
        "news:x",
        "mailto:a@b.test",
        "javascript:x()",
        "raro:x/y",
        "sin esquema",
        r"C:\a\b",
        "",
    ] {
        pointed(url, 0, 0);
    }
    pointed("http://h/abcdef", 10, 0);
    pointed("http://h/a%20b", 0, 0x1000_0000);

    let copied = |url: &str, flags: u32, room: u32| {
        let mut texts = [[0u16; 64]; 6];
        let mut next = texts.iter_mut();
        let mut parts = components(room, || next.next().unwrap().as_mut_ptr());
        let done = unsafe { InternetCrackUrlW(wide(url).as_ptr(), 0, flags, &mut parts) };
        let what = format!("copia de {url} con {flags:#x}");
        match done {
            0 => println!("{what}: error {}", error()),
            // When decoding the `%XX`, Windows does not always correct the lengths.
            _ => println!("{what}: {:?}", texts.map(|text| narrow(&text))),
        }
    };
    copied("http://h/a%20b?c%20d", 0, 64);
    copied("http://h/a%20b?c%20d", 0x1000_0000, 64);
    copied("http://h/a%20b?c%20d", 0x8000_0000, 64);
    copied("http://www.ejemplo.test/ruta", 0, 5);
    let done = unsafe { InternetCrackUrlW(ptr::null(), 0, 0, &mut components(1, ptr::null_mut)) };
    println!("nula: {done} {}", error());
}
