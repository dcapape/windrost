//! Trees and tables whose links are inside the elements of the program: splay trees
//! (`RTL_SPLAY_LINKS`), prefixes of names (`PREFIX_TABLE`) and hash tables that grow
//! (`RTL_DYNAMIC_HASH_TABLE`).

use crate::loader::ListEntry;
use crate::strings::{AnsiString, bytes};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr;

// --- Splay trees ---

/// `RTL_SPLAY_LINKS`. The parent of the root is the root itself.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Links {
    parent: *mut Links,
    left: *mut Links,
    right: *mut Links,
}

type Link = *mut Links;

unsafe fn is_root(link: Link) -> bool {
    unsafe { (*link).parent == link }
}

unsafe fn is_left(link: Link) -> bool {
    unsafe { (*(*link).parent).left == link }
}

/// Puts `new`, which can be null, where `old` hung.
unsafe fn replace(old: Link, new: Link) {
    unsafe {
        let parent = (*old).parent;
        if is_root(old) {
            if !new.is_null() {
                (*new).parent = new;
            }
            return;
        }
        match is_left(old) {
            true => (*parent).left = new,
            false => (*parent).right = new,
        }
        if !new.is_null() {
            (*new).parent = parent;
        }
    }
}

/// Moves one up a step: its parent becomes its child.
unsafe fn rotate(link: Link) {
    unsafe {
        let parent = (*link).parent;
        let was_left = is_left(link);
        replace(parent, link);
        let moved = if was_left {
            core::mem::replace(&mut (*link).right, parent)
        } else {
            core::mem::replace(&mut (*link).left, parent)
        };
        match was_left {
            true => (*parent).left = moved,
            false => (*parent).right = moved,
        }
        if !moved.is_null() {
            (*moved).parent = parent;
        }
        (*parent).parent = link;
    }
}

/// Takes one up to the root, which it returns.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSplay(link: Link) -> Link {
    unsafe {
        while !is_root(link) {
            let parent = (*link).parent;
            if !is_root(parent) {
                // In a straight line, the parent goes first.
                let first = if is_left(link) == is_left(parent) {
                    parent
                } else {
                    link
                };
                rotate(first);
            }
            rotate(link);
        }
    }
    link
}

unsafe fn last_right(mut link: Link) -> Link {
    unsafe {
        while !(*link).right.is_null() {
            link = (*link).right;
        }
    }
    link
}

unsafe fn last_left(mut link: Link) -> Link {
    unsafe {
        while !(*link).left.is_null() {
            link = (*link).left;
        }
    }
    link
}

