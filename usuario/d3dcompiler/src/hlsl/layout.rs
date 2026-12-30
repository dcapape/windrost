//! How numbers go in memory, and what the program binds to the shader: constant blocks, textures,
//! samplers and buffers.

use super::ast::*;
use super::{Problem, Result, Target};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// The two ways of placing things.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Packing {
    /// In a `cbuffer`: registers of 16 bytes that nothing crosses.
    Registers,
    /// In a structured buffer: one after another.
    Tight,
    /// In Direct3D 9: each row in its own register.
    Rows,
}

/// Bytes it takes. Those that are left over at the end of the last register do not count.
pub fn size(ty: &Type, packing: Packing) -> u32 {
    match (ty, packing) {
        (Type::Void | Type::Object(_), _) => 0,
        (Type::Numeric(numeric), Packing::Registers) => {
            let (registers, lanes) = shape(*numeric);
            (registers - 1) * 16 + lanes * 4
        }
        (Type::Numeric(numeric), Packing::Tight) => numeric.count() as u32 * 4,
        (Type::Numeric(numeric), Packing::Rows) => shape(*numeric).0 * 16,
        (Type::Array(inner, count), _) => {
            let one = size(inner, packing);
            match count {
                0 => 0,
                count => stride(inner, packing) * (count - 1) + one,
            }
        }
        (Type::Struct(one), _) => {
            let last = one.fields.len();
            place(&one.fields, last, packing)
        }
    }
}

/// How many registers a value takes, and how many lanes of each one.
pub fn shape(numeric: Numeric) -> (u32, u32) {
    match (numeric.shape, numeric.is_row_major) {
        (Shape::Matrix, false) => (numeric.columns as u32, numeric.rows as u32),
        _ => (numeric.rows as u32, numeric.columns as u32),
    }
}

/// From one element of an array to the next one.
pub fn stride(inner: &Type, packing: Packing) -> u32 {
    let one = size(inner, packing);
    match packing {
        Packing::Registers => one.next_multiple_of(16),
        Packing::Tight | Packing::Rows => one,
    }
}

/// Where something of that type goes if it is free from `at` on.
pub fn align(at: u32, ty: &Type, packing: Packing) -> u32 {
    if packing != Packing::Registers {
        return at;
    }
    let starts_register = match ty {
        Type::Array(..) | Type::Struct(_) => true,
        Type::Numeric(numeric) => numeric.shape == Shape::Matrix && shape(*numeric).0 > 1,
        _ => false,
    };
    let size = size(ty, packing);
    match starts_register || at % 16 + size > 16 {
        true => at.next_multiple_of(16),
        false => at,
    }
}

/// Where field `index` starts; with one more than there are, where they end.
pub fn place(fields: &[Field], index: usize, packing: Packing) -> u32 {
    let mut at = 0;
    for (number, field) in fields.iter().enumerate() {
        at = align(at, &field.ty, packing);
        if number == index {
            return at;
        }
        at += size(&field.ty, packing);
    }
    at
}

/// The byte of a number inside its value.
pub fn number(numeric: Numeric, row: u32, column: u32, packing: Packing) -> u32 {
    let (register, lane) = match numeric.shape == Shape::Matrix && !numeric.is_row_major {
        true => (column, row),
        false => (row, column),
    };
    let (_, lanes) = shape(numeric);
    match packing {
        Packing::Registers | Packing::Rows => register * 16 + lane * 4,
        Packing::Tight => (register * lanes + lane) * 4,
    }
}

/// A member of a block.
#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    pub ty: Type,
    pub offset: u32,
    pub is_used: bool,
    /// What it has if the program says nothing, for whoever asks for it.
    pub value: Option<Vec<u32>>,
    /// The one asked for, in Direct3D 9.
    pub register: Option<Register>,
}

/// A `cbuffer` or a `tbuffer`, which goes among the textures.
#[derive(Clone, Debug)]
pub struct Block {
    pub name: String,
    pub is_texture: bool,
    pub members: Vec<Member>,
    pub asked: Option<u32>,
    pub register: u32,
    pub space: u32,
    /// How many: the `ConstantBuffer` can be arrays. Zero if it has no end.
    pub count: u32,
    /// `ConstantBuffer<T>` or `TextureBuffer<T>`.
    pub is_template: bool,
    /// Its number among those of its class, in the models with ranges.
    pub id: u32,
    pub is_used: bool,
    /// Read with a row that is not known until it runs.
    pub is_dynamic: bool,
}

impl Block {
    pub fn size(&self) -> u32 {
        let ends = self.members.iter();
        let ends = ends.map(|one| one.offset + size(&one.ty, Packing::Registers));
        ends.max().unwrap_or(0).next_multiple_of(16)
    }
}

/// A texture, a sampler or a buffer.
#[derive(Clone, Debug)]
pub struct Resource {
    pub name: String,
    pub object: Object,
    /// How many, for arrays. Zero if it has no end.
    pub count: u32,
    /// For arrays, how many in each dimension.
    pub sizes: Vec<u32>,
    pub asked: Option<Register>,
    pub register: u32,
    pub space: u32,
    /// Its number among those of its class, in the models with ranges.
    pub id: u32,
    /// Which ones are used, a bit for each one.
    pub used: u128,
    pub is_coherent: bool,
    /// `IncrementCounter`, `Append` and `Consume`.
    pub has_counter: bool,
    /// In a texture made from a Direct3D 9 sampler, the sampler.
    pub sampler: Option<u32>,
}

impl Resource {
    pub fn is_used(&self) -> bool {
        self.used != 0
    }

    pub fn uses(&self, index: u32) -> bool {
        index > 127 || self.used & 1 << index != 0
    }

