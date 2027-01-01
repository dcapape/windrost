//! The list of the drivers that are good for a device, to choose one: `SetupDiBuildDriverInfoList` and
//! what goes with it. They are those of the store or, if it is asked for, those of an `.inf`.
//!
//! Only those for the device are listed, not all those of its class: a driver is not given to a
//! device that it does not know.

use super::drivers::{self, Choice, Package};
use super::nodes::Node;
use super::saved::Result;
use super::setup::{INVALID_USER_BUFFER, Info, member, with_list};
use super::signature::Asking;
use super::{NO_MORE_ITEMS, NO_SELECTED_DRIVER};
use crate::{Bool, TRUE, error, fail};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// `SPDIT_COMPATDRIVER`.
const COMPATIBLE: u32 = 2;
/// How many letters a name has room for (`LINE_LEN`), and a path.
const NAME: usize = 256;
const PATH: usize = 260;

/// One that can be chosen.
#[derive(Clone)]
pub struct Found {
    /// Its name in the store, if it is there.
    name: String,
    path: String,
    section: String,
    description: String,
    maker: String,
    provider: String,
    date: i64,
    version: u64,
    rank: u32,
    ids: Vec<String>,
}

impl Found {
    fn new(choice: Choice) -> Self {
        let Choice {
            package,
            model,
            rank,
            ..
        } = choice;
        let (date, numbers) = package.age();
        let path = match package.name.is_empty() {
            true => package.path.clone(),
            false => format!(r"{}\{}", drivers::FILES, package.name),
        };
        Self {
            path,
            section: model.section,
            description: model.description,
            maker: model.maker,
            provider: package.inf.provider().into(),
            date,
            version: numbers
                .iter()
                .fold(0, |all, &one| all << 16 | u64::from(one as u16)),
            rank,
            ids: model.ids,
            name: package.name,
        }
    }

    fn texts(&self) -> [&str; 3] {
        [&self.description, &self.maker, &self.provider]
    }

    /// What has to be installed. One that is not in the store is added to it.
    pub fn choice(&self, node: &Node, asking: Asking) -> Result<Choice> {
        let package = match self.name.is_empty() {
            true => drivers::add(&self.path, asking)?,
            false => drivers::find(&self.name).ok_or(error::FILE_NOT_FOUND)?,
        };
        let chosen = drivers::choose_model(package, node, &self.section, &self.description);
        chosen.ok_or(super::install::NO_COMPATIBLE_DRIVERS)
    }
}

/// What a list of devices keeps for one of them.
#[derive(Default)]
pub struct Drivers {
    found: Vec<Found>,
    selected: Option<usize>,
    /// The two sets of flags and the path of `SP_DEVINSTALL_PARAMS`.
    flags: [u32; 2],
    path: String,
}

/// Of a list and one of its devices.
unsafe fn with_drivers<T>(
    list: u64,
    info: *const Info,
    action: impl FnOnce(&mut Drivers) -> Result<T>,
) -> Result<T> {
    // SAFETY: the caller guarantees it.
    unsafe { member(list, info) }.ok_or_else(crate::GetLastError)?;
    // SAFETY: it has just been checked.
    let number = unsafe { (*info).number };
    with_list(list, |list| action(list.drivers.entry(number).or_default()))
        .unwrap_or(Err(error::INVALID_HANDLE))
}

fn finished(result: Result) -> Bool {
    match result {
        Ok(()) => TRUE,
        Err(code) => fail(code),
    }
}

// --- The structures, with letters of one or two bytes ---

/// What does not fit is cut.
pub unsafe fn put_text(target: *mut u8, text: &str, room: usize, width: usize) {
    // SAFETY: the caller guarantees that there is room for `room` letters.
    unsafe {
        target.write_bytes(0, room * width);
        if width == 1 {
            let size = text.len().min(room - 1);
            target.copy_from_nonoverlapping(text.as_ptr(), size);
            return;
        }
        for (at, unit) in text.encode_utf16().take(room - 1).enumerate() {
            target.cast::<u16>().add(at).write_unaligned(unit);
        }
    }
}

