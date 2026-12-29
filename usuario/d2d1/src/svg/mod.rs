//! SVG drawings (`ID2D1SvgDocument`): the document, its elements and what they say.

mod attribute;
mod draw;
mod spec;
mod tree;
mod values;
mod xml;

use crate::object::{Object, Table, method, query};
use crate::owned::{Owned, id_bytes};
use crate::target::own_factory;
use crate::types::{RESOURCE, Size};
use crate::{E_INVALIDARG, S_OK, give};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use tree::Tree;

const DOCUMENT: u128 = 0x86B88E4D_AFA4_4D7B_88E4_68A51C4A0AEC;
const ELEMENT: u128 = 0xAC7B67A6_183E_49C1_A823_0EBE40B0DB29;

const E_FAIL: i32 = 0x8000_4005_u32 as i32;
/// `ERROR_INSUFFICIENT_BUFFER`.
const TOO_SHORT: i32 = 0x8007_007A_u32 as i32;

/// More elements inside others than any drawing has.
const DEEPEST: usize = 256;

pub struct Data {
    factory: Owned,
    inside: Lock<Inside>,
}

struct Inside {
    tree: Tree,
    size: Size,
    /// The images already read, with the text they came from.
    images: Vec<(String, Owned)>,
}

type Document = Object<Data>;

static DOCUMENT_TABLE: Table<15> = Table([
    query_document as *const (),
    Document::add_reference as *const (),
    Document::release as *const (),
    document_factory as *const (),
    set_size as *const (),
    size as *const (),
    set_root as *const (),
    root as *const (),
    find as *const (),
    serialize as *const (),
    deserialize as *const (),
    attribute::new_paint as *const (),
    attribute::new_dashes as *const (),
    attribute::new_points as *const (),
    attribute::new_path as *const (),
]);

// --- Texts ---

unsafe fn read_text(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller guarantees that it ends in a null.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(core::slice::from_raw_parts(text, length))
    }
}

fn length_of(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

/// Copies a text with its final null.
unsafe fn write_text(text: &str, target: *mut u16, size: u32) -> i32 {
    if target.is_null() || length_of(text) >= size {
        return if target.is_null() {
            E_INVALIDARG
        } else {
            TOO_SHORT
        };
    }
    for (at, unit) in text.encode_utf16().chain([0]).enumerate() {
        // SAFETY: it has just been checked that it fits.
        unsafe { *target.add(at) = unit };
    }
    S_OK
}

// --- Streams ---

/// Everything left in an `IStream`.
unsafe fn read_stream(stream: u64) -> Result<Vec<u8>, i32> {
    type Read = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;
    const PIECE: usize = 0x1_0000;
    let mut all = Vec::new();
    loop {
        let (start, mut count) = (all.len(), 0);
        all.resize(start + PIECE, 0);
        // SAFETY: the caller guarantees the stream, and there is room for the piece.
        let status = unsafe {
            let target = all.as_mut_ptr().add(start);
            method::<Read>(stream, 3)(stream, target, PIECE as u32, &mut count)
        };
        if status < 0 {
            return Err(status);
        }
        all.truncate(start + (count as usize).min(PIECE));
        if count == 0 {
            return Ok(all);
        }
    }
}

unsafe fn write_stream(stream: u64, bytes: &[u8]) -> i32 {
    type Write = unsafe extern "system" fn(u64, *const u8, u32, *mut u32) -> i32;
    let mut count = 0;
    // SAFETY: the caller guarantees the stream.
    unsafe { method::<Write>(stream, 4)(stream, bytes.as_ptr(), bytes.len() as u32, &mut count) }
}

// --- The document ---

/// The `CreateSvgDocument` of contexts. Without a stream, there is only an empty `svg`.
pub unsafe extern "system" fn create(this: u64, stream: u64, size: Size, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut tree = Tree::default();
        let root = match stream {
            0 => tree.add("svg"),
            _ => {
                let bytes = match read_stream(stream) {
                    Ok(bytes) => bytes,
                    Err(status) => return status,
                };
                match xml::read(&xml::decoded(&bytes), &mut tree) {
                    Some(root) if tree.nodes[root].tag == "svg" => root,
                    _ => return E_FAIL,
                }
            }
        };
        tree.root = Some(root);
        let inside = Inside {
            tree,
            size,
            images: Vec::new(),
        };
        let data = Data {
            factory: own_factory(this).clone(),
            inside: Lock::new(inside),
        };
        *target = Document::create(&DOCUMENT_TABLE, data);
    }
    S_OK
}

