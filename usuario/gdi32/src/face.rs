//! Las letras de los archivos de `C:\Windows\Fonts`. Las que no están en ninguno
//! se dibujan ampliando las de la consola (`comun::font`).

use crate::matrix::Spot;
use crate::path::Path;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::font::glyph;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use ttf_parser::{Face as Parsed, GlyphId};

/// Un archivo, con las medidas que `fontdue` no da, en unidades de la fuente.
#[derive(Clone, Copy)]
pub struct Face {
    file: &'static str,
    /// Unidades del tamaño de la letra.
    pub units: i32,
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
        units: UNITS,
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
            units: UNITS,
            ascent: 2210,
            descent: 514,
            average,
            widest,
        }
    }

    const fn cousine(file: &'static str) -> Self {
        Self {
            file,
            units: UNITS,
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

/// Una fuente que ha traído el programa.
struct Added {
    face: Face,
    file: &'static File,
    /// En minúsculas.
    name: Vec<u16>,
    bold: bool,
    italic: bool,
    /// Con qué se quita: el mismo para todas las de un archivo.
    owner: usize,
    /// Quitada: ya no se elige, pero los textos que la usan siguen valiendo.
    removed: bool,
}

static ADDED: Lock<Vec<Added>> = Lock::new(Vec::new());

/// Las fuentes de un archivo ya en memoria. Devuelve cuántas son.
pub fn install(data: Vec<u8>, owner: usize) -> usize {
    let data: &'static [u8] = Vec::leak(data);
    let mut added = 0;
    for index in 0..ttf_parser::fonts_in_collection(data).unwrap_or(1).min(64) {
        let Some(file) = File::parse(data, index) else {
            continue;
        };
        let parsed = &file.parsed;
        let Some(name) = name_of(parsed, ttf_parser::name_id::FAMILY) else {
            continue;
        };
        // Las medidas con las que Windows coloca las líneas.
        let table = parsed.tables().os2;
        let (ascent, descent) = match table {
            Some(table) => (
                table.windows_ascender() as i32,
                // `ttf-parser` la da hacia abajo.
                -(table.windows_descender() as i32),
            ),
            None => (parsed.ascender() as i32, -(parsed.descender() as i32)),
        };
        let widest = parsed.global_bounding_box();
        let advance = parsed
            .glyph_index('x')
            .and_then(|glyph| parsed.glyph_hor_advance(glyph));
        let units = parsed.units_per_em() as i32;
        let face = Face {
            file: "",
            units,
            ascent: ascent.max(1),
            descent: descent.max(0),
            average: advance.map_or(units / 2, i32::from),
            widest: (widest.x_max - widest.x_min) as i32,
        };
        let one = Added {
            face,
            file,
            name: crate::fonts::lower(&name),
            bold: parsed.weight().to_number() >= 600,
            italic: parsed.is_italic(),
            owner,
            removed: false,
        };
        ADDED.lock().push(one);
        added += 1;
    }
    added
}

/// Uno de los nombres que lleva una fuente.
pub fn name_of(face: &Parsed, which: u16) -> Option<Vec<u16>> {
    let names = face
        .names()
        .into_iter()
        .filter(|name| name.name_id == which);
    let unicode = names.filter(|name| name.is_unicode());
    let mut best: Option<Vec<u16>> = None;
    for name in unicode {
        let units = name.name.as_chunks::<2>().0.iter();
        let text = units
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        // Mejor el inglés de Estados Unidos.
        if name.language_id == 0x409 {
            return Some(text);
        }
        best.get_or_insert(text);
    }
    best
}

/// Quita las de un archivo. Devuelve cuántas eran.
pub fn uninstall(owner: usize) -> usize {
    let mut added = ADDED.lock();
    let theirs = added
        .iter_mut()
        .filter(|added| added.owner == owner && !added.removed);
    theirs.map(|added| added.removed = true).count()
}

/// Un identificador nuevo para `install`.
pub fn new_owner() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Relaxed)
}

/// Las que ha traído el programa: su nombre, si es negrita y si es cursiva.
pub fn installed() -> Vec<(Vec<u16>, bool, bool)> {
    let added = ADDED.lock();
    let valid = added.iter().filter(|added| !added.removed);
    valid
        .map(|added| {
            let name = name_of(&added.file.parsed, ttf_parser::name_id::FAMILY);
            (name.unwrap_or_default(), added.bold, added.italic)
        })
        .collect()
}

/// Un archivo de letras.
pub struct File {
    pub data: &'static [u8],
    font: fontdue::Font,
    pub parsed: Parsed<'static>,
}

