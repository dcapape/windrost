//! Letras hechas a mano a partir de una de las de mi-os, para lo que ninguna de ellas lleva:
//! caracteres de Asia, medidas y dibujos para escribir de arriba abajo, y colores.

use super::*;

/// Una fuente, tabla por tabla.
pub struct Made {
    version: [u8; 4],
    tables: Vec<([u8; 4], Vec<u8>)>,
}

/// Con qué letra de las que hay se dibuja cada uno de los nuevos.
const NEW: [(char, char); 10] = [
    ('…', '_'),
    ('\u{3001}', ','),
    ('\u{3002}', '.'),
    ('\u{300C}', '('),
    ('\u{300D}', ')'),
    ('\u{3042}', 'g'),
    ('\u{30FC}', '-'),
    ('\u{4E00}', 'H'),
    ('\u{4E8C}', 'A'),
    ('\u{1F600}', 'B'),
];

fn words(list: &[u16]) -> Vec<u8> {
    list.iter().flat_map(|word| word.to_be_bytes()).collect()
}

/// El número de la letra de cada carácter.
pub unsafe fn glyphs(face: Object, text: &str) -> Vec<u16> {
    let characters: Vec<u32> = text.chars().map(u32::from).collect();
    let mut glyphs = vec![0u16; characters.len()];
    let count = characters.len() as u32;
    unsafe {
        call!(face, 11, *const u32: characters.as_ptr(), u32: count, *mut u16: glyphs.as_mut_ptr()
            => i32);
    }
    glyphs
}

