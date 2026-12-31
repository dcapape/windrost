//! The bytecode of Direct3D 9: shader models 2 and 3.
//!
//! There are no jumps here, except in loops whose turns are not known, because [`super::lower`] has
//! already undone them, and what is missing in these models (comparing, rounding, dividing) is made with what there is. The idea of sharing
//! everything else with Direct3D 10 comes from `d3dcompiler/sm23.rs` of WIE. The format is
//! documented by Microsoft in "Direct3D Shader Codes" of the driver kit.

use super::ast::*;
use super::code::*;
use super::layout::{self, Member, Packing};
use super::{At, Problem, Result, Stage};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::vec::Vec;

/// `D3DSHADER_INSTRUCTION_OPCODE_TYPE`.
mod op {
    pub const MOV: u32 = 1;
    pub const ADD: u32 = 2;
    pub const MAD: u32 = 4;
    pub const MUL: u32 = 5;
    pub const RCP: u32 = 6;
    pub const RSQ: u32 = 7;
    pub const DP3: u32 = 8;
    pub const DP4: u32 = 9;
    pub const MIN: u32 = 10;
    pub const MAX: u32 = 11;
    pub const SLT: u32 = 12;
    pub const SGE: u32 = 13;
    pub const EXP: u32 = 14;
    pub const LOG: u32 = 15;
    pub const FRC: u32 = 19;
    pub const DCL: u32 = 31;
    pub const REP: u32 = 38;
    pub const ENDREP: u32 = 39;
    pub const BREAKC: u32 = 45;
    pub const ABS: u32 = 35;
    pub const SINCOS: u32 = 37;
    pub const MOVA: u32 = 46;
    pub const DEFI: u32 = 48;
    pub const TEXKILL: u32 = 65;
    pub const TEXLD: u32 = 66;
    pub const DEF: u32 = 81;
    pub const CMP: u32 = 88;
    pub const DP2ADD: u32 = 90;
    pub const DSX: u32 = 91;
    pub const DSY: u32 = 92;
    pub const TEXLDD: u32 = 93;
    pub const TEXLDL: u32 = 95;
}

/// `D3DSHADER_PARAM_REGISTER_TYPE`.
mod kind {
    pub const TEMP: u32 = 0;
    pub const INPUT: u32 = 1;
    pub const CONSTANT: u32 = 2;
    /// `t` when painting and `a` with vertices.
    pub const TEXTURE: u32 = 3;
    pub const POSITION: u32 = 4;
    pub const COLOR: u32 = 5;
    pub const OUTPUT: u32 = 6;
    pub const INTEGER: u32 = 7;
    pub const PAINTED: u32 = 8;
    pub const DEPTH: u32 = 9;
    pub const SAMPLER: u32 = 10;
    pub const OTHER: u32 = 17;
}

/// `D3DDECLUSAGE`, by name.
const USAGES: [&str; 14] = [
    "POSITION",
    "BLENDWEIGHT",
    "BLENDINDICES",
    "NORMAL",
    "PSIZE",
    "TEXCOORD",
    "TANGENT",
    "BINORMAL",
    "TESSFACTOR",
    "POSITIONT",
    "COLOR",
    "FOG",
    "DEPTH",
    "SAMPLE",
];

/// The registers that all the cards have.
const MOST_TEMPS: u32 = 32;

#[derive(Clone, Copy, PartialEq)]
struct Register {
    kind: u32,
    number: u32,
}

#[derive(Clone, Copy, PartialEq)]
struct Source {
    register: Register,
    lanes: [u8; 4],
    is_negative: bool,
    is_absolute: bool,
    /// A temporary one and its lane, which are added to the number.
    dynamic: Option<(u32, u8)>,
}

#[derive(Clone, Copy)]
struct Target {
    register: Register,
    mask: u8,
}

const TURNS: Register = Register {
    kind: kind::INTEGER,
    number: 0,
};

const fn temp(number: u32) -> Register {
    Register {
        kind: kind::TEMP,
        number,
    }
}

impl Source {
    fn new(register: Register) -> Self {
        Self {
            register,
            lanes: [0, 1, 2, 3],
            is_negative: false,
            is_absolute: false,
            dynamic: None,
        }
    }

    fn lane(self, lane: usize) -> Self {
        Self {
            lanes: [self.lanes[lane]; 4],
            ..self
        }
    }

    fn negate(self) -> Self {
        Self {
            is_negative: !self.is_negative,
            ..self
        }
    }
}

/// `None` where nobody looks.
type Known = [Option<u32>; 4];

struct Writer<'a> {
    program: &'a Program,
    words: Vec<u32>,
    /// The numbers that are written in the program itself.
    known: Vec<Known>,
    /// The first register for each row of the constants of the program.
    constants: BTreeMap<(u32, u32), u32>,
    first_known: u32,
    scratch: u32,
    most: u32,
}