impl File {
    fn parse(data: &'static [u8], index: u32) -> Option<&'static Self> {
        let settings = fontdue::FontSettings {
            collection_index: index,
            // Solo sirven para juntar varias letras en una.
            load_substitutions: false,
            ..Default::default()
        };
        let font = fontdue::Font::from_bytes(data, settings).ok()?;
        let parsed = Parsed::parse(data, index).ok()?;
        Some(Box::leak(Box::new(Self { data, font, parsed })))
    }
}

/// Lo que se dibuja: una letra, o el número de su dibujo en la fuente.
#[derive(Clone, Copy, PartialEq)]
pub enum Glyph {
    Letter(char),
    Index(u16),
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

/// Lo que se corre una cursiva por cada píxel de altura, en partes de 256: unos doce grados.
const SLOPE: i32 = 54;

/// Recoge el contorno de una letra.
struct Outline {
    path: Path,
    scale: f64,
    slant: f64,
    last: Spot,
}

impl Outline {
    fn place(&mut self, x: f32, y: f32) -> Spot {
        let (x, y) = (x as f64, y as f64);
        self.last = ((x + y * self.slant) * self.scale, -y * self.scale);
        self.last
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let at = self.place(x, y);
        self.path.start(at);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.place(x, y);
        self.path.line(to);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let from = self.last;
        let middle = self.place(x1, y1);
        let to = self.place(x, y);
        // La misma curva, de tercer grado.
        let towards = |end: Spot| {
            (
                end.0 + (middle.0 - end.0) * 2.0 / 3.0,
                end.1 + (middle.1 - end.1) * 2.0 / 3.0,
            )
        };
        self.path.curve([towards(from), towards(to), to]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let points = [self.place(x1, y1), self.place(x2, y2), self.place(x, y)];
        self.path.curve(points);
    }

    fn close(&mut self) {
        self.path.close();
    }
}

impl Shape {
    /// Inclinada: no hay letras cursivas, así que cada fila se corre según lo alta que está.
    /// El sitio que ocupa en la línea es el mismo.
    pub fn slanted(self) -> Self {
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
    /// Las propias y, detrás, las del programa.
    index: usize,
    face: Face,
    bold: bool,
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

    /// La que ha traído el programa con ese nombre, en minúsculas. También dice si ya es
    /// cursiva.
    pub fn added(name: &[u16], bold: bool, italic: bool, height: i32) -> Option<(Self, bool)> {
        let added = ADDED.lock();
        let named = added.iter().enumerate();
        let named = named.filter(|(_, added)| !added.removed && added.name == name);
        let (index, found) = named.min_by_key(|(_, added)| {
            2 * (added.bold != bold) as u8 + (added.italic != italic) as u8
        })?;
        let sized = Self::with(COUNT + index, found.face, found.bold, height);
        Some((sized, found.italic))
    }

    fn of(index: usize, height: i32) -> Self {
        let bold = index < ICONS && index & BOLD != 0;
        Self::with(index, FACES[index], bold, height)
    }

    fn with(index: usize, face: Face, bold: bool, height: i32) -> Self {
        let Face {
            ascent,
            descent,
            units,
            ..
        } = face;
        let size = match height {
            0 => 16,
            1.. => (height as i64 * units as i64 / (ascent + descent) as i64) as i32,
            _ => height.saturating_neg(),
        };
        Self {
            index,
            face,
            bold,
            size: size.clamp(1, 30_000),
        }
    }

    pub fn face(&self) -> &Face {
        &self.face
    }

    /// El archivo del que salen.
    pub fn file(&self) -> Option<&'static File> {
        load(self.index)
    }

    pub fn is_fixed(&self) -> bool {
        match self.index {
            ..COUNT => (FIXED..ICONS).contains(&self.index),
            _ => self.file().is_some_and(|file| file.parsed.is_monospaced()),
        }
    }

    pub fn is_bold(&self) -> bool {
        self.bold
    }

    /// De unidades de la fuente a píxeles.
    pub fn scaled(&self, units: i32) -> i32 {
        let whole = self.face.units as i64;
        (units as i64 * self.size as i64 + whole / 2).div_euclid(whole) as i32
    }

    pub fn height(&self) -> i32 {
        let whole = (self.face.ascent + self.face.descent) as i64;
        ((whole * self.size as i64 / self.face.units as i64) as i32).max(1)
    }

    pub fn ascent(&self) -> i32 {
        let below = self.face.descent as i64 * self.size as i64 / self.face.units as i64;
        self.height() - below as i32
    }

