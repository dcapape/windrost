//! Writing a type library in the format that `file` reads, which is that of Windows.

use super::file::{HEADER_SIZE, MAGIC, VERSION, part};
use super::information::chain;
use super::library::{Place as TypePlace, model};
use super::model::*;
use crate::arithmetic::LHashValOfNameSys;
use crate::variant::kind;
use alloc::vec::Vec;

const NONE: u32 = u32::MAX;
/// With the padding up to a multiple of four.
const FILLER: u8 = 0x57;
const NAME_HASHES: usize = 0x80;
const ID_HASHES: usize = 0x20;

/// What a name is used for, with the numbers of the file.
mod usage {
    pub const OTHER: u8 = 0;
    pub const FIELD: u8 = 0x10;
    /// Valid without saying which type it belongs to.
    pub const GLOBAL: u8 = 0x30;
    pub const TYPE: u8 = 0x38;
}

struct Name {
    text: Text,
    owner: u32,
    usage: u8,
    at: u32,
}

#[derive(Default)]
struct Writer {
    names: Vec<Name>,
    names_size: u32,
    ids: Vec<(Id, u32)>,
    texts: Vec<u8>,
    known_texts: Vec<(Text, u32)>,
    kinds: Vec<u8>,
    known_kinds: Vec<(Kind, u32)>,
    tables: Vec<u8>,
    values: Vec<u8>,
    custom: Vec<u8>,
    bases: Vec<u8>,
}

fn word(target: &mut Vec<u8>, value: u32) {
    target.extend(value.to_le_bytes());
}

fn words(target: &mut Vec<u8>, values: &[u32]) {
    values.iter().for_each(|&value| word(target, value));
}

fn pair(low: usize, high: usize) -> u32 {
    low as u32 & 0xFFFF | (high as u32) << 16
}

fn fill(target: &mut Vec<u8>) {
    let size = target.len().next_multiple_of(4);
    target.resize(size, FILLER);
}

/// How many distinct names there are and how many letters they add up to, as Windows counts it.
pub fn count_names(library: &mut Library) {
    let mut writer = Writer::default();
    writer.all_names(library);
    let letters = writer.names.iter().map(|one| one.text.len() as u32).sum();
    library.names = (writer.names.len() as u32, letters);
}

impl Writer {
    fn name(&mut self, text: &[u16], owner: u32, usage: u8) -> u32 {
        const HEADER: u32 = 12;
        const LONGEST: usize = 255;
        let known = self.names.iter_mut().find(|one| is_same(&one.text, text));
        if let Some(known) = known {
            // The name of a type takes precedence over the other uses.
            if usage == usage::TYPE || known.owner == NONE {
                known.owner = owner;
            }
            known.usage |= usage;
            if usage == usage::OTHER && known.usage != usage::TYPE {
                known.usage &= !usage::FIELD;
            }
            return known.at;
        }
        let at = self.names_size;
        let size = encode(text).len().min(LONGEST) as u32;
        self.names_size += HEADER + size.next_multiple_of(4);
        self.names.push(Name {
            text: text.to_vec(),
            owner,
            usage,
            at,
        });
        at
    }

    /// Records them all in the order in which they are read.
    fn all_names(&mut self, library: &Library) {
        if let Some(name) = &library.name {
            self.name(name, NONE, usage::TYPE);
        }
        for (index, one) in library.types.iter().enumerate() {
            let owner = index as u32 * TYPE_SIZE;
            self.name(&one.name, owner, usage::TYPE);
            for function in &one.functions {
                let usage = match one.which {
                    which::MODULE => usage::GLOBAL,
                    _ => usage::OTHER,
                };
                if let Some(name) = &function.name {
                    self.name(name, owner, usage);
                }
                for name in function
                    .parameters
                    .iter()
                    .filter_map(|one| one.name.as_ref())
                {
                    self.name(name, NONE, usage::OTHER);
                }
            }
            for name in one.variables.iter().filter_map(|one| one.name.as_ref()) {
                let usage = match one.which {
                    which::MODULE | which::ENUM => usage::GLOBAL,
                    which::RECORD | which::UNION => usage::FIELD,
                    _ => usage::OTHER,
                };
                self.name(name, owner, usage);
            }
        }
    }