unsafe fn text_at(from: *const u8, room: usize, width: usize) -> String {
    // SAFETY: the caller guarantees that there are `room` letters.
    unsafe {
        if width == 1 {
            let bytes = core::slice::from_raw_parts(from, room);
            let size = bytes.iter().position(|&byte| byte == 0).unwrap_or(room);
            return String::from_utf8_lossy(&bytes[..size]).into_owned();
        }
        let units = (0..room).map(|at| from.cast::<u16>().add(at).read_unaligned());
        let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
        String::from_utf16_lossy(&units)
    }
}

/// `SP_DRVINFO_DATA`: the size, the type, a number of ours, three names and, in the second version,
/// the date and the version.
#[derive(Clone, Copy)]
pub struct Shown {
    at: *mut u8,
    width: usize,
}

impl Shown {
    const TYPE: usize = 4;
    const NUMBER: usize = 8;
    const TEXTS: usize = 16;

    /// It must say its size.
    unsafe fn new(at: *mut u8, width: usize) -> Result<Self> {
        let shown = Self { at, width };
        // SAFETY: the caller guarantees that it is one, or nothing.
        let size = unsafe { at.cast::<u32>().as_ref() }.map(|size| *size as usize);
        match size {
            Some(size) if size == shown.end() || size == shown.end() + 16 => Ok(shown),
            _ => Err(INVALID_USER_BUFFER),
        }
    }

    fn end(self) -> usize {
        Self::TEXTS + 3 * NAME * self.width
    }

    unsafe fn put(self, number: usize, found: &Found) {
        // SAFETY: `new` has checked the size.
        unsafe {
            self.at.add(Self::TYPE).cast::<u32>().write(COMPATIBLE);
            self.at
                .add(Self::NUMBER)
                .cast::<u64>()
                .write(number as u64 + 1);
            for (at, text) in found.texts().into_iter().enumerate() {
                let target = self.at.add(Self::TEXTS + at * NAME * self.width);
                put_text(target, text, NAME, self.width);
            }
            if self.at.cast::<u32>().read() as usize > self.end() {
                let end = self.at.add(self.end());
                end.cast::<i64>().write_unaligned(found.date);
                end.add(8).cast::<u64>().write_unaligned(found.version);
            }
        }
    }

    /// Which one it is. Without our number, it is looked for by its names.
    unsafe fn find(self, all: &[Found]) -> Result<usize> {
        // SAFETY: `new` has checked the size.
        let (number, texts) = unsafe {
            let text = |at| {
                text_at(
                    self.at.add(Self::TEXTS + at * NAME * self.width),
                    NAME,
                    self.width,
                )
            };
            (
                self.at.add(Self::NUMBER).cast::<u64>().read() as usize,
                [0, 1, 2].map(text),
            )
        };
        let is_it = |one: &Found| {
            let mut pairs = one.texts().into_iter().zip(&texts);
            // Someone with names that do not fit is known by the start.
            pairs.all(|(own, text)| own.starts_with(text.as_str()))
        };
        let by_number = number.checked_sub(1);
        if let Some(at) = by_number.filter(|&at| all.get(at).is_some_and(is_it)) {
            return Ok(at);
        }
        all.iter().position(is_it).ok_or(NO_SELECTED_DRIVER)
    }
}

/// The one that a program gives, for `DiInstallDevice`.
pub unsafe fn given(list: u64, info: *const Info, chosen: *mut u8) -> Result<Found> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let shown = Shown::new(chosen, 2)?;
        with_drivers(list, info, |own| {
            shown.find(&own.found).map(|at| own.found[at].clone())
        })
    }
}

