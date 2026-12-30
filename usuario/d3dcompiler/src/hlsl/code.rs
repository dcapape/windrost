//! The code between the tree and the bytecode: Direct3D 10 instructions over registers without
//! limit. Each one has up to four numbers, called lanes here.

use super::Target;
use super::ast::{Interpolation, Primitive, Topology, Type};
use super::layout::{Block, Resource};
use super::rootsig::RootSignature;
use alloc::string::String;
use alloc::vec::Vec;

/// The numbers are those of `D3D10_SB_OPCODE_TYPE` and `D3D11_SB_OPCODE_TYPE`.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Op {
    Add = 0,
    And = 1,
    Break = 2,
    BreakIf = 3,
    Case = 6,
    Continue = 7,
    Cut = 9,
    Default = 10,
    DerivX = 11,
    DerivY = 12,
    Discard = 13,
    Div = 14,
    Dp2 = 15,
    Dp3 = 16,
    Dp4 = 17,
    Else = 18,
    Emit = 19,
    EndIf = 21,
    EndLoop = 22,
    EndSwitch = 23,
    Eq = 24,
    Exp = 25,
    Frc = 26,
    FtoI = 27,
    FtoU = 28,
    Ge = 29,
    IAdd = 30,
    If = 31,
    IEq = 32,
    IGe = 33,
    ILt = 34,
    IMad = 35,
    IMax = 36,
    IMin = 37,
    IMul = 38,
    INe = 39,
    INeg = 40,
    IShl = 41,
    IShr = 42,
    ItoF = 43,
    Ld = 45,
    LdMs = 46,
    Log = 47,
    Loop = 48,
    Lt = 49,
    Mad = 50,
    Min = 51,
    Max = 52,
    Mov = 54,
    Movc = 55,
    Mul = 56,
    Ne = 57,
    Not = 59,
    Or = 60,
    ResInfo = 61,
    Ret = 62,
    RoundNe = 64,
    RoundNi = 65,
    RoundPi = 66,
    RoundZ = 67,
    Rsq = 68,
    Sample = 69,
    SampleC = 70,
    SampleCLz = 71,
    SampleL = 72,
    SampleD = 73,
    SampleB = 74,
    Sqrt = 75,
    Switch = 76,
    SinCos = 77,
    UDiv = 78,
    ULt = 79,
    UGe = 80,
    UMax = 83,
    UMin = 84,
    UShr = 85,
    UtoF = 86,
    Xor = 87,
    Lod = 108,
    Gather4 = 109,
    SamplePos = 110,
    SampleInfo = 111,
    EmitStream = 117,
    CutStream = 118,
    BufInfo = 121,
    DerivXCoarse = 122,
    DerivXFine = 123,
    DerivYCoarse = 124,
    DerivYFine = 125,
    Gather4C = 126,
    Gather4Po = 127,
    Gather4PoC = 128,
    Rcp = 129,
    F32toF16 = 130,
    F16toF32 = 131,
    CountBits = 134,
    FirstBitHi = 135,
    FirstBitLo = 136,
    FirstBitShi = 137,
    BfRev = 141,
    LdUavTyped = 163,
    StoreUavTyped = 164,
    LdRaw = 165,
    StoreRaw = 166,
    LdStructured = 167,
    StoreStructured = 168,
    AtomicAnd = 169,
    AtomicOr = 170,
    AtomicXor = 171,
    AtomicCmpStore = 172,
    AtomicIAdd = 173,
    AtomicIMax = 174,
    AtomicIMin = 175,
    AtomicUMax = 176,
    AtomicUMin = 177,
    ImmAlloc = 178,
    ImmConsume = 179,
    ImmIAdd = 180,
    ImmAnd = 181,
    ImmOr = 182,
    ImmXor = 183,
    ImmExch = 184,
    ImmCmpExch = 185,
    ImmIMax = 186,
    ImmIMin = 187,
    ImmUMax = 188,
    ImmUMin = 189,
    Sync = 190,
    /// Only for Direct3D 9: a texture divided by the last coordinate.
    SampleProjected = 1000,
}

