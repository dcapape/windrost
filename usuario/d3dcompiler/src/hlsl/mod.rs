//! The compiler: from HLSL text to the bytecode of Direct3D.
//!
//! ```text
//! text -> preprocess -> lex -> parse -> lower -> clean -> dxbc (4.0 to 5.1) or legacy (2.0 and 3.0)
//! ```

pub mod ast;
pub mod clean;
pub mod code;
pub mod dxbc;
pub mod intrinsics;
pub mod layout;
pub mod legacy;
pub mod lex;
pub mod lower;
pub mod math;
pub mod objects;
pub mod parse;
pub mod places;
pub mod preprocess;
pub mod rootsig;
pub mod signature;

use alloc::string::String;
use alloc::vec::Vec;

/// Where something is in the text: the number of the file, the line and the column.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct At {
    pub file: u16,
    pub line: u32,
    pub column: u32,
}

/// Why it cannot be compiled.
#[derive(Clone, Debug)]
pub struct Problem {
    pub at: At,
    /// The number Microsoft's compiler gives to errors like this one, with its letter.
    pub code: &'static str,
    pub message: String,
}

pub type Result<T = ()> = core::result::Result<T, Problem>;

impl Problem {
    pub fn new(at: At, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            at,
            code,
            message: message.into(),
        }
    }

    /// The way the programs that show or read the errors expect it.
    pub fn text(&self, files: &[String]) -> String {
        let At { file, line, column } = self.at;
        let (code, message) = (self.code, &self.message);
        match files.get(file as usize) {
            Some(name) if line > 0 => {
                alloc::format!("{name}({line},{column}): error {code}: {message}\n")
            }
            _ => alloc::format!("error {code}: {message}\n"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Vertex,
    Pixel,
    Geometry,
    Compute,
}

/// What to compile for: `ps_5_0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub stage: Stage,
    pub major: u32,
    pub minor: u32,
}

impl Target {
    pub fn parse(profile: &str) -> core::result::Result<Self, String> {
        let unknown = || alloc::format!("error X3506: unrecognized compiler target '{profile}'\n");
        let mut parts = profile.splitn(3, '_');
        let stage = match parts.next() {
            Some("vs") => Stage::Vertex,
            Some("ps") => Stage::Pixel,
            Some("gs") => Stage::Geometry,
            Some("cs") => Stage::Compute,
            _ => return Err(unknown()),
        };
        let major: u32 = parts
            .next()
            .and_then(|n| n.parse().ok())
            .ok_or_else(unknown)?;
        let rest = parts.next().ok_or_else(unknown)?;
        // `ps_4_0_level_9_1` also carries a version for old cards, which nobody here needs.
        let (minor, _) = rest.split_once("_level_").unwrap_or((rest, ""));
        let minor = match minor {
            // `ps_2_a`, `ps_2_b` and `vs_3_sw` are the same with more room.
            "a" | "b" | "sw" if major < 4 => 0,
            minor => minor.parse().map_err(|_| unknown())?,
        };
        let exists = match (stage, major, minor) {
            (Stage::Vertex | Stage::Pixel, 2 | 3, 0) => true,
            (Stage::Vertex | Stage::Pixel | Stage::Geometry, 4, 0 | 1) => true,
            (Stage::Compute, 4, 0 | 1) => true,
            (_, 5, 0 | 1) => true,
            _ => false,
        };
        match exists {
            true => Ok(Self {
                stage,
                major,
                minor,
            }),
            false => Err(unknown()),
        }
    }

    /// The stage of a profile: `ps`.
    pub fn letters(&self) -> &'static str {
        match self.stage {
            Stage::Vertex => "vs",
            Stage::Pixel => "ps",
            Stage::Geometry => "gs",
            Stage::Compute => "cs",
        }
    }

    /// `ps_5_0`.
    pub fn name(&self) -> String {
        alloc::format!("{}_{}_{}", self.letters(), self.major, self.minor)
    }

    /// The Direct3D 9 ones: only floating-point numbers and no real jumps.
    pub fn is_legacy(&self) -> bool {
        self.major < 4
    }

    /// From 5.1 on, what the program binds goes in ranges with a register space, and the one that
    /// is used can be chosen while running.
    pub fn has_ranges(&self) -> bool {
        (self.major, self.minor) >= (5, 1)
    }
}

/// `D3DCOMPILE_*`.
pub mod flag {
    pub const ROW_MAJOR: u32 = 0x8;
    pub const COMPATIBLE: u32 = 0x1000;
    /// `D3DCOMPILE_ENABLE_UNBOUNDED_DESCRIPTOR_TABLES`.
    pub const UNBOUNDED: u32 = 0x10_0000;
}

/// The root signature alone, for the targets `rootsig_1_0` and `rootsig_1_1`. The text ends with
/// an attribute that names it.
pub fn root_signature(text: &str, is_first: bool) -> core::result::Result<Vec<u8>, String> {
    let mut files = Vec::new();
    let result = (|| {
        let tokens = lex::lex(text, &mut files)?;
        let (at, text) = parse::last_text(tokens)?;
        let root = rootsig::RootSignature::parse(&text, at, is_first)?;
        Ok(dxbc::container(&[(*b"RTS0", &root.bytes())]))
    })();
    result.map_err(|problem: Problem| problem.text(&files))
}

/// Compiles the already preprocessed text.
pub fn compile(
    text: &str,
    entry: &str,
    target: Target,
    flags: u32,
) -> core::result::Result<Vec<u8>, String> {
    let mut files = Vec::new();
    let result = (|| {
        let tokens = lex::lex(text, &mut files)?;
        let unit = parse::parse(tokens, flags & flag::ROW_MAJOR != 0, target)?;
        let mut program = lower::lower(&unit, entry, target, flags)?;
        clean::clean(&mut program);
        lower::finish(&mut program)?;
        match target.is_legacy() {
            true => legacy::emit(&program, flags),
            false => dxbc::emit(&program, flags),
        }
    })();
    result.map_err(|problem| problem.text(&files))
}
