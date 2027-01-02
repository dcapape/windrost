//! The two functions of `d3d11.dll` that wrap a DXGI device or surface so that the APIs of the apps
//! of the store accept it (`Windows.Graphics.DirectX.Direct3D11`). DXVK does not have them, and the
//! loader looks for them here (`comun::libraries::ELSEWHERE`).

use crate::object::{Table, UNKNOWN, guid, method, release};
use crate::{E_INVALIDARG, S_OK};
use alloc::boxed::Box;
use core::sync::atomic::{AtomicU32, Ordering};

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;

const INSPECTABLE: u128 = 0xAF86E2E0_B12D_4C6A_9C5A_D7AA65101E90;
const CLOSABLE: u128 = 0x30D5A829_7FA4_4026_83BB_D75BAE4EA99E;
/// `IDirect3DDxgiInterfaceAccess`.
const ACCESS: u128 = 0xA9B3D012_3DF2_4EE3_B8D1_8695F457D3C1;
/// `IDirect3DDevice` and `IDirect3DSurface`.
const DEVICE: u128 = 0xA37624AB_8D5F_4650_9D3E_9EAE3D9BC670;
const SURFACE: u128 = 0x0BF4A146_13C1_4694_BEE3_7ABF15EAF586;
/// `IDXGIDevice`, `IDXGIDevice3` and `IDXGISurface`.
const DXGI_DEVICE: u128 = 0x54EC77FA_1377_44E6_8C32_88FD5F44C84C;
const DXGI_DEVICE_3: u128 = 0x6007896C_3244_4AFD_BF18_A6D3BEDA5023;
const DXGI_SURFACE: u128 = 0xCAFCB56C_6AC3_4889_BF47_9E23BBD260EC;

type Query = unsafe extern "system" fn(u64, *const Guid, *mut u64) -> i32;

/// `GUID`, as it is in memory.
#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const fn written(id: u128) -> Guid {
    let (first, second, third) = ((id >> 96) as u32, (id >> 80) as u16, (id >> 64) as u16);
    Guid(first, second, third, (id as u64).to_be_bytes())
}

/// An object with three interfaces: each one is the address of one of the first fields.
#[repr(C)]
struct Wrapper {
    main: *const (),
    closable: *const (),
    access: *const (),
    references: AtomicU32,
    /// `DEVICE` or `SURFACE`.
    kind: u128,
    /// The one from DXGI.
    inside: u64,
}

/// The three functions of `IUnknown` and the three of `IInspectable`, from the interface that is in
/// the field number `$field`.
macro_rules! common {
    ($field:literal) => {{
        unsafe extern "system" fn query(this: u64, id: *const u8, target: *mut u64) -> i32 {
            unsafe { Wrapper::query(this - $field * 8, id, target) }
        }
        unsafe extern "system" fn add(this: u64) -> u32 {
            unsafe { Wrapper::add(this - $field * 8) }
        }
        unsafe extern "system" fn drop(this: u64) -> u32 {
            unsafe { Wrapper::release(this - $field * 8) }
        }
        (query as *const (), add as *const (), drop as *const ())
    }};
}

const MAIN: (*const (), *const (), *const ()) = common!(0);
const CLOSE: (*const (), *const (), *const ()) = common!(1);
const INSIDE: (*const (), *const (), *const ()) = common!(2);

static DEVICE_TABLE: Table<7> = Table([
    MAIN.0,
    MAIN.1,
    MAIN.2,
    identifiers as *const (),
    name as *const (),
    trust as *const (),
    trim as *const (),
]);
static SURFACE_TABLE: Table<7> = Table([
    MAIN.0,
    MAIN.1,
    MAIN.2,
    identifiers as *const (),
    name as *const (),
    trust as *const (),
    description as *const (),
]);
static CLOSE_TABLE: Table<7> = Table([
    CLOSE.0,
    CLOSE.1,
    CLOSE.2,
    identifiers as *const (),
    name as *const (),
    trust as *const (),
    close as *const (),
]);
static ACCESS_TABLE: Table<4> = Table([INSIDE.0, INSIDE.1, INSIDE.2, interface as *const ()]);

impl Wrapper {
    unsafe fn at<'a>(this: u64) -> &'a Self {
        // SAFETY: the caller guarantees that it is one.
        unsafe { &*(this as *const Self) }
    }