/// The `DrawSvgDocument` of contexts.
pub unsafe extern "system" fn draw(this: u64, document: u64) {
    if document == 0 {
        return;
    }
    unsafe {
        let data = &Document::at(document).data;
        draw::document(this, &data.factory, &mut data.inside.lock());
    }
}

unsafe fn inside<'a>(document: u64) -> comun::user::Guard<'a, Inside> {
    // SAFETY: the caller guarantees it.
    unsafe { Document::at(document) }.data.inside.lock()
}

unsafe extern "system" fn query_document(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, DOCUMENT]) }
}

unsafe extern "system" fn document_factory(this: u64, target: *mut u64) {
    unsafe { give(&Document::at(this).data.factory, target) }
}

unsafe extern "system" fn set_size(this: u64, size: Size) -> i32 {
    if !(size.width >= 0.0 && size.height >= 0.0) {
        return E_INVALIDARG;
    }
    unsafe { inside(this) }.size = size;
    S_OK
}

unsafe extern "system" fn size(this: u64, target: *mut Size) -> *mut Size {
    unsafe { *target = inside(this).size };
    target
}

unsafe extern "system" fn set_root(this: u64, element: u64) -> i32 {
    unsafe {
        let Some(node) = own_node(this, element) else {
            return if element == 0 { S_OK } else { E_INVALIDARG };
        };
        let tree = &mut inside(this).tree;
        if tree.nodes[node].tag != "svg" {
            return E_INVALIDARG;
        }
        let old = tree.root;
        tree.detach(node);
        tree.root = Some(node);
        if let Some(old) = old.filter(|&old| old != node) {
            tree.tidy(old);
        }
    }
    S_OK
}

unsafe extern "system" fn root(this: u64, target: *mut u64) {
    unsafe {
        let tree = &mut inside(this).tree;
        let root = tree.root;
        *target = new_element(this, tree, root);
    }
}

/// If it does not exist, it gives nothing, and that is not an error.
unsafe extern "system" fn find(this: u64, id: *const u16, target: *mut u64) -> i32 {
    unsafe {
        let id = read_text(id);
        let tree = &mut inside(this).tree;
        let found = tree.find(&id);
        *target = new_element(this, tree, found);
    }
    S_OK
}

unsafe extern "system" fn serialize(this: u64, stream: u64, element: u64) -> i32 {
    if stream == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let node = match element {
            0 => inside(this).tree.root,
            _ => own_node(this, element),
        };
        let Some(node) = node else {
            return E_INVALIDARG;
        };
        let text = xml::write(&inside(this).tree, node);
        write_stream(stream, text.as_bytes())
    }
}

/// The new elements are left on their own, for the program to put them where it wants.
unsafe extern "system" fn deserialize(this: u64, stream: u64, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        if stream == 0 {
            return E_INVALIDARG;
        }
        let bytes = match read_stream(stream) {
            Ok(bytes) => bytes,
            Err(status) => return status,
        };
        let text = xml::decoded(&bytes);
        // First on the side, so as not to leave pieces here if it is badly written.
        if xml::read(&text, &mut Tree::default()).is_none() {
            return E_FAIL;
        }
        let tree = &mut inside(this).tree;
        let node = xml::read(&text, tree);
        *target = new_element(this, tree, node);
    }
    S_OK
}

