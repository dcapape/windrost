//! Las plantillas de los diálogos: cuánto miden, cómo se titulan y cómo se convierte la de
//! un diálogo suelto en la de una página que va dentro de otro.

use alloc::vec::Vec;

const EXTENDED: u32 = 0xFFFF_0001;

/// Va leyendo de dos en dos bytes.
struct Reader(*const u16, usize);

impl Reader {
    unsafe fn next(&mut self) -> u16 {
        // SAFETY: lo garantiza quien da la plantilla.
        let unit = unsafe { self.0.add(self.1).read_unaligned() };
        self.1 += 1;
        unit
    }

    /// Un texto acabado en nulo, o un número tras `0xFFFF`.
    unsafe fn text(&mut self) -> Vec<u16> {
        let mut text = Vec::new();
        // SAFETY: lo garantiza quien da la plantilla.
        unsafe {
            match self.next() {
                0 => {}
                0xFFFF => {
                    self.next();
                }
                first => {
                    text.push(first);
                    loop {
                        match self.next() {
                            0 => break,
                            unit => text.push(unit),
                        }
                    }
                }
            }
        }
        text
    }

    /// Cada control empieza en múltiplo de cuatro.
    fn align(&mut self) {
        self.1 = self.1.next_multiple_of(2);
    }
}

pub struct Template {
    data: Vec<u32>,
    pub title: Vec<u16>,
    /// En las unidades de los diálogos.
    pub width: i32,
    pub height: i32,
    is_extended: bool,
}

impl Template {
    pub unsafe fn read(source: *const u16) -> Self {
        const HAS_FONT: u32 = 0x40;
        // SAFETY: lo garantiza quien da la plantilla.
        unsafe {
            let is_extended = source.cast::<u32>().read_unaligned() == EXTENDED;
            let word = |at: usize| source.add(at).read_unaligned();
            let style_at = if is_extended { 6 } else { 0 };
            let style = word(style_at) as u32 | (word(style_at + 1) as u32) << 16;
            // Los controles, y luego el sitio y el tamaño.
            let count_at = if is_extended { 8 } else { 4 };
            let mut reader = Reader(source, count_at + 5);
            reader.text();
            reader.text();
            let title = reader.text();
            if style & HAS_FONT != 0 {
                reader.next();
                if is_extended {
                    reader.next();
                    reader.next();
                }
                reader.text();
            }
            for _ in 0..word(count_at) {
                reader.align();
                reader.1 += if is_extended { 12 } else { 9 };
                reader.text();
                reader.text();
                let extra = reader.next() as usize;
                reader.1 += extra.div_ceil(2);
            }
            let units = reader.1.next_multiple_of(2);
            let mut data = alloc::vec![0u32; units / 2];
            let target = data.as_mut_ptr().cast::<u8>();
            target.copy_from_nonoverlapping(source.cast(), reader.1 * 2);
            Self {
                data,
                title,
                width: word(count_at + 3) as i16 as i32,
                height: word(count_at + 4) as i16 as i32,
                is_extended,
            }
        }
    }

    /// La misma, sin marco y para ir dentro de otra ventana.
    pub fn into_page(mut self) -> Vec<u32> {
        const CHILD: u32 = 0x4000_0000;
        const CONTROL: u32 = 0x400;
        const CONTROL_PARENT: u32 = 0x1_0000;
        /// Suelta, visible, minimizada, maximizada, apagada, con título, con menú, con
        /// bordes y con botones.
        const TAKEN: u32 = 0x8000_0000 | 0x3900_0000 | 0x00CF_0000 | 0x80;
        let (style, ex_style) = if self.is_extended { (3, 2) } else { (0, 1) };
        self.data[style] = self.data[style] & !TAKEN | CHILD | CONTROL;
        self.data[ex_style] |= CONTROL_PARENT;
        self.data
    }
}

/// Una plantilla sin controles, con la letra de los diálogos.
pub fn empty(style: u32, title: &[u16]) -> Vec<u32> {
    const HAS_FONT: u32 = 0x40;
    let style = style | HAS_FONT;
    let mut units = alloc::vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        0,
        0,
        0,
        100,
        100,
        0,
        0
    ];
    units.extend(title);
    units.push(0);
    units.push(8);
    units.extend("MS Shell Dlg".encode_utf16().chain([0, 0]));
    let pairs = units.as_chunks::<2>().0.iter();
    pairs
        .map(|pair| pair[0] as u32 | (pair[1] as u32) << 16)
        .collect()
}
