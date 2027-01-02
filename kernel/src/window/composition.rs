//! What the compositor of Windows (`dwm.exe`) does besides putting one window on top of another: the
//! frame that goes into the client area, the windows that are not seen although they do not know it,
//! and the thumbnails of other windows. What programs ask of it is in `dwmapi.dll`.
//!
//! Here there is no program apart: the thread `escritorio` composes, and the processor does it.

use super::{DESKTOP, Desktop, MAX_SIZE, Result, Window};
use crate::desktop::{self, Canvas};
use crate::process::UserThread;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::{Status, integrity};
use comun::window::{Rect, ThumbnailChange, style};

/// The frame that is seen behind the client area.
pub struct Pane {
    /// Left, right, top and bottom.
    pub margins: [i32; 4],
    pub color: u32,
    pub is_clear: bool,
    /// The top of the frame, and how large it is.
    pub strip: Vec<u32>,
    pub strip_size: (i32, i32),
}

impl Pane {
    /// The part of the client area in which there is no frame. Both are relative to the same place.
    fn hole(&self, client: &Rect) -> Rect {
        let [left, right, top, bottom] = self.margins;
        if self.margins.iter().any(|&margin| margin < 0) {
            return Rect::default();
        }
        let hole = Rect::new(
            client.left.saturating_add(left),
            client.top.saturating_add(top),
            client.right.saturating_sub(right),
            client.bottom.saturating_sub(bottom),
        );
        match hole.is_empty() {
            true => Rect::default(),
            false => hole,
        }
    }

    /// Draws the pixels of a window, which is at `frame`, on top of its frame.
    pub(super) fn draw(&self, canvas: &mut Canvas, window: &Window, frame: Rect, shown: &Rect) {
        let (width, corner) = (window.size.0, (frame.left, frame.top));
        let client = window.client.offset(frame.left, frame.top);
        // What is not of the client area has no opacity: it is the usual frame.
        for part in around(shown, &client) {
            canvas.copy(&window.pixels, width, corner, &part);
        }
        let client = client.intersect(shown);
        if client.is_empty() {
            return;
        }
        let hole = self.hole(&window.client.offset(frame.left, frame.top));
        for part in around(&client, &hole) {
            canvas.fill(&part, self.color);
            let (strip_width, strip_height) = self.strip_size;
            let strip = Rect::sized(frame.left, frame.top, strip_width, strip_height);
            let strip = strip.intersect(&part);
            if !strip.is_empty() {
                canvas.copy(&self.strip, strip_width, corner, &strip);
            }
            canvas.blend(&window.pixels, width, corner, &part, |over, under| {
                desktop::over_with_alpha(over, under, 255)
            });
        }
        let hole = hole.intersect(&client);
        match self.is_clear {
            _ if hole.is_empty() => {}
            true => canvas.blend(&window.pixels, width, corner, &hole, |over, under| {
                desktop::over_with_alpha(over, under, 255)
            }),
            false => canvas.copy(&window.pixels, width, corner, &hole),
        }
    }
}

/// What is left of an area without another one, in up to four pieces.
fn around(whole: &Rect, without: &Rect) -> impl Iterator<Item = Rect> + use<> {
    let (whole, hole) = (*whole, without.intersect(whole));
    let pieces = match hole.is_empty() {
        true => [whole, Rect::default(), Rect::default(), Rect::default()],
        false => [
            Rect::new(whole.left, whole.top, whole.right, hole.top),
            Rect::new(whole.left, hole.bottom, whole.right, whole.bottom),
            Rect::new(whole.left, hole.top, hole.left, hole.bottom),
            Rect::new(hole.right, hole.top, whole.right, hole.bottom),
        ],
    };
    pieces.into_iter().filter(|piece| !piece.is_empty())
}

/// A window that is seen inside another one.
pub struct Thumbnail {
    id: u64,
    process: u64,
    /// The one that shows it.
    target: u32,
    source: u32,
    look: ThumbnailChange,
}

/// With more, a program would only be taking memory.
const MOST_THUMBNAILS: usize = 256;

/// What is seen of a main window, relative to its corner.
fn seen(window: &Window, only_client: bool) -> Rect {
    let (width, height) = window.size;
    let whole = Rect::sized(0, 0, width, height);
    match only_client {
        true => window.client.intersect(&whole),
        false => Rect::new(
            window.margin,
            0,
            width - window.margin,
            height - window.margin,
        )
        .intersect(&whole),
    }
}