    fn known_name(&self, text: Option<&Text>) -> u32 {
        let found = |text: &Text| self.names.iter().find(|one| is_same(&one.text, text));
        text.and_then(found).map_or(NONE, |one| one.at)
    }

    fn id(&mut self, id: &Id, owner: u32) -> u32 {
        const SIZE: usize = 24;
        if *id == NO_ID {
            return NONE;
        }
        let at = match self.ids.iter().position(|one| one.0 == *id) {
            Some(at) => at,
            None => {
                self.ids.push((*id, owner));
                self.ids.len() - 1
            }
        };
        (at * SIZE) as u32
    }

    fn text(&mut self, text: Option<&Text>) -> u32 {
        let Some(text) = text else {
            return NONE;
        };
        if let Some(known) = self.known_texts.iter().find(|one| one.0 == *text) {
            return known.1;
        }
        let at = self.texts.len() as u32;
        let mut bytes = encode(text);
        bytes.truncate(u16::MAX as usize);
        self.texts.extend((bytes.len() as u16).to_le_bytes());
        self.texts.extend(bytes);
        fill(&mut self.texts);
        self.known_texts.push((text.clone(), at));
        at
    }

    /// A value. Those that fit in 26 bits go in the number itself.
    fn constant(&mut self, value: &Constant) -> u32 {
        const SMALL: u64 = 0x03FF_FFFF;
        let at = self.values.len() as u32;
        match value {
            Constant::Number(kind, value) => {
                let is_large = matches!(
                    *kind,
                    kind::R8 | kind::CY | kind::DATE | kind::I8 | kind::UI8
                );
                if !is_large && *value <= SMALL {
                    return 1 << 31 | (*kind as u32 & 0x1F) << 26 | *value as u32;
                }
                self.values.extend(kind.to_le_bytes());
                let size = if is_large { 8 } else { 4 };
                self.values.extend(&value.to_le_bytes()[..size]);
            }
            Constant::Text(text) => {
                let bytes = encode(text);
                self.values.extend(kind::BSTR.to_le_bytes());
                self.values.extend((bytes.len() as u32).to_le_bytes());
                self.values.extend(bytes);
            }
        }
        fill(&mut self.values);
        at
    }

    /// Custom data: each one says where the next one is.
    fn custom(&mut self, data: &Custom) -> u32 {
        const SIZE: usize = 12;
        let first = self.custom.len();
        for (at, (id, value)) in data.iter().enumerate() {
            let (id, value) = (self.id(id, NONE), self.constant(value));
            let next = match at + 1 == data.len() {
                true => NONE,
                false => (first + (at + 1) * SIZE) as u32,
            };
            words(&mut self.custom, &[id, value, next]);
        }
        if data.is_empty() { NONE } else { first as u32 }
    }

    /// How a type is summarized: the simple one it travels as, or what kind of thing it is.
    fn summary(&self, library: &Library, of: &Kind) -> u16 {
        const NAMED: u16 = 0x7FFF;
        const COMPLEX: u16 = 0x7FFE;
        match of {
            Kind::Simple(simple) => match *simple {
                kind::INT => kind::I4,
                kind::UINT => kind::UI4,
                only::VOID => 0,
                only::TEXT | only::WIDE_TEXT => COMPLEX,
                simple => simple,
            },
            Kind::Pointer(inner) => match self.summary(library, inner) {
                NAMED => NAMED,
                simple if simple < kind::BY_REFERENCE => kind::BY_REFERENCE | simple,
                _ => COMPLEX,
            },
            Kind::List(inner) => match self.summary(library, inner) {
                simple if simple < kind::ARRAY => kind::ARRAY | simple,
                other => other,
            },
            Kind::Table(..) => COMPLEX,
            Kind::Named(number) => match library.own(*number) {
                Some(one) if one.which == which::ENUM => kind::I4,
                _ => NAMED,
            },
        }
    }

