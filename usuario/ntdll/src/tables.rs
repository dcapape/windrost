//! Generic tables (`RtlInsertElementGenericTable` and the rest): elements sorted with a function of
//! the program, which also gives the memory for each one. There are two sets, with a different
//! structure. Windows uses trees; here it is a sorted list with pointers.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr;

/// With the first, the second and what they are to each other: less, greater or equal.
type Compare = unsafe extern "system" fn(u64, *const u8, *const u8) -> i32;
type Allocate = unsafe extern "system" fn(u64, u32) -> *mut u8;
type Free = unsafe extern "system" fn(u64, *mut u8);

const LESS: i32 = 0;
const GREATER: i32 = 1;

/// What goes before each element on Windows. It is not used here, but the program expects it to be
/// included in the size it is asked for.
const HEADER: usize = 32;

/// What is stored in the first field, where Windows has the root of the tree. With the table empty
/// it is null, which is how one checks whether it is.
#[derive(Default)]
struct Elements {
    sorted: Vec<*mut u8>,
    /// In order of arrival.
    arrived: Vec<*mut u8>,
}

/// Where each field of the table is.
trait Layout {
    const SIZE: usize;
    const POSITION: usize;
    const COUNT: usize;
    const FUNCTIONS: usize;
}

/// `RTL_GENERIC_TABLE`.
struct Splay;
/// `RTL_AVL_TABLE`.
struct Avl;

impl Layout for Splay {
    const SIZE: usize = 72;
    const POSITION: usize = 32;
    const COUNT: usize = 36;
    const FUNCTIONS: usize = 40;
}

impl Layout for Avl {
    const SIZE: usize = 104;
    const POSITION: usize = 40;
    const COUNT: usize = 44;
    const FUNCTIONS: usize = 72;
}

unsafe fn field<T>(table: u64, at: usize) -> *mut T {
    (table + at as u64) as *mut T
}

unsafe fn initialize<L: Layout>(table: u64, functions: [u64; 4]) {
    // SAFETY: the caller guarantees it, here and in the others: it is a table of theirs.
    unsafe {
        (table as *mut u8).write_bytes(0, L::SIZE);
        *field(table, L::FUNCTIONS) = functions;
    }
}

unsafe fn elements<'a>(table: u64) -> Option<&'a mut Elements> {
    unsafe { (*field::<*mut Elements>(table, 0)).as_mut() }
}

/// Where one is or, if it is not there, where it would go.
unsafe fn search<L: Layout>(table: u64, wanted: *const u8) -> Result<usize, usize> {
    unsafe {
        let compare: Compare = *field(table, L::FUNCTIONS);
        let Some(elements) = elements(table) else {
            return Err(0);
        };
        let order = |found: &*mut u8| match compare(table, *found, wanted) {
            LESS => core::cmp::Ordering::Less,
            GREATER => core::cmp::Ordering::Greater,
            _ => core::cmp::Ordering::Equal,
        };
        elements.sorted.binary_search_by(order)
    }
}

unsafe fn insert<L: Layout>(table: u64, data: *const u8, size: u32, is_new: *mut u8) -> *mut u8 {
    unsafe {
        if !is_new.is_null() {
            *is_new = 0;
        }
        let at = match search::<L>(table, data) {
            Ok(at) => return elements(table).map_or(ptr::null_mut(), |all| all.sorted[at]),
            Err(at) => at,
        };
        let allocate: Allocate = *field(table, L::FUNCTIONS + 8);
        let block = allocate(table, size + HEADER as u32);
        if block.is_null() {
            return block;
        }
        let new = block.add(HEADER);
        new.copy_from_nonoverlapping(data, size as usize);
        let root = field::<*mut Elements>(table, 0);
        if (*root).is_null() {
            *root = Box::into_raw(Box::default());
        }
        let elements = &mut **root;
        elements.sorted.insert(at, new);
        elements.arrived.push(new);
        *field(table, L::COUNT) = elements.sorted.len() as u32;
        if !is_new.is_null() {
            *is_new = 1;
        }
        new
    }
}

