//! The font as an object (`IFont`), used by ActiveX controls and MFC programs. It has two
//! interfaces: its own and the one for asking for things by name (`IDispatch`).

use crate::object::guid;
use crate::variant::{self, VariantClear, kind};
use crate::{E_INVALIDARG, S_FALSE, S_OK, new_text, text};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering::*};

crate::lazy::lazy! { c"gdi32.dll":
    fn CreateFontIndirectW(description: *const Description) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn GetTextMetricsW(context: u64, target: *mut u8) -> i32;
}

crate::lazy::lazy! { c"user32.dll":
    fn GetDC(window: u64) -> u64;
    fn ReleaseDC(window: u64, context: u64) -> i32;
    fn GetDpiForSystem() -> u32;
}

/// `LOGFONTW`.
#[repr(C)]
pub struct Description {
    height: i32,
    width: i32,
    angles: [i32; 2],
    weight: i32,
    italic: u8,
    underline: u8,
    strikethrough: u8,
    charset: u8,
    others: [u8; 4],
    name: [u16; 32],
}

/// `FONTDESC`.
#[repr(C)]
pub struct Wanted {
    size: u32,
    name: *const u16,
    /// In ten-thousandths of a point.
    height: i64,
    weight: i16,
    charset: i16,
    italic: i32,
    underline: i32,
    strikethrough: i32,
}

#[derive(Clone)]
struct Look {
    name: Vec<u16>,
    height: i64,
    weight: i16,
    charset: i16,
    italic: bool,
    underline: bool,
    strikethrough: bool,
    /// How many screen pixels are how many hundredths of a millimeter.
    ratio: (i32, i32),
}

struct Data {
    look: Look,
    /// The current one, if it has already been requested, and those from before changing it: a
    /// program may still have them.
    made: Option<u64>,
    old: Vec<u64>,
}

#[repr(C)]
struct Font {
    own: *const Slot,
    named: *const Slot,
    references: AtomicU32,
    data: Lock<Data>,
}

impl Drop for Font {
    fn drop(&mut self) {
        let data = self.data.lock();
        for font in data.old.iter().chain(&data.made) {
            // SAFETY: this object made them.
            unsafe { DeleteObject(*font) };
        }
    }
}

const UNKNOWN: u128 = 0xC000_0000_0000_0046;
const DISPATCH: u128 = 0x00020400_0000_0000_C000_000000000046;
const FONT: u128 = 0xBEF6E002_A874_101A_8BBA_00AA00300CAB;
const NAMED_FONT: u128 = 0xBEF6E003_A874_101A_8BBA_00AA00300CAB;

type Slot = *const ();

#[repr(transparent)]
struct Slots<const N: usize>([Slot; N]);

// SAFETY: they are addresses of functions, which do not change.
unsafe impl<const N: usize> Sync for Slots<N> {}

static OWN: Slots<27> = Slots([
    query::<0> as Slot,
    add::<0> as Slot,
    release::<0> as Slot,
    get_name as Slot,
    put_name as Slot,
    get_size as Slot,
    put_size as Slot,
    get_flag::<BOLD> as Slot,
    put_flag::<BOLD> as Slot,
    get_flag::<ITALIC> as Slot,
    put_flag::<ITALIC> as Slot,
    get_flag::<UNDERLINE> as Slot,
    put_flag::<UNDERLINE> as Slot,
    get_flag::<STRIKETHROUGH> as Slot,
    put_flag::<STRIKETHROUGH> as Slot,
    get_short::<WEIGHT> as Slot,
    put_short::<WEIGHT> as Slot,
    get_short::<CHARSET> as Slot,
    put_short::<CHARSET> as Slot,
    get_font as Slot,
    clone as Slot,
    is_equal as Slot,
    set_ratio as Slot,
    metrics as Slot,
    is_current as Slot, // one more reference to the Windows font
    is_current as Slot, // and one less
    set_context as Slot,
]);

static NAMED: Slots<7> = Slots([
    query::<1> as Slot,
    add::<1> as Slot,
    release::<1> as Slot,
    type_count as Slot,
    type_information as Slot,
    names as Slot,
    invoke as Slot,
]);

const STEP: u64 = size_of::<u64>() as u64;

unsafe fn at<'a, const TABLE: u64>(this: u64) -> &'a Font {
    // SAFETY: the caller guarantees it.
    unsafe { &*((this - TABLE * STEP) as *const Font) }
}

unsafe extern "system" fn query<const TABLE: u64>(
    this: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let start = this - TABLE * STEP;
        *target = match guid(id) {
            UNKNOWN | FONT => start,
            DISPATCH | NAMED_FONT => start + STEP,
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        };
        add::<TABLE>(this);
    }
    S_OK
}

