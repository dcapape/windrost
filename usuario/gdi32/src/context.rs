//! Drawing contexts.

use crate::bitmap::Bitmap;
use crate::matrix::{Mapping, Matrix, whole};
use crate::objects::{self, DEFAULT_BITMAP, Object, stock_handle, table};
use crate::path::Path;
use crate::printer::Printer;
use crate::record::Recorder;
use crate::region::Region;
use crate::{Bool, FALSE, INVALID_HANDLE, NtUserWindowControl, Point, TRUE, fail, swap};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::window::{Present, Rect, operation};

/// What `SaveDC` saves. The colors are pixels.
#[derive(Clone)]
pub struct State {
    pub brush: u64,
    pub pen: u64,
    pub font: u64,
    /// Where the program allows drawing, without counting the coordinate origin.
    pub clip: Option<Region>,
    pub text_color: u32,
    pub back_color: u32,
    pub brush_color: u32,
    pub pen_color: u32,
    pub transparent: bool,
    pub align: u32,
    pub rop: i32,
    pub fill_winding: bool,
    pub stretch: i32,
    pub mapping: Mapping,
    pub brush_origin: Point,
    pub position: Point,
    pub extra: i32,
    /// `SetTextJustification`: what is distributed and among how many spaces.
    pub justified: (i32, i32),
    pub miter: f32,
    pub clockwise: bool,
    pub palette: u64,
    pub mapper: u32,
    pub adjustment: [u16; 12],
    /// What `SetMetaRgn` removed, which can no longer be widened again.
    pub meta: Option<Region>,
}

impl State {
    /// What a newly made context has.
    pub fn new() -> Self {
        Self {
            brush: stock_handle(0),
            pen: stock_handle(7),
            font: stock_handle(13),
            clip: None,
            text_color: 0,
            back_color: 0xFF_FFFF,
            brush_color: 0xFF_FFFF,
            pen_color: 0,
            transparent: false,
            align: 0,
            rop: 13,
            fill_winding: false,
            stretch: 1,
            mapping: Mapping::default(),
            brush_origin: Point::default(),
            position: Point::default(),
            extra: 0,
            justified: (0, 0),
            miter: 10.0,
            clockwise: false,
            palette: stock_handle(15),
            mapper: 0,
            adjustment: crate::colors::ADJUSTMENT,
            meta: None,
        }
    }
}

pub struct Context {
    /// The window, or zero if it is a memory one.
    pub window: u64,
    pub screen: bool,
    pub bitmap: u64,
    /// Part of the bitmap that is drawn on.
    pub area: Rect,
    /// Where the system allows drawing, inside `area` and relative to it.
    limit: Option<Rect>,
    pub state: State,
    saved: Vec<State>,
    /// What has been drawn that the window does not have yet, in the bitmap.
    changed: Rect,
    /// Pass each image to the window as soon as it is copied.
    immediate: bool,
    /// Only the class background has been drawn.
    only_background: bool,
    /// The path being built or already built, in context coordinates.
    pub path: Option<Path>,
    /// Between `BeginPath` and `EndPath`: what is drawn goes to the path.
    pub in_path: bool,
    /// A metafile, which stores what is asked of it instead of drawing it.
    pub recorder: Option<Box<Recorder>>,
    /// It draws on the pages of the printer.
    pub printer: Option<Box<Printer>>,
    /// `SetBoundsRect`: where it has been drawn on, if that is being tracked.
    pub bounds: Rect,
    pub counts_bounds: bool,
}

impl Context {
    pub fn new() -> Self {
        Self {
            window: 0,
            screen: false,
            bitmap: DEFAULT_BITMAP,
            area: Rect::new(0, 0, 1, 1),
            limit: None,
            state: State::new(),
            saved: Vec::new(),
            changed: Rect::default(),
            only_background: false,
            immediate: false,
            path: None,
            in_path: false,
            recorder: None,
            printer: None,
            bounds: Rect::default(),
            counts_bounds: false,
        }
    }

    pub fn set_printer(&mut self, printer: Box<Printer>) {
        self.state.mapping.device = Some(crate::printer::device(&printer));
        self.printer = Some(printer);
    }

    /// How many times it has been saved and not restored.
    pub fn depth(&self) -> usize {
        self.saved.len()
    }

    pub fn is_memory(&self) -> bool {
        self.window == 0 && !self.screen && self.recorder.is_none() && self.printer.is_none()
    }