/// The pixels of a side of the original that go into one of the thumbnail: some of those that there
/// are, so that one of a large window does not take long.
fn samples(at: i32, target: i32, start: i32, size: i32) -> impl Iterator<Item = i32> + Clone {
    const MOST: i64 = 4;
    let edge = |at: i32| at as i64 * size as i64 / target as i64;
    let (from, to) = (edge(at), edge(at + 1));
    let count = (to - from).clamp(1, MOST);
    (0..count).map(move |n| start + (from + n * (to - from) / count) as i32)
}

impl Desktop {
    /// The main window in which another one is.
    fn root(&self, handle: u32) -> u32 {
        let mut handle = handle;
        while let Some(window) = self.find(handle).filter(|window| window.parent != 0) {
            handle = window.parent;
        }
        handle
    }

    pub(super) fn is_cloaked(&self, window: &Window) -> bool {
        match window.parent {
            0 => window.is_cloaked,
            _ => self
                .find(self.root(window.handle))
                .is_some_and(|root| root.is_cloaked),
        }
    }

    /// Something of a window has changed: whoever shows it has to be composed.
    pub(super) fn redraw_thumbnails(&self, handle: u32) {
        if self.thumbnails.is_empty() {
            return;
        }
        let root = self.root(handle);
        let all = self.thumbnails.iter();
        all.filter(|one| one.source == root)
            .for_each(|one| self.redraw_thumbnail(one));
    }

    fn redraw_thumbnail(&self, one: &Thumbnail) {
        if let Some(target) = self.find(one.target) {
            desktop::damage(
                self.place_of(one, target)
                    .intersect(&self.visible_area(target)),
            );
        }
    }

    /// On the screen.
    fn place_of(&self, one: &Thumbnail, target: &Window) -> Rect {
        let client = self.client(target);
        one.look.place.offset(client.left, client.top)
    }

    /// Those that a window shows, on top of what it has drawn.
    pub(super) fn draw_thumbnails(&self, canvas: &mut Canvas, handle: u32, area: &Rect) {
        for one in self.thumbnails.iter().filter(|one| one.target == handle) {
            let (Some(target), Some(source)) = (self.find(one.target), self.find(one.source))
            else {
                continue;
            };
            let shown = self.visible_area(target).intersect(&self.client(target));
            let place = self.place_of(one, target);
            let shown = shown.intersect(&place).intersect(area);
            let is_seen = one.look.is_visible != 0 && source.style & style::VISIBLE != 0;
            if is_seen && !shown.is_empty() {
                self.draw_reduced(canvas, source, &one.look, &place, &shown);
            }
        }
    }

    fn draw_reduced(
        &self,
        canvas: &mut Canvas,
        source: &Window,
        look: &ThumbnailChange,
        place: &Rect,
        shown: &Rect,
    ) {
        let whole = seen(source, look.only_client != 0);
        let part = match look.which & ThumbnailChange::PART {
            0 => whole,
            _ => look.part.offset(whole.left, whole.top).intersect(&whole),
        };
        if part.is_empty() {
            return;
        }
        // Row by row: this way there is no need for another image as large as the window.
        let mut row = Canvas::EMPTY;
        row.width = source.size.0;
        row.height = 1;
        row.pixels = alloc::vec![0; source.size.0 as usize];
        let line_of_source = Rect::sized(0, 0, row.width, 1);
        let mut sums = alloc::vec![[0u32; 4]; shown.width() as usize];
        for y in shown.top..shown.bottom {
            sums.fill([0; 4]);
            for from in samples(y - place.top, place.height(), part.top, part.height()) {
                row.pixels.fill(0);
                let frame = Rect::sized(0, -from, source.size.0, source.size.1);
                self.draw_part(&mut row, source, frame, &line_of_source);
                for (sum, x) in sums.iter_mut().zip(shown.left..) {
                    for from in samples(x - place.left, place.width(), part.left, part.width()) {
                        let [_, red, green, blue] = row.pixels[from as usize].to_be_bytes();
                        for (sum, value) in sum.iter_mut().zip([1, red, green, blue]) {
                            *sum += value as u32;
                        }
                    }
                }
            }
            let line = (y * canvas.width + shown.left) as usize;
            for (under, [count, red, green, blue]) in canvas.pixels[line..].iter_mut().zip(&sums) {
                let [red, green, blue] = [red, green, blue].map(|sum| sum / count);
                *under = desktop::mix(red << 16 | green << 8 | blue, *under, look.opacity);
            }
        }
    }

    fn thumbnail(&mut self, process: u64, id: u64) -> Result<usize> {
        let is_it = |one: &Thumbnail| one.id == id && one.process == process;
        let at = self.thumbnails.iter().position(is_it);
        at.ok_or(Status::INVALID_PARAMETER)
    }
}