    fn kind(&mut self, library: &Library, of: &Kind) -> u32 {
        let summary = self.summary(library, of);
        if let Kind::Simple(simple) = of {
            return 1 << 31 | pair(*simple as usize, summary as usize);
        }
        if let Some(known) = self.known_kinds.iter().find(|one| one.0 == *of) {
            return known.1;
        }
        let (first, second) = match of {
            Kind::Simple(_) => unreachable!(),
            Kind::Pointer(inner) => (only::POINTER, self.kind(library, inner)),
            Kind::List(inner) => (only::LIST, self.kind(library, inner)),
            Kind::Named(number) => (only::NAMED, *number),
            Kind::Table(inner, limits) => {
                let inner = self.kind(library, inner);
                let at = self.tables.len() as u32;
                word(&mut self.tables, inner);
                word(&mut self.tables, pair(limits.len(), limits.len() * 8));
                for &(count, low) in limits {
                    word(&mut self.tables, count);
                    word(&mut self.tables, low as u32);
                }
                (only::TABLE, at)
            }
        };
        let at = self.kinds.len() as u32;
        word(&mut self.kinds, pair(first as usize, summary as usize));
        word(&mut self.kinds, second);
        self.known_kinds.push((of.clone(), at));
        at
    }

    fn function(&mut self, library: &Library, one: &Type, index: usize) -> Vec<u8> {
        const HAS_CUSTOM: u32 = 0x80;
        const HAS_DEFAULTS: u32 = 0x1000;
        const BY_NUMBER: u32 = 0x2000;
        const RETURNS_LAST: u32 = 0x4000;
        const HAS_LANGUAGE: u32 = 0x8000;
        const DESCRIPTION: u32 = 52;
        const ELEMENT: u32 = 16;
        const DEFAULT: u32 = 24;
        let own = &one.functions[index];
        let parameters = &own.parameters;
        let mut codes = own.kind | own.how << 3 | own.convention << 8;
        let has_custom =
            !own.custom.is_empty() || parameters.iter().any(|one| !one.custom.is_empty());
        let defaults = parameters
            .iter()
            .filter(|one| one.default.is_some())
            .count() as u32;
        let any = |flag| parameters.iter().any(|one| one.flags & flag != 0);
        let has_language = any(how::LANGUAGE);
        for (has, flag) in [
            (has_language, HAS_LANGUAGE),
            (has_custom, HAS_CUSTOM),
            (defaults != 0, HAS_DEFAULTS),
            (matches!(own.entry, Some(Entry::Number(_))), BY_NUMBER),
            (any(how::RETURNED) && !has_language, RETURNS_LAST),
        ] {
            codes |= if has { flag } else { 0 };
        }
        // Those that read and write the same thing name each other, in a circle.
        let after = one
            .functions
            .iter()
            .skip(index + 1)
            .position(|other| other.id == own.id);
        let next = match after {
            Some(after) => index + 1 + after,
            None => {
                let first = one.functions.iter().position(|other| other.id == own.id);
                first.unwrap_or(index)
            }
        };
        codes |= (next as u32) << 16;
        let mut description = DESCRIPTION + ELEMENT * parameters.len() as u32 + defaults * DEFAULT;
        description += extra_size(&own.returns);
        description += parameters
            .iter()
            .map(|one| extra_size(&one.kind))
            .sum::<u32>();
        let mut extra = alloc::vec![
            own.help.topic,
            self.text(own.help.text.as_ref()),
            match &own.entry {
                None => NONE,
                Some(Entry::Name(name)) => self.text(Some(name)),
                Some(Entry::Number(number)) => *number as u32,
            },
            NONE,
            self.text(own.library.as_ref()),
            own.help.text_number,
        ];
        match has_custom {
            true => {
                extra.push(self.custom(&own.custom));
                extra.extend(parameters.iter().map(|one| self.custom(&one.custom)));
            }
            false => {
                let absent = [0, NONE, NONE, NONE, NONE, 0];
                while extra.last() == Some(&absent[extra.len().max(1) - 1]) && !extra.is_empty() {
                    extra.pop();
                }
            }
        }
        let mut words = alloc::vec![
            0,
            self.kind(library, &own.returns),
            own.flags,
            pair(own.place as usize, description as usize),
            codes,
            pair(parameters.len(), own.optional as u16 as usize),
        ];
        words.extend(extra);
        if defaults != 0 {
            for one in parameters {
                let default = one.default.as_ref();
                words.push(default.map_or(NONE, |value| self.constant(value)));
            }
        }
        for one in parameters {
            words.push(self.kind(library, &one.kind));
            words.push(self.known_name(one.name.as_ref()));
            words.push(one.flags as u32);
        }
        record(words, index)
    }