    /// Up to the last one that is used.
    pub fn reach(&self) -> u32 {
        128 - self.used.leading_zeros()
    }

    /// `t`, `s` or `u`.
    pub fn class(&self) -> char {
        match self.object.kind {
            Kind::Sampler(_) | Kind::Comparison => 's',
            _ if self.object.is_writable => 'u',
            _ => 't',
        }
    }
}

/// Gives a register to each thing that is used and did not ask for one: the first free one.
pub fn assign(
    blocks: &mut [Block],
    resources: &mut [Resource],
    first_writable: u32,
    target: Target,
) -> Result {
    if target.has_ranges() {
        return assign_ranges(blocks, resources);
    }
    let mut place_blocks = |is_texture: bool, taken: &mut Vec<u32>| {
        let is_there = |one: &&Block| one.is_used && one.is_texture == is_texture;
        let asked = blocks.iter().filter(is_there).filter_map(|one| one.asked);
        taken.extend(asked);
        for block in blocks.iter_mut().filter(|one| is_there(&&**one)) {
            block.register = block.asked.unwrap_or_else(|| free(taken, 1));
        }
    };
    place_blocks(false, &mut Vec::new());
    for class in ['t', 's', 'u'] {
        let mut taken = Vec::new();
        // Of an array of samplers, the ones at the end that nobody uses are free.
        let count = |one: &Resource| if class == 's' { one.reach() } else { one.count };
        let is_there =
            |one: &&Resource| one.class() == class && (one.is_used() || target.is_legacy());
        for one in resources.iter().filter(is_there) {
            if let Some(asked) = one.asked {
                taken.extend(asked.index..asked.index + count(one).max(1));
            }
        }
        if class == 'u' {
            // Pixel shaders share them with what they paint.
            taken.extend(0..first_writable);
        }
        if class == 't' {
            place_blocks(true, &mut taken);
        }
        for one in resources
            .iter_mut()
            .filter(|one| one.is_used() && one.class() == class)
        {
            one.register = match one.asked {
                Some(asked) => asked.index,
                None => free(&mut taken, count(one)),
            };
        }
    }
    Ok(())
}

fn free(taken: &mut Vec<u32>, count: u32) -> u32 {
    let fits = |first: &u32| (*first..first + count).all(|one| !taken.contains(&one));
    let first = (0..).find(fits).unwrap_or(0);
    taken.extend(first..first + count);
    first
}

/// Something to be placed, in the models with ranges.
struct Range<'a> {
    asked: Option<u32>,
    count: u32,
    register: &'a mut u32,
    space: u32,
    id: &'a mut u32,
}

/// The same for whole ranges, each one in its space, which cannot share anything. It also gives
/// them their numbers.
fn assign_ranges(blocks: &mut [Block], resources: &mut [Resource]) -> Result {
    let blocks = blocks.iter_mut().filter(|one| one.is_used);
    let (textures, blocks): (Vec<_>, Vec<_>) = blocks.partition(|one| one.is_texture);
    let range = |one| {
        let one: &mut Block = one;
        Range {
            asked: one.asked,
            count: one.count,
            register: &mut one.register,
            space: one.space,
            id: &mut one.id,
        }
    };
    place_ranges(blocks.into_iter().map(range).collect(), "cbuffer", "CB")?;
    // After the textures, and the last one first.
    let mut textures: Vec<Range> = textures.into_iter().rev().map(range).collect();
    for (class, name, letter) in [('t', "SRV", "T"), ('s', "sampler", "S"), ('u', "UAV", "U")] {
        let list = resources.iter_mut();
        let list = list.filter(|one| one.is_used() && one.class() == class);
        let list = list.map(|one| Range {
            asked: one.asked.map(|asked| asked.index),
            count: one.count,
            register: &mut one.register,
            space: one.space,
            id: &mut one.id,
        });
        let mut list: Vec<Range> = list.collect();
        if class == 't' {
            list.extend(core::mem::take(&mut textures));
        }
        place_ranges(list, name, letter)?;
    }
    Ok(())
}

fn place_ranges(mut list: Vec<Range>, name: &str, letter: &str) -> Result {
    /// One more than the last register.
    const END: u64 = 1 << 32;
    let fail = |code, message| Err(Problem::new(Default::default(), code, message));
    let end = |first: u64, count: u32| match count {
        0 => END.max(first + 1),
        count => first + count as u64,
    };
    // The space, the first one and the one after the last.
    let mut taken: Vec<(u32, u64, u64)> = Vec::new();
    // First those that asked for a place.
    for is_asked in [true, false] {
        for one in list
            .iter_mut()
            .filter(|one| one.asked.is_some() == is_asked)
        {
            let meets = |first: u64| {
                let last = end(first, one.count);
                let mut taken = taken.iter().filter(|(space, ..)| *space == one.space);
                taken.find(move |(_, from, to)| first < *to && *from < last)
            };
            let first = match one.asked {
                Some(asked) => asked as u64,
                None => {
                    // The first hole is at the start or after another one.
                    let mut first = 0;
                    while let Some((_, _, to)) = meets(first) {
                        first = *to;
                    }
                    first
                }
            };
            let last = end(first, one.count);
            if last > END {
                return fail("X4609", "Overflow of resource binding range".into());
            }
            if let Some((_, from, to)) = meets(first) {
                let (from, to) = (first.max(*from), last.min(*to) - 1);
                let message =
                    format!("{name} binding ranges overlap for range {letter}[{from}:{to}]");
                return fail("X4610", message);
            }
            taken.push((one.space, first, last));
            *one.register = first as u32;
        }
    }
    list.sort_by_key(|one| (one.space, *one.register));
    for (id, one) in list.iter_mut().enumerate() {
        *one.id = id as u32;
    }
    Ok(())
}
