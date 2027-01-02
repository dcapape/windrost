//! Windows: where they are, what is visible, and the messages each thread receives.
//!
//! The kernel does not call programs. It leaves the messages in the queue of the thread that owns
//! the window, and `user32` collects them and calls its function.

pub mod attention;
pub mod composition;

use crate::console::Shared;
use crate::desktop::{self, Canvas, Picture, Pointer};
use crate::keyboard::Switch;
use crate::layouts;
use crate::memory::heap;
use crate::picture;
use crate::pointer;
use crate::process::UserThread;
use crate::scheduler;
use crate::sync::Mutex;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use composition::{Pane, Thumbnail};
use comun::nt::console::{
    ENHANCED, InputRecord, LEFT_ALT, LEFT_CONTROL, RIGHT_ALT, RIGHT_CONTROL, SHIFT,
};
use comun::nt::{Status, integrity};
use comun::window::{
    ACTIVATED, CAPTURE_LOST, DEACTIVATED, InputState, LOW_KEY, LOW_MOUSE, Message, Placement, Rect,
    Retrieved, WindowInfo, cursor, message, operation, style, with_key,
};
use core::mem::take;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

type Result<T = ()> = core::result::Result<T, Status>;

/// As in Windows: from here on, messages are rejected.
const MAX_POSTED: usize = 10_000;
const MAX_WINDOWS: usize = 4096;
const MAX_SIZE: i32 = 8192;
/// Milliseconds in each tick.
const TICK_MS: u64 = 1000 / scheduler::TICKS_PER_SECOND;

mod key {
    pub const LEFT_BUTTON: usize = 0x01;
    pub const RIGHT_BUTTON: usize = 0x02;
    pub const MIDDLE_BUTTON: usize = 0x04;
    pub const TAB: u16 = 0x09;
    pub const SHIFT: u16 = 0x10;
    pub const CONTROL: u16 = 0x11;
    pub const MENU: u16 = 0x12;
    pub const SPACE: u16 = 0x20;
    pub const F4: u16 = 0x73;
    pub const F10: u16 = 0x79;
    pub const LEFT_WINDOWS: u16 = 0x5B;
    pub const RIGHT_WINDOWS: u16 = 0x5C;
    /// The ones for each side: left and, adding one, right.
    pub const LEFT_SHIFT: usize = 0xA0;
    pub const LEFT_CONTROL: usize = 0xA2;
    pub const LEFT_MENU: usize = 0xA4;
}

/// Notifies a thread that it has something in its queue.
pub struct Signal {
    ready: AtomicBool,
    /// Tick at which the thread last looked at its queue.
    seen: AtomicU64,
}

impl Signal {
    pub fn key(&self) -> usize {
        &raw const self.ready as usize
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Relaxed)
    }

    /// The thread has just handled its queue or waited for it.
    pub fn touch(&self) {
        self.seen.store(scheduler::ticks(), Relaxed);
    }

    fn set(&self) {
        self.ready.store(true, Relaxed);
        scheduler::wake(self.key());
    }
}

struct Window {
    handle: u32,
    thread: u64,
    process: u64,
    /// That of its process, see `security`.
    level: u32,
    parent: u32,
    owner: u32,
    /// Of the guardian of the keys: what it asks is only answered by whoever is at the computer.
    is_guard: bool,
    /// From top to bottom.
    children: Vec<u32>,
    /// Relative to the parent's client area.
    frame: Rect,
    /// Relative to the window's corner.
    client: Rect,
    style: u32,
    ex_style: u32,
    class: Vec<u16>,
    title: Vec<u16>,
    /// What is visible of the window. It measures the same as `size`.
    pixels: Vec<u32>,
    size: (i32, i32),
    /// The program has not drawn anything yet. If it has no children either, it is not shown.
    blank: bool,
    /// The console shown in its client area.
    console: Option<Shared>,
    layer: Layer,
    margin: i32,
    /// If it has a shape, what is visible of it, relative to the window's corner.
    region: Option<Vec<Rect>>,
    /// Relative to the client area.
    update: Rect,
    erase: bool,
    /// Wants a `WM_PAINT` even if it has nothing left to draw.
    repaint: bool,
    /// The frame goes into its client area.
    pane: Option<Box<Pane>>,
    /// It is not seen, and has not been told.
    is_cloaked: bool,
}

#[derive(Clone, Copy)]
struct Layer {
    flags: u32,
    alpha: u32,
    key: u32,
}

impl Layer {
    const OPAQUE: Self = Self {
        flags: 0,
        alpha: 255,
        key: 0,
    };
}

/// A system-wide hotkey.
struct HotKey {
    thread: u64,
    /// Zero if it is for the thread.
    window: u32,
    id: u32,
    /// The keys that go with it.
    with: u32,
    key: u16,
}

#[derive(Clone, Copy)]
struct Timer {
    window: u32,
    id: u64,
    function: u64,
    period: u64,
    next: u64,
    due: bool,
}

struct Sent {
    message: Message,
    reply: u64,
}

/// A thread that sees everyone's keyboard or mouse before anybody else.
struct LowHook {
    /// `LOW_KEY` o `LOW_MOUSE`.
    kind: u32,
    thread: u64,
    /// It is not told what is for windows of a higher one.
    level: u32,
    /// The last thing it was asked, if it did not answer in time.
    late: Option<u64>,
}

struct Reply {
    signal: Arc<Signal>,
    /// Who must answer.
    thread: u64,
    result: Option<Result<u64>>,
}

struct Queue {
    signal: Arc<Signal>,
    sent: VecDeque<Sent>,
    system: VecDeque<Message>,
    posted: VecDeque<Message>,
    /// From the keyboard and the mouse, with their character.
    input: VecDeque<(Message, u16)>,
    /// Characters of the last keys delivered.
    characters: VecDeque<(u64, u16)>,
    timers: Vec<Timer>,
    quit: Option<u64>,
    keys: [u8; 256],
    focus: u32,
    active: u32,
    /// Window to notify when the mouse leaves.
    tracked: u32,
}

impl Queue {
    fn new() -> Self {
        Self {
            signal: Arc::new(Signal {
                ready: AtomicBool::new(false),
                seen: AtomicU64::new(scheduler::ticks()),
            }),
            sent: VecDeque::new(),
            system: VecDeque::new(),
            posted: VecDeque::new(),
            input: VecDeque::new(),
            characters: VecDeque::new(),
            timers: Vec::new(),
            quit: None,
            keys: [0; 256],
            focus: 0,
            active: 0,
            tracked: 0,
        }
    }
}

struct Desktop {
    canvas: Canvas,
    slots: Vec<(u16, Option<Box<Window>>)>,
    /// Main windows, from top to bottom. The topmost ones go first.
    top: Vec<u32>,
    queues: BTreeMap<u64, Queue>,
    replies: BTreeMap<u64, Reply>,
    next_reply: u64,
    /// Main window that receives the keyboard. Zero is the console.
    foreground: u32,
    /// The console covers the windows, because it was switched to with Alt+Tab.
    console_on_top: bool,
    capture: u32,
    /// Last window the mouse was in.
    hovered: u32,
    pointer: (i32, i32),
    shape: Pointer,
    /// Which of those of the system has been asked for: `CUSTOM` if it is a picture of a program.
    kind: u32,
    /// The pictures that take the place of some of the system.
    replaced: BTreeMap<u32, Arc<Picture>>,
    /// Which step it is at, if it is animated, and the tick at which it moves to the next.
    step: usize,
    next_step: u64,
    keys: [u8; 256],
    /// Order of the windows when Alt+Tab started being pressed, and which one it is at.
    switching: Option<(Vec<u32>, usize)>,
    /// The Alt that is pressed is also Control.
    has_alt_gr: bool,
    clipboard: Vec<(u32, Vec<u8>)>,
    clipboard_changes: u32,
    /// The window that is told about the changes.
    clipboard_viewer: u32,
    /// The last ones set, at the end: they are the first to find out.
    low_hooks: Vec<LowHook>,
    hot_keys: Vec<HotKey>,
    /// What the bars leave free, and the process that said so.
    work: Option<(Rect, u64)>,
    thumbnails: Vec<Thumbnail>,
    /// The number of the last one.
    last_thumbnail: u64,
    /// The window that is told of Ctrl+Alt+Del.
    attention: u32,
}

static DESKTOP: Mutex<Desktop> = Mutex::new(Desktop {
    canvas: Canvas::EMPTY,
    slots: Vec::new(),
    top: Vec::new(),
    queues: BTreeMap::new(),
    replies: BTreeMap::new(),
    next_reply: 1,
    foreground: 0,
    console_on_top: false,
    capture: 0,
    hovered: 0,
    pointer: (0, 0),
    shape: Pointer::Hidden,
    kind: cursor::NONE,
    replaced: BTreeMap::new(),
    step: 0,
    next_step: u64::MAX,
    keys: [0; 256],
    switching: None,
    has_alt_gr: false,
    clipboard: Vec::new(),
    clipboard_changes: 0,
    clipboard_viewer: 0,
    low_hooks: Vec::new(),
    hot_keys: Vec::new(),
    work: None,
    thumbnails: Vec::new(),
    last_thumbnail: 0,
    attention: 0,
});

/// There is some hook of those that see everyone's input.
static HOOKED: AtomicBool = AtomicBool::new(false);

/// There is some hotkey, which also works without windows.
static HAS_HOT_KEYS: AtomicBool = AtomicBool::new(false);

/// There is some window: if not, the keys go straight to the console.
static IN_USE: AtomicBool = AtomicBool::new(false);

pub fn init(canvas: Canvas) {
    let mut desktop = DESKTOP.lock();
    desktop.pointer = (canvas.width / 2, canvas.height / 2);
    desktop.canvas = canvas;
}

/// Changes something of how the screen is composed, while nobody is composing it.
pub fn change_canvas(change: impl FnOnce(&mut Canvas) -> Result) -> Result {
    let mut desktop = DESKTOP.lock();
    let before = (desktop.canvas.width, desktop.canvas.height);
    let result = change(&mut desktop.canvas);
    let Canvas { width, height, .. } = desktop.canvas;
    if before != (width, height) {
        // Whoever reserved a part of it will do so again.
        desktop.work = None;
        let (x, y) = desktop.pointer;
        desktop.pointer = (x.clamp(0, width - 1), y.clamp(0, height - 1));
    }
    desktop::damage(desktop.canvas.bounds());
    result
}

/// Tells all the main windows the new size of the screen.
pub fn display_changed(width: u32, height: u32) {
    const DISPLAY_CHANGE: u32 = 0x7E;
    const BITS: u64 = 32;
    let mut desktop = DESKTOP.lock();
    let size = pack(width as i32, height as i32);
    for window in desktop.top.clone() {
        let message = desktop.message(window, DISPLAY_CHANGE, BITS, size);
        // Whoever has its queue full finds out some other way.
        _ = desktop.post(window, message);
    }
}

/// Tells all the main windows that the drives are no longer the same.
pub fn drives_changed() {
    const DEVICE_CHANGE: u32 = 0x219;
    const NODES_CHANGED: u64 = 7;
    let mut desktop = DESKTOP.lock();
    for window in desktop.top.clone() {
        let message = desktop.message(window, DEVICE_CHANGE, NODES_CHANGED, 0);
        _ = desktop.post(window, message);
    }
}

fn now() -> u32 {
    (scheduler::ticks() * TICK_MS) as u32
}

fn pack(x: i32, y: i32) -> u64 {
    (y as u16 as u64) << 16 | x as u16 as u64
}

impl Desktop {
    fn find(&self, handle: u32) -> Option<&Window> {
        let slot = self.slots.get((handle & 0xFFFF) as usize / 2)?;
        let window = slot.1.as_deref()?;
        (window.handle == handle).then_some(window)
    }

    fn window(&self, handle: u32) -> Result<&Window> {
        self.find(handle).ok_or(Status::INVALID_HANDLE)
    }

    fn window_mut(&mut self, handle: u32) -> Result<&mut Window> {
        let slot = self.slots.get_mut((handle & 0xFFFF) as usize / 2);
        slot.and_then(|slot| slot.1.as_deref_mut())
            .filter(|window| window.handle == handle)
            .ok_or(Status::INVALID_HANDLE)
    }

