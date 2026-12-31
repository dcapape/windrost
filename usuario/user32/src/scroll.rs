//! Scroll bars: those a window has in its frame and the `ScrollBar` control, which only differ in
//! where they are and whom they notify.

use crate::controls::{self, common, notified};
use crate::frame::{self, drag};
use crate::graphics::{self, Direction, fill, theme};
use crate::input::{KillTimer, SetTimer};
use crate::message::send;
use crate::native::*;
use crate::notice::SetFocus;
use crate::paint::{GetDC, GetWindowDC, ReleaseDC, invalidate};
use crate::window::{self, SetWindowPos, swp, with};
use crate::{Bool, FALSE, TRUE};

/// Width of the vertical ones and height of the horizontal ones.
pub const SIZE: i32 = 17;
/// Minimum size of the thumb.
const LEAST_THUMB: i32 = 8;

/// Which of the bars, as in the Windows functions.
pub const HORIZONTAL: i32 = 0;
pub const VERTICAL: i32 = 1;
const CONTROL: i32 = 2;
const BOTH: i32 = 3;

/// What is requested, in `WM_HSCROLL` and `WM_VSCROLL`.
pub mod order {
    pub const LINE_BACK: u32 = 0;
    pub const LINE_FORWARD: u32 = 1;
    pub const PAGE_BACK: u32 = 2;
    pub const PAGE_FORWARD: u32 = 3;
    pub const THUMB_POSITION: u32 = 4;
    pub const THUMB_TRACK: u32 = 5;
    pub const FIRST: u32 = 6;
    pub const LAST: u32 = 7;
    pub const END: u32 = 8;
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Part {
    #[default]
    None,
    Back,
    PageBack,
    Thumb,
    PageForward,
    Forward,
}

/// A bar. Its place comes from that of the window.
#[derive(Clone, Copy, Default)]
pub struct Bar {
    minimum: i32,
    maximum: i32,
    page: i32,
    position: i32,
    /// The window has or has had this bar.
    exists: bool,
    /// Disabled arrows: 1 the first and 2 the second.
    disabled: u32,
    /// What is under the mouse.
    hot: Part,
    pressed: Part,
    /// When dragging, where the thumb is and which position corresponds to it.
    dragged: Option<(i32, i32)>,
}

impl Bar {
    /// The one of the frame of a window, when it is added.
    const fn standard() -> Self {
        Self {
            exists: true,
            minimum: 0,
            maximum: 100,
            page: 0,
            position: 0,
            disabled: 0,
            hot: Part::None,
            pressed: Part::None,
            dragged: None,
        }
    }

    /// The highest position: with pages, the end is when the last one is seen.
    fn last(&self) -> i32 {
        self.maximum - (self.page - 1).max(0)
    }

    /// Everything is visible. Also if the numbers do not fit, as in Windows.
    fn is_useless(&self) -> bool {
        self.last().wrapping_sub(self.minimum) <= 0
    }

    fn is_disabled(&self) -> bool {
        self.disabled == DISABLE_BOTH
    }

    fn change(&mut self, info: &ScrollInfo) {
        if info.mask & mask::PAGE != 0 {
            self.page = info.page.min(i32::MAX as u32) as i32;
        }
        if info.mask & mask::POSITION != 0 {
            self.position = info.position;
        }
        if info.mask & mask::RANGE != 0 {
            self.minimum = info.minimum;
            self.maximum = info.maximum.max(info.minimum);
        }
        let range = self.maximum.wrapping_sub(self.minimum);
        self.page = self.page.min(range.wrapping_add(1).max(0)).max(0);
        self.position = self.position.min(self.last()).max(self.minimum);
    }
}

/// `value * numerator / denominator`, redondeado.
fn scale(value: i32, numerator: i32, denominator: i32) -> i32 {
    match denominator as i64 {
        ..=0 => 0,
        denominator => ((value as i64 * numerator as i64 + denominator / 2) / denominator) as i32,
    }
}

/// Layout of a bar along its length.
struct Layout {
    length: i32,
    arrow: i32,
    /// Start and size of the thumb, if visible.
    thumb: Option<(i32, i32)>,
}

impl Layout {
    fn new(bar: &Bar, length: i32) -> Self {
        let arrow = SIZE.min(length / 2);
        let track = length - 2 * arrow;
        let size = match bar.page {
            0 => SIZE,
            page => scale(track, page, bar.maximum - bar.minimum + 1).max(LEAST_THUMB),
        };
        let fits = size <= track && !bar.is_useless() && !bar.is_disabled();
        let thumb = fits.then(|| {
            let start = bar.dragged.map_or_else(
                || {
                    let (done, all) = (bar.position - bar.minimum, bar.last() - bar.minimum);
                    arrow + scale(track - size, done, all)
                },
                |dragged| dragged.0,
            );
            (start, size)
        });
        Self {
            length,
            arrow,
            thumb,
        }
    }

