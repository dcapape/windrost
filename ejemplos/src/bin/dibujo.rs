//! Draws with GDI on an in-memory bitmap and writes the result, to compare it pixel by pixel with
//! that of Windows. It does not draw text: each system has its own fonts.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null;

type Handle = u64;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// `BITMAPINFO`, with room for the masks or two colors.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Info {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    bytes: u32,
    per_meter: [i32; 2],
    used: u32,
    important: u32,
    colors: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Bitmap {
    kind: i32,
    width: i32,
    height: i32,
    line: i32,
    planes: u16,
    bits: u16,
    data: u64,
}

#[repr(C)]
struct Vertex {
    x: i32,
    y: i32,
    color: [u16; 4],
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: Handle) -> Handle;
    fn DeleteDC(context: Handle) -> i32;
    fn CreateDIBSection(
        context: Handle,
        info: *const Info,
        usage: u32,
        bits: *mut *mut u32,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn CreateBitmap(w: i32, h: i32, planes: u32, bits: u32, data: *const c_void) -> Handle;
    fn SelectObject(context: Handle, object: Handle) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn GetObjectW(object: Handle, size: i32, target: *mut c_void) -> i32;
    fn GetObjectType(object: Handle) -> u32;
    fn GetStockObject(which: i32) -> Handle;
    fn CreateSolidBrush(color: u32) -> Handle;
    fn CreateHatchBrush(style: i32, color: u32) -> Handle;
    fn CreatePatternBrush(bitmap: Handle) -> Handle;
    fn CreatePen(style: i32, width: i32, color: u32) -> Handle;
    fn PatBlt(context: Handle, x: i32, y: i32, w: i32, h: i32, operation: u32) -> i32;
    fn BitBlt(
        context: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        source: Handle,
        source_x: i32,
        source_y: i32,
        operation: u32,
    ) -> i32;
    fn StretchBlt(
        context: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        source: Handle,
        source_x: i32,
        source_y: i32,
        source_w: i32,
        source_h: i32,
        operation: u32,
    ) -> i32;
    fn SetStretchBltMode(context: Handle, mode: i32) -> i32;
    fn StretchDIBits(
        context: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        source_x: i32,
        source_y: i32,
        source_w: i32,
        source_h: i32,
        bits: *const c_void,
        info: *const Info,
        usage: u32,
        operation: u32,
    ) -> i32;
    fn SetDIBitsToDevice(
        context: Handle,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        source_x: i32,
        source_y: i32,
        first: u32,
        lines: u32,
        bits: *const c_void,
        info: *const Info,
        usage: u32,
    ) -> i32;
    fn GetDIBits(
        context: Handle,
        bitmap: Handle,
        first: u32,
        lines: u32,
        bits: *mut c_void,
        info: *mut Info,
        usage: u32,
    ) -> i32;
    fn Rectangle(context: Handle, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn MoveToEx(context: Handle, x: i32, y: i32, old: *mut Point) -> i32;
    fn LineTo(context: Handle, x: i32, y: i32) -> i32;
    fn Polyline(context: Handle, points: *const Point, count: i32) -> i32;
    fn Polygon(context: Handle, points: *const Point, count: i32) -> i32;
    fn SetPixel(context: Handle, x: i32, y: i32, color: u32) -> u32;
    fn GetPixel(context: Handle, x: i32, y: i32) -> u32;
    fn SetBkColor(context: Handle, color: u32) -> u32;
    fn SetTextColor(context: Handle, color: u32) -> u32;
    fn SetBkMode(context: Handle, mode: i32) -> i32;
    fn SetROP2(context: Handle, mode: i32) -> i32;
    fn SetBrushOrgEx(context: Handle, x: i32, y: i32, old: *mut Point) -> i32;
    fn SetViewportOrgEx(context: Handle, x: i32, y: i32, old: *mut Point) -> i32;
    fn SaveDC(context: Handle) -> i32;
    fn RestoreDC(context: Handle, state: i32) -> i32;
    fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> Handle;
    fn CombineRgn(target: Handle, a: Handle, b: Handle, mode: i32) -> i32;
    fn GetRgnBox(region: Handle, target: *mut Rect) -> i32;
    fn EqualRgn(a: Handle, b: Handle) -> i32;
    fn PtInRegion(region: Handle, x: i32, y: i32) -> i32;
    fn OffsetRgn(region: Handle, x: i32, y: i32) -> i32;
    fn FillRgn(context: Handle, region: Handle, brush: Handle) -> i32;
    fn SelectClipRgn(context: Handle, region: Handle) -> i32;
    fn IntersectClipRect(context: Handle, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn ExcludeClipRect(context: Handle, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn GetClipBox(context: Handle, target: *mut Rect) -> i32;
    fn RectVisible(context: Handle, area: *const Rect) -> i32;
    fn GdiFlush() -> i32;
}

#[link(name = "msimg32")]
unsafe extern "system" {
    fn AlphaBlend(
        context: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        source: Handle,
        source_x: i32,
        source_y: i32,
        source_w: i32,
        source_h: i32,
        function: u32,
    ) -> i32;
    fn TransparentBlt(
        context: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        source: Handle,
        source_x: i32,
        source_y: i32,
        source_w: i32,
        source_h: i32,
        color: u32,
    ) -> i32;
    fn GradientFill(
        context: Handle,
        vertices: *const Vertex,
        count: u32,
        mesh: *const [u32; 2],
        meshes: u32,
        mode: u32,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FillRect(context: Handle, area: *const Rect, brush: Handle) -> i32;
    fn FrameRect(context: Handle, area: *const Rect, brush: Handle) -> i32;
    fn InvertRect(context: Handle, area: *const Rect) -> i32;
    fn DrawFocusRect(context: Handle, area: *const Rect) -> i32;
}

const COPY: u32 = 0x00CC_0020;
const XOR: u32 = 0x0066_0046;
const AND: u32 = 0x0088_00C6;
const NOT_COPY: u32 = 0x0033_0008;
const RED: u32 = 0x0000FF;
const GREEN: u32 = 0x00FF00;
const BLUE: u32 = 0xFF0000;
const HOLLOW: i32 = 5;
const NO_PEN: i32 = 8;

const W: i32 = 24;
const H: i32 = 12;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

fn info(width: i32, height: i32, bits: u16) -> Info {
    Info {
        size: 40,
        width,
        height,
        planes: 1,
        bits,
        ..Info::default()
    }
}

/// A context with its bitmap, top-down.
struct Canvas {
    context: Handle,
    bitmap: Handle,
    pixels: *mut u32,
}

impl Canvas {
    fn new() -> Self {
        let mut pixels = std::ptr::null_mut();
        // SAFETY: the description is valid.
        unsafe {
            let context = CreateCompatibleDC(0);
            let bitmap = CreateDIBSection(context, &info(W, -H, 32), 0, &mut pixels, 0, 0);
            SelectObject(context, bitmap);
            Self {
                context,
                bitmap,
                pixels,
            }
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the bitmap has that size and lives as long as `self`.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.pixels, (W * H) as usize)
        }
    }

    /// Writes the drawing, with one letter per color, and erases it.
    fn show(&mut self, title: &str) {
        println!("{title}:");
        let colors: std::collections::HashSet<u32> = self.pixels().iter().copied().collect();
        if colors.len() > 50 {
            for line in self.pixels().chunks(W as usize) {
                let line: Vec<String> = line.iter().map(|pixel| format!("{pixel:x}")).collect();
                println!("  {}", line.join(" "));
            }
            self.pixels().fill(0);
            return;
        }
        let mut letters = HashMap::from([(0, '.')]);
        let mut names = String::new();
        for line in self.pixels().chunks(W as usize) {
            let mut text = String::new();
            for &pixel in line {
                let next = (b'A' + letters.len() as u8 - 1) as char;
                text.push(*letters.entry(pixel).or_insert_with(|| {
                    names += &format!(" {next}={pixel:x}");
                    next
                }));
            }
            println!("  {text}");
        }
        println!(" {names}");
        self.pixels().fill(0);
    }

    /// Fills it with a drawing in which every pixel is different.
    fn pattern(&mut self) {
        for (at, pixel) in self.pixels().iter_mut().enumerate() {
            let (x, y) = (at as u32 % W as u32, at as u32 / W as u32);
            *pixel = (x * 10) << 16 | (y * 20) << 8 | ((x ^ y) * 3);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: they were created by `new`.
        unsafe {
            DeleteDC(self.context);
            DeleteObject(self.bitmap);
        }
    }
}

fn main() {
    let mut canvas = Canvas::new();
    let mut other = Canvas::new();
    // SAFETY: the pointers are valid during each call.
    unsafe {
        fills(&mut canvas);
        lines(&mut canvas);
        shapes(&mut canvas);
        copies(&mut canvas, &mut other);
        dibs(&mut canvas);
        blends(&mut canvas, &mut other);
        regions(&mut canvas);
        objects(&canvas);
    }
}

unsafe fn fills(canvas: &mut Canvas) {
    let dc = canvas.context;
    unsafe {
        let brush = CreateSolidBrush(0x30_2010);
        FillRect(dc, &rect(2, 2, 10, 6), brush);
        FillRect(dc, &rect(14, 8, 12, 3), brush); // reversed
        FillRect(dc, &rect(20, -3, 40, 3), brush);
        FrameRect(dc, &rect(1, 7, 9, 11), brush);
        canvas.show("FillRect");
        SelectObject(dc, brush);
        PatBlt(dc, 1, 1, 6, 4, 0x00F0_0021);
        PatBlt(dc, 4, 2, 6, 4, 0x005A_0049);
        PatBlt(dc, 12, 1, 4, 3, 0x00FF_0062);
        PatBlt(dc, 13, 2, 8, 5, 0x0055_0009);
        PatBlt(dc, 9, 9, -4, -2, 0x00F0_0021);
        InvertRect(dc, &rect(0, 10, 20, 12));
        DrawFocusRect(dc, &rect(15, 5, 23, 11));
        DrawFocusRect(dc, &rect(10, 9, 14, 12));
        canvas.show("PatBlt");
        SelectObject(dc, GetStockObject(0));
        DeleteObject(brush);

        // Tramas.
        SetBkColor(dc, 0x111111);
        for style in 0..6 {
            let brush = CreateHatchBrush(style, GREEN);
            FillRect(dc, &rect(style * 4, 0, style * 4 + 4, 12), brush);
            DeleteObject(brush);
        }
        canvas.show("CreateHatchBrush");
        let bits: [u16; 8] = [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0xFF];
        let bitmap = CreateBitmap(8, 8, 1, 1, bits.as_ptr().cast());
        let brush = CreatePatternBrush(bitmap);
        SetTextColor(dc, RED);
        SetBkColor(dc, BLUE);
        SetBrushOrgEx(dc, 3, 1, std::ptr::null_mut());
        FillRect(dc, &rect(1, 1, 20, 11), brush);
        SetBrushOrgEx(dc, 0, 0, std::ptr::null_mut());
        canvas.show("CreatePatternBrush");
        DeleteObject(brush);
        DeleteObject(bitmap);
    }
}

unsafe fn lines(canvas: &mut Canvas) {
    let dc = canvas.context;
    unsafe {
        let pen = CreatePen(0, 1, RED);
        SelectObject(dc, pen);
        let ends = [(23, 0), (23, 5), (17, 11), (5, 11), (0, 11), (0, 4), (4, 0)];
        for (x, y) in ends {
            MoveToEx(dc, 11, 5, std::ptr::null_mut());
            LineTo(dc, x, y);
        }
        canvas.show("LineTo");
        for (x, y) in ends {
            MoveToEx(dc, x, y, std::ptr::null_mut());
            LineTo(dc, 11, 5);
        }
        canvas.show("LineTo hacia dentro");
        MoveToEx(dc, -30, -11, std::ptr::null_mut());
        LineTo(dc, 50, 20);
        let points = [(2, 9), (8, 2), (14, 9), (20, 1)].map(|(x, y)| Point { x, y });
        Polyline(dc, points.as_ptr(), 4);
        canvas.show("Polyline");
        SelectObject(dc, GetStockObject(7));
        DeleteObject(pen);

        SetBkColor(dc, 0x222222);
        for style in 1..5 {
            for mode in 1..3 {
                let pen = CreatePen(style, 1, GREEN);
                SelectObject(dc, pen);
                SetBkMode(dc, mode);
                MoveToEx(dc, 0, style * 3 + mode - 4, std::ptr::null_mut());
                LineTo(dc, 24, style * 3 + mode - 4);
                SelectObject(dc, GetStockObject(7));
                DeleteObject(pen);
            }
        }
        canvas.show("estilos de línea");
        let pen = CreatePen(6, 3, BLUE);
        SelectObject(dc, pen);
        SelectObject(dc, GetStockObject(HOLLOW));
        Rectangle(dc, 1, 1, 14, 10);
        SelectObject(dc, GetStockObject(7));
        DeleteObject(pen);
        canvas.show("PS_INSIDEFRAME");
        SelectObject(dc, GetStockObject(6));
        for mode in 1..17 {
            SetPixel(dc, mode, 5, 0x0F0F0F);
            SetROP2(dc, mode);
            MoveToEx(dc, mode, 3, std::ptr::null_mut());
            LineTo(dc, mode, 8);
        }
        SetROP2(dc, 13);
        canvas.show("SetROP2");
    }
}

unsafe fn shapes(canvas: &mut Canvas) {
    let dc = canvas.context;
    unsafe {
        let (pen, brush) = (CreatePen(0, 1, RED), CreateSolidBrush(GREEN));
        SelectObject(dc, pen);
        SelectObject(dc, brush);
        Rectangle(dc, 1, 1, 8, 6);
        Rectangle(dc, 10, 1, 12, 3);
        Rectangle(dc, 14, 1, 15, 2);
        Rectangle(dc, 16, 0, 17, 3);
        Rectangle(dc, 18, 1, 22, 2);
        Rectangle(dc, 20, 9, 12, 4);
        SelectObject(dc, GetStockObject(NO_PEN));
        Rectangle(dc, 1, 7, 8, 11);
        canvas.show("Rectangle");
        SelectObject(dc, pen);
        let points = [(2, 1), (12, 3), (7, 10)].map(|(x, y)| Point { x, y });
        Polygon(dc, points.as_ptr(), 3);
        let points = [(14, 1), (22, 1), (22, 9), (14, 9)].map(|(x, y)| Point { x, y });
        Polygon(dc, points.as_ptr(), 4);
        canvas.show("Polygon");
        let old = SetPixel(dc, 3, 3, 0x123456);
        println!(
            "píxeles: {old:x} {:x} {:x} {:x}",
            GetPixel(dc, 3, 3),
            GetPixel(dc, -1, 0),
            SetPixel(dc, 99, 0, 1)
        );
        canvas.show("SetPixel");
        SelectObject(dc, GetStockObject(7));
        SelectObject(dc, GetStockObject(0));
        DeleteObject(pen);
        DeleteObject(brush);
    }
}

unsafe fn copies(canvas: &mut Canvas, other: &mut Canvas) {
    let (dc, from) = (canvas.context, other.context);
    other.pattern();
    unsafe {
        BitBlt(dc, 1, 1, 8, 5, from, 3, 2, COPY);
        BitBlt(dc, 12, 1, 8, 5, from, 20, 9, COPY); // goes out at the bottom
        BitBlt(dc, 2, 7, 6, 4, from, 1, 1, NOT_COPY);
        BitBlt(dc, 10, 7, 6, 4, from, 1, 1, XOR);
        canvas.show("BitBlt");
        canvas.pattern();
        BitBlt(dc, 3, 2, 18, 8, dc, 0, 0, COPY);
        BitBlt(dc, 0, 0, 10, 8, dc, 2, 1, COPY);
        BitBlt(dc, 12, 4, 6, 6, from, 0, 0, AND);
        canvas.show("BitBlt encima de sí mismo");
        SetStretchBltMode(dc, 3);
        StretchBlt(dc, 0, 0, 12, 6, from, 2, 2, 5, 3, COPY);
        StretchBlt(dc, 13, 0, 5, 3, from, 0, 0, 12, 10, COPY);
        canvas.show("StretchBlt");
        StretchBlt(dc, 9, 0, -8, 4, from, 2, 2, 8, 4, COPY);
        StretchBlt(dc, 12, 5, 8, -4, from, 2, 2, 8, 4, COPY);
        StretchBlt(dc, 1, 6, 8, 4, from, 9, 2, -8, 4, COPY);
        canvas.show("StretchBlt en espejo");

        // From a bitmap of one bit per pixel and to it.
        let bits: [u16; 4] = [0xF0, 0xCC, 0xAA, 0x0F];
        let mono = CreateBitmap(8, 4, 1, 1, bits.as_ptr().cast());
        let mono_dc = CreateCompatibleDC(0);
        SelectObject(mono_dc, mono);
        SetTextColor(dc, RED);
        SetBkColor(dc, GREEN);
        BitBlt(dc, 1, 1, 8, 4, mono_dc, 0, 0, COPY);
        PatBlt(from, 4, 0, 3, 3, 0x00FF_0062);
        SetPixel(from, 8, 1, 0xFFFFFF);
        SetBkColor(from, 0xFFFFFF);
        BitBlt(mono_dc, 0, 0, 8, 4, from, 2, 0, COPY);
        BitBlt(dc, 12, 1, 8, 4, mono_dc, 0, 0, COPY);
        canvas.show("un bit por píxel");
        DeleteDC(mono_dc);
        DeleteObject(mono);
    }
}

unsafe fn dibs(canvas: &mut Canvas) {
    let dc = canvas.context;
    let data: [u32; 12] = std::array::from_fn(|at| (0x10_0000 * at as u32) | 0x0800 | at as u32);
    unsafe {
        let bits = data.as_ptr().cast();
        let up = info(4, 3, 32);
        let down = info(4, -3, 32);
        let mut masks = info(4, -3, 32);
        masks.compression = 3;
        masks.colors = [0xFF, 0xFF00, 0xFF_0000];
        let results = [
            StretchDIBits(dc, 0, 0, 4, 3, 0, 0, 4, 3, bits, &up, 0, COPY),
            StretchDIBits(dc, 5, 0, 4, 3, 0, 0, 4, 3, bits, &down, 0, COPY),
            StretchDIBits(dc, 10, 0, 8, 6, 0, 0, 4, 3, bits, &masks, 0, COPY),
            StretchDIBits(dc, 0, 4, 2, 2, 1, 1, 2, 2, bits, &down, 0, COPY),
            StretchDIBits(dc, 4, 4, 2, 2, 1, 0, 2, 2, bits, &up, 0, COPY),
            SetDIBitsToDevice(dc, 0, 8, 4, 3, 0, 0, 0, 3, bits, &up, 0),
            SetDIBitsToDevice(dc, 5, 8, 3, 2, 1, 0, 0, 3, bits, &down, 0),
        ];
        println!("líneas: {results:?}");
        canvas.show("StretchDIBits");
        StretchDIBits(dc, 7, 0, -6, 3, 0, 0, 4, 3, bits, &up, 0, COPY);
        StretchDIBits(dc, 9, 6, 4, -6, 0, 0, 4, 3, bits, &up, 0, COPY);
        StretchDIBits(dc, 15, 0, 4, 3, 3, 0, -4, 3, bits, &up, 0, COPY);
        canvas.show("StretchDIBits en espejo");

        // 24, 16, 8 and 1 bits.
        let bytes: Vec<u8> = (0..64).map(|at| at * 4).collect();
        let bits = bytes.as_ptr().cast();
        SetDIBitsToDevice(dc, 0, 0, 5, 3, 0, 0, 0, 3, bits, &info(5, -3, 24), 0);
        SetDIBitsToDevice(dc, 6, 0, 5, 3, 0, 0, 0, 3, bits, &info(5, -3, 16), 0);
        let mut two = info(12, -3, 1);
        two.colors = [0x112233, 0x445566, 0];
        SetDIBitsToDevice(dc, 12, 0, 12, 3, 0, 0, 0, 3, bits, &two, 0);
        canvas.show("otros formatos");

        canvas.pattern();
        for (height, bits) in [(H, 32), (-H, 32), (H, 24), (-H, 16)] {
            let mut target = vec![0u8; (W * H * 4) as usize];
            let mut about = info(W, height, bits);
            let lines = GetDIBits(
                dc,
                canvas.bitmap,
                1,
                2,
                target.as_mut_ptr().cast(),
                &mut about,
                0,
            );
            println!(
                "GetDIBits {height} {bits}: {lines} {} {:02x?}",
                about.bytes,
                &target[..24]
            );
        }
        let mut about = info(W, H, 32);
        let nothing = std::ptr::null_mut();
        let result = GetDIBits(dc, canvas.bitmap, 0, H as u32, nothing, &mut about, 0);
        println!("GetDIBits sin sitio: {result}");
        let mut about = Info {
            size: 40,
            ..Info::default()
        };
        let target = std::ptr::null_mut();
        let result = GetDIBits(dc, canvas.bitmap, 0, 0, target, &mut about, 0);
        println!(
            "GetDIBits: {result} {}x{} {} {}",
            about.width, about.height, about.bits, about.bytes
        );
        canvas.pixels().fill(0);
    }
}

unsafe fn blends(canvas: &mut Canvas, other: &mut Canvas) {
    let (dc, from) = (canvas.context, other.context);
    canvas.pattern();
    for (at, pixel) in other.pixels().iter_mut().enumerate() {
        let alpha = at as u32 * 7 % 256;
        // The colors are already multiplied by the opacity.
        *pixel = alpha << 24 | alpha << 16 | (alpha / 2) << 8 | (alpha / 3);
    }
    unsafe {
        AlphaBlend(dc, 1, 1, 10, 4, from, 2, 2, 10, 4, 128 << 16);
        AlphaBlend(dc, 12, 1, 10, 4, from, 2, 2, 10, 4, 1 << 24 | 255 << 16);
        AlphaBlend(dc, 1, 6, 10, 4, from, 2, 2, 10, 4, 1 << 24 | 100 << 16);
        canvas.show("AlphaBlend");
        other.pattern();
        SetPixel(from, 3, 3, 0x010203);
        SetPixel(from, 5, 4, 0x010203);
        TransparentBlt(dc, 1, 1, 8, 6, from, 1, 1, 8, 6, 0x010203);
        TransparentBlt(dc, 11, 1, 12, 8, from, 2, 2, 6, 4, 0x010203);
        canvas.show("TransparentBlt");
        let vertices = [
            Vertex {
                x: 0,
                y: 0,
                color: [0xFF00, 0, 0x8000, 0],
            },
            Vertex {
                x: 10,
                y: 5,
                color: [0, 0xFF00, 0x1000, 0],
            },
        ];
        GradientFill(dc, vertices.as_ptr(), 2, &[0, 1], 1, 0);
        SetViewportOrgEx(dc, 12, 0, std::ptr::null_mut());
        GradientFill(dc, vertices.as_ptr(), 2, &[0, 1], 1, 1);
        SetViewportOrgEx(dc, 0, 0, std::ptr::null_mut());
        canvas.show("GradientFill");
    }
}

unsafe fn regions(canvas: &mut Canvas) {
    let dc = canvas.context;
    unsafe {
        let (a, b) = (CreateRectRgn(2, 1, 12, 7), CreateRectRgn(8, 4, 20, 11));
        let brush = CreateSolidBrush(BLUE);
        let mut area = Rect::default();
        for mode in 1..6 {
            let target = CreateRectRgn(0, 0, 0, 0);
            let kind = CombineRgn(target, a, b, mode);
            GetRgnBox(target, &mut area);
            FillRgn(dc, target, brush);
            canvas.show(&format!("CombineRgn {mode}: {kind} {area:?}"));
            println!(
                "  {} {} {}",
                EqualRgn(target, a),
                PtInRegion(target, 9, 5),
                OffsetRgn(target, 3, 3)
            );
            DeleteObject(target);
        }
        let empty = CreateRectRgn(3, 3, 3, 9);
        println!("vacía: {} {area:?}", GetRgnBox(empty, &mut area));

        println!("recorte: {} {area:?}", GetClipBox(dc, &mut area));
        let states = [SaveDC(dc), SaveDC(dc)];
        let kinds = [
            SelectClipRgn(dc, a),
            ExcludeClipRect(dc, 4, 2, 6, 4),
            IntersectClipRect(dc, 3, 0, 24, 6),
        ];
        println!("{states:?} {kinds:?}");
        println!("recorte: {} {area:?}", GetClipBox(dc, &mut area));
        println!(
            "se ven: {} {}",
            RectVisible(dc, &rect(0, 0, 4, 4)),
            RectVisible(dc, &rect(4, 2, 6, 4))
        );
        SetViewportOrgEx(dc, 1, 1, std::ptr::null_mut());
        FillRect(dc, &rect(0, 0, 24, 12), brush);
        println!("recorte movido: {} {area:?}", GetClipBox(dc, &mut area));
        canvas.show("recorte");
        println!("{} {}", RestoreDC(dc, -1), RestoreDC(dc, 1));
        println!("{} {area:?}", RestoreDC(dc, 1));
        FillRect(dc, &rect(0, 0, 3, 3), brush);
        canvas.show("RestoreDC");
        for object in [a, b, empty, brush] {
            println!("{}", DeleteObject(object));
        }
    }
}

unsafe fn objects(canvas: &Canvas) {
    unsafe {
        let mut bitmap = Bitmap::default();
        let target = (&raw mut bitmap).cast();
        let size = GetObjectW(canvas.bitmap, size_of::<Bitmap>() as i32, target);
        let has_data = std::mem::take(&mut bitmap.data) != 0;
        println!("DIB: {size} {bitmap:?} {has_data}");
        let mono = CreateBitmap(17, 5, 1, 1, null());
        let size = GetObjectW(mono, size_of::<Bitmap>() as i32, target);
        println!("mapa: {size} {bitmap:?}");
        println!("tamaño: {}", GetObjectW(mono, 0, std::ptr::null_mut()));
        DeleteObject(mono);

        let mut brush = [0u32; 4];
        let handle = CreateSolidBrush(0x123456);
        let size = GetObjectW(handle, 16, brush.as_mut_ptr().cast());
        println!("brocha: {size} {:x?}", &brush[..2]);
        let pen = CreatePen(1, 2, 0x654321);
        let mut about = [0u32; 4];
        let size = GetObjectW(pen, 16, about.as_mut_ptr().cast());
        println!("pluma: {size} {about:x?}");
        let types = [
            canvas.context,
            canvas.bitmap,
            handle,
            pen,
            GetStockObject(17),
        ];
        println!("tipos: {:?}", types.map(|object| GetObjectType(object)));
        DeleteObject(handle);
        DeleteObject(pen);
    }
}