pub fn emit(program: &Program, _flags: u32) -> Result<Vec<u8>> {
    let is_pixel = program.target.stage == Stage::Pixel;
    let target = program.target;
    let mut writer = Writer {
        program,
        words: Vec::new(),
        known: Vec::new(),
        constants: BTreeMap::new(),
        first_known: 0,
        scratch: 0,
        most: program.temps,
    };
    let members = writer.place_constants();
    for one in &program.code {
        writer.write(one)?;
    }
    let most = match (is_pixel, target.major) {
        (true, 2) => 32,
        (true, _) => 224,
        _ => 256,
    };
    if writer.first_known + writer.known.len() as u32 > most {
        return fail("X4550", "maximum constant register index exceeded");
    }
    if writer.most > MOST_TEMPS {
        return fail("X4505", "maximum temp register index exceeded");
    }
    let version = if is_pixel { 0xFFFF_0000 } else { 0xFFFE_0000 };
    let version = version | target.major << 8 | target.minor;
    let code = core::mem::take(&mut writer.words);
    writer.words.push(version);
    let table = constant_table(program, &members, version);
    writer.words.push(0xFFFE | (table.len() as u32) << 16);
    writer.words.extend(table);
    for (index, known) in writer.known.iter().enumerate() {
        let number = writer.first_known + index as u32;
        let target = Target {
            register: Register {
                kind: kind::CONSTANT,
                number,
            },
            mask: 15,
        };
        writer
            .words
            .extend([op::DEF | 5 << 24, target_token(target)]);
        writer.words.extend(known.map(|value| value.unwrap_or(0)));
    }
    if program.code.iter().any(|one| one.op == Op::Loop) {
        // The most turns that there can be.
        let target = Target {
            register: TURNS,
            mask: 15,
        };
        writer
            .words
            .extend([op::DEFI | 5 << 24, target_token(target), 255, 0, 0, 0]);
    }
    writer.declare()?;
    writer.words.extend(code);
    writer.words.push(0xFFFF);
    Ok(writer
        .words
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect())
}

fn fail<T>(code: &'static str, message: impl Into<alloc::string::String>) -> Result<T> {
    Err(Problem::new(At::default(), code, message))
}

fn target_token(one: Target) -> u32 {
    let Register { kind, number } = one.register;
    1 << 31 | (kind & 7) << 28 | (kind >> 3) << 11 | number | (one.mask as u32) << 16
}