    /// How far it moves from program coordinates to bitmap ones, if it does nothing else.
    pub fn plain(&self) -> Option<(i32, i32)> {
        let (x, y) = self.state.mapping.plain()?;
        Some((
            x.wrapping_add(self.area.left),
            y.wrapping_add(self.area.top),
        ))
    }

    /// From program coordinates to bitmap ones.
    pub fn matrix(&self) -> Matrix {
        let area = Matrix::shift(self.area.left as f64, self.area.top as f64);
        self.state.mapping.matrix().then(&area)
    }

    /// A point of the program in the bitmap.
    pub fn place(&self, point: Point) -> Point {
        match self.plain() {
            Some((x, y)) => Point {
                x: point.x.wrapping_add(x),
                y: point.y.wrapping_add(y),
            },
            None => self.matrix().point(point),
        }
    }

    /// The rectangle of the bitmap where one of the program falls. If it is rotated, the one that
    /// contains it.
    pub fn place_area(&self, area: &Rect) -> Rect {
        if let Some((x, y)) = self.plain() {
            return Rect::new(
                area.left.wrapping_add(x),
                area.top.wrapping_add(y),
                area.right.wrapping_add(x),
                area.bottom.wrapping_add(y),
            );
        }
        let matrix = self.matrix();
        let corners = corners(area).map(|corner| matrix.point(corner));
        let xs = corners.map(|corner| corner.x);
        let ys = corners.map(|corner| corner.y);
        let ends = |all: [i32; 4]| {
            all.iter().fold((all[0], all[0]), |(least, most), &at| {
                (least.min(at), most.max(at))
            })
        };
        let ((left, right), (top, bottom)) = (ends(xs), ends(ys));
        Rect::new(left, top, right, bottom)
    }

    /// The pixels touched by a rectangle of the program, even if it is rotated.
    pub fn place_region(&self, area: &Rect) -> Region {
        if self.plain().is_some() || self.matrix().is_straight() {
            return Region::rectangle(self.place_area(area));
        }
        let matrix = self.matrix();
        crate::draw::polygon(&corners(area).map(|corner| matrix.point(corner)), true)
    }

    /// A region of the program, in the bitmap.
    pub fn place_whole(&self, region: &Region) -> Region {
        if let Some((x, y)) = self.plain() {
            return region.offset(x, y);
        }
        let parts = region.0.iter().map(|area| self.place_region(area));
        parts.fold(Region::default(), |all, part| all.union(&part))
    }

    /// Where a rectangle of the bitmap falls in the program.
    pub fn back(&self, area: &Rect) -> Rect {
        if let Some((x, y)) = self.plain() {
            return area.offset(-x, -y);
        }
        let Some(matrix) = self.matrix().inverse() else {
            return Rect::default();
        };
        let corners =
            corners(area).map(|corner| whole(matrix.apply((corner.x as f64, corner.y as f64))));
        let first = Rect::new(corners[0].x, corners[0].y, corners[0].x, corners[0].y);
        corners.iter().fold(first, |all, corner| {
            Rect::new(
                all.left.min(corner.x),
                all.top.min(corner.y),
                all.right.max(corner.x),
                all.bottom.max(corner.y),
            )
        })
    }

    /// Where the system allows drawing, in context coordinates.
    pub fn allowed(&self) -> Rect {
        let whole = Rect::new(0, 0, self.area.width(), self.area.height());
        self.limit.map_or(whole, |limit| whole.intersect(&limit))
    }

    /// Where it is on the screen.
    pub fn screen_origin(&self) -> Point {
        let mut info = comun::window::WindowInfo::default();
        if self.window != 0 {
            let target = &raw mut info as u64;
            // SAFETY: the destination is valid during the call.
            unsafe { NtUserWindowControl(operation::INFO, self.window, target, 0, 0, 0) };
        }
        Point {
            x: info.frame.left + self.area.left,
            y: info.frame.top + self.area.top,
        }
    }

    /// Where drawing is possible, in the bitmap.
    pub fn visible(&self) -> Vec<Rect> {
        let whole = self.allowed().offset(self.area.left, self.area.top);
        let clips = [&self.state.clip, &self.state.meta];
        let mut visible = Region::rectangle(whole);
        for clip in clips.into_iter().flatten() {
            visible = clip
                .offset(self.area.left, self.area.top)
                .intersect(&visible);
        }
        visible.0
    }