// --- The list ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiBuildDriverInfoList(
    list: u64,
    info: *const Info,
    kind: u32,
) -> Bool {
    const ONLY_ONE_FILE: u32 = 0x1_0000;
    let build = || {
        if info.is_null() || kind != COMPATIBLE {
            return Err(error::NOT_SUPPORTED);
        }
        let node = unsafe { member(list, info) }.ok_or_else(crate::GetLastError)?;
        let (flags, path) =
            unsafe { with_drivers(list, info, |own| Ok((own.flags[0], own.path.clone())))? };
        let packages: Vec<Package> = match flags & ONLY_ONE_FILE {
            0 if path.is_empty() => drivers::all(),
            // Folders are for whoever looks in them.
            0 => return Err(error::NOT_SUPPORTED),
            _ => Vec::from([drivers::outside(&path)?]),
        };
        let mut found: Vec<Choice> = Vec::new();
        for package in packages {
            found.extend(drivers::choices(package, &node));
        }
        found.sort_by(|one, other| other.order().cmp(&one.order()));
        let found = found.into_iter().map(Found::new).collect();
        unsafe {
            with_drivers(list, info, |own| {
                (own.found, own.selected) = (found, None);
                Ok(())
            })
        }
    };
    finished(build())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiDestroyDriverInfoList(
    list: u64,
    info: *const Info,
    _kind: u32,
) -> Bool {
    finished(unsafe {
        with_drivers(list, info, |own| {
            own.found.clear();
            own.selected = None;
            Ok(())
        })
    })
}

unsafe fn enumerate(
    list: u64,
    info: *const Info,
    kind: u32,
    at: u32,
    target: *mut u8,
    width: usize,
) -> Bool {
    finished(unsafe {
        Shown::new(target, width).and_then(|shown| {
            with_drivers(list, info, |own| {
                let found = own.found.get(at as usize).filter(|_| kind == COMPATIBLE);
                shown.put(at as usize, found.ok_or(NO_MORE_ITEMS)?);
                Ok(())
            })
        })
    })
}

unsafe fn select(list: u64, info: *const Info, chosen: *mut u8, width: usize) -> Bool {
    finished(unsafe {
        with_drivers(list, info, |own| {
            own.selected = match chosen.is_null() {
                true => None,
                false => Some(Shown::new(chosen, width)?.find(&own.found)?),
            };
            Ok(())
        })
    })
}

unsafe fn selected(list: u64, info: *const Info, target: *mut u8, width: usize) -> Bool {
    finished(unsafe {
        Shown::new(target, width).and_then(|shown| {
            with_drivers(list, info, |own| {
                let at = own.selected.ok_or(NO_SELECTED_DRIVER)?;
                shown.put(at, &own.found[at]);
                Ok(())
            })
        })
    })
}

/// `SP_DRVINFO_DETAIL_DATA`: the size, the date, where the compatible IDs are and what they take up, a
/// number, the section, the file, the description and the IDs, which take up what they need.
unsafe fn detail(
    list: u64,
    info: *const Info,
    chosen: *mut u8,
    target: *mut u8,
    (size, needed): (u32, *mut u32),
    width: usize,
) -> Bool {
    const SECTION: usize = 32;
    let file = SECTION + NAME * width;
    let description = file + PATH * width;
    let ids = description + NAME * width;
    // With one letter, and aligned.
    let whole = (ids + width).next_multiple_of(8);
    let give = || unsafe {
        let found = with_drivers(list, info, |own| {
            let at = match chosen.is_null() {
                true => own.selected.ok_or(NO_SELECTED_DRIVER)?,
                false => Shown::new(chosen, width)?.find(&own.found)?,
            };
            Ok(own.found[at].clone())
        })?;
        let (first, others) = found.ids.split_first().ok_or(error::INVALID_DATA)?;
        let mut text = format!("{first}\0");
        let start = text.encode_utf16().count();
        for one in others {
            text += one;
            text.push('\0');
        }
        text.push('\0');
        let length = text.encode_utf16().count();
        let total = (ids + length * width).max(whole);
        if let Some(needed) = needed.as_mut() {
            *needed = total as u32;
        }
        if !target.is_null() {
            if target.cast::<u32>().read() as usize != whole || (size as usize) < whole {
                return Err(INVALID_USER_BUFFER);
            }
            target.add(4).cast::<i64>().write_unaligned(found.date);
            let compatible = match others.is_empty() {
                true => [0, 0],
                false => [start as u32, (length - start) as u32],
            };
            target.add(12).cast::<[u32; 2]>().write(compatible);
            target.add(24).cast::<u64>().write(0);
            put_text(target.add(SECTION), &found.section, NAME, width);
            put_text(target.add(file), &found.path, PATH, width);
            put_text(target.add(description), &found.description, NAME, width);
            target.add(ids).write_bytes(0, width);
        }
        if target.is_null() || (size as usize) < total {
            return Err(error::INSUFFICIENT_BUFFER);
        }
        // With its nulls inside, which `put_text` also copies, and one more that is not counted.
        match width {
            1 => target
                .add(ids)
                .copy_from_nonoverlapping(text.as_ptr(), length.min(text.len())),
            _ => {
                for (at, unit) in text.encode_utf16().enumerate() {
                    target.add(ids).cast::<u16>().add(at).write(unit);
                }
            }
        }
        Ok(())
    };
    finished(give())
}

/// `SP_DEVINSTALL_PARAMS`: the size, two sets of flags, the window, who is told, a queue of files and the
/// path of the drivers.
unsafe fn parameters(
    list: u64,
    info: *const Info,
    target: *mut u8,
    width: usize,
    is_put: bool,
) -> Bool {
    const FLAGS: usize = 4;
    const WINDOW: usize = 16;
    const TELLS: usize = 24;
    const QUEUE: usize = 40;
    const DRIVERS: usize = 60;
    let whole = (DRIVERS + PATH * width).next_multiple_of(8);
    let run = || unsafe {
        if target.is_null() || target.cast::<u32>().read() as usize != whole {
            return Err(INVALID_USER_BUFFER);
        }
        with_drivers(list, info, |own| {
            if is_put {
                // Nothing is told of each file, nor left for later.
                let has_any = |at| target.add(at).cast::<u64>().read() != 0;
                if has_any(TELLS) || has_any(QUEUE) {
                    return Err(error::NOT_SUPPORTED);
                }
                own.flags = target.add(FLAGS).cast::<[u32; 2]>().read();
                own.path = text_at(target.add(DRIVERS), PATH, width);
                return Ok(());
            }
            target.add(FLAGS).cast::<[u32; 2]>().write(own.flags);
            target.add(WINDOW).write_bytes(0, DRIVERS - WINDOW);
            put_text(target.add(DRIVERS), &own.path, PATH, width);
            Ok(())
        })
    };
    finished(run())
}

/// `SP_DRVINSTALL_PARAMS`: of one of them, only how good it is for the device.
#[repr(C)]
pub struct OfDriver {
    size: u32,
    rank: u32,
    flags: u32,
    private: u64,
    reserved: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDriverInstallParamsW(
    list: u64,
    info: *const Info,
    chosen: *mut u8,
    target: *mut OfDriver,
) -> Bool {
    finished(unsafe {
        with_drivers(list, info, |own| {
            let size = size_of::<OfDriver>() as u32;
            let target = target.as_mut().filter(|one| one.size == size);
            let target = target.ok_or(INVALID_USER_BUFFER)?;
            let at = Shown::new(chosen, 2)?.find(&own.found)?;
            *target = OfDriver {
                size,
                rank: own.found[at].rank,
                flags: 0,
                private: 0,
                reserved: 0,
            };
            Ok(())
        })
    })
}

/// The functions that only differ in how wide the letters are.
macro_rules! of_both {
    ($($width:literal: $enumerate:ident $select:ident $selected:ident $detail:ident $get:ident
        $put:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $enumerate(
            list: u64,
            info: *const Info,
            kind: u32,
            at: u32,
            target: *mut u8,
        ) -> Bool {
            unsafe { enumerate(list, info, kind, at, target, $width) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $select(list: u64, info: *const Info, chosen: *mut u8) -> Bool {
            unsafe { select(list, info, chosen, $width) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $selected(list: u64, info: *const Info, target: *mut u8) -> Bool {
            unsafe { selected(list, info, target, $width) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $detail(
            list: u64,
            info: *const Info,
            chosen: *mut u8,
            target: *mut u8,
            size: u32,
            needed: *mut u32,
        ) -> Bool {
            unsafe { detail(list, info, chosen, target, (size, needed), $width) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $get(list: u64, info: *const Info, target: *mut u8) -> Bool {
            unsafe { parameters(list, info, target, $width, false) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $put(list: u64, info: *const Info, from: *mut u8) -> Bool {
            unsafe { parameters(list, info, from, $width, true) }
        }
    )* };
}

of_both! {
    2: SetupDiEnumDriverInfoW SetupDiSetSelectedDriverW SetupDiGetSelectedDriverW
        SetupDiGetDriverInfoDetailW SetupDiGetDeviceInstallParamsW SetupDiSetDeviceInstallParamsW
    1: SetupDiEnumDriverInfoA SetupDiSetSelectedDriverA SetupDiGetSelectedDriverA
        SetupDiGetDriverInfoDetailA SetupDiGetDeviceInstallParamsA SetupDiSetDeviceInstallParamsA
}
