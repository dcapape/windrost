//! Opens the pictures in another thread, so that the window goes on answering. Of an animation there
//! are only a few frames ready at a time, however long it is.

use crate::codec::{self, Pixels};
use crate::native::Window;
use pictures::animation::{Animation, Canvas};
use pictures::scale::Picture;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread;

pub struct Frame {
    pub picture: Picture,
    /// How long it is seen, if there is another one after it.
    pub milliseconds: Option<u32>,
}

pub enum Next {
    Frame(Frame),
    /// It will tell when there is one.
    NotYet,
    Failed,
    Nothing,
}

pub struct Loader {
    frames: Receiver<Option<Frame>>,
}

/// Where the frames go. When the window no longer wants them, it fails.
struct Exit {
    frames: SyncSender<Option<Frame>>,
    window: Window,
    message: u32,
    number: usize,
}

impl Exit {
    fn send(&self, frame: Option<Frame>) -> Option<()> {
        self.frames.send(frame).ok()?;
        self.window.post(self.message, self.number, 0);
        Some(())
    }
}

fn picture(pixels: Pixels) -> Picture {
    Picture::new(pixels.width, pixels.height, pixels.colors)
}

/// `None` also if nobody wants any more.
fn animate(animation: &Animation, exit: &Exit) -> Option<()> {
    let mut time = 0;
    loop {
        time += 1;
        let is_last_time = time == animation.times;
        let mut canvas = Canvas::new(animation);
        let last = animation.frames.len() - 1;
        for (at, frame) in animation.frames.iter().enumerate() {
            let own = codec::decode(&frame.file)?;
            let colors = canvas.add(frame, own.width, &own.colors);
            let is_end = is_last_time && at == last;
            exit.send(Some(Frame {
                picture: Picture::new(animation.width, animation.height, colors),
                milliseconds: (!is_end).then_some(frame.milliseconds),
            }))?;
        }
        if is_last_time {
            return Some(());
        }
    }
}

impl Loader {
    /// For each frame, the window receives that message with that number.
    pub fn start(path: PathBuf, window: Window, message: u32, number: usize) -> Self {
        const READY: usize = 2;
        let (sender, frames) = sync_channel(READY);
        let exit = Exit {
            frames: sender,
            window,
            message,
            number,
        };
        thread::spawn(move || {
            let Ok(file) = std::fs::read(&path) else {
                return exit.send(None);
            };
            if let Some(animation) = Animation::open(&file) {
                drop(file);
                // A frame that cannot be opened ends it. If it is the first one, nothing is seen.
                return animate(&animation, &exit).or_else(|| exit.send(None));
            }
            let frame = codec::decode(&file).map(|pixels| Frame {
                picture: picture(pixels),
                milliseconds: None,
            });
            exit.send(frame)
        });
        Self { frames }
    }

    pub fn next(&self) -> Next {
        match self.frames.try_recv() {
            Ok(Some(frame)) => Next::Frame(frame),
            Ok(None) => Next::Failed,
            Err(TryRecvError::Empty) => Next::NotYet,
            Err(TryRecvError::Disconnected) => Next::Nothing,
        }
    }
}
