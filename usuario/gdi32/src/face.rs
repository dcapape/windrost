//! Las letras de los archivos de `C:\Windows\Fonts`. Las que no están en ninguno
//! se dibujan ampliando las de la consola (`comun::font`).

use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::font::glyph;
use comun::user::Lock;
use core::ptr;

/// Un archivo, con las medidas que `fontdue` no da, en unidades de la fuente.
pub struct Face {
    file: &'static str,
    /// Lo que sube y baja una línea desde la base de las letras.
    pub ascent: i32,
    pub descent: i32,
    pub average: i32,
    pub widest: i32,
}

/// Unidades del tamaño de la letra en todas ellas.
pub const UNITS: i32 = 2048;
/// Los de ancho fijo van detrás, y cada negrita detrás de su normal. La de iconos es
/// solo una.
const FIXED: usize = 2;
const BOLD: usize = 1;
const ICONS: usize = 4;
/// Los signos (★, ✓, ⚙…), que solo se usan para lo que no tienen las demás.
const SYMBOLS: [usize; 2] = [5, 6];
const COUNT: usize = 7;
/// La hacen el gestor y `xtask`: ver `usuario/gestor/src/icons.rs`.
const ICONS_FILE: &str = "iconos.ttf";

static FACES: [Face; COUNT] = [
    Face::selawik("selawk.ttf", 1103, 2478),
    Face::selawik("selawkb.ttf", 1208, 2573),
    Face::cousine("Cousine-Regular.ttf"),
    Face::cousine("Cousine-Bold.ttf"),
    Face {
        file: ICONS_FILE,
        ascent: UNITS,
        descent: 0,
        average: UNITS,
        widest: UNITS,
    },
    Face::symbols("NotoSansSymbols2-Regular.ttf"),
    Face::symbols("NotoSansSymbols[wght].ttf"),
];

impl Face {
    const fn selawik(file: &'static str, average: i32, widest: i32) -> Self {
        Self {
            file,
            ascent: 2210,
            descent: 514,
            average,
            widest,
        }
    }

    const fn cousine(file: &'static str) -> Self {
        Self {
            file,
            ascent: 1705,
            descent: 615,
            average: 1229,
            widest: 1229,
        }
    }

    /// Van en líneas de otra letra, así que sus medidas no se usan.
    const fn symbols(file: &'static str) -> Self {
        Self::selawik(file, 0, 0)
    }
}

/// Una letra dibujada, colocada respecto a la pluma y a la base de la línea.
pub struct Shape {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// Cuánto tapa cada píxel, de 0 a 255.
    pub pixels: Vec<u8>,
}

impl Shape {
    /// Inclinada: no hay letras cursivas, así que cada fila se corre según lo alta que está.
    /// El sitio que ocupa en la línea es el mismo.
    pub fn slanted(self) -> Self {
        /// Lo que se corre por cada píxel de altura, en partes de 256: unos doce grados.
        const SLOPE: i32 = 54;
        if self.width == 0 || self.height == 0 {
            return self;
        }
        let shift = |row: i32| -(self.top + row) * SLOPE;
        let first = shift(self.height - 1).div_euclid(256);
        let last = shift(0).div_euclid(256) + 1;
        let width = self.width + last - first;
        let mut pixels = alloc::vec![0; (width * self.height) as usize];
        for row in 0..self.height {
            let whole = shift(row).div_euclid(256) - first;
            // Entre dos píxeles, se reparte.
            let part = shift(row).rem_euclid(256) as u32;
            for column in 0..self.width {
                let covered = self.pixels[(row * self.width + column) as usize] as u32;
                let at = (row * width + column + whole) as usize;
                pixels[at] += (covered * (256 - part) / 256) as u8;
                pixels[at + 1] += (covered * part / 256) as u8;
            }
        }
        Self {
            left: self.left + first,
            width,
            pixels,
            ..self
        }
    }
}

/// Una de las fuentes, menos las de signos, a un tamaño.
#[derive(Clone, Copy)]
pub struct Sized {
    face: usize,
    /// El tamaño de la letra en píxeles.
    pub size: i32,
}

impl Sized {
    /// Con `height` negativa, el tamaño de la letra; positiva, el de la línea.
    pub fn new(fixed: bool, bold: bool, height: i32) -> Self {
        Self::of(fixed as usize * FIXED + bold as usize * BOLD, height)
    }

    /// La de iconos.
    pub fn icons(height: i32) -> Self {
        Self::of(ICONS, height)
    }

    fn of(face: usize, height: i32) -> Self {
        let Face {
            ascent, descent, ..
        } = FACES[face];
        let size = match height {
            0 => 16,
            1.. => (height as i64 * UNITS as i64 / (ascent + descent) as i64) as i32,
            _ => height.saturating_neg(),
        };
        Self {
            face,
            size: size.clamp(1, 1000),
        }
    }

