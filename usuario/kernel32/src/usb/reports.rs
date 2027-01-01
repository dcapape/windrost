//! What the reports of an HID device say: `HidP_…`. They do not speak to the device: they only need
//! its description, which is what the kernel gives (`comun::usb::hid::DESCRIPTOR`).

use alloc::vec::Vec;
use comun::usb::hid::MARK;
use usb::hid::{self, Device, Field, Kind};

mod status {
    pub const SUCCESS: i32 = 0x0011_0000;
    /// Its value says that it has none.
    pub const NULL: i32 = 0x8011_0001_u32 as i32;
    pub const INVALID_DESCRIPTION: i32 = 0xC011_0001_u32 as i32;
    pub const INVALID_TYPE: i32 = 0xC011_0002_u32 as i32;
    pub const INVALID_LENGTH: i32 = 0xC011_0003_u32 as i32;
    pub const USAGE_NOT_FOUND: i32 = 0xC011_0004_u32 as i32;
    pub const OUT_OF_RANGE: i32 = 0xC011_0005_u32 as i32;
    pub const BAD_LIMITS: i32 = 0xC011_0006_u32 as i32;
    pub const BUFFER_TOO_SMALL: i32 = 0xC011_0007_u32 as i32;
    pub const OTHER_REPORT: i32 = 0xC011_000A_u32 as i32;
    pub const NOT_VALUE_ARRAY: i32 = 0xC011_000B_u32 as i32;
    pub const IS_VALUE_ARRAY: i32 = 0xC011_000C_u32 as i32;
    pub const INDEX_NOT_FOUND: i32 = 0xC011_000D_u32 as i32;
    pub const BUTTON_NOT_PRESSED: i32 = 0xC011_000F_u32 as i32;
    pub const NO_SUCH_REPORT: i32 = 0xC011_0010_u32 as i32;
    pub const NOT_IMPLEMENTED: i32 = 0xC011_0020_u32 as i32;
}

type Result<T = ()> = core::result::Result<T, i32>;

fn finish(result: Result) -> i32 {
    match result {
        Ok(()) => status::SUCCESS,
        Err(error) => error,
    }
}

/// Reads what `HidD_GetPreparsedData` gave.
unsafe fn open(data: *const u8) -> Result<Device> {
    const WRONG: i32 = status::INVALID_DESCRIPTION;
    const HEAD: usize = MARK.len() + 8;
    if data.is_null() {
        return Err(WRONG);
    }
    // SAFETY: the caller gives a whole one, which starts with how much it takes up.
    let (collection, descriptor) = unsafe {
        let head = data.cast::<[u8; HEAD]>().read();
        if head[..MARK.len()] != MARK {
            return Err(WRONG);
        }
        let number = |at: usize| {
            let bytes = [head[at], head[at + 1], head[at + 2], head[at + 3]];
            u32::from_le_bytes(bytes) as usize
        };
        let size = number(MARK.len() + 4);
        let descriptor = core::slice::from_raw_parts(data.add(HEAD), size);
        (number(MARK.len()), descriptor)
    };
    let mut all = hid::parse(descriptor).ok_or(WRONG)?;
    if collection >= all.len() {
        return Err(WRONG);
    }
    Ok(all.swap_remove(collection))
}

fn kind_of(kind: i32) -> Result<Kind> {
    let found = Kind::ALL.get(usize::try_from(kind).unwrap_or(usize::MAX));
    found.copied().ok_or(status::INVALID_TYPE)
}

/// Those of a kind, with the number that each one has among all of the data.
fn numbered(device: &Device, kind: Kind) -> impl Iterator<Item = (&Field, u16)> {
    device.used(kind).scan(0, |next: &mut u16, field| {
        let first = *next;
        *next += count_of(field);
        Some((field, first))
    })
}

/// How many different things it says.
fn count_of(field: &Field) -> u16 {
    field.usages.last - field.usages.first + 1
}

