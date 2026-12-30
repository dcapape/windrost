//! The kernel's sound streams. `winmm` also uses them.

use crate::convert::Frame;
use alloc::vec::Vec;
use comun::nt::{SoundInformation, SoundSession, Status, sound};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateSound(stream: *mut u64, frames: u32) -> Status;
    fn NtWriteSound(stream: u64, frames: *const Frame, count: u32, written: *mut u32) -> Status;
    fn NtCreateRecording(recording: *mut u64, frames: u32) -> Status;
    fn NtReadSound(recording: u64, frames: *mut Frame, most: u32, read: *mut u32) -> Status;
    fn NtControlSound(stream: u64, action: u32, value: u64) -> Status;
    fn NtQuerySound(stream: u64, information: *mut SoundInformation) -> Status;
    fn NtListSound(sessions: *mut SoundSession, most: u32, count: *mut u32) -> Status;
    fn NtClose(handle: u64) -> Status;
}

/// One that sounds, or one that records.
pub struct Stream(u64);

impl Stream {
    /// With room for that many frames.
    pub fn open(frames: u32) -> Option<Self> {
        let mut stream = 0;
        // SAFETY: the handle goes to a variable of ours.
        let status = unsafe { NtCreateSound(&mut stream, frames) };
        (status == Status::SUCCESS).then_some(Self(stream))
    }

    /// One that records, with room for that many frames.
    #[allow(dead_code)]
    pub fn record(frames: u32) -> Option<Self> {
        let mut stream = 0;
        // SAFETY: the handle goes to a variable of ours.
        let status = unsafe { NtCreateRecording(&mut stream, frames) };
        (status == Status::SUCCESS).then_some(Self(stream))
    }

    /// Adds to `target` all that has been recorded and nobody has taken yet.
    #[allow(dead_code)]
    pub fn read(&self, target: &mut Vec<Frame>) {
        const PIECE: usize = 4096;
        loop {
            let start = target.len();
            target.resize(start + PIECE, [0; 2]);
            let mut read = 0;
            // SAFETY: there is room for them.
            unsafe {
                let place = target.as_mut_ptr().add(start);
                NtReadSound(self.0, place, PIECE as u32, &mut read);
            }
            target.truncate(start + read as usize);
            if (read as usize) < PIECE {
                return;
            }
        }
    }

    /// Queues what fits and returns how much it was.
    pub fn write(&self, frames: &[Frame]) -> usize {
        let mut written = 0;
        let count = u32::try_from(frames.len()).unwrap_or(u32::MAX);
        // SAFETY: the kernel only reads those frames.
        unsafe { NtWriteSound(self.0, frames.as_ptr(), count, &mut written) };
        written as usize
    }

    fn tell(&self, action: u32, value: u64) {
        // SAFETY: the stream is ours, and it has no pointers.
        unsafe { NtControlSound(self.0, action, value) };
    }

    pub fn start(&self) {
        self.tell(sound::START, 0);
    }

    pub fn stop(&self) {
        self.tell(sound::STOP, 0);
    }

    pub fn reset(&self) {
        self.tell(sound::RESET, 0);
    }

    /// It will be set each time some of the sound is taken.
    pub fn set_event(&self, event: u64) {
        self.tell(sound::EVENT, event);
    }

    pub fn set_volume(&self, [left, right]: [u32; 2]) {
        self.tell(sound::VOLUME, left as u64 | (right as u64) << 32);
    }

    pub fn information(&self) -> SoundInformation {
        ask(self.0)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: nobody else has the handle.
        unsafe { NtClose(self.0) };
    }
}

fn ask(stream: u64) -> SoundInformation {
    let mut information = SoundInformation::default();
    // SAFETY: the answer goes to a variable of ours.
    unsafe { NtQuerySound(stream, &mut information) };
    information
}

/// The card itself.
pub fn card() -> SoundInformation {
    ask(0)
}

/// The programs that sound, or that have their own volume.
#[allow(dead_code)]
pub fn sessions() -> Vec<SoundSession> {
    let mut sessions: Vec<SoundSession> = Vec::new();
    loop {
        let mut count = 0;
        let most = sessions.len() as u32;
        // SAFETY: there is room for `most`.
        let status = unsafe { NtListSound(sessions.as_mut_ptr(), most, &mut count) };
        if status != Status::SUCCESS {
            return Vec::new();
        }
        sessions.resize(count as usize, SoundSession::default());
        if count <= most {
            return sessions;
        }
    }
}

/// Changes something of the whole mix.
#[allow(dead_code)]
pub fn set_card(action: u32, value: u64) -> bool {
    // SAFETY: it has no pointers.
    unsafe { NtControlSound(0, action, value) == Status::SUCCESS }
}