    /// A window the thread can change: its process must have created it.
    fn owned(&mut self, thread: &UserThread, handle: u32) -> Result<&mut Window> {
        let window = self.window_mut(handle)?;
        match window.process == thread.process.id {
            true => Ok(window),
            false => Err(Status::ACCESS_DENIED),
        }
    }

    fn queue(&mut self, thread: u64) -> &mut Queue {
        self.queues.entry(thread).or_insert_with(Queue::new)
    }

    fn queue_of(&mut self, handle: u32) -> Option<&mut Queue> {
        let thread = self.find(handle)?.thread;
        self.queues.get_mut(&thread)
    }

    /// Corner of a window's client area on the screen.
    fn client_origin(&self, handle: u32) -> (i32, i32) {
        match self.find(handle) {
            Some(window) => {
                let frame = self.frame(window);
                (
                    frame.left + window.client.left,
                    frame.top + window.client.top,
                )
            }
            None => (0, 0),
        }
    }

    /// Where it is on the screen.
    fn frame(&self, window: &Window) -> Rect {
        let (x, y) = match window.parent {
            0 => (0, 0),
            parent => self.client_origin(parent),
        };
        window.frame.offset(x, y)
    }

    fn client(&self, window: &Window) -> Rect {
        let frame = self.frame(window);
        window.client.offset(frame.left, frame.top)
    }

    /// What is visible of it if nothing covers it: what fits in the ones that contain it.
    fn visible_area(&self, window: &Window) -> Rect {
        if !self.is_visible(window) || self.is_cloaked(window) {
            return Rect::default();
        }
        let mut area = self.frame(window).intersect(&self.canvas.bounds());
        let mut parent = window.parent;
        while let Some(window) = self.find(parent) {
            area = area.intersect(&self.client(window));
            parent = window.parent;
        }
        area
    }

    fn is_visible(&self, window: &Window) -> bool {
        let mut current = window;
        loop {
            if current.style & style::VISIBLE == 0 || current.style & style::MINIMIZED != 0 {
                return false;
            }
            match self.find(current.parent) {
                Some(parent) => current = parent,
                None => return true,
            }
        }
    }

    fn is_inside(&self, handle: u32, outer: u32) -> bool {
        let mut handle = handle;
        loop {
            if handle == outer {
                return true;
            }
            match self.find(handle) {
                Some(window) if window.parent != 0 => handle = window.parent,
                _ => return false,
            }
        }
    }

    fn redraw(&self, handle: u32) {
        if let Some(window) = self.find(handle) {
            desktop::damage(self.visible_area(window));
        }
        self.redraw_thumbnails(handle);
    }

    fn siblings(&mut self, parent: u32) -> &mut Vec<u32> {
        match self.window(parent) {
            Ok(_) => &mut self.window_mut(parent).expect("existe").children,
            Err(_) => &mut self.top,
        }
    }

    /// Places a window among its siblings.
    fn insert(&mut self, handle: u32, after: u64) {
        let Some(window) = self.find(handle) else {
            return;
        };
        let (parent, topmost) = (window.parent, window.ex_style & style::EX_TOPMOST != 0);
        let is_guard = window.is_guard && parent == 0;
        self.siblings(parent).retain(|&other| other != handle);
        let siblings = match parent {
            0 => &self.top,
            _ => &self.find(parent).expect("existe").children,
        };
        let is_topmost = |&&other: &&u32| {
            self.find(other)
                .is_some_and(|w| w.is_guard || w.ex_style & style::EX_TOPMOST != 0)
        };
        let has_guard = |&&other: &&u32| self.find(other).is_some_and(|w| w.is_guard);
        let (guards, pinned) = match parent {
            0 => (
                siblings.iter().take_while(has_guard).count(),
                siblings.iter().take_while(is_topmost).count(),
            ),
            _ => (0, 0),
        };
        let count = siblings.len();
        // The topmost ones always stay above the others, and nothing covers the guardian.
        let allowed = match (is_guard, topmost) {
            (true, _) => 0..=guards,
            (_, true) => guards..=pinned,
            _ => pinned..=count,
        };
        let at = match after {
            Placement::TOP | Placement::TOPMOST | Placement::NOT_TOPMOST => 0,
            Placement::BOTTOM => count,
            other => siblings
                .iter()
                .position(|&sibling| sibling as u64 == other)
                .map_or(0, |at| at + 1),
        };
        let at = at.clamp(*allowed.start(), *allowed.end());
        self.siblings(parent).insert(at, handle);
    }

    /// Whether a point of the screen falls in the window, without what its shape cuts out.
    fn is_over(&self, window: &Window, x: i32, y: i32) -> bool {
        let frame = self.frame(window);
        let region = window.region.as_ref();
        frame.contains(x, y)
            && region.is_none_or(|region| {
                let (x, y) = (x - frame.left, y - frame.top);
                region.iter().any(|part| part.contains(x, y))
            })
    }

