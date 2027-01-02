//! What each Windows function takes, from `signatures.txt`, which `generate.py` writes. Each line is:
//!
//! - `F:name convention result parameters...`: a function. The convention is `S` (`stdcall`), `H` (the
//!   same, and the result is an `HRESULT`) or `C` (`cdecl`).
//! - `C:name result parameters...`: a function of the program that Windows calls.
//! - `S:name size32 size64 sized steps...`: a structure, and how to take each field from one layout to the
//!   other. `sized` is 1 if it starts with its own size, and 2 if that size only says
//!   whether the last field is there.
//! - `I:name identifier base methods...`: an interface. Each method is like a function, without its object,
//!   and a `;` goes between them. `?` is one that cannot be described.
//! - `J:identifier name`: the name of an interface.
//!
//! They are sorted, and only the lines that are needed are read.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;

static TEXT: &str = include_str!("signatures.txt");

/// How to take a value from 32 to 64 bits, or the other way around.
#[derive(Clone, Copy)]
pub enum Code {
    Nothing,
    /// A number without a sign.
    Unsigned,
    /// A number with a sign, an address (there are none above 2 GB) or a handle.
    Signed,
    /// A list of images, which is also an object: the one that `SHGetImageList` gives is used as both.
    Images,
    /// It already had 64 bits: in 32-bit code it takes up two places.
    Long,
    Float,
    Double,
    /// A structure that is the same in both, by value, of this size.
    Whole(usize),
    /// The address of a structure. `writes` if the function can change it.
    Structure {
        layout: &'static Layout,
        writes: bool,
    },
    /// The address of a handle, an address or a size.
    Word {
        signed: bool,
        writes: bool,
    },
    Callback(&'static str),
    Overlapped,
    Security,
    /// Several handles or structures in a row: how many, another parameter says.
    List {
        count: usize,
        layout: Option<&'static Layout>,
    },
    /// The size of a structure.
    Size(&'static Layout),
    /// An interface (see `com.rs`).
    Interface(&'static str),
    /// Where to leave one.
    InterfaceOut(&'static str),
    /// The same, when another parameter has its identifier.
    AnyOut(usize),
    /// Several interfaces in a row, and which parameter says how many.
    Interfaces(usize, &'static str),
    /// Room for several.
    InterfacesOut(usize, &'static str),
    /// Room for several structures.
    ListOut(usize, &'static Layout),
    /// The object whose method is called.
    This,
    /// A `VARIANT` by value.
    Variant,
    /// The address of a structure that Windows creates and that goes around: the program sees a copy.
    Shadow(&'static Layout),
    /// Where the address of one is.
    ShadowWord(&'static Layout),
    /// A `FILE *` of the C library.
    File,
}

pub struct Signature {
    pub result: Code,
    pub parameters: Vec<Code>,
    pub is_cdecl: bool,
    pub gives_hresult: bool,
}

#[derive(Clone, Copy)]
pub enum Step {
    Bytes(usize),
    Signed,
    Unsigned,
    Callback(&'static str),
    Security,
    Name,
    Overlapped,
    Variant,
    Interface(&'static str),
    /// `DISPPARAMS`.
    Parameters,
    /// `STGMEDIUM`.
    Medium,
}

pub struct Layout {
    pub size_32: usize,
    pub size_64: usize,
    pub is_sized: bool,
    /// The size at the start only says whether the last field is there.
    pub has_extra: bool,
    /// Where it is in each one, and what it is.
    pub steps: Vec<(usize, usize, Step)>,
}

/// What follows that beginning in its line.
pub fn line(kind: char, name: &str) -> Option<&'static str> {
    let text = TEXT.as_bytes();
    let wanted = |line: &[u8]| {
        let own = line[2..].split(|&c| c == b' ').next().unwrap_or(&[]);
        (line[0], own).cmp(&(kind as u8, name.as_bytes()))
    };
    let (mut low, mut high) = (0, text.len());
    while low < high {
        let middle = (low + high) / 2;
        let start = text[..middle].iter().rposition(|&c| c == b'\n');
        let start = start.map_or(0, |at| at + 1).max(low);
        let end = text[start..].iter().position(|&c| c == b'\n');
        let end = start + end.unwrap_or(text.len() - start);
        match wanted(&text[start..end]) {
            core::cmp::Ordering::Less => low = end + 1,
            core::cmp::Ordering::Greater => high = start,
            core::cmp::Ordering::Equal => {
                return TEXT.get((start + 3 + name.len()).min(end)..end);
            }
        }
    }
    None
}

fn number(text: &str) -> usize {
    text.parse().unwrap_or(0)
}

pub fn layout(name: &'static str) -> Option<&'static Layout> {
    static KNOWN: Lock<BTreeMap<&str, &'static Layout>> = Lock::new(BTreeMap::new());
    if let Some(&layout) = KNOWN.lock().get(name) {
        return Some(layout);
    }
    let mut parts = line('S', name)?.split(' ');
    let mut next = || parts.next().unwrap_or("");
    let (size_32, size_64, is_sized) = (number(next()), number(next()), next());
    let steps = parts.filter(|part| !part.is_empty()).map(|part| {
        let (kind, rest) = part.split_at(1);
        let mut rest = rest.split(',');
        let mut next = || rest.next().unwrap_or("");
        let (at_32, at_64, more) = (number(next()), number(next()), next());
        let step = match kind {
            "b" => Step::Bytes(number(more)),
            "i" => Step::Signed,
            "z" => Step::Unsigned,
            "c" => Step::Callback(more),
            "e" => Step::Security,
            "n" => Step::Name,
            "o" => Step::Overlapped,
            "x" => Step::Interface(more),
            "p" => Step::Parameters,
            "g" => Step::Medium,
            _ => Step::Variant,
        };
        (at_32, at_64, step)
    });
    let layout: &'static Layout = Box::leak(Box::new(Layout {
        size_32,
        size_64,
        is_sized: is_sized != "0",
        has_extra: is_sized == "2",
        steps: steps.collect(),
    }));
    KNOWN.lock().insert(name, layout);
    Some(layout)
}

fn code(text: &'static str) -> Option<Code> {
    let (kind, rest) = text.split_at_checked(1)?;
    Some(match (kind, rest) {
        ("-", _) => Code::Nothing,
        ("u", _) => Code::Unsigned,
        ("i", _) => Code::Signed,
        ("t", _) => Code::Images,
        ("q", _) => Code::Long,
        ("f", _) => Code::Float,
        ("d", _) => Code::Double,
        ("o", _) => Code::Overlapped,
        ("e", _) => Code::Security,
        ("x", name) => Code::Interface(name),
        ("y", name) => Code::InterfaceOut(name),
        ("Y", which) => Code::AnyOut(number(which)),
        ("X", rest) => {
            let (count, name) = rest.split_once(',')?;
            Code::Interfaces(number(count), name)
        }
        ("j", rest) => {
            let (count, name) = rest.split_once(',')?;
            Code::InterfacesOut(number(count), name)
        }
        ("n", rest) => {
            let (count, name) = rest.split_once(',')?;
            Code::ListOut(number(count), layout(name)?)
        }
        ("v", _) => Code::Variant,
        ("s", name) => Code::Shadow(layout(name)?),
        ("S", name) => Code::ShadowWord(layout(name)?),
        ("p", _) => Code::File,
        ("w", size) => Code::Whole(number(size)),
        ("I" | "Z", writes) => Code::Word {
            signed: kind == "I",
            writes: writes == "m",
        },
        ("k" | "m", name) => Code::Structure {
            layout: layout(name)?,
            writes: kind == "m",
        },
        ("c", name) => Code::Callback(name),
        ("l", name) => Code::Size(layout(name)?),
        ("a", rest) => {
            let (count, element) = rest.split_once(',')?;
            Code::List {
                count: number(count),
                layout: match element {
                    "i" => None,
                    name => Some(layout(name)?),
                },
            }
        }
        _ => return None,
    })
}

/// From `result parameters...`.
pub fn parse(text: &'static str, convention: &str) -> Option<&'static Signature> {
    let mut codes = text.split(' ').map(code);
    Some(Box::leak(Box::new(Signature {
        result: codes.next()??,
        parameters: codes.collect::<Option<_>>()?,
        is_cdecl: convention == "C",
        gives_hresult: convention == "H",
    })))
}

/// That of a method of an interface.
pub fn method(text: &'static str) -> Option<&'static Signature> {
    let mut codes = text.split(' ').map(code);
    let result = codes.next()??;
    let mut parameters = alloc::vec![Code::This];
    for code in codes {
        parameters.push(code?);
    }
    Some(Box::leak(Box::new(Signature {
        result,
        parameters,
        is_cdecl: false,
        gives_hresult: matches!(result, Code::Signed),
    })))
}

/// The name of an interface, which lasts, and its identifier, its base and its methods.
pub fn interface(name: &str) -> Option<(&'static str, impl Iterator<Item = &'static str> + use<>)> {
    let rest = line('I', name)?;
    // The line starts with its name.
    let end = rest.as_ptr() as usize - TEXT.as_ptr() as usize - 1;
    let name = TEXT.get(end - name.len()..end)?;
    Some((name, rest.splitn(3, ' ')))
}

/// That of a Windows function.
pub fn function(name: &str) -> Option<&'static Signature> {
    let (convention, rest) = line('F', name)?.split_once(' ')?;
    parse(rest, convention)
}

/// That of a function of the program that Windows calls.
pub fn callback(name: &'static str) -> Option<&'static Signature> {
    static KNOWN: Lock<BTreeMap<&str, &'static Signature>> = Lock::new(BTreeMap::new());
    if let Some(&signature) = KNOWN.lock().get(name) {
        return Some(signature);
    }
    // Those of the C library, which go together with what says them.
    if let Some(text) = name.strip_prefix('@') {
        return parse(crate::native::export(text)?.1, "H");
    }
    let signature = match name.strip_prefix('=') {
        Some(text) => parse(crate::crt::shape(text)?, "C")?,
        // After the colon goes what is only for `messages.rs`.
        None => parse(line('C', name.split(':').next()?)?, "S")?,
    };
    KNOWN.lock().insert(name, signature);
    Some(signature)
}
