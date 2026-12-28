//! Las imágenes como objeto (`OleLoadPicture`): leerlas de cada tipo de archivo, dibujarlas,
//! guardarlas y usarlas por el nombre de sus propiedades.

use crate::{call, method, null, null_mut, release, wide};

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OleLoadPicture(
        stream: u64,
        size: i32,
        forgets: i32,
        id: *const [u8; 16],
        target: *mut u64,
    ) -> i32;
    fn OleLoadPictureEx(
        stream: u64,
        size: i32,
        forgets: i32,
        id: *const [u8; 16],
        width: u32,
        height: u32,
        flags: u32,
        target: *mut u64,
    ) -> i32;
    fn OleCreatePictureIndirect(
        from: *const [u64; 3],
        id: *const [u8; 16],
        owned: i32,
        target: *mut u64,
    ) -> i32;
    fn OleSavePictureFile(picture: u64, name: *const u16) -> i32;
    fn OleLoadPictureFile(name: *const [u64; 3], target: *mut u64) -> i32;
    fn SysAllocString(text: *const u16) -> *const u16;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateStreamOnHGlobal(memory: u64, owned: i32, target: *mut u64) -> i32;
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
}

const PICTURE: [u8; 16] = [
    0x80, 0x09, 0xF8, 0x7B, 0x32, 0xBF, 0x1A, 0x10, 0x8B, 0xBB, 0, 0xAA, 0, 0x30, 0x0C, 0xAB,
];
const NAMED: [u8; 16] = [
    0x81, 0x09, 0xF8, 0x7B, 0x32, 0xBF, 0x1A, 0x10, 0x8B, 0xBB, 0, 0xAA, 0, 0x30, 0x0C, 0xAB,
];
const STORED: [u8; 16] = [9, 1, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];

/// Un archivo hecho de números de dos y de cuatro bytes.
#[derive(Default)]
struct File(Vec<u8>);

impl File {
    fn halves(mut self, values: &[i32]) -> Self {
        values
            .iter()
            .for_each(|value| self.0.extend((*value as u16).to_le_bytes()));
        self
    }

    fn words(mut self, values: &[u32]) -> Self {
        values
            .iter()
            .for_each(|value| self.0.extend(value.to_le_bytes()));
        self
    }

    fn bytes(mut self, values: &[u8]) -> Self {
        self.0.extend(values);
        self
    }
}

/// Un mapa de bits de 4 x 3 con esos bits por punto.
fn bitmap(height: i32, bits: u32, compression: u32, middle: &[u32], body: &[u8]) -> Vec<u8> {
    let start = 54 + middle.len() as u32 * 4;
    File::default()
        .bytes(b"BM")
        .words(&[start + body.len() as u32, 0, start, 40, 4, height as u32])
        .words(&[1 | bits << 16, compression, body.len() as u32, 0, 0])
        .words(&[if bits <= 8 { middle.len() as u32 } else { 0 }, 0])
        .words(middle)
        .bytes(body)
        .0
}

const COLORS: [u32; 4] = [0x10_2030, 0xFF_0000, 0x00_FF00, 0x00_00FF];