    /// The innermost window at a point of the screen.
    fn at(&self, x: i32, y: i32) -> u32 {
        if self.console_on_top {
            return 0;
        }
        let mut list = &self.top;
        let mut found = 0;
        'inside: loop {
            for &handle in list {
                let Some(window) = self.find(handle) else {
                    continue;
                };
                if window.style & style::VISIBLE != 0
                    && window.style & style::MINIMIZED == 0
                    && window.ex_style & style::EX_TRANSPARENT == 0
                    && !window.is_cloaked
                    && self.is_over(window, x, y)
                    && (window.style & style::DISABLED == 0 || found == 0)
                {
                    found = handle;
                    if self.client(window).contains(x, y) && window.style & style::DISABLED == 0 {
                        list = &window.children;
                        continue 'inside;
                    }
                    return found;
                }
            }
            return found;
        }
    }

    fn compose(&mut self, area: &Rect) {
        let mut canvas = core::mem::replace(&mut self.canvas, Canvas::EMPTY);
        let pointer = (&self.shape, self.pointer, self.step);
        desktop::compose(&mut canvas, area, pointer, |canvas, area| {
            self.draw_all(canvas, area);
        });
        self.canvas = canvas;
    }

    /// Draws the console and the windows.
    fn draw_all(&self, canvas: &mut Canvas, area: &Rect) {
        Shared::MAIN.copy_to(canvas, (0, 0), area);
        if !self.console_on_top {
            for &handle in self.top.iter().rev() {
                self.draw(canvas, handle, (0, 0), area);
                self.draw_thumbnails(canvas, handle, area);
            }
        }
    }

    fn screen_pixels(&mut self, area: &Rect) -> Option<Vec<u32>> {
        let bounds = self.canvas.bounds();
        if area.is_empty() || area.intersect(&bounds) != *area {
            return None;
        }
        let mut pixels = Vec::new();
        let count = area.width() as usize * area.height() as usize;
        pixels.try_reserve_exact(count).ok()?;
        let mut canvas = core::mem::replace(&mut self.canvas, Canvas::EMPTY);
        // It is drawn again: what has just changed may not be on the canvas yet, and the pointer is.
        self.draw_all(&mut canvas, area);
        for row in area.top..area.bottom {
            let from = (row * canvas.width + area.left) as usize;
            let line = &canvas.pixels[from..from + area.width() as usize];
            // The spare byte is whatever each window had.
            pixels.extend(line.iter().map(|pixel| pixel & 0xFF_FFFF));
        }
        self.canvas = canvas;
        // The screen has not been touched, but the canvas has lost the pointer.
        desktop::damage(
            self.shape
                .area(self.pointer.0, self.pointer.1)
                .intersect(area),
        );
        Some(pixels)
    }

    fn draw(&self, canvas: &mut Canvas, handle: u32, (x, y): (i32, i32), area: &Rect) {
        let Some(window) = self.find(handle) else {
            return;
        };
        let is_hidden = window.style & style::VISIBLE == 0 || window.is_cloaked;
        if is_hidden || window.style & style::MINIMIZED != 0 {
            return;
        }
        let frame = window.frame.offset(x, y);
        let Some(region) = &window.region else {
            return self.draw_part(canvas, window, frame, area);
        };
        for part in region {
            let part = part.offset(frame.left, frame.top).intersect(area);
            if !part.is_empty() {
                self.draw_part(canvas, window, frame, &part);
            }
        }
    }

    /// Draws what falls in `area` of a window and its children.
    fn draw_part(&self, canvas: &mut Canvas, window: &Window, frame: Rect, area: &Rect) {
        let (width, height) = window.size;
        let shown = frame
            .intersect(area)
            .intersect(&Rect::sized(frame.left, frame.top, width, height))
            .intersect(&Rect {
                left: frame.left + window.margin,
                right: frame.right - window.margin,
                bottom: frame.bottom - window.margin,
                ..frame
            });
        if shown.is_empty() {
            return;
        }
        let corner = (frame.left, frame.top);
        let Layer { flags, alpha, key } = window.layer;
        if window.blank && window.children.is_empty() {
            return;
        }
        if flags == 0 {
            match &window.pane {
                Some(pane) => pane.draw(canvas, window, frame, &shown),
                None => canvas.copy(&window.pixels, width, corner, &shown),
            }
        } else {
            canvas.blend(&window.pixels, width, corner, &shown, |over, under| {
                if flags & operation::LAYER_KEY != 0 && over & 0xFF_FFFF == key {
                    return under;
                }
                if flags & operation::LAYER_PIXELS != 0 {
                    return desktop::over_with_alpha(over, under, alpha);
                }
                desktop::mix(over, under, alpha)
            });
        }
        let client = window.client.offset(frame.left, frame.top);
        let area = area.intersect(&client);
        if !area.is_empty() {
            if let Some(console) = &window.console {
                console.copy_to(canvas, (client.left, client.top), &area.intersect(&shown));
            }
            for &child in window.children.iter().rev() {
                self.draw(canvas, child, (client.left, client.top), &area);
            }
        }
    }

    fn post(&mut self, handle: u32, message: Message) -> Result {
        let thread = self.window(handle)?.thread;
        self.post_to(thread, message)
    }

    fn post_to(&mut self, thread: u64, message: Message) -> Result {
        let queue = self.queues.get_mut(&thread);
        let queue = queue.ok_or(Status::INVALID_PARAMETER)?;
        // While a program is busy, of where a finger has been only the last place counts, as with the
        // mouse.
        let is_move = |one: &&mut Message| one.message == message::POINTER_UPDATE;
        if message.message == message::POINTER_UPDATE {
            let mut last = queue.posted.iter_mut().rev().take_while(is_move);
            let same =
                |one: &&mut Message| (one.window, one.wparam) == (message.window, message.wparam);
            if let Some(last) = last.find(same) {
                *last = message;
                return Ok(());
            }
        }
        if queue.posted.len() >= MAX_POSTED {
            return Err(Status::NO_MEMORY);
        }
        queue.posted.push_back(message);
        queue.signal.set();
        Ok(())
    }

    /// Leaves a message to be answered, and returns the number of its answer. `signal` finds out.
    fn send(&mut self, signal: Arc<Signal>, message: Message) -> Result<u64> {
        let target = self.window(message.window as u32)?.thread;
        let id = self.next_reply;
        self.next_reply += 1;
        let reply = Reply {
            signal,
            thread: target,
            result: None,
        };
        self.replies.insert(id, reply);
        let queue = self.queue(target);
        queue.sent.push_back(Sent { message, reply: id });
        queue.signal.set();
        Ok(id)
    }

    fn message(&self, window: u32, message: u32, wparam: u64, lparam: u64) -> Message {
        Message {
            window: window as u64,
            message,
            wparam,
            lparam,
            time: now(),
            x: self.pointer.0,
            y: self.pointer.1,
            ..Message::default()
        }
    }

    /// Sends a notification to the `user32` of a window's thread.
    fn notify(&mut self, window: u32, notice: u32, other: u32) {
        let message = self.message(window, notice, other as u64, 0);
        if let Some(queue) = self.queue_of(window) {
            queue.system.push_back(message);
            queue.signal.set();
        }
    }

    /// Changes the foreground window. The thread `by` already takes care of notifying its own.
    fn set_foreground(&mut self, handle: u32, by: u64) -> u32 {
        let old = core::mem::replace(&mut self.foreground, handle);
        if self.console_on_top {
            self.console_on_top = false;
            desktop::damage(self.canvas.bounds());
        }
        if old != handle && self.find(old).is_some_and(|window| window.thread != by) {
            if let Some(queue) = self.queue_of(old) {
                queue.active = 0;
            }
            self.notify(old, DEACTIVATED, handle);
        }
        old
    }

    /// Brings a window to the front without its thread having asked for it.
    fn switch_to(&mut self, handle: u32) {
        if handle == self.foreground && !self.console_on_top {
            return;
        }
        self.set_foreground(handle, 0);
        self.console_on_top = handle == 0 && !self.top.is_empty();
        if handle != 0 {
            self.insert(handle, Placement::TOP);
            self.notify(handle, ACTIVATED, 0);
        }
        desktop::damage(self.canvas.bounds());
    }

    fn can_activate(&self, handle: u32) -> bool {
        self.find(handle).is_some_and(|window| {
            window.style & style::VISIBLE != 0
                && !window.is_cloaked
                && window.style & style::DISABLED == 0
                && window.ex_style & (style::EX_NO_ACTIVATE | style::EX_TOOL) == 0
        })
    }

    fn remove(&mut self, handle: u32) {
        let Some(window) = self.find(handle) else {
            return;
        };
        desktop::damage(self.visible_area(window));
        let (parent, thread) = (window.parent, window.thread);
        let children = window.children.clone();
        self.remove_hot_keys(|hot_key| hot_key.window == handle);
        self.forget_thumbnails(handle);
        let owned = self.top.iter().copied();
        let owned = owned.filter(|&other| self.find(other).is_some_and(|w| w.owner == handle));
        let owned: Vec<u32> = owned.collect();
        children.into_iter().for_each(|child| self.remove(child));
        owned.into_iter().for_each(|other| self.remove(other));
        self.siblings(parent).retain(|&other| other != handle);
        let slot = &mut self.slots[(handle & 0xFFFF) as usize / 2];
        slot.0 = (slot.0 + 1) & 0x7FFF;
        slot.1 = None;
        for variable in [
            &mut self.capture,
            &mut self.hovered,
            &mut self.clipboard_viewer,
            &mut self.attention,
        ] {
            if *variable == handle {
                *variable = 0;
            }
        }
        if let Some(queue) = self.queues.get_mut(&thread) {
            let is_other = |message: &Message| message.window != handle as u64;
            queue.posted.retain(is_other);
            queue.system.retain(is_other);
            queue.input.retain(|(message, _)| is_other(message));
            queue.timers.retain(|timer| timer.window != handle);
            for variable in [&mut queue.focus, &mut queue.active, &mut queue.tracked] {
                if *variable == handle {
                    *variable = 0;
                }
            }
            let (gone, kept) = take(&mut queue.sent)
                .into_iter()
                .partition(|sent| sent.message.window == handle as u64);
            queue.sent = kept;
            let gone: VecDeque<Sent> = gone;
            for sent in gone {
                self.finish_reply(sent.reply, Err(Status::INVALID_HANDLE));
            }
        }
        if self.foreground == handle {
            // The minimized ones stay as they are.
            let is_open = |&w: &u32| {
                let window = self.find(w).filter(|_| self.can_activate(w));
                window.is_some_and(|window| window.style & style::MINIMIZED == 0)
            };
            let next = self.top.iter().copied().find(is_open);
            self.foreground = 0;
            if let Some(next) = next {
                self.switch_to(next);
            }
        }
        if self.top.is_empty() {
            (self.shape, self.kind) = (Pointer::Hidden, cursor::NONE);
            self.console_on_top = false;
            IN_USE.store(false, Relaxed);
            desktop::damage(self.canvas.bounds());
        }
    }

    fn finish_reply(&mut self, id: u64, result: Result<u64>) {
        if let Some(reply) = self.replies.get_mut(&id) {
            reply.result = Some(result);
            reply.signal.set();
        }
    }

    /// Sends keyboard or mouse input to a window.
    fn push_input(&mut self, message: Message, character: u16) {
        let Some(queue) = self.queue_of(message.window as u32) else {
            return;
        };
        if message.message == message::MOUSE_MOVE
            && let Some((last, _)) = queue.input.back_mut()
            && last.message == message::MOUSE_MOVE
            && last.window == message.window
        {
            *last = message;
        } else if queue.input.len() < MAX_POSTED {
            queue.input.push_back((message, character));
        }
        queue.signal.set();
    }

    fn set_key(&mut self, key: usize, down: bool) {
        let state = &mut self.keys[key & 0xFF];
        *state = match down {
            // The low bit changes with each new press.
            true if *state & 0x80 == 0 => 0x80 | (*state ^ 1),
            true => *state,
            false => *state & 1,
        };
    }

    /// Dispatches a key. Returns the console that must receive it, if it was not for a window.
    fn key(&mut self, record: &InputRecord) -> Option<Shared> {
        let down = record.down != 0;
        let was_down = self.keys[record.key as usize & 0xFF] & 0x80 != 0;
        self.set_key(record.key as usize, down);
        let right = record.state & ENHANCED != 0;
        let side = match record.key {
            key::SHIFT => Some(key::LEFT_SHIFT + (record.scan == 0x36) as usize),
            key::CONTROL => Some(key::LEFT_CONTROL + right as usize),
            key::MENU => Some(key::LEFT_MENU + right as usize),
            _ => None,
        };
        if let Some(side) = side {
            self.set_key(side, down);
        }
        // Windows reports it as left Control and right Alt, on press and on release.
        // On release, whatever it was when it was pressed.
        let is_alt_gr = record.key == key::MENU
            && right
            && match down {
                true => layouts::has_alt_gr(),
                false => core::mem::take(&mut self.has_alt_gr),
            };
        self.has_alt_gr |= is_alt_gr && down;
        if is_alt_gr {
            for key in [key::CONTROL as usize, key::LEFT_CONTROL] {
                self.set_key(key, down);
            }
        }
        let alt = record.state & (LEFT_ALT | RIGHT_ALT) != 0;
        let control = record.state & (LEFT_CONTROL | RIGHT_CONTROL) != 0;
        if record.key == key::MENU && !down {
            self.switching = None;
        }
        if record.key == key::TAB && alt && !control {
            if down {
                self.switch_window();
            }
            return None;
        }
        if down && self.is_hot_key(record.key, was_down) {
            return None;
        }
        let Some(window) = self.find(self.foreground) else {
            return Some(Shared::MAIN);
        };
        // A console receives almost everything: what is left for its window is closing it, its
        // menu, and copying and pasting, which are the usual ones with Shift.
        let shift = record.state & SHIFT != 0;
        let is_for_window = alt && !control && matches!(record.key, key::F4 | key::SPACE)
            || control && shift && matches!(record.key, COPY | PASTE);
        if let Some(console) = window.console.as_ref().filter(|_| !is_for_window) {
            return Some(console.clone());
        }
        let queue = self.queue_of(self.foreground)?;
        let focus = queue.focus;
        let target = if focus != 0 { focus } else { self.foreground };
        if is_alt_gr {
            self.push_key(
                target,
                key::CONTROL,
                0x1D,
                false,
                false,
                (down, was_down),
                0,
            );
        }
        // Without focus, the keys reach the active window as system keys.
        let system =
            (alt || record.key == key::MENU) && !control || record.key == key::F10 || focus == 0;
        let (scan, character) = (record.scan, record.character);
        let state = (down, was_down);
        self.push_key(target, record.key, scan, right, system, state, character);
        if alt && system {
            // The bit that says that Alt is pressed.
            if let Some(queue) = self.queue_of(target)
                && let Some((message, _)) = queue.input.back_mut()
            {
                message.lparam |= 1 << 29;
            }
        }
        None
    }

    fn receiver(&self, window: u32) -> Receiver {
        self.find(window)
            .map_or((0, None), |window| (window.level, window.console.clone()))
    }

    /// Whether the guardian is asking something.
    fn is_guarded(&self) -> bool {
        if !HAS_GUARD.load(Relaxed) {
            return false;
        }
        let mut top = self.top.iter().filter_map(|&handle| self.find(handle));
        top.any(|window| window.is_guard && self.is_visible(window))
    }

    /// The window that has the mouse wherever it is. While the guardian asks, only one of its own.
    fn captured(&self) -> u32 {
        let is_guard = |window: &Window| window.is_guard;
        match self.capture != 0 && self.is_guarded() {
            true if !self.find(self.capture).is_some_and(is_guard) => 0,
            _ => self.capture,
        }
    }

    /// If it is a program's hotkey, notifies it.
    fn is_hot_key(&mut self, key: u16, was_down: bool) -> bool {
        // They would keep the answer.
        if self.is_guarded() {
            return false;
        }
        const KEYS: [(usize, u32); 5] = [
            (key::MENU as usize, with_key::ALT),
            (key::CONTROL as usize, with_key::CONTROL),
            (key::SHIFT as usize, with_key::SHIFT),
            (0x5B, with_key::WINDOWS),
            (0x5C, with_key::WINDOWS),
        ];
        let pressed = KEYS.iter().filter(|(key, _)| self.keys[*key] & 0x80 != 0);
        let with = pressed.fold(0, |all, (_, with)| all | with);
        let is_wanted = |one: &&HotKey| one.key == key && one.with & with_key::ALL == with;
        let Some(found) = self.hot_keys.iter().find(is_wanted) else {
            return false;
        };
        if !was_down || found.with & with_key::NO_REPEAT == 0 {
            let lparam = (key as u64) << 16 | with as u64;
            let (thread, window) = (found.thread, found.window);
            let message = self.message(window, message::HOT_KEY, found.id as u64, lparam);
            let _ = self.post_to(thread, message);
        }
        true
    }

    fn remove_hot_keys(&mut self, is_gone: impl Fn(&HotKey) -> bool) {
        self.hot_keys.retain(|hot_key| !is_gone(hot_key));
        HAS_HOT_KEYS.store(!self.hot_keys.is_empty(), Relaxed);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_key(
        &mut self,
        window: u32,
        key: u16,
        scan: u16,
        extended: bool,
        system: bool,
        (down, was_down): (bool, bool),
        character: u16,
    ) {
        let mut lparam = 1 | (scan as u64 & 0xFF) << 16 | (extended as u64) << 24;
        if was_down || !down {
            lparam |= 1 << 30;
        }
        if !down {
            lparam |= 1 << 31;
        }
        let kind = match (system, down) {
            (false, true) => message::KEY_DOWN,
            (false, false) => message::KEY_UP,
            (true, true) => message::SYSTEM_KEY_DOWN,
            (true, false) => message::SYSTEM_KEY_UP,
        };
        let message = self.message(window, kind, key as u64, lparam);
        self.push_input(message, character);
    }

    /// Alt+Tab: the next of the windows as they were at the start. The last one is the console.
    fn switch_window(&mut self) {
        let (order, at) = self.switching.take().unwrap_or_else(|| {
            let mut order: Vec<u32> = self.top.clone();
            order.retain(|&w| self.can_activate(w) && self.find(w).is_some_and(|w| w.owner == 0));
            order.push(0);
            let current = order.iter().position(|&w| w == self.foreground);
            (order, current.unwrap_or(0))
        });
        let at = (at + 1) % order.len();
        let next = order[at];
        if next == 0 || self.find(next).is_some() {
            self.switch_to(next);
        }
        self.switching = Some((order, at));
    }

    /// Moves the pointer and notifies whoever is under it.
    fn move_pointer(&mut self, x: i32, y: i32) {
        let x = x.clamp(0, self.canvas.width - 1);
        let y = y.clamp(0, self.canvas.height - 1);
        if (x, y) == self.pointer {
            return;
        }
        let area = |x, y| self.shape.area(x, y);
        desktop::damage(area(self.pointer.0, self.pointer.1));
        desktop::damage(area(x, y));
        self.pointer = (x, y);
        self.point();
    }

    /// Notifies the window under the pointer, which may be a different one than before.
    fn point(&mut self) {
        let (x, y) = self.pointer;
        let under = self.at(x, y);
        if under != self.hovered {
            let old = core::mem::replace(&mut self.hovered, under);
            let left = self.message(old, message::MOUSE_LEAVE, 0, 0);
            if let Some(queue) = self.queue_of(old)
                && queue.tracked == old
            {
                queue.tracked = 0;
                queue.posted.push_back(left);
                queue.signal.set();
            }
            if under == 0 {
                self.show_shape(cursor::ARROW);
            }
        }
        let target = match self.captured() {
            0 => under,
            capture => capture,
        };
        if target != 0 {
            let message = self.message(target, message::MOUSE_MOVE, 0, pack(x, y));
            self.push_input(message, 0);
        }
    }

    /// One of those of the system.
    fn show_shape(&mut self, kind: u32) {
        self.kind = kind;
        let picture = self.replaced.get(&kind).cloned();
        self.set_shape(match picture {
            _ if kind == cursor::NONE => Pointer::Hidden,
            Some(picture) => Pointer::Picture(picture),
            None => Pointer::Shape(kind, pointer::look()),
        });
    }

    /// The same one, with what has changed of how it looks.
    fn show_shape_again(&mut self) {
        if self.kind != CUSTOM {
            self.show_shape(self.kind);
        }
    }

    fn set_shape(&mut self, shape: Pointer) {
        if self.shape != shape {
            let (x, y) = self.pointer;
            desktop::damage(self.shape.area(x, y));
            desktop::damage(shape.area(x, y));
            self.shape = shape;
            self.step = 0;
            self.next_step = self.end_of_step();
            self.schedule();
        }
    }

    /// When the pointer's image has to be changed.
    fn end_of_step(&self) -> u64 {
        let time = self.shape.time(self.step);
        time.map_or(u64::MAX, |ms| {
            scheduler::ticks() + (ms as u64).div_ceil(TICK_MS).max(1)
        })
    }

    /// Moves to the next image, if it is already due.
    fn move_shape(&mut self, now: u64) {
        if self.next_step <= now {
            self.step += 1;
            self.next_step = self.end_of_step();
            let (x, y) = self.pointer;
            desktop::damage(self.shape.area(x, y));
        }
    }

    fn button(&mut self, key: usize, message: u32) {
        let down = matches!(
            message,
            message::LEFT_DOWN | message::RIGHT_DOWN | message::MIDDLE_DOWN
        );
        self.set_key(key, down);
        let (x, y) = self.pointer;
        let target = match self.captured() {
            0 => self.at(x, y),
            capture => capture,
        };
        if target == 0 {
            if down && self.foreground != 0 {
                self.set_foreground(0, 0);
            }
            return;
        }
        let message = self.message(target, message, key as u64, pack(x, y));
        self.push_input(message, 0);
    }

    fn wheel(&mut self, delta: i32) {
        // Goes to the window with the focus, as in Windows without the option to scroll inactive
        // ones; here the one under the pointer is preferred.
        let (x, y) = self.pointer;
        let target = match self.captured() {
            0 => self.at(x, y),
            capture => capture,
        };
        if target != 0 {
            let delta = delta as u16 as u64;
            let message = self.message(target, message::WHEEL, delta << 16, pack(x, y));
            self.push_input(message, 0);
        }
    }

    /// The next thing due for a thread, following the order of Windows.
    fn next(
        &mut self,
        thread: u64,
        window: u64,
        (first, last): (u32, u32),
        flags: u32,
    ) -> Option<Retrieved> {
        const THREAD_ONLY: u64 = u64::MAX;
        let keep = flags & operation::KEEP != 0;
        let queue = self.queues.get_mut(&thread)?;
        if let Some(sent) = queue.sent.pop_front() {
            return Some(Retrieved {
                message: sent.message,
                kind: Retrieved::SENT,
                reply: sent.reply,
                ..Retrieved::default()
            });
        }
        if flags & operation::ONLY_SENT != 0 {
            return None;
        }
        let retrieved = |message, kind| {
            Some(Retrieved {
                message,
                kind,
                ..Retrieved::default()
            })
        };
        if let Some(message) = queue.system.pop_front() {
            return retrieved(message, Retrieved::SYSTEM);
        }
        let any = first == 0 && last == 0;
        let in_range = |kind: u32| any || (first..=last).contains(&kind);
        // From this window or from the ones it contains.
        let wanted: Vec<u32> = match window {
            0 | THREAD_ONLY => Vec::new(),
            window => {
                let mut wanted = alloc::vec![window as u32];
                let mut at = 0;
                while at < wanted.len() {
                    if let Some(window) = self.find(wanted[at]) {
                        wanted.extend(&window.children);
                    }
                    at += 1;
                }
                wanted
            }
        };
        let is_for = |target: u64| match window {
            0 => true,
            THREAD_ONLY => target == 0,
            _ => wanted.contains(&(target as u32)),
        };
        let queue = self.queues.get_mut(&thread)?;
        let matches = |message: &Message| in_range(message.message) && is_for(message.window);
        if let Some(at) = queue.posted.iter().position(matches) {
            let message = match keep {
                true => queue.posted[at],
                false => queue.posted.remove(at)?,
            };
            return retrieved(message, Retrieved::POSTED);
        }
        if let Some(code) = queue.quit {
            if !keep {
                queue.quit = None;
            }
            let message = Message {
                message: message::QUIT,
                wparam: code,
                time: now(),
                ..Message::default()
            };
            return retrieved(message, Retrieved::POSTED);
        }
        let is_mouse = |kind| (message::MOUSE_FIRST..=message::MOUSE_LAST).contains(&kind);
        // A mouse message may end up being one of the frame's.
        let mouse_in_range = any
            || first <= message::MOUSE_LAST && message::MOUSE_FIRST <= last
            || first <= message::NC_MOUSE_LAST && message::NC_MOUSE_FIRST <= last;
        let matches = |(message, _): &(Message, u16)| {
            let kind = message.message;
            let in_range = if is_mouse(kind) {
                mouse_in_range
            } else {
                in_range(kind)
            };
            in_range && is_for(message.window)
        };
        if let Some(at) = queue.input.iter().position(matches) {
            let (message, character) = queue.input[at];
            let kind = match is_mouse(message.message) {
                true => Retrieved::MOUSE,
                false => Retrieved::POSTED,
            };
            if !keep {
                queue.input.remove(at);
                queue.deliver(&message, character);
            }
            return retrieved(message, kind);
        }
        if in_range(message::PAINT)
            && let Some(window) = self.unpainted(thread, &is_for)
        {
            if !keep && let Ok(window) = self.window_mut(window) {
                window.repaint = false;
            }
            let message = self.message(window, message::PAINT, 0, 0);
            return retrieved(message, Retrieved::POSTED);
        }
        let queue = self.queues.get_mut(&thread)?;
        if in_range(message::TIMER) {
            let mut timers = queue.timers.iter_mut();
            if let Some(timer) = timers.find(|t| t.due && is_for(t.window as u64)) {
                timer.due = keep;
                let timer = *timer;
                // While it was waiting to be collected it did not count for the alarm.
                if !keep {
                    self.schedule();
                }
                let message = self.message(timer.window, message::TIMER, timer.id, timer.function);
                return retrieved(message, Retrieved::POSTED);
            }
        }
        None
    }

    /// A window of the thread with something to draw: the outer ones first.
    fn unpainted(&self, thread: u64, is_for: &dyn Fn(u64) -> bool) -> Option<u32> {
        let mut list: VecDeque<u32> = self.top.iter().copied().collect();
        while let Some(handle) = list.pop_front() {
            let Some(window) = self.find(handle) else {
                continue;
            };
            if window.style & style::VISIBLE == 0 || window.style & style::MINIMIZED != 0 {
                continue;
            }
            let pending = window.repaint || !window.update.is_empty();
            if window.thread == thread && pending && is_for(handle as u64) {
                return Some(handle);
            }
            list.extend(&window.children);
        }
        None
    }

    /// Sets the next alarm, according to the timers there are.
    fn schedule(&self) {
        let timers = self.queues.values().flat_map(|queue| &queue.timers);
        let next = timers.filter(|timer| !timer.due).map(|timer| timer.next);
        desktop::set_alarm(next.min().unwrap_or(u64::MAX).min(self.next_step));
    }
}