    pub fn select_clip(&mut self, clip: Option<Region>) -> i32 {
        let complexity = clip.as_ref().map_or(2, Region::complexity);
        self.state.clip = clip;
        complexity
    }

    fn take_pending(&mut self) -> Option<Pending> {
        let changed = core::mem::take(&mut self.changed);
        (self.window != 0 && !changed.is_empty()).then_some(Pending {
            window: self.window,
            bitmap: self.bitmap,
            changed,
            area: self.area,
            only_background: self.only_background,
        })
    }

    pub fn mark(&mut self, area: &Rect) {
        if self.window != 0 {
            self.changed = self.changed.union(area);
            self.only_background = false;
        }
        if self.counts_bounds {
            let area = area.offset(-self.area.left, -self.area.top);
            self.bounds = self.bounds.union(&area);
        }
    }
}

/// The four corners, in order.
fn corners(area: &Rect) -> [Point; 4] {
    let at = |x, y| Point { x, y };
    [
        at(area.left, area.top),
        at(area.right, area.top),
        at(area.right, area.bottom),
        at(area.left, area.bottom),
    ]
}

/// The width and height of the screen.
pub fn screen_size() -> (i32, i32) {
    let mut state = comun::window::InputState::default();
    let target = &raw mut state as u64;
    // SAFETY: the destination is valid during the call.
    unsafe { NtUserWindowControl(operation::STATE, 0, target, 0, 0, 0) };
    (state.width as i32, state.height as i32)
}

/// What is seen now in a part of the screen, which has to be inside it.
pub fn screen_pixels(area: &Rect) -> Option<Bitmap> {
    let bitmap = Bitmap::new(area.width(), area.height(), 32)?;
    let (pixels, area) = (bitmap.pixels() as u64, &raw const *area as u64);
    // SAFETY: the bitmap has room for all the pixels of the area.
    let status = unsafe { NtUserWindowControl(operation::SCREEN_PIXELS, 0, pixels, area, 0, 0) };
    status.is_success().then_some(bitmap)
}

/// Passes to the kernel what has been drawn in a context.
fn present(context: u64) {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return;
    };
    if let Some(pending) = context.take_pending() {
        send(&table, &pending);
    }
}

/// What has been drawn in a window and the kernel does not have yet.
struct Pending {
    window: u64,
    bitmap: u64,
    changed: Rect,
    /// Where the context draws.
    area: Rect,
    only_background: bool,
}

fn send(table: &objects::Table, pending: &Pending) {
    if let Some(bitmap) = table.bitmap(pending.bitmap) {
        // The program has not drawn it: it is the background, or the frame, which covers the whole
        // window.
        let whole = Rect::new(0, 0, bitmap.width, bitmap.height);
        let by_itself = pending.only_background || pending.area == whole;
        let request = Present {
            pixels: bitmap.pixels().cast(),
            width: bitmap.width as u32,
            height: bitmap.height as u32,
            changed: pending.changed,
        };
        let request = &raw const request as u64;
        // SAFETY: the bitmap exists while the table is held.
        unsafe {
            NtUserWindowControl(
                operation::PRESENT,
                pending.window,
                request,
                by_itself as u64,
                0,
                0,
            )
        };
    }
}

/// After copying an image: games give no other sign that they have finished.
pub fn image_copied(context: u64) {
    let immediate = table().context(context).is_some_and(|c| c.immediate);
    if immediate {
        present(context);
    }
}

// Specific to windrost, for `user32`.

/// Context that draws in `area` of the bitmap of a window.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosCreateWindowDC(
    window: u64,
    bitmap: u64,
    area: *const Rect,
    limit: *const Rect,
    immediate: Bool,
) -> u64 {
    let mut context = Context::new();
    context.window = window;
    context.bitmap = bitmap;
    context.area = unsafe { *area };
    context.limit = unsafe { limit.as_ref() }.copied();
    context.immediate = immediate != 0;
    table().add(Object::Context(Box::new(context)))
}