// --- The elements ---

/// An element and its document, which cannot end before it.
struct Handle {
    document: Owned,
    node: usize,
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the document is still alive.
        let tree = &mut unsafe { inside(self.document.0) }.tree;
        tree.nodes[self.node].handles -= 1;
        tree.tidy(self.node);
    }
}

type Element = Object<Handle>;

static ELEMENT_TABLE: Table<34> = Table([
    query_element as *const (),
    Element::add_reference as *const (),
    Element::release as *const (),
    element_factory as *const (),
    document as *const (),
    tag as *const (),
    tag_length as *const (),
    is_text as *const (),
    parent as *const (),
    has_children as *const (),
    first as *const (),
    last as *const (),
    previous as *const (),
    next as *const (),
    insert as *const (),
    append as *const (),
    replace as *const (),
    remove as *const (),
    create_child as *const (),
    is_specified as *const (),
    count as *const (),
    name as *const (),
    name_length as *const (),
    remove_attribute as *const (),
    set_text as *const (),
    text as *const (),
    text_length as *const (),
    set_object as *const (),
    set_pod as *const (),
    set_string as *const (),
    get_object as *const (),
    get_pod as *const (),
    get_string as *const (),
    string_length as *const (),
]);

/// An object for an element, or zero if there is none. The caller has the lock.
unsafe fn new_element(document: u64, tree: &mut Tree, node: Option<usize>) -> u64 {
    let Some(node) = node else {
        return 0;
    };
    tree.nodes[node].handles += 1;
    // SAFETY: the caller has a reference.
    let document = unsafe { Owned::new(document) };
    Element::create(&ELEMENT_TABLE, Handle { document, node })
}

/// Which one an object is, if it is from this document.
unsafe fn own_node(document: u64, element: u64) -> Option<usize> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let is_one = Element::is(element, &ELEMENT_TABLE);
        let handle = is_one.then(|| &Element::at(element).data)?;
        (handle.document.0 == document).then_some(handle.node)
    }
}

/// Does something with an element.
unsafe fn with<T>(this: u64, action: impl FnOnce(&mut Tree, usize) -> T) -> T {
    // SAFETY: the caller guarantees it.
    unsafe {
        let handle = &Element::at(this).data;
        action(&mut inside(handle.document.0).tree, handle.node)
    }
}

/// Gives another element, which is searched for from one.
unsafe fn give_other(
    this: u64,
    target: *mut u64,
    search: impl FnOnce(&Tree, usize) -> Option<usize>,
) {
    // SAFETY: the caller guarantees it.
    unsafe {
        let document = Element::at(this).data.document.0;
        *target = with(this, |tree, node| {
            let found = search(tree, node);
            new_element(document, tree, found)
        });
    }
}

unsafe extern "system" fn query_element(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, ELEMENT]) }
}

unsafe extern "system" fn element_factory(this: u64, target: *mut u64) {
    unsafe { document_factory(Element::at(this).data.document.0, target) }
}

unsafe extern "system" fn document(this: u64, target: *mut u64) {
    unsafe { give(&Element::at(this).data.document, target) }
}

unsafe extern "system" fn tag(this: u64, target: *mut u16, size: u32) -> i32 {
    unsafe {
        with(this, |tree, node| {
            write_text(&tree.nodes[node].tag, target, size)
        })
    }
}

unsafe extern "system" fn tag_length(this: u64) -> u32 {
    unsafe { with(this, |tree, node| length_of(&tree.nodes[node].tag)) }
}

unsafe extern "system" fn is_text(this: u64) -> i32 {
    unsafe { with(this, |tree, node| tree.nodes[node].tag.is_empty()) as i32 }
}

unsafe extern "system" fn parent(this: u64, target: *mut u64) {
    unsafe { give_other(this, target, |tree, node| tree.nodes[node].parent) }
}

