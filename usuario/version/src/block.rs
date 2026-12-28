//! The version resource from the inside (`VS_VERSIONINFO`): a tree of blocks, each with its name,
//! its value and those it carries inside.

/// The header of each block: how much it takes up, how much its value does and whether it is text.
const HEADER: usize = 6;
/// The version number, which comes first, reaches up to here.
pub const MINIMUM: usize = 92;

/// A value inside the resource.
pub struct Found {
    /// Where it starts, in bytes.
    pub at: usize,
    /// In characters, with its null, if it is text. Otherwise, in bytes.
    pub length: usize,
    pub is_text: bool,
}

struct Block<'a> {
    name: &'a [u8],
    value: Found,
    /// Where the inner ones start, and where it ends.
    children: usize,
    end: usize,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// Reads the block that starts at `at`. `limit` is where the one that contains it ends.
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
    // Some programs count the text in bytes, and it would go out of bounds.
    let length = length.min(end.saturating_sub(value_at) / unit);
    if length == 0 {
        // As in Windows: the value is an empty text, the null of the name.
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

/// Searches by path, like `\StringFileInfo\040904B0\ProductName`. The empty one is the resource
/// itself, whose value is the version number.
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
            // A block takes up at least its header: it always advances.
            at = child.end.next_multiple_of(4);
        };
    }
    Some(block.value)
}