/// Are these two `lParam` from the same key, even if one is a repeat?
fn same_key(one: u64, other: u64) -> bool {
    const REPEAT: u64 = 1 << 30;
    (one ^ other) & !REPEAT == 0
}

impl Queue {
    /// Carries the input the thread receives over to its keyboard state.
    fn deliver(&mut self, message: &Message, character: u16) {
        const REMEMBERED: usize = 32;
        /// The mouse buttons go before.
        const FIRST_KEY: usize = 0x08;
        let (key, down) = match message.message {
            message::KEY_DOWN | message::SYSTEM_KEY_DOWN => (message.wparam as usize, true),
            message::KEY_UP | message::SYSTEM_KEY_UP => (message.wparam as usize, false),
            message::LEFT_DOWN => (key::LEFT_BUTTON, true),
            message::LEFT_UP => (key::LEFT_BUTTON, false),
            message::RIGHT_DOWN => (key::RIGHT_BUTTON, true),
            message::RIGHT_UP => (key::RIGHT_BUTTON, false),
            message::MIDDLE_DOWN => (key::MIDDLE_BUTTON, true),
            message::MIDDLE_UP => (key::MIDDLE_BUTTON, false),
            _ => return,
        };
        let right = message.lparam >> 24 & 1 != 0;
        let scan = message.lparam >> 16 & 0xFF;
        let side = match key as u16 {
            key::SHIFT => key::LEFT_SHIFT + (scan == 0x36) as usize,
            key::CONTROL => key::LEFT_CONTROL + right as usize,
            key::MENU => key::LEFT_MENU + right as usize,
            _ => key,
        };
        for key in [Some(key), (side != key).then_some(side)] {
            let Some(state) = key.and_then(|key| self.keys.get_mut(key)) else {
                continue;
            };
            *state = match down {
                true if *state & 0x80 == 0 => 0x80 | (*state ^ 1),
                true => *state,
                false => *state & 1,
            };
        }
        if down && key >= FIRST_KEY {
            // The previous one that nobody asked for, like that of a hotkey, is no longer valid.
            self.characters
                .retain(|&(other, _)| !same_key(other, message.lparam));
        }
        if character != 0 && down {
            if self.characters.len() >= REMEMBERED {
                self.characters.pop_front();
            }
            self.characters.push_back((message.lparam, character));
        }
    }
}

/// Handles a key. Returns the console that must receive it, if it was not for a window. `by` is the
/// thread that fakes it, or zero.
pub fn key(record: &InputRecord, by: u64) -> Option<Shared> {
    // Before anybody else. What a program pretends is a key like the others.
    if by == 0 && attention::takes(record) {
        return None;
    }
    let has_desktop = IN_USE.load(Relaxed) || HAS_HOT_KEYS.load(Relaxed);
    let from = level_of_thread(by);
    if is_above(under_keyboard, from) {
        return None;
    }
    if has_desktop && HOOKED.load(Relaxed) && ask_about_key(record, by) {
        return None;
    }
    if is_for_keyboards(record) {
        return None;
    }
    // Whoever types there is at the computer, or could do anything anyway.
    let main = || (from >= integrity::HIGH).then_some(Shared::MAIN);
    if !has_desktop {
        return main();
    }
    match DESKTOP.lock().key(record) {
        Some(console) if console == Shared::MAIN => main(),
        console => console,
    }
}

/// The level of whoever fakes something, by its thread. What comes from the devices can go anywhere.
fn level_of_thread(by: u64) -> u32 {
    match by {
        0 => u32::MAX,
        // That of the on-screen keyboard is for typing anywhere but in what the guardian asks.
        _ => match scheduler::find(by).map_or(0, |thread| thread.level()) {
            integrity::UI_ACCESS => integrity::HIGH,
            level => level,
        },
    }
}

/// The level of the window that is going to receive something, and the console that it shows.
type Receiver = (u32, Option<Shared>);

fn under_keyboard(desktop: &Desktop) -> Receiver {
    desktop.receiver(desktop.foreground)
}

fn under_mouse(desktop: &Desktop) -> Receiver {
    desktop.receiver(match desktop.captured() {
        0 => desktop.at(desktop.pointer.0, desktop.pointer.1),
        capture => capture,
    })
}

/// Whether what a window receives is for a program of a higher level than that.
fn is_above(window: impl Fn(&Desktop) -> Receiver, level: u32) -> bool {
    level < integrity::SYSTEM && level_under(window) > level
}

/// The level of whoever is going to receive something. A console window receives it for all the
/// programs of its console.
fn level_under(window: impl Fn(&Desktop) -> Receiver) -> u32 {
    let (own, console) = window(&DESKTOP.lock());
    let programs = console.map(|console| crate::process::on_console(&console));
    let levels = programs.iter().flatten().map(|program| program.level());
    levels.fold(own, u32::max)
}

