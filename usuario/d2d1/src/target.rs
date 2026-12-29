//! What is drawn on (`ID2D1RenderTarget`): a window, a GDI context, an image of its own or a WIC
//! one. Drawing is always done in memory, and at the end it is taken to its place.

use crate::bitmap::{self, Bitmap, Surface, in_units};
use crate::brush::{self, BitmapProperties, LinearProperties, Mixing, RadialProperties, Stop};
use crate::error::{
    BAD_NUMBER, HAS_CLIP, INVALID_TARGET, NOT_FOR_GDI, UNBALANCED, UNSUPPORTED, WRONG_STATE,
};
use crate::object::{Object, Table, add_reference, method};
use crate::owned::{Owned, Part, part_query};
use crate::paint::{Figure, Layer, Op};
use crate::state::{Block, Drawing, USUAL};
use crate::types::{
    BITMAP_TARGET, BrushProperties, CONTEXT, CONTEXT_1, CONTEXT_2, CONTEXT_3, CONTEXT_4, CONTEXT_5,
    Color, DC_TARGET, Ellipse, Format, GDI_INTEROP, Matrix, Pixels, Point, RESOURCE, Rect, Rounded,
    Size, TARGET, TargetProperties, WINDOW_TARGET, matrix_at,
};
use crate::{E_INVALIDARG, E_NOTIMPL, S_OK, extend, geometry, give, list, newer, state, text};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use comun::window::Rect as Area;
use core::ptr;
use tiny_skia::{BlendMode, Mask, Pixmap, PixmapPaint, Transform};

/// `BITMAPINFOHEADER`, without colors after it.
#[repr(C)]
struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    rest: [u32; 6],
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn BitBlt(
        target: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        from_x: i32,
        from_y: i32,
        how: u32,
    ) -> i32;
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateDIBSection(
        context: u64,
        header: *const Header,
        colors: u32,
        bits: *mut *mut u8,
        section: u64,
        offset: u32,
    ) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn DeleteObject(object: u64) -> i32;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn StretchDIBits(
        context: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        from_x: i32,
        from_y: i32,
        from_width: i32,
        from_height: i32,
        bits: *const u8,
        header: *const Header,
        colors: u32,
        how: u32,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetClientRect(window: u64, target: *mut Area) -> i32;
    fn GetDC(window: u64) -> u64;
    fn IsIconic(window: u64) -> i32;
    fn IsWindow(window: u64) -> i32;
    fn ReleaseDC(window: u64, context: u64) -> i32;
}

const COPY: u32 = 0x00CC_0020;

fn header(size: Pixels) -> Header {
    Header {
        size: size_of::<Header>() as u32,
        width: size.width as i32,
        // From top to bottom.
        height: -(size.height as i32),
        planes: 1,
        bits: 32,
        rest: [0; 6],
    }
}

/// A GDI context with its own image.
struct Canvas {
    context: u64,
    bitmap: u64,
    before: u64,
    bits: *mut u8,
    size: Pixels,
}

impl Canvas {
    fn new(size: Pixels) -> Option<Self> {
        let mut bits = ptr::null_mut();
        // SAFETY: the pointers last for the whole call.
        unsafe {
            let context = CreateCompatibleDC(0);
            let bitmap = CreateDIBSection(context, &header(size), 0, &mut bits, 0, 0);
            if bitmap == 0 {
                DeleteDC(context);
                return None;
            }
            let before = SelectObject(context, bitmap);
            Some(Self {
                context,
                bitmap,
                before,
                bits,
                size,
            })
        }
    }

    fn pixels(&mut self) -> &mut [u8] {
        let length = self.size.width as usize * self.size.height as usize * 4;
        // SAFETY: it is what the image takes up, and it lives as long as this.
        unsafe { core::slice::from_raw_parts_mut(self.bits, length) }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: they are the ones that were created.
        unsafe {
            SelectObject(self.context, self.before);
            DeleteObject(self.bitmap);
            DeleteDC(self.context);
        }
    }
}

pub enum Kind {
    Window(u64),
    /// The context and which piece, once it is known.
    Device(Option<(u64, Area)>),
    Memory,
    /// An `IWICBitmap`.
    Wic(Owned),
    /// The bitmap or the list that a context is told, or nothing.
    Bound(Owned),
}

/// What has been put on top of the drawing and has to be removed in order.
pub enum Entry {
    Clip(Option<Arc<Mask>>),
    Layer(Option<Arc<Mask>>, Option<Kept>),
}

/// A layer that is drawn separately and put whole when it is finished.
pub struct Kept {
    pub pixels: Pixmap,
    pub opacity: f32,
    pub brush: Owned,
    pub place: Transform,
}

pub struct State {
    pub kind: Kind,
    pub pixels: Surface,
    pub size: Pixels,
    pub dpi: [f32; 2],
    pub format: Format,
    pub drawing: Drawing,
    params: Owned,
    /// What can be touched. With nothing, everything.
    pub clip: Option<Arc<Mask>>,
    pub stack: Vec<Entry>,
    /// `D2D1_RENDERING_CONTROLS`.
    pub controls: [u32; 3],
    is_drawing: bool,
    /// The first error, with the tags there were.
    failed: Option<(i32, [u64; 2])>,
    canvas: Option<Canvas>,
}