/// Changes the bitmap, because the window has changed size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosUpdateWindowDC(context: u64, bitmap: u64, area: *const Rect) {
    if let Some(context) = table().context(context) {
        context.bitmap = bitmap;
        context.area = unsafe { *area };
        context.changed = Rect::default();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn MiosPresent(context: u64) {
    present(context);
}

/// What is drawn is the class background, which the program has not put there.
#[unsafe(no_mangle)]
pub extern "system" fn MiosBackgroundDrawn(context: u64) {
    if let Some(context) = table().context(context) {
        context.only_background = true;
    }
}

/// Context of the whole screen: it is for querying and for copying from it, not for drawing.
#[unsafe(no_mangle)]
pub extern "system" fn MiosCreateScreenDC(width: i32, height: i32) -> u64 {
    let mut context = Context::new();
    context.screen = true;
    context.bitmap = 0;
    context.area = Rect::new(0, 0, width, height);
    table().add(Object::Context(Box::new(context)))
}

#[unsafe(no_mangle)]
pub extern "system" fn MiosWindowOf(context: u64) -> u64 {
    table().context(context).map_or(0, |context| context.window)
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiFlush() -> Bool {
    let mut table = table();
    let pending: Vec<_> = table.contexts().filter_map(Context::take_pending).collect();
    for pending in &pending {
        send(&table, pending);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiSetBatchLimit(_: u32) -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiGetBatchLimit() -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateCompatibleDC(_: u64) -> u64 {
    table().add(Object::Context(Box::new(Context::new())))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDCW(
    driver: *const u8,
    device: *const u8,
    _port: u64,
    mode: *const u8,
) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe { create(driver, device, mode, false) }
}

/// That of the printer or that of the screen, whichever is asked for.
pub unsafe fn create(driver: *const u8, device: *const u8, mode: *const u8, narrow: bool) -> u64 {
    const INVALID_PRINTER_NAME: u32 = 1801;
    // SAFETY: igual.
    unsafe {
        match crate::printer::is_asked(driver, device, narrow) {
            Some(true) => return crate::printer::create(mode, narrow),
            Some(false) => {}
            None => return fail(INVALID_PRINTER_NAME) as u64,
        }
    }
    let (width, height) = screen_size();
    MiosCreateScreenDC(width, height)
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteDC(context: u64) -> Bool {
    present(context);
    crate::printer::forget(context);
    match objects::remove_context(context) {
        true => TRUE,
        false => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SaveDC(id: u64) -> i32 {
    crate::record::simple(id, crate::record::SAVE_DC);
    let mut table = crate::objects::table();
    let Some(context) = table.context(id) else {
        return 0;
    };
    context.saved.push(context.state.clone());
    context.saved.len() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn RestoreDC(id: u64, saved: i32) -> Bool {
    let mut table = table();
    let Some(context) = table.context(id) else {
        return FALSE;
    };
    let count = context.saved.len() as i32;
    // Negative ones count from the last one saved.
    let index = if saved < 0 { count + saved } else { saved - 1 };
    if saved == 0 || !(0..count).contains(&index) {
        return FALSE;
    }
    // In a metafile it is only possible to count from the last one.
    drop(table);
    crate::record::number(id, crate::record::RESTORE_DC, (index - count) as u32);
    let mut table = crate::objects::table();
    let Some(context) = table.context(id) else {
        return FALSE;
    };
    context.state = context.saved[index as usize].clone();
    context.saved.truncate(index as usize);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDeviceCaps(context: u64, index: i32) -> i32 {
    const DPI: i32 = 96;
    let mut table = table();
    let Some(context) = table.context(context) else {
        return 0;
    };
    if let Some(printer) = &context.printer {
        return printer.capability(index);
    }
    let (width, height) = match context.screen {
        true => (context.area.right, context.area.bottom),
        false => screen_size(),
    };
    match index {
        2 => 1,                       // TECHNOLOGY: pantalla
        4 => width * 254 / DPI / 10,  // HORZSIZE
        6 => height * 254 / DPI / 10, // VERTSIZE
        8 | 118 => width,             // HORZRES, DESKTOPHORZRES
        10 | 117 => height,           // VERTRES, DESKTOPVERTRES
        12 => 32,                     // BITSPIXEL
        14 => 1,                      // PLANES
        24 => -1,                     // NUMCOLORS
        38 => 0x7E99,                 // RASTERCAPS
        40 | 42 => 36,                // ASPECTX, ASPECTY
        44 => 51,                     // ASPECTXY
        88 | 90 => DPI,               // LOGPIXELSX, LOGPIXELSY
        28 => 0x1FF,                  // CURVECAPS: todas
        30 => 0xFE,                   // LINECAPS
        32 => 0xFF,                   // POLYGONALCAPS
        34 => 0x7807,                 // TEXTCAPS
        36 => 1,                      // CLIPCAPS
        116 => 60,                    // VREFRESH
        120 => 0xFF,                  // SHADEBLENDCAPS
        _ => 0,
    }
}

/// Functions that change a value of the context and return the previous one.
macro_rules! settings {
    ($($set:ident, $get:ident, $record:expr, $error:expr, $kind:ty: |$state:ident, $new:ident| $current:expr => $change:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $set(context: u64, $new: $kind) -> $kind {
            if let Some(kind) = $record {
                crate::record::number(context, kind, $new as u32);
            }
            let mut table = table();
            let Some(context) = table.context(context) else {
                return $error;
            };
            let $state = &mut context.state;
            let old = $current;
            $change;
            old
        }

        #[unsafe(no_mangle)]
        pub extern "system" fn $get(context: u64) -> $kind {
            let mut table = table();
            let Some(context) = table.context(context) else {
                return $error;
            };
            let $state = &mut context.state;
            $current
        }
    )* };
}

const INVALID_COLOR: u32 = 0xFFFF_FFFF;

settings! {
    SetBkMode, GetBkMode, Some(18), 0, i32: |state, new| 2 - state.transparent as i32
        => state.transparent = new == 1;
    SetBkColor, GetBkColor, Some(25), INVALID_COLOR, u32: |state, new| swap(state.back_color)
        => state.back_color = swap(new);
    SetTextColor, GetTextColor, Some(24), INVALID_COLOR, u32: |state, new| swap(state.text_color)
        => state.text_color = swap(new);
    SetDCBrushColor, GetDCBrushColor, None, INVALID_COLOR, u32: |state, new| swap(state.brush_color)
        => state.brush_color = swap(new);
    SetDCPenColor, GetDCPenColor, None, INVALID_COLOR, u32: |state, new| swap(state.pen_color)
        => state.pen_color = swap(new);
    SetTextAlign, GetTextAlign, Some(22), INVALID_COLOR, u32: |state, new| state.align
        => state.align = new;
    SetROP2, GetROP2, Some(20), 0, i32: |state, new| state.rop
        => if (1..=16).contains(&new) { state.rop = new };
    SetPolyFillMode, GetPolyFillMode, Some(19), 0, i32: |state, new| 1 + state.fill_winding as i32
        => state.fill_winding = new == 2;
    SetStretchBltMode, GetStretchBltMode, Some(21), 0, i32: |state, new| state.stretch
        => state.stretch = new;
    SetTextCharacterExtra, GetTextCharacterExtra, None, i32::MIN, i32: |state, new| state.extra
        => state.extra = new;
}

/// Functions that move a point of the context and give the previous one.
macro_rules! points {
    ($($set:ident, $get:ident, $offset:ident, $record:ident: $($field:ident).+;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $set(context: u64, x: i32, y: i32, old: *mut Point) -> Bool {
            let done = unsafe { move_point(context, |state| &mut state.$($field).+, |_| Point { x, y }, old) };
            crate::record::$record(context);
            done
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $get(context: u64, point: *mut Point) -> Bool {
            unsafe { move_point(context, |state| &mut state.$($field).+, |old| old, point) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $offset(context: u64, x: i32, y: i32, old: *mut Point) -> Bool {
            let moved = |old: Point| Point { x: old.x + x, y: old.y + y };
            let done = unsafe { move_point(context, |state| &mut state.$($field).+, moved, old) };
            crate::record::$record(context);
            done
        }
    )* };
}

unsafe fn move_point(
    context: u64,
    field: impl Fn(&mut State) -> &mut Point,
    change: impl Fn(Point) -> Point,
    old: *mut Point,
) -> Bool {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let point = field(&mut context.state);
    if !old.is_null() {
        unsafe { *old = *point };
    }
    *point = change(*point);
    TRUE
}

points! {
    SetViewportOrgEx, GetViewportOrgEx, OffsetViewportOrgEx, viewport: mapping.viewport;
    SetWindowOrgEx, GetWindowOrgEx, OffsetWindowOrgEx, window: mapping.window;
    SetBrushOrgEx, GetBrushOrgEx, MiosOffsetBrushOrgEx, brush_origin: brush_origin;
    MoveToEx, GetCurrentPositionEx, MiosOffsetPositionEx, position: position;
}

#[unsafe(no_mangle)]
pub extern "system" fn SetLayout(_: u64, _: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLayout(_: u64) -> u32 {
    0
}
