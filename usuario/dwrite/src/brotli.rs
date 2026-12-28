//! Brotli (RFC 7932), con lo que van comprimidas las fuentes WOFF2.
//!
//! El diccionario y las tablas son los de la propia norma. El archivo del diccionario sale de
//! la biblioteca de Google, con su licencia al lado.

use alloc::vec::Vec;

/// Las palabras más corrientes, de las cortas a las largas.
static WORDS: &[u8; 122_784] = include_bytes!("../brotli/diccionario.bin");
/// De cada largo hay dos elevado a esto.
const WORD_BITS: [u8; 25] = [
    0, 0, 0, 0, 10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5,
];

/// En qué orden vienen los largos de los códigos que dicen los largos de los demás.
const ORDER: [usize; 18] = [1, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15];
/// Los bits de más de cada longitud, para lo que se escribe tal cual y para lo que se copia.
const INSERT: [u8; 24] = [
    0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 12, 14, 24,
];
const COPY: [u8; 24] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 24,
];
const BLOCK: [u8; 26] = [
    2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 7, 8, 9, 10, 11, 12, 13, 24,
];
/// Las clases de longitud de cada grupo de órdenes.
const CELLS: [(u8, u8); 11] = [
    (0, 0),
    (0, 8),
    (0, 0),
    (0, 8),
    (8, 0),
    (8, 8),
    (0, 16),
    (16, 0),
    (8, 16),
    (16, 8),
    (16, 16),
];
/// Las distancias que se dicen a partir de las últimas: cuál de ellas, y cuánto se le suma.
const NEAR: [(usize, i32); 16] = [
    (0, 0),
    (1, 0),
    (2, 0),
    (3, 0),
    (0, -1),
    (0, 1),
    (0, -2),
    (0, 2),
    (0, -3),
    (0, 3),
    (1, -1),
    (1, 1),
    (1, -2),
    (1, 2),
    (1, -3),
    (1, 3),
];

/// Qué clase de letra es, para lo que venga detrás en un texto.
#[rustfmt::skip]
const KINDS: [u8; 128] = [
     0,  0,  0,  0,  0,  0,  0,  0,  0,  4,  4,  0,  0,  4,  0,  0,
     0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,
     8, 12, 16, 12, 12, 20, 12, 16, 24, 28, 12, 12, 32, 12, 36, 12,
    44, 44, 44, 44, 44, 44, 44, 44, 44, 44, 32, 32, 24, 40, 28, 12,
    12, 48, 52, 52, 52, 48, 52, 52, 52, 48, 52, 52, 52, 52, 52, 48,
    52, 52, 52, 52, 52, 48, 52, 52, 52, 52, 52, 24, 12, 28, 12, 12,
    12, 56, 60, 60, 60, 56, 60, 60, 60, 56, 60, 60, 60, 60, 60, 56,
    60, 60, 60, 60, 60, 56, 60, 60, 60, 60, 60, 24, 12, 28, 12,  0,
];