unsafe fn delete<L: Layout>(table: u64, wanted: *const u8) -> u8 {
    unsafe {
        let (Ok(at), Some(elements)) = (search::<L>(table, wanted), elements(table)) else {
            return 0;
        };
        let old = elements.sorted.remove(at);
        elements.arrived.retain(|one| *one != old);
        let left = elements.sorted.len() as u32;
        *field(table, L::COUNT) = left;
        if left == 0 {
            let root = field::<*mut Elements>(table, 0);
            drop(Box::from_raw(root.replace(ptr::null_mut())));
        }
        let free: Free = *field(table, L::FUNCTIONS + 16);
        free(table, old.sub(HEADER));
    }
    1
}

unsafe fn look_up<L: Layout>(table: u64, wanted: *const u8) -> *mut u8 {
    unsafe {
        match (search::<L>(table, wanted), elements(table)) {
            (Ok(at), Some(elements)) => elements.sorted[at],
            _ => ptr::null_mut(),
        }
    }
}

/// The next one, in order. The table remembers where it is up to.
unsafe fn enumerate<L: Layout>(table: u64, restart: u8) -> *mut u8 {
    unsafe {
        let position = field::<u32>(table, L::POSITION);
        if restart != 0 {
            *position = 0;
        }
        let found = elements(table).and_then(|all| all.sorted.get(*position as usize).copied());
        *position += found.is_some() as u32;
        found.unwrap_or(ptr::null_mut())
    }
}

/// The same, but the caller remembers it: `last` has the last one it was given.
unsafe fn enumerate_from(table: u64, last: *mut *mut u8) -> *mut u8 {
    unsafe {
        let Some(elements) = elements(table) else {
            return ptr::null_mut();
        };
        let next = match *last {
            last if last.is_null() => 0,
            last => match elements.sorted.iter().position(|one| *one == last) {
                Some(at) => at + 1,
                None => return ptr::null_mut(),
            },
        };
        let found = elements
            .sorted
            .get(next)
            .copied()
            .unwrap_or(ptr::null_mut());
        if !found.is_null() {
            *last = found;
        }
        found
    }
}

macro_rules! tables {
    ($($layout:ty: $initialize:ident $insert:ident $delete:ident $look_up:ident $enumerate:ident
        $enumerate_from:ident $count:ident $is_empty:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $initialize(
            table: u64,
            compare: u64,
            allocate: u64,
            free: u64,
            context: u64,
        ) {
            unsafe { initialize::<$layout>(table, [compare, allocate, free, context]) };
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $insert(
            table: u64,
            data: *const u8,
            size: u32,
            is_new: *mut u8,
        ) -> *mut u8 {
            unsafe { insert::<$layout>(table, data, size, is_new) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $delete(table: u64, wanted: *const u8) -> u8 {
            unsafe { delete::<$layout>(table, wanted) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $look_up(table: u64, wanted: *const u8) -> *mut u8 {
            unsafe { look_up::<$layout>(table, wanted) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $enumerate(table: u64, restart: u8) -> *mut u8 {
            unsafe { enumerate::<$layout>(table, restart) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $enumerate_from(table: u64, last: *mut *mut u8) -> *mut u8 {
            unsafe { enumerate_from(table, last) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $count(table: u64) -> u32 {
            unsafe { *field(table, <$layout>::COUNT) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $is_empty(table: u64) -> u8 {
            unsafe { ($count(table) == 0) as u8 }
        }
    )* };
}

tables! {
    Splay: RtlInitializeGenericTable RtlInsertElementGenericTable RtlDeleteElementGenericTable
        RtlLookupElementGenericTable RtlEnumerateGenericTable
        RtlEnumerateGenericTableWithoutSplaying RtlNumberGenericTableElements
        RtlIsGenericTableEmpty;
    Avl: RtlInitializeGenericTableAvl RtlInsertElementGenericTableAvl
        RtlDeleteElementGenericTableAvl RtlLookupElementGenericTableAvl
        RtlEnumerateGenericTableAvl RtlEnumerateGenericTableWithoutSplayingAvl
        RtlNumberGenericTableElementsAvl RtlIsGenericTableEmptyAvl;
}

/// The one that arrived in that position.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetElementGenericTable(table: u64, index: u32) -> *mut u8 {
    let found = unsafe { elements(table) }.and_then(|all| all.arrived.get(index as usize).copied());
    found.unwrap_or(ptr::null_mut())
}
