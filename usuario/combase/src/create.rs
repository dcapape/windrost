//! Creating objects: those of the windrost DLLs, those that each program sets for itself, and those that
//! the programs install (see `installed.rs`).

use crate::object::{add_reference, guid, interface, method, release};
use crate::{CO_E_NOTINITIALIZED, E_INVALIDARG, Guid, REGDB_E_CLASSNOTREG, S_OK, state};
use alloc::vec::Vec;
use comun::user::Lock;
use core::ffi::{CStr, c_char};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `IID_IClassFactory`.
const FACTORY: u128 = interface(1);

/// Each class and the DLL that makes it, which is the same as in Windows except for gestures.
const CLASSES: [(u128, &CStr); 30] = [
    // The buttons of the taskbar.
    (0x56FDF344_FD6D_11D0_958A_006097C9A090, c"shell32.dll"),
    // Shortcuts.
    (0x00021401_0000_0000_C000_000000000046, c"shell32.dll"),
    // The image of what is being dragged.
    (0x4657278A_411B_11D2_839A_00C04FD918D0, c"shell32.dll"),
    // Copying, moving and deleting files.
    (0x3AD05575_8857_4850_9277_11B85BDB8E09, c"shell32.dll"),
    // The gestures of a touchpad.
    (0x54E211B6_3650_4F75_8334_FA359598E1C5, c"shell32.dll"),
    // The "Open with" dialog.
    (0xE44E9428_BDBC_4987_A099_40DC8FD255E7, c"shell32.dll"),
    // The explorer that is embedded in a window.
    (0x71F96385_DDD6_48D3_A0C1_AE06E8B055FB, c"shell32.dll"),
    // The sound devices.
    (0xBCDE0395_E52F_467C_8E3D_C4579291692E, c"mmdevapi.dll"),
    // The decoders of Media Foundation: H.264, H.265, VP8 and VP9, AAC and MP3.
    (0x62CE7E72_4C71_4D20_B15D_452831A87D9D, c"mfplat.dll"),
    (0x420A51A3_D605_430C_B4FC_45274FA6C562, c"mfplat.dll"),
    (0xE3AAF548_C9A4_4C6E_234D_5ADA374B0000, c"mfplat.dll"),
    (0x32D186A7_218F_4C75_8876_DD77273A8999, c"mfplat.dll"),
    (0xBBEEA841_0A63_4F52_A7AB_A9B3A84ED38A, c"mfplat.dll"),
    // The ones that change the sound, the colors and the size.
    (0xF447B69E_1884_4A7E_8055_346F74D6EDB3, c"mfplat.dll"),
    (0x98230571_0087_4204_B020_3282538E57D3, c"mfplat.dll"),
    (0x88753B26_5B24_49BD_B2E7_0C445C78C982, c"mfplat.dll"),
    // What opens files, the readers and the player of the browsers.
    (0x90EAB60F_E43A_4188_BCC4_E47FDF04868C, c"mfplat.dll"),
    (0x48E2ED0F_98C2_4A37_BED5_166312DDD83F, c"mfplat.dll"),
    (0xB44392DA_499B_446B_A4CB_005FEAD0E6D5, c"mfplat.dll"),
    // DirectSound, the old one and that of version 8.
    (0x47D4D946_62E8_11CF_93BC_444553540000, c"dsound.dll"),
    (0x3901CC3F_84B5_4FA4_BA35_AA8172B8A09B, c"dsound.dll"),
    // XAudio2 2.7, the one for debugging and its two effects.
    (0x5A508685_A254_4FBA_9B82_9A24B00306AF, c"xaudio2_9.dll"),
    (0xDB05EA35_0329_4D4B_A53A_6DEAD03D3852, c"xaudio2_9.dll"),
    (0xCAC1105F_619B_4D04_831A_44E1CBF12D57, c"xaudio2_9.dll"),
    (0x6A93130E_1D53_41D1_A9CF_E758800BB179, c"xaudio2_9.dll"),
    // The scheduled tasks.
    (0x0F87369F_A4E5_4CFC_BD3E_73E6154572DD, c"taskschd.dll"),
    // And as they were before Windows Vista.
    (0x148BD52A_A2AB_11CE_B11F_00AA00530503, c"mstask.dll"),
    (0x148BD520_A2AB_11CE_B11F_00AA00530503, c"mstask.dll"),
    // The open and save dialogs.
    (0xDC1C5A9C_E88A_4DDE_A5A1_60F82A20AEF7, c"comdlg32.dll"),
    (0xC0B4E2F3_BA21_4773_8DBA_335EC946EB8B, c"comdlg32.dll"),
];

