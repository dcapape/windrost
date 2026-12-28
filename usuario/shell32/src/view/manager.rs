//! The columns of a view, so that a program can change them (`IColumnManager`).

use super::commands::is_bin;
use super::native::list;
use super::{COMPUTER_COLUMNS, State, View, entries};
use crate::folder::{Property, column_of, property_of};
use crate::object::Table;
use crate::owned::{Part, part_query};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, S_OK};
use alloc::vec::Vec;

pub static TABLE: Table<8> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    set_info as *const (),
    info as *const (),
    count as *const (),
    columns as *const (),
    set_columns as *const (),
]);

/// `CM_COLUMNINFO`.
#[repr(C)]
struct Info {
    size: u32,
    mask: u32,
    state: u32,
    width: u32,
    default_width: u32,
    ideal_width: u32,
    name: [u16; 80],
}

/// What is given about a column (`CM_MASK`).
mod field {
    pub const WIDTH: u32 = 1;
    pub const DEFAULT_WIDTH: u32 = 2;
    pub const IDEAL_WIDTH: u32 = 4;
    pub const NAME: u32 = 8;
    pub const STATE: u32 = 0x10;
}

/// `CM_STATE_VISIBLE`.
const VISIBLE: u32 = 1;
/// The widths that are chosen automatically (`CM_SET_WIDTH_VALUE`).
const USE_DEFAULT: u32 = -1_i32 as u32;
const AUTO_SIZE: u32 = -2_i32 as u32;

unsafe fn view<'a>(this: u64) -> &'a State {
    unsafe { &View::at(Part::at(this).data.0).data }
}

/// How many the folder has.
unsafe fn known(this: &State) -> usize {
    let has = |&column: &usize| unsafe { entries::details(this.folder.0, None, column) }.is_some();
    (0..COMPUTER_COLUMNS).take_while(has).count()
}

/// The one that shows a property, if the folder has it.
unsafe fn find(this: &State, property: *const Property) -> Option<usize> {
    unsafe {
        let column = column_of(property.as_ref()?)?;
        (column < known(this)).then_some(column)
    }
}

fn is_visible(this: &State, column: usize) -> bool {
    this.hidden_columns.get() & 1 << column == 0
}

fn set_width(this: &State, column: usize, width: i32) {
    this.send(list::SET_WIDTH, column as u64, width as i64 as u64);
}

/// Removes it from the view or puts it back as it was.
fn set_visible(this: &State, column: usize, visible: bool) {
    if visible == is_visible(this, column) {
        return;
    }
    let mut widths = this.widths.get();
    if visible {
        set_width(this, column, widths[column]);
    } else {
        widths[column] = this.send(list::WIDTH, column as u64, 0) as i32;
        this.widths.set(widths);
        set_width(this, column, 0);
    }
    this.hidden_columns
        .set(this.hidden_columns.get() ^ 1 << column);
}

unsafe extern "system" fn set_info(
    this: u64,
    property: *const Property,
    given: *const Info,
) -> i32 {
    unsafe {
        let own = view(this);
        let (Some(column), Some(given)) = (find(own, property), given.as_ref()) else {
            return E_INVALIDARG;
        };
        if given.size as usize != size_of::<Info>() || own.control.get() == 0 {
            return E_INVALIDARG;
        }
        if given.mask & field::STATE != 0 {
            // The name cannot be removed.
            set_visible(own, column, given.state & VISIBLE != 0 || column == 0);
        }
        if given.mask & field::WIDTH != 0 {
            let width = match given.width {
                USE_DEFAULT => super::default_width(own, column),
                // `LVSCW_AUTOSIZE`
                AUTO_SIZE => -1,
                width => width as i32,
            };
            if is_visible(own, column) {
                set_width(own, column, width);
            } else if width >= 0 {
                let mut widths = own.widths.get();
                widths[column] = width;
                own.widths.set(widths);
            }
        }
    }
    S_OK
}

