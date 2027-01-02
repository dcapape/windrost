//! What `user32` and `gdi32` ask for.

use super::{Call, Result};
use crate::desktop::Picture;
use crate::object::Object;
use crate::window::attention;
use crate::window::composition::{self, Pane};
use crate::{
    desktop, display, input, layouts, pointer, power, process, scheduler, security, window,
};
use alloc::vec::Vec;
use comun::keyboard::{Chosen, KeyboardOptions, OPTIONS};
use comun::mouse::{self, MouseOptions, PointerLook};
use comun::nt::{Status, integrity, job};
use comun::window::operation::*;
use comun::window::{DisplayColors, Glass, NewWindow, Placement, Present, Rect, cursor};

/// No text or list from the program can be larger.
const MAXIMUM: usize = 1 << 16;
/// Enough for the image of a 4K screen.
const MAXIMUM_CLIPBOARD: usize = 40 << 20;
/// Rectangles of a window with a shape.
const MAXIMUM_REGION: usize = 1 << 14;

impl Call<'_> {
    // Specific to windrost: (operation, window, a, b, c, d)
    pub(super) fn window_control(&self) -> Result<Status> {
        let operation = self.arg(0)? as u32;
        let handle = self.arg(1)?;
        let window = handle as u32;
        let (a, b, c, d) = (self.arg(2)?, self.arg(3)?, self.arg(4)?, self.arg(5)?);
        let thread = self.thread;
        match operation {
            CREATE => {
                let new: NewWindow = self.read(a)?;
                for other in [new.parent, new.owner] {
                    self.check_window(other as u32)?;
                }
                let creation = window::Creation {
                    class: self.units(new.class as u64, new.class_length as usize)?,
                    title: self.units(new.title as u64, new.title_length as usize)?,
                    style: new.style,
                    ex_style: new.ex_style,
                    parent: new.parent as u32,
                    owner: new.owner as u32,
                    frame: new.frame,
                    client: new.client,
                };
                let window = window::create(thread, creation)?;
                self.write(b, window as u64)?;
            }
            DESTROY => window::destroy(thread, window)?,
            INFO => self.write(a, window::info(window)?)?,
            SET_STYLE => window::set_style(thread, window, a as u32, b as u32)?,
            SET_TITLE => {
                self.check_window(window)?;
                window::set_title(window, self.units(a, b as u32 as usize)?)?;
            }
            GET_TEXT => {
                let text = window::text(window, d as u32 != 0)?;
                self.write_many(a, &text[..text.len().min(b as u32 as usize)])?;
                self.write(c, text.len() as u32)?;
            }
            PLACE => window::place(thread, window, &self.read::<Placement>(a)?)?,
            PRESENT => {
                let present: Present = self.read(a)?;
                let size = (present.width, present.height);
                window::present(
                    thread,
                    window,
                    present.pixels as u64,
                    size,
                    &present.changed,
                    b as u32 != 0,
                )?;
            }
            INVALIDATE => {
                self.check_window(window)?;
                window::invalidate(window, self.optional_rect(a)?, b as u32 != 0)?;
            }
            REPAINT => {
                self.check_window(window)?;
                window::repaint(window)?;
            }
            VALIDATE => {
                self.check_window(window)?;
                window::validate(window, self.optional_rect(a)?)?;
            }
            GET_MESSAGE => {
                let range = (b as u32, c as u32);
                let found = window::get_message(thread, handle, range, d as u32)?;
                self.write(a, found)?;
            }
            POST if window == window::BROADCAST => {
                for window in window::children(0)? {
                    if self.check_message(window, a as u32, b).is_ok() {
                        // It may no longer be there.
                        let _ = window::post(window, a as u32, b, c);
                    }
                }
            }
            POST => {
                self.check_message(window, a as u32, b)?;
                window::post(window, a as u32, b, c)?;
            }
            POST_THREAD => {
                let target = a as u32 as u64;
                if let Some(target) = scheduler::find(target) {
                    // As in Windows, those of several users in the same desktop do talk.
                    security::require(target.process.level())?;
                }
                window::post_thread(target, b as u32, c, d)?;
            }
            SEND => {
                self.check_message(window, a as u32, b)?;
                let id = window::send(thread, window, a as u32, b, c)?;
                self.write(d, id)?;
            }
            AWAIT_REPLY => {
                let forever = b as u32 == u32::MAX;
                let until = (!forever).then(|| scheduler::deadline(b as u32 as u64));
                self.write(c, window::await_reply(thread, a, until)?)?;
            }
            REPLY => window::reply(thread, a, b),
            SET_TIMER => window::set_timer(thread, window, a, b as u32 as u64, c)?,
            KILL_TIMER => window::kill_timer(thread, window, a)?,
            SET_FOCUS => window::set_focus(thread, window)?,
            SET_FOREGROUND => {
                // Whoever is at the computer would type for someone else without noticing.
                self.check_guard()?;
                let old = window::set_foreground(thread, window)?;
                self.write(a, old as u64)?;
            }
            SET_CAPTURE => window::set_capture(thread, window)?,
            STATE => self.write(a, window::state(thread))?,
            KEYS => {
                let now = b as u32 != 0;
                // What is typed for someone of a higher level is not for this one.
                let keys = match now
                    && self
                        .check_window(window::state(thread).foreground as u32)
                        .is_err()
                {
                    true => [0; 256],
                    false => window::keys(thread, now),
                };
                self.write(a, keys)?;
            }
            SET_CURSOR => window::set_cursor(a as u32),
            MOVE_CURSOR => {
                self.check_guard()?;
                window::move_cursor(a as i32, b as i32);
            }
            CHILDREN => {
                let children = window::children(window)?;
                let handles: Vec<u64> = children.iter().map(|&w| w as u64).collect();
                self.write_many(a, &handles[..handles.len().min(b as u32 as usize)])?;
                self.write(c, handles.len() as u32)?;
            }
            FROM_POINT => self.write(c, window::from_point(a as i32, b as i32) as u64)?,
            QUEUE => {
                let object = Object::Messages(window::signal(thread));
                let handle = self.process.handles.lock().insert(object, false)?;
                self.write(a, handle)?;
            }
            CHARACTER => self.write(b, window::character(thread, a) as u32)?,
            TRACK => window::track(thread, window, a as u32 != 0)?,
            SET_LAYER => window::set_layer(thread, window, a as u32, b as u32, c as u32)?,
            QUIT => window::quit(thread, a),
            SET_PARENT => {
                self.check_window(a as u32)?;
                window::set_parent(thread, window, a as u32)?;
            }
            SET_CLIPBOARD => {
                self.check_job(comun::nt::job::NO_WRITE_CLIPBOARD)?;
                let length = c as usize;
                if length > MAXIMUM_CLIPBOARD {
                    return Err(Status::NO_MEMORY);
                }
                let mut data = alloc::vec![0; length];
                self.process.space.lock().read(b, &mut data)?;
                window::set_clipboard(a as u32, data);
            }
            GET_CLIPBOARD => {
                self.check_job(comun::nt::job::NO_READ_CLIPBOARD)?;
                let data = window::clipboard(a as u32).ok_or(Status::NOT_FOUND)?;
                let count = data.len().min(c as usize);
                self.process.space.lock().write(b, &data[..count])?;
                self.write(d, data.len() as u32)?;
            }
            CLIPBOARD_FORMATS => {
                let (formats, changes) = window::clipboard_formats();
                self.write_many(a, &formats[..formats.len().min(b as u32 as usize)])?;
                self.write(c, formats.len() as u32)?;
                self.write(d, changes)?;
            }
            SET_MARGIN => window::set_margin(thread, window, a as i32)?,
            CLIPBOARD_VIEWER => {
                self.check_window(window::clipboard_viewer_now())?;
                let old = window::clipboard_viewer((b as u32 != 0).then_some(window))?;
                self.write(a, old as u64)?;
            }
            // Whom it reaches is seen on the way: nobody of a higher level.
            MOUSE => {
                security::require(integrity::MEDIUM)?;
                self.check_guard()?;
                input::pretend_mouse(thread.id, a as u32, (b as i32, c as i32), d as i32);
            }
            IS_HUNG => self.write(a, window::is_hung(window)? as u32)?,
            KEY => {
                security::require(integrity::MEDIUM)?;
                self.check_guard()?;
                input::pretend_key(thread.id, a as u8, b as u16, c as u32);
            }
            WORK_AREA => {
                let new = if b as u32 != 0 {
                    security::require(integrity::MEDIUM)?;
                    Some(self.read(a)?)
                } else {
                    None
                };
                self.write(a, window::work_area(thread, new))?;
            }
            LOW_HOOK => {
                // They see what is typed for everyone, except for those of a higher level.
                if b as u32 != 0 {
                    security::require(integrity::MEDIUM)?;
                }
                window::set_low_hook(thread, a as u32, b as u32 != 0)?;
            }
            SYSTEM_CURSOR if window == cursor::NONE => {
                security::require(integrity::MEDIUM)?;
                window::restore_cursors();
            }
            CURSOR_IMAGE | SYSTEM_CURSOR => {
                // With one of the system, the window is which one.
                let instead_of = (operation == SYSTEM_CURSOR).then_some(window);
                if instead_of.is_some() {
                    security::require(integrity::MEDIUM)?;
                }
                let (width, height) = (b as u32 as i32, (b >> 32) as i32);
                let allowed = 1..=window::LARGEST_CURSOR;
                if !allowed.contains(&width) || !allowed.contains(&height) {
                    return Err(Status::INVALID_PARAMETER);
                }
                const MOST: u64 = 1024;
                let [frames, steps, count]: [u64; 3] = match d {
                    0 => [1, 0, 0],
                    _ => self.read(d)?,
                };
                let area = (width * height) as u64;
                if !(1..=MOST).contains(&frames)
                    || count > MOST
                    || frames * area > (window::LARGEST_CURSOR.pow(2) * 64) as u64
                {
                    return Err(Status::INVALID_PARAMETER);
                }
                let steps: Vec<[u32; 2]> = self.read_many(steps, count as usize)?;
                if steps.iter().any(|step| step[0] as u64 >= frames) {
                    return Err(Status::INVALID_PARAMETER);
                }
                let pixels = self.read_many(a, (frames * area) as usize)?;
                let hot = (c as i32, (c >> 32) as i32);
                let picture = Picture {
                    pixels,
                    size: (width, height),
                    hot,
                    steps,
                };
                window::set_cursor_image(picture, instead_of)?;
            }
            SET_REGION => {
                let region = match (c as u32 != 0, b as u32 as usize) {
                    (false, _) => None,
                    (true, 0) => Some(Vec::new()),
                    (true, count @ 1..=MAXIMUM_REGION) => Some(self.read_many(a, count)?),
                    _ => return Err(Status::INVALID_PARAMETER),
                };
                window::set_region(thread, window, region)?;
            }
            ADD_HOT_KEY => {
                // With one for each key, it would find out what is typed.
                security::require(integrity::MEDIUM)?;
                window::add_hot_key(thread, window, a as u32, b as u32, c as u16)?;
            }
            REMOVE_HOT_KEY => window::remove_hot_key(thread, window, a as u32)?,
            DISPLAY_MODES => {
                let (mode, sizes) = display::modes();
                self.write(a, mode)?;
                self.write_many(b, &sizes[..sizes.len().min(c as u32 as usize)])?;
                self.write(d, sizes.len() as u32)?;
            }
            SET_DISPLAY_MODE => {
                security::require(integrity::MEDIUM)?;
                let mode = match a {
                    0 => None,
                    _ => Some(self.read(a)?),
                };
                display::set_mode(self.process.id, mode, b as u32)?;
            }
            DISPLAY_COLORS => self.write(a, display::colors())?,
            SET_DISPLAY_COLORS => {
                security::require(integrity::MEDIUM)?;
                display::set_colors(self.read::<DisplayColors>(a)?)?;
            }
            DISPLAY_RAMP => {
                let ramp = display::ramp().ok_or(Status::NOT_FOUND)?;
                self.write_many(a, &ramp)?;
            }
            SET_DISPLAY_RAMP => {
                security::require(integrity::MEDIUM)?;
                display::set_ramp(self.read_many(a, 3 * 256)?);
            }
            KEYBOARDS => {
                let (all, used) = layouts::list();
                self.write_many(a, &all[..all.len().min(b as u32 as usize)])?;
                self.write(c, all.len() as u32)?;
                self.write(d, used as u32)?;
            }
            SET_KEYBOARDS => {
                security::require(integrity::MEDIUM)?;
                const MOST: usize = 256;
                let count = (b as u32 as usize).min(MOST);
                layouts::set(&self.read_many::<Chosen>(a, count)?, c as u32 as usize)?;
            }
            KEYBOARD_LAYOUT => {
                let words = layouts::layout(a as u32)?;
                self.write_many(b, &words[..words.len().min(c as u32 as usize)])?;
                self.write(d, words.len() as u32)?;
            }
            USE_KEYBOARD => layouts::switch(a as u32)?,
            KEYBOARD_OPTIONS => self.write_many(a, &layouts::options().numbers())?,
            SET_KEYBOARD_OPTIONS => {
                security::require(integrity::MEDIUM)?;
                let numbers = self.read_many(a, OPTIONS)?;
                let numbers = *numbers.first_chunk().ok_or(Status::INVALID_PARAMETER)?;
                layouts::set_options(KeyboardOptions::from_numbers(numbers))?;
            }
            MOUSE_OPTIONS => self.write_many(a, &pointer::options().numbers())?,
            SET_MOUSE_OPTIONS => {
                security::require(integrity::MEDIUM)?;
                let numbers = self.read_many(a, mouse::OPTIONS)?;
                let numbers = *numbers.first_chunk().ok_or(Status::INVALID_PARAMETER)?;
                pointer::set_options(MouseOptions::from_numbers(numbers))?;
            }
            POINTER_LOOK => self.write_many(a, &pointer::look().numbers())?,
            SET_POINTER_LOOK => {
                security::require(integrity::MEDIUM)?;
                let numbers = self.read_many(a, mouse::LOOK)?;
                let numbers = *numbers.first_chunk().ok_or(Status::INVALID_PARAMETER)?;
                pointer::set_look(PointerLook::from_numbers(numbers))?;
            }
            END => {
                self.check_job(job::NO_EXIT_WINDOWS)?;
                security::require(integrity::MEDIUM)?;
                power::order(a as u32, b as u32 != 0)?;
            }
            SCREEN_PIXELS => {
                // What the guardian asks is only for whoever is at the computer.
                self.check_guard()?;
                let area: Rect = self.read(b)?;
                let pixels = window::screen_pixels(&area).ok_or(Status::INVALID_PARAMETER)?;
                // SAFETY: they are numbers, which can be seen as bytes.
                let bytes = unsafe {
                    core::slice::from_raw_parts(pixels.as_ptr().cast(), size_of_val(&pixels[..]))
                };
                self.process.space.lock().write(a, bytes)?;
            }
            WATCH_ATTENTION => {
                security::require(integrity::SYSTEM)?;
                attention::watch(thread, window)?;
            }
            ASK_ATTENTION => {
                security::require(integrity::SYSTEM)?;
                attention::ask()?;
            }
            WAIT_COMPOSITION => desktop::wait_composition(),
            COMPOSITION => self.write(a, desktop::composition())?,
            SET_GLASS => {
                let pane = match a {
                    0 => None,
                    _ => Some(self.pane(&self.read(a)?)?),
                };
                composition::set_glass(thread, window, pane)?;
            }
            SET_CLOAK => composition::set_cloak(thread, window, a as u32 != 0)?,
            IS_CLOAKED => self.write(a, composition::is_cloaked(window)? as u32)?,
            ADD_THUMBNAIL => {
                let id = composition::add_thumbnail(thread, window, a as u32)?;
                self.write(b, id)?;
            }
            SET_THUMBNAIL => composition::set_thumbnail(thread, a, &self.read(b)?)?,
            REMOVE_THUMBNAIL => composition::remove_thumbnail(thread, a)?,
            THUMBNAIL_SIZE => self.write(b, composition::thumbnail_size(thread, a)?)?,
            QUEUE_STATUS => self.write(a, window::queue_status(thread))?,
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    /// The frame that a program wants behind its client area.
    fn pane(&self, glass: &Glass) -> Result<Pane> {
        /// The top of a frame is never as tall.
        const TALLEST: u32 = 128;
        const WIDEST: u32 = 8192;
        let (width, height) = (glass.strip_width, glass.strip_height);
        if width > WIDEST || height > TALLEST {
            return Err(Status::INVALID_PARAMETER);
        }
        Ok(Pane {
            margins: glass.margins,
            color: glass.color & 0xFF_FFFF,
            is_clear: glass.is_clear != 0,
            strip: self.read_many(glass.strip as u64, (width * height) as usize)?,
            strip_size: (width as i32, height as i32),
        })
    }

    /// Fails if that window belongs to a process of a higher level.
    fn check_window(&self, window: u32) -> Result {
        let level = self.thread.level();
        if level >= integrity::HIGH || window == 0 {
            // The only ones above are those of the guardian.
            return match level < integrity::SYSTEM && window::is_of_guard(window) {
                true => Err(Status::ACCESS_DENIED),
                false => Ok(()),
            };
        }
        let owner = window::info(window)?.process as u64;
        match process::find(owner) {
            Some(owner) => security::require(owner.level()),
            None => Ok(()),
        }
    }

    /// Fails while the guardian of the keys is asking something: only whoever is at the computer can
    /// answer it.
    fn check_guard(&self) -> Result {
        match self.thread.level() < integrity::SYSTEM && window::is_guarded() {
            true => Err(Status::ACCESS_DENIED),
            false => Ok(()),
        }
    }

    /// The same, for giving it a message. The one that does nothing always arrives: it is used to
    /// find out whether someone answers. Those of a higher level can also be asked for their icon
    /// and, by the desktop, which is a program like the others, be shown, hidden or closed as with
    /// the buttons of their title.
    fn check_message(&self, window: u32, message: u32, wparam: u64) -> Result {
        const NULL: u32 = 0;
        const CLOSE: u32 = 0x10;
        const GET_ICON: u32 = 0x7F;
        const SYSTEM_COMMAND: u32 = 0x112;
        /// Minimize, maximize, close and restore.
        const COMMANDS: [u64; 4] = [0xF020, 0xF030, 0xF060, 0xF120];
        /// `notice::SHOW` in `user32`, with the same in the numbers of `ShowWindow`.
        const SHOW: u32 = 0x0001_0004;
        const SHOWN: [u64; 5] = [2, 3, 6, 7, 9];
        if message == NULL {
            return Ok(());
        }
        let checked = self.check_window(window);
        if checked.is_ok() || self.thread.level() < integrity::MEDIUM || window::is_of_guard(window)
        {
            return checked;
        }
        let is_harmless = match message {
            CLOSE | GET_ICON => true,
            SYSTEM_COMMAND => COMMANDS.contains(&wparam),
            SHOW => {
                const VISIBLE: u32 = 0x1000_0000;
                SHOWN.contains(&wparam) && window::info(window)?.style & VISIBLE != 0
            }
            _ => false,
        };
        match is_harmless {
            true => Ok(()),
            false => checked,
        }
    }

    fn units(&self, address: u64, count: usize) -> Result<Vec<u16>> {
        match count {
            0 => Ok(Vec::new()),
            1..=MAXIMUM => self.read_many(address, count),
            _ => Err(Status::INVALID_PARAMETER),
        }
    }

    fn optional_rect(&self, address: u64) -> Result<Option<Rect>> {
        match address {
            0 => Ok(None),
            _ => self.read(address).map(Some),
        }
    }
}