unsafe extern "system" fn add<const TABLE: u64>(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    let font = unsafe { at::<TABLE>(this) };
    font.references.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn release<const TABLE: u64>(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    let left = unsafe { at::<TABLE>(this) }.references.fetch_sub(1, AcqRel) - 1;
    if left == 0 {
        // SAFETY: it was the last reference.
        drop(unsafe { Box::from_raw((this - TABLE * STEP) as *mut Font) });
    }
    left
}

fn create(look: Look) -> u64 {
    let data = Data {
        look,
        made: None,
        old: Vec::new(),
    };
    Box::into_raw(Box::new(Font {
        own: OWN.0.as_ptr(),
        named: NAMED.0.as_ptr(),
        references: AtomicU32::new(1),
        data: Lock::new(data),
    })) as u64
}

impl Font {
    /// Changes something. The next time it is requested it will be another font.
    fn change(&self, change: impl FnOnce(&mut Look)) -> i32 {
        let mut data = self.data.lock();
        change(&mut data.look);
        let made = data.made.take();
        data.old.extend(made);
        S_OK
    }

    fn handle(&self) -> u64 {
        let mut data = self.data.lock();
        if let Some(made) = data.made {
            return made;
        }
        let look = &data.look;
        /// Hundredths of a millimeter in an inch, and font points.
        const INCH: i128 = 2540;
        const POINTS: i128 = 72;
        let (screen, paper) = (look.ratio.0 as i128, look.ratio.1.max(1) as i128);
        let height = look.height as i128 * INCH * screen;
        let by = POINTS * 10_000 * paper;
        let mut description = Description {
            height: -((height + by / 2) / by) as i32,
            width: 0,
            angles: [0; 2],
            weight: look.weight as i32,
            italic: look.italic as u8,
            underline: look.underline as u8,
            strikethrough: look.strikethrough as u8,
            charset: look.charset as u8,
            others: [0; 4],
            name: [0; 32],
        };
        for (slot, unit) in description.name[..31].iter_mut().zip(&look.name) {
            *slot = *unit;
        }
        // SAFETY: the description is valid.
        let font = unsafe { CreateFontIndirectW(&description) };
        data.made = Some(font);
        font
    }
}

const BOLD: u8 = 0;
const ITALIC: u8 = 1;
const UNDERLINE: u8 = 2;
const STRIKETHROUGH: u8 = 3;
const WEIGHT: u8 = 0;
const CHARSET: u8 = 1;
const NORMAL_WEIGHT: i16 = 400;
const BOLD_WEIGHT: i16 = 700;

impl Look {
    fn flag(&self, which: u8) -> bool {
        match which {
            // From semibold upwards.
            BOLD => self.weight > 550,
            ITALIC => self.italic,
            UNDERLINE => self.underline,
            _ => self.strikethrough,
        }
    }

    fn set_flag(&mut self, which: u8, value: bool) {
        match which {
            BOLD => self.weight = if value { BOLD_WEIGHT } else { NORMAL_WEIGHT },
            ITALIC => self.italic = value,
            UNDERLINE => self.underline = value,
            _ => self.strikethrough = value,
        }
    }

    fn short(&mut self, which: u8) -> &mut i16 {
        match which {
            WEIGHT => &mut self.weight,
            _ => &mut self.charset,
        }
    }
}

unsafe extern "system" fn get_name(this: u64, target: *mut *mut u16) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { crate::errors::put_text(target, new_text(&at::<0>(this).data.lock().look.name)) }
}

unsafe extern "system" fn put_name(this: u64, name: *const u16) -> i32 {
    if name.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { at::<0>(this).change(|look| look.name = text(name).to_vec()) }
}

unsafe extern "system" fn get_size(this: u64, target: *mut i64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = at::<0>(this).data.lock().look.height };
    S_OK
}

unsafe extern "system" fn put_size(this: u64, size: i64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { at::<0>(this).change(|look| look.height = size) }
}

unsafe extern "system" fn get_flag<const WHICH: u8>(this: u64, target: *mut i32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = at::<0>(this).data.lock().look.flag(WHICH) as i32 };
    S_OK
}

unsafe extern "system" fn put_flag<const WHICH: u8>(this: u64, value: i32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { at::<0>(this).change(|look| look.set_flag(WHICH, value != 0)) }
}

unsafe extern "system" fn get_short<const WHICH: u8>(this: u64, target: *mut i16) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = *at::<0>(this).data.lock().look.short(WHICH) };
    S_OK
}

unsafe extern "system" fn put_short<const WHICH: u8>(this: u64, value: i16) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { at::<0>(this).change(|look| *look.short(WHICH) = value) }
}

unsafe extern "system" fn get_font(this: u64, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = at::<0>(this).handle() };
    S_OK
}

unsafe extern "system" fn clone(this: u64, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let look = at::<0>(this).data.lock().look.clone();
        *target = create(look);
    }
    S_OK
}

/// Only the ones from here can be compared.
unsafe extern "system" fn is_equal(this: u64, other: u64) -> i32 {
    // SAFETY: the caller guarantees it: the other one is an object too.
    unsafe {
        if this == other {
            return S_OK;
        }
        if other == 0 || *(other as *const *const Slot) != OWN.0.as_ptr() {
            return S_FALSE;
        }
        let first = at::<0>(this).data.lock().look.clone();
        let second = at::<0>(other).data.lock().look.clone();
        let is_same = first.name == second.name
            && first.height == second.height
            && (first.weight, first.charset) == (second.weight, second.charset)
            && (ITALIC..=STRIKETHROUGH).all(|which| first.flag(which) == second.flag(which));
        if is_same { S_OK } else { S_FALSE }
    }
}