// SAFETY: the pointers and objects it keeps are always used with the lock held.
unsafe impl Send for State {}

pub struct Data {
    pub factory: Owned,
    /// Whether it can be asked for a GDI context.
    is_for_gdi: bool,
    state: Arc<Lock<State>>,
    /// If it is just the context of another one, that other one: both draw on the same thing.
    whole: Owned,
    /// If it came from an `ID2D1Device`, which one.
    pub device: Owned,
}

pub type Target = Object<Data>;

pub const COMMON: [*const (); 57] = [
    query_target as *const (),
    Target::add_reference as *const (),
    Target::release as *const (),
    factory as *const (),
    create_bitmap as *const (),
    create_from_wic as *const (),
    create_shared as *const (),
    create_bitmap_brush as *const (),
    create_solid as *const (),
    create_stops as *const (),
    create_linear as *const (),
    create_radial as *const (),
    create_compatible as *const (),
    create_layer as *const (),
    create_mesh as *const (),
    draw_line as *const (),
    draw_rectangle as *const (),
    fill_rectangle as *const (),
    draw_rounded as *const (),
    fill_rounded as *const (),
    draw_ellipse as *const (),
    fill_ellipse as *const (),
    draw_geometry as *const (),
    fill_geometry as *const (),
    fill_mesh as *const (),
    fill_opacity_mask as *const (),
    draw_bitmap as *const (),
    text::draw_text as *const (),
    text::draw_layout as *const (),
    text::draw_glyphs as *const (),
    set_matrix as *const (),
    matrix as *const (),
    set_rough as *const (),
    is_rough as *const (),
    set_text_mode as *const (),
    text_mode as *const (),
    set_params as *const (),
    params as *const (),
    set_tags as *const (),
    tags as *const (),
    push_layer as *const (),
    pop_layer as *const (),
    flush as *const (),
    save as *const (),
    restore as *const (),
    push_clip as *const (),
    pop_clip as *const (),
    clear as *const (),
    begin as *const (),
    end as *const (),
    format as *const (),
    set_dpi as *const (),
    dpi as *const (),
    size as *const (),
    pixel_size as *const (),
    largest as *const (),
    is_supported as *const (),
];

static WINDOW_TABLE: Table<60> = extend(
    COMMON,
    [
        window_state as *const (),
        resize as *const (),
        window as *const (),
    ],
);
static DEVICE_TABLE: Table<58> = extend(COMMON, [bind as *const ()]);
static MEMORY_TABLE: Table<58> = extend(COMMON, [target_bitmap as *const ()]);

static GDI_TABLE: Table<5> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    get_context as *const (),
    release_context as *const (),
]);

/// `D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE`.
const FOR_GDI: u32 = 2;

pub fn create(
    factory: &Owned,
    kind: Kind,
    size: Pixels,
    properties: &TargetProperties,
    target: *mut u64,
) -> i32 {
    let mut format = properties.format;
    if format.kind == 0 {
        format.kind = Format::BGRA;
    }
    let is_opaque = matches!(kind, Kind::Window(_));
    if format.alpha == 0 {
        format.alpha = match is_opaque {
            true => Format::IGNORED,
            false => Format::PREMULTIPLIED,
        };
    }
    if !bitmap::is_known(format) {
        return UNSUPPORTED;
    }
    let pixels = match bitmap::empty(size) {
        Ok(pixels) => pixels,
        Err(status) => return status,
    };
    if format.alpha == Format::IGNORED {
        pixels.lock().fill(tiny_skia::Color::BLACK);
    }
    let dpi = properties
        .dpi
        .map(|dpi| if dpi == 0.0 { 96.0 } else { dpi });
    // The one that already draws on a GDI one, always.
    let is_for_gdi = matches!(kind, Kind::Device(_)) || properties.usage & FOR_GDI != 0;
    let state = State {
        kind,
        pixels,
        size,
        dpi,
        format,
        ..State::empty()
    };
    // SAFETY: the caller guarantees it.
    unsafe { *target = made(factory, is_for_gdi, state, Owned(0)) };
    S_OK
}

impl State {
    /// A context with nothing to draw on.
    pub fn empty() -> Self {
        // SAFETY: it is an image of one pixel.
        let pixels = bitmap::empty(Pixels::default()).unwrap_or_else(|_| unreachable!());
        Self {
            kind: Kind::Bound(Owned(0)),
            pixels,
            size: Pixels::default(),
            dpi: [96.0; 2],
            format: Format::default(),
            drawing: USUAL,
            params: Owned(0),
            clip: None,
            stack: Vec::new(),
            controls: [1, 0, 0],
            is_drawing: false,
            failed: None,
            canvas: None,
        }
    }
}

/// The target of a Direct3D surface, which already has its bitmap.
pub unsafe fn on_bitmap(factory: &Owned, bitmap: u64, given: &TargetProperties) -> u64 {
    let mut state = State::empty();
    // SAFETY: the caller guarantees it.
    unsafe {
        state.bind(bitmap);
        state.dpi = Bitmap::at(bitmap).data.dpi;
    }
    made(factory, given.usage & FOR_GDI != 0, state, Owned(0))
}

