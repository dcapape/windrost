//! The classes of objects that `shell32` makes and their factory. `CoCreateInstance` uses them.

use crate::object::{Table, UNKNOWN, guid, interface};
use crate::{
    E_INVALIDARG, S_OK, drag_image, engine, explorer, gestures, results, shortcut, taskbar, view,
};

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const FACTORY: u128 = interface(1);

/// Gives an object of the class: its `QueryInterface`, without checking which one.
type Create = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;

#[repr(C)]
struct Factory {
    table: &'static Table<5>,
    class: u128,
    create: Create,
}

static TABLE: Table<5> = Table([
    query as *const (),
    keep as *const (),
    keep as *const (),
    create as *const (),
    done as *const (), // LockServer
]);

/// Duran siempre.
static FACTORIES: [Factory; 8] = [
    Factory {
        table: &TABLE,
        // `CLSID_DragDropHelper`.
        class: 0x4657278A_411B_11D2_839A_00C04FD918D0,
        create: drag_image::helper_query,
    },
    Factory {
        table: &TABLE,
        // `CLSID_FileOperation`.
        class: 0x3AD05575_8857_4850_9277_11B85BDB8E09,
        create: engine::create,
    },
    Factory {
        table: &TABLE,
        // `DirectManipulationManager`.
        class: 0x54E211B6_3650_4F75_8334_FA359598E1C5,
        create: gestures::manager_query,
    },
    Factory {
        table: &TABLE,
        // The "Open with" dialog, which in Windows belongs to `OpenWith.exe`.
        class: 0xE44E9428_BDBC_4987_A099_40DC8FD255E7,
        create: explorer::launcher_query,
    },
    Factory {
        table: &TABLE,
        // `CLSID_ShellLink`.
        class: interface(0x0002_1401),
        create: shortcut::create,
    },
    Factory {
        table: &TABLE,
        // `CLSID_ExplorerBrowser`.
        class: 0x71F96385_DDD6_48D3_A0C1_AE06E8B055FB,
        create: view::browser::create,
    },
    Factory {
        table: &TABLE,
        // `CLSID_ResultsFolder`.
        class: 0x2965E715_EB66_4719_B53F_1672673BBEFA,
        create: results::create,
    },
    Factory {
        table: &TABLE,
        // `CLSID_TaskbarList`.
        class: 0x56FDF344_FD6D_11D0_958A_006097C9A090,
        create: taskbar::query,
    },
];

/// `AddRef` and `Release` of what lasts forever.
pub extern "system" fn keep(_: u64) -> u32 {
    1
}

/// A function that has nothing to do.
pub extern "system" fn done(_: u64) -> i32 {
    S_OK
}

/// Finishes a `QueryInterface`.
pub unsafe fn give(found: Option<u64>, target: *mut u64) -> i32 {
    unsafe { *target = found.unwrap_or(0) };
    if found.is_some() { S_OK } else { E_NOINTERFACE }
}

unsafe extern "system" fn query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let is_own = matches!(guid(id), UNKNOWN | FACTORY);
        give(is_own.then_some(this), target)
    }
}

unsafe extern "system" fn create(this: u64, outer: u64, id: *const u8, target: *mut u64) -> i32 {
    /// It cannot be part of another object.
    const NO_AGGREGATION: i32 = 0x8004_0110_u32 as i32;
    if outer != 0 {
        return NO_AGGREGATION;
    }
    // SAFETY: `this` is one of `FACTORIES`.
    unsafe { ((*(this as *const Factory)).create)(0, id, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const u8,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;
    if class.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let class = guid(class);
        match FACTORIES.iter().find(|factory| factory.class == class) {
            Some(factory) => query(&raw const *factory as u64, id, target),
            None => NOT_AVAILABLE,
        }
    }
}