/// Cómo se cambia una palabra: lo que se pone delante, el cambio, y lo que se pone detrás.
/// Los cambios son: hasta 9, quitar tantas del final; 10, la primera mayúscula; 11, todas, y
/// desde 12, quitar del principio.
#[rustfmt::skip]
const CHANGES: [(&[u8], u8, &[u8]); 121] = [
    (b"", 0, b""),
    (b"", 0, b" "),
    (b" ", 0, b" "),
    (b"", 12, b""),
    (b"", 10, b" "),
    (b"", 0, b" the "),
    (b" ", 0, b""),
    (b"s ", 0, b" "),
    (b"", 0, b" of "),
    (b"", 10, b""),
    (b"", 0, b" and "),
    (b"", 13, b""),
    (b"", 1, b""),
    (b", ", 0, b" "),
    (b"", 0, b", "),
    (b" ", 10, b" "),
    (b"", 0, b" in "),
    (b"", 0, b" to "),
    (b"e ", 0, b" "),
    (b"", 0, b"\""),
    (b"", 0, b"."),
    (b"", 0, b"\">"),
    (b"", 0, b"\n"),
    (b"", 3, b""),
    (b"", 0, b"]"),
    (b"", 0, b" for "),
    (b"", 14, b""),
    (b"", 2, b""),
    (b"", 0, b" a "),
    (b"", 0, b" that "),
    (b" ", 10, b""),
    (b"", 0, b". "),
    (b".", 0, b""),
    (b" ", 0, b", "),
    (b"", 15, b""),
    (b"", 0, b" with "),
    (b"", 0, b"'"),
    (b"", 0, b" from "),
    (b"", 0, b" by "),
    (b"", 16, b""),
    (b"", 17, b""),
    (b" the ", 0, b""),
    (b"", 4, b""),
    (b"", 0, b". The "),
    (b"", 11, b""),
    (b"", 0, b" on "),
    (b"", 0, b" as "),
    (b"", 0, b" is "),
    (b"", 7, b""),
    (b"", 1, b"ing "),
    (b"", 0, b"\n\t"),
    (b"", 0, b":"),
    (b" ", 0, b". "),
    (b"", 0, b"ed "),
    (b"", 20, b""),
    (b"", 18, b""),
    (b"", 6, b""),
    (b"", 0, b"("),
    (b"", 10, b", "),
    (b"", 8, b""),
    (b"", 0, b" at "),
    (b"", 0, b"ly "),
    (b" the ", 0, b" of "),
    (b"", 5, b""),
    (b"", 9, b""),
    (b" ", 10, b", "),
    (b"", 10, b"\""),
    (b".", 0, b"("),
    (b"", 11, b" "),
    (b"", 10, b"\">"),
    (b"", 0, b"=\""),
    (b" ", 0, b"."),
    (b".com/", 0, b""),
    (b" the ", 0, b" of the "),
    (b"", 10, b"'"),
    (b"", 0, b". This "),
    (b"", 0, b","),
    (b".", 0, b" "),
    (b"", 10, b"("),
    (b"", 10, b"."),
    (b"", 0, b" not "),
    (b" ", 0, b"=\""),
    (b"", 0, b"er "),
    (b" ", 11, b" "),
    (b"", 0, b"al "),
    (b" ", 11, b""),
    (b"", 0, b"='"),
    (b"", 11, b"\""),
    (b"", 10, b". "),
    (b" ", 0, b"("),
    (b"", 0, b"ful "),
    (b" ", 10, b". "),
    (b"", 0, b"ive "),
    (b"", 0, b"less "),
    (b"", 11, b"'"),
    (b"", 0, b"est "),
    (b" ", 10, b"."),
    (b"", 11, b"\">"),
    (b" ", 0, b"='"),
    (b"", 10, b","),
    (b"", 0, b"ize "),
    (b"", 11, b"."),
    (b"\xC2\xA0", 0, b""),
    (b" ", 0, b","),
    (b"", 10, b"=\""),
    (b"", 11, b"=\""),
    (b"", 0, b"ous "),
    (b"", 11, b", "),
    (b"", 10, b"='"),
    (b" ", 10, b","),
    (b" ", 11, b"=\""),
    (b" ", 11, b", "),
    (b"", 11, b","),
    (b"", 11, b"("),
    (b"", 11, b". "),
    (b" ", 11, b"."),
    (b"", 11, b"='"),
    (b" ", 11, b". "),
    (b" ", 10, b"=\""),
    (b" ", 11, b"='"),
    (b" ", 10, b"='"),
];

struct Bits<'a> {
    data: &'a [u8],
    /// Los que ya se han leído y no se han usado.
    held: u64,
    count: u32,
}