/// The object of a target.
pub fn made(factory: &Owned, is_for_gdi: bool, state: State, device: Owned) -> u64 {
    let table: *const Table<57> = match &state.kind {
        Kind::Window(_) => (&raw const WINDOW_TABLE).cast(),
        Kind::Device(_) => (&raw const DEVICE_TABLE).cast(),
        Kind::Memory | Kind::Wic(_) => (&raw const MEMORY_TABLE).cast(),
        Kind::Bound(_) => (&raw const newer::TABLE).cast(),
    };
    let data = Data {
        factory: factory.clone(),
        is_for_gdi,
        state: Arc::new(Lock::new(state)),
        whole: Owned(0),
        device,
    };
    // SAFETY: all the tables start with the common ones, and its own are only requested through its
    // interface.
    unsafe { Target::create(&*table, data) }
}

/// The pixels of a target, and its size.
pub unsafe fn surface(this: u64) -> (Surface, Pixels) {
    // SAFETY: the caller guarantees it.
    let state = unsafe { state(this) };
    (state.pixels.clone(), state.size)
}

pub unsafe fn state<'a>(this: u64) -> comun::user::Guard<'a, State> {
    // SAFETY: the caller guarantees it.
    unsafe { &Target::at(this).data }.state.lock()
}

unsafe extern "system" fn query_target(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let own = &Target::at(this).data;
        let wanted = crate::object::guid(id);
        let is_context = matches!(
            wanted,
            CONTEXT | CONTEXT_1 | CONTEXT_2 | CONTEXT_3 | CONTEXT_4 | CONTEXT_5
        );
        if own.whole.0 != 0 && !is_context {
            return query_target(own.whole.0, id, target);
        }
        let kind = match state(this).kind {
            Kind::Window(_) => WINDOW_TARGET,
            Kind::Device(_) => DC_TARGET,
            Kind::Memory => BITMAP_TARGET,
            Kind::Wic(_) => TARGET,
            Kind::Bound(_) => CONTEXT,
        };
        if wanted == GDI_INTEROP {
            *target = Part::create(&GDI_TABLE, Owned::new(this));
            return S_OK;
        }
        if is_context && kind != CONTEXT && own.whole.0 == 0 {
            // All of them can be used as a context: it is another object with the same thing
            // inside.
            let data = Data {
                factory: own.factory.clone(),
                is_for_gdi: own.is_for_gdi,
                state: own.state.clone(),
                whole: Owned::new(this),
                device: own.device.clone(),
            };
            *target = Target::create(&newer::TABLE, data);
            return S_OK;
        }
        crate::object::query(
            this,
            id,
            target,
            &[
                RESOURCE, TARGET, kind, CONTEXT, CONTEXT_1, CONTEXT_2, CONTEXT_3, CONTEXT_4,
                CONTEXT_5,
            ],
        )
    }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(own_factory(this), target) }
}

pub unsafe fn own_factory<'a>(this: u64) -> &'a Owned {
    // SAFETY: the caller guarantees it.
    unsafe { &Target::at(this).data.factory }
}

// --- What is created ---

unsafe extern "system" fn create_bitmap(
    this: u64,
    size: Pixels,
    data: *const u8,
    pitch: u32,
    properties: *const bitmap::Properties,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        match properties.as_ref() {
            Some(properties) => {
                let given = bitmap::Whole::from(*properties);
                bitmap::create(own_factory(this), size, data, pitch, &given, target)
            }
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn create_from_wic(
    this: u64,
    source: u64,
    properties: *const bitmap::Properties,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if source == 0 {
            return E_INVALIDARG;
        }
        let given = properties.as_ref().map(|given| bitmap::Whole::from(*given));
        bitmap::from_wic(own_factory(this), source, given.as_ref(), target)
    }
}

/// Another bitmap with the same pixels, or that of a Direct3D surface.
unsafe extern "system" fn create_shared(
    this: u64,
    id: *const u8,
    data: u64,
    properties: *const bitmap::Properties,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if data != 0 && crate::object::guid(id) == crate::surface::SURFACE {
            let mut given = properties.as_ref().map(|given| bitmap::Whole::from(*given));
            if let Some(given) = &mut given {
                given.options = 0;
            }
            return bitmap::from_surface(own_factory(this), data, given.as_ref(), target);
        }
        if data == 0 || crate::object::guid(id) != crate::types::BITMAP {
            return UNSUPPORTED;
        }
        let bitmap = &Bitmap::at(data).data;
        let given = properties.as_ref();
        let dpi = given.map_or(bitmap.dpi, |given| given.dpi);
        *target = bitmap::wrap(
            own_factory(this),
            bitmap.pixels.clone(),
            bitmap.size,
            bitmap.format,
            dpi.map(|dpi| if dpi == 0.0 { 96.0 } else { dpi }),
        );
    }
    S_OK
}

unsafe extern "system" fn create_bitmap_brush(
    this: u64,
    bitmap: u64,
    own: *const BitmapProperties,
    properties: *const BrushProperties,
    target: *mut u64,
) -> i32 {
    unsafe {
        let bitmap = Owned::new(bitmap);
        *target = brush::new_bitmap(own_factory(this), bitmap, own.as_ref(), properties);
    }
    S_OK
}

unsafe extern "system" fn create_solid(
    this: u64,
    color: *const Color,
    properties: *const BrushProperties,
    target: *mut u64,
) -> i32 {
    unsafe { *target = brush::new_solid(own_factory(this), *color, properties) };
    S_OK
}