/// Alt with Shift and Windows with the space bar change the keyboard. Returns whether nobody else
/// has to see the key. Only the input thread calls it.
fn is_for_keyboards(record: &InputRecord) -> bool {
    static SWITCH: Mutex<(Switch, u32)> = Mutex::new((Switch::new(), 0));
    let mut switch = SWITCH.lock();
    let (switch, windows) = &mut *switch;
    let side = match record.key {
        key::LEFT_WINDOWS => 1,
        key::RIGHT_WINDOWS => 2,
        _ => 0,
    };
    match record.down != 0 {
        true => *windows |= side,
        false => *windows &= !side,
    }
    switch.watch(record, *windows != 0)
}

/// Shows a key to the hooks. Returns whether any of them keeps it.
fn ask_about_key(record: &InputRecord, by: u64) -> bool {
    const EXTENDED: u64 = 0x01;
    const PRETENDED: u64 = 0x10;
    const WITH_ALT: u64 = 0x20;
    const UP: u64 = 0x80;
    if record.key == 0 {
        return false;
    }
    let down = record.down != 0;
    let right = record.state & ENHANCED != 0;
    let key = match record.key {
        key::SHIFT => key::LEFT_SHIFT + (record.scan == 0x36) as usize,
        key::CONTROL => key::LEFT_CONTROL + right as usize,
        key::MENU => key::LEFT_MENU + right as usize,
        key => key as usize,
    };
    let alt = record.state & (LEFT_ALT | RIGHT_ALT) != 0;
    let control = record.state & (LEFT_CONTROL | RIGHT_CONTROL) != 0;
    let system = (alt || record.key == key::MENU) && !control;
    let kind = match (system, down) {
        (false, true) => message::KEY_DOWN,
        (false, false) => message::KEY_UP,
        (true, true) => message::SYSTEM_KEY_DOWN,
        (true, false) => message::SYSTEM_KEY_UP,
    };
    let flags = [
        (right, EXTENDED),
        (by != 0, PRETENDED),
        (alt, WITH_ALT),
        (!down, UP),
    ];
    let flags: u64 = flags.iter().filter(|flag| flag.0).map(|flag| flag.1).sum();
    let wparam = (key as u64) << 32 | kind as u64;
    // Alt with Tab and what goes with the Windows key are for the desktop, whatever is in front:
    // nothing is typed with them.
    let is_for_desktop = is_with_windows(record) || alt && record.key == key::TAB;
    let level = match is_for_desktop {
        true => 0,
        false => level_under(under_keyboard),
    };
    ask(
        LOW_KEY,
        wparam,
        flags << 32 | record.scan as u64,
        by,
        level,
        true,
    )
}

/// Whether that key is the Windows one, or goes with it. Only the input thread calls it.
fn is_with_windows(record: &InputRecord) -> bool {
    static PRESSED: AtomicBool = AtomicBool::new(false);
    match record.key {
        key::LEFT_WINDOWS | key::RIGHT_WINDOWS => {
            PRESSED.store(record.down != 0, Relaxed);
            true
        }
        _ => PRESSED.load(Relaxed),
    }
}

/// Asks the hooks, from the last one set to the first, not counting that of `by`, which is waiting,
/// nor those of less than that level.
/// Returns whether any of them keeps it. Only the input thread calls it.
fn ask(kind: u32, wparam: u64, lparam: u64, by: u64, level: u32, wait: bool) -> bool {
    /// Whoever takes longer loses its say: otherwise, nobody could use the keyboard.
    const PATIENCE_MS: u64 = 300;
    static ANSWERED: Mutex<Option<Arc<Signal>>> = Mutex::new(None);
    // What is answered to the guardian is neither for them to see nor to keep.
    if is_guarded() {
        return false;
    }
    let signal = ANSWERED
        .lock()
        .get_or_insert_with(|| Queue::new().signal)
        .clone();
    let mut at = usize::MAX;
    loop {
        let id = {
            let mut desktop = DESKTOP.lock();
            let desktop = &mut *desktop;
            let mut hooks = desktop.low_hooks.iter_mut().enumerate().rev();
            let next = hooks.find(|(index, hook)| *index < at && hook.kind == kind);
            let Some((index, hook)) = next else {
                return false;
            };
            at = index;
            let is_late = |id: &u64| desktop.replies.get(id).is_some_and(|r| r.result.is_none());
            if hook.thread == by || hook.level < level || hook.late.as_ref().is_some_and(is_late) {
                continue;
            }
            if let Some(answered) = hook.late.take() {
                desktop.replies.remove(&answered);
            }
            let id = if wait { desktop.next_reply } else { 0 };
            let thread = hook.thread;
            if wait {
                desktop.next_reply += 1;
                let reply = Reply {
                    signal: signal.clone(),
                    thread,
                    result: None,
                };
                desktop.replies.insert(id, reply);
            }
            let message = desktop.message(0, kind, wparam, lparam);
            signal.ready.store(false, Relaxed);
            let queue = desktop.queue(thread);
            // A movement that nobody has looked at yet is reduced to the last one.
            match queue.sent.back_mut() {
                Some(last) if !wait && last.reply == 0 && last.message.message == kind => {
                    last.message = message;
                }
                _ => queue.sent.push_back(Sent { message, reply: id }),
            }
            queue.signal.set();
            id
        };
        if !wait {
            continue;
        }
        let until = scheduler::deadline(PATIENCE_MS);
        let is_pending = || !signal.is_ready() && scheduler::ticks() < until;
        while is_pending() {
            scheduler::block(
                scheduler::WaitFor::Key(signal.key()),
                Some(until),
                is_pending,
            );
        }
        let mut desktop = DESKTOP.lock();
        let answer = desktop.replies.get(&id).and_then(|reply| reply.result);
        match answer {
            Some(answer) => {
                desktop.replies.remove(&id);
                if matches!(answer, Ok(taken) if taken != 0) {
                    return true;
                }
            }
            None => {
                if let Some(hook) = desktop.low_hooks.get_mut(at) {
                    hook.late = Some(id);
                }
            }
        }
    }
}

/// Sets or removes a thread's hook.
pub fn set_low_hook(thread: &UserThread, kind: u32, on: bool) -> Result {
    if !matches!(kind, LOW_KEY | LOW_MOUSE) {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut desktop = DESKTOP.lock();
    desktop.queue(thread.id);
    let is_other = |hook: &LowHook| (hook.kind, hook.thread) != (kind, thread.id);
    desktop.low_hooks.retain(is_other);
    if on {
        desktop.low_hooks.push(LowHook {
            kind,
            thread: thread.id,
            level: thread.level(),
            late: None,
        });
    }
    HOOKED.store(!desktop.low_hooks.is_empty(), Relaxed);
    Ok(())
}

/// What the bars leave free. Once changed, it is valid until the process ends.
pub fn work_area(thread: &UserThread, new: Option<Rect>) -> Rect {
    let mut desktop = DESKTOP.lock();
    let screen = desktop.canvas.bounds();
    if let Some(new) = new {
        let area = new.intersect(&screen);
        let whole = area.is_empty() || area == screen;
        desktop.work = (!whole).then_some((area, thread.process.id));
    }
    desktop.work.map_or(screen, |(area, _)| area)
}

/// Shows a console in a window.
pub fn show_console(thread: &UserThread, handle: u32, console: &Shared) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.owned(thread, handle)?;
    console.set_window(handle)?;
    window.console = Some(console.clone());
    desktop.redraw(handle);
    Ok(())
}

/// An area of a window's console has changed.
pub fn console_changed(handle: u32, area: &Rect) {
    let desktop = DESKTOP.lock();
    if let Some(window) = desktop.find(handle) {
        let client = desktop.client(window);
        let area = area.offset(client.left, client.top).intersect(&client);
        desktop::damage(area.intersect(&desktop.visible_area(window)));
        desktop.redraw_thumbnails(handle);
    }
}

const COPY: u16 = b'C' as u16;
const PASTE: u16 = b'V' as u16;

/// The key of each button and its messages.
const BUTTONS: [(usize, u32, u32); 3] = [
    (key::LEFT_BUTTON, message::LEFT_DOWN, message::LEFT_UP),
    (key::RIGHT_BUTTON, message::RIGHT_DOWN, message::RIGHT_UP),
    (key::MIDDLE_BUTTON, message::MIDDLE_DOWN, message::MIDDLE_UP),
];

/// What the mouse says about the pointer.
pub enum Movement {
    By(i32, i32),
    /// A place of the screen, as in `Canvas::at`.
    To([u32; 2]),
}

/// Movement of the mouse, pressed buttons (1 left, 2 right, 4 middle) and what the wheel turns forward,
/// in parts of a `NOTCH`.
pub fn mouse(movement: Movement, buttons: u8, wheel: i32) {
    static PRESSED: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
    let buttons = pointer::arrange(buttons);
    let changed = PRESSED.swap(buttons, Relaxed) ^ buttons;
    if !IN_USE.load(Relaxed) {
        return;
    }
    if !matches!(movement, Movement::By(0, 0)) {
        let mut desktop = DESKTOP.lock();
        if desktop.kind == cursor::NONE && desktop.hovered == 0 {
            desktop.show_shape(cursor::ARROW);
        }
        let (x, y) = match movement {
            Movement::By(dx, dy) => (desktop.pointer.0 + dx, desktop.pointer.1 + dy),
            Movement::To(place) => desktop.canvas.at(place),
        };
        desktop.move_pointer(x, y);
        drop(desktop);
        ask_about_mouse(message::MOUSE_MOVE, 0, 0);
    }
    for (index, (key, down, up)) in BUTTONS.into_iter().enumerate() {
        let bit = 1 << index;
        if changed & bit != 0 {
            press(key, if buttons & bit != 0 { down } else { up }, 0);
        }
    }
    if wheel != 0 {
        turn_wheel(wheel, 0);
    }
}

fn press(key: usize, message: u32, by: u64) {
    if !ask_about_mouse(message, 0, by) {
        DESKTOP.lock().button(key, message);
    }
}

fn turn_wheel(delta: i32, by: u64) {
    if !ask_about_mouse(message::WHEEL, delta, by) {
        DESKTOP.lock().wheel(delta);
    }
}

/// Shows the hooks something from the mouse. Returns whether any of them keeps it. They are only
/// informed of movements: waiting for each one would slow the pointer down.
fn ask_about_mouse(message: u32, wheel: i32, by: u64) -> bool {
    if !HOOKED.load(Relaxed) {
        return false;
    }
    // Where the pointer is anyone can know.
    let level = match message {
        message::MOUSE_MOVE => 0,
        _ => level_under(under_mouse),
    };
    let (x, y) = DESKTOP.lock().pointer;
    let wparam = (wheel as u16 as u64) << 48 | message as u64;
    let lparam = (y as u32 as u64) << 32 | x as u32 as u64;
    let wait = message != message::MOUSE_MOVE;
    ask(LOW_MOUSE, wparam, lparam, by, level, wait)
}

/// What a program asks for with `mouse_event`. The buttons change in the order of its options,
/// which come in pairs: press and release.
pub fn pretend_mouse(by: u64, flags: u32, (x, y): (i32, i32), wheel: i32) {
    const MOVE: u32 = 1;
    const WHEEL: u32 = 0x800;
    /// The screen then measures 65536 on each side.
    const ABSOLUTE: u32 = 0x8000;
    if !IN_USE.load(Relaxed) {
        return;
    }
    if flags & MOVE != 0 {
        let mut desktop = DESKTOP.lock();
        let scaled = |value: i32, size: i32| ((value as i64 * size as i64) >> 16) as i32;
        let place = match flags & ABSOLUTE {
            0 => {
                let (old_x, old_y) = desktop.pointer;
                (old_x.saturating_add(x), old_y.saturating_add(y))
            }
            _ => (
                scaled(x, desktop.canvas.width),
                scaled(y, desktop.canvas.height),
            ),
        };
        desktop.move_pointer(place.0, place.1);
        drop(desktop);
        ask_about_mouse(message::MOUSE_MOVE, 0, by);
    }
    // It can point at anything, but not press it.
    if is_above(under_mouse, level_of_thread(by)) {
        return;
    }
    for (index, (key, down, up)) in BUTTONS.into_iter().enumerate() {
        for (bit, message) in [(2, down), (4, up)] {
            if flags & bit << (index * 2) != 0 {
                press(key, message, by);
            }
        }
    }
    if flags & WHEEL != 0 {
        turn_wheel(wheel, by);
    }
}