unsafe extern "system" fn has_children(this: u64) -> i32 {
    unsafe { with(this, |tree, node| !tree.nodes[node].children.is_empty()) as i32 }
}

unsafe extern "system" fn first(this: u64, target: *mut u64) {
    unsafe {
        give_other(this, target, |tree, node| {
            tree.nodes[node].children.first().copied()
        });
    }
}

unsafe extern "system" fn last(this: u64, target: *mut u64) {
    unsafe {
        give_other(this, target, |tree, node| {
            tree.nodes[node].children.last().copied()
        });
    }
}

/// The child that is so many places from another one.
unsafe fn beside(this: u64, reference: u64, target: *mut u64, away: isize) -> i32 {
    unsafe {
        *target = 0;
        let document = Element::at(this).data.document.0;
        let place = own_node(document, reference)
            .and_then(|reference| with(this, |tree, node| tree.place(node, reference)));
        let Some(place) = place else {
            return E_INVALIDARG;
        };
        give_other(this, target, |tree, node| {
            let place = place.checked_add_signed(away)?;
            tree.nodes[node].children.get(place).copied()
        });
    }
    S_OK
}

unsafe extern "system" fn previous(this: u64, reference: u64, target: *mut u64) -> i32 {
    unsafe { beside(this, reference, target, -1) }
}

unsafe extern "system" fn next(this: u64, reference: u64, target: *mut u64) -> i32 {
    unsafe { beside(this, reference, target, 1) }
}

/// Can one element be put inside the other?
fn accepts(tree: &Tree, parent: usize, child: usize) -> bool {
    let room = DEEPEST.saturating_sub(tree.depth(parent) + 1);
    let base = tree.depth(child);
    spec::accepts(&tree.nodes[parent].tag, &tree.nodes[child].tag)
        && !tree.is_within(parent, child)
        && tree
            .below(child)
            .iter()
            .all(|&node| tree.depth(node) - base < room)
}

/// Puts a child before another one, or at the end if there is none.
unsafe extern "system" fn insert(this: u64, child: u64, reference: u64) -> i32 {
    unsafe {
        let document = Element::at(this).data.document.0;
        let Some(child) = own_node(document, child) else {
            return E_INVALIDARG;
        };
        let before = own_node(document, reference);
        with(this, |tree, node| {
            let is_there = match before {
                Some(before) => tree.place(node, before).is_some(),
                None => reference == 0,
            };
            if !is_there || !accepts(tree, node, child) {
                return E_INVALIDARG;
            }
            if before != Some(child) {
                tree.insert(node, child, before);
            }
            S_OK
        })
    }
}

unsafe extern "system" fn append(this: u64, child: u64) -> i32 {
    unsafe { insert(this, child, 0) }
}

unsafe extern "system" fn replace(this: u64, child: u64, old: u64) -> i32 {
    if old == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        match insert(this, child, old) {
            S_OK if child != old => remove(this, old),
            status => status,
        }
    }
}

unsafe extern "system" fn remove(this: u64, child: u64) -> i32 {
    unsafe {
        let Some(child) = own_node(Element::at(this).data.document.0, child) else {
            return E_INVALIDARG;
        };
        with(this, |tree, node| match tree.place(node, child) {
            Some(_) => {
                tree.detach(child);
                S_OK
            }
            None => E_INVALIDARG,
        })
    }
}

/// Without a name, it is a text.
unsafe extern "system" fn create_child(this: u64, name: *const u16, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let name = read_text(name);
        let mut status = S_OK;
        give_other_new(this, target, |tree, node| {
            let child = tree.add(&name);
            if !accepts(tree, node, child) {
                tree.tidy(child);
                status = E_INVALIDARG;
                return None;
            }
            tree.insert(node, child, None);
            Some(child)
        });
        status
    }
}