/// The names that some of them have, which are what scripts use.
pub const NAMES: [(&str, u128); 2] = [
    ("Schedule.Service", 0x0F87369F_A4E5_4CFC_BD3E_73E6154572DD),
    ("Schedule.Service.1", 0x0F87369F_A4E5_4CFC_BD3E_73E6154572DD),
];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: u64, name: *const c_char) -> u64;
    fn LoadLibraryA(name: *const c_char) -> u64;
}

/// Those that this program has set: which one, its factory and the number used to remove it.
static REGISTERED: Lock<Vec<(u128, u64, u32)>> = Lock::new(Vec::new());

/// Sets a class of the program, for itself: others cannot ask it for that class.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoRegisterClassObject(
    class: *const Guid,
    factory: u64,
    _context: u32,
    _flags: u32,
    cookie: *mut u32,
) -> i32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if class.is_null() || factory == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    if state() == 0 {
        return CO_E_NOTINITIALIZED;
    }
    let number = NEXT.fetch_add(1, Relaxed);
    // SAFETY: the caller guarantees it.
    unsafe {
        add_reference(factory);
        REGISTERED
            .lock()
            .push((guid(class.cast()), factory, number));
        *cookie = number;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoRevokeClassObject(cookie: u32) -> i32 {
    let mut classes = REGISTERED.lock();
    let Some(at) = classes.iter().position(|class| class.2 == cookie) else {
        return E_INVALIDARG;
    };
    let (_, factory, _) = classes.remove(at);
    // It may call the program.
    drop(classes);
    // SAFETY: it is the reference that was stored.
    unsafe { release(factory) };
    S_OK
}

/// The factory of a class set by the program, with one more reference.
fn own_factory(wanted: u128) -> Option<u64> {
    let classes = REGISTERED.lock();
    let factory = classes.iter().find(|class| class.0 == wanted)?.1;
    // SAFETY: it is still set, so it is alive.
    unsafe { add_reference(factory) };
    Some(factory)
}

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
type GetClass = unsafe extern "system" fn(*const Guid, *const Guid, *mut u64) -> i32;
type Create = unsafe extern "system" fn(u64, u64, *const Guid, *mut u64) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetClassObject(
    class: *const Guid,
    context: u32,
    _server: u64,
    id: *const Guid,
    object: *mut u64,
) -> i32 {
    if object.is_null() || class.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    const IN_PROCESS: u32 = 1;
    // SAFETY: the caller guarantees it, and `DllGetClassObject` always has that form.
    unsafe {
        *object = 0;
        if state() == 0 {
            return CO_E_NOTINITIALIZED;
        }
        let wanted = guid(class.cast());
        if let Some(factory) = own_factory(wanted) {
            let status = method::<Query>(factory, 0)(factory, id.cast(), object);
            release(factory);
            return status;
        }
        let Some((_, library)) = CLASSES.iter().find(|(known, _)| *known == wanted) else {
            if context & IN_PROCESS == 0 {
                return REGDB_E_CLASSNOTREG;
            }
            return match crate::installed::server(wanted) {
                Ok(get) => core::mem::transmute::<u64, GetClass>(get)(class, id, object),
                Err(status) => status,
            };
        };
        let library = LoadLibraryA(library.as_ptr());
        let get = GetProcAddress(library, c"DllGetClassObject".as_ptr());
        if get == 0 {
            return REGDB_E_CLASSNOTREG;
        }
        core::mem::transmute::<u64, GetClass>(get)(class, id, object)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateInstance(
    class: *const Guid,
    outer: u64,
    context: u32,
    id: *const Guid,
    object: *mut u64,
) -> i32 {
    if object.is_null() {
        return E_INVALIDARG;
    }
    let factory_id = Guid {
        first: (FACTORY >> 96) as u32,
        second: 0,
        third: 0,
        rest: (FACTORY as u64).to_be_bytes(),
    };
    // SAFETY: the caller guarantees it; the factory lives until it is released.
    unsafe {
        *object = 0;
        let mut factory = 0;
        let status = CoGetClassObject(class, context, 0, &factory_id, &mut factory);
        if status != 0 {
            return status;
        }
        let status = method::<Create>(factory, 3)(factory, outer, id, object);
        release(factory);
        status
    }
}