impl Bits<'_> {
    fn take(&mut self, count: u32) -> Option<u32> {
        while self.count < count {
            let (first, rest) = self.data.split_first()?;
            self.held |= (*first as u64) << self.count;
            self.count += 8;
            self.data = rest;
        }
        let value = self.held & ((1 << count) - 1);
        self.held >>= count;
        self.count -= count;
        Some(value as u32)
    }

    fn is_set(&mut self) -> Option<bool> {
        Some(self.take(1)? == 1)
    }

    /// Salta hasta el siguiente byte. Lo saltado tiene que ser cero.
    fn align(&mut self) -> Option<()> {
        (self.take(self.count % 8)? == 0).then_some(())
    }

    /// Un número de 1 a 256.
    fn small(&mut self) -> Option<usize> {
        if !self.is_set()? {
            return Some(1);
        }
        let bits = self.take(3)?;
        Some((1 << bits) + 1 + self.take(bits)? as usize)
    }
}

/// Un código: cuántos hay de cada largo, y sus símbolos por orden.
#[derive(Default)]
struct Code {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Code {
    fn new(lengths: &[u8]) -> Self {
        let mut code = Self::default();
        for length in 1..16 {
            let own = lengths
                .iter()
                .enumerate()
                .filter(|(_, own)| **own == length);
            let before = code.symbols.len();
            code.symbols.extend(own.map(|(symbol, _)| symbol as u16));
            code.counts[length as usize] = (code.symbols.len() - before) as u16;
        }
        code
    }

    /// El siguiente símbolo. Si solo hay uno no ocupa nada.
    fn next(&self, bits: &mut Bits) -> Option<usize> {
        if let [only] = self.symbols[..] {
            return Some(only as usize);
        }
        let (mut value, mut first, mut start) = (0, 0, 0);
        for count in &self.counts[1..] {
            let count = *count as usize;
            value |= bits.take(1)? as usize;
            if value < first + count {
                return Some(self.symbols[start + value - first] as usize);
            }
            start += count;
            first = (first + count) << 1;
            value <<= 1;
        }
        None
    }

    fn read(bits: &mut Bits, size: usize) -> Option<Self> {
        let skipped = bits.take(2)? as usize;
        if skipped == 1 {
            return Self::read_simple(bits, size);
        }
        let mut own = [0; 18];
        let mut room = 32;
        for symbol in &ORDER[skipped..] {
            if room <= 0 {
                break;
            }
            let length = match bits.take(2)? {
                0 => 0,
                1 => 4,
                2 => 3,
                _ if !bits.is_set()? => 2,
                _ if !bits.is_set()? => 1,
                _ => 5,
            };
            own[*symbol] = length;
            if length > 0 {
                room -= 32 >> length;
            }
        }
        let own = Self::new(&own);
        if room != 0 && own.symbols.len() != 1 {
            return None;
        }
        const FULL: i32 = 1 << 15;
        let mut lengths = Vec::with_capacity(size);
        let (mut room, mut last) = (FULL, 8);
        // El largo que se está repitiendo, y cuántas veces lleva.
        let mut repeated = (0, 0);
        while lengths.len() < size && room > 0 {
            let symbol = own.next(bits)? as u8;
            if symbol < 16 {
                repeated.1 = 0;
                lengths.push(symbol);
                if symbol > 0 {
                    last = symbol;
                    room -= FULL >> symbol;
                }
                continue;
            }
            let (length, extra) = if symbol == 16 { (last, 2) } else { (0, 3) };
            if repeated.0 != length {
                repeated = (length, 0);
            }
            // Varias seguidas se multiplican.
            let before = repeated.1;
            if before > 0 {
                repeated.1 = (before - 2) << extra;
            }
            repeated.1 += bits.take(extra)? as usize + 3;
            let more = repeated.1 - before;
            if lengths.len() + more > size {
                return None;
            }
            lengths.resize(lengths.len() + more, length);
            if length > 0 {
                room -= (more as i32) << (15 - length);
            }
        }
        (room == 0).then(|| Self::new(&lengths))
    }