/// Like `give_other`, for those that change something.
unsafe fn give_other_new(
    this: u64,
    target: *mut u64,
    make: impl FnOnce(&mut Tree, usize) -> Option<usize>,
) {
    // SAFETY: the caller guarantees it.
    unsafe {
        let document = Element::at(this).data.document.0;
        *target = with(this, |tree, node| {
            let made = make(tree, node);
            new_element(document, tree, made)
        });
    }
}

// --- What an element says ---

/// The value of an attribute.
unsafe fn value(this: u64, name: *const u16) -> Option<String> {
    unsafe {
        let name = read_text(name);
        with(this, |tree, node| tree.get(node, &name).map(String::from))
    }
}

/// Changes an attribute, if the element can have it and the value suits it.
unsafe fn set_value(this: u64, name: *const u16, value: Option<String>) -> i32 {
    unsafe {
        let name = read_text(name);
        with(this, |tree, node| {
            let kind = spec::kind(&tree.nodes[node].tag, &name);
            let value = kind.and_then(|kind| kind.tidy(&value?, false));
            let Some(value) = value else {
                return E_INVALIDARG;
            };
            tree.set(node, &name, value);
            S_OK
        })
    }
}

/// What an attribute of an element holds.
unsafe fn kind(this: u64, name: *const u16) -> Option<spec::Kind> {
    unsafe {
        let name = read_text(name);
        with(this, |tree, node| spec::kind(&tree.nodes[node].tag, &name))
    }
}

const INHERITED: &str = "inherit";

unsafe extern "system" fn is_specified(this: u64, name: *const u16, inherited: *mut i32) -> i32 {
    unsafe {
        let value = value(this, name);
        if let Some(inherited) = inherited.as_mut() {
            *inherited = (value.as_deref() == Some(INHERITED)) as i32;
        }
        value.is_some() as i32
    }
}

unsafe extern "system" fn count(this: u64) -> u32 {
    unsafe { with(this, |tree, node| tree.nodes[node].attributes.len() as u32) }
}

/// The name of an attribute by its number, and whether it takes the value of the parent.
unsafe fn numbered(this: u64, index: u32, inherited: *mut i32) -> Option<String> {
    unsafe {
        let own = with(this, |tree, node| {
            tree.nodes[node].attributes.get(index as usize).cloned()
        });
        let (name, value) = own?;
        if let Some(inherited) = inherited.as_mut() {
            *inherited = (value == INHERITED) as i32;
        }
        Some(name)
    }
}

