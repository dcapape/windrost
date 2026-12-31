//! What a type library says, already in memory.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub type Text = Vec<u16>;
/// A `GUID` as it is in memory.
pub type Id = [u8; 16];

pub const NO_ID: Id = [0; 16];
/// `MEMBERID_NIL`: the type itself.
pub const NIL: i32 = -1;
/// What each type takes up in the file's table. Types are named by their place in it.
pub const TYPE_SIZE: u32 = 0x64;
/// What each foreign type takes up in its own. They are named by their place, plus one.
/// `LIBFLAG_FHASDISKIMAGE`.
pub const HAS_DISK_IMAGE: u16 = 8;
pub const IMPORT_SIZE: u32 = 12;

/// `TYPEKIND`.
pub mod which {
    pub const ENUM: u32 = 0;
    pub const RECORD: u32 = 1;
    pub const MODULE: u32 = 2;
    pub const INTERFACE: u32 = 3;
    pub const DISPATCH: u32 = 4;
    pub const CLASS: u32 = 5;
    pub const ALIAS: u32 = 6;
    pub const UNION: u32 = 7;
}

/// `TYPEFLAGS`.
pub mod flag {
    pub const DUAL: u32 = 0x40;
    pub const OLE: u32 = 0x100;
    pub const DISPATCHABLE: u32 = 0x1000;
}

/// `INVOKEKIND`, `FUNCKIND`, `VARKIND` and `PARAMFLAGS`.
pub mod how {
    pub const GET: u32 = 2;
    pub const PUT: u32 = 4;
    pub const PUT_REFERENCE: u32 = 8;

    pub const FUNCTION_PURE: u32 = 1;
    pub const FUNCTION_STATIC: u32 = 3;
    pub const FUNCTION_DISPATCH: u32 = 4;

    pub const IN_INSTANCE: u32 = 0;
    pub const CONSTANT: u32 = 2;
    pub const VARIABLE_DISPATCH: u32 = 3;

    pub const OUT: u16 = 2;
    pub const LANGUAGE: u16 = 4;
    pub const RETURNED: u16 = 8;
    pub const OPTIONAL: u16 = 0x10;
    pub const HAS_DEFAULT: u16 = 0x20;
}

/// Types that only exist in libraries, besides those of `VARIANT`.
pub mod only {
    pub const VOID: u16 = 24;
    pub const RESULT: u16 = 25;
    pub const POINTER: u16 = 26;
    pub const LIST: u16 = 27;
    pub const TABLE: u16 = 28;
    pub const NAMED: u16 = 29;
    pub const TEXT: u16 = 30;
    pub const WIDE_TEXT: u16 = 31;
    pub const RECORD: u16 = 36;
}

/// The type of a piece of data (`TYPEDESC`).
#[derive(Clone, PartialEq)]
pub enum Kind {
    Simple(u16),
    Pointer(Box<Kind>),
    /// A `SAFEARRAY`.
    List(Box<Kind>),
    /// A fixed array: how many and from which number in each dimension.
    Table(Box<Kind>, Vec<(u32, i32)>),
    /// Another type, by its number (`HREFTYPE`).
    Named(u32),
}

#[derive(Clone, PartialEq)]
pub enum Constant {
    /// The type and what is in its place in a `VARIANT`.
    Number(u16, u64),
    Text(Text),
}

/// Data that anyone adds, by its identifier.
pub type Custom = Vec<(Id, Constant)>;

#[derive(Clone, Default)]
pub struct Help {
    pub text: Option<Text>,
    pub topic: u32,
    /// Which number the text has in the library of texts.
    pub text_number: u32,
}

#[derive(Clone)]
pub struct Parameter {
    pub name: Option<Text>,
    pub kind: Kind,
    pub flags: u16,
    pub default: Option<Constant>,
    pub custom: Custom,
}

/// How a function is looked up in the DLL that has it.
#[derive(Clone)]
pub enum Entry {
    Name(Text),
    Number(u16),
}

#[derive(Clone)]
pub struct Function {
    pub id: i32,
    pub name: Option<Text>,
    pub kind: u32,
    pub how: u32,
    pub convention: u32,
    pub returns: Kind,
    pub parameters: Vec<Parameter>,
    pub optional: i16,
    /// Where it is in the function table, in bytes.
    pub place: u16,
    pub flags: u32,
    pub help: Help,
    pub library: Option<Text>,
    pub entry: Option<Entry>,
    pub custom: Custom,
}

#[derive(Clone)]
pub enum Place {
    Offset(u32),
    Constant(Constant),
}

#[derive(Clone)]
pub struct Variable {
    pub id: i32,
    pub name: Option<Text>,
    pub kind: Kind,
    pub storage: u32,
    pub place: Place,
    pub flags: u32,
    pub help: Help,
    pub custom: Custom,
}