unsafe extern "system" fn create_stops(
    this: u64,
    stops: *const Stop,
    count: u32,
    gamma: u32,
    extend: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        brush::new_stops(
            own_factory(this),
            stops,
            count,
            Mixing::old(gamma),
            extend,
            target,
        )
    }
}

unsafe extern "system" fn create_linear(
    this: u64,
    own: *const LinearProperties,
    properties: *const BrushProperties,
    stops: u64,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if stops == 0 {
            return E_INVALIDARG;
        }
        *target = brush::new_linear(own_factory(this), &*own, Owned::new(stops), properties);
    }
    S_OK
}

unsafe extern "system" fn create_radial(
    this: u64,
    own: *const RadialProperties,
    properties: *const BrushProperties,
    stops: u64,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if stops == 0 {
            return E_INVALIDARG;
        }
        *target = brush::new_radial(own_factory(this), &*own, Owned::new(stops), properties);
    }
    S_OK
}

/// An image to draw on, like this one unless something else is stated.
unsafe extern "system" fn create_compatible(
    this: u64,
    units: *const Size,
    pixels: *const Pixels,
    format: *const Format,
    options: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let (own, own_dpi, own_format) = {
            let state = state(this);
            (state.size, state.dpi, state.format)
        };
        let (size, dpi) = match (units.as_ref(), pixels.as_ref()) {
            (None, None) => (own, own_dpi),
            (None, Some(pixels)) => (*pixels, own_dpi),
            (Some(units), None) => {
                let count = |units: f32, dpi: f32| libm::ceilf(units * dpi / 96.0) as u32;
                let size = Pixels {
                    width: count(units.width, own_dpi[0]),
                    height: count(units.height, own_dpi[1]),
                };
                (size, own_dpi)
            }
            (Some(units), Some(pixels)) => {
                let dpi = |pixels: u32, units: f32| pixels as f32 * 96.0 / units;
                let dpi = [
                    dpi(pixels.width, units.width),
                    dpi(pixels.height, units.height),
                ];
                (*pixels, dpi)
            }
        };
        let given = format.as_ref().copied().unwrap_or_default();
        let is_given = |own: u32, usual: u32| if own == 0 { usual } else { own };
        let properties = TargetProperties {
            kind: 0,
            format: Format {
                kind: is_given(given.kind, own_format.kind),
                alpha: is_given(given.alpha, Format::PREMULTIPLIED),
            },
            dpi,
            // The only thing that can be requested is that it work for GDI.
            usage: if options & 1 != 0 { FOR_GDI } else { 0 },
            level: 0,
        };
        create(own_factory(this), Kind::Memory, size, &properties, target)
    }
}

unsafe extern "system" fn create_layer(this: u64, size: *const Size, target: *mut u64) -> i32 {
    unsafe {
        let size = size.as_ref().copied().unwrap_or_default();
        *target = state::new_layer(own_factory(this), size);
    }
    S_OK
}

unsafe extern "system" fn create_mesh(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = geometry::new_mesh(own_factory(this)) };
    S_OK
}

// --- Dibujar ---

impl State {
    pub fn fail(&mut self, status: i32) {
        if status < 0 && self.failed.is_none() {
            self.failed = Some((status, self.drawing.tags));
        }
    }

    /// The first error there has been.
    pub fn failure(&self) -> Option<i32> {
        self.failed.map(|(status, _)| status)
    }

    /// Is drawing in progress? If not, it is an error that will be reported at the end.
    fn is_ready(&mut self) -> bool {
        if !self.is_drawing {
            self.fail(WRONG_STATE);
        }
        let is_nowhere = matches!(&self.kind, Kind::Bound(target) if target.0 == 0);
        self.is_drawing && self.canvas.is_none() && !is_nowhere
    }

    /// The list where what is drawn is stored, if drawing on one.
    pub fn list(&self) -> Option<Owned> {
        match &self.kind {
            // SAFETY: the context keeps it alive.
            Kind::Bound(target) if unsafe { list::is_one(target.0) } => Some(target.clone()),
            _ => None,
        }
    }

    /// Changes what is drawn on.
    pub unsafe fn bind(&mut self, target: u64) {
        if !self.stack.is_empty() {
            self.fail(UNBALANCED);
        }
        // What is removed is released at the end.
        let _left = (
            core::mem::replace(&mut self.kind, Kind::Bound(Owned(0))),
            core::mem::take(&mut self.stack),
        );
        self.clip = None;
        self.size = Pixels::default();
        self.format = Format::default();
        // SAFETY: the caller guarantees it.
        unsafe {
            if list::is_one(target) {
                self.kind = Kind::Bound(Owned::new(target));
            } else if bitmap::is_one(target) {
                let bitmap = &Bitmap::at(target).data;
                if bitmap.options & bitmap::TARGET == 0 {
                    self.fail(INVALID_TARGET);
                    return;
                }
                bitmap.refresh();
                self.pixels = bitmap.pixels.clone();
                self.size = bitmap.size;
                self.format = bitmap.format;
                self.kind = Kind::Bound(Owned::new(target));
            } else if target != 0 {
                self.fail(INVALID_TARGET);
            }
        }
    }
}

