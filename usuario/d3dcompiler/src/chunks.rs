//! What a compiled shader has inside: its container, its signatures and its resource descriptions.
//!
//! The idea and the names of the chunks come from `d3dcompiler/container.rs` and `chunks.rs` of WIE.

use alloc::vec::Vec;

/// A piece of data that may be damaged: reading outside gives `None`.
#[derive(Clone, Copy)]
pub struct Data<'a>(pub &'a [u8]);

impl<'a> Data<'a> {
    pub fn word(self, at: usize) -> Option<u32> {
        let bytes = self.0.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    pub fn half(self, at: usize) -> Option<u16> {
        let bytes = self.0.get(at..at.checked_add(2)?)?;
        Some(u16::from_le_bytes(bytes.try_into().ok()?))
    }

    /// A text that ends in zero, with its zero.
    pub fn text(self, at: usize) -> Option<&'a [u8]> {
        let rest = self.0.get(at..)?;
        let end = rest.iter().position(|byte| *byte == 0)?;
        Some(&rest[..end + 1])
    }

    /// The same one, to be shown.
    pub fn name(self, at: usize) -> Option<&'a str> {
        let text = self.text(at)?;
        core::str::from_utf8(&text[..text.len() - 1]).ok()
    }
}

pub type Tag = [u8; 4];

#[derive(Clone, Copy)]
pub struct Chunk<'a> {
    pub tag: Tag,
    pub data: &'a [u8],
}

/// The chunks of a container.
pub fn open(bytes: &[u8]) -> Option<Vec<Chunk<'_>>> {
    let data = Data(bytes);
    if !bytes.starts_with(b"DXBC") || data.word(24)? as usize > bytes.len() {
        return None;
    }
    let count = data.word(28)? as usize;
    if count > bytes.len() / 4 {
        return None;
    }
    let chunk = |index: usize| {
        let at = data.word(32 + index * 4)? as usize;
        let size = data.word(at.checked_add(4)?)? as usize;
        let start = at + 8;
        Some(Chunk {
            tag: bytes.get(at..at + 4)?.try_into().ok()?,
            data: bytes.get(start..start.checked_add(size)?)?,
        })
    };
    (0..count).map(chunk).collect()
}

pub fn find<'a>(chunks: &[Chunk<'a>], tags: &[Tag]) -> Option<Chunk<'a>> {
    chunks.iter().find(|one| tags.contains(&one.tag)).copied()
}

pub const INPUTS: [Tag; 2] = [*b"ISGN", *b"ISG1"];
pub const OUTPUTS: [Tag; 3] = [*b"OSGN", *b"OSG5", *b"OSG1"];
pub const PATCHES: [Tag; 2] = [*b"PCSG", *b"PSG1"];
pub const PROGRAMS: [Tag; 2] = [*b"SHDR", *b"SHEX"];

/// An element of a signature. The texts are said by their place in the chunk.
#[derive(Clone, Copy)]
pub struct Element {
    pub stream: u32,
    pub name: usize,
    pub index: u32,
    pub system: u32,
    pub component: u32,
    pub register: u32,
    pub mask: u8,
    pub used: u8,
    pub precision: u32,
}

/// The number of each output of a pixel shader, which its chunk does not say.
fn output_kind(name: &str) -> u32 {
    const KINDS: [(&str, u32); 6] = [
        ("SV_Target", 64),
        ("SV_Depth", 65),
        ("SV_Coverage", 66),
        ("SV_DepthGreaterEqual", 67),
        ("SV_DepthLessEqual", 68),
        ("SV_StencilRef", 69),
    ];
    let found = KINDS
        .iter()
        .find(|(known, _)| name.eq_ignore_ascii_case(known));
    found.map_or(0, |(_, number)| *number)
}

/// Where the declaration `op` is, in words, inside a program.
pub fn declaration(program: Data, op: u32) -> Option<usize> {
    let mut at = 2;
    loop {
        let token = program.word(at * 4)?;
        let length = match token & 0x7FF {
            found if found == op => return Some(at),
            // The custom data says its length apart.
            53 => program.word(at * 4 + 4)? as usize,
            _ => (token >> 24 & 0x7F) as usize,
        };
        if length == 0 {
            return None;
        }
        at += length;
    }
}

pub fn signature(chunk: &Chunk) -> Vec<Element> {
    let data = Data(chunk.data);
    let (has_stream, has_precision) = match &chunk.tag {
        b"OSG5" => (true, false),
        b"ISG1" | b"OSG1" | b"PSG1" => (true, true),
        _ => (false, false),
    };
    let size = 24 + 4 * has_stream as usize + 4 * has_precision as usize;
    let read = |index: usize| {
        let start = data.word(4)? as usize + index * size;
        let at = start + 4 * has_stream as usize;
        let masks = data.word(at + 20)?;
        let name = data.word(at)? as usize;
        let system = match data.word(at + 8)? {
            0 if chunk.tag[0] == b'O' => output_kind(data.name(name).unwrap_or("")),
            system => system,
        };
        Some(Element {
            stream: if has_stream { data.word(start)? } else { 0 },
            name,
            index: data.word(at + 4)?,
            system,
            component: data.word(at + 12)?,
            register: data.word(at + 16)?,
            mask: masks as u8,
            used: (masks >> 8) as u8,
            precision: if has_precision {
                data.word(at + 24)?
            } else {
                0
            },
        })
    };
    let count = data.word(0).unwrap_or(0) as usize;
    (0..count).map_while(read).collect()
}