impl Made {
    pub fn read(path: &str) -> Self {
        let font = fs::read(path).expect("falta la fuente");
        let word = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap()) as usize;
        let count = u16::from_be_bytes([font[4], font[5]]) as usize;
        let tables = (0..count).map(|number| {
            let entry = 12 + number * 16;
            let (start, length) = (word(entry + 8), word(entry + 12));
            let name = font[entry..entry + 4].try_into().unwrap();
            (name, font[start..start + length].to_vec())
        });
        Self {
            version: font[..4].try_into().unwrap(),
            tables: tables.collect(),
        }
    }

    pub fn version(&self) -> &[u8; 4] {
        &self.version
    }

    pub fn tables(&self) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
        self.tables.iter().map(|(name, data)| (name, &data[..]))
    }

    pub fn get(&self, name: &[u8; 4]) -> &[u8] {
        let mut own = self.tables();
        own.find(|(own, _)| *own == name)
            .expect("falta una tabla")
            .1
    }

    pub fn put(&mut self, name: &[u8; 4], data: Vec<u8>) {
        self.tables.retain(|(own, _)| own != name);
        self.tables.push((*name, data));
        self.tables.sort();
    }

    pub fn count(&self) -> u16 {
        let table = self.tables.iter().find(|(name, _)| name == b"maxp");
        let table = &table.expect("sin maxp").1;
        u16::from_be_bytes([table[4], table[5]])
    }

    /// `face` es la letra de la que sale, que dice qué caracteres tiene.
    pub unsafe fn add_characters(&mut self, face: Object) {
        let known: String = ('\u{20}'..'\u{600}').collect();
        let own = unsafe { glyphs(face, &known) };
        let mut all: Vec<(u32, u16)> = known.chars().map(u32::from).zip(own).collect();
        all.retain(|(_, glyph)| *glyph != 0);
        for (new, like) in NEW {
            all.push((new as u32, unsafe { glyphs(face, &like.to_string())[0] }));
        }
        self.set_characters(all);
    }

    /// Pone esos caracteres con esas letras, y ninguno más.
    pub fn set_characters(&mut self, mut all: Vec<(u32, u16)>) {
        all.sort_unstable();
        let mut table = words(&[0, 1, 3, 10, 0, 12, 12, 0]);
        let count = all.len() as u32;
        for value in [16 + count * 12, 0, count] {
            table.extend(value.to_be_bytes());
        }
        for (c, glyph) in all {
            for value in [c, c, glyph as u32] {
                table.extend(value.to_be_bytes());
            }
        }
        self.put(b"cmap", table);
    }

    /// Lo que mide cada letra a lo alto: `(cuál, avance, espacio de arriba)`, y las demás.
    pub fn add_heights(&mut self, special: &[(u16, u16, i16)], other: (u16, i16)) {
        let count = self.count();
        let mut table = Vec::new();
        for glyph in 0..count {
            let own = special.iter().find(|(own, ..)| *own == glyph);
            let (advance, top) = own.map_or(other, |&(_, advance, top)| (advance, top));
            table.extend(advance.to_be_bytes());
            table.extend(top.to_be_bytes());
        }
        self.put(b"vmtx", table);
        let mut header = words(&[1, 0, 1100, (-900i16) as u16, 40, 3000]);
        header.resize(34, 0);
        header.extend(count.to_be_bytes());
        self.put(b"vhea", header);
    }

    /// Los dibujos que se cambian al escribir de arriba abajo, por orden.
    pub fn add_upright(&mut self, pairs: &[(u16, u16)]) {
        let scripts: [&[u8; 4]; 5] = [b"DFLT", b"hani", b"hira", b"kana", b"latn"];
        let mut list = words(&[scripts.len() as u16]);
        let place = (2 + scripts.len() * 6) as u16;
        for name in scripts {
            list.extend(name);
            list.extend(place.to_be_bytes());
        }
        list.extend(words(&[4, 0, 0, 0xFFFF, 1, 0]));
        let mut features = words(&[1]);
        features.extend(b"vert");
        features.extend(words(&[8, 0, 1, 0]));
        let count = pairs.len() as u16;
        let mut lookups = words(&[1, 4, 1, 0, 1, 8, 2, 6 + count * 2, count]);
        lookups.extend(words(&pairs.iter().map(|pair| pair.1).collect::<Vec<_>>()));
        lookups.extend(words(&[1, count]));
        lookups.extend(words(&pairs.iter().map(|pair| pair.0).collect::<Vec<_>>()));
        let first = 10 + list.len();
        let second = first + features.len();
        let mut table = words(&[1, 0, 10, first as u16, second as u16]);
        table.extend(list);
        table.extend(features);
        table.extend(lookups);
        self.put(b"GSUB", table);
        // Con las clases de la otra fuente, Windows no cambia ninguno.
        self.tables.retain(|(name, _)| name != b"GDEF");
    }

    /// Las capas de cada letra de colores, por orden, y las paletas, en rojo, verde, azul y
    /// lo que tapa.
    pub fn add_colors(&mut self, letters: &[(u16, &[(u16, u16)])], palettes: &[&[[u8; 4]]]) {
        // Van por orden, que se buscan partiendo la lista por la mitad.
        let mut letters = letters.to_vec();
        letters.sort();
        let count = letters.len() as u16;
        let layers: Vec<(u16, u16)> = letters.iter().flat_map(|(_, own)| own.to_vec()).collect();
        let mut table = words(&[0, count, 0, 14, 0, 14 + count * 6, layers.len() as u16]);
        let mut first = 0;
        for (glyph, own) in &letters {
            table.extend(words(&[*glyph, first, own.len() as u16]));
            first += own.len() as u16;
        }
        for (glyph, color) in layers {
            table.extend(words(&[glyph, color]));
        }
        self.put(b"COLR", table);
        let each = palettes[0].len() as u16;
        let count = palettes.len() as u16;
        let mut table = words(&[0, each, count, each * count, 0, 12 + count * 2]);
        table.extend(words(&(0..count).map(|at| at * each).collect::<Vec<_>>()));
        for [red, green, blue, alpha] in palettes.concat() {
            table.extend([blue, green, red, alpha]);
        }
        self.put(b"CPAL", table);
    }

    /// Dibujos SVG: `(primera letra, última, documento)`.
    pub fn add_svg(&mut self, documents: &[(u16, u16, &[u8])]) {
        let count = documents.len() as u16;
        let mut table = words(&[0, 0, 10, 0, 0, count]);
        let mut start = 2 + documents.len() as u32 * 12;
        for (first, last, text) in documents {
            table.extend(words(&[*first, *last]));
            table.extend(start.to_be_bytes());
            table.extend((text.len() as u32).to_be_bytes());
            start += text.len() as u32;
        }
        for (.., text) in documents {
            table.extend(*text);
        }
        self.put(b"SVG ", table);
    }

    /// Imágenes de una letra en la tabla `sbix`, una por tamaño.
    pub fn add_pictures(&mut self, glyph: u16, pictures: &[(u16, Vec<u8>)]) {
        let mut table = words(&[1, 1, 0, pictures.len() as u16]);
        let count = self.count() as usize;
        let mut start = table.len() + pictures.len() * 4;
        let mut bodies = Vec::new();
        for (size, picture) in pictures {
            table.extend((start as u32).to_be_bytes());
            let mut body = words(&[*size, 72]);
            let first = 4 + (count + 1) * 4;
            for at in 0..=count {
                let end = if at > glyph as usize {
                    picture.len() + 8
                } else {
                    0
                };
                body.extend(((first + end) as u32).to_be_bytes());
            }
            body.extend(words(&[3, (-2i16) as u16]));
            body.extend(b"png ");
            body.extend(picture);
            start += body.len();
            bodies.extend(body);
        }
        table.extend(bodies);
        self.put(b"sbix", table);
    }

    /// Y en las tablas `CBLC` y `CBDT`.
    pub fn add_bitmaps(&mut self, glyph: u16, pictures: &[(u16, Vec<u8>)]) {
        let mut data = words(&[3, 0]);
        let mut places = words(&[3, 0, 0, pictures.len() as u16]);
        let mut arrays = Vec::new();
        for (size, picture) in pictures {
            let start = 8 + pictures.len() * 48 + arrays.len();
            for value in [start as u32, 8 + 16, 1, 0] {
                places.extend(value.to_be_bytes());
            }
            let line = [*size as u8, (-4i8) as u8, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            places.extend(line);
            places.extend(line);
            places.extend(words(&[glyph, glyph]));
            places.extend([*size as u8, *size as u8, 32, 1]);
            arrays.extend(words(&[glyph, glyph, 0, 8]));
            // Una imagen de la clase 17: pequeñas medidas y un PNG.
            arrays.extend(words(&[1, 17]));
            let length = 9 + picture.len() as u32;
            for value in [data.len() as u32, 0, length] {
                arrays.extend(value.to_be_bytes());
            }
            arrays.resize(arrays.len().next_multiple_of(4), 0);
            data.extend([
                picture[23],
                picture[19],
                3,
                11,
                (size * 3).div_ceil(5) as u8,
            ]);
            data.extend((picture.len() as u32).to_be_bytes());
            data.extend(picture);
        }
        places.extend(arrays);
        self.put(b"CBLC", places);
        self.put(b"CBDT", data);
    }

    pub fn whole(&self) -> Vec<u8> {
        let count = self.tables.len() as u16;
        let power = count.ilog2() as u16;
        let mut font = self.version.to_vec();
        font.extend(words(&[
            count,
            16 << power,
            power,
            count * 16 - (16 << power),
        ]));
        let mut bodies = Vec::new();
        for (name, data) in &self.tables {
            let mut body = data.clone();
            body.resize(body.len().next_multiple_of(4), 0);
            let sum = body.as_chunks().0.iter().fold(0u32, |sum, word| {
                sum.wrapping_add(u32::from_be_bytes(*word))
            });
            font.extend(name);
            for value in [
                sum,
                12 + count as u32 * 16 + bodies.len() as u32,
                data.len() as u32,
            ] {
                font.extend(value.to_be_bytes());
            }
            bodies.extend(body);
        }
        font.extend(bodies);
        font
    }
}

/// Una colección con esos archivos.
pub unsafe fn collection_of(factory: Object, files: &[Vec<u8>]) -> Object {
    unsafe {
        let loader = make!(factory, 44);
        call!(factory, 13, Object: loader => i32);
        let builder = make!(factory, 43);
        for data in files {
            let file = make!(loader, 4, Object: factory, *const u8: data.as_ptr(),
                u32: data.len() as u32, Object: ptr::null_mut());
            let status = call!(builder, 7, Object: file => i32);
            assert!(status >= 0, "AddFontFile: {status:#x}");
        }
        let set = make!(builder, 6);
        make!(factory, 37, Object: set)
    }
}
