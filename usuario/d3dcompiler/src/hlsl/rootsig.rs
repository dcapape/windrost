//! The root signature that a shader carries: from the text of `[RootSignature("…")]` to the chunk
//! `RTS0`.
//!
//! The language is that of
//! <https://learn.microsoft.com/windows/win32/direct3d12/specifying-root-signatures-in-hlsl>, and what
//! the numbers of the chunk mean, that of `D3D12_VERSIONED_ROOT_SIGNATURE_DESC`.

use super::ast::*;
use super::code::Program;
use super::{At, Problem, Result, Stage};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// `D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND`.
const APPEND: u32 = !0;
const UNBOUNDED: u32 = !0;
/// From here on, the spaces belong to the system.
const RESERVED_SPACE: u32 = 0xFFFF_FFF0;

type Names = &'static [(&'static str, u32)];

const FLAGS: Names = &[
    ("ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT", 0x1),
    ("DENY_VERTEX_SHADER_ROOT_ACCESS", 0x2),
    ("DENY_HULL_SHADER_ROOT_ACCESS", 0x4),
    ("DENY_DOMAIN_SHADER_ROOT_ACCESS", 0x8),
    ("DENY_GEOMETRY_SHADER_ROOT_ACCESS", 0x10),
    ("DENY_PIXEL_SHADER_ROOT_ACCESS", 0x20),
    ("ALLOW_STREAM_OUTPUT", 0x40),
];
const DATA_VOLATILE: u32 = 0x2;
const DATA_WHILE_SET: u32 = 0x4;
const DATA_STATIC: u32 = 0x8;
const DATA: u32 = DATA_VOLATILE | DATA_WHILE_SET | DATA_STATIC;
const DESCRIPTORS_VOLATILE: u32 = 0x1;
const DESCRIPTOR_FLAGS: Names = &[
    ("DATA_VOLATILE", DATA_VOLATILE),
    ("DATA_STATIC_WHILE_SET_AT_EXECUTE", DATA_WHILE_SET),
    ("DATA_STATIC", DATA_STATIC),
];
const RANGE_FLAGS: Names = &[
    ("DESCRIPTORS_VOLATILE", DESCRIPTORS_VOLATILE),
    ("DATA_VOLATILE", DATA_VOLATILE),
    ("DATA_STATIC_WHILE_SET_AT_EXECUTE", DATA_WHILE_SET),
    ("DATA_STATIC", DATA_STATIC),
    ("DESCRIPTORS_STATIC_KEEPING_BUFFER_BOUNDS_CHECKS", 0x1_0000),
];
const VISIBILITIES: Names = &[
    ("SHADER_VISIBILITY_ALL", 0),
    ("SHADER_VISIBILITY_VERTEX", 1),
    ("SHADER_VISIBILITY_HULL", 2),
    ("SHADER_VISIBILITY_DOMAIN", 3),
    ("SHADER_VISIBILITY_GEOMETRY", 4),
    ("SHADER_VISIBILITY_PIXEL", 5),
];
const ADDRESSES: Names = &[
    ("TEXTURE_ADDRESS_WRAP", 1),
    ("TEXTURE_ADDRESS_MIRROR", 2),
    ("TEXTURE_ADDRESS_CLAMP", 3),
    ("TEXTURE_ADDRESS_BORDER", 4),
    ("TEXTURE_ADDRESS_MIRROR_ONCE", 5),
];
const COMPARISONS: Names = &[
    ("COMPARISON_NEVER", 1),
    ("COMPARISON_LESS", 2),
    ("COMPARISON_EQUAL", 3),
    ("COMPARISON_LESS_EQUAL", 4),
    ("COMPARISON_GREATER", 5),
    ("COMPARISON_NOT_EQUAL", 6),
    ("COMPARISON_GREATER_EQUAL", 7),
    ("COMPARISON_ALWAYS", 8),
];
const BORDERS: Names = &[
    ("STATIC_BORDER_COLOR_TRANSPARENT_BLACK", 0),
    ("STATIC_BORDER_COLOR_OPAQUE_BLACK", 1),
    ("STATIC_BORDER_COLOR_OPAQUE_WHITE", 2),
];
/// Without what goes before: the four families are the same, `0x80` apart.
const FILTERS: Names = &[
    ("MIN_MAG_MIP_POINT", 0x0),
    ("MIN_MAG_POINT_MIP_LINEAR", 0x1),
    ("MIN_POINT_MAG_LINEAR_MIP_POINT", 0x4),
    ("MIN_POINT_MAG_MIP_LINEAR", 0x5),
    ("MIN_LINEAR_MAG_MIP_POINT", 0x10),
    ("MIN_LINEAR_MAG_POINT_MIP_LINEAR", 0x11),
    ("MIN_MAG_LINEAR_MIP_POINT", 0x14),
    ("MIN_MAG_MIP_LINEAR", 0x15),
    ("ANISOTROPIC", 0x55),
];