    pub fn face(&self) -> &'static Face {
        &FACES[self.face]
    }

    pub fn is_fixed(&self) -> bool {
        (FIXED..ICONS).contains(&self.face)
    }

    pub fn is_bold(&self) -> bool {
        self.face < ICONS && self.face & BOLD != 0
    }

    pub fn height(&self) -> i32 {
        let face = self.face();
        ((face.ascent + face.descent) * self.size / UNITS).max(1)
    }

    pub fn ascent(&self) -> i32 {
        self.height() - self.face().descent * self.size / UNITS
    }

    /// Dónde está una letra o, si no la hay, la que más se le parece.
    fn find(&self, c: char) -> Option<(&'static fontdue::Font, u16)> {
        // Los recuadros y bloques tienen que tocarse con los de al lado: esos los
        // dibuja `comun::font`.
        if matches!(c, '\u{2500}'..='\u{259F}') {
            return None;
        }
        self.find_exact(c)
            .or_else(|| self.find_exact(similar(c)?))
            .or_else(|| find_symbol(c))
    }

    /// En la fuente o, si no la tiene, en la de ancho fijo.
    fn find_exact(&self, c: char) -> Option<(&'static fontdue::Font, u16)> {
        let other = match self.face {
            ICONS => FIXED,
            face => face | FIXED,
        };
        find_in([self.face, other], c)
    }

    pub fn advance(&self, c: char) -> i32 {
        match self.find(c) {
            Some((font, index)) => {
                let advance = font.metrics_indexed(index, self.size as f32).advance_width;
                (advance + 0.5) as i32
            }
            None if self.is_fixed() && c != '0' => self.advance('0'),
            None => (self.height() / 2).max(1),
        }
    }

    pub fn shape(&self, c: char) -> Shape {
        if let Some((font, index)) = self.find(c) {
            let (metrics, pixels) = font.rasterize_indexed(index, self.size as f32);
            return Shape {
                left: metrics.xmin,
                top: -metrics.ymin - metrics.height as i32,
                width: metrics.width as i32,
                height: metrics.height as i32,
                pixels,
            };
        }
        let (width, height) = (self.advance(c), self.height());
        let rows = glyph(c);
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                // Mira cuatro puntos de cada píxel.
                let covered = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(right, down)| {
                    let column = (x * 2 + right) * 8 / (width * 2);
                    let row = (y * 2 + down) * 8 / (height * 2);
                    (rows[row as usize] >> column & 1) as u32
                });
                pixels.push((covered.iter().sum::<u32>() * 255 / 4) as u8);
            }
        }
        Shape {
            left: 0,
            top: -self.ascent(),
            width,
            height,
            pixels,
        }
    }
}

fn find_in(faces: [usize; 2], c: char) -> Option<(&'static fontdue::Font, u16)> {
    faces.into_iter().find_map(|face| {
        let font = load(face)?;
        match font.lookup_glyph_index(c) {
            0 => None,
            index => Some((font, index)),
        }
    })
}

/// Solo se buscan los que son signos: cargar sus archivos ocupa memoria, y no tienen letras
/// de otros alfabetos.
fn find_symbol(c: char) -> Option<(&'static fontdue::Font, u16)> {
    match c {
        '\u{2000}'..='\u{2BFF}' | '\u{1F000}'..='\u{1FBFF}' => find_in(SYMBOLS, c),
        _ => None,
    }
}

/// Signos que se dibujan con otro de las letras de siempre, que ya están cargadas.
fn similar(c: char) -> Option<char> {
    /// De los anchos, que se usan con las letras chinas, a los de siempre.
    const WIDE: u32 = 0xFEE0;
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - WIDE),
        // Aspas.
        '\u{2715}' | '\u{2716}' | '\u{2A2F}' => Some('×'),
        _ => None,
    }
}

/// Lo que se sabe de cada archivo.
#[derive(Clone, Copy)]
enum State {
    Pending,
    Missing,
    Ready(&'static fontdue::Font),
}

/// Se lee la primera vez que un programa la necesita, y ya no se suelta.
fn load(face: usize) -> Option<&'static fontdue::Font> {
    static LOADED: Lock<[State; COUNT]> = Lock::new([State::Pending; COUNT]);
    let state = &mut LOADED.lock()[face];
    if let State::Pending = state {
        let font = read(FACES[face].file).and_then(|data| {
            let settings = fontdue::FontSettings {
                // Solo sirven para juntar varias letras en una.
                load_substitutions: false,
                ..Default::default()
            };
            fontdue::Font::from_bytes(data, settings).ok()
        });
        *state = match font {
            Some(font) => State::Ready(Box::leak(Box::new(font))),
            None => State::Missing,
        };
    }
    match *state {
        State::Ready(font) => Some(font),
        _ => None,
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const u8,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn ReadFile(file: u64, data: *mut u8, length: u32, read: *mut u32, overlapped: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
}

fn read(name: &str) -> Option<Vec<u8>> {
    // El gestor puede haber puesto una versión más nueva de la de iconos.
    let newer = (name == ICONS_FILE).then(|| read_from("C:\\Apps\\bin\\", name));
    newer
        .flatten()
        .or_else(|| read_from("C:\\Windows\\Fonts\\", name))
}

fn read_from(folder: &str, name: &str) -> Option<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    let path: Vec<u16> = [folder, name, "\0"].concat().encode_utf16().collect();
    // SAFETY: la ruta acaba en cero y `data` tiene el tamaño que se pide leer.
    unsafe {
        let file = CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            SHARE_READ,
            ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        );
        if file == u64::MAX {
            return None;
        }
        let (mut size, mut done) = (0, 0);
        GetFileSizeEx(file, &mut size);
        let mut data = alloc::vec![0; size as usize];
        let result = ReadFile(file, data.as_mut_ptr(), size as u32, &mut done, 0);
        CloseHandle(file);
        (result != 0 && done as i64 == size).then_some(data)
    }
}