    fn part(&self, at: i32) -> Part {
        let (start, size) = self.thumb.unwrap_or((self.length - self.arrow, 0));
        match at {
            _ if at < self.arrow => Part::Back,
            _ if at >= self.length - self.arrow => Part::Forward,
            _ if self.thumb.is_none() => Part::None,
            _ if at < start => Part::PageBack,
            _ if at < start + size => Part::Thumb,
            _ => Part::PageForward,
        }
    }
}

/// Reads or changes one of the bars of a window.
fn with_bar<T>(window: u64, which: i32, action: impl FnOnce(&mut Bar) -> T) -> Option<T> {
    let bits = info(window)?.style & (ws::HORIZONTAL_SCROLL | ws::VERTICAL_SCROLL);
    with(window, |window| {
        let bar = window.bars.get_mut(which as usize)?;
        // The bar has been added through the style.
        if !bar.exists && which != CONTROL && bits & bit_of(which) != 0 {
            *bar = Bar::standard();
        }
        Some(action(bar))
    })
    .flatten()
}

/// Style of a window with that bar.
const fn bit_of(which: i32) -> u32 {
    match which {
        HORIZONTAL => ws::HORIZONTAL_SCROLL,
        VERTICAL => ws::VERTICAL_SCROLL,
        _ => ws::HORIZONTAL_SCROLL | ws::VERTICAL_SCROLL,
    }
}

fn is_vertical(window: u64, which: i32) -> bool {
    const VERTICAL_CONTROL: u32 = 1;
    match which {
        CONTROL => info(window).is_some_and(|info| info.style & VERTICAL_CONTROL != 0),
        which => which == VERTICAL,
    }
}

/// What the bars of a window take up on the right and at the bottom.
pub fn insets(style: u32, width: i32, height: i32) -> (i32, i32) {
    (
        if style & ws::VERTICAL_SCROLL != 0 && width >= SIZE {
            SIZE
        } else {
            0
        },
        if style & ws::HORIZONTAL_SCROLL != 0 && height > SIZE {
            SIZE
        } else {
            0
        },
    )
}

/// Place on the screen of a bar, if visible.
fn place(info: &WindowInfo, which: i32) -> Option<Rect> {
    let (client, frame) = (info.client, info.frame);
    let shown = |style: u32| info.style & style != 0;
    match which {
        CONTROL => Some(client),
        VERTICAL if shown(ws::VERTICAL_SCROLL) && client.right + SIZE <= frame.right => Some(
            Rect::new(client.right, client.top, client.right + SIZE, client.bottom),
        ),
        HORIZONTAL if shown(ws::HORIZONTAL_SCROLL) && client.bottom + SIZE <= frame.bottom => {
            Some(Rect::new(
                client.left,
                client.bottom,
                client.right,
                client.bottom + SIZE,
            ))
        }
        _ => None,
    }
}

/// The client area with the bars, which go inside the border.
pub fn with_bars(info: &WindowInfo) -> Rect {
    [HORIZONTAL, VERTICAL]
        .into_iter()
        .filter_map(|which| place(info, which))
        .fold(info.client, |area, bar| {
            Rect::new(
                area.left,
                area.top,
                area.right.max(bar.right),
                area.bottom.max(bar.bottom),
            )
        })
}

/// Frame bar at a point of the screen.
pub fn hit_test(info: &WindowInfo, x: i32, y: i32) -> Option<i32> {
    let inside = |which| place(info, which).is_some_and(|area| area.contains(x, y));
    match () {
        _ if inside(VERTICAL) => Some(hit::VERTICAL_SCROLL),
        _ if inside(HORIZONTAL) => Some(hit::HORIZONTAL_SCROLL),
        _ if with_bars(info).contains(x, y) && !info.client.contains(x, y) => {
            Some(hit::SIZE_CORNER)
        }
        _ => None,
    }
}

// Dibujo.

fn draw(context: u64, area: &Rect, bar: &Bar, vertical: bool, track: u64) {
    let length = if vertical {
        area.height()
    } else {
        area.width()
    };
    let layout = Layout::new(bar, length);
    let slice = |start: i32, size: i32| match vertical {
        true => Rect::sized(area.left, area.top + start, area.width(), size),
        false => Rect::sized(area.left + start, area.top, size, area.height()),
    };
    unsafe { graphics::FillRect(context, area, track) };
    let ends = match vertical {
        true => [Direction::Up, Direction::Down],
        false => [Direction::Left, Direction::Right],
    };
    let arrows = [
        (Part::Back, 1, 0, ends[0]),
        (Part::Forward, 2, length - layout.arrow, ends[1]),
    ];
    for (part, bit, start, direction) in arrows {
        let place = slice(start, layout.arrow);
        let (back, color) = match () {
            _ if bar.disabled & bit != 0 => (None, theme::arrow_disabled()),
            _ if bar.pressed == part => (Some(theme::thumb_pressed()), theme::thumb_sign()),
            _ if bar.hot == part => (Some(theme::arrow_hot()), theme::text()),
            _ => (None, theme::arrow()),
        };
        if let Some(back) = back {
            fill(context, &place, back);
        }
        graphics::chevron(context, &place, direction, color);
    }
    if let Some((start, size)) = layout.thumb {
        let color = match () {
            _ if bar.pressed == Part::Thumb => theme::thumb_pressed(),
            _ if bar.hot == Part::Thumb => theme::thumb_hot(),
            _ => theme::thumb(),
        };
        fill(context, &slice(start, size), color);
    }
}

fn track_brush() -> u64 {
    graphics::GetSysColorBrush(graphics::BUTTON_FACE)
}

/// Draws those of the frame, with a context of the whole window.
pub fn draw_in_frame(window: u64, info: &WindowInfo, context: u64) {
    let places = [HORIZONTAL, VERTICAL].map(|which| place(info, which));
    for (which, area) in (HORIZONTAL..).zip(places) {
        if let (Some(area), Some(bar)) = (area, with_bar(window, which, |bar| *bar)) {
            let area = area.offset(-info.frame.left, -info.frame.top);
            draw(context, &area, &bar, which == VERTICAL, track_brush());
        }
    }
    if let [Some(horizontal), Some(vertical)] = places {
        let corner = Rect::new(
            vertical.left,
            horizontal.top,
            vertical.right,
            horizontal.bottom,
        );
        let corner = corner.offset(-info.frame.left, -info.frame.top);
        fill(context, &corner, theme::track());
    }
}

fn redraw(window: u64, which: i32) {
    let Some(info) = info(window).filter(|info| info.visible != 0) else {
        return;
    };
    if which == CONTROL {
        let context = GetDC(window);
        draw_control(window, context, &controls::client(window));
        ReleaseDC(window, context);
    } else if let Some(area) = place(&info, which)
        && let Some(bar) = with_bar(window, which, |bar| *bar)
    {
        let context = GetWindowDC(window);
        let area = area.offset(-info.frame.left, -info.frame.top);
        draw(context, &area, &bar, which == VERTICAL, track_brush());
        ReleaseDC(window, context);
    }
}

// Mouse.

/// Part of a bar at a point of the screen.
fn part_at(window: u64, which: i32, x: i32, y: i32) -> Part {
    let Some(area) = info(window).and_then(|info| place(&info, which)) else {
        return Part::None;
    };
    if !area.contains(x, y) {
        return Part::None;
    }
    let (at, length) = match is_vertical(window, which) {
        true => (y - area.top, area.height()),
        false => (x - area.left, area.width()),
    };
    with_bar(window, which, |bar| Layout::new(bar, length).part(at)).unwrap_or_default()
}

fn set_hot(window: u64, which: i32, part: Part) {
    let old = with_bar(window, which, |bar| core::mem::replace(&mut bar.hot, part));
    if old.is_some_and(|old| old != part) {
        redraw(window, which);
    }
}

/// The mouse passes over an area of the window: darkens the part of the bar it points at.
pub fn hover(window: u64, zone: i32, x: i32, y: i32) {
    for (which, own) in [
        (HORIZONTAL, hit::HORIZONTAL_SCROLL),
        (VERTICAL, hit::VERTICAL_SCROLL),
    ] {
        let part = match zone == own {
            true => part_at(window, which, x, y),
            false => Part::None,
        };
        set_hot(window, which, part);
        if part != Part::None {
            let _ = request(operation::TRACK, window, [1, 0, 0, 0]);
        }
    }
}

/// The mouse has left the window.
pub fn leave(window: u64) {
    for which in [HORIZONTAL, VERTICAL, CONTROL] {
        set_hot(window, which, Part::None);
    }
}

/// Notifies whoever moves what is seen.
fn notify(window: u64, which: i32, order: u32, position: i32) {
    let message = match is_vertical(window, which) {
        true => wm::VERTICAL_SCROLL,
        false => wm::HORIZONTAL_SCROLL,
    };
    let (target, control) = match which {
        CONTROL => (notified(window), window),
        _ => (window, 0),
    };
    let wparam = (position as u16 as u64) << 16 | order as u64;
    send(target, message, wparam, control);
}

/// Follows the mouse from the moment it is pressed on a bar until it is released.
pub fn track(window: u64, which: i32, x: i32, y: i32) {
    const TIMER: u64 = frame::DRAG_TIMER;
    const FIRST_MS: u32 = 250;
    const REPEAT_MS: u32 = 50;
    /// How far the mouse can stray from the thumb without it going back to its place.
    const REACH: i32 = 8 * SIZE;
    let part = part_at(window, which, x, y);
    let Some(area) = info(window).and_then(|info| place(&info, which)) else {
        return;
    };
    let vertical = is_vertical(window, which);
    let length = if vertical {
        area.height()
    } else {
        area.width()
    };
    let Some(before) = with_bar(window, which, |bar| *bar) else {
        return;
    };
    let layout = Layout::new(&before, length);
    let order = match part {
        Part::Back if before.disabled & 1 == 0 => order::LINE_BACK,
        Part::Forward if before.disabled & 2 == 0 => order::LINE_FORWARD,
        Part::PageBack => order::PAGE_BACK,
        Part::PageForward => order::PAGE_FORWARD,
        Part::Thumb => order::THUMB_TRACK,
        _ => return,
    };
    let press = |part: Part| {
        let old = with_bar(window, which, |bar| {
            core::mem::replace(&mut bar.pressed, part)
        });
        if old.is_some_and(|old| old != part) {
            redraw(window, which);
        }
    };
    press(part);
    if part == Part::Thumb {
        let (start, size) = layout.thumb.unwrap_or_default();
        let grabbed = if vertical { y } else { x };
        let room = length - 2 * layout.arrow - size;
        let mut last = before.position;
        notify(window, which, order::THUMB_TRACK, last);
        drag(window, |message| {
            let far = Rect::new(
                area.left - REACH,
                area.top - REACH,
                area.right + REACH,
                area.bottom + REACH,
            );
            let moved = match far.contains(message.x, message.y) {
                true => (if vertical { message.y } else { message.x }) - grabbed,
                false => 0,
            };
            let at = (start - layout.arrow + moved).clamp(0, room);
            let position = match moved {
                0 => before.position,
                _ => before.minimum + scale(at, before.last() - before.minimum, room),
            };
            let dragged = Some((layout.arrow + at, position));
            let old = with_bar(window, which, |bar| {
                core::mem::replace(&mut bar.dragged, dragged)
            });
            match old {
                None => return false,
                Some(old) if old != dragged => redraw(window, which),
                Some(_) => {}
            }
            if position != last {
                last = position;
                notify(window, which, order::THUMB_TRACK, position);
            }
            message.message != wm::LEFT_UP
        });
        notify(window, which, order::THUMB_POSITION, last);
        with_bar(window, which, |bar| bar.dragged = None);
    } else {
        notify(window, which, order, 0);
        SetTimer(window, TIMER, FIRST_MS, 0);
        let mut over = true;
        drag(window, |message| {
            if message.message == wm::TIMER {
                SetTimer(window, TIMER, REPEAT_MS, 0);
                // In the track it stops when the thumb reaches the mouse.
                let state = state();
                if over && part_at(window, which, state.x, state.y) == part {
                    notify(window, which, order, 0);
                }
            } else {
                over = part_at(window, which, message.x, message.y) == part;
                press(if over { part } else { Part::None });
            }
            message.message != wm::LEFT_UP
        });
        KillTimer(window, TIMER);
    }
    press(Part::None);
    notify(window, which, order::END, 0);
    // It may have been released elsewhere.
    let state = state();
    set_hot(window, which, part_at(window, which, state.x, state.y));
    redraw(window, which);
}

// Windows functions.

pub mod mask {
    pub const RANGE: u32 = 1;
    pub const PAGE: u32 = 2;
    pub const POSITION: u32 = 4;
    pub const DISABLE_USELESS: u32 = 8;
    pub const TRACKED: u32 = 0x10;
    pub const ALL: u32 = RANGE | PAGE | POSITION | TRACKED;
}

const DISABLE_BOTH: u32 = 3;

/// `SCROLLINFO`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ScrollInfo {
    pub size: u32,
    pub mask: u32,
    pub minimum: i32,
    pub maximum: i32,
    pub page: u32,
    pub position: i32,
    pub tracked: i32,
}