/// The previous one, among those below it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSubtreePredecessor(link: Link) -> Link {
    unsafe {
        match (*link).left {
            left if left.is_null() => left,
            left => last_right(left),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSubtreeSuccessor(link: Link) -> Link {
    unsafe {
        match (*link).right {
            right if right.is_null() => right,
            right => last_left(right),
        }
    }
}

/// The parent of the first one, going up, that hangs from that side.
unsafe fn above(mut link: Link, from_left: bool) -> Link {
    unsafe {
        while !is_root(link) {
            if is_left(link) == from_left {
                return (*link).parent;
            }
            link = (*link).parent;
        }
    }
    ptr::null_mut()
}

/// The previous one in the whole tree.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRealPredecessor(link: Link) -> Link {
    unsafe {
        match RtlSubtreePredecessor(link) {
            below if below.is_null() => above(link, false),
            below => below,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRealSuccessor(link: Link) -> Link {
    unsafe {
        match RtlSubtreeSuccessor(link) {
            below if below.is_null() => above(link, true),
            below => below,
        }
    }
}

/// Takes one out. Returns another one that is left in the tree, near where it was, or null.
unsafe fn remove(link: Link) -> Link {
    unsafe {
        let (left, right) = ((*link).left, (*link).right);
        if left.is_null() || right.is_null() {
            let child = if left.is_null() { right } else { left };
            let was_root = is_root(link);
            replace(link, child);
            return if was_root { child } else { (*link).parent };
        }
        // The previous one, which has nothing on its right, takes its place.
        let previous = last_right(left);
        let near = match (*previous).parent {
            parent if parent == link => previous,
            parent => parent,
        };
        if previous != left {
            replace(previous, (*previous).left);
            (*previous).left = left;
            (*left).parent = previous;
        }
        (*previous).right = right;
        (*right).parent = previous;
        replace(link, previous);
        near
    }
}

/// Returns the new root, or null if there is nothing left.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDelete(link: Link) -> Link {
    unsafe {
        match remove(link) {
            near if near.is_null() => near,
            near => RtlSplay(near),
        }
    }
}

/// The same, without moving the others.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteNoSplay(link: Link, root: *mut Link) {
    unsafe {
        let mut near = remove(link);
        while !near.is_null() && !is_root(near) {
            near = (*near).parent;
        }
        *root = near;
    }
}

// --- Prefixes of names ---

/// `PREFIX_TABLE`. On Windows it has trees; here, a list that goes from the longest to the shortest.
#[repr(C)]
pub struct Prefixes {
    kind: i16,
    length: i16,
    next: *mut Prefix,
}

/// `PREFIX_TABLE_ENTRY`: it is given by the program.
#[repr(C)]
pub struct Prefix {
    kind: i16,
    length: i16,
    next: *mut Prefix,
    links: Links,
    text: *const AnsiString,
}

const TABLE_KIND: i16 = 0x200;
const PREFIX_KIND: i16 = 0x201;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PfxInitialize(table: *mut Prefixes) {
    let empty = Prefixes {
        kind: TABLE_KIND,
        length: 0,
        next: ptr::null_mut(),
    };
    unsafe { *table = empty };
}

/// Zero if it was already there. The text has to live as long as the entry.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PfxInsertPrefix(
    table: *mut Prefixes,
    text: *const AnsiString,
    entry: *mut Prefix,
) -> u8 {
    unsafe {
        let new = bytes(text);
        let mut place = &raw mut (*table).next;
        while let Some(other) = (*place).as_mut() {
            let old = bytes(other.text);
            if old == new {
                return 0;
            }
            if old.len() < new.len() {
                break;
            }
            place = &raw mut other.next;
        }
        *entry = Prefix {
            kind: PREFIX_KIND,
            length: new.len() as i16,
            next: *place,
            links: Links {
                parent: &raw mut (*entry).links,
                left: ptr::null_mut(),
                right: ptr::null_mut(),
            },
            text,
        };
        *place = entry;
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PfxRemovePrefix(table: *mut Prefixes, entry: *mut Prefix) {
    unsafe {
        let mut place = &raw mut (*table).next;
        while let Some(other) = (*place).as_mut() {
            if ptr::eq(other, entry) {
                *place = other.next;
                return;
            }
            place = &raw mut other.next;
        }
    }
}

/// The longest one that is the start of that name, in whole parts: `\a` is not that of `\ab`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PfxFindPrefix(
    table: *const Prefixes,
    name: *const AnsiString,
) -> *mut Prefix {
    const SEPARATOR: u8 = b'\\';
    unsafe {
        let name = bytes(name);
        let mut next = (*table).next;
        while let Some(entry) = next.as_ref() {
            let prefix = bytes(entry.text);
            if let Some(rest) = name.strip_prefix(prefix)
                && (matches!(rest, [] | [SEPARATOR, ..]) || prefix.ends_with(&[SEPARATOR]))
            {
                return next;
            }
            next = entry.next;
        }
    }
    ptr::null_mut()
}

// --- Hash tables ---

/// `RTL_DYNAMIC_HASH_TABLE`. The macros of Windows read its counts.
#[repr(C)]
pub struct Table {
    flags: u32,
    shift: u32,
    size: u32,
    /// The next bucket to be split in two.
    pivot: u32,
    mask: u32,
    entries: u32,
    filled: u32,
    enumerators: u32,
    /// The heads of the lists. Each one is a block of its own, because the elements point to it.
    #[allow(clippy::vec_box)]
    buckets: *mut Vec<Box<ListEntry>>,
}

/// `RTL_DYNAMIC_HASH_TABLE_ENTRY`.
#[repr(C)]
pub struct Entry {
    link: ListEntry,
    signature: u64,
}

/// `RTL_DYNAMIC_HASH_TABLE_CONTEXT`: where a search is up to.
#[repr(C)]
pub struct Place {
    head: *mut ListEntry,
    previous: *mut ListEntry,
    signature: u64,
}

/// `RTL_DYNAMIC_HASH_TABLE_ENUMERATOR`. It is in the list like one more, so that the others can
/// come and go.
#[repr(C)]
pub struct Enumerator {
    entry: Entry,
    head: *mut ListEntry,
    bucket: u32,
}

const ALLOCATED: u32 = 1;
const FEWEST: u32 = 128;
const MOST: u32 = 1 << 26;
/// The signature of the enumerators. An element with that one is changed to the other.
const RESERVED: u64 = 0;
const INSTEAD: u64 = 1;

fn signature_of(signature: u64) -> u64 {
    match signature {
        RESERVED => INSTEAD,
        signature => signature,
    }
}

unsafe fn insert_after(place: *mut ListEntry, new: *mut ListEntry) {
    unsafe {
        let next = (*place).next;
        *new = ListEntry {
            next,
            previous: place,
        };
        (*next).previous = new;
        (*place).next = new;
    }
}

unsafe fn unlink(link: *mut ListEntry) {
    unsafe {
        let ListEntry { next, previous } = *link;
        (*previous).next = next;
        (*next).previous = previous;
    }
}

fn new_bucket() -> Box<ListEntry> {
    let mut head = Box::new(ListEntry {
        next: ptr::null_mut(),
        previous: ptr::null_mut(),
    });
    let itself = &raw mut *head;
    *head = ListEntry {
        next: itself,
        previous: itself,
    };
    head
}

/// The next element of a list, without the enumerators, or null.
unsafe fn next_entry(head: *mut ListEntry, mut link: *mut ListEntry) -> *mut Entry {
    unsafe {
        loop {
            link = (*link).next;
            if link == head {
                return ptr::null_mut();
            }
            let entry = link.cast::<Entry>();
            if (*entry).signature != RESERVED {
                return entry;
            }
        }
    }
}

impl Table {
    fn bucket_of(&self, signature: u64) -> u32 {
        let mixed = (signature >> self.shift).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
        let hash = mixed as u32;
        match hash & self.mask {
            // Those before the pivot are already split.
            bucket if bucket < self.pivot => hash & (self.mask << 1 | 1),
            bucket => bucket,
        }
    }

    unsafe fn head(&self, bucket: u32) -> *mut ListEntry {
        unsafe { &raw mut *(&mut *self.buckets)[bucket as usize] }
    }

    unsafe fn is_empty(&self, head: *mut ListEntry) -> bool {
        unsafe { next_entry(head, head).is_null() }
    }

    /// Goes through the elements of a list that have to be in another one.
    unsafe fn move_all(&self, from: *mut ListEntry, to: *mut ListEntry, all: bool) {
        unsafe {
            let mut entry = next_entry(from, from);
            while !entry.is_null() {
                let next = next_entry(from, entry.cast());
                if all || self.head(self.bucket_of((*entry).signature)) == to {
                    unlink(entry.cast());
                    insert_after((*to).previous, entry.cast());
                }
                entry = next;
            }
        }
    }
}

/// With `*target` at null, the table is also created. The size is a power of two, from 128.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateHashTableEx(
    target: *mut *mut Table,
    size: u32,
    shift: u32,
    flags: u32,
) -> u8 {
    let size = if size == 0 { FEWEST } else { size };
    if flags != 0 || shift >= 64 || !size.is_power_of_two() || !(FEWEST..=MOST).contains(&size) {
        return 0;
    }
    unsafe {
        let is_new = (*target).is_null();
        let buckets: Vec<_> = (0..size).map(|_| new_bucket()).collect();
        let table = Table {
            flags: if is_new { ALLOCATED } else { 0 },
            shift,
            size,
            pivot: 0,
            mask: size - 1,
            entries: 0,
            filled: 0,
            enumerators: 0,
            buckets: Box::into_raw(Box::new(buckets)),
        };
        match is_new {
            true => *target = Box::into_raw(Box::new(table)),
            false => (*target).write(table),
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateHashTable(
    target: *mut *mut Table,
    shift: u32,
    flags: u32,
) -> u8 {
    unsafe { RtlCreateHashTableEx(target, 0, shift, flags) }
}

/// The elements belong to the program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteHashTable(table: *mut Table) {
    unsafe {
        drop(Box::from_raw((*table).buckets));
        (*table).buckets = ptr::null_mut();
        if (*table).flags & ALLOCATED != 0 {
            drop(Box::from_raw(table));
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInsertEntryHashTable(
    table: *mut Table,
    entry: *mut Entry,
    signature: u64,
    place: *mut Place,
) -> u8 {
    let signature = signature_of(signature);
    unsafe {
        let table = &mut *table;
        let head = table.head(table.bucket_of(signature));
        table.filled += table.is_empty(head) as u32;
        table.entries += 1;
        (*entry).signature = signature;
        insert_after((*head).previous, entry.cast());
        if let Some(place) = place.as_mut() {
            let previous = (*entry).link.previous;
            *place = Place {
                head,
                previous,
                signature,
            };
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRemoveEntryHashTable(
    table: *mut Table,
    entry: *mut Entry,
    place: *mut Place,
) -> u8 {
    unsafe {
        let table = &mut *table;
        let signature = (*entry).signature;
        let head = table.head(table.bucket_of(signature));
        let previous = (*entry).link.previous;
        unlink(entry.cast());
        table.entries -= 1;
        table.filled -= table.is_empty(head) as u32;
        if let Some(place) = place.as_mut() {
            *place = Place {
                head,
                previous,
                signature,
            };
        }
    }
    1
}

/// The next one with the signature of the search, which stays there.
unsafe fn find(place: &mut Place, mut from: *mut ListEntry) -> *mut Entry {
    unsafe {
        loop {
            let entry = next_entry(place.head, from);
            if entry.is_null() || (*entry).signature == place.signature {
                if !entry.is_null() {
                    place.previous = (*entry).link.previous;
                }
                return entry;
            }
            from = entry.cast();
        }
    }
}

/// The first one with that signature. The program has to check that it is the one it wants, and ask
/// for the next one if it is not.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLookupEntryHashTable(
    table: *mut Table,
    signature: u64,
    place: *mut Place,
) -> *mut Entry {
    let signature = signature_of(signature);
    unsafe {
        let head = (*table).head((*table).bucket_of(signature));
        let mut own = Place {
            head,
            previous: head,
            signature,
        };
        let found = find(&mut own, head);
        if let Some(place) = place.as_mut() {
            *place = own;
        }
        found
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetNextEntryHashTable(
    _table: *mut Table,
    place: *mut Place,
) -> *mut Entry {
    unsafe {
        let place = &mut *place;
        // The one that was given goes after the previous one.
        let current = (*place.previous).next;
        match current == place.head {
            true => ptr::null_mut(),
            false => find(place, current),
        }
    }
}

/// One more bucket, with part of the elements of another. Not while somebody is going through it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExpandHashTable(table: *mut Table) -> u8 {
    unsafe {
        let table = &mut *table;
        if table.enumerators != 0 || table.size >= MOST {
            return 0;
        }
        let from = table.head(table.pivot);
        (&mut *table.buckets).push(new_bucket());
        let to = table.head(table.size);
        table.size += 1;
        table.pivot += 1;
        let was_filled = !table.is_empty(from);
        table.move_all(from, to, false);
        table.filled -= was_filled as u32;
        table.filled += !table.is_empty(from) as u32 + !table.is_empty(to) as u32;
        if table.pivot > table.mask {
            table.pivot = 0;
            table.mask = table.mask << 1 | 1;
        }
    }
    1
}

/// One bucket less.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlContractHashTable(table: *mut Table) -> u8 {
    unsafe {
        let table = &mut *table;
        if table.enumerators != 0 || table.size <= FEWEST {
            return 0;
        }
        if table.pivot == 0 {
            table.mask >>= 1;
            table.pivot = table.mask + 1;
        }
        table.pivot -= 1;
        table.size -= 1;
        let (from, to) = (table.head(table.size), table.head(table.pivot));
        table.filled -= !table.is_empty(from) as u32 + !table.is_empty(to) as u32;
        table.move_all(from, to, true);
        table.filled += !table.is_empty(to) as u32;
        (&mut *table.buckets).pop();
    }
    1
}

macro_rules! enumerations {
    ($($start:ident $next:ident $end:ident;)*) => { $(
        /// While it lasts, the table does not change size.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $start(table: *mut Table, target: *mut Enumerator) -> u8 {
            unsafe {
                (*table).enumerators += 1;
                let head = (*table).head(0);
                (*target).entry.signature = RESERVED;
                ((*target).head, (*target).bucket) = (head, 0);
                insert_after(head, target.cast());
            }
            1
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $next(
            table: *mut Table,
            enumerator: *mut Enumerator,
        ) -> *mut Entry {
            unsafe {
                let (table, state) = (&*table, &mut *enumerator);
                loop {
                    let found = next_entry(state.head, enumerator.cast());
                    if !found.is_null() {
                        unlink(enumerator.cast());
                        insert_after(found.cast(), enumerator.cast());
                        return found;
                    }
                    if state.bucket + 1 >= table.size {
                        return found;
                    }
                    unlink(enumerator.cast());
                    state.bucket += 1;
                    state.head = table.head(state.bucket);
                    insert_after(state.head, enumerator.cast());
                }
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $end(table: *mut Table, enumerator: *mut Enumerator) {
            unsafe {
                unlink(enumerator.cast());
                (*table).enumerators -= 1;
            }
        }
    )* };
}

enumerations! {
    RtlInitEnumerationHashTable RtlEnumerateEntryHashTable RtlEndEnumerationHashTable;
    RtlInitWeakEnumerationHashTable RtlWeaklyEnumerateEntryHashTable
        RtlEndWeakEnumerationHashTable;
    RtlInitStrongEnumerationHashTable RtlStronglyEnumerateEntryHashTable
        RtlEndStrongEnumerationHashTable;
}