unsafe extern "system" fn info(this: u64, property: *const Property, target: *mut Info) -> i32 {
    unsafe {
        let own = view(this);
        let (Some(column), Some(target)) = (find(own, property), target.as_mut()) else {
            return E_INVALIDARG;
        };
        if target.size as usize != size_of::<Info>() {
            return E_INVALIDARG;
        }
        let Some((name, ..)) = entries::details(own.folder.0, None, column) else {
            return E_FAIL;
        };
        let width = match is_visible(own, column) {
            true => own.send(list::WIDTH, column as u64, 0) as u32,
            false => own.widths.get()[column] as u32,
        };
        if target.mask & field::STATE != 0 {
            target.state = is_visible(own, column) as u32 * VISIBLE;
        }
        if target.mask & field::WIDTH != 0 {
            target.width = width;
        }
        let default_width = super::default_width(own, column) as u32;
        if target.mask & field::DEFAULT_WIDTH != 0 {
            target.default_width = default_width;
        }
        if target.mask & field::IDEAL_WIDTH != 0 {
            target.ideal_width = default_width;
        }
        if target.mask & field::NAME != 0 {
            let length = name.len().min(target.name.len() - 1);
            put(target.name.as_mut_ptr(), &name[..length]);
        }
    }
    S_OK
}

/// The requested ones (`CM_ENUM_FLAGS`): all, or the visible ones, in the order in which they are
/// shown.
unsafe fn wanted(this: &State, which: u32) -> Option<Vec<usize>> {
    const ALL: u32 = 1;
    const ONLY_VISIBLE: u32 = 2;
    let count = unsafe { known(this) };
    match which {
        ALL => Some((0..count).collect()),
        ONLY_VISIBLE => {
            let mut order: Vec<i32> = (0..count as i32).collect();
            this.send(list::ORDER, count as u64, order.as_mut_ptr() as u64);
            let order = order.into_iter().map(|column| column as usize);
            Some(order.filter(|&column| is_visible(this, column)).collect())
        }
        _ => None,
    }
}

unsafe extern "system" fn count(this: u64, which: u32, target: *mut u32) -> i32 {
    unsafe {
        match (wanted(view(this), which), target.is_null()) {
            (Some(all), false) => *target = all.len() as u32,
            _ => return E_INVALIDARG,
        }
    }
    S_OK
}

unsafe extern "system" fn columns(this: u64, which: u32, target: *mut Property, room: u32) -> i32 {
    unsafe {
        let own = view(this);
        let Some(all) =
            wanted(own, which).filter(|all| !target.is_null() && room as usize >= all.len())
        else {
            return E_INVALIDARG;
        };
        for (at, column) in all.into_iter().enumerate() {
            let Some(property) = property_of(column, is_bin(own)) else {
                return E_FAIL;
            };
            target.add(at).write(property);
        }
    }
    S_OK
}

/// Leaves only those, in that order.
unsafe extern "system" fn set_columns(this: u64, given: *const Property, count: u32) -> i32 {
    if given.is_null() || count == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let own = view(this);
        if own.control.get() == 0 {
            return E_FAIL;
        }
        let columns = (0..count as usize).map(|at| find(own, given.add(at)));
        let Some(mut order) = columns.collect::<Option<Vec<_>>>() else {
            return E_INVALIDARG;
        };
        let has_repeated = (1..order.len()).any(|at| order[..at].contains(&order[at]));
        if has_repeated {
            return E_INVALIDARG;
        }
        // The name is always there.
        if !order.contains(&0) {
            order.insert(0, 0);
        }
        let all = known(own);
        for column in 0..all {
            set_visible(own, column, order.contains(&column));
        }
        for column in 0..all {
            if !order.contains(&column) {
                order.push(column);
            }
        }
        let order: Vec<i32> = order.into_iter().map(|column| column as i32).collect();
        own.send(list::SET_ORDER, order.len() as u64, order.as_ptr() as u64);
    }
    S_OK
}
