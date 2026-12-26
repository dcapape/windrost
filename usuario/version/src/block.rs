//! El recurso de versión por dentro (`VS_VERSIONINFO`): un árbol de bloques, cada uno
//! con su nombre, su valor y los que lleva dentro.

/// La cabecera de cada bloque: cuánto ocupa, cuánto su valor y si es texto.
const HEADER: usize = 6;
/// Hasta aquí llega el número de versión, que es lo primero.
pub const MINIMUM: usize = 92;

/// Un valor dentro del recurso.
pub struct Found {
    /// Dónde empieza, en bytes.
    pub at: usize,
    /// En caracteres, con su nulo, si es texto. Si no, en bytes.
    pub length: usize,
    pub is_text: bool,
}

struct Block<'a> {
    name: &'a [u8],
    value: Found,
    /// Dónde empiezan los de dentro, y dónde acaba.
    children: usize,
    end: usize,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// Lee el bloque que empieza en `at`. `limit` es donde acaba el que lo contiene.
fn read(data: &[u8], at: usize, limit: usize) -> Option<Block<'_>> {
    let data = data.get(..limit)?;
    let end = (at + u16_at(data, at)? as usize).min(limit);
    let length = u16_at(data, at + 2)? as usize;
    let is_text = u16_at(data, at + 4)? == 1;
    let start = at + HEADER;
    let (units, _) = data.get(start..end)?.as_chunks::<2>();
    let name_end = start + 2 * units.iter().position(|unit| *unit == [0, 0])?;
    let name = &data[start..name_end];
    let value_at = (name_end + 2).next_multiple_of(4);
    let unit = if is_text { 2 } else { 1 };
    // Hay programas que cuentan el texto en bytes, y se saldría.
    let length = length.min(end.saturating_sub(value_at) / unit);
    if length == 0 {
        // Como en Windows: el valor es un texto vacío, el nulo del nombre.
        let value = Found {
            at: name_end,
            length,
            is_text,
        };
        return Some(Block {
            name,
            value,
            children: value_at,
            end,
        });
    }
    Some(Block {
        name,
        value: Found {
            at: value_at,
            length,
            is_text,
        },
        children: (value_at + length * unit).next_multiple_of(4),
        end,
    })
}

fn same_name(name: &[u8], wanted: &[u16]) -> bool {
    let upper = |unit: u16| match unit {
        0x61..=0x7A => unit - 0x20,
        _ => unit,
    };
    let units = name
        .as_chunks()
        .0
        .iter()
        .map(|&unit| u16::from_le_bytes(unit));
    units.map(upper).eq(wanted.iter().map(|&unit| upper(unit)))
}

/// Busca por su ruta, como `\StringFileInfo\040904B0\ProductName`. La vacía es el propio
/// recurso, que tiene por valor el número de versión.
pub fn find(data: &[u8], path: &[u16]) -> Option<Found> {
    let mut block = read(data, 0, data.len())?;
    let names = path.split(|&c| c == b'\\' as u16);
    for name in names.filter(|name| !name.is_empty()) {
        let mut at = block.children;
        block = loop {
            let child = read(data, at, block.end)?;
            if same_name(child.name, name) {
                break child;
            }
            // Un bloque ocupa al menos su cabecera: siempre se avanza.
            at = child.end.next_multiple_of(4);
        };
    }
    Some(block.value)
}
