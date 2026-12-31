//! The bytecode of Direct3D 10, 11 and, with the model 5.1, 12: the program and the container it goes
//! in.
//!
//! The container and the chunks come from `d3dcompiler/container.rs`, `chunks.rs` and `sm4.rs` of
//! WIE, changed: resource descriptions have the records Direct3D expects, declarations say what a
//! driver needs, and the container is signed. The format is documented in `d3d10tokenizedprogramformat.hpp`
//! and `d3d11tokenizedprogramformat.hpp`, from the Windows SDK, and what 5.1 changes, in
//! <https://learn.microsoft.com/windows/win32/direct3dhlsl/bytecode-changes-in-sm5-1>.

use super::ast::*;
use super::code::*;
use super::layout::{self, Block, Packing, Resource};
use super::signature::system;
use super::{Problem, Result, Stage};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub fn emit(program: &Program, flags: u32) -> Result<Vec<u8>> {
    let words = Writer::new(program).program()?;
    let is_new = program.target.major >= 5;
    let mut bytes = Vec::with_capacity(words.len() * 4);
    words
        .iter()
        .for_each(|word| bytes.extend(word.to_le_bytes()));
    let has_streams = is_new && program.target.stage == Stage::Geometry;
    let mut chunks = Vec::from([
        (*b"RDEF", resources(program, flags)),
        (*b"ISGN", signature(&program.inputs, false, false)),
        (
            if has_streams { *b"OSG5" } else { *b"OSGN" },
            signature(&program.outputs, true, has_streams),
        ),
        (if is_new { *b"SHEX" } else { *b"SHDR" }, bytes),
    ]);
    let needs = needs(program);
    if needs != 0 {
        chunks.push((*b"SFI0", needs.to_le_bytes().to_vec()));
    }
    chunks.push((*b"STAT", statistics(program)));
    if let Some(root) = &program.root {
        chunks.push((*b"RTS0", root.bytes()));
    }
    let list: Vec<([u8; 4], &[u8])> = chunks.iter().map(|(tag, data)| (*tag, &data[..])).collect();
    Ok(container(&list))
}

/// `SFI0`: what not all cards can do.
fn needs(program: &Program) -> u64 {
    const STENCIL: u64 = 0x200;
    const ORDERED: u64 = 0x1000;
    let is_stencil = |one: &Element| one.special == Some(Special::Stencil);
    let is_ordered = |one: &Resource| one.is_used() && one.object.is_ordered;
    let mut needs = 0;
    if program.outputs.iter().any(is_stencil) {
        needs |= STENCIL;
    }
    if program.resources.iter().any(is_ordered) {
        needs |= ORDERED;
    }
    needs
}