unsafe extern "system" fn set_ratio(this: u64, screen: i32, paper: i32) -> i32 {
    if screen <= 0 || paper <= 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { at::<0>(this).change(|look| look.ratio = (screen, paper)) }
}

unsafe extern "system" fn metrics(this: u64, target: *mut u8) -> i32 {
    const E_FAIL: i32 = 0x8000_4005_u32 as i32;
    // SAFETY: the caller guarantees it.
    unsafe {
        let font = at::<0>(this).handle();
        let context = GetDC(0);
        let before = SelectObject(context, font);
        let done = GetTextMetricsW(context, target);
        SelectObject(context, before);
        ReleaseDC(0, context);
        if done != 0 { S_OK } else { E_FAIL }
    }
}

/// Windows fonts last as long as the object, so there is nothing to count.
unsafe extern "system" fn is_current(this: u64, font: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    let data = unsafe { at::<0>(this) }.data.lock();
    match data.made == Some(font) || data.old.contains(&font) {
        true => S_OK,
        false => S_FALSE,
    }
}

extern "system" fn set_context(_: u64, _context: u64) -> i32 {
    S_OK
}

// --- By name ---

unsafe extern "system" fn type_count(_: u64, target: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = 1 };
    S_OK
}

unsafe extern "system" fn type_information(
    _: u64,
    which: u32,
    _language: u32,
    target: *mut u64,
) -> i32 {
    match which {
        // SAFETY: the caller guarantees it.
        0 => unsafe { crate::types::basic_type(NAMED_FONT, target) },
        _ => E_INVALIDARG,
    }
}

unsafe extern "system" fn names(
    _: u64,
    _id: *const u8,
    wanted: *const *const u16,
    count: u32,
    _language: u32,
    target: *mut i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { crate::types::basic_names(NAMED_FONT, wanted, count, target) }
}

/// `DISPPARAMS`.
#[repr(C)]
struct Parameters {
    values: *const [u64; 3],
    named: *const i32,
    count: u32,
    named_count: u32,
}

unsafe extern "system" fn invoke(
    this: u64,
    member: i32,
    _id: *const u8,
    _language: u32,
    how: u16,
    parameters: *const Parameters,
    result: *mut [u64; 3],
    _exception: u64,
    _wrong: u64,
) -> i32 {
    const GET: u16 = 2;
    const PUT: u16 = 4 | 8;
    const NOT_FOUND: i32 = 0x8002_0003_u32 as i32;
    const BAD_COUNT: i32 = 0x8002_000E_u32 as i32;
    let wanted = match member {
        0 => kind::BSTR,
        2 => kind::CY,
        3..=6 => kind::BOOL,
        7 | 8 => kind::I2,
        _ => return NOT_FOUND,
    };
    // The four yes-or-no properties, in the order used here.
    let flag = (member - 3) as u8;
    let short = (member - 7) as u8;
    // SAFETY: the caller guarantees it.
    unsafe {
        let font = at::<1>(this);
        if how & PUT != 0 {
            let Some(parameters) = parameters.as_ref().filter(|given| given.count == 1) else {
                return BAD_COUNT;
            };
            let mut value = match variant::convert(parameters.values.cast(), wanted, 0) {
                Ok(value) => value,
                Err(error) => return error,
            };
            let content = value[1];
            let done = font.change(|look| match member {
                0 => look.name = variant::text(content as *const u16).to_vec(),
                2 => look.height = content as i64,
                3..=6 => look.set_flag(flag, content as i16 != 0),
                _ => *look.short(short) = content as i16,
            });
            VariantClear((&raw mut value).cast());
            return done;
        }
        if how & GET == 0 || result.is_null() {
            return NOT_FOUND;
        }
        let mut data = font.data.lock();
        let content = match member {
            0 => match new_text(&data.look.name) {
                Ok(text) => text as u64,
                Err(error) => return error,
            },
            2 => data.look.height as u64,
            // True is -1.
            3..=6 => -(data.look.flag(flag) as i16) as u16 as u64,
            _ => *data.look.short(short) as u16 as u64,
        };
        result.write([wanted as u64, content, 0]);
    }
    S_OK
}

pub unsafe extern "system" fn OleCreateFontIndirect(
    wanted: *const Wanted,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(wanted) = wanted.as_ref().filter(|_| !target.is_null()) else {
            return E_INVALIDARG;
        };
        let font = create(Look {
            name: text(wanted.name).to_vec(),
            height: wanted.height,
            weight: wanted.weight,
            charset: wanted.charset,
            italic: wanted.italic != 0,
            underline: wanted.underline != 0,
            strikethrough: wanted.strikethrough != 0,
            ratio: (GetDpiForSystem() as i32, 2540),
        });
        let done = query::<0>(font, id, target);
        release::<0>(font);
        done
    }
}