/// What programs ask for.
pub fn set_glass(thread: &UserThread, handle: u32, pane: Option<Pane>) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?.pane = pane.map(Box::new);
    desktop.redraw(handle);
    Ok(())
}

/// Only the main windows: the others go with theirs.
pub fn set_cloak(thread: &UserThread, handle: u32, is_cloaked: bool) -> Result {
    let mut desktop = DESKTOP.lock();
    if desktop.owned(thread, handle)?.parent != 0 {
        return Err(Status::INVALID_PARAMETER);
    }
    // Before and after: once cloaked it takes no space.
    desktop.redraw(handle);
    desktop.owned(thread, handle)?.is_cloaked = is_cloaked;
    desktop.redraw(handle);
    Ok(())
}

pub fn is_cloaked(handle: u32) -> Result<bool> {
    let desktop = DESKTOP.lock();
    Ok(desktop.is_cloaked(desktop.window(handle)?))
}

/// The program never gets the pixels, so it may be of any window, like in Windows, except for those
/// of the guardian: what they ask is only for their place.
pub fn add_thumbnail(thread: &UserThread, target: u32, source: u32) -> Result<u64> {
    let mut desktop = DESKTOP.lock();
    let process = thread.process.id;
    let is_main = |window: &Window| window.parent == 0;
    if target == source || !is_main(desktop.owned(thread, target)?) {
        return Err(Status::INVALID_PARAMETER);
    }
    let other = desktop.window(source)?;
    if !is_main(other) {
        return Err(Status::INVALID_PARAMETER);
    }
    if other.is_guard && thread.level() < integrity::SYSTEM {
        return Err(Status::ACCESS_DENIED);
    }
    let of_process = desktop
        .thumbnails
        .iter()
        .filter(|one| one.process == process);
    if of_process.count() >= MOST_THUMBNAILS {
        return Err(Status::NO_MEMORY);
    }
    desktop.last_thumbnail += 1;
    let id = desktop.last_thumbnail;
    let look = ThumbnailChange {
        opacity: 255,
        ..ThumbnailChange::default()
    };
    desktop.thumbnails.push(Thumbnail {
        id,
        process,
        target,
        source,
        look,
    });
    Ok(id)
}

pub fn set_thumbnail(thread: &UserThread, id: u64, change: &ThumbnailChange) -> Result {
    let is_large = |area: &Rect| area.width() > MAX_SIZE || area.height() > MAX_SIZE;
    if change.which & !ThumbnailChange::ALL != 0 || is_large(&change.place) {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut desktop = DESKTOP.lock();
    let at = desktop.thumbnail(thread.process.id, id)?;
    desktop.redraw_thumbnail(&desktop.thumbnails[at]);
    let look = &mut desktop.thumbnails[at].look;
    look.which |= change.which;
    for (which, to, from) in [
        (ThumbnailChange::PLACE, &mut look.place, change.place),
        (ThumbnailChange::PART, &mut look.part, change.part),
    ] {
        if change.which & which != 0 {
            *to = from;
        }
    }
    for (which, to, from) in [
        (
            ThumbnailChange::OPACITY,
            &mut look.opacity,
            change.opacity.min(255),
        ),
        (
            ThumbnailChange::IS_VISIBLE,
            &mut look.is_visible,
            change.is_visible,
        ),
        (
            ThumbnailChange::ONLY_CLIENT,
            &mut look.only_client,
            change.only_client,
        ),
    ] {
        if change.which & which != 0 {
            *to = from;
        }
    }
    desktop.redraw_thumbnail(&desktop.thumbnails[at]);
    Ok(())
}

pub fn remove_thumbnail(thread: &UserThread, id: u64) -> Result {
    let mut desktop = DESKTOP.lock();
    let at = desktop.thumbnail(thread.process.id, id)?;
    let gone = desktop.thumbnails.remove(at);
    desktop.redraw_thumbnail(&gone);
    Ok(())
}

pub fn thumbnail_size(thread: &UserThread, id: u64) -> Result<[i32; 2]> {
    let mut desktop = DESKTOP.lock();
    let at = desktop.thumbnail(thread.process.id, id)?;
    let (source, look) = (desktop.thumbnails[at].source, desktop.thumbnails[at].look);
    let area = seen(desktop.window(source)?, look.only_client != 0);
    Ok([area.width(), area.height()])
}

impl Desktop {
    /// A window is going away: nobody shows it any more, nor does it show others.
    pub(super) fn forget_thumbnails(&mut self, handle: u32) {
        self.redraw_thumbnails(handle);
        self.thumbnails
            .retain(|one| one.source != handle && one.target != handle);
    }
}