/// Does something if drawing is in progress.
pub unsafe fn draw(this: u64, make: impl FnOnce(&mut State)) {
    // SAFETY: the caller guarantees it.
    let mut state = unsafe { state(this) };
    if state.is_ready() {
        make(&mut state);
    }
}

pub unsafe fn take(this: u64, op: Op) {
    unsafe { draw(this, |state| state.take(op)) }
}

/// An outline, with its brush, its width and its style.
unsafe fn outline(this: u64, figure: Figure, brush: u64, width: f32, style: u64) {
    unsafe {
        let op = Op::Draw(figure, Owned::new(brush), width, Owned::new(style));
        take(this, op);
    }
}

unsafe fn fill(this: u64, figure: Figure, brush: u64, opacity: u64) {
    unsafe {
        let op = Op::Fill(figure, Owned::new(brush), Owned::new(opacity));
        take(this, op);
    }
}

unsafe extern "system" fn draw_line(
    this: u64,
    from: Point,
    to: Point,
    brush: u64,
    width: f32,
    style: u64,
) {
    unsafe { outline(this, Figure::Line(from, to), brush, width, style) }
}

unsafe extern "system" fn draw_rectangle(
    this: u64,
    rect: *const Rect,
    brush: u64,
    width: f32,
    style: u64,
) {
    unsafe { outline(this, Figure::Rectangle(*rect), brush, width, style) }
}

unsafe extern "system" fn fill_rectangle(this: u64, rect: *const Rect, brush: u64) {
    unsafe { fill(this, Figure::Rectangle(*rect), brush, 0) }
}

unsafe extern "system" fn draw_rounded(
    this: u64,
    rounded: *const Rounded,
    brush: u64,
    width: f32,
    style: u64,
) {
    unsafe { outline(this, Figure::Rounded(*rounded), brush, width, style) }
}

unsafe extern "system" fn fill_rounded(this: u64, rounded: *const Rounded, brush: u64) {
    unsafe { fill(this, Figure::Rounded(*rounded), brush, 0) }
}

unsafe extern "system" fn draw_ellipse(
    this: u64,
    ellipse: *const Ellipse,
    brush: u64,
    width: f32,
    style: u64,
) {
    unsafe { outline(this, Figure::Ellipse(*ellipse), brush, width, style) }
}

unsafe extern "system" fn fill_ellipse(this: u64, ellipse: *const Ellipse, brush: u64) {
    unsafe { fill(this, Figure::Ellipse(*ellipse), brush, 0) }
}

unsafe extern "system" fn draw_geometry(
    this: u64,
    geometry: u64,
    brush: u64,
    width: f32,
    style: u64,
) {
    unsafe {
        let figure = Figure::Geometry(Owned::new(geometry));
        outline(this, figure, brush, width, style);
    }
}

unsafe extern "system" fn fill_geometry(this: u64, geometry: u64, brush: u64, opacity: u64) {
    unsafe { fill(this, Figure::Geometry(Owned::new(geometry)), brush, opacity) }
}

unsafe extern "system" fn fill_mesh(this: u64, mesh: u64, brush: u64) {
    if mesh != 0 {
        unsafe { fill(this, Figure::Mesh(Owned::new(mesh)), brush, 0) }
    }
}

unsafe extern "system" fn fill_opacity_mask(
    this: u64,
    mask: u64,
    brush: u64,
    _content: u32,
    area: *const Rect,
    part: *const Rect,
) {
    unsafe {
        let (area, part) = (area.as_ref().copied(), part.as_ref().copied());
        take(
            this,
            Op::Mask(Owned::new(mask), Owned::new(brush), area, part),
        );
    }
}

unsafe extern "system" fn draw_bitmap(
    this: u64,
    bitmap: u64,
    area: *const Rect,
    opacity: f32,
    is_smooth: u32,
    part: *const Rect,
) {
    unsafe {
        let op = Op::Bitmap {
            bitmap: Owned::new(bitmap),
            area: area.as_ref().copied(),
            opacity,
            how: is_smooth.min(1),
            part: part.as_ref().copied(),
            lean: None,
        };
        take(this, op);
    }
}

// --- How to draw ---

unsafe extern "system" fn set_matrix(this: u64, matrix: *const Matrix) {
    unsafe { state(this).drawing.matrix = matrix_at(matrix) }
}

unsafe extern "system" fn matrix(this: u64, target: *mut Matrix) {
    unsafe { *target = state(this).drawing.matrix }
}

unsafe extern "system" fn set_rough(this: u64, is_rough: u32) {
    unsafe { state(this).drawing.is_rough = is_rough }
}

unsafe extern "system" fn is_rough(this: u64) -> u32 {
    unsafe { state(this).drawing.is_rough }
}

unsafe extern "system" fn set_text_mode(this: u64, mode: u32) {
    unsafe { state(this).drawing.text_mode = mode }
}

unsafe extern "system" fn text_mode(this: u64) -> u32 {
    unsafe { state(this).drawing.text_mode }
}

unsafe extern "system" fn set_params(this: u64, params: u64) {
    unsafe { state(this).params = Owned::new(params) }
}

unsafe extern "system" fn params(this: u64, target: *mut u64) {
    unsafe { give(&state(this).params, target) }
}

unsafe extern "system" fn set_tags(this: u64, first: u64, second: u64) {
    unsafe { state(this).drawing.tags = [first, second] }
}