/// Puts the chunks in a container and signs it.
pub fn container(chunks: &[([u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = Vec::from(*b"DXBC");
    bytes.extend([0; 16]);
    let size: usize = chunks.iter().map(|(_, data)| 12 + data.len()).sum();
    for word in [1, (32 + size) as u32, chunks.len() as u32] {
        bytes.extend(word.to_le_bytes());
    }
    let mut at = 32 + chunks.len() * 4;
    for (_, data) in chunks {
        bytes.extend((at as u32).to_le_bytes());
        at += 8 + data.len();
    }
    for (tag, data) in chunks {
        bytes.extend(tag);
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(*data);
    }
    let signature = checksum(&bytes[20..]);
    for (slot, word) in bytes[4..20].chunks_exact_mut(4).zip(signature) {
        slot.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// The signature of a container: MD5 with its own ending. Without it, Direct3D rejects the shader.
pub fn checksum(data: &[u8]) -> [u32; 4] {
    let mut state = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut blocks = data.chunks_exact(64);
    for block in &mut blocks {
        digest(&mut state, block);
    }
    let rest = blocks.remainder();
    let bits = (data.len() as u32).wrapping_mul(8);
    let end = (bits >> 2 | 1).to_le_bytes();
    let mut block = [0; 64];
    if rest.len() >= 56 {
        block[..rest.len()].copy_from_slice(rest);
        block[rest.len()] = 0x80;
        digest(&mut state, &block);
        block = [0; 64];
    } else {
        block[4..4 + rest.len()].copy_from_slice(rest);
        block[4 + rest.len()] = 0x80;
    }
    block[..4].copy_from_slice(&bits.to_le_bytes());
    block[60..].copy_from_slice(&end);
    digest(&mut state, &block);
    state
}

/// A block of MD5 (RFC 1321).
fn digest(state: &mut [u32; 4], block: &[u8]) {
    const TURNS: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let mut words = [0u32; 16];
    for (word, bytes) in words.iter_mut().zip(block.chunks_exact(4)) {
        *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    let [mut a, mut b, mut c, mut d] = *state;
    for step in 0..64 {
        let (mixed, index) = match step / 16 {
            0 => (b & c | !b & d, step),
            1 => (d & b | !d & c, (5 * step + 1) % 16),
            2 => (b ^ c ^ d, (3 * step + 5) % 16),
            _ => (c ^ (b | !d), 7 * step % 16),
        };
        // The constants are those of the sines of the integers.
        let sine = libm::fabs(libm::sin(step as f64 + 1.0)) * 4_294_967_296.0;
        let sum = a
            .wrapping_add(mixed)
            .wrapping_add(sine as u32)
            .wrapping_add(words[index]);
        let turned = sum.rotate_left(TURNS[step / 16][step % 4]);
        (a, d, c, b) = (d, c, b, b.wrapping_add(turned));
    }
    for (slot, value) in state.iter_mut().zip([a, b, c, d]) {
        *slot = slot.wrapping_add(value);
    }
}

/// A chunk that is being written, with its texts at the end.
#[derive(Default)]
struct Chunk {
    bytes: Vec<u8>,
    texts: Vec<(usize, Vec<u8>)>,
}

impl Chunk {
    fn word(&mut self, value: u32) {
        self.bytes.extend(value.to_le_bytes());
    }

    fn half(&mut self, value: u16) {
        self.bytes.extend(value.to_le_bytes());
    }

    /// Room for the distance to a text.
    fn text(&mut self, text: &str) {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        self.texts.push((self.bytes.len(), bytes));
        self.word(0);
    }

    fn patch(&mut self, at: usize, value: u32) {
        self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn finish(mut self) -> Vec<u8> {
        let mut known: Vec<(Vec<u8>, u32)> = Vec::new();
        for (at, text) in core::mem::take(&mut self.texts) {
            let found = known
                .iter()
                .find(|(one, _)| *one == text)
                .map(|(_, place)| *place);
            let place = found.unwrap_or_else(|| {
                let place = self.bytes.len() as u32;
                self.bytes.extend(&text);
                known.push((text, place));
                place
            });
            self.patch(at, place);
        }
        while self.bytes.len() % 4 != 0 {
            self.bytes.push(0xAB);
        }
        self.bytes
    }
}

fn signature(list: &[Element], is_output: bool, has_streams: bool) -> Vec<u8> {
    // In a compute shader they do not go through any signature.
    let list: Vec<&Element> = list
        .iter()
        .filter(|one| {
            use Special::*;
            !matches!(
                one.special,
                Some(Thread | Group | ThreadInGroup | FlatThread | Instance | Coverage)
            )
        })
        .collect();
    let mut list = list;
    list.sort_by_key(|one| (one.stream, one.register.unwrap_or(!0), one.mask));
    let mut chunk = Chunk::default();
    chunk.word(list.len() as u32);
    chunk.word(8);
    for one in list {
        if has_streams {
            chunk.word(one.stream);
        }
        chunk.text(&one.name);
        chunk.word(one.index);
        chunk.word(one.system);
        chunk.word(one.component);
        chunk.word(one.register.unwrap_or(!0));
        // For those that go out, which ones are never written.
        let used = if is_output { !one.used & 15 } else { one.used };
        chunk.half(one.mask as u16 | (used as u16) << 8);
        chunk.half(0);
    }
    chunk.finish()
}

fn version(program: &Program) -> u32 {
    let stage = match program.target.stage {
        Stage::Pixel => 0xFFFF,
        Stage::Vertex => 0xFFFE,
        Stage::Geometry => 0x4753,
        Stage::Compute => 0x4353,
    };
    stage << 16 | program.target.major << 8 | program.target.minor
}

/// `D3D_SHADER_VARIABLE_TYPE`.
fn variable_type(scalar: Scalar) -> u16 {
    match scalar {
        Scalar::Bool => 1,
        Scalar::Int => 2,
        Scalar::Float => 3,
        Scalar::Uint => 19,
    }
}

/// `D3D_RESOURCE_RETURN_TYPE`.
fn return_type(element: &Type) -> u32 {
    match element.numeric().map(|numeric| numeric.scalar) {
        Some(Scalar::Int) => 3,
        Some(Scalar::Uint | Scalar::Bool) => 4,
        _ => 5,
    }
}

/// `D3D_SRV_DIMENSION`, and that of the declarations.
fn dimension(one: Dimension) -> (u32, u32) {
    match one {
        Dimension::Buffer => (1, 1),
        Dimension::One => (2, 2),
        Dimension::OneArray => (3, 7),
        Dimension::Two => (4, 3),
        Dimension::TwoArray => (5, 8),
        Dimension::TwoMany => (6, 4),
        Dimension::TwoManyArray => (7, 9),
        Dimension::Three => (8, 5),
        Dimension::Cube => (9, 6),
        Dimension::CubeArray => (10, 10),
    }
}

/// What the program binds in the registers of textures, samplers and what can be written.
enum Bound<'a> {
    Resource(&'a Resource),
    /// A `tbuffer`.
    Block(&'a Block),
}

impl Bound<'_> {
    /// Samplers, textures and what can be written, in this order.
    fn order(&self) -> (bool, bool, u32, u32) {
        match self {
            Self::Resource(one) => {
                let class = one.class();
                (class != 's', class != 't', one.space, one.register)
            }
            Self::Block(one) => (true, false, one.space, one.register),
        }
    }
}

/// Those that are used, sorted.
fn bound(program: &Program) -> Vec<Bound<'_>> {
    let resources = program.resources.iter().filter(|one| one.is_used());
    let blocks = program.blocks.iter();
    let blocks = blocks.filter(|one| one.is_used && one.is_texture);
    let all = resources
        .map(Bound::Resource)
        .chain(blocks.map(Bound::Block));
    let mut all: Vec<Bound> = all.collect();
    all.sort_by_key(Bound::order);
    all
}

/// `RDEF`: what the program has to bind, with its names, for whoever asks for them.
fn resources(program: &Program, flags: u32) -> Vec<u8> {
    let is_new = program.target.major >= 5;
    let has_ranges = program.target.has_ranges();
    let blocks: Vec<&Block> = program.blocks.iter().filter(|one| one.is_used).collect();
    let mut chunk = Chunk::default();
    let all = bound(program);
    let list = all.iter().filter_map(|one| match one {
        Bound::Resource(one) => Some(*one),
        Bound::Block(_) => None,
    });
    let list: Vec<&Resource> = list.collect();
    let structured = list
        .iter()
        .filter(|one| matches!(one.object.kind, Kind::Structured(_)));
    let structured: Vec<&&Resource> = structured.collect();
    // Each one goes with its name, its first register and how many it takes.
    let places = |one: &Resource| -> Vec<(String, u32, u32)> {
        if has_ranges {
            return Vec::from([(one.name.clone(), one.register, one.count)]);
        }
        // In Direct3D 11 those of an array are no longer together.
        if !is_new {
            return Vec::from([(one.name.clone(), one.register, one.reach())]);
        }
        let used = (0..one.count).filter(|index| one.uses(*index));
        used.map(|index| {
            let mut rest = one.count;
            let places = one.sizes.iter().map(|size| {
                rest /= size;
                alloc::format!("[{}]", index / rest % size)
            });
            let places: String = places.collect();
            (
                alloc::format!("{}{places}", one.name),
                one.register + index,
                1,
            )
        })
        .collect()
    };
    let bindings: u32 = list.iter().map(|one| places(one).len() as u32).sum();
    chunk.word((blocks.len() + structured.len()) as u32);
    chunk.word(0);
    chunk.word(bindings + blocks.len() as u32);
    chunk.word(0);
    chunk.word(version(program));
    chunk.word(flags | if has_ranges { 0x500 } else { 0x100 });
    chunk.text("windrost HLSL Shader Compiler");
    if is_new {
        chunk.word(u32::from_le_bytes(*b"RD11"));
        // The size of each record.
        let binding = if has_ranges { 40 } else { 32 };
        for size in [60, 24, binding, 40, 36, 12, 0] {
            chunk.word(size);
        }
    }
    let at = chunk.bytes.len() as u32;
    chunk.patch(12, at);
    let block = |chunk: &mut Chunk, one: &Block| {
        chunk.text(&one.name);
        let kind = one.is_texture as u32;
        let is_asked = one.asked.is_some() && !one.is_template;
        for word in [kind, 0, 0, 0, one.register, one.count, is_asked as u32] {
            chunk.word(word);
        }
        if has_ranges {
            chunk.word(one.space);
            chunk.word(one.id);
        }
    };
    for one in &all {
        let one = match one {
            Bound::Resource(one) => one,
            Bound::Block(one) => {
                block(&mut chunk, one);
                continue;
            }
        };
        let object = &one.object;
        let (kind, mut returned, mut shape, mut samples) = match object.kind {
            Kind::Sampler(_)
            | Kind::Comparison
            | Kind::Texture
            | Kind::Stream(_)
            | Kind::Constants { .. } => (3, 0, 0, 0),
            Kind::Typed(shape) => {
                let kind = if object.is_writable { 4 } else { 2 };
                (kind, return_type(&object.element), dimension(shape).0, !0)
            }
            Kind::Raw => (if object.is_writable { 8 } else { 7 }, 6, 1, 0),
            Kind::Structured(counter) => {
                let kind = match (object.is_writable, counter) {
                    (false, _) => 5,
                    (_, Counter::Append) => 9,
                    (_, Counter::Consume) => 10,
                    _ if one.has_counter => 11,
                    _ => 6,
                };
                (kind, 6, 1, layout::size(&object.element, Packing::Tight))
            }
        };
        if let Kind::Typed(shape) = object.kind
            && shape.is_many()
        {
            samples = 0;
        }
        let mut flags = 0;
        match object.kind {
            Kind::Comparison => flags |= 2,
            Kind::Typed(_) => {
                let columns = object
                    .element
                    .numeric()
                    .map_or(1, |numeric| numeric.columns);
                flags |= (columns as u32 - 1) << 2;
            }
            _ => {}
        }
        if one.asked.is_some() && !has_ranges {
            flags |= 1;
        }
        if kind == 3 {
            (returned, shape) = (0, 0);
        }
        for (name, register, count) in places(one) {
            chunk.text(&name);
            for word in [kind, returned, shape, samples, register, count, flags] {
                chunk.word(word);
            }
            if has_ranges {
                chunk.word(one.space);
                chunk.word(one.id);
            }
        }
    }
    let mut sorted: Vec<&Block> = blocks.clone();
    sorted.retain(|one| !one.is_texture);
    if has_ranges {
        sorted.sort_by_key(|one| one.id);
    }
    for one in &sorted {
        block(&mut chunk, one);
    }
    let at = chunk.bytes.len() as u32;
    chunk.patch(4, at);
    let mut firsts = Vec::new();
    for one in &blocks {
        match one.is_texture && one.is_template {
            // The one with the name is its variable.
            true => chunk.text(&alloc::format!("$${}", one.name)),
            false => chunk.text(&one.name),
        }
        chunk.word(one.members.len() as u32);
        firsts.push(chunk.bytes.len());
        for word in [0, one.size(), 0, one.is_texture as u32] {
            chunk.word(word);
        }
    }
    for one in &structured {
        // Of an array, the one that describes them all is the first one.
        let first = if has_ranges { one.sizes.len() } else { 0 };
        chunk.text(&alloc::format!("{}{}", one.name, "[0]".repeat(first)));
        chunk.word(1);
        firsts.push(chunk.bytes.len());
        for word in [0, layout::size(&one.object.element, Packing::Tight), 0, 3] {
            chunk.word(word);
        }
    }
    let mut firsts = firsts.into_iter();
    let mut patches = Vec::new();
    let mut variable = |chunk: &mut Chunk, name: &str, ty: &Type, offset, size, flags| {
        chunk.text(name);
        chunk.word(offset);
        chunk.word(size);
        chunk.word(flags);
        patches.push((chunk.bytes.len(), ty.clone()));
        chunk.word(0);
        let value = chunk.bytes.len();
        chunk.word(0);
        if is_new {
            for word in [!0, 0, !0, 0] {
                chunk.word(word);
            }
        }
        value
    };
    let mut values = Vec::new();
    for one in &blocks {
        let at = chunk.bytes.len() as u32;
        chunk.patch(firsts.next().unwrap_or(0), at);
        for member in &one.members {
            let size = layout::size(&member.ty, Packing::Registers);
            let flags = (member.is_used as u32) << 1;
            let at = variable(
                &mut chunk,
                &member.name,
                &member.ty,
                member.offset,
                size,
                flags,
            );
            if let Some(value) = &member.value {
                values.push((at, member, value));
            }
        }
    }
    for one in &structured {
        let at = chunk.bytes.len() as u32;
        chunk.patch(firsts.next().unwrap_or(0), at);
        let element = &one.object.element;
        let size = layout::size(element, Packing::Tight);
        variable(&mut chunk, "$Element", element, 0, size, 2);
    }
    for (at, member, value) in values {
        let place = chunk.bytes.len() as u32;
        chunk.patch(at, place);
        let bytes = defaults(&member.ty, value);
        chunk.bytes.extend(bytes);
    }
    let mut known: Vec<(Type, u32)> = Vec::new();
    for (at, ty) in patches {
        let place = type_record(&mut chunk, &ty, is_new, &mut known);
        chunk.patch(at, place);
    }
    chunk.finish()
}

/// The initial values of a variable, as they would be in its block.
fn defaults(ty: &Type, value: &[u32]) -> Vec<u8> {
    let mut words = vec![0u32; layout::size(ty, Packing::Registers).div_ceil(4) as usize];
    fn fill(ty: &Type, at: u32, rows: &mut core::slice::Chunks<u32>, words: &mut [u32]) {
        match ty {
            Type::Numeric(numeric) => {
                for row in 0..numeric.rows as u32 {
                    let Some(from) = rows.next() else {
                        return;
                    };
                    for column in 0..numeric.columns as u32 {
                        let byte = at + layout::number(*numeric, row, column, Packing::Registers);
                        if let Some(slot) = words.get_mut(byte as usize / 4) {
                            *slot = from[column as usize];
                        }
                    }
                }
            }
            Type::Array(inner, count) => {
                let stride = layout::stride(inner, Packing::Registers);
                (0..*count).for_each(|index| fill(inner, at + index * stride, rows, words));
            }
            Type::Struct(one) => {
                for (index, field) in one.fields.iter().enumerate() {
                    let place = layout::place(&one.fields, index, Packing::Registers);
                    fill(&field.ty, at + place, rows, words);
                }
            }
            _ => {}
        }
    }
    fill(ty, 0, &mut value.chunks(4), &mut words);
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

/// Writes the description of a type, its members first, and says where it is.
fn type_record(chunk: &mut Chunk, ty: &Type, is_new: bool, known: &mut Vec<(Type, u32)>) -> u32 {
    if let Some((_, place)) = known.iter().find(|(one, _)| one == ty) {
        return *place;
    }
    let (mut inner, mut elements) = (ty, 0);
    while let Type::Array(one, count) = inner {
        elements = elements.max(1) * count;
        inner = one;
    }
    let (class, kind, rows, columns) = match inner {
        Type::Numeric(numeric) => {
            let class = match (numeric.shape, numeric.is_row_major) {
                (Shape::Scalar, _) => 0,
                (Shape::Vector, _) => 1,
                (Shape::Matrix, true) => 2,
                (Shape::Matrix, false) => 3,
            };
            (
                class,
                variable_type(numeric.scalar),
                numeric.rows as u16,
                numeric.columns as u16,
            )
        }
        // Of a structure, as many columns as numbers it has.
        inner => (5, 0, 1, inner.count() as u16),
    };
    let mut members = Vec::new();
    if let Type::Struct(one) = inner {
        for field in &one.fields {
            members.push(type_record(chunk, &field.ty, is_new, known));
        }
    }
    let first = chunk.bytes.len() as u32;
    if let Type::Struct(one) = inner {
        for (index, (field, place)) in one.fields.iter().zip(&members).enumerate() {
            chunk.text(&field.name);
            chunk.word(*place);
            chunk.word(layout::place(&one.fields, index, Packing::Registers));
        }
    }
    let place = chunk.bytes.len() as u32;
    for half in [
        class,
        kind,
        rows,
        columns,
        elements as u16,
        members.len() as u16,
    ] {
        chunk.half(half);
    }
    chunk.word(if members.is_empty() { 0 } else { first });
    if is_new {
        (0..4).for_each(|_| chunk.word(0));
        chunk.text(&inner.name());
    }
    known.push((ty.clone(), place));
    place
}

/// `STAT`: how many instructions there are of each kind.
fn statistics(program: &Program) -> Vec<u8> {
    let count = |is: fn(Op) -> bool| program.code.iter().filter(|one| is(one.op)).count() as u32;
    let mut words = vec![0u32; if program.target.major >= 5 { 37 } else { 29 }];
    words[0] = program.code.len() as u32;
    words[1] = program.temps;
    words[3] = (program.inputs.len() + program.outputs.len()) as u32;
    words[4] = count(Op::gives_floats);
    // By the numbers of the bytecode, where they go together.
    words[5] = count(|op| matches!(op as u32, 30 | 32..=42));
    words[6] = count(|op| matches!(op as u32, 78..=85));
    words[8] = count(|op| matches!(op, Op::If | Op::Loop | Op::Switch | Op::BreakIf));
    words[10] = program.arrays.iter().sum();
    words[12] = count(|op| matches!(op, Op::Cut | Op::CutStream));
    words[13] = count(|op| matches!(op, Op::Emit | Op::EmitStream));
    words[14] = count(|op| matches!(op, Op::Sample | Op::SampleL));
    words[15] = count(|op| matches!(op, Op::Ld | Op::LdMs));
    words[16] = count(|op| matches!(op, Op::SampleC | Op::SampleCLz));
    words[17] = count(|op| op == Op::SampleB);
    words[18] = count(|op| op == Op::SampleD);
    words[19] = count(|op| op == Op::Mov);
    words[20] = count(|op| op == Op::Movc);
    if let Some(geometry) = program.geometry {
        words[23] = geometry.input as u32;
        words[24] = topology(geometry.output);
        words[25] = geometry.most;
    }
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

/// `D3D_PRIMITIVE_TOPOLOGY`.
fn topology(one: Topology) -> u32 {
    match one {
        Topology::Point => 1,
        Topology::Line => 3,
        Topology::Triangle => 5,
    }
}

/// An index of an operand: a known number and, to add to it, the lane of a register.
type Index = (u32, Option<(u32, u8)>);

/// How the lanes of an operand are said.
#[derive(Clone, Copy, PartialEq)]
enum Lanes {
    /// The operand has no lanes.
    None,
    Mask(u8),
    All,
    One,
}

struct Writer<'a> {
    program: &'a Program,
    words: Vec<u32>,
}

impl<'a> Writer<'a> {
    fn new(program: &'a Program) -> Self {
        Self {
            program,
            words: Vec::new(),
        }
    }

    /// An instruction whose length is filled in when it is known.
    fn instruction(&mut self, token: u32, write: impl FnOnce(&mut Self)) {
        let start = self.words.len();
        self.words.push(token);
        write(self);
        self.words[start] |= ((self.words.len() - start) as u32) << 24;
    }

    fn program(mut self) -> Result<Vec<u32>> {
        let target = self.program.target;
        let stage = match target.stage {
            Stage::Pixel => 0,
            Stage::Vertex => 1,
            Stage::Geometry => 2,
            Stage::Compute => 5,
        };
        self.words
            .extend([stage << 16 | target.major << 4 | target.minor, 0]);
        self.declare()?;
        for one in &self.program.code {
            self.write(one);
        }
        if self.program.code.last().is_none_or(|one| one.op != Op::Ret) {
            self.instruction(Op::Ret as u32, |_| {});
        }
        self.words[1] = self.words.len() as u32;
        Ok(self.words)
    }

    // Declarations.

    fn declare(&mut self) -> Result {
        let program = self.program;
        let target = program.target;
        let is_raw = |one: &Resource| {
            one.is_used() && matches!(one.object.kind, Kind::Raw | Kind::Structured(_))
        };
        // Optimizing is allowed. In 4.0 it was not said.
        let mut flags = if (target.major, target.minor) > (4, 0) {
            1 << 11
        } else {
            0
        };
        if program.is_early {
            flags |= 1 << 13;
        }
        if target.major == 4 && program.resources.iter().any(is_raw) {
            flags |= 1 << 14;
        }
        if flags != 0 {
            self.instruction(106 | flags, |_| {});
        }
        if !program.table.is_empty() {
            self.words
                .extend([53 | 3 << 11, program.table.len() as u32 * 4 + 2]);
            self.words.extend(program.table.iter().flatten());
        }
        let blocks = program.blocks.iter().enumerate();
        let blocks = blocks.filter(|(_, one)| one.is_used && !one.is_texture);
        let mut blocks: Vec<_> = blocks.collect();
        blocks.sort_by_key(|(_, one)| one.id);
        for (number, block) in blocks {
            let from = program.code.iter().flat_map(|one| &one.from);
            let rows = from.filter(|from| from.file == File::Block(number as u32));
            let most = rows.map(|from| from.row + 1).max().unwrap_or(1);
            let (size, kind) = match block.is_dynamic {
                true => (block.size() / 16, 1 << 11),
                false => (most, 0),
            };
            if size > 4096 {
                let message = "a constant buffer cannot be larger than 64 KB";
                return Err(Problem::new(Default::default(), "X4595", message));
            }
            self.instruction(89 | kind, |this| match target.has_ranges() {
                true => {
                    this.range(0x0020_8E46, block.id, block.register, block.count);
                    this.words.extend([size, block.space]);
                }
                false => this.words.extend([0x0020_8E46, block.register, size]),
            });
        }
        for one in bound(program) {
            let one = match one {
                Bound::Resource(one) => one,
                Bound::Block(one) => {
                    self.declare_texture(one);
                    continue;
                }
            };
            if target.has_ranges() {
                self.declare_resource(one, one.register);
                continue;
            }
            for index in (0..one.count).filter(|index| one.uses(*index)) {
                self.declare_resource(one, one.register + index);
            }
        }
        self.declare_signature();
        if target.stage == Stage::Compute {
            for (index, one) in program.shared.iter().enumerate() {
                self.instruction(160, |this| {
                    this.words
                        .extend([0x0011_F000, index as u32, one.stride, one.count]);
                });
            }
            let threads = program.threads;
            if threads.contains(&0) || threads.iter().product::<u32>() > 1024 {
                let message = "the number of threads in a group must be between 1 and 1024";
                return Err(Problem::new(Default::default(), "X3661", message));
            }
        }
        if program.temps > 0 {
            self.instruction(104, |this| this.words.push(program.temps));
        }
        for (index, rows) in program.arrays.iter().enumerate() {
            self.instruction(105, |this| this.words.extend([index as u32, *rows, 4]));
        }
        if target.stage == Stage::Compute {
            self.instruction(155, |this| this.words.extend(program.threads));
        }
        if let (Stage::Geometry, Some(geometry)) = (target.stage, program.geometry) {
            if geometry.instances > 1 {
                self.instruction(206, |this| this.words.push(geometry.instances));
            }
            self.instruction(93 | (geometry.input as u32) << 11, |_| {});
            let output = 92 | topology(geometry.output) << 11;
            let streams = program
                .outputs
                .iter()
                .map(|one| one.stream)
                .max()
                .unwrap_or(0);
            if target.major < 5 || streams == 0 {
                self.instruction(output, |_| {});
                self.outputs(0);
            } else {
                for stream in 0..=streams {
                    self.instruction(output, |_| {});
                    self.instruction(143, |this| this.words.extend([0x0011_0000, stream]));
                    self.outputs(stream);
                }
            }
            self.instruction(94, |this| this.words.push(geometry.most));
        }
        Ok(())
    }

    /// The operand of a declaration with ranges, from that of one without them: its number, its
    /// first register and its last one.
    fn range(&mut self, operand: u32, id: u32, first: u32, count: u32) {
        let last = match count {
            0 => !0,
            count => first + (count - 1),
        };
        let operand = operand & !(3 << 20) | 3 << 20;
        self.words.extend([operand, id, first, last]);
    }

    /// A `tbuffer`: a buffer where each row is of any type.
    fn declare_texture(&mut self, one: &Block) {
        const READABLE: u32 = 0x0010_7000;
        const MIXED: u32 = 0x6666;
        let has_ranges = self.program.target.has_ranges();
        let shape = dimension(Dimension::Buffer).1 << 11;
        self.instruction(88 | shape, |this| {
            match has_ranges {
                true => this.range(READABLE | 0xE46, one.id, one.register, one.count),
                false => this.words.extend([READABLE, one.register]),
            }
            this.words.push(MIXED);
            this.words.extend(has_ranges.then_some(one.space));
        });
    }

    fn declare_resource(&mut self, one: &Resource, register: u32) {
        let object = &one.object;
        // What goes after the operand, and the register space at the end.
        let has_ranges = self.program.target.has_ranges();
        let write = |this: &mut Self, operand: u32, more: Option<u32>| {
            // The lanes are also said in 5.1.
            match has_ranges {
                true => this.range(operand | 0xE46, one.id, register, one.count),
                false => this.words.extend([operand, register]),
            }
            this.words.extend(more);
            this.words.extend(has_ranges.then_some(one.space));
        };
        let coherent = (one.is_coherent as u32) << 16 | (object.is_ordered as u32) << 17;
        let (writable, readable) = (0x0011_E000, 0x0010_7000);
        match object.kind {
            Kind::Sampler(_) | Kind::Comparison => {
                let mode = ((object.kind == Kind::Comparison) as u32) << 11;
                self.instruction(90 | mode, |this| write(this, 0x0010_6000, None));
            }
            Kind::Typed(shape) => {
                let returned = return_type(&object.element) * 0x1111;
                let shape = dimension(shape).1 << 11;
                let (token, operand) = match object.is_writable {
                    true => (156 | shape | coherent, writable),
                    false => (88 | shape, readable),
                };
                self.instruction(token, |this| write(this, operand, Some(returned)));
            }
            Kind::Raw if object.is_writable => {
                self.instruction(157 | coherent, |this| write(this, writable, None));
            }
            Kind::Raw => self.instruction(161, |this| write(this, readable, None)),
            Kind::Structured(counter) => {
                let stride = layout::size(&object.element, Packing::Tight);
                let has_counter = one.has_counter && counter == Counter::None;
                let (token, operand) = match object.is_writable {
                    true => (158 | coherent | (has_counter as u32) << 23, writable),
                    false => (162, readable),
                };
                self.instruction(token, |this| write(this, operand, Some(stride)));
            }
            Kind::Stream(_) | Kind::Texture | Kind::Constants { .. } => {}
        }
    }

    fn declare_signature(&mut self) {
        let program = self.program;
        let stage = program.target.stage;
        for one in program.inputs.iter().filter(|one| one.used != 0) {
            if let Some(special) = one.special {
                let operand = special_token(special);
                let has_lanes = operand & 3 == 2;
                let mask = if has_lanes { (one.used as u32) << 4 } else { 0 };
                self.instruction(95, |this| this.words.push(operand | mask));
                continue;
            }
            let register = one.register.unwrap_or(0);
            let mask = 0x0010_1002 | (one.used as u32) << 4;
            let is_generated = matches!(
                one.system,
                system::VERTEX
                    | system::PRIMITIVE
                    | system::INSTANCE
                    | system::FRONT
                    | system::SAMPLE
            );
            let is_system = one.system != system::NONE;
            let token = match (stage, is_system, is_generated) {
                (Stage::Pixel, false, _) => 98,
                (Stage::Pixel, _, true) => 99,
                (Stage::Pixel, _, false) => 100,
                (_, false, _) => 95,
                (_, _, true) => 96,
                (_, _, false) => 97,
            };
            let mode = match stage {
                Stage::Pixel => (one.interpolation as u32) << 11,
                _ => 0,
            };
            self.instruction(token | mode, |this| {
                match (stage, program.geometry) {
                    (Stage::Geometry, Some(geometry)) => {
                        let vertices = match geometry.input {
                            Primitive::Point => 1,
                            Primitive::Line => 2,
                            Primitive::Triangle => 3,
                            Primitive::LineAdjacent => 4,
                            Primitive::TriangleAdjacent => 6,
                        };
                        this.words.extend([mask + 0x0010_0000, vertices, register]);
                    }
                    _ => this.words.extend([mask, register]),
                }
                if is_system {
                    this.words.push(one.system);
                }
            });
        }
        if stage != Stage::Geometry {
            self.outputs(0);
        }
    }

    fn outputs(&mut self, stream: u32) {
        for one in self
            .program
            .outputs
            .iter()
            .filter(|one| one.stream == stream)
        {
            if let Some(special) = one.special {
                self.instruction(101, |this| this.words.push(special_token(special)));
                continue;
            }
            let operand = 0x0010_2002 | (one.mask as u32) << 4;
            let register = one.register.unwrap_or(0);
            let is_generated = one.system == system::PRIMITIVE;
            match one.system {
                system::NONE => {
                    self.instruction(101, |this| this.words.extend([operand, register]));
                }
                name => {
                    let token = if is_generated { 102 } else { 103 };
                    self.instruction(token, |this| {
                        this.words.extend([operand, register, name]);
                    });
                }
            }
        }
    }

    // Instructions.

    fn write(&mut self, one: &Instruction) {
        let mut token = one.op as u32;
        if one.is_saturated {
            token |= 1 << 13;
        }
        match one.op {
            Op::If | Op::BreakIf | Op::Discard if one.is_nonzero => token |= 1 << 18,
            Op::ResInfo => token |= 2 << 11,
            Op::SampleInfo => token |= 1 << 11,
            Op::Sync => token |= (one.offsets[0] as u32) << 11,
            _ => {}
        }
        let has_offset = one.op != Op::Sync && one.offsets != [0; 3];
        if has_offset {
            token |= 1 << 31;
        }
        self.instruction(token, |this| {
            if has_offset {
                let [x, y, z] = one.offsets.map(|offset| offset as u32 & 0xF);
                this.words.push(1 | x << 9 | y << 13 | z << 17);
            }
            for slot in &one.to {
                let lanes = match slot.mask {
                    0 => Lanes::None,
                    mask => Lanes::Mask(mask),
                };
                let to = Operand {
                    row: slot.row,
                    dynamic: slot.dynamic,
                    is_uneven: slot.is_uneven,
                    ..Operand::new(slot.file)
                };
                this.operand(&to, lanes, 0);
            }
            for (number, from) in one.from.iter().enumerate() {
                let (lanes, mask) = this.source_lanes(one, number, from);
                this.operand(from, lanes, mask);
            }
        });
    }

    /// How each thing that is read is said, and which of its lanes matter.
    fn source_lanes(&self, one: &Instruction, number: usize, from: &Operand) -> (Lanes, u8) {
        use Op::*;
        let is_scalar = match one.op {
            If | BreakIf | Discard | Switch | Case | ResInfo if number == 0 => true,
            SampleL | SampleB | SampleC | SampleCLz | Gather4C => number == 3,
            Gather4PoC => number == 4,
            LdMs => number == 2,
            SamplePos => number == 1,
            LdStructured | StoreStructured => number < 2,
            LdRaw | StoreRaw => number == 0,
            _ => false,
        };
        let is_atomic = (AtomicAnd as u32..=ImmUMin as u32).contains(&(one.op as u32));
        if is_scalar || is_atomic && number > 0 {
            return (Lanes::One, 1);
        }
        if let File::Resource(resource) = from.file {
            let is_sampler = self.program.resources[resource as usize].class() == 's';
            let picks = matches!(one.op, Gather4 | Gather4C | Gather4Po | Gather4PoC);
            return match (is_sampler, picks) {
                (true, true) => (Lanes::One, 1),
                (true, false) => (Lanes::None, 0),
                _ => (Lanes::All, 15),
            };
        }
        if matches!(from.file, File::Stream(_)) {
            return (Lanes::None, 0);
        }
        let reads = one.reads();
        match one.op.is_lanewise() && reads.count_ones() == 1 {
            true => (Lanes::One, reads),
            false => (Lanes::All, reads),
        }
    }

    fn operand(&mut self, one: &Operand, lanes: Lanes, mask: u8) {
        if let Some(values) = one.known() {
            match lanes {
                Lanes::One => {
                    let lane = mask.trailing_zeros() as usize & 3;
                    self.words.extend([0x0000_4001, values[lane]]);
                }
                _ => {
                    self.words.push(0x0000_4002);
                    // Those that are not looked at are left at zero.
                    for (lane, value) in values.into_iter().enumerate() {
                        self.words
                            .push(if mask & 1 << lane != 0 { value } else { 0 });
                    }
                }
            }
            return;
        }
        if let File::Special(special) = one.file
            && special_token(special) & 3 == 1
        {
            self.words.push(special_token(special));
            return;
        }
        let swizzle = |lanes: [u8; 4]| {
            lanes
                .iter()
                .enumerate()
                .fold(0, |all, (lane, from)| all | (*from as u32) << (lane * 2))
        };
        let mut token = match lanes {
            Lanes::None => 0,
            Lanes::Mask(mask) => 2 | (mask as u32) << 4,
            Lanes::All => 2 | 1 << 2 | swizzle(one.lanes) << 4,
            Lanes::One => {
                let lane = mask.trailing_zeros() as usize & 3;
                2 | 2 << 2 | (one.lanes[lane] as u32) << 4
            }
        };
        let program = self.program;
        let has_ranges = program.target.has_ranges();
        // The type and its indices.
        let row: Index = (one.row, one.dynamic);
        let (kind, indices): (u32, [Option<Index>; 3]) = match one.file {
            File::Temp(register) => (0, [Some((register, None)), None, None]),
            File::Input(register) => (1, [Some((register, None)), None, None]),
            File::Vertex(register) => (1, [Some(row), Some((register, None)), None]),
            File::Output(register) => (2, [Some((register, None)), None, None]),
            File::Array(number) => (3, [Some((number, None)), Some(row), None]),
            File::Block(number) => {
                let block = &program.blocks[number as usize];
                let register = (block.register.wrapping_add(one.instance), one.chooser);
                let id = (block.id, None);
                match (block.is_texture, has_ranges) {
                    (true, true) => (7, [Some(id), Some(register), None]),
                    (true, false) => (7, [Some(register), None, None]),
                    (false, true) => (8, [Some(id), Some(register), Some(row)]),
                    (false, false) => (8, [Some(register), Some(row), None]),
                }
            }
            File::Table => (9, [Some(row), None, None]),
            File::Resource(number) => {
                let resource = &program.resources[number as usize];
                let kind = match resource.class() {
                    's' => 6,
                    't' => 7,
                    _ => 30,
                };
                // Counting from the start of the space, not from that of the range.
                let register = (resource.register.wrapping_add(one.row), one.dynamic);
                let indices = match has_ranges {
                    true => [Some((resource.id, None)), Some(register), None],
                    false => [Some(register), None, None],
                };
                (kind, indices)
            }
            File::Shared(number) => (31, [Some((number, None)), None, None]),
            File::Special(special) => (special_token(special) >> 12, [None; 3]),
            File::Stream(number) => (16, [Some((number, None)), None, None]),
            File::Null | File::Immediate(_) => (13, [None; 3]),
        };
        let indices = indices.into_iter().flatten();
        token |= kind << 12;
        token |= (indices.clone().count() as u32) << 20;
        for (number, (_, dynamic)) in indices.clone().enumerate() {
            if dynamic.is_some() {
                // A register plus a known number.
                token |= 3 << (22 + number * 3);
            }
        }
        let modifier = one.is_negative as u32 | (one.is_absolute as u32) << 1;
        let modifier = modifier << 6 | (one.is_uneven as u32) << 17;
        if modifier != 0 {
            token |= 1 << 31;
        }
        self.words.push(token);
        if modifier != 0 {
            self.words.push(1 | modifier);
        }
        for (number, dynamic) in indices {
            self.words.push(number);
            if let Some((register, lane)) = dynamic {
                self.words
                    .extend([0x0010_000A | (lane as u32) << 4, register]);
            }
        }
    }
}

/// The operand of each special register, without its lanes.
fn special_token(special: Special) -> u32 {
    match special {
        Special::Depth => 12 << 12 | 1,
        Special::DepthGreater => 38 << 12 | 1,
        Special::DepthLess => 39 << 12 | 1,
        Special::Stencil => 41 << 12 | 1,
        Special::Mask => 15 << 12 | 1,
        Special::Coverage => 35 << 12 | 1,
        Special::Primitive => 11 << 12 | 1,
        Special::Instance => 37 << 12 | 1,
        Special::Thread => 32 << 12 | 2,
        Special::Group => 33 << 12 | 2,
        Special::ThreadInGroup => 34 << 12 | 2,
        Special::FlatThread => 36 << 12 | 1,
    }
}