/// Changes a bar and, according to what is left to scroll, shows or removes it.
fn set(window: u64, which: i32, info: &ScrollInfo, repaint: bool) -> i32 {
    let Some((bar, changed)) = with_bar(window, which, |bar| {
        let old = *bar;
        if !bar.exists && info.mask & mask::RANGE == 0 {
            return (old, false);
        }
        bar.exists = true;
        bar.change(info);
        if info.mask & mask::DISABLE_USELESS != 0 {
            bar.disabled = if bar.is_useless() { DISABLE_BOTH } else { 0 };
        }
        let numbers = |bar: &Bar| {
            let range = (bar.minimum, bar.maximum);
            (range, bar.page, bar.position, bar.disabled)
        };
        (*bar, numbers(&old) != numbers(bar))
    }) else {
        return 0;
    };
    if which != CONTROL
        && bar.exists
        && info.mask & (mask::RANGE | mask::PAGE | mask::DISABLE_USELESS) != 0
    {
        if info.mask & mask::DISABLE_USELESS == 0 && bar.is_useless() {
            show(window, which, false);
            return bar.position;
        }
        show(window, which, true);
    }
    if repaint && changed {
        redraw(window, which);
    }
    bar.position
}

fn get(window: u64, which: i32, info: &mut ScrollInfo) -> bool {
    let Some(bar) = with_bar(window, which, |bar| *bar).filter(|bar| bar.exists) else {
        set_error(error::NO_SCROLL_BARS);
        return false;
    };
    if info.mask & mask::PAGE != 0 {
        info.page = bar.page as u32;
    }
    if info.mask & mask::POSITION != 0 {
        info.position = bar.position;
    }
    if info.mask & mask::TRACKED != 0 {
        info.tracked = bar.dragged.map_or(bar.position, |dragged| dragged.1);
    }
    if info.mask & mask::RANGE != 0 {
        (info.minimum, info.maximum) = (bar.minimum, bar.maximum);
    }
    info.mask & (mask::RANGE | mask::PAGE | mask::POSITION | mask::TRACKED) != 0
}