fn files() -> Vec<(&'static str, Vec<u8>)> {
    let rows = |bytes: usize| (0..bytes).map(|at| (at * 7) as u8).collect::<Vec<_>>();
    // Con todo o nada de cada color: Windows pierde un bit del verde.
    let line = |colors: [i32; 4]| File::default().halves(&colors).0;
    let deep = [
        [0, 0x1F, 0x7E0, 0xF800],
        [0xFFFF, 0, 0x1F, 0x7FF],
        [0xFFE0, 0, 0, 0x1F],
    ];
    let deep = deep.map(line).concat();
    let eight = [0, 1, 2, 3, 3, 2, 1, 0, 1, 1, 2, 2];
    // Un icono de 16 x 16 a cuatro bits, mitad transparente.
    let icon_body = |hot: Option<[i32; 2]>| {
        let head = match hot {
            None => File::default()
                .halves(&[0, 1, 1])
                .bytes(&[16, 16, 2, 0])
                .halves(&[1, 1]),
            Some(hot) => File::default()
                .halves(&[0, 2, 1])
                .bytes(&[16, 16, 2, 0])
                .halves(&hot),
        };
        let size = 40 + 8 + 16 * 4 * 2;
        let half = [0xF0, 0, 0, 0].repeat(16);
        let mask = [0, 0xFF, 0, 0].repeat(16);
        head.words(&[size, 22, 40, 16, 32, 1 | 1 << 16, 0, 0, 0, 0, 0, 0])
            .words(&[0, 0xFF_C000])
            .bytes(&half)
            .bytes(&mask)
            .0
    };
    // Uno que pinta un rectángulo con una brocha verde: SetWindowOrg, SetWindowExt,
    // CreateBrushIndirect, SelectObject y Rectangle.
    let meta = File::default()
        .halves(&[5, 0, 0x20B, 0, 0])
        .halves(&[5, 0, 0x20C, 100, 200]);
    let meta = meta
        .halves(&[7, 0, 0x2FC, 0, 0xC800, 0, 0])
        .halves(&[4, 0, 0x12D, 0]);
    let meta = meta
        .halves(&[7, 0, 0x41B, 90, 180, 10, 20])
        .halves(&[3, 0, 0])
        .0;
    let placeable = [0xCDD7_u16 as i32, 0x9AC6, 0, 0, 0, 200, 100, 288, 0, 0];
    let sum = placeable.iter().fold(0, |sum, part| sum ^ part);
    let words = (meta.len() / 2 + 9) as i32;
    let metafile = File::default().halves(&placeable).halves(&[sum]);
    let metafile = metafile
        .halves(&[1, 9, 0x300, words, 0, 1, 7, 0, 0])
        .bytes(&meta)
        .0;
    vec![
        ("bmp 24", bitmap(3, 24, 0, &[], &rows(36))),
        ("bmp 32 al revés", bitmap(-3, 32, 0, &[], &rows(48))),
        ("bmp 8", bitmap(3, 8, 0, &COLORS, &eight)),
        (
            "bmp 4",
            bitmap(
                3,
                4,
                0,
                &COLORS,
                &[0x01, 0x23, 0, 0, 0x32, 0x10, 0, 0, 0x11, 0x22, 0, 0],
            ),
        ),
        (
            "bmp 1",
            bitmap(
                3,
                1,
                0,
                &COLORS[..2],
                &[0xA0, 0, 0, 0, 0x50, 0, 0, 0, 0x60, 0, 0, 0],
            ),
        ),
        ("bmp 565", bitmap(3, 16, 3, &[0xF800, 0x7E0, 0x1F], &deep)),
        (
            "bmp repetido",
            bitmap(
                3,
                8,
                1,
                &COLORS,
                &[4, 1, 0, 0, 0, 3, 2, 3, 1, 0, 1, 2, 0, 0, 2, 3, 2, 1, 0, 1],
            ),
        ),
        ("jpeg", include_bytes!("dos.jpg").to_vec()),
        ("gif", include_bytes!("mosaico.gif").to_vec()),
        ("icono", icon_body(None)),
        ("puntero", icon_body(Some([3, 5]))),
        ("metarchivo", metafile),
        (
            "roto",
            b"BMnada de esto es una imagen, y no se puede leer como si lo fuera".to_vec(),
        ),
        ("texto", b"hola".repeat(20)),
    ]
}

unsafe fn stream_of(data: &[u8]) -> u64 {
    let mut stream = 0;
    unsafe {
        CreateStreamOnHGlobal(0, 1, &mut stream);
        call!(stream, 4, data.as_ptr(), data.len(), 0_u64);
        call!(stream, 5, 0_u64, 0_u64, 0_u64);
    }
    stream
}