/// What is seen in a part of the screen, without the pointer. `None` if it is not inside it.
pub fn screen_pixels(area: &Rect) -> Option<Vec<u32>> {
    if !desktop::is_ready() {
        return None;
    }
    DESKTOP.lock().screen_pixels(area)
}

pub fn compose(areas: &[Rect]) {
    let mut desktop = DESKTOP.lock();
    areas.iter().for_each(|area| desktop.compose(area));
}

/// Marks the timers that have expired.
pub fn ring() {
    let mut desktop = DESKTOP.lock();
    let now = scheduler::ticks();
    desktop.move_shape(now);
    for queue in desktop.queues.values_mut() {
        let mut any = false;
        for timer in &mut queue.timers {
            if !timer.due && timer.next <= now {
                timer.due = true;
                timer.next = now + timer.period;
                any = true;
            }
        }
        if any {
            queue.signal.set();
        }
    }
    desktop.schedule();
}

/// Destroys whatever a thread that ends had.
pub fn thread_ended(thread: &UserThread) {
    let mut desktop = DESKTOP.lock();
    desktop.remove_hot_keys(|hot_key| hot_key.thread == thread.id);
    if !desktop.queues.contains_key(&thread.id) {
        return;
    }
    let windows = desktop.slots.iter().filter_map(|slot| slot.1.as_ref());
    let windows = windows.filter(|window| window.thread == thread.id);
    let windows: Vec<u32> = windows.map(|window| window.handle).collect();
    windows
        .into_iter()
        .for_each(|window| desktop.remove(window));
    desktop.queues.remove(&thread.id);
    desktop.low_hooks.retain(|hook| hook.thread != thread.id);
    HOOKED.store(!desktop.low_hooks.is_empty(), Relaxed);
    if thread.process.is_finished() && desktop.work.is_some_and(|work| work.1 == thread.process.id)
    {
        desktop.work = None;
    }
    // Whoever was waiting for an answer from it will no longer get one.
    for reply in desktop.replies.values_mut() {
        if reply.thread == thread.id && reply.result.is_none() {
            reply.result = Some(Err(Status::INVALID_HANDLE));
            reply.signal.set();
        }
    }
    desktop.schedule();
}

/// Data of a new window, already copied from the program.
pub struct Creation {
    pub class: Vec<u16>,
    pub title: Vec<u16>,
    pub style: u32,
    pub ex_style: u32,
    pub parent: u32,
    pub owner: u32,
    pub frame: Rect,
    pub client: Rect,
}

fn check_size(frame: &Rect) -> Result<(i32, i32)> {
    let size = (frame.width().max(0), frame.height().max(0));
    match size.0 <= MAX_SIZE && size.1 <= MAX_SIZE {
        true => Ok(size),
        false => Err(Status::INVALID_PARAMETER),
    }
}

/// The pixels of a window of that size, if they fit. `more` is what its program still has to
/// request to draw it, in bytes.
fn blank_pixels(size: (i32, i32), more: usize) -> Result<Vec<u32>> {
    let count = size.0 as usize * size.1 as usize;
    heap::make_room(count * size_of::<u32>(), more).map_err(|_| Status::NO_MEMORY)?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(count)
        .map_err(|_| Status::NO_MEMORY)?;
    pixels.resize(count, 0);
    Ok(pixels)
}

pub fn create(thread: &UserThread, new: Creation) -> Result<u32> {
    if !desktop::is_ready() {
        return Err(Status::NOT_SUPPORTED);
    }
    let size = check_size(&new.frame)?;
    // The program draws on a copy of the same size, which it requests afterwards.
    let pixels = blank_pixels(size, size.0 as usize * size.1 as usize * size_of::<u32>())?;
    let is_guard = thread.level() >= integrity::SYSTEM;
    if is_guard {
        HAS_GUARD.store(true, Relaxed);
    }
    let mut desktop = DESKTOP.lock();
    let desktop = &mut *desktop;
    if new.parent != 0 {
        desktop.window(new.parent)?;
    }
    let free = desktop.slots.iter().skip(1).position(|s| s.1.is_none());
    let slot = match free {
        Some(at) => at + 1,
        None if desktop.slots.len() >= MAX_WINDOWS => return Err(Status::NO_MEMORY),
        None => {
            // The first one is not used: that way no handle is zero.
            desktop.slots.push((1, None));
            if desktop.slots.len() == 1 {
                desktop.slots.push((1, None));
            }
            desktop.slots.len() - 1
        }
    };
    let handle = (desktop.slots[slot].0 as u32) << 16 | (slot as u32 * 2);
    desktop.queue(thread.id);
    desktop.slots[slot].1 = Some(Box::new(Window {
        handle,
        thread: thread.id,
        process: thread.process.id,
        level: thread.process.level(),
        parent: new.parent,
        owner: new.owner,
        is_guard,
        children: Vec::new(),
        frame: new.frame,
        client: new.client,
        style: new.style,
        ex_style: new.ex_style,
        class: new.class,
        title: new.title,
        pixels,
        size,
        blank: true,
        console: None,
        layer: Layer::OPAQUE,
        margin: 0,
        region: None,
        update: Rect::default(),
        erase: true,
        repaint: false,
        pane: None,
        is_cloaked: false,
    }));
    // A new child goes below its siblings; a main window, above.
    let place = if new.parent == 0 {
        Placement::TOP
    } else {
        Placement::BOTTOM
    };
    desktop.insert(handle, place);
    IN_USE.store(true, Relaxed);
    desktop.redraw(handle);
    Ok(handle)
}

pub fn destroy(thread: &UserThread, handle: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?;
    desktop.remove(handle);
    desktop.schedule();
    Ok(())
}

pub fn info(handle: u32) -> Result<WindowInfo> {
    let desktop = DESKTOP.lock();
    let window = desktop.window(handle)?;
    Ok(WindowInfo {
        frame: desktop.frame(window),
        client: desktop.client(window),
        update: window.update,
        parent: window.parent as u64,
        owner: window.owner as u64,
        process: window.process as u32,
        thread: window.thread as u32,
        style: window.style,
        ex_style: window.ex_style,
        erase: window.erase as u32,
        visible: desktop.is_visible(window) as u32,
    })
}

pub fn set_style(thread: &UserThread, handle: u32, style: u32, ex_style: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.redraw(handle);
    let window = desktop.owned(thread, handle)?;
    let pinned = (window.ex_style ^ ex_style) & style::EX_TOPMOST != 0;
    if window.ex_style & !ex_style & style::EX_LAYERED != 0 {
        window.layer = Layer::OPAQUE;
    }
    (window.style, window.ex_style) = (style, ex_style);
    if pinned {
        desktop.insert(handle, Placement::TOP);
    }
    desktop.redraw(handle);
    desktop.wake_painter(handle);
    Ok(())
}

impl Desktop {
    /// Notifies the owner if there is something to draw.
    fn wake_painter(&mut self, handle: u32) {
        if let Some(queue) = self.queue_of(handle) {
            queue.signal.set();
        }
    }
}

pub fn set_title(handle: u32, title: Vec<u16>) -> Result {
    DESKTOP.lock().window_mut(handle)?.title = title;
    Ok(())
}

pub fn text(handle: u32, class: bool) -> Result<Vec<u16>> {
    let desktop = DESKTOP.lock();
    let window = desktop.window(handle)?;
    Ok(match class {
        true => window.class.clone(),
        false => window.title.clone(),
    })
}

pub fn place(thread: &UserThread, handle: u32, placement: &Placement) -> Result {
    let mut desktop = DESKTOP.lock();
    if placement.flags & Placement::BOUNDS != 0 {
        let size = check_size(&placement.frame)?;
        desktop.redraw(handle);
        let window = desktop.owned(thread, handle)?;
        // If it does not fit, the window stays as it was. The program already has its copy.
        let new = match size == window.size {
            true => None,
            false => Some(blank_pixels(size, 0)?),
        };
        (window.frame, window.client) = (placement.frame, placement.client);
        if let Some(mut pixels) = new {
            // What is already drawn is kept in its corner.
            let common = size.0.min(window.size.0) as usize;
            if common > 0 {
                let old = window.pixels.chunks_exact(window.size.0 as usize);
                for (new, old) in pixels.chunks_exact_mut(size.0 as usize).zip(old) {
                    new[..common].copy_from_slice(&old[..common]);
                }
            }
            (window.pixels, window.size) = (pixels, size);
        }
    }
    if placement.flags & Placement::ORDER != 0 {
        let window = desktop.owned(thread, handle)?;
        match placement.after {
            Placement::TOPMOST => window.ex_style |= style::EX_TOPMOST,
            Placement::NOT_TOPMOST => window.ex_style &= !style::EX_TOPMOST,
            _ => {}
        }
        desktop.insert(handle, placement.after);
        // The ones that belong to it stay above.
        let owned = desktop.top.iter().rev().copied();
        let owned = owned.filter(|&w| desktop.find(w).is_some_and(|w| w.owner == handle));
        let owned: Vec<u32> = owned.collect();
        if placement.after != Placement::BOTTOM {
            for other in owned {
                desktop.insert(other, Placement::TOP);
                desktop.redraw(other);
            }
        }
    }
    desktop.redraw(handle);
    // There may now be another window under the pointer.
    if IN_USE.load(Relaxed) && desktop.capture == 0 {
        let (x, y) = desktop.pointer;
        if desktop.at(x, y) != desktop.hovered {
            desktop.point();
        }
    }
    Ok(())
}

/// Copies pixels from the program's memory into the window. `by_itself` means that they are only
/// the frame or the background, which are drawn without the program doing anything.
pub fn present(
    thread: &UserThread,
    handle: u32,
    pixels: u64,
    (width, height): (u32, u32),
    changed: &Rect,
    by_itself: bool,
) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.owned(thread, handle)?;
    let source = Rect::new(0, 0, width as i32, height as i32);
    let changed =
        changed
            .intersect(&source)
            .intersect(&Rect::new(0, 0, window.size.0, window.size.1));
    if changed.is_empty() {
        return Ok(());
    }
    let space = thread.process.space.lock();
    for row in changed.top..changed.bottom {
        let to = (row * window.size.0 + changed.left) as usize;
        let line = &mut window.pixels[to..to + changed.width() as usize];
        let from = pixels + (row as u64 * width as u64 + changed.left as u64) * 4;
        // SAFETY: any combination of bytes is a valid pixel.
        space.read(from, unsafe {
            core::slice::from_raw_parts_mut(line.as_mut_ptr().cast(), line.len() * 4)
        })?;
    }
    drop(space);
    // Programs that remove the title bar usually draw with the graphics card and set a black
    // background: in Windows they are not shown until their first image.
    let whole = Rect::new(0, 0, window.size.0, window.size.1);
    let own_title = window.client.top == 0 && window.client != whole;
    if window.blank && !(by_itself && own_title) {
        window.blank = false;
        desktop.redraw(handle);
        return Ok(());
    }
    let window = desktop.find(handle).expect("se acaba de encontrar");
    let frame = desktop.frame(window);
    let shown = changed.offset(frame.left, frame.top);
    desktop::damage(shown.intersect(&desktop.visible_area(window)));
    desktop.redraw_thumbnails(handle);
    Ok(())
}

/// Records that an area, or everything, is left to draw.
pub fn invalidate(handle: u32, area: Option<Rect>, erase: bool) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.window_mut(handle)?;
    let all = Rect::new(0, 0, window.client.width(), window.client.height());
    let area = area.map_or(all, |area| area.intersect(&all));
    window.update = window.update.union(&area);
    window.erase |= erase;
    desktop.wake_painter(handle);
    Ok(())
}

/// Requests a `WM_PAINT` without anything being left to draw.
pub fn repaint(handle: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.window_mut(handle)?.repaint = true;
    desktop.wake_painter(handle);
    Ok(())
}

/// The opposite of `invalidate`. With an area that does not cover what is pending, nothing is
/// removed, unless a rectangle is left.
pub fn validate(handle: u32, area: Option<Rect>) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.window_mut(handle)?;
    let update = window.update;
    window.update = match area {
        None => Rect::default(),
        Some(area) => {
            let done = area.intersect(&update);
            if done == update {
                Rect::default()
            } else if done.is_empty() {
                update
            } else if (done.left, done.right) == (update.left, update.right) {
                match (done.top == update.top, done.bottom == update.bottom) {
                    (true, _) => Rect {
                        top: done.bottom,
                        ..update
                    },
                    (_, true) => Rect {
                        bottom: done.top,
                        ..update
                    },
                    _ => update,
                }
            } else if (done.top, done.bottom) == (update.top, update.bottom) {
                match (done.left == update.left, done.right == update.right) {
                    (true, _) => Rect {
                        left: done.right,
                        ..update
                    },
                    (_, true) => Rect {
                        right: done.left,
                        ..update
                    },
                    _ => update,
                }
            } else {
                update
            }
        }
    };
    if window.update.is_empty() {
        window.erase = false;
    }
    Ok(())
}