impl Writer<'_> {
    fn is_pixel(&self) -> bool {
        self.program.target.stage == Stage::Pixel
    }

    fn major(&self) -> u32 {
        self.program.target.major
    }

    /// Shares out the registers among the constants that are used.
    fn place_constants(&mut self) -> Vec<(u32, Member)> {
        let mut members = Vec::new();
        for (block, one) in self.program.blocks.iter().enumerate() {
            for member in one.members.iter().filter(|one| one.is_used) {
                members.push((block as u32, member.clone()));
            }
        }
        let rows = |one: &Member| layout::size(&one.ty, Packing::Rows) / 16;
        let mut taken: Vec<u32> = Vec::new();
        for (_, one) in &members {
            if let Some(super::ast::Register {
                class: 'c', index, ..
            }) = one.register
            {
                taken.extend(index..index + rows(one));
            }
        }
        let mut placed = Vec::new();
        for (block, one) in members {
            let count = rows(&one);
            let first = match one.register {
                Some(super::ast::Register {
                    class: 'c', index, ..
                }) => index,
                _ => {
                    let fits =
                        |first: &u32| (*first..first + count).all(|one| !taken.contains(&one));
                    let first = (0..).find(fits).unwrap_or(0);
                    taken.extend(first..first + count);
                    first
                }
            };
            for row in 0..count {
                self.constants
                    .insert((block, one.offset / 16 + row), first + row);
            }
            placed.push((first, one));
        }
        self.first_known = taken.iter().max().map_or(0, |last| last + 1);
        placed
    }

    // Declarations.

    fn usage(&self, one: &Element) -> Result<(u32, u32)> {
        let name = one.name.to_ascii_uppercase();
        let is_output = self
            .program
            .outputs
            .iter()
            .any(|other| core::ptr::eq(one, other));
        let name = match (&name[..], self.is_pixel(), is_output) {
            ("SV_POSITION", false, _) => "POSITION",
            ("SV_TARGET", true, true) => "COLOR",
            ("SV_DEPTH", true, true) => "DEPTH",
            (name, ..) => name,
        };
        match USAGES.iter().position(|usage| *usage == name) {
            Some(usage) => Ok((usage as u32, one.index)),
            // With these models, whatever name goes in the coordinates of a texture.
            None => fail(
                "X4502",
                format!("invalid semantic '{}' for this shader model", one.name),
            ),
        }
    }

    fn input(&self, element: &Element) -> Result<Register> {
        let number = element.register.unwrap_or(0);
        if self.is_pixel() {
            let name = element.name.to_ascii_uppercase();
            if self.major() == 3 {
                let kind = kind::OTHER;
                match &name[..] {
                    "VPOS" | "SV_POSITION" => return Ok(Register { kind, number: 0 }),
                    "VFACE" => return Ok(Register { kind, number: 1 }),
                    _ => {}
                }
            } else {
                let (kind, number) = match &name[..] {
                    "TEXCOORD" => (kind::TEXTURE, element.index),
                    "COLOR" => (kind::INPUT, element.index),
                    _ => {
                        let message = format!("invalid ps_2_0 input semantic '{}'", element.name);
                        return fail("X4502", message);
                    }
                };
                return Ok(Register { kind, number });
            }
        }
        Ok(Register {
            kind: kind::INPUT,
            number,
        })
    }

    fn output(&self, element: &Element) -> Result<Register> {
        let (usage, index) = self.usage(element)?;
        let name = USAGES[usage as usize];
        let (kind, number) = match (self.is_pixel(), self.major(), name) {
            (true, _, "COLOR") => (kind::PAINTED, index),
            (true, _, "DEPTH") => (kind::DEPTH, 0),
            (false, 3, _) => (kind::OUTPUT, element.register.unwrap_or(0)),
            (false, _, "POSITION") => (kind::POSITION, 0),
            (false, _, "FOG") => (kind::POSITION, 1),
            (false, _, "PSIZE") => (kind::POSITION, 2),
            (false, _, "COLOR") => (kind::COLOR, index),
            (false, _, "TEXCOORD") => (kind::OUTPUT, index),
            _ => {
                let message = format!("invalid output semantic '{}'", element.name);
                return fail("X4502", message);
            }
        };
        Ok(Register { kind, number })
    }

    fn declare(&mut self) -> Result {
        let program = self.program;
        let mut list = Vec::new();
        for one in program.inputs.iter().filter(|one| one.used != 0) {
            let register = self.input(one)?;
            let has_usage =
                !(self.is_pixel() && (self.major() == 2 || register.kind == kind::OTHER));
            let usage = match has_usage {
                true => self.usage(one)?,
                false => (0, 0),
            };
            // What a vertex does not have is filled in, so all of it is asked for.
            let mask = match self.is_pixel() {
                // In the old ones, up to the last one used.
                true if self.major() == 2 => (2 << one.used.ilog2()) - 1,
                true => one.used,
                false => 15,
            };
            let mask = if register.number == 1 && register.kind == kind::OTHER {
                1
            } else {
                mask
            };
            list.push((usage.0 | usage.1 << 16, Target { register, mask }));
        }
        for one in program
            .resources
            .iter()
            .filter(|one| one.is_used() && one.class() == 's')
        {
            // `D3DSAMPLER_TEXTURE_TYPE`.
            let shape = match one.object.kind {
                Kind::Sampler(Some(Dimension::Cube)) => 3,
                Kind::Sampler(Some(Dimension::Three)) => 4,
                _ => 2,
            };
            for index in 0..one.count {
                let register = Register {
                    kind: kind::SAMPLER,
                    number: one.register + index,
                };
                list.push((shape << 27, Target { register, mask: 15 }));
            }
        }
        if !self.is_pixel() && self.major() == 3 {
            for one in &program.outputs {
                let usage = self.usage(one)?;
                let register = self.output(one)?;
                let mask = one.mask;
                list.push((usage.0 | usage.1 << 16, Target { register, mask }));
            }
        }
        for (usage, target) in list {
            self.words
                .extend([op::DCL | 2 << 24, 1 << 31 | usage, target_token(target)]);
        }
        Ok(())
    }

    // Operands.

    fn scratch(&mut self) -> Register {
        self.scratch += 1;
        self.most = self.most.max(self.program.temps + self.scratch);
        temp(self.program.temps + self.scratch - 1)
    }

    /// A register that already has these numbers, or a new one.
    fn known(&mut self, values: [u32; 4], reads: u8) -> Source {
        let mut wanted: Vec<u32> = Vec::new();
        for lane in (0..4).filter(|lane| reads & 1 << lane != 0) {
            if !wanted.contains(&values[lane]) {
                wanted.push(values[lane]);
            }
        }
        let fits = |known: &Known| {
            let missing = wanted
                .iter()
                .filter(|value| !known.contains(&Some(**value)))
                .count();
            missing <= known.iter().filter(|slot| slot.is_none()).count()
        };
        let index = self.known.iter().position(fits).unwrap_or_else(|| {
            self.known.push([None; 4]);
            self.known.len() - 1
        });
        let known = &mut self.known[index];
        for value in wanted {
            if !known.contains(&Some(value))
                && let Some(slot) = known.iter_mut().find(|slot| slot.is_none())
            {
                *slot = Some(value);
            }
        }
        let place = |value: u32| {
            known
                .iter()
                .position(|slot| *slot == Some(value))
                .unwrap_or(0) as u8
        };
        let first = values[reads.trailing_zeros() as usize & 3];
        let lanes = core::array::from_fn(|lane| {
            place(if reads & 1 << lane != 0 {
                values[lane]
            } else {
                first
            })
        });
        let register = Register {
            kind: kind::CONSTANT,
            number: self.first_known + index as u32,
        };
        Source {
            lanes,
            ..Source::new(register)
        }
    }

    fn float(&mut self, value: f32) -> Source {
        self.known([value.to_bits(); 4], 1)
    }

    fn source(&mut self, one: &Operand, reads: u8) -> Result<Source> {
        if let Some(values) = one.known() {
            return Ok(self.known(values, reads));
        }
        let register = match one.file {
            File::Temp(number) => temp(number),
            File::Input(number) => {
                let found = self
                    .program
                    .inputs
                    .iter()
                    .find(|one| one.register == Some(number));
                match found {
                    Some(element) => self.input(element)?,
                    None => return fail("X3000", "an input is missing"),
                }
            }
            File::Block(block) => Register {
                kind: kind::CONSTANT,
                number: self.constants.get(&(block, one.row)).copied().unwrap_or(0),
            },
            File::Resource(number) => Register {
                kind: kind::SAMPLER,
                number: self.program.resources[number as usize].register + one.row,
            },
            _ => return fail("X3000", "this is not supported before shader model 4"),
        };
        Ok(Source {
            register,
            lanes: one.lanes,
            is_negative: one.is_negative,
            is_absolute: one.is_absolute,
            dynamic: one.dynamic,
        })
    }

    /// Leaves an operand as the instruction can take it.
    fn legalize(&mut self, code: u32, list: &mut [Source], mask: u8) {
        let is_old_pixel = self.is_pixel() && self.major() == 2;
        let is_shared =
            |one: &Register| matches!(one.kind, kind::CONSTANT | kind::INPUT | kind::TEXTURE);
        // Of each kind, the one that is repeated the most stays.
        let mut ports: Vec<Register> = Vec::new();
        let mut order: Vec<Register> = list.iter().map(|one| one.register).collect();
        let copy = order.clone();
        let count = |one: &Register| copy.iter().filter(|other| *other == one).count();
        order.sort_by_key(|one| 4 - count(one).min(4));
        for one in order.iter().filter(|one| is_shared(one)) {
            if !ports.iter().any(|port| port.kind == one.kind) {
                ports.push(*one);
            }
        }
        // The instructions of a single number have to say its lane.
        let copied = |register, from: &Source| {
            let new = Source::new(register);
            match from.lanes.iter().all(|lane| *lane == from.lanes[0]) {
                true => new.lane(0),
                false => new,
            }
        };
        // Copying a lane that nobody has written is an error, so only those that are looked at.
        let reads = match code {
            op::DP3 => 0b111,
            op::DP4 => 0b1111,
            op::DP2ADD => 0b11,
            op::TEXLD | op::TEXLDL | op::TEXLDD => 0b1111,
            _ => mask,
        };
        let copy_mask = |from: &Source| match copied(temp(0), from).lanes == [0; 4] {
            true => 15,
            false => reads,
        };
        for one in list.iter_mut() {
            if one.register.kind == kind::SAMPLER {
                continue;
            }
            // Only one constant and one input fit in an instruction.
            let is_extra = is_shared(&one.register) && !ports.contains(&one.register);
            if one.is_absolute && self.major() == 2 && code != op::ABS {
                let register = self.scratch();
                let plain = Source {
                    is_negative: false,
                    is_absolute: false,
                    ..*one
                };
                self.push(op::ABS, register, copy_mask(one), &[plain]);
                *one = Source {
                    is_negative: one.is_negative,
                    ..copied(register, one)
                };
            } else if is_extra || one.dynamic.is_some() && code != op::MOV {
                let register = self.scratch();
                self.push(op::MOV, register, copy_mask(one), &[*one]);
                *one = copied(register, one);
            }
            const ALLOWED: [[u8; 4]; 8] = [
                [0, 1, 2, 3],
                [0; 4],
                [1; 4],
                [2; 4],
                [3; 4],
                [1, 2, 0, 3],
                [2, 0, 1, 3],
                [3, 2, 1, 0],
            ];
            if is_old_pixel && !ALLOWED.contains(&one.lanes) {
                // With the lanes that are not looked at, it may fit one of those.
                let fits = |lanes: &[u8; 4]| {
                    (0..4).all(|lane| reads & 1 << lane == 0 || lanes[lane] == one.lanes[lane])
                };
                if let Some(lanes) = ALLOWED.into_iter().find(fits) {
                    one.lanes = lanes;
                    continue;
                }
                let register = self.scratch();
                for lane in (0..4).filter(|lane| reads & 1 << lane != 0) {
                    self.push(op::MOV, register, 1 << lane, &[one.lane(lane)]);
                }
                *one = Source::new(register);
            }
        }
    }

    fn push(&mut self, code: u32, to: Register, mask: u8, from: &[Source]) {
        self.push_full(code, Target { register: to, mask }, 0, from);
    }

    fn push_full(&mut self, mut code: u32, to: Target, mut modifier: u32, from: &[Source]) {
        let mut from = from.to_vec();
        self.legalize(code & 0xFFFF, &mut from, to.mask);
        // What is painted can only be copied as it is.
        let is_painted = matches!(to.register.kind, kind::PAINTED | kind::DEPTH);
        if self.is_pixel()
            && self.major() == 2
            && is_painted
            && from.iter().any(|one| *one != Source::new(one.register))
        {
            let middle = self.scratch();
            self.push_full(
                code,
                Target {
                    register: middle,
                    ..to
                },
                modifier,
                &from,
            );
            (code, modifier, from) = (op::MOV, 0, Vec::from([Source::new(middle)]));
        }
        for one in &from {
            if let Some((register, lane)) = one.dynamic {
                let address = Target {
                    register: Register {
                        kind: kind::TEXTURE,
                        number: 0,
                    },
                    mask: 1,
                };
                let index = Source::new(temp(register)).lane(lane as usize);
                self.words
                    .extend([op::MOVA | 2 << 24, target_token(address)]);
                self.words.push(source_token(&index));
            }
        }
        let start = self.words.len();
        self.words.push(code);
        self.words.push(target_token(to) | modifier << 20);
        for one in &from {
            self.words.push(source_token(one));
            if one.dynamic.is_some() {
                let address = Register {
                    kind: kind::TEXTURE,
                    number: 0,
                };
                self.words.push(source_token(&Source::new(address).lane(0)));
            }
        }
        self.words[start] |= ((self.words.len() - start - 1) as u32) << 24;
    }

    // Instructions.

    fn write(&mut self, one: &Instruction) -> Result {
        self.scratch = 0;
        let reads = one.reads();
        let mut from = Vec::new();
        for operand in &one.from {
            from.push(self.source(operand, reads)?);
        }
        let (mut register, mut mask) = (temp(0), 0);
        if let Some(slot) = one.to.first() {
            mask = slot.mask;
            register = match slot.file {
                File::Temp(number) => temp(number),
                File::Output(number) => {
                    let program = self.program;
                    let found = program
                        .outputs
                        .iter()
                        .find(|one| one.register == Some(number));
                    match found {
                        Some(element) => {
                            let register = self.output(element)?;
                            if register.kind == kind::PAINTED {
                                mask = 15;
                            }
                            register
                        }
                        None => return fail("X3000", "an output is missing"),
                    }
                }
                File::Null => temp(0),
                _ => return fail("X3000", "this is not supported before shader model 4"),
            };
        }
        let is_pixel = self.is_pixel();
        let lanes = (0..4usize).filter(move |lane| mask & 1 << lane != 0);
        match one.op {
            Op::Loop => {
                self.words
                    .extend([op::REP | 1 << 24, source_token(&Source::new(TURNS))]);
            }
            Op::EndLoop => self.words.push(op::ENDREP),
            Op::BreakIf => {
                // Only zero is the same as its opposite.
                const EQUAL: u32 = 2;
                const DIFFERENT: u32 = 5;
                let compared = if one.is_nonzero { DIFFERENT } else { EQUAL };
                let mut from = Vec::from([from[0].lane(0)]);
                self.legalize(op::BREAKC, &mut from, 1);
                let pair = [from[0], from[0].negate()].map(|one| source_token(&one));
                self.words.push(op::BREAKC | compared << 16 | 2 << 24);
                self.words.extend(pair);
            }
            Op::Mov if one.is_saturated && !is_pixel => {
                let (zero, unit) = (self.float(0.0), self.float(1.0));
                let middle = self.scratch();
                self.push(op::MAX, middle, mask, &[from[0], zero]);
                self.push(op::MIN, register, mask, &[Source::new(middle), unit]);
            }
            Op::Mov => {
                let to = Target { register, mask };
                self.push_full(op::MOV, to, one.is_saturated as u32, &from);
            }
            Op::Add => self.push(op::ADD, register, mask, &from),
            Op::Mul => self.push(op::MUL, register, mask, &from),
            Op::Mad => self.push(op::MAD, register, mask, &from),
            Op::Min => self.push(op::MIN, register, mask, &from),
            Op::Max => self.push(op::MAX, register, mask, &from),
            Op::Dp3 => self.push(op::DP3, register, mask, &from),
            Op::Dp4 => self.push(op::DP4, register, mask, &from),
            Op::Frc => self.push(op::FRC, register, mask, &from),
            Op::Dp2 if is_pixel => {
                let zero = self.float(0.0).lane(0);
                self.push(op::DP2ADD, register, mask, &[from[0], from[1], zero]);
            }
            Op::Dp2 => {
                let middle = self.scratch();
                self.push(op::MUL, middle, 0b11, &from);
                let middle = Source::new(middle);
                self.push(op::ADD, register, mask, &[middle.lane(0), middle.lane(1)]);
            }
            Op::DerivX | Op::DerivY => {
                if !is_pixel || self.major() < 3 {
                    return fail(
                        "X4532",
                        "cannot map expression to this pixel shader instruction set",
                    );
                }
                let code = if one.op == Op::DerivX {
                    op::DSX
                } else {
                    op::DSY
                };
                self.push(code, register, mask, &from);
            }
            // Only one lane at a time.
            Op::Rcp | Op::Rsq | Op::Exp | Op::Log => {
                let code = match one.op {
                    Op::Rcp => op::RCP,
                    Op::Rsq => op::RSQ,
                    Op::Exp => op::EXP,
                    _ => op::LOG,
                };
                let middle = self.scratch();
                lanes.for_each(|lane| self.push(code, middle, 1 << lane, &[from[0].lane(lane)]));
                self.push(op::MOV, register, mask, &[Source::new(middle)]);
            }
            Op::Sqrt => {
                let middle = self.scratch();
                for lane in lanes {
                    self.push(op::RSQ, middle, 1 << lane, &[from[0].lane(lane)]);
                    self.push(
                        op::RCP,
                        middle,
                        1 << lane,
                        &[Source::new(middle).lane(lane)],
                    );
                }
                self.push(op::MOV, register, mask, &[Source::new(middle)]);
            }
            Op::Div => {
                let middle = self.scratch();
                lanes.for_each(|lane| {
                    self.push(op::RCP, middle, 1 << lane, &[from[1].lane(lane)]);
                });
                self.push(op::MUL, register, mask, &[from[0], Source::new(middle)]);
            }
            Op::RoundNi => {
                let middle = self.scratch();
                self.push(op::FRC, middle, mask, &from);
                self.push(
                    op::ADD,
                    register,
                    mask,
                    &[from[0], Source::new(middle).negate()],
                );
            }
            Op::RoundPi => {
                let middle = self.scratch();
                self.push(op::FRC, middle, mask, &[from[0].negate()]);
                self.push(op::ADD, register, mask, &[from[0], Source::new(middle)]);
            }
            Op::RoundNe => {
                let half = self.float(0.5);
                let (middle, rest) = (self.scratch(), self.scratch());
                self.push(op::ADD, middle, mask, &[from[0], half]);
                self.push(op::FRC, rest, mask, &[Source::new(middle)]);
                let rest = Source::new(rest).negate();
                self.push(op::ADD, register, mask, &[Source::new(middle), rest]);
            }
            Op::RoundZ => {
                // The size without its fraction, with the sign it had.
                let zero = self.float(0.0);
                let (size, rest) = (self.scratch(), self.scratch());
                self.push(op::MAX, size, mask, &[from[0], from[0].negate()]);
                self.push(op::FRC, rest, mask, &[Source::new(size)]);
                let rest_source = Source::new(rest).negate();
                self.push(op::ADD, size, mask, &[Source::new(size), rest_source]);
                self.compare(Op::Lt, rest, mask, from[0], zero);
                let size = Source::new(size);
                self.choose(register, mask, Source::new(rest), size.negate(), size);
            }
            Op::Lt | Op::Ge | Op::Eq | Op::Ne => {
                self.compare(one.op, register, mask, from[0], from[1]);
            }
            Op::Movc => self.choose(register, mask, from[0], from[1], from[2]),
            Op::SinCos => self.sine(one, from[0])?,
            Op::Discard => {
                let middle = self.scratch();
                self.push(op::MOV, middle, 15, &[from[0].lane(0).negate()]);
                let to = Target {
                    register: middle,
                    mask: 15,
                };
                self.words.extend([op::TEXKILL | 1 << 24, target_token(to)]);
            }
            Op::Sample | Op::SampleL | Op::SampleB | Op::SampleD | Op::SampleProjected => {
                self.sample(one.op, register, mask, &from)?;
            }
            _ => {
                let message = "this operation is not supported before shader model 4";
                return fail("X3535", message);
            }
        }
        Ok(())
    }

    /// 1 where it holds and 0 where it does not.
    fn compare(&mut self, how: Op, to: Register, mask: u8, one: Source, other: Source) {
        if !self.is_pixel() {
            match how {
                Op::Lt => return self.push(op::SLT, to, mask, &[one, other]),
                Op::Ge => return self.push(op::SGE, to, mask, &[one, other]),
                _ => {}
            }
            // Equal is not being less in either direction.
            let (first, second) = (self.scratch(), self.scratch());
            let (code, join) = match how {
                Op::Eq => (op::SGE, op::MUL),
                _ => (op::SLT, op::ADD),
            };
            self.push(code, first, mask, &[one, other]);
            self.push(code, second, mask, &[other, one]);
            return self.push(join, to, mask, &[Source::new(first), Source::new(second)]);
        }
        let (zero, unit) = (self.float(0.0), self.float(1.0));
        let mut test = one;
        let gap = self.scratch();
        if other.register != zero.register || other.lanes != zero.lanes {
            self.push(op::ADD, gap, mask, &[one, other.negate()]);
            test = Source::new(gap);
        }
        if matches!(how, Op::Eq | Op::Ne) {
            self.push(op::MAX, gap, mask, &[test, test.negate()]);
            test = Source::new(gap).negate();
        }
        let (yes, no) = match how {
            Op::Ge | Op::Eq => (unit, zero),
            _ => (zero, unit),
        };
        self.push(op::CMP, to, mask, &[test, yes, no]);
    }

    fn choose(&mut self, to: Register, mask: u8, test: Source, yes: Source, no: Source) {
        if self.is_pixel() {
            // It chooses the first one if it is not negative.
            return self.push(op::CMP, to, mask, &[test.negate(), no, yes]);
        }
        let gap = self.scratch();
        self.push(op::ADD, gap, mask, &[yes, no.negate()]);
        self.push(op::MAD, to, mask, &[test, Source::new(gap), no]);
    }

    fn sine(&mut self, one: &Instruction, angle: Source) -> Result {
        use core::f32::consts::{PI, TAU};
        let turn = self.known([1.0 / TAU, 0.5, TAU, -PI].map(f32::to_bits), 15);
        let mut first = [1, 1, 1, 1];
        let mut second = first;
        if self.major() == 2 {
            // The factors the instruction asks for in this model.
            first = [
                -1.550_099_2e-6f32,
                -2.170_138_9e-5,
                0.002_604_166_7,
                2.604_166_8e-4,
            ]
            .map(f32::to_bits);
            second = [-0.020_833_334f32, -0.125, 1.0, 0.5].map(f32::to_bits);
        }
        let reads = one.reads();
        let (middle, sines, cosines) = (self.scratch(), self.scratch(), self.scratch());
        let before = self.scratch;
        for lane in (0..4usize).filter(|lane| reads & 1 << lane != 0) {
            self.scratch = before;
            let source = Source::new(middle);
            // Between −π and π.
            self.push(
                op::MAD,
                middle,
                1,
                &[angle.lane(lane), turn.lane(0), turn.lane(1)],
            );
            self.push(op::FRC, middle, 1, &[source.lane(0)]);
            self.push(
                op::MAD,
                middle,
                1,
                &[source.lane(0), turn.lane(2), turn.lane(3)],
            );
            self.scratch = before;
            let both = self.scratch();
            if self.major() == 2 {
                let (one, other) = (self.known(first, 15), self.known(second, 15));
                // Here two constants are allowed.
                let to = Target {
                    register: both,
                    mask: 3,
                };
                self.words.extend([op::SINCOS | 4 << 24, target_token(to)]);
                for one in [source.lane(0), one, other] {
                    self.words.push(source_token(&one));
                }
            } else {
                self.push(op::SINCOS, both, 3, &[source.lane(0)]);
            }
            let both = Source::new(both);
            self.push(op::MOV, cosines, 1 << lane, &[both.lane(0)]);
            self.push(op::MOV, sines, 1 << lane, &[both.lane(1)]);
        }
        for (slot, from) in one.to.iter().zip([sines, cosines]) {
            if let File::Temp(number) = slot.file {
                self.push(op::MOV, temp(number), slot.mask, &[Source::new(from)]);
            }
        }
        Ok(())
    }

    fn sample(&mut self, how: Op, to: Register, mask: u8, from: &[Source]) -> Result {
        let (is_pixel, major) = (self.is_pixel(), self.major());
        if !is_pixel && (major < 3 || how != Op::SampleL)
            || major < 3 && matches!(how, Op::SampleL | Op::SampleD)
        {
            return fail("X4532", "this way of reading textures needs shader model 3");
        }
        let (mut at, sampler) = (from[0], from[2]);
        // The coordinates that are really looked at.
        let shape = self.program.resources.iter().find(|one| {
            one.class() == 's'
                && (one.register..one.register + one.count).contains(&sampler.register.number)
        });
        let count = match shape.map(|one| one.object.kind) {
            Some(Kind::Sampler(Some(Dimension::Three | Dimension::Cube))) => 3,
            _ => 2,
        };
        let has_last = how == Op::SampleProjected;
        let is_read = |lane: usize| lane < count || lane == 3 && has_last;
        let is_plain = (0..4).all(|lane| !is_read(lane) || at.lanes[lane] == lane as u8)
            && !at.is_negative
            && !at.is_absolute
            && at.dynamic.is_none()
            && (matches!(at.register.kind, kind::TEMP | kind::TEXTURE) || is_pixel && major == 3);
        let has_extra = matches!(how, Op::SampleL | Op::SampleB);
        let reads = (0..4)
            .filter(|lane| is_read(*lane))
            .fold(0, |all, lane| all | 1 << lane);
        if is_plain && !has_extra {
            at.lanes = [0, 1, 2, 3];
        } else {
            let middle = self.scratch();
            self.push(op::MOV, middle, reads, &[at]);
            if has_extra {
                self.push(op::MOV, middle, 0b1000, &[from[3].lane(0)]);
            }
            at = Source::new(middle);
        }
        let code = match how {
            Op::SampleProjected => op::TEXLD | 1 << 16,
            Op::SampleB => op::TEXLD | 2 << 16,
            Op::SampleL => op::TEXLDL,
            Op::SampleD => op::TEXLDD,
            _ => op::TEXLD,
        };
        let sampler = Source::new(sampler.register);
        let mut list = Vec::from([at, sampler]);
        if how == Op::SampleD {
            list.extend([from[3], from[4]]);
        }
        // It writes the whole register.
        if mask == 15 {
            self.push(code, to, 15, &list);
        } else {
            let middle = self.scratch();
            self.push(code, middle, 15, &list);
            self.push(op::MOV, to, mask, &[Source::new(middle)]);
        }
        Ok(())
    }
}