    /// Dónde está una letra o, si no la hay, la que más se le parece.
    fn find(&self, glyph: Glyph) -> Option<(&'static File, u16)> {
        let c = match glyph {
            Glyph::Letter(c) => c,
            Glyph::Index(index) => {
                let file = self.file()?;
                return (index < file.parsed.number_of_glyphs()).then_some((file, index));
            }
        };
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
    fn find_exact(&self, c: char) -> Option<(&'static File, u16)> {
        let others = match self.index {
            ICONS => [FIXED, FIXED],
            ..COUNT => [self.index | FIXED; 2],
            _ => [self.bold as usize, FIXED | self.bold as usize],
        };
        find_in(core::iter::once(self.index).chain(others), c)
    }

    /// El número del dibujo de una letra en su propia fuente.
    pub fn glyph_of(&self, c: char) -> Option<u16> {
        match self.file()?.font.lookup_glyph_index(c) {
            0 => None,
            index => Some(index),
        }
    }

    /// El contorno de una letra, en píxeles desde la pluma y con el eje vertical hacia abajo.
    pub fn outline(&self, glyph: Glyph, slanted: bool) -> Path {
        let mut path = Outline {
            path: Path::default(),
            scale: self.size as f64 / self.face.units as f64,
            // Lo mismo que `Shape::slanted`.
            slant: if slanted { SLOPE as f64 / 256.0 } else { 0.0 },
            last: (0.0, 0.0),
        };
        if let Some((file, index)) = self.find(glyph) {
            path.scale = self.size as f64 / file.parsed.units_per_em() as f64;
            file.parsed.outline_glyph(GlyphId(index), &mut path);
            return path.path;
        }
        // De las de la consola: un cuadro por cada punto.
        let Glyph::Letter(c) = glyph else {
            return path.path;
        };
        let (width, height) = (self.advance(glyph) as f64 / 8.0, self.height() as f64 / 8.0);
        for (row, bits) in comun::font::glyph(c).into_iter().enumerate() {
            for column in (0..8).filter(|column| bits >> column & 1 != 0) {
                let (x, y) = (
                    column as f64 * width,
                    row as f64 * height - self.ascent() as f64,
                );
                let corners = [
                    (x, y),
                    (x + width, y),
                    (x + width, y + height),
                    (x, y + height),
                ];
                path.path.add(Path::lines(corners, true));
            }
        }
        path.path
    }

    pub fn advance(&self, glyph: Glyph) -> i32 {
        const ZERO: Glyph = Glyph::Letter('0');
        match self.find(glyph) {
            Some((file, index)) => {
                let metrics = file.font.metrics_indexed(index, self.size as f32);
                (metrics.advance_width + 0.5) as i32
            }
            None if self.is_fixed() && glyph != ZERO => self.advance(ZERO),
            None => (self.height() / 2).max(1),
        }
    }

    /// Lo que avanza, sin redondear.
    pub fn exact_advance(&self, glyph: Glyph) -> f32 {
        match self.find(glyph) {
            Some((file, index)) => {
                file.font
                    .metrics_indexed(index, self.size as f32)
                    .advance_width
            }
            None => self.advance(glyph) as f32,
        }
    }

    /// El rectángulo que ocupa el dibujo: izquierda, arriba, ancho y alto, desde la pluma.
    pub fn cell(&self, glyph: Glyph) -> [i32; 4] {
        match self.find(glyph) {
            Some((file, index)) => {
                let metrics = file.font.metrics_indexed(index, self.size as f32);
                let (width, height) = (metrics.width as i32, metrics.height as i32);
                [metrics.xmin, -metrics.ymin - height, width, height]
            }
            None => [0, -self.ascent(), self.advance(glyph), self.height()],
        }
    }

    pub fn shape(&self, letter: Glyph) -> Shape {
        /// Más grandes, se dibujan por su contorno.
        const LARGEST: i32 = 2000;
        if let Some((file, index)) = self.find(letter) {
            let size = self.size.min(LARGEST) as f32;
            let (metrics, pixels) = file.font.rasterize_indexed(index, size);
            return Shape {
                left: metrics.xmin,
                top: -metrics.ymin - metrics.height as i32,
                width: metrics.width as i32,
                height: metrics.height as i32,
                pixels,
            };
        }
        let Glyph::Letter(c) = letter else {
            return Shape {
                left: 0,
                top: 0,
                width: 0,
                height: 0,
                pixels: Vec::new(),
            };
        };
        let (width, height) = (self.advance(letter), self.height());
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

fn find_in(faces: impl IntoIterator<Item = usize>, c: char) -> Option<(&'static File, u16)> {
    faces.into_iter().find_map(|face| {
        let file = load(face)?;
        match file.font.lookup_glyph_index(c) {
            0 => None,
            index => Some((file, index)),
        }
    })
}

/// Solo se buscan los que son signos: cargar sus archivos ocupa memoria, y no tienen letras
/// de otros alfabetos.
fn find_symbol(c: char) -> Option<(&'static File, u16)> {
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
    Ready(&'static File),
}

/// Se lee la primera vez que un programa la necesita, y ya no se suelta.
fn load(face: usize) -> Option<&'static File> {
    if face >= COUNT {
        return Some(ADDED.lock().get(face - COUNT)?.file);
    }
    static LOADED: Lock<[State; COUNT]> = Lock::new([State::Pending; COUNT]);
    let state = &mut LOADED.lock()[face];
    if let State::Pending = state {
        let file = read(FACES[face].file).and_then(|data| File::parse(Vec::leak(data), 0));
        *state = match file {
            Some(file) => State::Ready(file),
            None => State::Missing,
        };
    }
    match *state {
        State::Ready(file) => Some(file),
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
    let path: Vec<u16> = [folder, name, "\0"].concat().encode_utf16().collect();
    read_path(&path)
}

/// Un archivo entero. La ruta acaba en cero.
pub fn read_path(path: &[u16]) -> Option<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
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