    fn variable(&mut self, library: &Library, own: &Variable, index: usize) -> Vec<u8> {
        const DESCRIPTION: u32 = 36;
        const VALUE: u32 = 16;
        let mut description = DESCRIPTION + extra_size(&own.kind);
        let place = match &own.place {
            Place::Offset(offset) => *offset,
            Place::Constant(value) => {
                description += VALUE;
                self.constant(value)
            }
        };
        let mut words = alloc::vec![
            0,
            self.kind(library, &own.kind),
            own.flags,
            pair(own.storage as usize, description as usize),
            place,
            own.help.topic,
            self.text(own.help.text.as_ref()),
            NONE,
            self.custom(&own.custom),
            own.help.text_number,
        ];
        const FIXED: usize = 5;
        let absent = [0, NONE, NONE, NONE, 0];
        while words.len() > FIXED && words.last() == Some(&absent[words.len() - FIXED - 1]) {
            words.pop();
        }
        record(words, index)
    }

    /// The functions and variables of a type, as `Reader::members` reads them.
    fn members(&mut self, library: &Library, one: &Type) -> Vec<u8> {
        let mut records = Vec::new();
        let (mut ids, mut names, mut places) = (Vec::new(), Vec::new(), Vec::new());
        let count = one.functions.len();
        for (index, own) in one.functions.iter().enumerate() {
            places.push(records.len() as u32);
            records.extend(self.function(library, one, index));
            ids.push(own.id as u32);
            names.push(self.known_name(own.name.as_ref()));
        }
        for (index, own) in one.variables.iter().enumerate() {
            places.push(records.len() as u32);
            records.extend(self.variable(library, own, count + index));
            ids.push(own.id as u32);
            names.push(self.known_name(own.name.as_ref()));
        }
        if ids.is_empty() {
            return Vec::new();
        }
        let mut whole = Vec::new();
        word(&mut whole, records.len() as u32);
        whole.extend(records);
        for value in ids.into_iter().chain(names).chain(places) {
            word(&mut whole, value);
        }
        whole
    }

    fn class_bases(&mut self, one: &Type) -> u32 {
        const SIZE: usize = 16;
        let first = self.bases.len();
        for (at, base) in one.bases.iter().enumerate() {
            let next = match at + 1 == one.bases.len() {
                true => NONE,
                false => (first + (at + 1) * SIZE) as u32,
            };
            let custom = self.custom(&base.custom);
            words(&mut self.bases, &[base.number, base.flags, custom, next]);
        }
        if one.bases.is_empty() {
            NONE
        } else {
            first as u32
        }
    }
}

