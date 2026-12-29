//! The image output: a window, or only keeping the last image for whoever asks for it.

use crate::attributes::Value;
use crate::buffers;
use crate::common::*;
use crate::pixels::{self, Format, Nv12, View};
use crate::play::{Output, Turn};
use crate::types::{self, Image};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

/// How an image goes in a window, and the last one.
pub struct Picture {
    state: Mutex<State>,
}

struct State {
    window: usize,
    /// Which part of the image is seen, from zero to one, and where.
    from: [f32; 4],
    to: Option<RECT>,
    keeps_shape: bool,
    border: u32,
    last: Option<Nv12>,
    time: i64,
    rotation: u32,
    /// How many images there have been.
    count: u64,
    pixels: Vec<u8>,
}

impl Picture {
    pub fn new(window: HWND) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                window: window.0 as usize,
                from: [0.0, 0.0, 1.0, 1.0],
                to: None,
                keeps_shape: true,
                border: 0,
                last: None,
                time: 0,
                rotation: 0,
                count: 0,
                pixels: Vec::new(),
            }),
        })
    }

    pub fn window(&self) -> HWND {
        HWND(lock(&self.state).window as *mut c_void)
    }

    pub fn set_window(&self, window: HWND) {
        lock(&self.state).window = window.0 as usize;
        self.draw();
    }

    pub fn place(&self) -> ([f32; 4], RECT) {
        let state = lock(&self.state);
        (state.from, state.to.unwrap_or_else(|| state.whole()))
    }

    pub fn set_place(&self, from: Option<[f32; 4]>, to: Option<RECT>) -> Result<()> {
        let mut state = lock(&self.state);
        if let Some(from) = from {
            let is_good = from.iter().all(|side| (0.0..=1.0).contains(side));
            if !is_good || from[0] >= from[2] || from[1] >= from[3] {
                return fail(E_INVALIDARG);
            }
            state.from = from;
        }
        if to.is_some() {
            state.to = to;
        }
        drop(state);
        self.draw();
        Ok(())
    }

    pub fn keeps_shape(&self) -> bool {
        lock(&self.state).keeps_shape
    }

    pub fn set_keeps_shape(&self, keeps: bool) {
        lock(&self.state).keeps_shape = keeps;
        self.draw();
    }

    pub fn border(&self) -> COLORREF {
        COLORREF(lock(&self.state).border)
    }

    pub fn set_border(&self, color: COLORREF) {
        lock(&self.state).border = color.0;
        self.draw();
    }

    /// The size of the images as they are seen.
    pub fn size(&self) -> Option<[usize; 2]> {
        lock(&self.state).size()
    }

    pub fn time(&self) -> i64 {
        lock(&self.state).time
    }

    /// How many there have been, to know if there is a new one.
    pub fn count(&self) -> u64 {
        lock(&self.state).count
    }

    fn set(&self, image: Nv12, time: i64, rotation: u32) -> Option<Nv12> {
        let mut state = lock(&self.state);
        state.time = time;
        state.rotation = rotation;
        state.count += 1;
        state.last.replace(image)
    }

    /// Paints the last image again.
    pub fn draw(&self) {
        lock(&self.state).draw();
    }

    /// The last image at a size, with four bytes per pixel and from top to bottom.
    pub fn render(&self, from: [f32; 4], width: usize, height: usize) -> Option<Vec<u8>> {
        let state = lock(&self.state);
        let last = state.last.as_ref()?;
        let mut pixels = vec![0; width * height * 4];
        pixels::draw(
            last,
            view(last, from, state.rotation),
            width,
            height,
            &mut pixels,
        );
        Some(pixels)
    }

    pub fn clear(&self) {
        let last = lock(&self.state).last.take();
        drop(last);
    }
}

/// The part of the image that is seen, in its pixels. The sides are those of what is seen.
fn view(image: &Nv12, from: [f32; 4], rotation: u32) -> View {
    let [left, top, right, bottom] = from;
    // From what is seen to how it is kept.
    let [left, top, right, bottom] = match rotation {
        90 => [top, 1.0 - right, bottom, 1.0 - left],
        180 => [1.0 - right, 1.0 - bottom, 1.0 - left, 1.0 - top],
        270 => [1.0 - bottom, left, 1.0 - top, right],
        _ => [left, top, right, bottom],
    };
    let (width, height) = (image.width as f32, image.height as f32);
    View {
        x: left * width,
        y: top * height,
        width: (right - left) * width,
        height: (bottom - top) * height,
        rotation,
    }
}

/// The biggest place inside an area with the shape of what is seen of an image.
pub fn fit([wide, high]: [usize; 2], from: [f32; 4], area: RECT) -> RECT {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    let [left, top, right, bottom] = from;
    let (wide, high) = (wide as f32 * (right - left), high as f32 * (bottom - top));
    let scale = (width as f32 / wide).min(height as f32 / high);
    let own_width = ((wide * scale).round() as i32).clamp(1, width);
    let own_height = ((high * scale).round() as i32).clamp(1, height);
    let (x, y) = ((width - own_width) / 2, (height - own_height) / 2);
    let (left, top) = (area.left + x, area.top + y);
    RECT {
        left,
        top,
        right: left + own_width,
        bottom: top + own_height,
    }
}