/// `RDEF`: what the shader asks to be bound.
pub struct Definitions<'a> {
    pub data: Data<'a>,
    pub flags: u32,
    pub creator: usize,
    pub bindings: Vec<Binding>,
    pub buffers: Vec<Buffer>,
}

#[derive(Clone, Copy)]
pub struct Binding {
    pub name: usize,
    /// `D3D_SHADER_INPUT_TYPE`.
    pub kind: u32,
    /// `D3D_RESOURCE_RETURN_TYPE`.
    pub returned: u32,
    /// `D3D_SRV_DIMENSION`.
    pub dimension: u32,
    pub samples: u32,
    pub register: u32,
    pub count: u32,
    pub flags: u32,
    pub space: u32,
    pub id: u32,
}

pub struct Buffer {
    pub name: usize,
    pub size: u32,
    pub flags: u32,
    /// `D3D_CBUFFER_TYPE`.
    pub kind: u32,
    pub variables: Vec<Variable>,
}

#[derive(Clone, Copy)]
pub struct Variable {
    pub name: usize,
    pub offset: u32,
    pub size: u32,
    pub flags: u32,
    pub ty: usize,
    pub value: usize,
    pub textures: (u32, u32),
    pub samplers: (u32, u32),
}

/// The type of a variable, by its place in the chunk.
#[derive(Clone, Copy)]
pub struct Type {
    pub class: u32,
    pub kind: u32,
    pub rows: u32,
    pub columns: u32,
    pub elements: u32,
    pub members: u32,
    pub first_member: usize,
    pub name: usize,
}

pub fn definitions(bytes: &[u8]) -> Option<Definitions<'_>> {
    let data = Data(bytes);
    let version = data.word(16)?;
    let is_new = version >> 8 & 0xFF >= 5;
    // From 5.1 on there are also register spaces.
    let binding_size = if is_new && version & 0xFF >= 1 {
        40
    } else {
        32
    };
    let variable_size = if is_new { 40 } else { 24 };
    let binding = |index: usize| {
        let at = data.word(12)? as usize + index * binding_size;
        let word = |place: usize| data.word(at + place * 4);
        let has_space = binding_size == 40;
        Some(Binding {
            name: word(0)? as usize,
            kind: word(1)?,
            returned: word(2)?,
            dimension: word(3)?,
            samples: word(4)?,
            register: word(5)?,
            count: word(6)?,
            flags: word(7)?,
            space: if has_space { word(8)? } else { 0 },
            id: if has_space { word(9)? } else { word(5)? },
        })
    };
    let buffer = |index: usize| {
        let at = data.word(4)? as usize + index * 24;
        let word = |place: usize| data.word(at + place * 4);
        let first = word(2)? as usize;
        let variable = |index: usize| {
            let at = first + index * variable_size;
            let word = |place: usize| data.word(at + place * 4);
            let (textures, samplers) = match is_new {
                true => ((word(6)?, word(7)?), (word(8)?, word(9)?)),
                false => ((!0, 0), (!0, 0)),
            };
            Some(Variable {
                name: word(0)? as usize,
                offset: word(1)?,
                size: word(2)?,
                flags: word(3)?,
                ty: word(4)? as usize,
                value: word(5)? as usize,
                textures,
                samplers,
            })
        };
        Some(Buffer {
            name: word(0)? as usize,
            size: word(3)?,
            flags: word(4)?,
            kind: word(5)?,
            variables: (0..word(1)? as usize).map_while(variable).collect(),
        })
    };
    Some(Definitions {
        data,
        flags: data.word(20)?,
        creator: data.word(24)? as usize,
        bindings: (0..data.word(8)? as usize).map_while(binding).collect(),
        buffers: (0..data.word(0)? as usize).map_while(buffer).collect(),
    })
}

impl Definitions<'_> {
    pub fn is_new(&self) -> bool {
        self.data
            .word(16)
            .is_some_and(|version| version >> 8 & 0xFF >= 5)
    }

    /// Of the model 5.1, with register spaces.
    pub fn has_ranges(&self) -> bool {
        self.data
            .word(16)
            .is_some_and(|version| version & 0xFFFF >= 0x501)
    }

    pub fn ty(&self, at: usize) -> Option<Type> {
        let half = |place: usize| self.data.half(at + place * 2).map(u32::from);
        Some(Type {
            class: half(0)?,
            kind: half(1)?,
            rows: half(2)?,
            columns: half(3)?,
            elements: half(4)?,
            members: half(5)?,
            first_member: self.data.word(at + 12)? as usize,
            name: if self.is_new() {
                self.data.word(at + 32)? as usize
            } else {
                0
            },
        })
    }

    /// The name, the type and the place of each member.
    pub fn members(&self, ty: &Type) -> Vec<(usize, usize, u32)> {
        let member = |index: usize| {
            let at = ty.first_member + index * 12;
            let word = |place: usize| self.data.word(at + place * 4);
            Some((word(0)? as usize, word(1)? as usize, word(2)?))
        };
        (0..ty.members as usize).map_while(member).collect()
    }
}
