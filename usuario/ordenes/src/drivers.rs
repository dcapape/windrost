//! What can be changed of the devices: which drivers they have, and whether they work. Reading them
//! is in `devices`. Everything here is of Windows.

use crate::devices::{Info, List, Sheet, Value, key, last_error};
use crate::line::function;
use crate::registry::{until_null, wide};
use std::ffi::{CStr, c_void};
use std::ptr::{null, null_mut};

pub const NO_SUCH_FUNCTION: u32 = 127;
/// `ERROR_NO_MORE_ITEMS`: it already has the best one.
pub const ALREADY_BEST: u32 = 259;
/// `ERROR_NO_SUCH_DEVINST`: it is not for any device that there is.
pub const FOR_NONE: u32 = 0xE000_020B;
/// `ERROR_NO_COMPATIBLE_DRIVERS`.
pub const NO_DRIVER: u32 = 0xE000_0228;
pub const NOT_DISABLEABLE: u32 = 0xE000_0231;
/// `ERROR_DRIVER_PACKAGE_IN_USE` or the like: some device has it.
pub const IN_USE: u32 = 0xE000_023D;
/// Something has the device open.
pub const BUSY: u32 = 170;
/// Whoever was asked has said no.
pub const CANCELLED: u32 = 1223;
/// `ERROR_NO_CATALOG_FOR_OEM_INF`: it is not signed.
pub const NOT_SIGNED: u32 = 0xE000_022F;
/// `ERROR_FILE_HASH_NOT_IN_CATALOG`: its files are not those that were signed.
pub const CHANGED: u32 = 0xE000_024B;
/// `ERROR_AUTHENTICODE_TRUST_NOT_ESTABLISHED`: whoever signs it is not trusted.
pub const NOT_TRUSTED: u32 = 0xE000_0242;

/// `SP_PROPCHANGE_PARAMS`.
#[repr(C)]
struct Change {
    size: u32,
    function: u32,
    state: u32,
    scope: u32,
    profile: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u32)]
pub enum State {
    Enabled = 1,
    Disabled = 2,
    Restarted = 3,
}

/// `SP_DRVINFO_DATA_W`: a driver that can be chosen.
#[repr(C)]
#[derive(Clone)]
struct Offered {
    size: u32,
    kind: u32,
    reserved: usize,
    description: [u16; 256],
    maker: [u16; 256],
    provider: [u16; 256],
    date: [u32; 2],
    version: u64,
}

/// `SP_DRVINFO_DETAIL_DATA_W`, with the first of its IDs.
#[repr(C)]
#[derive(Clone)]
struct Detail {
    size: u32,
    date: [u32; 2],
    others: [u32; 2],
    reserved: usize,
    section: [u16; 256],
    file: [u16; 260],
    description: [u16; 256],
    ids: [u16; 1],
}

/// `SP_DEVINSTALL_PARAMS_W`.
#[repr(C)]
struct Parameters {
    size: u32,
    flags: [u32; 2],
    window: usize,
    others: [usize; 4],
    reserved: u32,
    path: [u16; 260],
}

/// `SP_INF_SIGNER_INFO_W`, without what only new versions have.
#[repr(C)]
struct Signer {
    size: u32,
    catalog: [u16; 260],
    name: [u16; 260],
    version: [u16; 260],
}

#[link(name = "setupapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetupDiSetClassInstallParamsW(
        list: usize,
        info: *const Info,
        parameters: *const Change,
        size: u32,
    ) -> i32;
    fn SetupDiCallClassInstaller(function: u32, list: usize, info: *const Info) -> i32;
    fn SetupCopyOEMInfW(
        path: *const u16,
        from: *const u16,
        kind: u32,
        style: u32,
        name: *mut u16,
        size: u32,
        needed: *mut u32,
        last: *mut *mut u16,
    ) -> i32;
    fn SetupDiBuildDriverInfoList(list: usize, info: *const Info, kind: u32) -> i32;
    fn SetupDiEnumDriverInfoW(
        list: usize,
        info: *const Info,
        kind: u32,
        at: u32,
        target: *mut Offered,
    ) -> i32;
    fn SetupDiGetDriverInfoDetailW(
        list: usize,
        info: *const Info,
        driver: *const Offered,
        target: *mut Detail,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetupDiGetDeviceInstallParamsW(
        list: usize,
        info: *const Info,
        target: *mut Parameters,
    ) -> i32;
    fn SetupDiSetDeviceInstallParamsW(
        list: usize,
        info: *const Info,
        from: *const Parameters,
    ) -> i32;
    fn SetupVerifyInfFileW(name: *const u16, platform: usize, target: *mut Signer) -> i32;
    fn SetupUninstallOEMInfW(name: *const u16, flags: u32, reserved: usize) -> i32;
}

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Locate_DevNodeW(device: *mut u32, id: *const u16, flags: u32) -> u32;
    fn CM_Reenumerate_DevNode(device: u32, flags: u32) -> u32;
    fn CM_MapCrToWin32Err(result: u32, other: u32) -> u32;
}

