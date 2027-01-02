//! The buttons of the taskbar (`ITaskbarList4`). The taskbar does not draw the progress, the icons
//! or the buttons that the programs put there, so everything is accepted and nothing is seen, as
//! when the user hides the taskbar. Many programs do not go on without the object.

use crate::class::{done, keep};
use crate::object::{Table, UNKNOWN, guid};
use crate::{E_INVALIDARG, S_OK};

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
/// `ITaskbarList` and the three that were added later.
const KNOWN: [u128; 4] = [
    0x56FDF342_FD6D_11D0_958A_006097C9A090,
    0x602D4995_B13A_429B_A66E_1935E44F4317,
    0xEA1AFB91_9E28_4B86_90E9_9E9F8A5EEFAF,
    0xC43DC798_95D1_4BEA_9030_BB99E2983A1A,
];

/// Lasts forever, and it does not keep anything.
struct Taskbar(&'static Table<21>);

static TASKBAR: Taskbar = Taskbar(&TABLE);

static TABLE: Table<21> = Table([
    query as *const (),
    keep as *const (),
    keep as *const (),
    done as *const (), // HrInit
    done as *const (), // AddTab
    done as *const (), // DeleteTab
    done as *const (), // ActivateTab
    done as *const (), // SetActiveAlt
    done as *const (), // MarkFullscreenWindow
    done as *const (), // SetProgressValue
    done as *const (), // SetProgressState
    done as *const (), // RegisterTab
    done as *const (), // UnregisterTab
    done as *const (), // SetTabOrder
    done as *const (), // SetTabActive
    done as *const (), // ThumbBarAddButtons
    done as *const (), // ThumbBarUpdateButtons
    done as *const (), // ThumbBarSetImageList
    done as *const (), // SetOverlayIcon
    done as *const (), // SetThumbnailTooltip
    done as *const (), // SetThumbnailClip
]);

pub unsafe extern "system" fn query(_: u64, id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let id = guid(id);
        if id != UNKNOWN && !KNOWN.contains(&id) {
            *target = 0;
            return E_NOINTERFACE;
        }
        *target = &raw const TASKBAR as u64;
    }
    S_OK
}