unsafe fn put_tags(tags: [u64; 2], first: *mut u64, second: *mut u64) {
    for (target, tag) in [first, second].into_iter().zip(tags) {
        if !target.is_null() {
            // SAFETY: the caller guarantees it.
            unsafe { *target = tag };
        }
    }
}

unsafe extern "system" fn tags(this: u64, first: *mut u64, second: *mut u64) {
    unsafe { put_tags(state(this).drawing.tags, first, second) }
}

unsafe extern "system" fn save(this: u64, block: u64) {
    if block != 0 {
        unsafe {
            let state = state(this);
            let now = (state.drawing, state.params.clone());
            drop(state);
            *Block::at(block).data.1.lock() = now;
        }
    }
}

unsafe extern "system" fn restore(this: u64, block: u64) {
    if block != 0 {
        unsafe {
            let kept = Block::at(block).data.1.lock();
            let mut state = state(this);
            (state.drawing, state.params) = (kept.0, kept.1.clone());
        }
    }
}

/// `D2D1_LAYER_PARAMETERS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LayerParameters {
    pub bounds: Rect,
    pub mask: u64,
    pub is_rough: u32,
    pub matrix: Matrix,
    pub opacity: f32,
    pub brush: u64,
    pub options: u32,
}

/// The two descriptions start the same, and the last part is only a hint.
pub unsafe extern "system" fn push_layer(this: u64, given: *const LayerParameters, _layer: u64) {
    unsafe {
        let given = &*given;
        let layer = Layer {
            bounds: given.bounds,
            mask: Owned::new(given.mask),
            is_rough: given.is_rough,
            matrix: given.matrix,
            opacity: given.opacity,
            brush: Owned::new(given.brush),
        };
        take(this, Op::PushLayer(layer));
    }
}

unsafe extern "system" fn pop_layer(this: u64) {
    unsafe { take(this, Op::PopLayer) }
}

unsafe extern "system" fn push_clip(this: u64, rect: *const Rect, is_rough: u32) {
    unsafe { take(this, Op::PushClip(*rect, is_rough)) }
}

unsafe extern "system" fn pop_clip(this: u64) {
    unsafe { take(this, Op::PopClip) }
}

unsafe extern "system" fn clear(this: u64, color: *const Color) {
    unsafe { take(this, Op::Clear(color.as_ref().copied())) }
}

// --- Starting and finishing ---

type LockBitmap = unsafe extern "system" fn(u64, u64, u32, *mut u64) -> i32;
type Pitch = unsafe extern "system" fn(u64, *mut u32) -> i32;
type Bits = unsafe extern "system" fn(u64, *mut u32, *mut *mut u8) -> i32;

/// The rows of an `IWICBitmap`, for the duration of the call.
unsafe fn with_wic(bitmap: u64, write: bool, make: impl FnOnce(*mut u8, usize)) -> i32 {
    const READ: u32 = 1;
    const WRITE: u32 = 2;
    unsafe {
        let mut lock = 0;
        let how = if write { WRITE } else { READ };
        let status = method::<LockBitmap>(bitmap, 8)(bitmap, 0, how, &mut lock);
        if status < 0 {
            return status;
        }
        let lock = Owned(lock);
        let (mut pitch, mut size, mut bits) = (0, 0, ptr::null_mut());
        let status = method::<Pitch>(lock.0, 4)(lock.0, &mut pitch);
        if status < 0 {
            return status;
        }
        let status = method::<Bits>(lock.0, 5)(lock.0, &mut size, &mut bits);
        if status >= 0 {
            make(bits, pitch as usize);
        }
        status
    }
}

impl State {
    /// Brings what was already in the place.
    unsafe fn bring(&mut self) -> i32 {
        let size = self.size;
        match &self.kind {
            Kind::Device(None) => return WRONG_STATE,
            Kind::Device(Some((context, area))) => {
                let Some(mut canvas) = Canvas::new(self.size) else {
                    return S_OK;
                };
                let (width, height) = (size.width as i32, size.height as i32);
                let (left, top) = (area.left, area.top);
                // SAFETY: it only copies pixels.
                unsafe {
                    BitBlt(
                        canvas.context,
                        0,
                        0,
                        width,
                        height,
                        *context,
                        left,
                        top,
                        COPY,
                    );
                }
                let mut pixels = self.pixels.lock();
                pixels.data_mut().copy_from_slice(canvas.pixels());
                self.tidy(&mut pixels);
            }
            Kind::Wic(bitmap) => {
                let (mut pixels, format) = (self.pixels.lock(), self.format);
                let all = crate::types::Area {
                    left: 0,
                    top: 0,
                    right: size.width,
                    bottom: size.height,
                };
                // SAFETY: whoever gave it guarantees it.
                return unsafe {
                    with_wic(bitmap.0, false, |bits, pitch| {
                        bitmap::load(&mut pixels, &all, bits, pitch, format);
                    })
                };
            }
            Kind::Bound(target) => {
                // SAFETY: the context keeps it alive.
                unsafe {
                    if bitmap::is_one(target.0) {
                        Bitmap::at(target.0).data.refresh();
                    }
                }
            }
            Kind::Window(_) | Kind::Memory => {}
        }
        S_OK
    }