unsafe extern "system" fn name(
    this: u64,
    index: u32,
    target: *mut u16,
    size: u32,
    inherited: *mut i32,
) -> i32 {
    unsafe {
        match numbered(this, index, inherited) {
            Some(name) => write_text(&name, target, size),
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn name_length(
    this: u64,
    index: u32,
    target: *mut u32,
    inherited: *mut i32,
) -> i32 {
    unsafe {
        let Some(name) = numbered(this, index, inherited) else {
            return E_INVALIDARG;
        };
        *target = length_of(&name);
    }
    S_OK
}

/// It is fine even if it does not say it.
unsafe extern "system" fn remove_attribute(this: u64, name: *const u16) -> i32 {
    unsafe {
        if kind(this, name).is_none() {
            return E_INVALIDARG;
        }
        let name = read_text(name);
        with(this, |tree, node| {
            let own = &mut tree.nodes[node].attributes;
            own.retain(|(own, _)| *own != name);
        });
    }
    S_OK
}

unsafe extern "system" fn set_text(this: u64, text: *const u16, length: u32) -> i32 {
    if text.is_null() && length != 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let text = match length {
            0 => String::new(),
            _ => String::from_utf16_lossy(core::slice::from_raw_parts(text, length as usize)),
        };
        with(this, |tree, node| {
            let own = &mut tree.nodes[node];
            if !own.tag.is_empty() {
                return E_INVALIDARG;
            }
            own.text = text;
            S_OK
        })
    }
}

unsafe extern "system" fn text(this: u64, target: *mut u16, size: u32) -> i32 {
    unsafe {
        with(this, |tree, node| {
            write_text(&tree.nodes[node].text, target, size)
        })
    }
}

unsafe extern "system" fn text_length(this: u64) -> u32 {
    unsafe { with(this, |tree, node| length_of(&tree.nodes[node].text)) }
}

unsafe extern "system" fn set_object(this: u64, name: *const u16, given: u64) -> i32 {
    unsafe {
        let own_name = read_text(name);
        let Some(text) = attribute::text_of(given, this, &own_name) else {
            return E_INVALIDARG;
        };
        let status = set_value(this, name, Some(text));
        if status == S_OK {
            attribute::attach(given, this, own_name);
        }
        status
    }
}

unsafe extern "system" fn set_pod(
    this: u64,
    name: *const u16,
    kind: u32,
    data: *const u32,
    size: u32,
) -> i32 {
    if values::pod_size(kind) != Some(size as usize) || data.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let parts: Vec<u32> = (0..size as usize / 4)
            .map(|at| data.add(at).read_unaligned())
            .collect();
        match self::kind(this, name) {
            Some(own) if own.is_pod(kind) => set_value(this, name, values::from_pod(kind, &parts)),
            _ => E_INVALIDARG,
        }
    }
}

/// `D2D1_SVG_ATTRIBUTE_STRING_TYPE_ID`: only the identifier it speaks about.
const ID: u32 = 1;

unsafe extern "system" fn set_string(
    this: u64,
    name: *const u16,
    kind: u32,
    given: *const u16,
) -> i32 {
    if kind > ID || given.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let given = read_text(given);
        let value = match kind {
            ID => self::kind(this, name).and_then(|own| own.with_id(&given)),
            _ => Some(given),
        };
        set_value(this, name, value)
    }
}

unsafe extern "system" fn get_object(
    this: u64,
    name: *const u16,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        match value(this, name) {
            Some(value) => attribute::of(this, read_text(name), &value, id, target),
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn get_pod(
    this: u64,
    name: *const u16,
    kind: u32,
    target: *mut u32,
    size: u32,
) -> i32 {
    if values::pod_size(kind) != Some(size as usize) || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let mut parts = self::kind(this, name)
            .filter(|own| own.is_pod(kind))
            .and_then(|_| values::to_pod(kind, &value(this, name)?));
        // As a simple number, a percentage is what it comes to.
        if kind == 0
            && let Some(parts) = &mut parts
            && let Some(length) = value(this, name).and_then(|value| values::Length::parse(&value))
        {
            let whole = inside(Element::at(this).data.document.0).size;
            let room = with(this, |tree, node| draw::room(tree, node, whole));
            parts[0] = length.of(draw::part(&read_text(name), room)).to_bits();
        }
        let Some(parts) = parts else {
            return E_INVALIDARG;
        };
        for (at, part) in parts.into_iter().enumerate() {
            target.add(at).write_unaligned(part);
        }
    }
    S_OK
}

unsafe fn string(this: u64, name: *const u16, kind: u32) -> Option<String> {
    let (value, own) = unsafe { (value(this, name)?, self::kind(this, name)?) };
    match kind {
        ID => own.id(&value).map(String::from),
        0 => own.tidy(&value, true),
        _ => None,
    }
}

unsafe extern "system" fn get_string(
    this: u64,
    name: *const u16,
    kind: u32,
    target: *mut u16,
    size: u32,
) -> i32 {
    unsafe {
        match string(this, name, kind) {
            Some(value) => write_text(&value, target, size),
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn string_length(
    this: u64,
    name: *const u16,
    kind: u32,
    target: *mut u32,
) -> i32 {
    unsafe {
        let Some(value) = string(this, name, kind) else {
            return E_INVALIDARG;
        };
        *target = length_of(&value);
    }
    S_OK
}