pub fn get_message(
    thread: &Arc<UserThread>,
    window: u64,
    range: (u32, u32),
    flags: u32,
) -> Result<Retrieved> {
    if !matches!(window, 0 | u64::MAX) {
        DESKTOP.lock().window(window as u32)?;
    }
    loop {
        let signal = {
            let mut desktop = DESKTOP.lock();
            let signal = desktop.queue(thread.id).signal.clone();
            signal.ready.store(false, Relaxed);
            signal.touch();
            if let Some(found) = desktop.next(thread.id, window, range, flags) {
                // There may be something else left: whoever waits for the queue must look at it.
                signal.ready.store(true, Relaxed);
                return Ok(found);
            }
            signal
        };
        if flags & operation::WAIT == 0 {
            return Ok(Retrieved::default());
        }
        if thread.is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        scheduler::block_while(signal.key(), || !signal.is_ready() && !thread.is_doomed());
    }
}

/// For `post`: all the main windows.
pub const BROADCAST: u32 = 0xFFFF;

pub fn post(handle: u32, kind: u32, wparam: u64, lparam: u64) -> Result {
    let mut desktop = DESKTOP.lock();
    if handle == BROADCAST {
        for window in desktop.top.clone() {
            let message = desktop.message(window, kind, wparam, lparam);
            let _ = desktop.post(window, message);
        }
        return Ok(());
    }
    let message = desktop.message(handle, kind, wparam, lparam);
    desktop.post(handle, message)
}

pub fn post_thread(target: u64, kind: u32, wparam: u64, lparam: u64) -> Result {
    let mut desktop = DESKTOP.lock();
    let message = desktop.message(0, kind, wparam, lparam);
    desktop.post_to(target, message)
}

pub fn quit(thread: &UserThread, code: u64) {
    let mut desktop = DESKTOP.lock();
    let queue = desktop.queue(thread.id);
    queue.quit = Some(code);
    queue.signal.set();
}

/// Sends a message to another thread's window. The answer is collected separately.
pub fn send(thread: &UserThread, handle: u32, kind: u32, wparam: u64, lparam: u64) -> Result<u64> {
    let mut desktop = DESKTOP.lock();
    let message = desktop.message(handle, kind, wparam, lparam);
    let signal = desktop.queue(thread.id).signal.clone();
    desktop.send(signal, message)
}

/// Waits for an answer. Meanwhile, it returns what others send to this thread, which must handle it
/// and call again.
pub fn await_reply(thread: &UserThread, id: u64, until: Option<u64>) -> Result<Retrieved> {
    loop {
        let signal = {
            let mut desktop = DESKTOP.lock();
            let signal = desktop.queue(thread.id).signal.clone();
            signal.ready.store(false, Relaxed);
            let reply = desktop.replies.get(&id).ok_or(Status::INVALID_PARAMETER)?;
            if let Some(result) = reply.result {
                desktop.replies.remove(&id);
                signal.ready.store(true, Relaxed);
                let mut answer = Retrieved::default();
                (answer.kind, answer.message.lparam) = match result {
                    Ok(result) => (Retrieved::REPLIED, result),
                    Err(_) => (Retrieved::FAILED, 0),
                };
                return Ok(answer);
            }
            let only_sent = operation::ONLY_SENT;
            if let Some(sent) = desktop.next(thread.id, 0, (0, 0), only_sent) {
                signal.ready.store(true, Relaxed);
                return Ok(sent);
            }
            let late = until.is_some_and(|until| scheduler::ticks() >= until);
            if late || thread.is_doomed() {
                desktop.replies.remove(&id);
                signal.ready.store(true, Relaxed);
                return Err(match late {
                    true => Status::TIMEOUT,
                    false => Status::THREAD_IS_TERMINATING,
                });
            }
            signal
        };
        scheduler::block(scheduler::WaitFor::Key(signal.key()), until, || {
            !signal.is_ready() && !thread.is_doomed()
        });
    }
}

/// Asks a window something from the kernel and waits for its answer. There is none if the window
/// goes away, if its program stops attending to it or if `gives_up` says so, which is asked every
/// now and then.
fn ask_window(
    handle: u32,
    kind: u32,
    wparam: u64,
    lparam: u64,
    gives_up: &mut dyn FnMut() -> bool,
) -> Option<u64> {
    const LOOK_EVERY_MS: u64 = 100;
    let signal = Arc::new(Signal {
        ready: AtomicBool::new(false),
        seen: AtomicU64::new(0),
    });
    let id = {
        let mut desktop = DESKTOP.lock();
        let message = desktop.message(handle, kind, wparam, lparam);
        desktop.send(signal.clone(), message).ok()?
    };
    loop {
        let until = scheduler::deadline(LOOK_EVERY_MS);
        scheduler::block(scheduler::WaitFor::Key(signal.key()), Some(until), || {
            !signal.is_ready()
        });
        let is_lost = !signal.is_ready() && (gives_up() || is_hung(handle).unwrap_or(true));
        let mut desktop = DESKTOP.lock();
        let answer = desktop.replies.get(&id)?.result;
        if answer.is_some() || is_lost {
            desktop.replies.remove(&id);
            return answer?.ok();
        }
    }
}

/// The main windows, and whether each one is of a program that ends when whoever has signed in leaves.
/// First, those of the programs that have asked to be told before (`SetProcessShutdownParameters`).
fn main_windows() -> Vec<(u32, bool)> {
    let windows: Vec<_> = {
        let desktop = DESKTOP.lock();
        let handles = desktop.top.iter();
        let windows = handles.filter_map(|&handle| desktop.find(handle));
        windows.map(|one| (one.handle, one.process)).collect()
    };
    let about = |(handle, id)| {
        let process = crate::process::find(id);
        let level = process.as_ref().map_or(0, |one| one.shutdown_order()[0]);
        let ends = process.is_some_and(|process| process.token.ends_with_session());
        (level, handle, ends)
    };
    let mut windows: Vec<_> = windows.into_iter().map(about).collect();
    // Those of the same level stay as they are on the screen.
    windows.sort_by_key(|one| core::cmp::Reverse(one.0));
    let windows = windows.into_iter();
    windows.map(|(_, handle, ends)| (handle, ends)).collect()
}

/// Tells them that this ends, or that in the end it does not, and waits for them to save what they
/// have, all together.
fn tell_end(windows: &[u32], ends: bool, reason: u64) {
    const END: u32 = 0x16;
    const PATIENCE_MS: u64 = 10_000;
    let limit = scheduler::deadline(PATIENCE_MS);
    let mut is_late = || scheduler::ticks() >= limit;
    for &window in windows {
        ask_window(window, END, ends as u64, reason, &mut is_late);
    }
}

/// Those that were not told because only whoever had signed in was leaving, and now the machine is
/// turned off.
pub fn tell_rest_of_end() {
    let rest = main_windows().into_iter().filter(|(_, ends)| !ends);
    tell_end(&rest.map(|(window, _)| window).collect::<Vec<_>>(), true, 0);
}

/// Asks the main windows, one by one, whether the machine can be turned off, and tells them what
/// has been decided. If one refuses, it is brought to the front and nobody else is asked. Those that
/// do not attend do not count, and nobody is asked anything else once `gives_up` says so. If whoever
/// has signed in is only leaving, those of the system go on, and do not find out.
pub fn agree_to_end(is_all: bool, gives_up: &mut dyn FnMut() -> bool) -> bool {
    const ASK: u32 = 0x11;
    /// `ENDSESSION_LOGOFF`.
    const SIGNS_OUT: u64 = 0x8000_0000;
    let reason = if is_all { 0 } else { SIGNS_OUT };
    let windows = main_windows().into_iter();
    let windows = windows.filter(|(_, ends)| is_all || *ends);
    let windows: Vec<u32> = windows.map(|(window, _)| window).collect();
    let mut asked = Vec::new();
    let mut agree = true;
    for &window in &windows {
        if gives_up() {
            break;
        }
        asked.push(window);
        if ask_window(window, ASK, 0, reason, gives_up) == Some(0) {
            agree = false;
            let mut desktop = DESKTOP.lock();
            if desktop.can_activate(window) {
                desktop.switch_to(window);
            }
            break;
        }
    }
    // Everyone finds out if it ends, also whoever could not be asked.
    let told = if agree { windows } else { asked };
    tell_end(&told, agree, reason);
    agree
}

pub fn reply(thread: &UserThread, id: u64, result: u64) {
    let mut desktop = DESKTOP.lock();
    if desktop
        .replies
        .get(&id)
        .is_some_and(|r| r.thread == thread.id)
    {
        desktop.finish_reply(id, Ok(result));
    }
}

pub fn set_timer(thread: &UserThread, handle: u32, id: u64, ms: u64, function: u64) -> Result {
    let mut desktop = DESKTOP.lock();
    let owner = match handle {
        0 => thread.id,
        _ => desktop.owned(thread, handle)?.thread,
    };
    let period = ms.div_ceil(TICK_MS).max(1);
    let timer = Timer {
        window: handle,
        id,
        function,
        period,
        next: scheduler::ticks() + period,
        due: false,
    };
    let timers = &mut desktop.queue(owner).timers;
    timers.retain(|timer| (timer.window, timer.id) != (handle, id));
    timers.push(timer);
    desktop.schedule();
    Ok(())
}

pub fn kill_timer(thread: &UserThread, handle: u32, id: u64) -> Result {
    let mut desktop = DESKTOP.lock();
    let owner = match handle {
        0 => thread.id,
        _ => desktop.owned(thread, handle)?.thread,
    };
    let timers = &mut desktop.queue(owner).timers;
    let before = timers.len();
    timers.retain(|timer| (timer.window, timer.id) != (handle, id));
    let removed = timers.len() < before;
    desktop.schedule();
    removed.then_some(()).ok_or(Status::NOT_FOUND)
}

pub fn set_focus(thread: &UserThread, handle: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    if handle != 0 && desktop.window(handle)?.thread != thread.id {
        return Err(Status::ACCESS_DENIED);
    }
    desktop.queue(thread.id).focus = handle;
    Ok(())
}

/// Brings a main window to the foreground and returns the one that was there.
pub fn set_foreground(thread: &UserThread, handle: u32) -> Result<u32> {
    let mut desktop = DESKTOP.lock();
    let owner = match handle {
        0 => thread.id,
        _ => desktop.window(handle)?.thread,
    };
    if owner != thread.id {
        let old = desktop.foreground;
        desktop.switch_to(handle);
        return Ok(old);
    }
    let old = desktop.set_foreground(handle, thread.id);
    desktop.queue(thread.id).active = handle;
    Ok(old)
}

pub fn set_capture(thread: &UserThread, handle: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    if handle != 0 && desktop.window(handle)?.thread != thread.id {
        return Err(Status::ACCESS_DENIED);
    }
    let old = core::mem::replace(&mut desktop.capture, handle);
    if old != handle && desktop.find(old).is_some_and(|w| w.thread != thread.id) {
        desktop.notify(old, CAPTURE_LOST, handle);
    }
    Ok(())
}

pub fn state(thread: &UserThread) -> InputState {
    let desktop = DESKTOP.lock();
    let queue = desktop.queues.get(&thread.id);
    let capture = desktop.find(desktop.capture);
    InputState {
        focus: queue.map_or(0, |queue| queue.focus) as u64,
        active: queue.map_or(0, |queue| queue.active) as u64,
        capture: capture
            .filter(|window| window.thread == thread.id)
            .map_or(0, |window| window.handle) as u64,
        foreground: desktop.foreground as u64,
        x: desktop.pointer.0,
        y: desktop.pointer.1,
        width: desktop.canvas.width as u32,
        height: desktop.canvas.height as u32,
    }
}

pub fn keys(thread: &UserThread, now: bool) -> [u8; 256] {
    let desktop = DESKTOP.lock();
    match desktop.queues.get(&thread.id) {
        Some(queue) if !now => queue.keys,
        _ => desktop.keys,
    }
}