    /// What comes from GDI carries any opacity.
    fn tidy(&self, pixels: &mut Pixmap) {
        let is_opaque = self.format.alpha == Format::IGNORED;
        for pixel in pixels.data_mut().as_chunks_mut::<4>().0 {
            if is_opaque {
                pixel[3] = 255;
            }
            for part in 0..3 {
                pixel[part] = pixel[part].min(pixel[3]);
            }
        }
    }

    /// Takes what has been drawn to its place.
    unsafe fn show(&mut self) -> i32 {
        let size = self.size;
        if let Kind::Bound(target) = &self.kind {
            // SAFETY: the context keeps it alive.
            unsafe {
                if bitmap::is_one(target.0) {
                    Bitmap::at(target.0).data.send();
                }
            }
            return S_OK;
        }
        let pixels = self.pixels.lock();
        let (width, height) = (size.width as i32, size.height as i32);
        if width == 0 || height == 0 {
            return S_OK;
        }
        // SAFETY: the pixels are of this size and last for the whole call.
        let put = |context: u64, area: &Area| unsafe {
            StretchDIBits(
                context,
                area.left,
                area.top,
                area.width(),
                area.height(),
                0,
                0,
                width,
                height,
                pixels.data().as_ptr(),
                &header(size),
                0,
                COPY,
            );
        };
        // SAFETY: the program gives them, and at worst they no longer exist.
        unsafe {
            match &self.kind {
                Kind::Window(window) => {
                    let mut area = Area::default();
                    let context = GetDC(*window);
                    if context != 0 && GetClientRect(*window, &mut area) != 0 {
                        put(context, &area);
                    }
                    ReleaseDC(*window, context);
                }
                Kind::Device(Some((context, area))) => {
                    put(*context, &Area::sized(area.left, area.top, width, height));
                }
                Kind::Wic(bitmap) => {
                    let row = width as usize * 4;
                    return with_wic(bitmap.0, true, |bits, pitch| {
                        for (y, line) in pixels.data().chunks_exact(row).enumerate() {
                            ptr::copy_nonoverlapping(line.as_ptr(), bits.add(y * pitch), row);
                        }
                    });
                }
                Kind::Device(None) | Kind::Memory | Kind::Bound(_) => {}
            }
        }
        S_OK
    }
}

unsafe extern "system" fn begin(this: u64) {
    unsafe {
        let mut state = state(this);
        if state.is_drawing {
            state.fail(WRONG_STATE);
            return;
        }
        state.is_drawing = true;
        let status = state.bring();
        state.fail(status);
    }
}

unsafe extern "system" fn flush(this: u64, first: *mut u64, second: *mut u64) -> i32 {
    unsafe {
        let mut state = state(this);
        let (status, tags) = state.failed.unwrap_or((S_OK, state.drawing.tags));
        if status == S_OK && matches!(state.kind, Kind::Bound(_)) {
            state.show();
        }
        put_tags(tags, first, second);
        status
    }
}

unsafe extern "system" fn end(this: u64, first: *mut u64, second: *mut u64) -> i32 {
    unsafe {
        let mut state = state(this);
        if !core::mem::replace(&mut state.is_drawing, false) {
            state.fail(WRONG_STATE);
        }
        if matches!(&state.kind, Kind::Bound(target) if target.0 == 0) {
            state.fail(WRONG_STATE);
        }
        let left = core::mem::take(&mut state.stack);
        if !left.is_empty() {
            state.fail(UNBALANCED);
        }
        state.clip = None;
        state.canvas = None;
        let tags = state.drawing.tags;
        let status = match state.failed.take() {
            Some((status, tags)) => {
                put_tags(tags, first, second);
                // With an error nothing is taken to its place, except in a window: it is better to
                // see something.
                if matches!(state.kind, Kind::Window(_)) {
                    state.show();
                }
                status
            }
            None => {
                put_tags(tags, first, second);
                state.show()
            }
        };
        drop(state);
        drop(left);
        status
    }
}

// --- What it measures ---

unsafe extern "system" fn format(this: u64, target: *mut Format) -> *mut Format {
    unsafe { *target = state(this).format };
    target
}

unsafe extern "system" fn set_dpi(this: u64, x: f32, y: f32) {
    unsafe {
        let mut state = state(this);
        match (x, y) {
            (0.0, 0.0) => state.dpi = [96.0; 2],
            _ if x > 0.0 && y > 0.0 => state.dpi = [x, y],
            _ => state.fail(BAD_NUMBER),
        }
    }
}

unsafe extern "system" fn dpi(this: u64, x: *mut f32, y: *mut f32) {
    unsafe { [*x, *y] = state(this).dpi }
}

unsafe extern "system" fn size(this: u64, target: *mut Size) -> *mut Size {
    unsafe {
        let state = state(this);
        *target = match state.list() {
            // A list never ends.
            Some(_) => Size {
                width: f32::INFINITY,
                height: f32::INFINITY,
            },
            None => in_units(state.size, state.dpi),
        };
    }
    target
}

unsafe extern "system" fn pixel_size(this: u64, target: *mut Pixels) -> *mut Pixels {
    unsafe { *target = state(this).size };
    target
}

extern "system" fn largest(_: u64) -> u32 {
    bitmap::MOST
}

