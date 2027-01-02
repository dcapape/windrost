//! The adapters that go by USB. The kernel keeps many transfers waiting for what arrives from the air.

use crate::device::Found;
use crate::host;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;
use usb::configuration::settings;
use wifi::apart::{End, code, collect};
use wifi_card::ends::{Ends, Point, Setting};

/// As much as fits in each of the transfers that wait.
pub const TRANSFER: usize = 4096;
/// The transfers for what arrives from the air, which is only looked at on every tick.
pub const FRAMES: u32 = 96;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure {
    /// The device has refused it, or the transfer has gone wrong: what the controller says.
    Transfer(u8),
    Silent,
    Nonsense,
    NoMemory,
    /// It has been unplugged.
    Gone,
}

pub type Result<T = ()> = core::result::Result<T, Failure>;

fn check(code: u32) -> Result {
    match code {
        code::DONE | code::NOTHING => Ok(()),
        code::GONE => Err(Failure::Gone),
        code::SILENT => Err(Failure::Silent),
        code::NO_MEMORY => Err(Failure::NoMemory),
        code if code >= code::REFUSED => Err(Failure::Transfer(code as u8)),
        _ => Err(Failure::Nonsense),
    }
}

/// The way to one that is plugged in.
pub struct Wire {
    handle: *mut c_void,
    pub interface: u8,
    pub outputs: usize,
    pub inputs: usize,
    /// How much fits in a packet of its first output.
    pub packet: usize,
    /// And of the last one.
    pub last_packet: usize,
    /// How long it is given to answer, in milliseconds.
    pub patience: u64,
}

// SAFETY: as with the cards of PCI.
unsafe impl Send for Wire {}

impl Wire {
    /// The first interface that `choose` wants. What comes through the first input has many transfers
    /// waiting; through the last one, `news`, if they are not the usual ones.
    pub fn open(
        found: &Found,
        news: u32,
        choose: impl Fn(&Setting) -> Option<Ends>,
    ) -> Option<Self> {
        const PATIENCE: u64 = 1000;
        // SAFETY: `collect` wants just that.
        let ((), descriptor) =
            host::gather(|to| unsafe { (host::get().describe)(found.device, to, collect) });
        let all = settings(&descriptor).into_iter();
        // Only one of them is used.
        let (one, ends) = all
            .filter(|one| one.number == 0)
            .find_map(|one| choose(&one).map(|ends| (one, ends)))?;
        let (inputs, outputs) = ends.counts();
        let waiting = |at: usize| match at {
            0 => FRAMES,
            at if at + 1 == inputs => news,
            _ => 0,
        };
        let wanted = ends.inputs.iter().chain(&ends.outputs).enumerate();
        let wanted: Vec<End> = wanted
            .map(|(at, point)| End {
                address: point.address,
                waiting: waiting(at),
            })
            .collect();
        let mut handle = null_mut();
        // SAFETY: the list and the handle last until it returns.
        let code = unsafe {
            (host::get().open_usb)(found.device, wanted.as_ptr(), wanted.len(), &mut handle)
        };
        if let Err(error) = check(code) {
            crate::say!("Wifi: el adaptador no deja usar sus extremos: {error:?}");
            return None;
        }
        let size = |point: Option<&Point>| point.map_or(0, |point| point.size().into());
        Some(Self {
            handle,
            interface: one.interface,
            outputs,
            inputs,
            packet: size(ends.outputs.first()),
            last_packet: size(ends.outputs.last()),
            patience: PATIENCE,
        })
    }

    pub fn ask(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        let mut size = data.len();
        // SAFETY: all of it lasts until it returns.
        let code = unsafe {
            let (to, patience) = (data.as_mut_ptr(), self.patience);
            (host::get().ask)(self.handle, &request, to, &mut size, patience)
        };
        check(code).map(|()| size)
    }

    pub fn put(&mut self, output: usize, data: &[u8]) -> Result {
        // SAFETY: as above.
        check(unsafe { (host::get().send)(self.handle, output, data.as_ptr(), data.len()) })
    }

    /// The next thing that has arrived, and through which one of its inputs.
    pub fn take(&mut self) -> Result<Option<(usize, Vec<u8>)>> {
        let mut input = 0;
        // SAFETY: as above, and `collect` wants just that.
        let (code, data) =
            host::gather(|to| unsafe { (host::get().take)(self.handle, &mut input, to, collect) });
        check(code)?;
        Ok((code == code::DONE).then_some((input, data)))
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        unsafe { (host::get().close_usb)(self.handle) };
    }
}