pub fn set_cursor(shape: u32) {
    DESKTOP.lock().show_shape(shape.min(cursor::LAST));
}

/// Those of the system are drawn in another way.
pub fn show_look() {
    DESKTOP.lock().show_shape_again();
}

/// The largest a pointer drawn by a program can be.
pub const LARGEST_CURSOR: i32 = 256;
/// It is none of the system.
const CUSTOM: u32 = u32::MAX;

pub fn set_cursor_image(mut picture: Picture, instead_of: Option<u32>) -> Result {
    let ((width, height), (left, top)) = (picture.size, picture.hot);
    picture.hot = (left.clamp(0, width - 1), top.clamp(0, height - 1));
    let picture = Arc::new(picture);
    let mut desktop = DESKTOP.lock();
    match instead_of {
        None => {
            desktop.kind = CUSTOM;
            desktop.set_shape(Pointer::Picture(picture));
        }
        Some(cursor::NONE) => return Err(Status::INVALID_PARAMETER),
        Some(shape) if shape > cursor::LAST => return Err(Status::INVALID_PARAMETER),
        Some(shape) => {
            desktop.replaced.insert(shape, picture);
            desktop.show_shape_again();
        }
    }
    Ok(())
}

/// Puts back all those of the system.
pub fn restore_cursors() {
    let mut desktop = DESKTOP.lock();
    desktop.replaced.clear();
    desktop.show_shape_again();
}

/// A system-wide hotkey. Two programs cannot have the same one.
pub fn add_hot_key(thread: &UserThread, window: u32, id: u32, with: u32, key: u16) -> Result {
    let mut desktop = DESKTOP.lock();
    let mut owner = thread.id;
    if window != 0 {
        owner = desktop.owned(thread, window)?.thread;
    }
    let same = |one: &HotKey| one.key == key && (one.with ^ with) & with_key::ALL == 0;
    if desktop.hot_keys.iter().any(same) {
        return Err(Status::OBJECT_NAME_COLLISION);
    }
    desktop.queue(owner);
    desktop.hot_keys.push(HotKey {
        thread: owner,
        window,
        id,
        with,
        key,
    });
    HAS_HOT_KEYS.store(true, Relaxed);
    Ok(())
}

pub fn remove_hot_key(thread: &UserThread, window: u32, id: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    if window != 0 {
        desktop.owned(thread, window)?;
    }
    let is_it = |one: &HotKey| {
        one.window == window && one.id == id && (window != 0 || one.thread == thread.id)
    };
    if !desktop.hot_keys.iter().any(is_it) {
        return Err(Status::NOT_FOUND);
    }
    desktop.remove_hot_keys(is_it);
    Ok(())
}

/// The guardian has had some window. Until then there is nothing to look at.
static HAS_GUARD: AtomicBool = AtomicBool::new(false);

pub fn is_of_guard(handle: u32) -> bool {
    if !HAS_GUARD.load(Relaxed) {
        return false;
    }
    let desktop = DESKTOP.lock();
    desktop.find(handle).is_some_and(|window| window.is_guard)
}

/// Whether the guardian is asking something.
pub fn is_guarded() -> bool {
    if !HAS_GUARD.load(Relaxed) {
        return false;
    }
    DESKTOP.lock().is_guarded()
}

pub fn move_cursor(x: i32, y: i32) {
    if desktop::is_ready() {
        DESKTOP.lock().move_pointer(x, y);
    }
}

pub fn children(handle: u32) -> Result<Vec<u32>> {
    let desktop = DESKTOP.lock();
    Ok(match handle {
        0 => desktop.top.clone(),
        _ => desktop.window(handle)?.children.clone(),
    })
}

pub fn from_point(x: i32, y: i32) -> u32 {
    DESKTOP.lock().at(x, y)
}

/// Whether a window's program has stopped attending to it: it has gone a while without looking at
/// its messages and is not waiting for them either.
pub fn is_hung(handle: u32) -> Result<bool> {
    const PATIENCE: u64 = 5 * scheduler::TICKS_PER_SECOND;
    let (thread, signal) = {
        let mut desktop = DESKTOP.lock();
        let thread = desktop.window(handle)?.thread;
        (thread, desktop.queue(thread).signal.clone())
    };
    let late = scheduler::ticks().saturating_sub(signal.seen.load(Relaxed)) >= PATIENCE;
    // One that has been told to stop is not going to attend to anything, even if it was waiting.
    let attends = || {
        let suspended = scheduler::find(thread).is_some_and(|thread| thread.is_suspended());
        !suspended && scheduler::is_waiting(thread, signal.key())
    };
    Ok(late && !attends())
}

pub fn signal(thread: &UserThread) -> Arc<Signal> {
    DESKTOP.lock().queue(thread.id).signal.clone()
}

pub fn character(thread: &UserThread, lparam: u64) -> u16 {
    let mut desktop = DESKTOP.lock();
    let characters = &mut desktop.queue(thread.id).characters;
    let same = |&(other, _): &(u64, u16)| same_key(other, lparam);
    let at = characters.iter().position(same);
    at.and_then(|at| characters.remove(at)).map_or(0, |c| c.1)
}

pub fn track(thread: &UserThread, handle: u32, on: bool) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?;
    let hovered = desktop.hovered == handle;
    let left = desktop.message(handle, message::MOUSE_LEAVE, 0, 0);
    let queue = desktop.queue(thread.id);
    queue.tracked = if on && hovered { handle } else { 0 };
    if on && !hovered {
        // It had already left.
        queue.posted.push_back(left);
        queue.signal.set();
    }
    Ok(())
}

pub fn set_layer(thread: &UserThread, handle: u32, alpha: u32, key: u32, flags: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.owned(thread, handle)?;
    let has_alpha = flags & (operation::LAYER_ALPHA | operation::LAYER_PIXELS) != 0;
    window.layer = Layer {
        flags,
        alpha: if has_alpha { alpha.min(255) } else { 255 },
        key: key & 0xFF_FFFF,
    };
    // These carry what is drawn in the same call.
    window.blank &= flags & operation::LAYER_PIXELS == 0;
    desktop.redraw(handle);
    Ok(())
}

/// Clips the window. Without a shape, it is shown whole.
pub fn set_region(thread: &UserThread, handle: u32, region: Option<Vec<Rect>>) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?.region = region;
    desktop.redraw(handle);
    Ok(())
}

pub fn set_margin(thread: &UserThread, handle: u32, margin: i32) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?.margin = margin.clamp(0, 64);
    desktop.redraw(handle);
    Ok(())
}

pub fn set_parent(thread: &UserThread, handle: u32, parent: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    if parent != 0 {
        desktop.window(parent)?;
        if desktop.is_inside(parent, handle) {
            return Err(Status::INVALID_PARAMETER);
        }
    }
    desktop.redraw(handle);
    let old = desktop.owned(thread, handle)?.parent;
    desktop.siblings(old).retain(|&other| other != handle);
    desktop.window_mut(handle)?.parent = parent;
    desktop.insert(handle, Placement::TOP);
    desktop.redraw(handle);
    Ok(())
}

pub fn set_clipboard(format: u32, data: Vec<u8>) {
    let mut desktop = DESKTOP.lock();
    desktop.clipboard_changes += 1;
    if format == 0 {
        desktop.clipboard.clear();
        return;
    }
    desktop.clipboard.retain(|(other, _)| *other != format);
    desktop.clipboard.push((format, data));
}

/// `CF_DIB` and `CF_DIBV5`.
pub const IMAGE: u32 = 8;
const LONG_IMAGE: u32 = 17;

/// What there is in that format. From one of the two kinds of images the other one is made.
pub fn clipboard(format: u32) -> Option<Vec<u8>> {
    let desktop = DESKTOP.lock();
    let find = |format: u32| {
        let found = desktop.clipboard.iter().find(|(other, _)| *other == format);
        found.map(|(_, data)| data)
    };
    if let Some(data) = find(format) {
        return Some(data.clone());
    }
    match format {
        IMAGE => picture::shortened(find(LONG_IMAGE)?),
        LONG_IMAGE => picture::lengthened(find(IMAGE)?),
        _ => None,
    }
}

/// `CF_TEXT`, which here is UTF-8, and `CF_UNICODETEXT`.
const NARROW_TEXT: u32 = 1;
const TEXT: u32 = 13;

/// The text there is, with its null.
pub fn clipboard_text() -> Option<Vec<u16>> {
    let mut text: Vec<u16> = match clipboard(TEXT) {
        Some(data) => {
            let units = data.as_chunks().0.iter();
            units.map(|&unit| u16::from_le_bytes(unit)).collect()
        }
        None => {
            let data = clipboard(NARROW_TEXT)?;
            String::from_utf8_lossy(&data).encode_utf16().collect()
        }
    };
    let length = text.iter().position(|&unit| unit == 0);
    text.truncate(length.unwrap_or(text.len()));
    text.push(0);
    Some(text)
}

/// Whether there is something in one of those formats, or that can become one.
pub fn clipboard_has(formats: &[u32]) -> bool {
    let desktop = DESKTOP.lock();
    let mut present = desktop.clipboard.iter();
    present.any(|(format, _)| formats.contains(format))
}

/// The formats that are text, and those that are images.
pub const TEXTS: &[u32] = &[TEXT, NARROW_TEXT];
pub const IMAGES: &[u32] = &[IMAGE, LONG_IMAGE];

/// Replaces everything there was, as a program would, with a text without its null, an image or
/// both. Returns how many times the clipboard has changed.
pub fn replace_clipboard(text: Option<&[u16]>, image: Option<Vec<u8>>) -> u32 {
    const DRAW_CLIPBOARD: u32 = 0x308;
    let text = text.map(|text| {
        let units = text.iter().copied().chain([0]);
        (TEXT, units.flat_map(u16::to_le_bytes).collect())
    });
    let image = image.map(|image| (IMAGE, image));
    let mut desktop = DESKTOP.lock();
    desktop.clipboard_changes += 1;
    desktop.clipboard = text.into_iter().chain(image).collect();
    let viewer = desktop.clipboard_viewer;
    if viewer != 0 {
        let message = desktop.message(viewer, DRAW_CLIPBOARD, 0, 0);
        // It may be gone.
        _ = desktop.post(viewer, message);
    }
    desktop.clipboard_changes
}

/// The window that sees the changes to the clipboard, or zero.
pub fn clipboard_viewer_now() -> u32 {
    DESKTOP.lock().clipboard_viewer
}

/// The window that sees the changes, after setting another if one is given. Zero is none.
pub fn clipboard_viewer(new: Option<u32>) -> Result<u32> {
    let mut desktop = DESKTOP.lock();
    let old = desktop.clipboard_viewer;
    if let Some(new) = new {
        if new != 0 {
            desktop.window(new)?;
        }
        desktop.clipboard_viewer = new;
    }
    Ok(old)
}

pub fn clipboard_formats() -> (Vec<u32>, u32) {
    let desktop = DESKTOP.lock();
    let formats = desktop.clipboard.iter().map(|(format, _)| *format);
    (formats.collect(), desktop.clipboard_changes)
}

/// What kinds of messages a thread has, with the values of `GetQueueStatus`.
pub fn queue_status(thread: &UserThread) -> u32 {
    const KEY: u32 = 0x01;
    const MOUSE_MOVE: u32 = 0x02;
    const MOUSE_BUTTON: u32 = 0x04;
    const POSTED: u32 = 0x08;
    const TIMER: u32 = 0x10;
    const PAINT: u32 = 0x20;
    const SENT: u32 = 0x40;
    let desktop = DESKTOP.lock();
    let Some(queue) = desktop.queues.get(&thread.id) else {
        return 0;
    };
    let mut status = 0;
    for (message, _) in &queue.input {
        status |= match message.message {
            message::MOUSE_MOVE => MOUSE_MOVE,
            other if (message::MOUSE_FIRST..=message::MOUSE_LAST).contains(&other) => MOUSE_BUTTON,
            _ => KEY,
        };
    }
    for (present, bit) in [
        (!queue.posted.is_empty() || queue.quit.is_some(), POSTED),
        (queue.timers.iter().any(|timer| timer.due), TIMER),
        (desktop.unpainted(thread.id, &|_| true).is_some(), PAINT),
        (!queue.sent.is_empty(), SENT),
    ] {
        if present {
            status |= bit;
        }
    }
    status
}