/// With the numbers of `D3D12_DESCRIPTOR_RANGE_TYPE`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Class {
    Texture = 0,
    Writable = 1,
    Constants = 2,
    Sampler = 3,
}

impl Class {
    fn of(word: &str) -> Option<Self> {
        Some(match &word.to_ascii_lowercase()[..] {
            "srv" => Self::Texture,
            "uav" => Self::Writable,
            "cbv" => Self::Constants,
            "sampler" => Self::Sampler,
            _ => return None,
        })
    }

    fn letter(self) -> char {
        match self {
            Self::Texture => 't',
            Self::Writable => 'u',
            Self::Constants => 'b',
            Self::Sampler => 's',
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Texture => "SRV",
            Self::Writable => "UAV",
            Self::Constants => "CBV",
            Self::Sampler => "SAMPLER",
        }
    }

    /// `D3D12_ROOT_PARAMETER_TYPE`, when it goes without a table.
    fn parameter(self) -> u32 {
        match self {
            Self::Constants => 2,
            Self::Texture => 3,
            _ => 4,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Range {
    class: Class,
    register: u32,
    space: u32,
    count: u32,
    flags: u32,
    offset: u32,
}

#[derive(Clone, Debug)]
enum Content {
    Table(Vec<Range>),
    Constants {
        register: u32,
        space: u32,
        count: u32,
    },
    /// A range of a single one, which goes straight in the signature.
    Descriptor(Range),
}

#[derive(Clone, Debug)]
struct Parameter {
    visibility: u32,
    content: Content,
}

/// `D3D12_STATIC_SAMPLER_DESC`.
#[derive(Clone, Copy, Debug)]
struct Sampler {
    filter: u32,
    addresses: [u32; 3],
    bias: f32,
    anisotropy: u32,
    comparison: u32,
    border: u32,
    nearest: f32,
    farthest: f32,
    register: u32,
    space: u32,
    visibility: u32,
}

#[derive(Clone, Debug)]
pub struct RootSignature {
    /// Where its text is.
    at: At,
    /// 1 for 1.0, and 2 for 1.1.
    version: u32,
    flags: u32,
    parameters: Vec<Parameter>,
    samplers: Vec<Sampler>,
}

/// Registers that the signature gives to some stage.
struct Given {
    class: Class,
    visibility: u32,
    space: u32,
    first: u64,
    /// One more than the last one.
    end: u64,
    is_root: bool,
    place: String,
}

impl RootSignature {
    /// `is_first`: version 1.0, which has no flags for what is bound.
    pub fn parse(text: &str, at: At, is_first: bool) -> Result<Self> {
        let mut parser = Parser {
            rest: text.trim_start(),
            at,
            is_first,
        };
        let mut found = Self {
            at,
            version: if is_first { 1 } else { 2 },
            flags: 0,
            parameters: Vec::new(),
            samplers: Vec::new(),
        };
        parser.items(&mut found)?;
        found.check()?;
        Ok(found)
    }

    fn fail<T>(&self, message: String) -> Result<T> {
        Err(Problem::new(self.at, "X4614", message))
    }

    fn given(&self) -> Vec<Given> {
        let mut all = Vec::new();
        let mut add = |range: &Range, visibility, is_root, place| {
            let first = range.register as u64;
            let end = match range.count {
                UNBOUNDED => 1 << 32,
                count => first + count as u64,
            };
            all.push(Given {
                class: range.class,
                visibility,
                space: range.space,
                first,
                end,
                is_root,
                place,
            });
        };
        let single = |class, register, space| Range {
            class,
            register,
            space,
            count: 1,
            flags: 0,
            offset: 0,
        };
        for (number, one) in self.parameters.iter().enumerate() {
            let place = format!(
                "root parameter [{number}], visibility {}",
                seen(one.visibility)
            );
            match &one.content {
                Content::Table(ranges) => {
                    for (slot, range) in ranges.iter().enumerate() {
                        let place = format!("{place}, descriptor table slot [{slot}]");
                        add(range, one.visibility, false, place);
                    }
                }
                Content::Constants {
                    register, space, ..
                } => {
                    let range = single(Class::Constants, *register, *space);
                    add(&range, one.visibility, true, place);
                }
                Content::Descriptor(range) => add(range, one.visibility, true, place),
            }
        }
        for (number, one) in self.samplers.iter().enumerate() {
            let place = format!(
                "static sampler [{number}], visibility {}",
                seen(one.visibility)
            );
            let range = single(Class::Sampler, one.register, one.space);
            add(&range, one.visibility, false, place);
        }
        all
    }

    /// What Direct3D 12 would refuse to create.
    fn check(&self) -> Result {
        let wrong = |message| self.fail(format!("RootSignature creation failed: {message}"));
        for (number, one) in self.parameters.iter().enumerate() {
            match &one.content {
                Content::Constants { count: 0, .. } => {
                    return wrong("Root constants Num32BitValues should be > 0.".into());
                }
                Content::Descriptor(one) if (one.flags & DATA).count_ones() > 1 => {
                    let flags = one.flags;
                    return wrong(format!(
                        "Root descriptor flags cannot specify more than one DATA_* flag at a time \
                         (root descriptor flags {flags:x})."
                    ));
                }
                Content::Table(ranges) => {
                    let is_sampler = |one: &Range| one.class == Class::Sampler;
                    if ranges.iter().any(is_sampler) && !ranges.iter().all(is_sampler) {
                        return wrong(format!(
                            "Samplers cannot be mixed with other resource types in a descriptor \
                             table (root parameter [{number}])."
                        ));
                    }
                    let mut is_full = false;
                    for (slot, one) in ranges.iter().enumerate() {
                        let place =
                            format!("(descriptor table slot [{slot}], root parameter [{number}])");
                        if let Some(message) = one.problem(&place, &mut is_full) {
                            return wrong(message);
                        }
                    }
                }
                _ => {}
            }
        }
        for one in &self.samplers {
            if one.anisotropy > 16 {
                let given = one.anisotropy;
                return wrong(format!(
                    "Static sampler: MaxAnisotropy must be in the range [0 to 16].  {given} \
                     specified."
                ));
            }
            if !(-16.0..=15.99).contains(&one.bias) {
                let given = one.bias;
                return wrong(format!(
                    "Static sampler: MipLODBias must be in the range [-16.000000 to 15.990000].  \
                     {given:.6} specified."
                ));
            }
        }
        let given = self.given();
        for (number, one) in given.iter().enumerate() {
            let (name, place) = (one.class.name(), &one.place);
            if one.space >= RESERVED_SPACE {
                let space = one.space;
                return wrong(format!(
                    "RegisterSpace={space:#x} is invalid since RegisterSpace values in the range \
                     [0xfffffff0,0xffffffff] are reserved for system use ({place})."
                ));
            }
            let meets = |other: &&Given| {
                other.class == one.class
                    && other.space == one.space
                    && other.first < one.end
                    && one.first < other.end
                    && (other.visibility == one.visibility
                        || other.visibility == 0
                        || one.visibility == 0)
            };
            if let Some(other) = given[..number].iter().find(meets) {
                let other = &other.place;
                return wrong(format!(
                    "Shader register range of type {name} ({place}) overlaps with another shader \
                     register range ({other})."
                ));
            }
        }
        Ok(())
    }

    /// Does it give everything the shader uses?
    pub fn verify(&self, program: &Program) -> Result {
        let wrong = |message| self.fail(format!("RootSignature verification failed: {message}"));
        // The flag that leaves the stage without anything, and its visibility.
        let (denied, visibility) = match program.target.stage {
            Stage::Vertex => (0x2, 1),
            Stage::Geometry => (0x10, 4),
            Stage::Pixel => (0x20, 5),
            Stage::Compute => (0, 0),
        };
        let has_ranges = program.target.has_ranges();
        // The class, the space, the first register, how many, and whether it is a loose buffer.
        let mut needs = Vec::new();
        for one in program.blocks.iter().filter(|one| one.is_used) {
            let class = match one.is_texture {
                true => Class::Texture,
                false => Class::Constants,
            };
            needs.push((class, one.space, one.register, one.count, !one.is_texture));
        }
        for one in program.resources.iter().filter(|one| one.is_used()) {
            let class = match one.class() {
                's' => Class::Sampler,
                't' => Class::Texture,
                _ => Class::Writable,
            };
            let is_plain = matches!(one.object.kind, Kind::Raw | Kind::Structured(_));
            if has_ranges {
                needs.push((class, one.space, one.register, one.count, is_plain));
                continue;
            }
            for index in (0..one.count).filter(|index| one.uses(*index)) {
                needs.push((class, 0, one.register + index, 1, is_plain));
            }
        }
        if self.flags & denied != 0 && !needs.is_empty() {
            return wrong(
                "Shader has root bindings but root signature uses a DENY flag to disallow root \
                 binding access to the shader stage."
                    .into(),
            );
        }
        let given = self.given();
        for (class, space, register, count, is_plain) in needs {
            let first = register as u64;
            let end = match count {
                0 => 1 << 32,
                count => first + count as u64,
            };
            let found = given.iter().find(|one| {
                one.class == class
                    && one.space == space
                    && (one.visibility == 0 || one.visibility == visibility)
                    && one.first <= first
                    && end <= one.end
            });
            let name = match class {
                Class::Sampler => "sampler",
                class => class.name(),
            };
            match found {
                None => {
                    let count = if count == 0 { UNBOUNDED } else { count };
                    return wrong(format!(
                        "Shader {name} descriptor range (BaseShaderRegister={register}, \
                         NumDescriptors={count}, RegisterSpace={space}) is not fully bound in root \
                         signature"
                    ));
                }
                Some(one) if one.is_root && !is_plain => {
                    let what = match class {
                        Class::Texture => "resource object as a texture",
                        _ => "typed UAV",
                    };
                    return wrong(format!(
                        "A Shader is declaring a {what} using a register mapped to a root \
                         descriptor {name} (ShaderRegister={register}, RegisterSpace={space}).  SRV \
                         or UAV root descriptors can only be Raw or Structured buffers."
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The chunk `RTS0`.
    pub fn bytes(&self) -> Vec<u8> {
        let is_first = self.version == 1;
        let parameters = self.parameters.len() as u32;
        const HEADER: u32 = 24;
        let mut words = Vec::from([
            self.version,
            parameters,
            HEADER,
            self.samplers.len() as u32,
            0,
            self.flags,
        ]);
        // First what each one is, and then what they say.
        let start = words.len();
        for one in &self.parameters {
            let kind = match &one.content {
                Content::Table(_) => 0,
                Content::Constants { .. } => 1,
                Content::Descriptor(one) => one.class.parameter(),
            };
            words.extend([kind, one.visibility, 0]);
        }
        for (number, one) in self.parameters.iter().enumerate() {
            words[start + number * 3 + 2] = words.len() as u32 * 4;
            match &one.content {
                Content::Table(ranges) => {
                    let at = words.len() as u32 * 4 + 8;
                    words.extend([ranges.len() as u32, at]);
                    for one in ranges {
                        words.extend([one.class as u32, one.count, one.register, one.space]);
                        words.extend((!is_first).then_some(one.flags));
                        words.push(one.offset);
                    }
                }
                Content::Constants {
                    register,
                    space,
                    count,
                } => words.extend([*register, *space, *count]),
                Content::Descriptor(one) => {
                    words.extend([one.register, one.space]);
                    words.extend((!is_first).then_some(one.flags));
                }
            }
        }
        words[4] = words.len() as u32 * 4;
        for one in &self.samplers {
            words.push(one.filter);
            words.extend(one.addresses);
            words.extend([
                one.bias.to_bits(),
                one.anisotropy,
                one.comparison,
                one.border,
                one.nearest.to_bits(),
                one.farthest.to_bits(),
                one.register,
                one.space,
                one.visibility,
            ]);
        }
        words.into_iter().flat_map(u32::to_le_bytes).collect()
    }
}

impl Range {
    /// `is_full`: whether one before it in the table has no end.
    fn problem(&self, place: &str, is_full: &mut bool) -> Option<String> {
        let flags = self.flags;
        let (first, count) = (self.register, self.count);
        if count == 0 {
            return Some(format!("NumDescriptors cannot be 0 {place}."));
        }
        if self.class == Class::Sampler && flags & DATA != 0 {
            return Some(format!(
                "Sampler descriptor ranges can't specify DATA_* flags since there is no data \
                 pointed to by samplers (descriptor range flags {flags:x})."
            ));
        }
        if (flags & DATA).count_ones() > 1 {
            return Some(format!(
                "Descriptor range flags cannot specify more than one DATA_* flag at a time \
                 (descriptor range flags {flags:x})."
            ));
        }
        if flags & DESCRIPTORS_VOLATILE != 0 && flags & DATA_STATIC != 0 {
            return Some(format!(
                "Descriptor range flags cannot specify DESCRIPTORS_VOLATILE with the DATA_STATIC \
                 flag at the same time (descriptor range flags {flags:x})."
            ));
        }
        if count != UNBOUNDED && first.checked_add(count - 1).is_none() {
            return Some(format!(
                "Overflow for shader register range: BaseShaderRegister={first}, \
                 NumDescriptor={count}; {place}."
            ));
        }
        if *is_full && self.offset == APPEND {
            return Some(format!(
                "Cannot append range with implicit lower bound after an unbounded range {place}."
            ));
        }
        *is_full = count == UNBOUNDED;
        None
    }
}

fn seen(visibility: u32) -> &'static str {
    let found = VISIBILITIES.iter().find(|(_, one)| *one == visibility);
    found.map_or("", |(name, _)| &name["SHADER_VISIBILITY_".len()..])
}

struct Parser<'a> {
    /// What is left, without spaces in front.
    rest: &'a str,
    at: At,
    is_first: bool,
}

impl<'a> Parser<'a> {
    fn error<T>(&self, code: &'static str, message: String) -> Result<T> {
        Err(Problem::new(self.at, code, message))
    }

    /// The next word, number or sign. Empty at the end.
    fn peek(&self) -> &'a str {
        let is_part = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
        let is_number = |letter: char| is_part(letter) || letter == '.';
        let bytes = self.rest.as_bytes();
        let length = match bytes.first() {
            None => 0,
            Some(b'-' | b'+' | b'.' | b'0'..=b'9') => {
                let end = self.rest[1..].find(|letter| !is_number(letter));
                let mut end = end.map_or(bytes.len(), |end| end + 1);
                // `1e-3`.
                if matches!(bytes[end - 1], b'e' | b'E')
                    && matches!(bytes.get(end), Some(b'-' | b'+'))
                {
                    let more = self.rest[end + 1..].find(|letter| !is_number(letter));
                    end = more.map_or(bytes.len(), |more| end + 1 + more);
                }
                end
            }
            Some(_) => match self.rest.find(|letter| !is_part(letter)) {
                None => bytes.len(),
                Some(0) => self.rest.chars().next().map_or(0, char::len_utf8),
                Some(end) => end,
            },
        };
        &self.rest[..length]
    }

    fn next(&mut self) -> &'a str {
        let found = self.peek();
        self.rest = self.rest[found.len()..].trim_start();
        found
    }

    fn eat(&mut self, sign: &str) -> bool {
        let is_it = self.peek() == sign;
        if is_it {
            self.next();
        }
        is_it
    }

    fn unexpected<T>(&self, found: &str) -> Result<T> {
        self.error("X4612", format!("Unexpected token '{found}'"))
    }

    fn expect(&mut self, sign: &str) -> Result {
        match self.next() {
            found if found == sign => Ok(()),
            found => self.unexpected(found),
        }
    }

    fn items(&mut self, found: &mut RootSignature) -> Result {
        let mut has_flags = false;
        // A comma at the end is allowed.
        while !self.rest.is_empty() {
            let word = self.next();
            match &word.to_ascii_lowercase()[..] {
                "rootflags" => {
                    if core::mem::replace(&mut has_flags, true) {
                        let message = "RootFlags cannot be specified more than once";
                        return self.error("X4613", message.into());
                    }
                    self.expect("(")?;
                    found.flags = self.flags(FLAGS, "root signature")?;
                    self.expect(")")?;
                }
                "rootconstants" => found.parameters.push(self.constants()?),
                "cbv" | "srv" | "uav" => {
                    let class = Class::of(word).unwrap_or(Class::Constants);
                    let (range, visibility) = self.range(class, false)?;
                    found.parameters.push(Parameter {
                        visibility,
                        content: Content::Descriptor(range),
                    });
                }
                "descriptortable" => found.parameters.push(self.table()?),
                "staticsampler" => found.samplers.push(self.sampler()?),
                _ => {
                    let message = format!("Unexpected token '{word}' when parsing root signature");
                    return self.error("X4612", message);
                }
            }
            if !self.rest.is_empty() && !self.eat(",") {
                let message = format!("Expected ',', found: '{}'", self.peek());
                return self.error("X4612", message);
            }
        }
        Ok(())
    }

    /// `(b0, name = value, …)`, in any order. `take` reads the value of each name, and says whether
    /// it knows it. It gives the register.
    fn arguments(
        &mut self,
        item: &str,
        letter: char,
        mut take: impl FnMut(&mut Self, &str) -> Result<bool>,
    ) -> Result<u32> {
        self.expect("(")?;
        let mut names: Vec<String> = Vec::new();
        let mut register = None;
        loop {
            let word = self.next();
            let once = |parser: &Self, names: &[String], name: &str, shown: &str| match names
                .iter()
                .any(|one| one == name)
            {
                true => {
                    let message = format!("Parameter '{shown}' can be specified only once");
                    parser.error("X4612", message)
                }
                false => Ok(()),
            };
            if self.eat("=") {
                let name = word.to_ascii_lowercase();
                once(self, &names, &name, word)?;
                if !take(self, &name)? {
                    return self.unexpected(word);
                }
                names.push(name);
            } else {
                let digits = word.strip_prefix(['b', 't', 'u', 's']);
                let Some(number) = digits.and_then(|digits| digits.parse().ok()) else {
                    return self.unexpected(word);
                };
                once(self, &names, "", "shader register")?;
                if !word.starts_with(letter) {
                    let message =
                        format!("Incorrect register type '{word}' in {item} (expected {letter}#)");
                    return self.error("X4617", message);
                }
                register = Some(number);
                names.push(String::new());
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        match register {
            Some(register) => Ok(register),
            None => {
                let message = format!("shader register must be defined for each {item}");
                self.error("X4616", message)
            }
        }
    }

    fn integer(&mut self) -> Result<u32> {
        let word = self.next();
        match word.parse() {
            Ok(number) if word.starts_with(|letter: char| letter.is_ascii_digit()) => Ok(number),
            _ => self.unexpected(word),
        }
    }

    fn real(&mut self) -> Result<f32> {
        let word = self.next();
        let digits = word.strip_suffix(['f', 'F']).unwrap_or(word);
        match digits.parse() {
            // `inf` and `nan` are words.
            Ok(number) if digits.ends_with(|last: char| last.is_ascii_digit() || last == '.') => {
                Ok(number)
            }
            _ => self.unexpected(word),
        }
    }

    fn named(&mut self, names: Names, what: &str) -> Result<u32> {
        let word = self.next();
        match find(names, word) {
            Some(value) => Ok(value),
            None => self.error("X4612", format!("Unexpected {what} value: '{word}'.")),
        }
    }

    /// `0`, or names joined with `|`.
    fn flags(&mut self, names: Names, what: &str) -> Result<u32> {
        if self.eat("0") {
            return Ok(0);
        }
        let mut all = 0;
        loop {
            let word = self.next();
            let Some(value) = find(names, word) else {
                let message = match word.starts_with(|letter: char| letter.is_ascii_digit()) {
                    true => {
                        let mut what = what.to_string();
                        what[..1].make_ascii_uppercase();
                        format!(
                            "{what} flag values can only be 0 or flag enum values, found: '{word}'"
                        )
                    }
                    false => format!("Expected a {what} flag value, found: '{word}'"),
                };
                return self.error("X4612", message);
            };
            all |= value;
            if !self.eat("|") {
                return Ok(all);
            }
        }
    }

    fn visibility(&mut self) -> Result<u32> {
        self.named(VISIBILITIES, "visibility")
    }

    fn constants(&mut self) -> Result<Parameter> {
        let (mut space, mut visibility, mut count) = (0, 0, None);
        let register = self.arguments("RootConstants", 'b', |parser, name| {
            match name {
                "num32bitconstants" => count = Some(parser.integer()?),
                "space" => space = parser.integer()?,
                "visibility" => visibility = parser.visibility()?,
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        let Some(count) = count else {
            let message = "num32BitConstants must be defined for each RootConstants";
            return self.error("X4616", message.into());
        };
        Ok(Parameter {
            visibility,
            content: Content::Constants {
                register,
                space,
                count,
            },
        })
    }

    /// `CBV(…)`, alone or in a table, and its visibility.
    fn range(&mut self, class: Class, is_in_table: bool) -> Result<(Range, u32)> {
        let mut range = Range {
            class,
            register: 0,
            space: 0,
            count: 1,
            flags: 0,
            offset: APPEND,
        };
        let mut visibility = 0;
        range.register = self.arguments(class.name(), class.letter(), |parser, name| {
            match name {
                "space" => range.space = parser.integer()?,
                "visibility" if !is_in_table => visibility = parser.visibility()?,
                "flags" => {
                    let (names, what) = match is_in_table {
                        true => (RANGE_FLAGS, "descriptor range"),
                        false => (DESCRIPTOR_FLAGS, "root descriptor"),
                    };
                    range.flags = parser.flags(names, what)?;
                    if parser.is_first {
                        let what = if is_in_table {
                            "Descriptor range"
                        } else {
                            "Root descriptor"
                        };
                        let message = format!("{what} flags cannot be specified for root_sig_1_0");
                        return parser.error("X4619", message);
                    }
                }
                "numdescriptors" if is_in_table => {
                    range.count = match parser.peek().eq_ignore_ascii_case("unbounded") {
                        true => {
                            parser.next();
                            UNBOUNDED
                        }
                        false => parser.integer()?,
                    };
                }
                "offset" if is_in_table => {
                    const NAME: &str = "DESCRIPTOR_RANGE_OFFSET_APPEND";
                    range.offset = match parser.peek().eq_ignore_ascii_case(NAME) {
                        true => {
                            parser.next();
                            APPEND
                        }
                        false => parser.integer()?,
                    };
                }
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        Ok((range, visibility))
    }

    fn table(&mut self) -> Result<Parameter> {
        self.expect("(")?;
        let mut visibility = None;
        let mut ranges = Vec::new();
        loop {
            let word = self.next();
            if let Some(class) = Class::of(word) {
                ranges.push(self.range(class, true)?.0);
            } else if word.eq_ignore_ascii_case("visibility") {
                if visibility.is_some() {
                    let message = "Parameter 'visibility' can be specified only once";
                    return self.error("X4612", message.into());
                }
                self.expect("=")?;
                visibility = Some(self.visibility()?);
            } else {
                return self.unexpected(word);
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(Parameter {
            visibility: visibility.unwrap_or(0),
            content: Content::Table(ranges),
        })
    }

    fn sampler(&mut self) -> Result<Sampler> {
        let mut one = Sampler {
            filter: 0x55,
            addresses: [1; 3],
            bias: 0.0,
            anisotropy: 16,
            comparison: 4,
            border: 2,
            nearest: 0.0,
            farthest: f32::MAX,
            register: 0,
            space: 0,
            visibility: 0,
        };
        one.register = self.arguments("StaticSampler", 's', |parser, name| {
            let address = |parser: &mut Self| parser.named(ADDRESSES, "texture address mode");
            match name {
                "filter" => one.filter = parser.filter()?,
                "addressu" => one.addresses[0] = address(parser)?,
                "addressv" => one.addresses[1] = address(parser)?,
                "addressw" => one.addresses[2] = address(parser)?,
                "miplodbias" => one.bias = parser.real()?,
                "maxanisotropy" => one.anisotropy = parser.integer()?,
                "comparisonfunc" => {
                    one.comparison = parser.named(COMPARISONS, "comparison function")?;
                }
                "bordercolor" => one.border = parser.named(BORDERS, "border color")?,
                "minlod" => one.nearest = parser.real()?,
                "maxlod" => one.farthest = parser.real()?,
                "space" => one.space = parser.integer()?,
                "visibility" => one.visibility = parser.visibility()?,
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        Ok(one)
    }

    /// `FILTER_COMPARISON_MIN_MAG_MIP_LINEAR`.
    fn filter(&mut self) -> Result<u32> {
        const FAMILIES: Names = &[
            ("FILTER_COMPARISON_", 0x80),
            ("FILTER_MINIMUM_", 0x100),
            ("FILTER_MAXIMUM_", 0x180),
            ("FILTER_", 0),
        ];
        let word = self.next();
        let upper = word.to_ascii_uppercase();
        let found = FAMILIES.iter().find_map(|(start, base)| {
            find(FILTERS, upper.strip_prefix(start)?).map(|value| base + value)
        });
        match found {
            Some(value) => Ok(value),
            None => self.error("X4612", format!("Unexpected filter value: '{word}'.")),
        }
    }
}

fn find(names: Names, word: &str) -> Option<u32> {
    let mut names = names.iter();
    let found = names.find(|(name, _)| name.eq_ignore_ascii_case(word));
    found.map(|(_, value)| *value)
}
