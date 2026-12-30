//! What the text says, already read: types, declarations, statements and expressions.
//!
//! It comes from `d3dcompiler/ast.rs` of WIE, changed: types carry what is inside arrays and
//! structures, everything knows its place in the text, and there is what was missing (`switch`,
//! initializer lists, assignments inside expressions, templates and qualifiers).

use super::At;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scalar {
    Bool,
    Int,
    Uint,
    Float,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Scalar,
    Vector,
    Matrix,
}

/// Numbers: one, several in a row, or a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numeric {
    pub scalar: Scalar,
    pub shape: Shape,
    pub rows: u8,
    pub columns: u8,
    /// How tables go in memory.
    pub is_row_major: bool,
}

impl Numeric {
    /// Between stages, each register carries a column, unless the matrix is kept by rows.
    pub fn travels_by_columns(&self) -> bool {
        self.shape == Shape::Matrix && !self.is_row_major
    }

    pub const fn vector(scalar: Scalar, columns: u8) -> Self {
        Self {
            scalar,
            shape: match columns {
                1 => Shape::Scalar,
                _ => Shape::Vector,
            },
            rows: 1,
            columns,
            is_row_major: false,
        }
    }

    pub const fn matrix(scalar: Scalar, rows: u8, columns: u8) -> Self {
        Self {
            scalar,
            shape: Shape::Matrix,
            rows,
            columns,
            is_row_major: false,
        }
    }

    pub const fn with(self, scalar: Scalar) -> Self {
        Self { scalar, ..self }
    }