/// Todo lo que hay en un flujo, desde el principio.
unsafe fn all_of(stream: u64) -> Vec<u8> {
    let mut data = vec![0; 1 << 16];
    let mut count = 0_u32;
    unsafe {
        call!(stream, 5, 0_u64, 0_u64, 0_u64);
        call!(stream, 3, data.as_ptr(), data.len(), &mut count);
    }
    data.truncate(count as usize);
    data
}

/// La dibuja del derecho en 24 x 18 puntos grises y dice de qué color quedan algunos.
unsafe fn draw(picture: u64) {
    type Render =
        unsafe extern "system" fn(u64, u64, i32, i32, i32, i32, i32, i32, i32, i32, u64) -> i32;
    const SIZE: (i32, i32) = (24, 18);
    let header = [
        40,
        SIZE.0 as u32,
        -SIZE.1 as u32,
        1 | 32 << 16,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    unsafe {
        let (mut width, mut height) = (0_i32, 0_i32);
        call!(picture, 6, &mut width);
        call!(picture, 7, &mut height);
        let context = CreateCompatibleDC(0);
        let mut bits = null_mut();
        let made = CreateDIBSection(context, &header, 0, &mut bits, 0, 0);
        let old = SelectObject(context, made);
        let count = (SIZE.0 * SIZE.1) as usize;
        std::slice::from_raw_parts_mut(bits, count).fill(0x80_8080);
        let render = method::<Render>(picture, 8);
        let done = render(
            picture, context, 0, 0, SIZE.0, SIZE.1, 0, height, width, -height, 0,
        );
        println!("  dibujar: {done:X}");
        for y in (1..SIZE.1).step_by(4) {
            let row = (1..SIZE.0)
                .step_by(4)
                .map(|x| *bits.add((y * SIZE.0 + x) as usize) & 0xFF_FFFF);
            println!(
                "   {}",
                row.map(|color| format!(" {color:06X}")).collect::<String>()
            );
        }
        let bad = render(picture, context, 0, 0, 0, 5, 0, height, width, -height, 0);
        println!("  sin ancho: {bad:X}");
        SelectObject(context, old);
        DeleteObject(made);
        DeleteDC(context);
    }
}

unsafe fn describe(picture: u64) {
    let (mut kind, mut width, mut height) = (0_i16, 0_i32, 0_i32);
    let (mut flags, mut keeps, mut handle) = (0_u32, 0_i32, 0_u32);
    unsafe {
        call!(picture, 5, &mut kind);
        call!(picture, 6, &mut width);
        call!(picture, 7, &mut height);
        call!(picture, 16, &mut flags);
        call!(picture, 12, &mut keeps);
        call!(picture, 3, &mut handle);
    }
    let (keeps, has_one) = (keeps != 0, handle != 0);
    println!(
        "  tipo {kind}, {width} x {height}, atributos {flags}, original {keeps}, dibujo {has_one}"
    );
}

/// Las propiedades por su nombre, como las pide Visual Basic.
unsafe fn by_name(picture: u64) {
    let mut named = 0;
    unsafe {
        call!(picture, 0, NAMED.as_ptr(), &mut named);
        for name in [
            "Handle", "hPal", "type", "WIDTH", "Height", "Render", "Color",
        ] {
            let text = wide(name);
            let names = [text.as_ptr()];
            let mut id = 0_i32;
            let none = [0_u8; 16];
            let status = call!(
                named,
                5,
                none.as_ptr(),
                names.as_ptr(),
                1_u32,
                0x409_u32,
                &mut id
            );
            let mut value = [0_u64; 3];
            let empty = [0_u64; 3];
            type Invoke = unsafe extern "system" fn(
                u64,
                i32,
                *const [u8; 16],
                u32,
                u16,
                *const [u64; 3],
                *mut [u64; 3],
                u64,
                u64,
            ) -> i32;
            let invoke = method::<Invoke>(named, 6);
            let done = match status {
                0 if name != "Render" => {
                    invoke(named, id, &none, 0x409, 2, &empty, &mut value, 0, 0)
                }
                _ => 0,
            };
            let content = if name == "Handle" {
                (value[1] != 0) as u32
            } else {
                value[1] as u32
            };
            println!(
                "  {name}: {status:X} {id}, {done:X} {} {content}",
                value[0] as u16
            );
        }
        let mut count = 0_u32;
        call!(named, 3, &mut count);
        println!("  descripciones: {count}");
        release(named);
    }
}

unsafe fn save(picture: u64) {
    unsafe {
        let stream = stream_of(&[]);
        let mut size = 0_i32;
        let done = call!(picture, 15, stream, 1_u32, &mut size);
        let file = all_of(stream);
        release(stream);
        // Los iconos se pueden escribir de varias formas.
        match file.starts_with(b"BM") {
            true => println!("  guardar: {done:X}, {size} bytes, {:02X?}", &file[..8]),
            false => println!("  guardar: {done:X}, {:02X?}", &file[..file.len().min(2)]),
        }
        let mut again = 0;
        let stream = stream_of(&file);
        let done = OleLoadPicture(stream, 0, 0, &PICTURE, &mut again);
        release(stream);
        println!("  volver a leer: {done:X}");
        if again != 0 {
            describe(again);
            release(again);
        }
        // Como va dentro de un documento.
        let mut stored = 0;
        let found = call!(picture, 0, STORED.as_ptr(), &mut stored);
        if found == 0 {
            let stream = stream_of(&[]);
            let done = call!(stored, 6, stream, 1_u32);
            let document = all_of(stream);
            release(stream);
            println!(
                "  en un documento: {done:X}, {} bytes, {:02X?}",
                document.len(),
                &document[..8]
            );
            release(stored);
        }
    }
}

pub unsafe fn run() {
    unsafe {
        for (name, file) in files() {
            let stream = stream_of(&file);
            let mut picture = 0;
            let status = OleLoadPicture(stream, file.len() as i32, 0, &PICTURE, &mut picture);
            release(stream);
            println!("{name}: {status:X}");
            if picture == 0 {
                continue;
            }
            describe(picture);
            // Windows pinta en blanco y negro los punteros de dos colores.
            if name != "puntero" {
                draw(picture);
            }
            save(picture);
            release(picture);
        }

        let (_, file) = files().swap_remove(0);
        let stream = stream_of(&file);
        let mut picture = 0;
        let status = OleLoadPictureEx(stream, 0, 1, &NAMED, 0, 0, 0, &mut picture);
        release(stream);
        println!("por su nombre: {status:X}");
        by_name(picture);
        let path = std::env::temp_dir().join("tipos-imagen.bmp");
        let path = wide(&path.to_string_lossy());
        println!(
            "a un archivo: {:X}",
            OleSavePictureFile(picture, path.as_ptr())
        );
        release(picture);
        let name = SysAllocString(path.as_ptr());
        let status = OleLoadPictureFile(&[8, name as u64, 0], &mut picture);
        println!("de un archivo: {status:X}");
        let mut own = 0;
        call!(picture, 0, PICTURE.as_ptr(), &mut own);
        describe(own);
        release(own);
        release(picture);
        let name = SysAllocString(wide(r"C:\no existe.bmp").as_ptr());
        println!(
            "de uno que no está: {:X}",
            OleLoadPictureFile(&[8, name as u64, 0], &mut picture)
        );

        for given in [null(), &[0x18, 0, 0]] {
            let status = OleCreatePictureIndirect(given, &PICTURE, 1, &mut picture);
            println!("vacía: {status:X}");
            if status == 0 {
                describe(picture);
                release(picture);
            }
        }
    }
}