fn done(result: i32) -> Result<(), u32> {
    match result {
        0 => Err(last_error()),
        _ => Ok(()),
    }
}

/// Looks again at everything.
pub fn scan() -> Result<(), u32> {
    let mut root = 0;
    // SAFETY: without an ID, it is the root.
    let result = unsafe {
        match CM_Locate_DevNodeW(&mut root, null(), 0) {
            0 => CM_Reenumerate_DevNode(root, 0),
            error => error,
        }
    };
    match result {
        0 => Ok(()),
        // SAFETY: it has no requirements.
        error => Err(unsafe { CM_MapCrToWin32Err(error, error) }),
    }
}

pub fn change(id: &str, state: State) -> Result<(), u32> {
    const PROPERTY_CHANGE: u32 = 0x12;
    const EVERYWHERE: u32 = 1;
    /// Of what all these structures start with.
    const HEADER: u32 = 8;
    let (list, info) = List::with(id)?;
    let change = Change {
        size: HEADER,
        function: PROPERTY_CHANGE,
        state: state as u32,
        scope: EVERYWHERE,
        profile: 0,
    };
    let size = size_of::<Change>() as u32;
    // SAFETY: the structures say their sizes, and last until the end.
    done(unsafe {
        let is_put = SetupDiSetClassInstallParamsW(list.0, &info, &change, size) != 0;
        (is_put && SetupDiCallClassInstaller(PROPERTY_CHANGE, list.0, &info) != 0).into()
    })
}

/// `newdev.dll` does not have everything in every Windows.
fn newdev(name: &CStr) -> Result<*const c_void, u32> {
    function(c"newdev.dll", name).ok_or(NO_SUCH_FUNCTION)
}

/// Those that ask or tell the user have `window`. They return whether the computer has to restart.
pub fn uninstall(window: usize, id: &str) -> Result<bool, u32> {
    of_device(c"DiUninstallDevice", window, id)
}

/// Opens the assistant of Windows.
pub fn show_update(window: usize, id: &str) -> Result<bool, u32> {
    of_device(c"DiShowUpdateDevice", window, id)
}

fn of_device(name: &CStr, window: usize, id: &str) -> Result<bool, u32> {
    type Function = unsafe extern "system" fn(usize, usize, *const Info, u32, *mut i32) -> i32;
    // SAFETY: both have this shape.
    let function: Function = unsafe { std::mem::transmute(newdev(name)?) };
    let (list, info) = List::with(id)?;
    let mut needs_restart = 0;
    // SAFETY: the structure says its size.
    done(unsafe { function(window, list.0, &info, 0, &mut needs_restart) })?;
    Ok(needs_restart != 0)
}

/// Gives it back the driver that it had before. It asks first.
pub fn roll_back(window: usize, id: &str) -> Result<bool, u32> {
    type Function = unsafe extern "system" fn(usize, *const Info, usize, u32, *mut i32) -> i32;
    // SAFETY: it has this shape.
    let function: Function = unsafe { std::mem::transmute(newdev(c"DiRollbackDriver")?) };
    let (list, info) = List::with(id)?;
    let mut needs_restart = 0;
    // SAFETY: the structure says its size.
    done(unsafe { function(list.0, &info, window, 0, &mut needs_restart) })?;
    Ok(needs_restart != 0)
}

/// Who signs a driver, by its `.inf`.
pub fn signer(inf: &str) -> Result<String, u32> {
    /// `ERROR_AUTHENTICODE_TRUSTED_PUBLISHER`: signed, but not by Microsoft.
    const BY_ANOTHER: u32 = 0xE000_0241;
    let mut found = Signer {
        size: size_of::<Signer>() as u32,
        catalog: [0; 260],
        name: [0; 260],
        version: [0; 260],
    };
    // SAFETY: the name ends in a null, and the structure says its size.
    match done(unsafe { SetupVerifyInfFileW(wide(inf).as_ptr(), 0, &mut found) }) {
        Ok(()) | Err(BY_ANOTHER) => Ok(until_null(&found.name)),
        Err(code) => Err(code),
    }
}

