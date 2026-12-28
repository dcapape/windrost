//! Dialog templates: their size, their title and how that of a standalone dialog is converted into
//! that of a page that goes inside another.

use alloc::vec::Vec;

const EXTENDED: u32 = 0xFFFF_0001;

/// Reads two bytes at a time.
struct Reader(*const u16, usize);

impl Reader {
    unsafe fn next(&mut self) -> u16 {
        // SAFETY: whoever gives the template guarantees it.
        let unit = unsafe { self.0.add(self.1).read_unaligned() };
        self.1 += 1;
        unit
    }

    /// A text ending in a null, or a number after `0xFFFF`.
    unsafe fn text(&mut self) -> Vec<u16> {
        let mut text = Vec::new();
        // SAFETY: whoever gives the template guarantees it.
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

    /// Each control starts at a multiple of four.
    fn align(&mut self) {
        self.1 = self.1.next_multiple_of(2);
    }
}

pub struct Template {
    data: Vec<u32>,
    pub title: Vec<u16>,
    /// In dialog units.
    pub width: i32,
    pub height: i32,
    is_extended: bool,
}

impl Template {
    pub unsafe fn read(source: *const u16) -> Self {
        const HAS_FONT: u32 = 0x40;
        // SAFETY: whoever gives the template guarantees it.
        unsafe {
            let is_extended = source.cast::<u32>().read_unaligned() == EXTENDED;
            let word = |at: usize| source.add(at).read_unaligned();
            let style_at = if is_extended { 6 } else { 0 };
            let style = word(style_at) as u32 | (word(style_at + 1) as u32) << 16;
            // The controls, and then the position and the size.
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

    /// The same one, without a frame and to go inside another window.
    pub fn into_page(mut self) -> Vec<u32> {
        const CHILD: u32 = 0x4000_0000;
        const CONTROL: u32 = 0x400;
        const CONTROL_PARENT: u32 = 0x1_0000;
        /// Popup, visible, minimized, maximized, disabled, with a title, with a menu, with borders
        /// and with buttons.
        const TAKEN: u32 = 0x8000_0000 | 0x3900_0000 | 0x00CF_0000 | 0x80;
        let (style, ex_style) = if self.is_extended { (3, 2) } else { (0, 1) };
        self.data[style] = self.data[style] & !TAKEN | CHILD | CONTROL;
        self.data[ex_style] |= CONTROL_PARENT;
        self.data
    }
}

/// A template without controls, with the dialog font.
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