impl Op {
    /// Does each lane of the result come only from the same one of what it reads?
    pub fn is_lanewise(self) -> bool {
        use Op::*;
        matches!(
            self,
            Add | And
                | DerivX
                | DerivY
                | Div
                | Eq
                | Exp
                | Frc
                | FtoI
                | FtoU
                | Ge
                | IAdd
                | IEq
                | IGe
                | ILt
                | IMad
                | IMax
                | IMin
                | IMul
                | INe
                | INeg
                | IShl
                | IShr
                | ItoF
                | Log
                | Lt
                | Mad
                | Min
                | Max
                | Mov
                | Movc
                | Mul
                | Ne
                | Not
                | Or
                | RoundNe
                | RoundNi
                | RoundPi
                | RoundZ
                | Rsq
                | Sqrt
                | SinCos
                | UDiv
                | ULt
                | UGe
                | UMax
                | UMin
                | UShr
                | UtoF
                | Xor
                | DerivXCoarse
                | DerivXFine
                | DerivYCoarse
                | DerivYFine
                | Rcp
                | F32toF16
                | F16toF32
                | CountBits
                | FirstBitHi
                | FirstBitLo
                | FirstBitShi
                | BfRev
        )
    }

    /// Does it read decimal numbers, whose sign can be changed on the way?
    pub fn takes_floats(self) -> bool {
        use Op::*;
        matches!(
            self,
            Add | DerivX
                | DerivY
                | Div
                | Dp2
                | Dp3
                | Dp4
                | Eq
                | Exp
                | Frc
                | FtoI
                | FtoU
                | Ge
                | Log
                | Lt
                | Mad
                | Min
                | Max
                | Mov
                | Mul
                | Ne
                | RoundNe
                | RoundNi
                | RoundPi
                | RoundZ
                | Rsq
                | Sqrt
                | SinCos
                | DerivXCoarse
                | DerivXFine
                | DerivYCoarse
                | DerivYFine
                | Rcp
                | F32toF16
        )
    }

    /// Does it give a decimal number, which can be limited to between 0 and 1?
    pub fn gives_floats(self) -> bool {
        use Op::*;
        matches!(
            self,
            Add | DerivX
                | DerivY
                | Div
                | Dp2
                | Dp3
                | Dp4
                | Exp
                | Frc
                | Log
                | Mad
                | Min
                | Max
                | Mov
                | Movc
                | Mul
                | RoundNe
                | RoundNi
                | RoundPi
                | RoundZ
                | Rsq
                | Sqrt
                | SinCos
                | Rcp
        )
    }

    /// Does it do anything besides writing in its registers?
    pub fn has_effect(self) -> bool {
        use Op::*;
        matches!(
            self,
            Break
                | BreakIf
                | Case
                | Continue
                | Cut
                | Default
                | Discard
                | Else
                | Emit
                | EndIf
                | EndLoop
                | EndSwitch
                | If
                | Loop
                | Ret
                | Switch
                | EmitStream
                | CutStream
                | StoreUavTyped
                | StoreRaw
                | StoreStructured
                | Sync
        ) || (AtomicAnd as u32..=ImmUMin as u32).contains(&(self as u32))
    }