    pub const fn count(self) -> usize {
        self.rows as usize * self.columns as usize
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Type {
    Void,
    Numeric(Numeric),
    Struct(Rc<Struct>),
    Array(Rc<Type>, u32),
    Object(Object),
}

impl Type {
    pub const FLOAT: Self = Self::Numeric(Numeric::vector(Scalar::Float, 1));
    pub const INT: Self = Self::Numeric(Numeric::vector(Scalar::Int, 1));
    pub const UINT: Self = Self::Numeric(Numeric::vector(Scalar::Uint, 1));
    pub const BOOL: Self = Self::Numeric(Numeric::vector(Scalar::Bool, 1));

    pub const fn vector(scalar: Scalar, columns: u8) -> Self {
        Self::Numeric(Numeric::vector(scalar, columns))
    }

    /// How many registers it takes outside memory: a row of numbers in each one.
    pub fn rows(&self) -> u32 {
        match self {
            Self::Void => 0,
            Self::Numeric(numeric) => numeric.rows as u32,
            Self::Struct(one) => one.fields.iter().map(|field| field.ty.rows()).sum(),
            Self::Array(inner, count) => inner.rows() * count,
            Self::Object(_) => 1,
        }
    }

    /// How many numbers it has.
    pub fn count(&self) -> usize {
        match self {
            Self::Void | Self::Object(_) => 0,
            Self::Numeric(numeric) => numeric.count(),
            Self::Struct(one) => one.fields.iter().map(|field| field.ty.count()).sum(),
            Self::Array(inner, count) => inner.count() * *count as usize,
        }
    }

    pub fn numeric(&self) -> Option<Numeric> {
        match self {
            Self::Numeric(numeric) => Some(*numeric),
            _ => None,
        }
    }

    pub fn has_array(&self) -> bool {
        match self {
            Self::Array(..) => true,
            Self::Struct(one) => one.fields.iter().any(|field| field.ty.has_array()),
            _ => false,
        }
    }

    pub fn has_object(&self) -> bool {
        match self {
            Self::Object(_) => true,
            Self::Array(inner, _) => inner.has_object(),
            Self::Struct(one) => one.fields.iter().any(|field| field.ty.has_object()),
            _ => false,
        }
    }

    /// The name with which it appears in the errors.
    pub fn name(&self) -> String {
        match self {
            Self::Void => "void".into(),
            Self::Numeric(numeric) => {
                let scalar = match numeric.scalar {
                    Scalar::Bool => "bool",
                    Scalar::Int => "int",
                    Scalar::Uint => "uint",
                    Scalar::Float => "float",
                };
                match numeric.shape {
                    Shape::Scalar => scalar.into(),
                    Shape::Vector => alloc::format!("{scalar}{}", numeric.columns),
                    Shape::Matrix => {
                        alloc::format!("{scalar}{}x{}", numeric.rows, numeric.columns)
                    }
                }
            }
            Self::Struct(one) => one.name.clone(),
            Self::Array(inner, count) => alloc::format!("{}[{count}]", inner.name()),
            Self::Object(_) => "object".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    Buffer,
    One,
    OneArray,
    Two,
    TwoArray,
    /// With several samples in each point.
    TwoMany,
    TwoManyArray,
    Three,
    Cube,
    CubeArray,
}

impl Dimension {
    /// How many numbers a point takes, the number of the image included.
    pub const fn coordinates(self) -> u8 {
        match self {
            Self::Buffer | Self::One => 1,
            Self::OneArray | Self::Two | Self::TwoMany => 2,
            Self::TwoArray | Self::TwoManyArray | Self::Three | Self::Cube => 3,
            Self::CubeArray => 4,
        }
    }

    pub const fn is_array(self) -> bool {
        matches!(
            self,
            Self::OneArray | Self::TwoArray | Self::TwoManyArray | Self::CubeArray
        )
    }

    pub const fn is_many(self) -> bool {
        matches!(self, Self::TwoMany | Self::TwoManyArray)
    }
}

/// What a structured buffer does with its counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counter {
    None,
    Append,
    Consume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topology {
    Point,
    Line,
    Triangle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Textures and buffers whose format the card knows.
    Typed(Dimension),
    Structured(Counter),
    /// Loose bytes.
    Raw,
    /// Those of Direct3D 9 say which texture they are for.
    Sampler(Option<Dimension>),
    Comparison,
    Stream(Topology),
    /// `texture`: a name that only the effects use.
    Texture,
    /// `ConstantBuffer<T>` and `TextureBuffer<T>`. They are only seen when declaring them: then
    /// they are blocks.
    Constants {
        is_texture: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub kind: Kind,
    pub is_writable: bool,
    /// `RasterizerOrdered…`: whoever is painted first writes first.
    pub is_ordered: bool,
    pub element: Rc<Type>,
}

#[derive(Debug, PartialEq)]
pub struct Struct {
    pub name: String,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    pub semantic: Option<Semantic>,
    pub interpolation: Interpolation,
}

/// `TEXCOORD1`: the name and its number.
#[derive(Clone, Debug, PartialEq)]
pub struct Semantic {
    pub name: String,
    pub index: u32,
}

impl Semantic {
    pub fn parse(text: &str) -> Self {
        let name = text.trim_end_matches(|letter: char| letter.is_ascii_digit());
        Self {
            name: name.into(),
            index: text[name.len()..].parse().unwrap_or(0),
        }
    }
}

/// How a value changes from one vertex to another, with the numbers of the bytecode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Interpolation {
    #[default]
    Undefined = 0,
    Constant = 1,
    Linear = 2,
    LinearCentroid = 3,
    LinearNoPerspective = 4,
    LinearNoPerspectiveCentroid = 5,
    LinearSample = 6,
    LinearNoPerspectiveSample = 7,
}

/// `register(b0, space1)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Register {
    pub class: char,
    pub index: u32,
    pub space: u32,
}

/// The primitives a geometry shader receives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primitive {
    Point = 1,
    Line = 2,
    Triangle = 3,
    LineAdjacent = 6,
    TriangleAdjacent = 7,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Qualifiers {
    pub is_static: bool,
    pub is_const: bool,
    pub is_uniform: bool,
    /// `groupshared`.
    pub is_shared: bool,
    /// `globallycoherent`.
    pub is_coherent: bool,
    pub is_in: bool,
    pub is_out: bool,
    pub interpolation: Interpolation,
    pub primitive: Option<Primitive>,
}

/// Something with a name: global, local, parameter or member of a `cbuffer`.
#[derive(Clone, Debug)]
pub struct Variable {
    pub at: At,
    pub name: String,
    pub ty: Type,
    pub qualifiers: Qualifiers,
    pub semantic: Option<Semantic>,
    pub register: Option<Register>,
    /// `packoffset`, in numbers of four bytes.
    pub offset: Option<u32>,
    pub value: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct Buffer {
    pub at: At,
    pub name: String,
    pub is_texture: bool,
    pub register: Option<Register>,
    pub members: Vec<Variable>,
}

#[derive(Clone, Debug)]
pub struct Attribute {
    pub name: String,
    pub values: Vec<Expr>,
    /// `[RootSignature("…")]`, and where it is.
    pub text: Option<(At, String)>,
}

#[derive(Debug)]
pub struct Function {
    pub at: At,
    pub name: String,
    pub attributes: Vec<Attribute>,
    pub result: Type,
    pub semantic: Option<Semantic>,
    pub interpolation: Interpolation,
    pub parameters: Vec<Variable>,
    pub body: Vec<Statement>,
}

#[derive(Debug)]
pub enum Global {
    Variable(Variable),
    Buffer(Buffer),
}

/// A whole text.
#[derive(Debug, Default)]
pub struct Unit {
    /// In the order in which they are written, which decides their registers.
    pub globals: Vec<Global>,
    pub functions: Vec<Rc<Function>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Equal,
    NotEqual,
    /// Those of `&&` and `||`.
    Both,
    Either,
    And,
    Or,
    Xor,
    ShiftLeft,
    ShiftRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unary {
    Minus,
    Plus,
    Not,
    Complement,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub at: At,
    pub kind: Node,
}

#[derive(Clone, Debug)]
pub enum Node {
    Int(u32),
    Uint(u32),
    Float(f32),
    Bool(bool),
    Name(String),
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    /// `float3(…)`.
    Make(Type, Vec<Expr>),
    Method(Box<Expr>, String, Vec<Expr>),
    Cast(Type, Box<Expr>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    Select(Box<Expr>, Box<Expr>, Box<Expr>),
    Assign(Option<Binary>, Box<Expr>, Box<Expr>),
    /// `++` and `--`: whether it goes up, and whether its value is the previous one.
    Step {
        target: Box<Expr>,
        is_up: bool,
        is_after: bool,
    },
    /// `{ … }`.
    List(Vec<Expr>),
    Comma(Box<Expr>, Box<Expr>),
}

/// What a `[…]` asks of an `if` or a loop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Hint {
    #[default]
    None,
    /// `[branch]` and `[loop]`: with jumps.
    Jump,
    /// `[flatten]`: both sides, and choose.
    Flatten,
    /// `[unroll]`: at most so many turns.
    Unroll(Option<u32>),
}

#[derive(Clone, Debug)]
pub struct Statement {
    pub at: At,
    pub kind: Action,
}

#[derive(Clone, Debug)]
pub enum Action {
    Declare(Vec<Variable>),
    Do(Expr),
    If {
        condition: Expr,
        then: Vec<Statement>,
        otherwise: Vec<Statement>,
        hint: Hint,
    },
    /// `for` and `while`; `do` checks after the first turn.
    Loop {
        start: Vec<Statement>,
        condition: Option<Expr>,
        step: Option<Expr>,
        body: Vec<Statement>,
        is_checked_after: bool,
        hint: Hint,
    },
    Switch {
        value: Expr,
        /// The labels of each one, `None` for `default`, and what it does.
        cases: Vec<(Vec<Option<Expr>>, Vec<Statement>)>,
    },
    Return(Option<Expr>),
    Discard,
    Break,
    Continue,
    Block(Vec<Statement>),
}