impl State {
    fn size(&self) -> Option<[usize; 2]> {
        let last = self.last.as_ref()?;
        Some(match self.rotation {
            90 | 270 => [last.height, last.width],
            _ => [last.width, last.height],
        })
    }

    /// The inside of the window.
    fn whole(&self) -> RECT {
        let mut area = RECT::default();
        // SAFETY: it fills in the rectangle.
        let _ = unsafe { GetClientRect(HWND(self.window as *mut c_void), &mut area) };
        area
    }

    fn draw(&mut self) {
        if self.window == 0 {
            return;
        }
        let area = self.to.unwrap_or_else(|| self.whole());
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        if width <= 0 || height <= 0 {
            return;
        }
        let window = HWND(self.window as *mut c_void);
        // Where the image goes, with a border around if it does not have the same shape.
        let size = self.size().filter(|_| self.keeps_shape);
        let inside = size.map_or(area, |size| fit(size, self.from, area));
        let (own_width, own_height) = (inside.right - inside.left, inside.bottom - inside.top);
        if let Some(last) = &self.last {
            let (wide, high) = (own_width as usize, own_height as usize);
            self.pixels.resize(wide * high * 4, 0);
            let view = view(last, self.from, self.rotation);
            pixels::draw(last, view, wide, high, &mut self.pixels);
        }
        // SAFETY: calls to the system with memory that is there while they last.
        unsafe {
            let context = GetDC(Some(window));
            if context.is_invalid() {
                return;
            }
            let brush = CreateSolidBrush(COLORREF(self.border));
            let edges = [
                RECT {
                    bottom: inside.top,
                    ..area
                },
                RECT {
                    top: inside.bottom,
                    ..area
                },
                RECT {
                    top: inside.top,
                    bottom: inside.bottom,
                    right: inside.left,
                    ..area
                },
                RECT {
                    top: inside.top,
                    bottom: inside.bottom,
                    left: inside.right,
                    ..area
                },
            ];
            // Without an image, all of it is border.
            let edges = if self.last.is_some() {
                &edges[..]
            } else {
                &[area][..]
            };
            for edge in edges
                .iter()
                .filter(|e| e.right > e.left && e.bottom > e.top)
            {
                FillRect(context, edge, brush);
            }
            let _ = DeleteObject(brush.into());
            if self.last.is_some() {
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: own_width,
                        biHeight: -own_height,
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                SetDIBitsToDevice(
                    context,
                    inside.left,
                    inside.top,
                    own_width as u32,
                    own_height as u32,
                    0,
                    0,
                    0,
                    own_height as u32,
                    self.pixels.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                );
            }
            ReleaseDC(Some(window), context);
        }
    }
}

/// What gives the images to a `Picture` at their time.
pub struct Screen {
    picture: Arc<Picture>,
    image: Option<Image>,
    /// The one that is no longer used, to use its memory again.
    spare: Vec<u8>,
    shown: i64,
    end: i64,
    /// Whoever wants to know that there is a new one.
    notify: Option<Box<dyn Fn() + Send>>,
}

impl Screen {
    pub fn new(picture: Arc<Picture>, notify: Option<Box<dyn Fn() + Send>>) -> Self {
        Self {
            picture,
            image: None,
            spare: Vec::new(),
            shown: 0,
            end: 0,
            notify,
        }
    }
}

impl Output for Screen {
    fn wanted(&self) -> Vec<IMFMediaType> {
        let kind = |format: Format| {
            types::from_list(&[
                (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Video)),
                (MF_MT_SUBTYPE, Value::Guid(format.guid())),
            ])
        };
        vec![kind(Format::Nv12)]
    }

    fn set_type(&mut self, kind: &IMFMediaType) -> Result<()> {
        self.image = Some(Image::read(kind)?);
        Ok(())
    }

    fn put(&mut self, sample: &IMFSample, turn: &Turn) -> Result<()> {
        /// How late one can be and still be shown.
        const LATE: i64 = SECOND / 20;
        /// At least this many are shown, although they are late.
        const FEWEST: i64 = SECOND / 4;
        let image = self
            .image
            .ok_or(Error::from_hresult(MF_E_NOT_INITIALIZED))?;
        let time = buffers::time_of(sample);
        self.end = time + buffers::duration_of(sample).max(image.duration());
        let now = system_time();
        let is_late = turn.clock.now() - time > LATE;
        if is_late && now - self.shown < FEWEST {
            return Ok(());
        }
        // SAFETY: calls to an object.
        let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
        let size = [image.width, image.height];
        let recycled = std::mem::take(&mut self.spare);
        let frame = buffers::with_surface(&buffer, image.format, size, image.stride, |surface| {
            // SAFETY: it is all there.
            unsafe { pixels::to_nv12(surface, image.colors, recycled) }
        })?;
        // The first one is seen at once, although it is not moving.
        let is_first = turn.ready();
        if !is_first && !turn.wait_until(time) {
            return Ok(());
        }
        let old = self.picture.set(frame, time, image.rotation);
        self.spare = old.map_or(Vec::new(), |old| old.data);
        self.picture.draw();
        self.shown = system_time();
        if let Some(notify) = &self.notify {
            notify();
        }
        Ok(())
    }

    fn finish(&mut self, turn: &Turn) -> Result<()> {
        turn.wait_until(self.end);
        Ok(())
    }

    fn forget(&mut self) {
        (self.shown, self.end) = (0, 0);
    }
}