/// A base interface, or one of those of a class.
#[derive(Clone)]
pub struct Base {
    pub number: u32,
    pub flags: u32,
    pub custom: Custom,
}

#[derive(Clone)]
pub struct Type {
    pub name: Text,
    pub which: u32,
    pub flags: u32,
    pub id: Id,
    pub version: (u16, u16),
    pub help: Help,
    pub custom: Custom,
    pub align: u16,
    pub size: u32,
    pub table_size: u16,
    pub functions: Vec<Function>,
    pub variables: Vec<Variable>,
    pub bases: Vec<Base>,
    pub alias: Option<Kind>,
    /// The DLL of a module.
    pub library: Option<Text>,
}

impl Type {
    pub fn new(name: Text, which: u32) -> Self {
        Self {
            name,
            which,
            flags: 0,
            id: NO_ID,
            version: (0, 0),
            help: Help::default(),
            custom: Custom::new(),
            align: 4,
            size: 0,
            table_size: 0,
            functions: Vec::new(),
            variables: Vec::new(),
            bases: Vec::new(),
            alias: None,
            library: None,
        }
    }

    /// It is stored as an interface, and can also be seen as a list of names.
    pub fn is_dual(&self) -> bool {
        self.which == which::DISPATCH && self.flags & flag::DUAL != 0
    }
}

/// Which library it is, without having it.
#[derive(Clone, PartialEq)]
pub struct Source {
    pub id: Id,
    pub language: u32,
    pub version: (u16, u16),
    pub file: Text,
}

#[derive(Clone, PartialEq)]
pub enum Sought {
    Id(Id),
    Index(u32),
}

/// A type of another library.
#[derive(Clone, PartialEq)]
pub struct Import {
    /// From which library: its place in `sources`.
    pub source: usize,
    pub which: u32,
    pub sought: Sought,
}

#[derive(Clone)]
pub struct Library {
    pub name: Option<Text>,
    pub id: Id,
    pub language: u32,
    /// `SYSKIND`.
    pub system: u32,
    pub version: (u16, u16),
    pub flags: u16,
    pub help: Help,
    pub help_file: Option<Text>,
    pub text_file: Option<Text>,
    pub custom: Custom,
    pub types: Vec<Arc<Type>>,
    pub sources: Vec<Source>,
    pub imports: Vec<Import>,
    /// `IDispatch`, if any uses it: it is the base of those that only go by name.
    pub dispatch: Option<u32>,
    /// How many distinct names there are and how many letters they add up to.
    pub names: (u32, u32),
}

pub const SYSTEM_32: u32 = 1;
pub const SYSTEM_64: u32 = 3;

impl Library {
    pub fn new(system: u32) -> Self {
        Self {
            name: None,
            id: NO_ID,
            language: 0,
            system,
            version: (0, 0),
            flags: 0,
            help: Help::default(),
            help_file: None,
            text_file: None,
            custom: Custom::new(),
            types: Vec::new(),
            sources: Vec::new(),
            imports: Vec::new(),
            dispatch: None,
            names: (0, 0),
        }
    }

    pub fn own(&self, number: u32) -> Option<&Arc<Type>> {
        match number % TYPE_SIZE {
            0 => self.types.get((number / TYPE_SIZE) as usize),
            _ => None,
        }
    }
}

/// Whether two names are the same one: case does not matter.
pub fn is_same(first: &[u16], second: &[u16]) -> bool {
    let lower = |text: &[u16]| -> alloc::string::String {
        char::decode_utf16(text.iter().copied())
            .flat_map(|unit| unit.unwrap_or('\u{FFFD}').to_lowercase())
            .collect()
    };
    first == second || first.len() == second.len() && lower(first) == lower(second)
}

/// What page 1252 has from 0x80 to 0x9F.
const EXTRA: [u16; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
];

/// The texts of a file are in page 1252, or in UTF-8 if windrost made it with letters that page does
/// not have.
pub fn decode(bytes: &[u8]) -> Text {
    if let Ok(text) = core::str::from_utf8(bytes) {
        return text.encode_utf16().collect();
    }
    let widen = |&byte: &u8| match byte {
        0x80..0xA0 => EXTRA[byte as usize - 0x80],
        _ => byte as u16,
    };
    bytes.iter().map(widen).collect()
}

pub fn encode(text: &[u16]) -> Vec<u8> {
    let narrow = |&unit: &u16| match unit {
        0..0x80 | 0xA0..0x100 => Some(unit as u8),
        _ => EXTRA
            .iter()
            .position(|&one| one == unit)
            .map(|at| at as u8 + 0x80),
    };
    let bytes: Option<Vec<u8>> = text.iter().map(narrow).collect();
    // Some bytes that happened to be UTF-8 would be misread.
    match bytes {
        Some(bytes) if decode(&bytes) == text => bytes,
        _ => alloc::string::String::from_utf16_lossy(text).into_bytes(),
    }
}