/// What programs ask for: `None` for anything.
#[derive(Clone, Copy)]
struct Wanted {
    page: Option<u16>,
    collection: u16,
    usage: Option<u16>,
}

impl Wanted {
    fn has(&self, field: &Field) -> bool {
        self.page.is_none_or(|page| page == field.page)
            && (self.collection == 0 || self.collection == field.collection)
            && self.usage.is_none_or(|usage| field.has(usage))
    }
}

fn some(value: u16) -> Option<u16> {
    (value != 0).then_some(value)
}

// --- What there is ---

/// `HIDP_CAPS`.
#[repr(C)]
pub struct Caps {
    usage: u16,
    page: u16,
    lengths: [u16; 3],
    reserved: [u16; 17],
    collections: u16,
    /// Of each kind, how many of buttons and of values there are, and of data.
    counts: [[u16; 3]; 3],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetCaps(data: *const u8, target: *mut Caps) -> i32 {
    let read = || {
        let device = unsafe { open(data) }?;
        let first = device.collections.first();
        let first = first.ok_or(status::INVALID_DESCRIPTION)?;
        let caps = Caps {
            usage: first.usage,
            page: first.page,
            lengths: Kind::ALL.map(|kind| device.length(kind) as u16),
            reserved: [0; 17],
            collections: device.collections.len() as u16,
            counts: Kind::ALL.map(|kind| {
                let buttons = device.used(kind).filter(|one| one.is_button()).count();
                let all = device.used(kind).count();
                let data: u16 = device.used(kind).map(count_of).sum();
                [buttons as u16, (all - buttons) as u16, data]
            }),
        };
        // SAFETY: the caller guarantees it.
        unsafe { target.write(caps) };
        Ok(())
    };
    finish(read())
}

/// What `HIDP_BUTTON_CAPS` and `HIDP_VALUE_CAPS` start with.
#[repr(C)]
#[derive(Clone, Copy)]
struct Head {
    page: u16,
    report: u8,
    is_alias: u8,
    flags: u16,
    collection: u16,
    collection_usage: u16,
    collection_page: u16,
    is_range: u8,
    is_string_range: u8,
    is_designator_range: u8,
    is_absolute: u8,
}

/// What they end with: usages, texts, designators and data, from one to another. Without a range, the
/// second one of each is reserved.
type Tail = [[u16; 2]; 4];

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ButtonCaps {
    head: Head,
    count: u16,
    reserved: [u16; 19],
    tail: Tail,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ValueCaps {
    head: Head,
    has_null: u8,
    reserved: u8,
    size: u16,
    count: u16,
    others: [u16; 5],
    exponent: u32,
    unit: u32,
    logical: [i32; 2],
    physical: [i32; 2],
    tail: Tail,
}

const _: () = assert!(size_of::<Caps>() == 64 && size_of::<ButtonCaps>() == 72);
const _: () = assert!(size_of::<ValueCaps>() == 72);

fn head_and_tail(device: &Device, field: &Field, first: u16) -> (Head, Tail) {
    let own = device.collections[usize::from(field.collection)];
    let head = Head {
        page: field.page,
        report: field.report,
        is_alias: 0,
        flags: field.flags,
        collection: field.collection,
        collection_usage: own.usage,
        collection_page: own.page,
        is_range: field.usages.is_range().into(),
        is_string_range: field.strings.is_range().into(),
        is_designator_range: field.designators.is_range().into(),
        is_absolute: field.is_absolute().into(),
    };
    let ranges = [field.usages, field.strings, field.designators];
    let [usages, strings, designators] = ranges.map(|one| [one.first, one.last]);
    let data = [first, first + (count_of(field) - 1)];
    (head, [usages, strings, designators, data])
}

fn button_caps(device: &Device, field: &Field, first: u16) -> ButtonCaps {
    let (head, tail) = head_and_tail(device, field, first);
    ButtonCaps {
        head,
        count: if field.is_variable() { 1 } else { field.count },
        reserved: [0; 19],
        tail,
    }
}

fn value_caps(device: &Device, field: &Field, first: u16) -> ValueCaps {
    let (head, tail) = head_and_tail(device, field, first);
    ValueCaps {
        head,
        has_null: field.has_null().into(),
        reserved: 0,
        size: field.size,
        count: if field.usages.is_range() {
            1
        } else {
            field.count
        },
        others: [0; 5],
        exponent: field.exponent,
        unit: field.unit,
        logical: field.logical.into(),
        physical: field.physical.into(),
        tail,
    }
}

/// Those that are wanted. `count` comes with the room that there is, and goes with those that it
/// gives, or with those that there are if they do not fit.
unsafe fn give_caps<T>(
    kind: i32,
    wanted: Wanted,
    are_buttons: bool,
    make: impl Fn(&Device, &Field, u16) -> T,
    (target, count): (*mut T, *mut u16),
    data: *const u8,
) -> Result {
    let device = unsafe { open(data) }?;
    let all = numbered(&device, kind_of(kind)?);
    let all = all.filter(|(one, _)| one.is_button() == are_buttons && wanted.has(one));
    let all: Vec<T> = all.map(|(one, first)| make(&device, one, first)).collect();
    if all.is_empty() {
        return Err(status::USAGE_NOT_FOUND);
    }
    // SAFETY: the caller says how many fit.
    unsafe {
        let room = core::mem::replace(&mut *count, all.len() as u16);
        let fits = all.len().min(room.into());
        target.copy_from_nonoverlapping(all.as_ptr(), fits);
        match fits < all.len() {
            true => Err(status::BUFFER_TOO_SMALL),
            false => Ok(()),
        }
    }
}

/// Those with everything, and those that choose.
macro_rules! caps {
    ($($all:ident $some:ident: $target:ty, $are_buttons:expr, $make:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $all(
            kind: i32,
            target: *mut $target,
            count: *mut u16,
            data: *const u8,
        ) -> i32 {
            unsafe { $some(kind, 0, 0, 0, target, count, data) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $some(
            kind: i32,
            page: u16,
            collection: u16,
            usage: u16,
            target: *mut $target,
            count: *mut u16,
            data: *const u8,
        ) -> i32 {
            let wanted = Wanted { page: some(page), collection, usage: some(usage) };
            let target = (target, count);
            finish(unsafe { give_caps(kind, wanted, $are_buttons, $make, target, data) })
        }
    )* };
}

caps! {
    HidP_GetButtonCaps HidP_GetSpecificButtonCaps: ButtonCaps, true, button_caps;
    HidP_GetValueCaps HidP_GetSpecificValueCaps: ValueCaps, false, value_caps;
}

/// `HIDP_LINK_COLLECTION_NODE`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Node {
    usage: u16,
    page: u16,
    parent: u16,
    children: u16,
    next: u16,
    first: u16,
    kind: u32,
    context: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetLinkCollectionNodes(
    target: *mut Node,
    count: *mut u32,
    data: *const u8,
) -> i32 {
    let read = || {
        let device = unsafe { open(data) }?;
        let mut nodes: Vec<Node> = Vec::new();
        for (at, one) in (0u16..).zip(&device.collections) {
            nodes.push(Node {
                usage: one.usage,
                page: one.page,
                parent: one.parent,
                children: 0,
                next: 0,
                first: 0,
                kind: one.kind.into(),
                context: 0,
            });
            if at > 0 {
                // As in Windows, the last one goes first.
                let parent = &mut nodes[usize::from(one.parent)];
                parent.children += 1;
                let next = core::mem::replace(&mut parent.first, at);
                nodes[usize::from(at)].next = next;
            }
        }
        // SAFETY: the caller says how many fit.
        unsafe {
            let room = core::mem::replace(&mut *count, nodes.len() as u32) as usize;
            if room < nodes.len() {
                return Err(status::BUFFER_TOO_SMALL);
            }
            target.copy_from_nonoverlapping(nodes.as_ptr(), nodes.len());
        }
        Ok(())
    };
    finish(read())
}

// --- A report ---

/// A report of a kind, with its number at the start.
struct Report<'a> {
    device: Device,
    kind: Kind,
    data: &'a mut [u8],
}

impl Report<'_> {
    unsafe fn open(kind: i32, data: *const u8, report: *mut u8, size: u32) -> Result<Self> {
        let device = unsafe { open(data) }?;
        let kind = kind_of(kind)?;
        if size == 0 || size as usize != device.length(kind) {
            return Err(status::INVALID_LENGTH);
        }
        // SAFETY: the caller gives it with that size.
        let data = unsafe { core::slice::from_raw_parts_mut(report, size as usize) };
        Ok(Self { device, kind, data })
    }

    /// Those that are wanted and are in this report. If they are only in another one, it says so.
    fn find(&self, wanted: Wanted, are_buttons: bool) -> Result<Vec<(Field, u16)>> {
        let all = numbered(&self.device, self.kind);
        let mut all: Vec<(Field, u16)> = all
            .filter(|(one, _)| one.is_button() == are_buttons && wanted.has(one))
            .map(|(one, first)| (one.clone(), first))
            .collect();
        if all.is_empty() {
            return Err(status::USAGE_NOT_FOUND);
        }
        all.retain(|(one, _)| one.report == self.data[0]);
        match all.is_empty() {
            true => Err(status::OTHER_REPORT),
            false => Ok(all),
        }
    }

    /// The same, to write: an empty report takes the number that it needs.
    fn find_to_write(&mut self, wanted: Wanted, are_buttons: bool) -> Result<Vec<(Field, u16)>> {
        if self.data[0] == 0 {
            let mut all = self.device.used(self.kind);
            let first = all.find(|one| one.is_button() == are_buttons && wanted.has(one));
            self.data[0] = first.map_or(0, |one| one.report);
        }
        self.find(wanted, are_buttons)
    }

    fn read(&self, field: &Field, at: u16) -> Result<u32> {
        let bit = field.bit + usize::from(at) * usize::from(field.size);
        let value = hid::read(&self.data[1..], bit, field.size.into());
        value.ok_or(status::INVALID_LENGTH)
    }

    fn write(&mut self, field: &Field, at: u16, value: u32) -> Result {
        let bit = field.bit + usize::from(at) * usize::from(field.size);
        let done = hid::write(&mut self.data[1..], bit, field.size.into(), value);
        done.ok_or(status::INVALID_LENGTH)
    }

    /// The value with which an array says each usage of this field.
    fn first_value(&self, field: &Field) -> i64 {
        let before = self.device.used(self.kind).take_while(|one| *one != field);
        let same = before.filter(|one| {
            (one.report, one.bit, one.is_variable()) == (field.report, field.bit, false)
        });
        let before: i64 = same.map(|one| i64::from(count_of(one))).sum();
        i64::from(field.logical.0) + before
    }

    /// The buttons of a field that are pressed, from its first one.
    fn pressed(&self, field: &Field) -> Result<Vec<u16>> {
        let mut found = Vec::new();
        for at in 0..field.count {
            let value = self.read(field, at)?;
            if field.is_variable() {
                if value != 0 {
                    found.push(at.min(count_of(field) - 1));
                }
                continue;
            }
            let value = i64::from(hid::signed(value, field.size, field.logical));
            let own = value - self.first_value(field);
            let is_own = (0..i64::from(count_of(field))).contains(&own);
            // An array of keys says zero when there is none.
            if is_own && field.usages.first + own as u16 != 0 && !found.contains(&(own as u16)) {
                found.push(own as u16);
            }
        }
        Ok(found)
    }

    fn press(&mut self, field: &Field, own: u16, is_pressed: bool) -> Result {
        if field.is_variable() {
            let is_on = self.read(field, own)? != 0;
            if !is_pressed && !is_on {
                return Err(status::BUTTON_NOT_PRESSED);
            }
            return self.write(field, own, is_pressed.into());
        }
        let value = (self.first_value(field) + i64::from(own)) as u32;
        let mask = u32::MAX >> (32 - u32::from(field.size.clamp(1, 32)));
        // The one that has it, or the first empty one.
        let mut places = [None; 2];
        for at in 0..field.count {
            let found = self.read(field, at)?;
            if found == value & mask {
                places[0] = places[0].or(Some(at));
            } else if found == 0 {
                places[1] = places[1].or(Some(at));
            }
        }
        match (places, is_pressed) {
            ([Some(_), _], true) => Ok(()),
            ([None, Some(at)], true) => self.write(field, at, value & mask),
            ([None, None], true) => Err(status::BUFFER_TOO_SMALL),
            ([Some(at), _], false) => self.write(field, at, 0),
            ([None, _], false) => Err(status::BUTTON_NOT_PRESSED),
        }
    }
}

/// `USAGE_AND_PAGE`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Usage {
    usage: u16,
    page: u16,
}

/// The buttons that are pressed.
unsafe fn give_usages<T: Copy>(
    report: Result<Report>,
    wanted: Wanted,
    make: impl Fn(Usage) -> T,
    target: *mut T,
    count: *mut u32,
) -> Result {
    let report = report?;
    let mut all = Vec::new();
    for (field, _) in report.find(wanted, true)? {
        let own = report.pressed(&field)?.into_iter().map(|own| Usage {
            usage: field.usages.first + own,
            page: field.page,
        });
        all.extend(own.map(&make));
    }
    // SAFETY: the caller says how many fit.
    unsafe {
        let room = core::mem::replace(&mut *count, all.len() as u32) as usize;
        if room < all.len() {
            return Err(status::BUFFER_TOO_SMALL);
        }
        if !all.is_empty() {
            target.copy_from_nonoverlapping(all.as_ptr(), all.len());
        }
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetUsages(
    kind: i32,
    page: u16,
    collection: u16,
    target: *mut u16,
    count: *mut u32,
    data: *const u8,
    report: *mut u8,
    size: u32,
) -> i32 {
    let wanted = Wanted {
        page: Some(page),
        collection,
        usage: None,
    };
    finish(unsafe {
        let report = Report::open(kind, data, report, size);
        give_usages(report, wanted, |one| one.usage, target, count)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetUsagesEx(
    kind: i32,
    collection: u16,
    target: *mut Usage,
    count: *mut u32,
    data: *const u8,
    report: *mut u8,
    size: u32,
) -> i32 {
    let wanted = Wanted {
        page: None,
        collection,
        usage: None,
    };
    finish(unsafe {
        let report = Report::open(kind, data, report, size);
        give_usages(report, wanted, |one| one, target, count)
    })
}

/// `count` ends up being that of the first one that could not be done.
unsafe fn press_all(
    report: Result<Report>,
    (page, collection): (u16, u16),
    (usages, count): (*const u16, *mut u32),
    is_pressed: bool,
) -> Result {
    let mut report = report?;
    let total = unsafe { *count };
    for at in 0..total {
        unsafe { *count = at };
        let usage = unsafe { *usages.add(at as usize) };
        let wanted = Wanted {
            page: Some(page),
            collection,
            usage: Some(usage),
        };
        let fields = report.find_to_write(wanted, true)?;
        let (field, _) = &fields[0];
        report.press(field, usage - field.usages.first, is_pressed)?;
    }
    unsafe { *count = total };
    Ok(())
}

macro_rules! presses {
    ($($name:ident: $is_pressed:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            kind: i32,
            page: u16,
            collection: u16,
            usages: *const u16,
            count: *mut u32,
            data: *const u8,
            report: *mut u8,
            size: u32,
        ) -> i32 {
            finish(unsafe {
                let report = Report::open(kind, data, report, size);
                press_all(report, (page, collection), (usages, count), $is_pressed)
            })
        }
    )* };
}

presses! {
    HidP_SetUsages: true;
    HidP_UnsetUsages: false;
}

/// The value of a usage. `is_array` if it is asked for whole.
fn value_field(fields: Vec<(Field, u16)>, usage: u16, is_array: bool) -> Result<(Field, u16)> {
    let (field, _) = fields.into_iter().next().ok_or(status::USAGE_NOT_FOUND)?;
    let is_whole = !field.usages.is_range() && field.count > 1;
    match (is_whole, is_array) {
        (true, false) => Err(status::IS_VALUE_ARRAY),
        (false, true) => Err(status::NOT_VALUE_ARRAY),
        _ => {
            let at = usage - field.usages.first;
            Ok((field, at))
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetUsageValue(
    kind: i32,
    page: u16,
    collection: u16,
    usage: u16,
    value: *mut u32,
    data: *const u8,
    report: *mut u8,
    size: u32,
) -> i32 {
    let wanted = Wanted {
        page: Some(page),
        collection,
        usage: Some(usage),
    };
    let read = || {
        let report = unsafe { Report::open(kind, data, report, size) }?;
        let (field, at) = value_field(report.find(wanted, false)?, usage, false)?;
        // SAFETY: the caller guarantees it.
        unsafe { *value = report.read(&field, at)? };
        Ok(())
    };
    finish(read())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_SetUsageValue(
    kind: i32,
    page: u16,
    collection: u16,
    usage: u16,
    value: u32,
    data: *const u8,
    report: *mut u8,
    size: u32,
) -> i32 {
    let wanted = Wanted {
        page: Some(page),
        collection,
        usage: Some(usage),
    };
    let write = || {
        let mut report = unsafe { Report::open(kind, data, report, size) }?;
        let (field, at) = value_field(report.find_to_write(wanted, false)?, usage, false)?;
        report.write(&field, at, value)
    };
    finish(write())
}

/// The limits of the value and those of what it measures.
fn limits(field: &Field) -> Result<[(i64, i64); 2]> {
    let wide = |(low, high): (i32, i32)| (i64::from(low), i64::from(high));
    let logical = wide(field.logical);
    let physical = match field.physical {
        (0, 0) => logical,
        own => wide(own),
    };
    match logical.0 < logical.1 && physical.0 < physical.1 {
        true => Ok([logical, physical]),
        false => Err(status::BAD_LIMITS),
    }
}

fn scale(value: i64, from: (i64, i64), to: (i64, i64)) -> i64 {
    to.0 + (value - from.0) * (to.1 - to.0) / (from.1 - from.0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetScaledUsageValue(
    kind: i32,
    page: u16,
    collection: u16,
    usage: u16,
    value: *mut i32,
    data: *const u8,
    report: *mut u8,
    size: u32,
) -> i32 {
    let wanted = Wanted {
        page: Some(page),
        collection,
        usage: Some(usage),
    };
    let read = || {
        let report = unsafe { Report::open(kind, data, report, size) }?;
        let (field, at) = value_field(report.find(wanted, false)?, usage, false)?;
        let [logical, physical] = limits(&field)?;
        let own = hid::signed(report.read(&field, at)?, field.size, field.logical);
        let is_right = (logical.0..=logical.1).contains(&own.into());
        // SAFETY: the caller guarantees it.
        unsafe {
            *value = match is_right {
                true => scale(own.into(), logical, physical) as i32,
                false => 0,
            };
        }
        match is_right {
            true => Ok(()),
            false if field.has_null() => Err(status::NULL),
            false => Err(status::OUT_OF_RANGE),
        }
    };
    finish(read())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_SetScaledUsageValue(
    kind: i32,
    page: u16,
    collection: u16,
    usage: u16,
    value: i32,
    data: *const u8,
    report: *mut u8,
    size: u32,
) -> i32 {
    let wanted = Wanted {
        page: Some(page),
        collection,
        usage: Some(usage),
    };
    let write = || {
        let mut report = unsafe { Report::open(kind, data, report, size) }?;
        let (field, at) = value_field(report.find_to_write(wanted, false)?, usage, false)?;
        let [logical, physical] = limits(&field)?;
        if !(physical.0..=physical.1).contains(&value.into()) {
            return Err(status::OUT_OF_RANGE);
        }
        report.write(&field, at, scale(value.into(), physical, logical) as u32)
    };
    finish(write())
}

/// Copies bits from one place to another.
fn copy_bits(from: (&[u8], usize), to: (&mut [u8], usize), count: usize) -> Result {
    for at in 0..count {
        let bit = hid::read(from.0, from.1 + at, 1).ok_or(status::BUFFER_TOO_SMALL)?;
        hid::write(to.0, to.1 + at, 1, bit).ok_or(status::BUFFER_TOO_SMALL)?;
    }
    Ok(())
}

macro_rules! arrays {
    ($($name:ident: $is_write:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            kind: i32,
            page: u16,
            collection: u16,
            usage: u16,
            values: *mut u8,
            values_size: u16,
            data: *const u8,
            report: *mut u8,
            size: u32,
        ) -> i32 {
            let wanted = Wanted { page: Some(page), collection, usage: Some(usage) };
            let act = || {
                let mut report = unsafe { Report::open(kind, data, report, size) }?;
                let fields = match $is_write {
                    true => report.find_to_write(wanted, false)?,
                    false => report.find(wanted, false)?,
                };
                let (field, _) = value_field(fields, usage, true)?;
                // SAFETY: the caller gives it with that size.
                let values = unsafe {
                    core::slice::from_raw_parts_mut(values, values_size.into())
                };
                let bits = usize::from(field.size) * usize::from(field.count);
                if values.len() * 8 < bits {
                    return Err(status::BUFFER_TOO_SMALL);
                }
                let own = &mut report.data[1..];
                match $is_write {
                    true => copy_bits((values, 0), (own, field.bit), bits),
                    false => copy_bits((own, field.bit), (values, 0), bits),
                }
            };
            finish(act())
        }
    )* };
}

arrays! {
    HidP_GetUsageValueArray: false;
    HidP_SetUsageValueArray: true;
}

/// `HIDP_DATA`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Data {
    index: u16,
    reserved: u16,
    /// Of a button, only whether it is pressed.
    value: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_GetData(
    kind: i32,
    target: *mut Data,
    count: *mut u32,
    data: *const u8,
    report: *mut u8,
    size: u32,
) -> i32 {
    let read = || {
        let report = unsafe { Report::open(kind, data, report, size) }?;
        let mut all = Vec::new();
        let mut add = |index: u16, value: u32| {
            all.push(Data {
                index,
                reserved: 0,
                value,
            });
        };
        for (field, first) in numbered(&report.device, report.kind) {
            if field.report != report.data[0] {
                continue;
            }
            if field.is_button() {
                let pressed = report.pressed(field)?.into_iter();
                pressed.for_each(|own| add(first + own, 1));
                continue;
            }
            // A whole array has only one number, and does not fit in it.
            if !field.usages.is_range() && field.count > 1 {
                continue;
            }
            for own in 0..count_of(field) {
                add(first + own, report.read(field, own)?);
            }
        }
        // SAFETY: the caller says how many fit.
        unsafe {
            let room = core::mem::replace(&mut *count, all.len() as u32) as usize;
            if room < all.len() {
                return Err(status::BUFFER_TOO_SMALL);
            }
            target.copy_from_nonoverlapping(all.as_ptr(), all.len());
        }
        Ok(())
    };
    finish(read())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_SetData(
    kind: i32,
    values: *const Data,
    count: *mut u32,
    data: *const u8,
    report: *mut u8,
    size: u32,
) -> i32 {
    let write = || {
        let mut report = unsafe { Report::open(kind, data, report, size) }?;
        let total = unsafe { *count };
        for at in 0..total {
            unsafe { *count = at };
            let one = unsafe { *values.add(at as usize) };
            let is_it =
                |found: &(&Field, u16)| (found.1..found.1 + count_of(found.0)).contains(&one.index);
            let found = numbered(&report.device, report.kind).find(is_it);
            let (field, first) = found.ok_or(status::INDEX_NOT_FOUND)?;
            let (field, own) = (field.clone(), one.index - first);
            if report.data[0] == 0 {
                report.data[0] = field.report;
            }
            if report.data[0] != field.report {
                return Err(status::OTHER_REPORT);
            }
            if field.is_button() {
                report.press(&field, own, one.value & 0xFF != 0)?;
            } else if !field.usages.is_range() && field.count > 1 {
                return Err(status::IS_VALUE_ARRAY);
            } else {
                report.write(&field, own, one.value)?;
            }
        }
        unsafe { *count = total };
        Ok(())
    };
    finish(write())
}

/// Leaves it empty, with its number and with what has no value saying so.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_InitializeReportForID(
    kind: i32,
    number: u8,
    data: *const u8,
    report: *mut u8,
    size: u32,
) -> i32 {
    let write = || {
        let mut report = unsafe { Report::open(kind, data, report, size) }?;
        let length = report.device.length_of(report.kind, number);
        length.ok_or(status::NO_SUCH_REPORT)?;
        report.data.fill(0);
        report.data[0] = number;
        let fields: Vec<Field> = report.device.used(report.kind).cloned().collect();
        let own = fields.iter().filter(|one| one.report == number);
        for field in own.filter(|one| one.has_null() && !one.is_button()) {
            let is_zero_null = !(field.logical.0..=field.logical.1).contains(&0);
            let value = if is_zero_null { 0 } else { u32::MAX };
            for at in 0..field.count {
                report.write(field, at, value)?;
            }
        }
        Ok(())
    };
    finish(write())
}

/// The most buttons that can be pressed at once. Without a page, those of all of them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_MaxUsageListLength(
    kind: i32,
    page: u16,
    data: *const u8,
) -> u32 {
    let count = || {
        let device = unsafe { open(data) }?;
        let own = device.used(kind_of(kind)?);
        let own = own.filter(|one| one.is_button() && (page == 0 || page == one.page));
        Ok::<_, i32>(own.map(|one| u32::from(one.count)).sum())
    };
    count().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_MaxDataListLength(kind: i32, data: *const u8) -> u32 {
    let count = || {
        let device = unsafe { open(data) }?;
        let own = device.used(kind_of(kind)?);
        Ok::<_, i32>(own.map(|one| u32::from(one.count)).sum())
    };
    count().unwrap_or(0)
}

/// Those that are no longer pressed, and those that were not. The lists end in a zero if they do not
/// fill their room.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidP_UsageListDifference(
    before: *const u16,
    now: *const u16,
    released: *mut u16,
    pressed: *mut u16,
    size: u32,
) -> i32 {
    // SAFETY: the caller says how many each one has.
    unsafe {
        let read = |list: *const u16| -> Vec<u16> {
            let all = (0..size as usize).map(|at| *list.add(at));
            all.take_while(|&usage| usage != 0).collect()
        };
        let (before, now) = (read(before), read(now));
        let write = |target: *mut u16, from: &[u16], other: &[u16]| {
            let mut left = from.iter().filter(|usage| !other.contains(usage));
            for at in 0..size as usize {
                *target.add(at) = left.next().copied().unwrap_or(0);
            }
        };
        write(released, &before, &now);
        write(pressed, &now, &before);
    }
    status::SUCCESS
}

/// The attributes are those that devices define on their own, and are not read. The scan codes are
/// for those that make a keyboard, which here is the kernel.
macro_rules! not_implemented {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            status::NOT_IMPLEMENTED
        }
    )* };
}

not_implemented! {
    HidP_GetExtendedAttributes HidP_TranslateUsagesToI8042ScanCodes
}