    /// Con cuatro símbolos como mucho.
    fn read_simple(bits: &mut Bits, size: usize) -> Option<Self> {
        let count = bits.take(2)? as usize + 1;
        let width = (size - 1).checked_ilog2().map_or(0, |power| power + 1);
        let mut symbols = Vec::new();
        for _ in 0..count {
            let symbol = bits.take(width)? as u16;
            if symbol as usize >= size || symbols.contains(&symbol) {
                return None;
            }
            symbols.push(symbol);
        }
        let mut counts = [0; 16];
        // Los del mismo largo van por orden.
        match count {
            1 => counts[1] = 1,
            2 => counts[1] = 2,
            3 => counts[1..3].copy_from_slice(&[1, 2]),
            _ if bits.is_set()? => counts[1..4].copy_from_slice(&[1, 1, 2]),
            _ => counts[2] = 4,
        }
        let mut start = 0;
        for count in counts {
            let end = start + count as usize;
            symbols[start..end].sort_unstable();
            start = end;
        }
        Some(Self { counts, symbols })
    }
}

/// Lo que vale una clase de longitud: donde acaba la anterior, y sus bits de más.
fn length(bits: &mut Bits, extras: &[u8], first: usize, kind: usize) -> Option<usize> {
    let before = extras[..kind].iter().map(|extra| 1 << extra).sum::<usize>();
    Some(first + before + bits.take(extras[kind] as u32)? as usize)
}

/// Cada parte de los datos se reparte en bloques de varios tipos, que van cambiando.
struct Blocks {
    count: usize,
    codes: Option<(Code, Code)>,
    kind: usize,
    previous: usize,
    left: usize,
}

impl Blocks {
    fn read(bits: &mut Bits) -> Option<Self> {
        let count = bits.small()?;
        let mut left = 1 << 24;
        let mut codes = None;
        if count > 1 {
            let kinds = Code::read(bits, count + 2)?;
            let lengths = Code::read(bits, BLOCK.len())?;
            let kind = lengths.next(bits)?;
            left = length(bits, &BLOCK, 1, kind)?;
            codes = Some((kinds, lengths));
        }
        Some(Self {
            count,
            codes,
            kind: 0,
            previous: 1,
            left,
        })
    }