/// A record starts with its size and its ordinal number.
fn record(mut words: Vec<u32>, index: usize) -> Vec<u8> {
    words[0] = pair(words.len() * 4, index);
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

/// The size in memory of the types that are inside another, in a 32-bit program.
fn extra_size(of: &Kind) -> u32 {
    const KIND: u32 = 8;
    match of {
        Kind::Simple(_) | Kind::Named(_) => 0,
        Kind::Pointer(inner) | Kind::List(inner) => KIND + extra_size(inner),
        Kind::Table(inner, limits) => {
            let size = KIND + 2 + limits.len() as u32 * KIND;
            size.next_multiple_of(4) + extra_size(inner)
        }
    }
}

/// How many interfaces one derives from and how many functions they have in all.
unsafe fn inherited(owner: u64, index: usize) -> (usize, usize) {
    let types = unsafe { chain(TypePlace { owner, index }) }.unwrap_or_default();
    let bases = &types[..types.len().saturating_sub(1)];
    let functions = bases.iter().map(|(_, one)| one.functions.len()).sum();
    (bases.len(), functions)
}

/// The file of an open library.
pub unsafe fn write(owner: u64) -> Vec<u8> {
    const LIBRARY: u32 = -2_i32 as u32;
    const BY_ID: u32 = 0x1_0000;
    const ENGLISH: u32 = 0x409;
    const ALWAYS: u32 = 0x40;
    const HAS_HELP_FILE: u32 = 0x10;
    const HAS_TEXT_FILE: u32 = 0x100;
    let library = &*unsafe { model(owner) };
    let mut writer = Writer::default();
    writer.all_names(library);
    let library_id = writer.id(&library.id, LIBRARY);

    // What is foreign.
    let (mut sources, mut places) = (Vec::new(), Vec::new());
    for source in &library.sources {
        const HAS_ALL: usize = 3;
        let at = sources.len() as u32;
        places.push(at);
        let file = encode(&source.file);
        let id = writer.id(&source.id, at | 2);
        word(&mut sources, id);
        word(&mut sources, source.language);
        word(
            &mut sources,
            pair(source.version.0 as usize, source.version.1 as usize),
        );
        sources.extend(((file.len() << 2 | HAS_ALL) as u16).to_le_bytes());
        sources.extend(file);
        fill(&mut sources);
    }
    let mut imports = Vec::new();
    for (index, import) in library.imports.iter().enumerate() {
        let number = (index as u32 * IMPORT_SIZE) | 1;
        let first = index as u32 | import.which << 24;
        let (first, sought) = match &import.sought {
            Sought::Id(id) => (first | BY_ID, writer.id(id, number)),
            Sought::Index(index) => (first, *index),
        };
        words(&mut imports, &[first, places[import.source], sought]);
    }

    // The types. Where their parts start is known at the end.
    let (mut types, mut members) = (Vec::new(), Vec::new());
    for (index, one) in library.types.iter().enumerate() {
        const ADDRESS: usize = 8;
        let own = writer.members(library, one);
        let (levels, functions) = unsafe { inherited(owner, index) };
        let is_interface = one.which == which::INTERFACE || one.is_dual();
        let (first, second) = match one.which {
            _ if is_interface => match one.bases.first() {
                Some(base) => (base.number, pair(levels, functions)),
                None => (NONE, 0),
            },
            which::CLASS => (writer.class_bases(one), 0),
            which::ALIAS => {
                let of = one.alias.as_ref().unwrap_or(&Kind::Simple(only::VOID));
                (writer.kind(library, of), extra_size(of))
            }
            which::MODULE => (writer.text(one.library.as_ref()), 0),
            _ => (NONE, 0),
        };
        let table_size = match is_interface {
            true => one.table_size as usize,
            false => one.functions.len() * ADDRESS,
        };
        let is_named = matches!(one.which, which::DISPATCH);
        let dual = if one.is_dual() { 0x10 } else { 0 };
        let fields: [u32; TYPE_SIZE as usize / 4] = [
            pair(
                (one.which | 0x120 | dual | (one.align as u32) << 11) as usize,
                index,
            ),
            members.len() as u32,
            0,
            0,
            3,
            0,
            pair(one.functions.len(), one.variables.len()),
            0,
            0,
            0,
            0,
            writer.id(&one.id, index as u32 * TYPE_SIZE),
            one.flags,
            writer.known_name(Some(&one.name)),
            pair(one.version.0 as usize, one.version.1 as usize),
            writer.text(one.help.text.as_ref()),
            one.help.text_number,
            one.help.topic,
            writer.custom(&one.custom),
            pair(
                one.bases.len(),
                if is_interface || is_named {
                    table_size
                } else {
                    0
                },
            ),
            one.size,
            first,
            second,
            0,
            NONE,
        ];
        words(&mut types, &fields);
        members.extend(own);
    }

    // The header still asks for these texts.
    let help_text = writer.text(library.help.text.as_ref());
    let help_file = writer.text(library.help_file.as_ref());
    let text_file = writer.text(library.text_file.as_ref());
    let custom = writer.custom(&library.custom);
    let (names, name_hashes) = names_part(&writer);
    let (ids, id_hashes) = ids_part(&writer);

    let has = |is_there: bool, flag| if is_there { flag } else { 0 };
    let letters: usize = writer.names.iter().map(|one| one.text.len()).sum();
    let header: [u32; HEADER_SIZE / 4] = [
        MAGIC,
        VERSION,
        library_id,
        ENGLISH,
        library.language,
        ALWAYS
            | library.system
            | has(library.help_file.is_some(), HAS_HELP_FILE)
            | has(library.text_file.is_some(), HAS_TEXT_FILE),
        pair(library.version.0 as usize, library.version.1 as usize),
        (library.flags & !HAS_DISK_IMAGE) as u32,
        library.types.len() as u32,
        help_text,
        library.help.text_number,
        library.help.topic,
        writer.names.len() as u32,
        letters as u32,
        writer.known_name(library.name.as_ref()),
        help_file,
        custom,
        ID_HASHES as u32,
        NAME_HASHES as u32,
        library.dispatch.unwrap_or(NONE),
        library.imports.len() as u32,
    ];
    let mut whole = Vec::new();
    words(&mut whole, &header);
    if library.text_file.is_some() {
        word(&mut whole, text_file);
    }
    (0..library.types.len() as u32).for_each(|at| word(&mut whole, at * TYPE_SIZE));

    // The pieces, in the order in which Windows leaves them.
    let order: [(usize, &[u8]); 13] = [
        (part::TYPES, &types),
        (part::ID_HASHES, &id_hashes),
        (part::IDS, &ids),
        (part::BASES, &writer.bases),
        (part::IMPORTS, &imports),
        (part::SOURCES, &sources),
        (part::NAME_HASHES, &name_hashes),
        (part::NAMES, &names),
        (part::TEXTS, &writer.texts),
        (part::KINDS, &writer.kinds),
        (part::TABLES, &writer.tables),
        (part::VALUES, &writer.values),
        (part::CUSTOM, &writer.custom),
    ];
    const ENTRY: usize = 16;
    let mut entries = [[NONE, 0, NONE, 0xF]; part::COUNT];
    let mut at = whole.len() + part::COUNT * ENTRY;
    for (which, content) in order {
        if !content.is_empty() {
            entries[which][0] = at as u32;
            entries[which][1] = content.len() as u32;
        }
        at += content.len();
    }
    words(&mut whole, entries.as_flattened());
    let types_at = whole.len();
    order.iter().for_each(|(_, content)| whole.extend(*content));
    let members_at = whole.len() as u32;
    whole.extend(members);
    for index in 0..library.types.len() {
        let place = types_at + index * TYPE_SIZE as usize + 4;
        let old: [u8; 4] = whole[place..place + 4].try_into().unwrap();
        let new = u32::from_le_bytes(old) + members_at;
        whole[place..place + 4].copy_from_slice(&new.to_le_bytes());
    }
    whole
}

/// The names, and which one the list of each remainder starts with.
fn names_part(writer: &Writer) -> (Vec<u8>, Vec<u8>) {
    let mut first = [NONE; NAME_HASHES];
    let mut names = Vec::new();
    for one in &writer.names {
        let ended: Vec<u16> = one.text.iter().copied().chain([0]).collect();
        // SAFETY: the text ends in a null.
        let hash = unsafe { LHashValOfNameSys(SYSTEM_64, 0, ended.as_ptr()) } & 0xFFFF;
        let list = &mut first[hash as usize % NAME_HASHES];
        let mut bytes = encode(&one.text);
        bytes.truncate(u8::MAX as usize);
        word(&mut names, one.owner);
        word(&mut names, core::mem::replace(list, one.at));
        word(
            &mut names,
            hash << 16 | (one.usage as u32) << 8 | bytes.len() as u32,
        );
        names.extend(bytes);
        fill(&mut names);
    }
    (names, hashes_part(&first))
}

fn hashes_part(first: &[u32]) -> Vec<u8> {
    first.iter().flat_map(|one| one.to_le_bytes()).collect()
}

fn ids_part(writer: &Writer) -> (Vec<u8>, Vec<u8>) {
    let mut first = [NONE; ID_HASHES];
    let mut ids = Vec::new();
    for (id, owner) in &writer.ids {
        let halves = id.as_chunks::<2>().0.iter();
        let hash = halves.fold(0, |all, two| all ^ u16::from_le_bytes(*two));
        let list = &mut first[hash as usize % ID_HASHES];
        let at = ids.len() as u32;
        ids.extend(id);
        word(&mut ids, *owner);
        word(&mut ids, core::mem::replace(list, at));
    }
    (ids, hashes_part(&first))
}