/// Shows or removes the frame bars. Returns whether there was anything to change.
fn show(window: u64, which: i32, shown: bool) -> bool {
    let bits = bit_of(which);
    let Some(info) = info(window) else {
        return false;
    };
    let style = match shown {
        true => info.style | bits,
        false => info.style & !bits,
    };
    if style == info.style {
        return false;
    }
    window::set_styles(window, style, info.ex_style);
    const KEEP: u32 = swp::NO_SIZE | swp::NO_MOVE | swp::NO_ORDER | swp::NO_ACTIVATE;
    SetWindowPos(window, 0, 0, 0, 0, 0, KEEP | swp::FRAME_CHANGED);
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetScrollInfo(
    window: u64,
    which: i32,
    info: *const ScrollInfo,
    repaint: Bool,
) -> i32 {
    match which {
        CONTROL => send(window, sbm::SET_INFO, repaint as u64, info as u64) as i32,
        _ => set(window, which, unsafe { &*info }, repaint != 0),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetScrollInfo(
    window: u64,
    which: i32,
    info: *mut ScrollInfo,
) -> Bool {
    match which {
        CONTROL => (send(window, sbm::GET_INFO, 0, info as u64) != 0) as Bool,
        _ => get(window, which, unsafe { &mut *info }) as Bool,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetScrollPos(window: u64, which: i32, position: i32, repaint: Bool) -> i32 {
    if which == CONTROL {
        return send(
            window,
            sbm::SET_POSITION,
            position as u32 as u64,
            repaint as u64,
        ) as i32;
    }
    let old = GetScrollPos(window, which);
    let info = ScrollInfo {
        mask: mask::POSITION,
        position,
        ..ScrollInfo::default()
    };
    set(window, which, &info, repaint != 0);
    old
}

#[unsafe(no_mangle)]
pub extern "system" fn GetScrollPos(window: u64, which: i32) -> i32 {
    match which {
        CONTROL => send(window, sbm::GET_POSITION, 0, 0) as i32,
        _ => {
            let mut info = ScrollInfo {
                mask: mask::POSITION,
                ..ScrollInfo::default()
            };
            get(window, which, &mut info);
            info.position
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetScrollRange(
    window: u64,
    which: i32,
    minimum: i32,
    maximum: i32,
    repaint: Bool,
) -> Bool {
    if which == CONTROL {
        let message = match repaint {
            0 => sbm::SET_RANGE,
            _ => sbm::SET_RANGE_REDRAW,
        };
        send(
            window,
            message,
            minimum as u32 as u64,
            maximum as u32 as u64,
        );
        return TRUE;
    }
    let info = ScrollInfo {
        mask: mask::RANGE,
        minimum,
        maximum,
        ..ScrollInfo::default()
    };
    set(window, which, &info, repaint != 0);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetScrollRange(
    window: u64,
    which: i32,
    minimum: *mut i32,
    maximum: *mut i32,
) -> Bool {
    if which == CONTROL {
        send(window, sbm::GET_RANGE, minimum as u64, maximum as u64);
        return TRUE;
    }
    let range = with_bar(window, which, |bar| (bar.minimum, bar.maximum));
    unsafe {
        if let Some(minimum) = minimum.as_mut() {
            *minimum = range.unwrap_or_default().0;
        }
        if let Some(maximum) = maximum.as_mut() {
            *maximum = range.unwrap_or_default().1;
        }
    }
    range.is_some() as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowScrollBar(window: u64, which: i32, shown: Bool) -> Bool {
    if which == CONTROL {
        window::ShowWindow(window, if shown != 0 { 5 } else { 0 });
        return TRUE;
    }
    if info(window).is_none() {
        return FALSE;
    }
    show(window, which, shown != 0);
    TRUE
}

/// Enables or disables the arrows. Returns whether there was anything to change.
fn enable(window: u64, which: i32, disabled: u32) -> bool {
    // Both are enabled at once, but they are disabled separately.
    let change = |bar: &mut Bar| {
        let new = match disabled & DISABLE_BOTH {
            0 => 0,
            more => bar.disabled | more,
        };
        core::mem::replace(&mut bar.disabled, new) != new
    };
    let changed = with_bar(window, which, change).unwrap_or(false);
    if changed {
        redraw(window, which);
    }
    changed
}

#[unsafe(no_mangle)]
pub extern "system" fn EnableScrollBar(window: u64, which: u32, disabled: u32) -> Bool {
    match which as i32 {
        BOTH => {
            let vertical = enable(window, VERTICAL, disabled);
            (enable(window, HORIZONTAL, disabled) || vertical) as Bool
        }
        CONTROL => {
            let changed = enable(window, CONTROL, disabled);
            let disabled = with_bar(window, CONTROL, |bar| bar.is_disabled());
            if changed {
                window::EnableWindow(window, (disabled == Some(false)) as Bool);
            }
            changed as Bool
        }
        which => enable(window, which, disabled) as Bool,
    }
}

/// `SCROLLBARINFO`.
#[repr(C)]
pub struct ScrollBarInfo {
    size: u32,
    area: Rect,
    line_button: i32,
    thumb_top: i32,
    thumb_bottom: i32,
    reserved: i32,
    /// The bar, the first arrow, the track before, the thumb, the track after and the second arrow.
    states: [u32; 6],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetScrollBarInfo(
    window: u64,
    object: i32,
    target: *mut ScrollBarInfo,
) -> Bool {
    let which = match object {
        -4 => CONTROL,
        -5 => VERTICAL,
        -6 => HORIZONTAL,
        _ => {
            set_error(error::INVALID_PARAMETER);
            return FALSE;
        }
    };
    let target = unsafe { &mut *target };
    if target.size != size_of::<ScrollBarInfo>() as u32 {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    let (Some(info), Some(bar)) = (info(window), with_bar(window, which, |bar| *bar)) else {
        return FALSE;
    };
    const UNAVAILABLE: u32 = 1;
    const PRESSED: u32 = 8;
    const INVISIBLE: u32 = 0x8000;
    let shown = place(&info, which);
    target.area = shown.unwrap_or_default();
    let length = match is_vertical(window, which) {
        true => target.area.height(),
        false => target.area.width(),
    };
    // The thumb has its place even if it is not visible because it is disabled.
    let enabled = Bar { disabled: 0, ..bar };
    let layout = Layout::new(&enabled, length);
    target.line_button = layout.arrow;
    let (start, size) = layout.thumb.unwrap_or_default();
    (target.thumb_top, target.thumb_bottom) = (start, start + size);
    let whole = match () {
        _ if shown.is_none() => INVISIBLE,
        _ if bar.is_disabled() => UNAVAILABLE,
        _ => 0,
    };
    let state = |part: Part, bit: u32| {
        // At one end there is no track left.
        let gone = match part {
            _ if bar.is_useless() => false,
            Part::PageBack => bar.position == bar.minimum,
            Part::PageForward => bar.position == bar.last(),
            _ => false,
        };
        let when = |is: bool, flag: u32| if is { flag } else { 0 };
        when(bar.pressed == part, PRESSED)
            | when(bar.disabled & bit != 0, UNAVAILABLE)
            | when(gone, INVISIBLE)
    };
    target.states = [
        whole,
        state(Part::Back, 1),
        state(Part::PageBack, 1),
        state(Part::Thumb, 0),
        state(Part::PageForward, 2),
        state(Part::Forward, 2),
    ];
    TRUE
}

// The control.

mod sbm {
    pub const SET_POSITION: u32 = 0xE0;
    pub const GET_POSITION: u32 = 0xE1;
    pub const SET_RANGE: u32 = 0xE2;
    pub const GET_RANGE: u32 = 0xE3;
    pub const ENABLE_ARROWS: u32 = 0xE4;
    pub const SET_RANGE_REDRAW: u32 = 0xE6;
    pub const SET_INFO: u32 = 0xE9;
    pub const GET_INFO: u32 = 0xEA;
    pub const GET_BAR_INFO: u32 = 0xEB;
}

const SIZE_BOX: u32 = 0x8;
const SIZE_GRIP: u32 = 0x10;

fn is_grip(window: u64) -> bool {
    info(window).is_some_and(|info| info.style & (SIZE_BOX | SIZE_GRIP) != 0)
}

fn draw_control(window: u64, context: u64, area: &Rect) {
    let track = controls::back_brush(window, context, wm::CONTROL_COLOR_SCROLL_BAR);
    if is_grip(window) {
        unsafe { graphics::FillRect(context, area, track) };
        // Six dots in the corner, in a triangle.
        for row in 0..3 {
            for column in 0..=row {
                let (x, y) = (area.right - 4 - column * 4, area.bottom - 4 - (2 - row) * 4);
                fill(context, &Rect::sized(x, y, 2, 2), theme::arrow_disabled());
            }
        }
        return;
    }
    if let Some(mut bar) = with_bar(window, CONTROL, |bar| *bar) {
        if !controls::is_enabled(window) {
            bar.disabled = DISABLE_BOTH;
        }
        draw(context, area, &bar, is_vertical(window, CONTROL), track);
    }
}

pub unsafe extern "system" fn procedure(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    const TAB_CODE: u64 = 1; // DLGC_WANTARROWS
    match message {
        wm::CREATE => {
            // With SBS_*ALIGN it measures the same as a normal bar, attached to one side.
            const FIRST_SIDE: u32 = 2;
            const SECOND_SIDE: u32 = 4;
            let create = unsafe { &*(lparam as *const window::CreateStruct) };
            with_bar(window, CONTROL, |bar| {
                *bar = Bar::default();
                bar.exists = true;
                bar.disabled = match create.style & style::DISABLED {
                    0 => 0,
                    _ => DISABLE_BOTH,
                }
            });
            let sides = create.style & (FIRST_SIDE | SECOND_SIDE);
            if sides != 0 && !is_grip(window) {
                let (mut x, mut y) = (create.x, create.y);
                let (mut width, mut height) = (create.width, create.height);
                let far = sides & SECOND_SIDE != 0;
                if is_vertical(window, CONTROL) {
                    x += if far { width - SIZE } else { 0 };
                    width = SIZE;
                } else {
                    y += if far { height - SIZE } else { 0 };
                    height = SIZE;
                }
                window::MoveWindow(window, x, y, width, height, FALSE);
            }
            0
        }
        wm::PAINT => {
            controls::paint(window, wparam, |context, area| {
                draw_control(window, context, area);
            });
            0
        }
        wm::ERASE_BACKGROUND => 1,
        wm::ENABLE => {
            let disabled = if wparam != 0 { 0 } else { DISABLE_BOTH };
            with_bar(window, CONTROL, |bar| bar.disabled = disabled);
            invalidate(window, None, true);
            0
        }
        wm::LEFT_DOWN | wm::LEFT_DOUBLE if !is_grip(window) => {
            if info(window).is_some_and(|info| info.style & ws::TAB_STOP != 0) {
                SetFocus(window);
            }
            let at = controls::to_screen(window, lparam);
            track(window, CONTROL, at.x, at.y);
            0
        }
        wm::MOUSE_MOVE if !is_grip(window) => {
            let at = controls::to_screen(window, lparam);
            set_hot(window, CONTROL, part_at(window, CONTROL, at.x, at.y));
            let _ = request(operation::TRACK, window, [1, 0, 0, 0]);
            0
        }
        message::MOUSE_LEAVE => {
            set_hot(window, CONTROL, Part::None);
            0
        }
        // Windows does not handle it, but here the wheel goes to what is under the mouse.
        wm::WHEEL => {
            let order = match high(wparam) {
                0.. => order::LINE_BACK,
                _ => order::LINE_FORWARD,
            };
            for _ in 0..controls::wheel_lines(wparam).unsigned_abs() {
                notify(window, CONTROL, order, 0);
            }
            notify(window, CONTROL, order::END, 0);
            0
        }
        wm::KEY_DOWN => {
            let order = match wparam {
                key::PAGE_UP => order::PAGE_BACK,
                key::PAGE_DOWN => order::PAGE_FORWARD,
                key::HOME => order::FIRST,
                key::END => order::LAST,
                key::UP | key::LEFT => order::LINE_BACK,
                key::DOWN | key::RIGHT => order::LINE_FORWARD,
                _ => return 0,
            };
            notify(window, CONTROL, order, 0);
            0
        }
        wm::KEY_UP => {
            if matches!(wparam, key::PAGE_UP..=key::DOWN) {
                notify(window, CONTROL, order::END, 0);
            }
            0
        }
        wm::GET_DIALOG_CODE => TAB_CODE,
        sbm::SET_POSITION => {
            let old = with_bar(window, CONTROL, |bar| bar.position).unwrap_or(0);
            let info = ScrollInfo {
                mask: mask::POSITION,
                position: wparam as i32,
                ..ScrollInfo::default()
            };
            set(window, CONTROL, &info, lparam != 0);
            old as u32 as u64
        }
        sbm::GET_POSITION => {
            with_bar(window, CONTROL, |bar| bar.position).unwrap_or(0) as u32 as u64
        }
        sbm::SET_RANGE | sbm::SET_RANGE_REDRAW => {
            let old = with_bar(window, CONTROL, |bar| bar.position).unwrap_or(0);
            let info = ScrollInfo {
                mask: mask::RANGE,
                minimum: wparam as i32,
                maximum: lparam as i32,
                ..ScrollInfo::default()
            };
            set(window, CONTROL, &info, message == sbm::SET_RANGE_REDRAW);
            old as u32 as u64
        }
        sbm::GET_RANGE => {
            let range = with_bar(window, CONTROL, |bar| (bar.minimum, bar.maximum));
            let range = range.unwrap_or_default();
            unsafe {
                if let Some(minimum) = (wparam as *mut i32).as_mut() {
                    *minimum = range.0;
                }
                if let Some(maximum) = (lparam as *mut i32).as_mut() {
                    *maximum = range.1;
                }
            }
            pack(range.0, range.1)
        }
        sbm::ENABLE_ARROWS => EnableScrollBar(window, CONTROL as u32, wparam as u32) as u64,
        sbm::SET_INFO => {
            let info = unsafe { &*(lparam as *const ScrollInfo) };
            set(window, CONTROL, info, wparam != 0) as u32 as u64
        }
        sbm::GET_INFO => {
            let info = unsafe { &mut *(lparam as *mut ScrollInfo) };
            get(window, CONTROL, info) as u64
        }
        sbm::GET_BAR_INFO => unsafe {
            GetScrollBarInfo(window, -4, lparam as *mut ScrollBarInfo) as u64
        },
        _ => common(window, message, wparam, lparam),
    }
}