    /// Does it break the straight line?
    pub fn is_jump(self) -> bool {
        use Op::*;
        matches!(
            self,
            Break
                | BreakIf
                | Case
                | Continue
                | Default
                | Else
                | EndIf
                | EndLoop
                | EndSwitch
                | If
                | Loop
                | Ret
                | Switch
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Special {
    /// `oDepth` and its two variants.
    Depth,
    DepthGreater,
    DepthLess,
    /// `oStencilRef`.
    Stencil,
    /// `oMask`.
    Mask,
    /// `vCoverage`.
    Coverage,
    /// `vPrim`.
    Primitive,
    /// `vGSInstanceID`.
    Instance,
    Thread,
    Group,
    ThreadInGroup,
    FlatThread,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum File {
    Temp(u32),
    /// Arrays: their rows can be chosen while running.
    Array(u32),
    Input(u32),
    /// What a geometry shader receives: the row says from which vertex.
    Vertex(u32),
    Output(u32),
    /// A `cbuffer`, by its number in [`Program::blocks`]. If it is a `tbuffer`, only `Ld` reads it,
    /// and the row does not say where, but from which one, to know which members are used.
    Block(u32),
    /// The known numbers of [`Program::table`].
    Table,
    Immediate([u32; 4]),
    /// By its number in [`Program::resources`].
    Resource(u32),
    /// `groupshared`.
    Shared(u32),
    Special(Special),
    Stream(u32),
    Null,
}

/// Something that is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Operand {
    pub file: File,
    /// Of a resource, which one of its range.
    pub row: u32,
    /// A register and its lane, whose integer is added to the row.
    pub dynamic: Option<(u32, u8)>,
    /// In an array of blocks, which one, said in the same way.
    pub instance: u32,
    pub chooser: Option<(u32, u8)>,
    /// `NonUniformResourceIndex`: each thread may choose another one.
    pub is_uneven: bool,
    pub lanes: [u8; 4],
    pub is_negative: bool,
    pub is_absolute: bool,
}

impl Operand {
    pub const fn new(file: File) -> Self {
        Self {
            file,
            row: 0,
            dynamic: None,
            instance: 0,
            chooser: None,
            is_uneven: false,
            lanes: [0, 1, 2, 3],
            is_negative: false,
            is_absolute: false,
        }
    }

    pub const fn temp(register: u32) -> Self {
        Self::new(File::Temp(register))
    }

    pub const fn bits(value: u32) -> Self {
        Self::new(File::Immediate([value; 4]))
    }

    pub const fn float(value: f32) -> Self {
        Self::bits(value.to_bits())
    }

    /// The known bits, with the lanes and the sign already applied.
    pub fn known(&self) -> Option<[u32; 4]> {
        let File::Immediate(values) = self.file else {
            return None;
        };
        Some(self.lanes.map(|lane| {
            let mut value = values[lane as usize];
            if self.is_absolute {
                value &= !(1 << 31);
            }
            value ^ (self.is_negative as u32) << 31
        }))
    }

    /// Only one lane, repeated.
    pub fn lane(self, lane: usize) -> Self {
        self.choose(&[lane as u8])
    }

    /// Other lanes of what this one gives; the last one is repeated.
    pub fn choose(self, lanes: &[u8]) -> Self {
        let last = lanes.last().copied().unwrap_or(0);
        let pick = |index: usize| {
            let lane = lanes.get(index).copied().unwrap_or(last);
            self.lanes[lane as usize & 3]
        };
        Self {
            lanes: core::array::from_fn(pick),
            ..self
        }
    }

    /// With the first lanes placed where the mask says.
    pub fn place(self, mask: u8) -> Self {
        let mut next = 0;
        let mut lanes = [0; 4];
        for (lane, slot) in lanes.iter_mut().enumerate() {
            *slot = next;
            if mask & 1 << lane != 0 && mask >> (lane + 1) != 0 {
                next += 1;
            }
        }
        self.choose(&lanes)
    }

    pub fn negate(self) -> Self {
        match self.known() {
            Some(values) => Self::new(File::Immediate(values.map(|value| value ^ 1 << 31))),
            None => Self {
                is_negative: !self.is_negative,
                ..self
            },
        }
    }

    pub fn absolute(self) -> Self {
        match self.known() {
            Some(values) => Self::new(File::Immediate(values.map(|value| value & !(1 << 31)))),
            None => Self {
                is_negative: false,
                is_absolute: true,
                ..self
            },
        }
    }

    pub fn has_modifier(&self) -> bool {
        self.is_negative || self.is_absolute
    }

    /// Is it the same register, whatever the lanes?
    pub fn is_same_place(&self, other: &Self) -> bool {
        self.file == other.file
            && (self.row, self.dynamic) == (other.row, other.dynamic)
            && (self.instance, self.chooser) == (other.instance, other.chooser)
    }

    /// The registers, with their lane, that say which place it is.
    pub fn indices(&self) -> impl Iterator<Item = (u32, u8)> {
        self.dynamic.into_iter().chain(self.chooser)
    }

    pub fn indices_mut(&mut self) -> impl Iterator<Item = &mut (u32, u8)> {
        self.dynamic.iter_mut().chain(&mut self.chooser)
    }
}

/// Where something is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub file: File,
    pub row: u32,
    pub dynamic: Option<(u32, u8)>,
    /// As in [`Operand`].
    pub is_uneven: bool,
    pub mask: u8,
}

impl Slot {
    pub const fn new(file: File, mask: u8) -> Self {
        Self {
            file,
            row: 0,
            dynamic: None,
            is_uneven: false,
            mask,
        }
    }

    /// The place an operand reads from, to write to it.
    pub const fn of(one: &Operand, mask: u8) -> Self {
        Self {
            file: one.file,
            row: one.row,
            dynamic: one.dynamic,
            is_uneven: one.is_uneven,
            mask,
        }
    }

    pub const fn temp(register: u32, mask: u8) -> Self {
        Self::new(File::Temp(register), mask)
    }
}

#[derive(Clone, Debug)]
pub struct Instruction {
    pub op: Op,
    pub is_saturated: bool,
    /// Those that check something do so when it is not zero, or when it is.
    pub is_nonzero: bool,
    /// `[precise]`: the numbers of the texture that are added to the coordinates; and, in `Sync`,
    /// what it waits for.
    pub offsets: [i8; 3],
    pub to: Vec<Slot>,
    pub from: Vec<Operand>,
}

impl Instruction {
    pub fn new(op: Op, to: Vec<Slot>, from: Vec<Operand>) -> Self {
        Self {
            op,
            is_saturated: false,
            is_nonzero: true,
            offsets: [0; 3],
            to,
            from,
        }
    }

    /// The lanes that matter of each thing it reads.
    pub fn reads(&self) -> u8 {
        match self.op {
            Op::Dp2 => 0b11,
            Op::Dp3 => 0b111,
            op if op.is_lanewise() => self.to.iter().fold(0, |all, slot| all | slot.mask),
            Op::StoreRaw | Op::StoreStructured | Op::StoreUavTyped => 0b1111,
            Op::If | Op::BreakIf | Op::Discard | Op::Switch | Op::Case => 1,
            _ => 0b1111,
        }
    }
}

/// Something that comes in from the previous stage or goes out to the next one.
#[derive(Clone, Debug)]
pub struct Element {
    pub name: String,
    pub index: u32,
    /// `D3D_NAME`.
    pub system: u32,
    /// `D3D_REGISTER_COMPONENT_TYPE`.
    pub component: u32,
    /// `None` for those that have their own register.
    pub register: Option<u32>,
    pub special: Option<Special>,
    pub mask: u8,
    /// Those that are read, or those that are written.
    pub used: u8,
    pub interpolation: Interpolation,
    pub stream: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub input: Primitive,
    pub output: Topology,
    pub most: u32,
    pub instances: u32,
}

/// `groupshared` memory: elements of so many bytes.
#[derive(Clone, Copy, Debug)]
pub struct Shared {
    pub stride: u32,
    pub count: u32,
}

#[derive(Debug)]
pub struct Program {
    pub target: Target,
    pub code: Vec<Instruction>,
    pub temps: u32,
    /// Rows of each array.
    pub arrays: Vec<u32>,
    pub table: Vec<[u32; 4]>,
    pub inputs: Vec<Element>,
    pub outputs: Vec<Element>,
    pub blocks: Vec<Block>,
    pub resources: Vec<Resource>,
    pub shared: Vec<Shared>,
    pub threads: [u32; 3],
    pub geometry: Option<Geometry>,
    pub is_early: bool,
    pub root: Option<RootSignature>,
}

/// What an expression gives: a register, or part of one, for each row of its type.
#[derive(Clone, Debug)]
pub struct Value {
    pub ty: Type,
    pub rows: Vec<Operand>,
    /// In a matrix, there is an operand for each column instead.
    pub is_transposed: bool,
}

impl Value {
    pub fn new(ty: Type, rows: Vec<Operand>) -> Self {
        Self {
            ty,
            rows,
            is_transposed: false,
        }
    }

    pub fn single(ty: Type, row: Operand) -> Self {
        Self::new(ty, Vec::from([row]))
    }

    pub fn void() -> Self {
        Self::new(Type::Void, Vec::new())
    }

    /// The first operand: the only one of those that are not matrices.
    pub fn row(&self) -> Operand {
        self.rows.first().copied().unwrap_or(Operand::bits(0))
    }

    /// How many lanes each operand has.
    pub fn width(&self) -> u8 {
        match &self.ty {
            Type::Numeric(numeric) if self.is_transposed => numeric.rows,
            Type::Numeric(numeric) => numeric.columns,
            _ => 4,
        }
    }

    pub fn is_known(&self) -> bool {
        !self.rows.is_empty() && self.rows.iter().all(|row| row.known().is_some())
    }

    /// The only number of a known scalar.
    pub fn number(&self) -> Option<u32> {
        self.rows.first()?.known().map(|values| values[0])
    }
}