/// One of those that are good for a device.
#[derive(Clone, PartialEq, Debug)]
pub struct Driver {
    pub description: String,
    pub maker: String,
    pub provider: String,
    /// As `FILETIME`.
    pub date: u64,
    pub version: String,
    pub inf: String,
}

/// Those that the computer has for a device, the best one first.
pub struct Available {
    list: List,
    info: Info,
    offered: Vec<Offered>,
    pub drivers: Vec<Driver>,
}

impl Available {
    pub fn of(id: &str) -> Result<Self, u32> {
        let (list, info) = List::with(id)?;
        Self::build(list, info)
    }

    /// Only those of a file, which may not be in the store.
    fn in_file(id: &str, path: &str) -> Result<Self, u32> {
        const ONLY_ONE_FILE: u32 = 0x1_0000;
        /// `ERROR_FILENAME_EXCED_RANGE`.
        const TOO_LONG: u32 = 206;
        let (list, info) = List::with(id)?;
        let mut parameters = Parameters {
            size: size_of::<Parameters>() as u32,
            flags: [0; 2],
            window: 0,
            others: [0; 4],
            reserved: 0,
            path: [0; 260],
        };
        // SAFETY: the structure says its size.
        done(unsafe { SetupDiGetDeviceInstallParamsW(list.0, &info, &mut parameters) })?;
        parameters.flags[0] |= ONLY_ONE_FILE;
        parameters.path = [0; 260];
        let path = wide(path);
        let room = parameters.path.get_mut(..path.len()).ok_or(TOO_LONG)?;
        room.copy_from_slice(&path);
        // SAFETY: as above, and the path ends in a null.
        done(unsafe { SetupDiSetDeviceInstallParamsW(list.0, &info, &parameters) })?;
        Self::build(list, info)
    }

    /// The IDs that their files give to these drivers.
    fn ids(&self) -> Vec<String> {
        let mut all = Vec::new();
        for one in &self.offered {
            let (_, ids) = detail(&self.list, &self.info, one);
            all.extend(ids);
        }
        all
    }

    fn build(list: List, info: Info) -> Result<Self, u32> {
        const COMPATIBLE: u32 = 2;
        // SAFETY: the structure says its size.
        done(unsafe { SetupDiBuildDriverInfoList(list.0, &info, COMPATIBLE) })?;
        let mut offered = Vec::new();
        for at in 0.. {
            let mut one = Offered {
                size: size_of::<Offered>() as u32,
                kind: 0,
                reserved: 0,
                description: [0; 256],
                maker: [0; 256],
                provider: [0; 256],
                date: [0; 2],
                version: 0,
            };
            // SAFETY: as above.
            match unsafe { SetupDiEnumDriverInfoW(list.0, &info, COMPATIBLE, at, &mut one) } {
                0 => break,
                _ => offered.push(one),
            }
        }
        let tell = |one: &Offered| {
            let [low, high] = one.date.map(u64::from);
            let version = [48, 32, 16, 0].map(|bits| (one.version >> bits & 0xFFFF).to_string());
            Driver {
                description: until_null(&one.description),
                maker: until_null(&one.maker),
                provider: until_null(&one.provider),
                date: high << 32 | low,
                version: version.join("."),
                inf: detail(&list, &info, one).0,
            }
        };
        let drivers = offered.iter().map(tell).collect();
        Ok(Self {
            list,
            info,
            offered,
            drivers,
        })
    }

    /// Gives it that one, even if it is worse than its own.
    pub fn install(&self, window: usize, at: usize) -> Result<bool, u32> {
        let chosen = self.offered.get(at).ok_or(NO_DRIVER)?;
        install_device(window, &self.list, &self.info, chosen)
    }
}

/// The `.inf` of one of them, and the IDs of its devices.
fn detail(list: &List, info: &Info, one: &Offered) -> (String, Vec<String>) {
    const WHERE: usize = std::mem::offset_of!(Detail, ids);
    let empty = Detail {
        size: size_of::<Detail>() as u32,
        date: [0; 2],
        others: [0; 2],
        reserved: 0,
        section: [0; 256],
        file: [0; 260],
        description: [0; 256],
        ids: [0],
    };
    let mut needed = 0;
    // SAFETY: without a place, it only says how much it needs.
    unsafe { SetupDiGetDriverInfoDetailW(list.0, info, one, null_mut(), 0, &mut needed) };
    let count = (needed as usize).div_ceil(size_of::<Detail>()).max(1);
    let mut place = vec![empty; count];
    let size = (count * size_of::<Detail>()) as u32;
    let target = place.as_mut_ptr();
    // SAFETY: the structures say their sizes, and the place has the one that is said.
    let is_given =
        unsafe { SetupDiGetDriverInfoDetailW(list.0, info, one, target, size, &mut needed) };
    let length = (needed.min(size) as usize).saturating_sub(WHERE) / 2;
    // SAFETY: they are inside that place, which is all numbers.
    let ids = unsafe { std::slice::from_raw_parts(target.byte_add(WHERE).cast::<u16>(), length) };
    let ids = ids.split(|&unit| unit == 0).filter(|id| !id.is_empty());
    let ids = ids.map(String::from_utf16_lossy).collect();
    let ids = if is_given != 0 { ids } else { Vec::new() };
    (until_null(&place[0].file), ids)
}