    /// El tipo del siguiente.
    fn next(&mut self, bits: &mut Bits) -> Option<usize> {
        if self.left == 0 {
            let (kinds, lengths) = self.codes.as_ref()?;
            let next = match kinds.next(bits)? {
                0 => self.previous,
                1 => (self.kind + 1) % self.count,
                other => other - 2,
            };
            self.previous = core::mem::replace(&mut self.kind, next);
            let kind = lengths.next(bits)?;
            self.left = length(bits, &BLOCK, 1, kind)?;
        }
        self.left -= 1;
        Some(self.kind)
    }
}

/// Qué código toca en cada situación, y cuántos códigos hay.
fn contexts(bits: &mut Bits, size: usize) -> Option<(Vec<u8>, usize)> {
    let count = bits.small()?;
    if count == 1 {
        return Some((alloc::vec![0; size], 1));
    }
    let most = if bits.is_set()? {
        bits.take(4)? as usize + 1
    } else {
        0
    };
    let code = Code::read(bits, count + most)?;
    let mut map = Vec::with_capacity(size);
    while map.len() < size {
        match code.next(bits)? {
            0 => map.push(0),
            // Un montón de ceros.
            zeros if zeros <= most => {
                let zeros = (1 << zeros) + bits.take(zeros as u32)? as usize;
                if map.len() + zeros > size {
                    return None;
                }
                map.resize(map.len() + zeros, 0);
            }
            other => map.push((other - most) as u8),
        }
    }
    if bits.is_set()? {
        // Cada número dice cuántos hace que salió el que toca.
        let mut recent: [u8; 256] = core::array::from_fn(|at| at as u8);
        for own in &mut map {
            let at = *own as usize;
            *own = recent[at];
            recent[..=at].rotate_right(1);
        }
    }
    Some((map, count))
}

fn codes(bits: &mut Bits, count: usize, size: usize) -> Option<Vec<Code>> {
    (0..count).map(|_| Code::read(bits, size)).collect()
}

/// Lo que se sabe de una letra por las dos anteriores.
fn situation(mode: u32, last: u8, before: u8) -> usize {
    let size = |byte: u8| match byte {
        0 => 0,
        1..16 => 1,
        16..64 => 2,
        64..128 => 3,
        128..192 => 4,
        192..240 => 5,
        240..255 => 6,
        255 => 7,
    };
    let kind = |byte: u8| match byte {
        b'0'..=b'9' | b'A'..=b'Z' | 224.. => 2,
        b'a'..=b'z' => 3,
        b'!'..127 => 1,
        _ => 0,
    };
    (match mode {
        0 => last & 0x3F,
        1 => last >> 2,
        2 => match last {
            0..128 => KINDS[last as usize] | kind(before),
            _ => (last & 1) | ((last >= 192) as u8 * 2) | kind(before),
        },
        _ => size(last) << 3 | size(before),
    }) as usize
}

/// Pone en mayúscula una letra de UTF-8, a la manera de la norma, y dice lo que ocupa.
fn raise(word: &mut [u8]) -> usize {
    match word[0] {
        first @ 0..192 => {
            if first.is_ascii_lowercase() {
                word[0] ^= 32;
            }
            1
        }
        192..224 => {
            if let Some(second) = word.get_mut(1) {
                *second ^= 32;
            }
            2
        }
        _ => {
            if let Some(third) = word.get_mut(2) {
                *third ^= 5;
            }
            3
        }
    }
}

/// Añade una palabra del diccionario, cambiada.
fn add_word(target: &mut Vec<u8>, size: usize, number: usize) -> Option<()> {
    let power = *WORD_BITS.get(size).filter(|power| **power > 0)?;
    let (before, change, after) = *CHANGES.get(number >> power)?;
    let lengths = WORD_BITS[..size].iter().enumerate();
    let start = lengths.map(|(size, power)| if *power > 0 { size << power } else { 0 });
    let start = start.sum::<usize>() + size * (number & ((1 << power) - 1));
    let word = &WORDS[start..start + size];
    target.extend(before);
    let at = target.len();
    match change {
        0..=9 => target.extend(&word[..size.saturating_sub(change as usize)]),
        10 | 11 => target.extend(word),
        _ => target.extend(word.get(change as usize - 11..).unwrap_or(&[])),
    }
    if change == 10 || change == 11 {
        let mut rest = &mut target[at..];
        while !rest.is_empty() {
            let own = raise(rest).min(rest.len());
            rest = &mut rest[own..];
            if change == 10 {
                break;
            }
        }
    }
    target.extend(after);
    Some(())
}

/// Lo que va comprimido, que no puede pasar de `most`.
pub fn unpack(data: &[u8], most: usize) -> Option<Vec<u8>> {
    let mut bits = Bits {
        data,
        held: 0,
        count: 0,
    };
    let window = match bits.is_set()? {
        false => 16,
        true => match bits.take(3)? {
            0 => match bits.take(3)? {
                0 => 17,
                1 => return None,
                more => 8 + more,
            },
            more => 17 + more,
        },
    };
    let mut state = State {
        target: Vec::new(),
        most,
        window: (1 << window) - 16,
        distances: [4, 11, 15, 16],
    };
    loop {
        let is_last = bits.is_set()?;
        if is_last && bits.is_set()? {
            break;
        }
        let parts = bits.take(2)?;
        if parts == 3 {
            // Un hueco, sin nada que descomprimir.
            if is_last || bits.is_set()? {
                return None;
            }
            let bytes = bits.take(2)?;
            let skipped = if bytes > 0 {
                bits.take(bytes * 8)? + 1
            } else {
                0
            };
            bits.align()?;
            for _ in 0..skipped {
                bits.take(8)?;
            }
            continue;
        }
        let length = bits.take(16 + parts * 4)? as usize + 1;
        if state.target.len() + length > most {
            return None;
        }
        if !is_last && bits.is_set()? {
            bits.align()?;
            for _ in 0..length {
                state.target.push(bits.take(8)? as u8);
            }
            continue;
        }
        state.part(&mut bits, length)?;
        if is_last {
            break;
        }
    }
    bits.align()?;
    Some(state.target)
}

struct State {
    target: Vec<u8>,
    most: usize,
    /// Hasta dónde se puede copiar de lo anterior.
    window: usize,
    /// Las últimas, primero la más reciente.
    distances: [usize; 4],
}

impl State {
    fn part(&mut self, bits: &mut Bits, length_of: usize) -> Option<()> {
        let end = self.target.len() + length_of;
        let mut letters = Blocks::read(bits)?;
        let mut orders = Blocks::read(bits)?;
        let mut jumps = Blocks::read(bits)?;
        let postfix = bits.take(2)?;
        let direct = (bits.take(4)? as usize) << postfix;
        let modes = (0..letters.count).map(|_| bits.take(2));
        let modes = modes.collect::<Option<Vec<_>>>()?;
        let (letter_map, count) = contexts(bits, letters.count * 64)?;
        let (jump_map, jump_count) = contexts(bits, jumps.count * 4)?;
        let letter_codes = codes(bits, count, 256)?;
        let order_codes = codes(bits, orders.count, 704)?;
        let jump_codes = codes(bits, jump_count, 16 + direct + (48 << postfix))?;
        while self.target.len() < end {
            let kind = orders.next(bits)?;
            let order = order_codes[kind].next(bits)?;
            let (insert, copy) = CELLS[order >> 6];
            let insert = length(bits, &INSERT, 0, insert as usize + (order >> 3 & 7))?;
            let copy = length(bits, &COPY, 2, copy as usize + (order & 7))?;
            if self.target.len() + insert > end {
                return None;
            }
            for _ in 0..insert {
                let kind = letters.next(bits)?;
                let mut recent = self.target.iter().rev().copied();
                let (last, before) = (recent.next().unwrap_or(0), recent.next().unwrap_or(0));
                let at = situation(modes[kind], last, before);
                let code = letter_map[kind * 64 + at] as usize;
                let letter = letter_codes.get(code)?.next(bits)?;
                self.target.push(letter as u8);
            }
            if self.target.len() == end {
                break;
            }
            // Las primeras órdenes repiten la última distancia.
            let jump = match order {
                0..128 => 0,
                _ => {
                    let kind = jumps.next(bits)?;
                    let code = jump_map[kind * 4 + (copy - 2).min(3)] as usize;
                    jump_codes.get(code)?.next(bits)?
                }
            };
            let distance = if jump < 16 {
                let (which, more) = NEAR[jump];
                let distance = self.distances[which] as i64 + more as i64;
                usize::try_from(distance)
                    .ok()
                    .filter(|distance| *distance > 0)?
            } else if jump < 16 + direct {
                jump - 15
            } else {
                let far = jump - 16 - direct;
                let high = far >> postfix;
                let extra = 1 + (high >> 1) as u32;
                let start = ((2 + (high & 1)) << extra) - 4;
                let own = start + bits.take(extra)? as usize;
                (own << postfix) + (far & ((1 << postfix) - 1)) + direct + 1
            };
            let done = self.target.len();
            let farthest = self.window.min(done);
            if distance > farthest {
                add_word(&mut self.target, copy, distance - farthest - 1)?;
                if self.target.len() > end || self.target.len() > self.most {
                    return None;
                }
                continue;
            }
            if jump != 0 {
                self.distances.rotate_right(1);
                self.distances[0] = distance;
            }
            if done + copy > end {
                return None;
            }
            // Puede copiar lo que va escribiendo.
            for at in done - distance..done - distance + copy {
                self.target.push(self.target[at]);
            }
        }
        Some(())
    }
}