    unsafe fn query(this: u64, id: *const u8, target: *mut u64) -> i32 {
        if target.is_null() || id.is_null() {
            return E_POINTER;
        }
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            let id = guid(id);
            let field = match id {
                UNKNOWN | INSPECTABLE => 0,
                CLOSABLE => 1,
                ACCESS => 2,
                id if id == Self::at(this).kind => 0,
                _ => {
                    *target = 0;
                    return E_NOINTERFACE;
                }
            };
            Self::add(this);
            *target = this + field * 8;
        }
        S_OK
    }

    unsafe fn add(this: u64) -> u32 {
        unsafe { Self::at(this) }
            .references
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }

    unsafe fn release(this: u64) -> u32 {
        // SAFETY: when nobody uses it, it comes from `wrap`.
        unsafe {
            let left = Self::at(this).references.fetch_sub(1, Ordering::AcqRel) - 1;
            if left == 0 {
                release(Box::from_raw(this as *mut Self).inside);
            }
            left
        }
    }
}

/// Nobody asks for the three of `IInspectable`, which are for the languages with objects.
unsafe extern "system" fn identifiers(_: u64, count: *mut u32, list: *mut u64) -> i32 {
    if count.is_null() || list.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        *count = 0;
        *list = 0;
    }
    S_OK
}

/// An empty name is a null one.
unsafe extern "system" fn name(_: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees the pointer.
    unsafe { *target = 0 };
    S_OK
}

/// `BaseTrust`.
unsafe extern "system" fn trust(_: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees the pointer.
    unsafe { *target = 0 };
    S_OK
}

/// Lets the device free what it can (`IDXGIDevice3::Trim`).
unsafe extern "system" fn trim(this: u64) -> i32 {
    /// After the 12 functions of `IDXGIDevice`, the 2 of the first version and the 3 of the second.
    const TRIM: usize = 17;
    // SAFETY: it is the main interface, which is the start of the object.
    unsafe {
        let inside = Wrapper::at(this).inside;
        let mut device = 0;
        if method::<Query>(inside, 0)(inside, &written(DXGI_DEVICE_3), &mut device) == S_OK {
            method::<unsafe extern "system" fn(u64)>(device, TRIM)(device);
            release(device);
        }
    }
    S_OK
}

/// `IDirect3DSurface::get_Description`.
unsafe extern "system" fn description(this: u64, target: *mut [u32; 5]) -> i32 {
    const GET_DESCRIPTION: usize = 8;
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: both structures are the same: width, height, format, samples and their quality.
    unsafe {
        let inside = Wrapper::at(this).inside;
        type Get = unsafe extern "system" fn(u64, *mut [u32; 5]) -> i32;
        method::<Get>(inside, GET_DESCRIPTION)(inside, target)
    }
}

/// What is inside belongs to whoever created it, and goes on.
extern "system" fn close(_: u64) -> i32 {
    S_OK
}

/// `IDirect3DDxgiInterfaceAccess::GetInterface`: what was wrapped.
unsafe extern "system" fn interface(this: u64, id: *const Guid, target: *mut u64) -> i32 {
    // SAFETY: the access is the third field, and the caller guarantees the pointers.
    unsafe {
        let inside = Wrapper::at(this - 2 * 8).inside;
        method::<Query>(inside, 0)(inside, id, target)
    }
}

/// `wanted` is the DXGI interface that has to be inside.
unsafe fn wrap(
    given: u64,
    wanted: u128,
    kind: u128,
    table: &'static Table<7>,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees the object and the pointer.
    unsafe {
        *target = 0;
        if given == 0 {
            return E_INVALIDARG;
        }
        let mut inside = 0;
        let status = method::<Query>(given, 0)(given, &written(wanted), &mut inside);
        if status < 0 {
            return status;
        }
        *target = Box::into_raw(Box::new(Wrapper {
            main: (&raw const *table).cast(),
            closable: (&raw const CLOSE_TABLE).cast(),
            access: (&raw const ACCESS_TABLE).cast(),
            references: AtomicU32::new(1),
            kind,
            inside,
        })) as u64;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDirect3D11DeviceFromDXGIDevice(
    device: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the object and the pointer.
    unsafe { wrap(device, DXGI_DEVICE, DEVICE, &DEVICE_TABLE, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDirect3D11SurfaceFromDXGISurface(
    surface: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the object and the pointer.
    unsafe { wrap(surface, DXGI_SURFACE, SURFACE, &SURFACE_TABLE, target) }
}