fn install_device(
    window: usize,
    list: &List,
    info: &Info,
    chosen: *const Offered,
) -> Result<bool, u32> {
    type Function =
        unsafe extern "system" fn(usize, usize, *const Info, *const Offered, u32, *mut i32) -> i32;
    // SAFETY: it has this shape.
    let function: Function = unsafe { std::mem::transmute(newdev(c"DiInstallDevice")?) };
    let mut needs_restart = 0;
    // SAFETY: the structures say their sizes.
    done(unsafe { function(window, list.0, info, chosen, 0, &mut needs_restart) })?;
    Ok(needs_restart != 0)
}

/// Gives it the best driver of the store.
pub fn update(window: usize, id: &str) -> Result<bool, u32> {
    let (list, info) = List::with(id)?;
    install_device(window, &list, &info, null())
}

/// Gives it that driver, if it is for it and better than its own.
pub fn update_with(window: usize, id: &str, path: &str) -> Result<bool, u32> {
    type Function = unsafe extern "system" fn(usize, *const u16, *const u16, u32, *mut i32) -> i32;
    let name = newdev(c"UpdateDriverForPlugAndPlayDevicesW")?;
    // SAFETY: it has this shape.
    let function: Function = unsafe { std::mem::transmute(name) };
    let whole = std::path::absolute(path).map_err(|_| FOR_NONE)?;
    // Devices of the same maker share some of their IDs. With one that the file does not have, its driver
    // would be given to another device.
    let good = Available::in_file(id, &whole.to_string_lossy())?.ids();
    let sheet = Sheet::open(id);
    let path = wide(path);
    let ids = [key::HARDWARE, key::COMPATIBLE].map(|key| match sheet.get(&key) {
        Some(Value::Texts(texts)) => texts,
        _ => Vec::new(),
    });
    let is_good = |one: &String| good.iter().any(|id| id.eq_ignore_ascii_case(one));
    for one in ids.concat().into_iter().filter(is_good) {
        let mut needs_restart = 0;
        // SAFETY: the texts end in a null.
        let result = done(unsafe {
            function(
                window,
                wide(&one).as_ptr(),
                path.as_ptr(),
                0,
                &mut needs_restart,
            )
        });
        match result {
            Err(FOR_NONE) => {}
            result => return result.map(|()| needs_restart != 0),
        }
    }
    Err(FOR_NONE)
}

/// Adds it to the store, and gives it to the devices for which it is the best one.
pub fn install(window: usize, path: &str) -> Result<bool, u32> {
    type Function = unsafe extern "system" fn(usize, *const u16, u32, *mut i32) -> i32;
    // SAFETY: it has this shape.
    let function: Function = unsafe { std::mem::transmute(newdev(c"DiInstallDriverW")?) };
    let mut needs_restart = 0;
    // SAFETY: the text ends in a null.
    done(unsafe { function(window, wide(path).as_ptr(), 0, &mut needs_restart) })?;
    Ok(needs_restart != 0)
}

/// Only adds it to the store. Returns the name that it has there.
pub fn add(path: &str) -> Result<String, u32> {
    const FROM_PATH: u32 = 1;
    let mut name = [0; 260];
    let path = wide(path);
    let (target, size) = (name.as_mut_ptr(), name.len() as u32);
    // SAFETY: the text ends in a null, and the size is that of the buffer.
    done(unsafe {
        let (needed, last) = (null_mut(), null_mut());
        SetupCopyOEMInfW(
            path.as_ptr(),
            null(),
            FROM_PATH,
            0,
            target,
            size,
            needed,
            last,
        )
    })?;
    let name = until_null(&name);
    Ok(name.rsplit('\\').next().unwrap_or_default().to_owned())
}

/// Takes it out of the store. `is_forced`: also from the devices that have it.
pub fn remove(name: &str, is_forced: bool) -> Result<(), u32> {
    // SAFETY: the text ends in a null.
    done(unsafe { SetupUninstallOEMInfW(wide(name).as_ptr(), is_forced.into(), 0) })
}