/// The processor does the drawing: whoever asks for the graphics card has to be told no.
unsafe extern "system" fn is_supported(_: u64, properties: *const TargetProperties) -> i32 {
    const HARDWARE: u32 = 2;
    let given = unsafe { &*properties };
    let is_known = given.format.kind == 0
        || bitmap::is_known(given.format)
        || (given.format.alpha == 0 && given.format.kind == Format::BGRA);
    (given.kind != HARDWARE && is_known) as i32
}

// --- Windows ---

unsafe extern "system" fn window(this: u64) -> u64 {
    match unsafe { state(this) }.kind {
        Kind::Window(window) => window,
        _ => 0,
    }
}

unsafe extern "system" fn window_state(this: u64) -> u32 {
    unsafe { IsIconic(window(this)) as u32 }
}

unsafe extern "system" fn resize(this: u64, size: *const Pixels) -> i32 {
    unsafe {
        let size = *size;
        let mut state = state(this);
        let made = match bitmap::empty(size) {
            Ok(made) => made,
            Err(status) => return status,
        };
        if state.format.alpha == Format::IGNORED {
            made.lock().fill(tiny_skia::Color::BLACK);
        }
        // What was already there stays in its place.
        {
            let (old, mut new) = (state.pixels.lock(), made.lock());
            let same = PixmapPaint {
                blend_mode: BlendMode::Source,
                ..PixmapPaint::default()
            };
            new.draw_pixmap(0, 0, old.as_ref(), &same, Transform::identity(), None);
        }
        (state.pixels, state.size) = (made, size);
    }
    S_OK
}

/// Does that window exist?
pub fn is_window(window: u64) -> bool {
    // SAFETY: it only looks at a number.
    unsafe { IsWindow(window) != 0 }
}

/// What it measures inside.
pub fn inside(window: u64) -> Pixels {
    let mut area = Area::default();
    // SAFETY: the rectangle lasts for the whole call.
    unsafe { GetClientRect(window, &mut area) };
    Pixels {
        width: area.width().max(0) as u32,
        height: area.height().max(0) as u32,
    }
}

unsafe extern "system" fn bind(this: u64, context: u64, area: *const Area) -> i32 {
    unsafe {
        let Some(area) = area.as_ref().filter(|_| context != 0) else {
            return E_INVALIDARG;
        };
        let mut state = state(this);
        if state.is_drawing {
            return WRONG_STATE;
        }
        let size = Pixels {
            width: area.width().max(0) as u32,
            height: area.height().max(0) as u32,
        };
        if size != state.size {
            state.pixels = match bitmap::empty(size) {
                Ok(pixels) => pixels,
                Err(status) => return status,
            };
            state.size = size;
        }
        state.kind = Kind::Device(Some((context, *area)));
    }
    S_OK
}

unsafe extern "system" fn target_bitmap(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let state = state(this);
        if !matches!(state.kind, Kind::Memory) {
            return E_NOTIMPL;
        }
        *target = bitmap::wrap(
            own_factory(this),
            state.pixels.clone(),
            state.size,
            state.format,
            state.dpi,
        );
    }
    S_OK
}

// --- With GDI ---

/// A GDI context with what has been drawn so far, or empty.
unsafe extern "system" fn get_context(this: u64, is_empty: u32, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let whole = Part::at(this).data.0;
        let mut state = state(whole);
        let is_bitmap_for_gdi = matches!(&state.kind, Kind::Bound(target)
            if bitmap::is_one(target.0)
                && Bitmap::at(target.0).data.options & bitmap::FOR_GDI != 0);
        if !Target::at(whole).data.is_for_gdi && !is_bitmap_for_gdi {
            return NOT_FOR_GDI;
        }
        if !state.is_ready() {
            return WRONG_STATE;
        }
        if !state.stack.is_empty() {
            return HAS_CLIP;
        }
        let Some(mut canvas) = Canvas::new(state.size) else {
            return crate::NO_MEMORY;
        };
        if is_empty == 0 {
            canvas.pixels().copy_from_slice(state.pixels.lock().data());
        }
        *target = canvas.context;
        state.canvas = Some(canvas);
    }
    S_OK
}

/// Brings what GDI has changed. With a rectangle, only that.
unsafe extern "system" fn release_context(this: u64, area: *const Area) -> i32 {
    unsafe {
        let mut state = state(Part::at(this).data.0);
        let Some(mut canvas) = state.canvas.take() else {
            return WRONG_STATE;
        };
        let (width, height) = (state.size.width as i32, state.size.height as i32);
        let whole = Area::new(0, 0, width, height);
        let area = area.as_ref().unwrap_or(&whole);
        let (left, right) = (area.left.clamp(0, width), area.right.clamp(0, width));
        {
            let mut pixels = state.pixels.lock();
            for y in area.top.max(0)..area.bottom.min(height) {
                let row = |x: i32| (y * width + x) as usize * 4;
                if left < right {
                    let range = row(left)..row(right);
                    pixels.data_mut()[range.clone()].copy_from_slice(&canvas.pixels()[range]);
                }
            }
            state.tidy(&mut pixels);
        }
    }
    S_OK
}

/// For whoever keeps the object while something lasts.
pub unsafe fn keep(this: u64) -> Owned {
    unsafe { add_reference(this) };
    Owned(this)
}
