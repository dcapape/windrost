//! Las letras que hay: las de `C:\Windows\Fonts` y las que trae el programa.

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;
use ttf_parser::{Face, GlyphId, PlatformId, name_id};

/// Un archivo de letras en memoria. No se sueltan nunca: los del sistema son seis, y un
/// programa añade los suyos una vez.
pub struct File {
    data: &'static [u8],
}

impl File {
    pub fn new(data: Vec<u8>) -> &'static Self {
        Box::leak(Box::new(Self {
            data: Box::leak(data.into_boxed_slice()),
        }))
    }
}

/// Un estilo de una familia de letras.
pub struct Font {
    pub face: Face<'static>,
    pub family: String,
    pub weight: u32,
    /// Inclinada en el archivo o, si no la hay, fingida.
    pub is_italic: bool,
    pub is_simulated: bool,
}

#[derive(Clone)]
pub struct Family {
    pub name: String,
    pub fonts: Vec<&'static Font>,
}

impl Font {
    /// La normal de cada letra, y otra inclinada si el archivo no lo está ya.
    fn both(file: &'static File, index: u32, family: Option<&str>) -> Vec<&'static Self> {
        let Ok(face) = Face::parse(file.data, index) else {
            return Vec::new();
        };
        let family = match family {
            Some(family) => family.to_string(),
            None => name(&face).unwrap_or_default(),
        };
        let is_italic = face.is_italic() || face.is_oblique();
        let make = |is_simulated: bool| -> &'static Self {
            Box::leak(Box::new(Self {
                face: face.clone(),
                family: family.clone(),
                weight: face.weight().to_number() as u32,
                is_italic: is_italic || is_simulated,
                is_simulated,
            }))
        };
        match is_italic {
            true => alloc::vec![make(false)],
            false => alloc::vec![make(false), make(true)],
        }
    }

    /// Todas las de un archivo del programa.
    pub fn all(file: &'static File) -> Vec<&'static Self> {
        let count = ttf_parser::fonts_in_collection(file.data).unwrap_or(1);
        (0..count)
            .flat_map(|index| Self::both(file, index, None))
            .collect()
    }

    /// El número de su dibujo de una letra, o 0 si no la tiene.
    pub fn glyph(&self, c: u32) -> u16 {
        let glyph = char::from_u32(c).and_then(|c| self.face.glyph_index(c));
        glyph.map_or(0, |glyph| glyph.0)
    }

    pub fn units(&self) -> f32 {
        self.face.units_per_em() as f32
    }

    pub fn advance(&self, glyph: u16) -> u16 {
        self.face.glyph_hor_advance(GlyphId(glyph)).unwrap_or(0)
    }

    /// Lo que sube y baja una línea, y lo que se separa de la siguiente.
    pub fn line(&self) -> (u16, u16, i16) {
        let face = &self.face;
        let positive = |value: i16| value.unsigned_abs();
        let Some(os2) = face.tables().os2 else {
            return (
                positive(face.ascender()),
                positive(face.descender()),
                face.line_gap(),
            );
        };
        if os2.use_typographic_metrics() {
            return (
                positive(os2.typographic_ascender()),
                positive(os2.typographic_descender()),
                os2.typographic_line_gap(),
            );
        }
        let ascent = positive(os2.windows_ascender());
        let descent = positive(os2.windows_descender());
        // La separación cuenta solo lo que no cabe ya en la línea.
        let header = face.tables().hhea;
        let whole = header.ascender as i32 - header.descender as i32 + header.line_gap as i32;
        let gap = (whole - ascent as i32 - descent as i32).max(0);
        (ascent, descent, gap as i16)
    }
}

/// El nombre de la familia que lleva escrito el archivo.
fn name(face: &Face) -> Option<String> {
    let find = |id: u16| {
        face.names()
            .into_iter()
            .filter(|name| name.name_id == id && name.platform_id == PlatformId::Windows)
            .find(|name| name.name.len() >= 2)
            .map(|name| {
                let (units, _) = name.name.as_chunks::<2>();
                let units: Vec<u16> = units.iter().map(|&b| u16::from_be_bytes(b)).collect();
                String::from_utf16_lossy(&units)
            })
    };
    find(name_id::TYPOGRAPHIC_FAMILY).or_else(|| find(name_id::FAMILY))
}

/// Las junta por el nombre de su familia, en el orden en que llegan.
pub fn families(fonts: &[&'static Font]) -> Vec<Family> {
    let mut families: Vec<Family> = Vec::new();
    for &font in fonts {
        match families.iter_mut().find(|f| f.name == font.family) {
            Some(family) => family.fonts.push(font),
            None => families.push(Family {
                name: font.family.clone(),
                fonts: alloc::vec![font],
            }),
        }
    }
    families
}

/// De esas letras, las de una familia, con la más parecida a lo pedido delante.
pub fn matching(
    fonts: &[&'static Font],
    family: &str,
    weight: u32,
    is_italic: bool,
) -> Vec<&'static Font> {
    let mut found: Vec<_> = fonts
        .iter()
        .copied()
        .filter(|font| crate::text::same(&font.family, family))
        .collect();
    found.sort_by_key(|font| (font.is_italic != is_italic, font.weight.abs_diff(weight)));
    found
}

/// Las de `C:\Windows\Fonts`, que se leen la primera vez que hacen falta.
pub fn system() -> &'static [&'static Font] {
    /// Cada letra, menos la última, tiene dos nombres: el de siempre en Windows, que es el que piden los
    /// programas, y el del archivo con el que se dibuja.
    const FAMILIES: [(&[&str], &[&str]); 4] = [
        (&["Segoe UI", "Selawik"], &["selawk.ttf", "selawkb.ttf"]),
        (
            &["Courier New", "Cousine"],
            &["Cousine-Regular.ttf", "Cousine-Bold.ttf"],
        ),
        (
            &["Segoe UI Symbol", "Noto Sans Symbols 2"],
            &["NotoSansSymbols2-Regular.ttf"],
        ),
        (&["Noto Sans Symbols"], &["NotoSansSymbols[wght].ttf"]),
    ];
    static LOADED: Lock<Option<&'static [&'static Font]>> = Lock::new(None);
    let mut loaded = LOADED.lock();
    if let Some(fonts) = *loaded {
        return fonts;
    }
    let mut fonts = Vec::new();
    for (names, files) in FAMILIES {
        let files: Vec<_> = files
            .iter()
            .copied()
            .filter_map(open)
            .map(File::new)
            .collect();
        for name in names {
            for file in &files {
                fonts.extend(Font::both(file, 0, Some(name)));
            }
        }
    }
    let fonts: &'static [&'static Font] = Box::leak(fonts.into_boxed_slice());
    *loaded = Some(fonts);
    fonts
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

fn open(name: &str) -> Option<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    let path = ["C:\\Windows\\Fonts\\", name, "\0"].concat();
    let path: Vec<u16> = path.encode_utf16().collect();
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