fn source_token(one: &Source) -> u32 {
    let Register { kind, number } = one.register;
    let modifier = match (one.is_negative, one.is_absolute) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 11,
        (true, true) => 12,
    };
    let lanes = one.lanes.iter().enumerate();
    let swizzle = lanes.fold(0, |all, (lane, from)| {
        all | (*from as u32) << (16 + lane * 2)
    });
    1 << 31
        | (kind & 7) << 28
        | modifier << 24
        | swizzle
        | (one.dynamic.is_some() as u32) << 13
        | (kind >> 3) << 11
        | number
}

/// `CTAB`: the names of the constants, in a comment that Direct3D ignores and programs read.
fn constant_table(program: &Program, members: &[(u32, Member)], version: u32) -> Vec<u32> {
    // Name, kind of register, the first one, how many, and the type.
    let mut list = Vec::new();
    for (first, one) in members {
        let count = layout::size(&one.ty, Packing::Rows) / 16;
        list.push((&one.name, 2, *first, count, one.ty.clone()));
    }
    for one in program
        .resources
        .iter()
        .filter(|one| one.is_used() && one.class() == 's')
    {
        let ty = Type::Object(one.object.clone());
        let ty = match !one.sizes.is_empty() {
            true => Type::Array(alloc::rc::Rc::new(ty), one.count),
            false => ty,
        };
        list.push((&one.name, 3, one.register, one.count, ty));
    }
    list.sort_by(|one, other| one.0.cmp(other.0));
    let mut bytes: Vec<u8> = Vec::new();
    let word = |bytes: &mut Vec<u8>, value: u32| bytes.extend(value.to_le_bytes());
    let patch = |bytes: &mut Vec<u8>, at: usize, value: usize| {
        bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
    };
    let text = |bytes: &mut Vec<u8>, text: &str| {
        let at = bytes.len();
        bytes.extend(text.as_bytes());
        bytes.push(0);
        while bytes.len() % 4 != 0 {
            bytes.push(0xAB);
        }
        at
    };
    for value in [28, 0, version, list.len() as u32, 28, 0, 0] {
        word(&mut bytes, value);
    }
    let first = bytes.len();
    bytes.resize(first + list.len() * 20, 0);
    for (index, (name, set, register, count, ty)) in list.iter().enumerate() {
        let at = first + index * 20;
        let place = text(&mut bytes, name);
        patch(&mut bytes, at, place);
        patch(&mut bytes, at + 4, (*set | *register << 16) as usize);
        patch(&mut bytes, at + 8, *count as usize);
        let place = table_type(&mut bytes, ty);
        patch(&mut bytes, at + 12, place);
    }
    let target = program.target;
    let stage = if target.stage == Stage::Pixel {
        "ps"
    } else {
        "vs"
    };
    let place = text(
        &mut bytes,
        &format!("{stage}_{}_{}", target.major, target.minor),
    );
    patch(&mut bytes, 24, place);
    let place = text(&mut bytes, "windrost HLSL Shader Compiler");
    patch(&mut bytes, 4, place);
    let mut words = Vec::from([u32::from_le_bytes(*b"CTAB")]);
    let chunks = bytes.chunks_exact(4);
    words.extend(chunks.map(|one| u32::from_le_bytes([one[0], one[1], one[2], one[3]])));
    words
}

/// `D3DXSHADER_TYPEINFO`, and where it has been left.
fn table_type(bytes: &mut Vec<u8>, ty: &Type) -> usize {
    let (mut inner, mut elements) = (ty, 1);
    while let Type::Array(one, count) = inner {
        elements *= count;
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
            let kind = match numeric.scalar {
                Scalar::Bool => 1,
                Scalar::Int | Scalar::Uint => 2,
                Scalar::Float => 3,
            };
            (class, kind, numeric.rows as u32, numeric.columns as u32)
        }
        Type::Object(object) => {
            let kind = match object.kind {
                Kind::Sampler(Some(Dimension::One)) => 11,
                Kind::Sampler(Some(Dimension::Three)) => 13,
                Kind::Sampler(Some(Dimension::Cube)) => 14,
                Kind::Sampler(None) => 10,
                _ => 12,
            };
            (4, kind, 1, 1)
        }
        inner => (5, 0, 1, inner.count() as u32),
    };
    let mut members = Vec::new();
    if let Type::Struct(one) = inner {
        for field in &one.fields {
            let place = bytes.len();
            bytes.extend(field.name.as_bytes());
            bytes.push(0);
            while bytes.len() % 4 != 0 {
                bytes.push(0xAB);
            }
            members.push((place, table_type(bytes, &field.ty)));
        }
    }
    let first = bytes.len();
    for (name, ty) in &members {
        bytes.extend((*name as u32).to_le_bytes());
        bytes.extend((*ty as u32).to_le_bytes());
    }
    let place = bytes.len();
    let list = if members.is_empty() { 0 } else { first as u32 };
    for word in [
        class | kind << 16,
        rows | columns << 16,
        elements | (members.len() as u32) << 16,
        list,
    ] {
        bytes.extend(word.to_le_bytes());
    }
    place
}
