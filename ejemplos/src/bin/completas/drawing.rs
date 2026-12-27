//! El dibujo de `gdi32`: coordenadas transformadas, trayectos, recortes, paletas, letras y
//! metarchivos. Se dibuja en un mapa de bits y se mira qué píxeles han cambiado.

use crate::own::check;
use crate::wide;
use std::ptr::{null, null_mut};

type Point = [i32; 2];
type Area = [i32; 4];

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateDIBSection(
        context: u64,
        info: *const [i32; 11],
        usage: u32,
        bits: *mut *mut u32,
        section: u64,
        offset: u32,
    ) -> u64;
    fn CreateBitmap(width: i32, height: i32, planes: u32, depth: u32, bits: *const u8) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn DeleteDC(context: u64) -> i32;
    fn GetStockObject(index: i32) -> u64;
    fn GetObjectType(object: u64) -> u32;
    fn SaveDC(context: u64) -> i32;
    fn RestoreDC(context: u64, saved: i32) -> i32;
    fn PatBlt(context: u64, x: i32, y: i32, width: i32, height: i32, rop: u32) -> i32;
    fn Rectangle(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    fn Ellipse(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    fn MoveToEx(context: u64, x: i32, y: i32, old: *mut Point) -> i32;
    fn LineTo(context: u64, x: i32, y: i32) -> i32;
    fn PolyBezier(context: u64, points: *const Point, count: u32) -> i32;
    fn PolyPolygon(context: u64, points: *const Point, counts: *const i32, count: i32) -> i32;
    fn SetPolyFillMode(context: u64, mode: i32) -> i32;
    fn CreateSolidBrush(color: u32) -> u64;
    fn CreatePen(style: i32, width: i32, color: u32) -> u64;
    fn ExtCreatePen(
        style: u32,
        width: u32,
        brush: *const [u32; 4],
        count: u32,
        lengths: *const u32,
    ) -> u64;
    fn SetMapMode(context: u64, mode: i32) -> i32;
    fn SetWindowExtEx(context: u64, x: i32, y: i32, old: *mut Point) -> i32;
    fn SetViewportExtEx(context: u64, x: i32, y: i32, old: *mut Point) -> i32;
    fn SetViewportOrgEx(context: u64, x: i32, y: i32, old: *mut Point) -> i32;
    fn LPtoDP(context: u64, points: *mut Point, count: i32) -> i32;
    fn DPtoLP(context: u64, points: *mut Point, count: i32) -> i32;
    fn SetGraphicsMode(context: u64, mode: i32) -> i32;
    fn SetWorldTransform(context: u64, form: *const [f32; 6]) -> i32;
    fn BeginPath(context: u64) -> i32;
    fn EndPath(context: u64) -> i32;
    fn CloseFigure(context: u64) -> i32;
    fn FillPath(context: u64) -> i32;
    fn StrokePath(context: u64) -> i32;
    fn WidenPath(context: u64) -> i32;
    fn PathToRegion(context: u64) -> u64;
    fn SelectClipPath(context: u64, mode: i32) -> i32;
    fn SelectClipRgn(context: u64, region: u64) -> i32;
    fn GetPath(context: u64, points: *mut Point, kinds: *mut u8, count: i32) -> i32;
    fn GetRgnBox(region: u64, area: *mut Area) -> i32;
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> u64;
    fn GetRegionData(region: u64, size: u32, data: *mut u8) -> u32;
    fn ExtCreateRegion(form: *const [f32; 6], size: u32, data: *const u8) -> u64;
    fn EqualRgn(a: u64, b: u64) -> i32;
    fn ExtFloodFill(context: u64, x: i32, y: i32, color: u32, how: u32) -> i32;
    fn MaskBlt(
        context: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        mask: u64,
        mask_x: i32,
        mask_y: i32,
        rop: u32,
    ) -> i32;
    fn PlgBlt(
        context: u64,
        corners: *const [Point; 3],
        source: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        mask: u64,
        mask_x: i32,
        mask_y: i32,
    ) -> i32;
    fn CreatePalette(palette: *const u8) -> u64;
    fn GetPaletteEntries(palette: u64, start: u32, count: u32, target: *mut u32) -> u32;
    fn GetNearestPaletteIndex(palette: u64, color: u32) -> u32;
    fn CreateEnhMetaFileW(
        reference: u64,
        name: *const u16,
        frame: *const Area,
        description: *const u16,
    ) -> u64;
    fn CloseEnhMetaFile(context: u64) -> u64;
    fn DeleteEnhMetaFile(file: u64) -> i32;
    fn PlayEnhMetaFile(context: u64, file: u64, area: *const Area) -> i32;
    fn GetEnhMetaFileBits(file: u64, size: u32, target: *mut u8) -> u32;
    fn SetEnhMetaFileBits(size: u32, data: *const u8) -> u64;
    fn GetEnhMetaFileDescriptionW(file: u64, size: u32, target: *mut u16) -> u32;
    fn EnumEnhMetaFile(
        context: u64,
        file: u64,
        told: extern "system" fn(u64, u64, *const u32, i32, *mut u32) -> i32,
        data: *mut u32,
        area: *const Area,
    ) -> i32;
    fn CreateMetaFileW(name: *const u16) -> u64;
    fn CloseMetaFile(context: u64) -> u64;
    fn DeleteMetaFile(file: u64) -> i32;
    fn PlayMetaFile(context: u64, file: u64) -> i32;
    fn GetMetaFileBitsEx(file: u64, size: u32, target: *mut u8) -> u32;
    fn GetWinMetaFileBits(file: u64, size: u32, target: *mut u8, mode: i32, context: u64) -> u32;
    fn SetWinMetaFileBits(size: u32, data: *const u8, context: u64, picture: *const u8) -> u64;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        output: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        name: *const u16,
    ) -> u64;
    fn TextOutW(context: u64, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn SetBkMode(context: u64, mode: i32) -> i32;
    fn GetTextExtentPoint32W(context: u64, text: *const u16, count: i32, size: *mut Point) -> i32;
    fn GetGlyphIndicesW(
        context: u64,
        text: *const u16,
        count: i32,
        target: *mut u16,
        flags: u32,
    ) -> u32;
    fn GetTextExtentPointI(context: u64, glyphs: *const u16, count: i32, size: *mut Point) -> i32;
    fn GetFontData(context: u64, table: u32, offset: u32, target: *mut u8, size: u32) -> u32;
    fn GetOutlineTextMetricsW(context: u64, size: u32, target: *mut u8) -> u32;
    fn GetGlyphOutlineW(
        context: u64,
        letter: u32,
        format: u32,
        metrics: *mut [i32; 5],
        size: u32,
        target: *mut u8,
        matrix: *const [i32; 4],
    ) -> u32;
}

const WHITE: u32 = 0xFF_FFFF;
const SIDE: i32 = 64;
const NULL_BRUSH: i32 = 5;
const BLACK_BRUSH: i32 = 4;
const NULL_PEN: i32 = 8;

/// Un mapa de bits de 64 por 64 donde dibujar.
struct Canvas {
    context: u64,
    bitmap: u64,
    bits: *mut u32,
}

impl Canvas {
    fn new() -> Self {
        let info = [40, SIDE, -SIDE, 32 << 16 | 1, 0, 0, 0, 0, 0, 0, 0];
        let mut bits = null_mut();
        // SAFETY: la cabecera está entera.
        unsafe {
            let context = CreateCompatibleDC(0);
            let bitmap = CreateDIBSection(context, &info, 0, &mut bits, 0, 0);
            SelectObject(context, bitmap);
            let canvas = Self {
                context,
                bitmap,
                bits,
            };
            canvas.clear();
            SelectObject(context, GetStockObject(BLACK_BRUSH));
            canvas
        }
    }

    fn clear(&self) {
        // SAFETY: son los píxeles del mapa.
        unsafe { std::slice::from_raw_parts_mut(self.bits, (SIDE * SIDE) as usize) }.fill(WHITE);
    }

    fn at(&self, x: i32, y: i32) -> u32 {
        // SAFETY: está dentro.
        unsafe { *self.bits.add((y * SIDE + x) as usize) & WHITE }
    }

    /// Lo dibujado: el rectángulo que lo contiene y cuántos píxeles son.
    fn drawn(&self) -> (Area, i32) {
        let mut area = [SIDE, SIDE, 0, 0];
        let mut count = 0;
        for (x, y) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))) {
            if self.at(x, y) != WHITE {
                area = [
                    area[0].min(x),
                    area[1].min(y),
                    area[2].max(x + 1),
                    area[3].max(y + 1),
                ];
                count += 1;
            }
        }
        (area, count)
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: son suyos.
        unsafe {
            DeleteDC(self.context);
            DeleteObject(self.bitmap);
        }
    }
}

unsafe fn transforms() {
    let canvas = Canvas::new();
    let context = canvas.context;
    unsafe {
        SelectObject(context, GetStockObject(NULL_PEN));
        // Anisótropo: diez unidades del programa son veinte píxeles.
        SetMapMode(context, 8);
        SetWindowExtEx(context, 10, 10, null_mut());
        SetViewportExtEx(context, 20, 20, null_mut());
        SetViewportOrgEx(context, 4, 6, null_mut());
        let mut points = [[5, 5], [0, 0]];
        LPtoDP(context, points.as_mut_ptr(), 2);
        check("LPtoDP", points, [[14, 16], [4, 6]]);
        DPtoLP(context, points.as_mut_ptr(), 2);
        check("DPtoLP", points, [[5, 5], [0, 0]]);
        PatBlt(context, 1, 1, 5, 5, 0x42);
        check("PatBlt escalado", canvas.drawn(), ([6, 8, 16, 18], 100));
        canvas.clear();
        SetMapMode(context, 1);
        SetViewportOrgEx(context, 0, 0, null_mut());

        // Un cuarto de vuelta alrededor de (32, 32).
        SaveDC(context);
        check("SetGraphicsMode", SetGraphicsMode(context, 2), 1);
        let turn = [0.0, 1.0, -1.0, 0.0, 32.0, 32.0];
        check("SetWorldTransform", SetWorldTransform(context, &turn), 1);
        PatBlt(context, 0, 0, 20, 10, 0x42);
        check("girado", canvas.drawn(), ([22, 32, 32, 52], 200));
        RestoreDC(context, -1);
        canvas.clear();
        PatBlt(context, 0, 0, 20, 10, 0x42);
        check("sin girar", canvas.drawn(), ([0, 0, 20, 10], 200));
    }
}

unsafe fn paths() {
    let canvas = Canvas::new();
    let context = canvas.context;
    unsafe {
        BeginPath(context);
        MoveToEx(context, 10, 10, null_mut());
        LineTo(context, 30, 10);
        LineTo(context, 30, 20);
        LineTo(context, 10, 20);
        CloseFigure(context);
        EndPath(context);
        check("nada mientras se traza", canvas.drawn().1, 0);
        check(
            "GetPath, cuántos",
            GetPath(context, null_mut(), null_mut(), 0),
            4,
        );
        let (mut points, mut kinds) = ([[0; 2]; 4], [0; 4]);
        GetPath(context, points.as_mut_ptr(), kinds.as_mut_ptr(), 4);
        check("GetPath, tipos", kinds, [6, 2, 2, 3]);
        check("GetPath, puntos", points[2], [30, 20]);
        FillPath(context);
        check("FillPath", canvas.drawn(), ([10, 10, 30, 20], 200));
        check("se gasta", FillPath(context), 0);
        canvas.clear();

        // Un trazo ancho, con los extremos planos.
        const GEOMETRIC_FLAT_MITER: u32 = 0x1_2200;
        let brush = [0, 0, 0, 0];
        let pen = ExtCreatePen(GEOMETRIC_FLAT_MITER, 6, &brush, 0, null());
        check("ExtCreatePen", GetObjectType(pen), 11);
        let old = SelectObject(context, pen);
        BeginPath(context);
        MoveToEx(context, 10, 30, null_mut());
        LineTo(context, 40, 30);
        EndPath(context);
        StrokePath(context);
        check("StrokePath", canvas.drawn(), ([10, 27, 40, 33], 180));
        canvas.clear();
        BeginPath(context);
        MoveToEx(context, 10, 30, null_mut());
        LineTo(context, 40, 30);
        LineTo(context, 40, 50);
        EndPath(context);
        check("WidenPath", WidenPath(context), 1);
        let region = PathToRegion(context);
        let mut area = [0; 4];
        GetRgnBox(region, &mut area);
        // La esquina va en punta.
        check("PathToRegion", area, [10, 27, 43, 50]);
        DeleteObject(region);
        SelectObject(context, old);
        DeleteObject(pen);

        // Dos cuadrados, uno dentro de otro: el de dentro queda hueco o no.
        let points = [
            [10, 10],
            [40, 10],
            [40, 40],
            [10, 40],
            [20, 20],
            [30, 20],
            [30, 30],
            [20, 30],
        ];
        SelectObject(context, GetStockObject(NULL_PEN));
        SetPolyFillMode(context, 1);
        PolyPolygon(context, points.as_ptr(), [4, 4].as_ptr(), 2);
        check(
            "PolyPolygon alterno",
            (canvas.at(25, 25), canvas.at(15, 25)),
            (WHITE, 0),
        );
        SetPolyFillMode(context, 2);
        PolyPolygon(context, points.as_ptr(), [4, 4].as_ptr(), 2);
        check("PolyPolygon seguido", canvas.at(25, 25), 0);
        canvas.clear();

        // Un recorte redondo.
        BeginPath(context);
        SelectObject(context, GetStockObject(NULL_BRUSH));
        Ellipse(context, 10, 10, 50, 50);
        EndPath(context);
        check("SelectClipPath", SelectClipPath(context, 5), 1);
        SelectObject(context, GetStockObject(BLACK_BRUSH));
        PatBlt(context, 0, 0, SIDE, SIDE, 0x42);
        let (area, count) = canvas.drawn();
        check(
            "recorte redondo",
            (canvas.at(12, 12), canvas.at(30, 30)),
            (WHITE, 0),
        );
        check(
            "su tamaño",
            area.iter()
                .zip([10, 10, 50, 50])
                .all(|(a, b)| (a - b).abs() < 2),
            true,
        );
        // La superficie de un círculo de radio veinte: 1257.
        check("su superficie", (1180..1290).contains(&count), true);
        SelectClipRgn(context, 0);
        canvas.clear();

        // Una curva pasa por sus extremos y no llega a los puntos de en medio.
        let pen = CreatePen(0, 1, 0);
        SelectObject(context, pen);
        let points = [[5, 40], [5, 0], [55, 0], [55, 40]];
        PolyBezier(context, points.as_ptr(), 4);
        let (area, _) = canvas.drawn();
        check("PolyBezier", (canvas.at(5, 39), area[1]), (0, 10));
        SelectObject(context, GetStockObject(NULL_PEN));
        DeleteObject(pen);
        canvas.clear();

        // Rellena hasta el borde.
        SelectObject(context, GetStockObject(7));
        SelectObject(context, GetStockObject(NULL_BRUSH));
        Rectangle(context, 10, 10, 30, 30);
        let red = CreateSolidBrush(0xFF);
        SelectObject(context, red);
        check("ExtFloodFill", ExtFloodFill(context, 20, 20, 0, 0), 1);
        check("rellena dentro", canvas.at(11, 11), 0xFF_0000);
        check("y no fuera", canvas.at(9, 9), WHITE);
        SelectObject(context, GetStockObject(BLACK_BRUSH));
        DeleteObject(red);
    }
}

unsafe fn pieces() {
    let canvas = Canvas::new();
    let context = canvas.context;
    let source = Canvas::new();
    unsafe {
        // Una región va y vuelve de sus datos.
        let region = CreateRectRgn(3, 4, 20, 30);
        let size = GetRegionData(region, 0, null_mut());
        check("GetRegionData, tamaño", size, 48);
        let mut data = vec![0u32; size as usize / 4];
        GetRegionData(region, size, data.as_mut_ptr().cast());
        check(
            "GetRegionData",
            data.clone(),
            vec![32, 1, 1, 16, 3, 4, 20, 30, 3, 4, 20, 30],
        );
        let other = ExtCreateRegion(null(), size, data.as_ptr().cast());
        check("ExtCreateRegion", EqualRgn(region, other), 1);
        DeleteObject(other);
        let double = [2.0, 0.0, 0.0, 2.0, 1.0, 0.0];
        let other = ExtCreateRegion(&double, size, data.as_ptr().cast());
        let mut area = [0; 4];
        GetRgnBox(other, &mut area);
        check("transformada", area, [7, 8, 41, 60]);
        DeleteObject(other);
        DeleteObject(region);

        // Una máscara de cuatro columnas sí y cuatro no.
        PatBlt(source.context, 0, 0, SIDE, SIDE, 0x42);
        let mask = CreateBitmap(16, 2, 1, 1, [0xF0, 0xF0, 0xF0, 0xF0].as_ptr());
        // Copia donde hay un uno, y deja lo que había donde no.
        const COPY_OR_LEAVE: u32 = 0xAACC_0020;
        let from = source.context;
        MaskBlt(context, 8, 8, 16, 2, from, 0, 0, mask, 0, 0, COPY_OR_LEAVE);
        check("MaskBlt", canvas.drawn(), ([8, 8, 20, 10], 16));
        DeleteObject(mask);
        canvas.clear();
        let corners = [[10, 10], [30, 10], [20, 20]];
        PlgBlt(context, &corners, from, 0, 0, 10, 10, 0, 0, 0);
        let (area, count) = canvas.drawn();
        check("PlgBlt", (area[1], area[3], count), (10, 20, 200));
        check(
            "inclinado",
            (canvas.at(11, 18), canvas.at(36, 18)),
            (WHITE, 0),
        );

        // Una paleta de tres colores.
        let palette: [u8; 16] = [0, 3, 3, 0, 255, 0, 0, 0, 0, 255, 0, 0, 0, 0, 255, 0];
        let palette = CreatePalette(palette.as_ptr());
        let mut entries = [0; 3];
        check(
            "GetPaletteEntries",
            GetPaletteEntries(palette, 0, 3, entries.as_mut_ptr()),
            3,
        );
        check("sus colores", entries, [0xFF, 0xFF00, 0xFF_0000]);
        check(
            "el más parecido",
            GetNearestPaletteIndex(palette, 0x10E010),
            1,
        );
        DeleteObject(palette);
    }
}

unsafe fn letters() {
    let canvas = Canvas::new();
    let context = canvas.context;
    const TRUETYPE_ONLY: u32 = 7;
    let name = wide("Segoe UI");
    let make = |escapement: i32| unsafe {
        CreateFontW(
            -20,
            0,
            escapement,
            escapement,
            400,
            0,
            0,
            0,
            0,
            TRUETYPE_ONLY,
            0,
            0,
            0,
            name.as_ptr(),
        )
    };
    unsafe {
        let font = make(0);
        SelectObject(context, font);
        SetBkMode(context, 1);
        let text: Vec<u16> = "Hola".encode_utf16().collect();
        let (mut size, mut by_glyph) = ([0; 2], [0; 2]);
        GetTextExtentPoint32W(context, text.as_ptr(), 4, &mut size);
        let mut glyphs = [0; 4];
        check(
            "GetGlyphIndicesW",
            GetGlyphIndicesW(context, text.as_ptr(), 4, glyphs.as_mut_ptr(), 1),
            4,
        );
        check(
            "están todas",
            glyphs.iter().all(|&glyph| glyph != 0 && glyph != 0xFFFF),
            true,
        );
        GetTextExtentPointI(context, glyphs.as_ptr(), 4, &mut by_glyph);
        check("miden lo mismo", by_glyph, size);
        let missing = [0xE123];
        GetGlyphIndicesW(context, missing.as_ptr(), 1, glyphs.as_mut_ptr(), 1);
        check("la que falta", glyphs[0], 0xFFFF);

        // La cabecera de la letra lleva un número fijo en el byte 12.
        let head = u32::from_le_bytes(*b"head");
        let mut magic = [0; 4];
        GetFontData(context, head, 12, magic.as_mut_ptr(), 4);
        check("GetFontData", magic, [0x5F, 0x0F, 0x3C, 0xF5]);
        let room = GetOutlineTextMetricsW(context, 0, null_mut());
        let mut metrics = vec![0u32; room as usize / 4 + 1];
        check(
            "GetOutlineTextMetricsW",
            GetOutlineTextMetricsW(context, room, metrics.as_mut_ptr().cast()),
            room,
        );

        const SAME: [i32; 4] = [0x1_0000, 0, 0, 0x1_0000];
        let mut shape = [0; 5];
        let (letter, none) = ('H' as u32, null_mut());
        let bytes = GetGlyphOutlineW(context, letter, 6, &mut shape, 0, none, &SAME);
        // Filas de un byte por píxel, redondeadas a cuatro.
        let row = (shape[0] + 3) & !3;
        check("GetGlyphOutlineW", bytes as i32, row * shape[1]);
        let mut gray = vec![0u8; bytes as usize];
        GetGlyphOutlineW(
            context,
            letter,
            6,
            &mut shape,
            bytes,
            gray.as_mut_ptr(),
            &SAME,
        );
        check("sus grises", gray.iter().max().copied(), Some(64));
        let native = GetGlyphOutlineW(context, letter, 2, &mut shape, 0, none, &SAME);
        check("su contorno", native != u32::MAX && native >= 16, true);

        // Tumbada y de pie ocupan lo mismo, cambiando el ancho por el alto.
        TextOutW(context, 2, 10, text.as_ptr(), 4);
        let (flat, _) = canvas.drawn();
        canvas.clear();
        let upright = make(900);
        SelectObject(context, upright);
        TextOutW(context, 10, 60, text.as_ptr(), 4);
        let (tall, _) = canvas.drawn();
        let (width, height) = (flat[2] - flat[0], flat[3] - flat[1]);
        let turned =
            (tall[3] - tall[1] - width).abs() < 4 && (tall[2] - tall[0] - height).abs() < 4;
        check("de pie", turned, true);
        canvas.clear();

        // El contorno de una letra en un trayecto.
        SelectObject(context, font);
        BeginPath(context);
        TextOutW(context, 2, 10, text.as_ptr(), 4);
        EndPath(context);
        FillPath(context);
        let (path, _) = canvas.drawn();
        let near = path.iter().zip(flat).all(|(a, b)| (a - b).abs() < 3);
        check("letras en un trayecto", near, true);
        SelectObject(context, GetStockObject(13));
        DeleteObject(font);
        DeleteObject(upright);
    }
}

extern "system" fn count_record(_: u64, _: u64, _: *const u32, _: i32, data: *mut u32) -> i32 {
    // SAFETY: es el contador de quien llama.
    unsafe { *data += 1 };
    1
}

/// Un cuadrado rojo sin borde y un texto.
unsafe fn scene(context: u64) {
    unsafe {
        let red = CreateSolidBrush(0xFF);
        let old = SelectObject(context, red);
        let pen = SelectObject(context, GetStockObject(NULL_PEN));
        Rectangle(context, 0, 0, 21, 21);
        SelectObject(context, GetStockObject(BLACK_BRUSH));
        PatBlt(context, 40, 40, 10, 10, 0x42);
        SelectObject(context, old);
        SelectObject(context, pen);
        DeleteObject(red);
    }
}

unsafe fn metafiles() {
    let canvas = Canvas::new();
    let context = canvas.context;
    unsafe {
        let description: Vec<u16> = "mi-os\0prueba\0\0".encode_utf16().collect();
        let recording = CreateEnhMetaFileW(0, null(), null(), description.as_ptr());
        check("CreateEnhMetaFileW", GetObjectType(recording), 12);
        scene(recording);
        let file = CloseEnhMetaFile(recording);
        check("CloseEnhMetaFile", GetObjectType(file), 13);
        let size = GetEnhMetaFileBits(file, 0, null_mut());
        let mut data = vec![0u32; size as usize / 4];
        GetEnhMetaFileBits(file, size, data.as_mut_ptr().cast());
        check(
            "firma",
            (data[0], data[10], data[12]),
            (1, 0x464D_4520, size),
        );
        // Lo dibujado, con los bordes incluidos.
        check("límites", data[2..6].to_vec(), vec![0, 0, 49, 49]);
        let mut text = [0; 20];
        let count = GetEnhMetaFileDescriptionW(file, 20, text.as_mut_ptr());
        check(
            "descripción",
            String::from_utf16_lossy(&text[..5]),
            "mi-os".into(),
        );
        check("su largo", count, 14);

        let mut records = 0;
        let area = [0, 0, 50, 50];
        EnumEnhMetaFile(0, file, count_record, &mut records, &area);
        check("EnumEnhMetaFile", records, data[13]);

        // A su tamaño, y a la mitad.
        check("PlayEnhMetaFile", PlayEnhMetaFile(context, file, &area), 1);
        check(
            "el cuadro",
            (canvas.at(5, 5), canvas.at(30, 30), canvas.at(45, 45)),
            (0xFF_0000, WHITE, 0),
        );
        canvas.clear();
        PlayEnhMetaFile(context, file, &[10, 10, 35, 35]);
        check(
            "a la mitad",
            (canvas.at(12, 12), canvas.at(25, 25), canvas.at(32, 32)),
            (0xFF_0000, WHITE, 0),
        );
        let ([left, top, right, bottom], _) = canvas.drawn();
        check(
            "su sitio",
            (
                left,
                top,
                (34..37).contains(&right),
                (34..37).contains(&bottom),
            ),
            (10, 10, true, true),
        );
        canvas.clear();

        let copy = SetEnhMetaFileBits(size, data.as_ptr().cast());
        check("SetEnhMetaFileBits", GetObjectType(copy), 13);
        check("con basura", SetEnhMetaFileBits(40, [0u8; 40].as_ptr()), 0);
        DeleteEnhMetaFile(copy);

        // Uno antiguo, hecho de este.
        let size = GetWinMetaFileBits(file, 0, null_mut(), 8, 0);
        let mut old = vec![0u8; size as usize];
        check(
            "GetWinMetaFileBits",
            GetWinMetaFileBits(file, size, old.as_mut_ptr(), 8, 0),
            size,
        );
        check("su cabecera", old[..6].to_vec(), vec![1, 0, 9, 0, 0, 3]);
        let again = SetWinMetaFileBits(size, old.as_ptr(), 0, null());
        PlayEnhMetaFile(context, again, &area);
        check(
            "y de vuelta",
            (canvas.at(5, 5), canvas.at(30, 30), canvas.at(45, 45)),
            (0xFF_0000, WHITE, 0),
        );
        canvas.clear();
        DeleteEnhMetaFile(again);
        check(
            "DeleteEnhMetaFile",
            (DeleteEnhMetaFile(file), DeleteEnhMetaFile(file)),
            (1, 0),
        );

        let recording = CreateMetaFileW(null());
        check("CreateMetaFileW", GetObjectType(recording), 4);
        scene(recording);
        let file = CloseMetaFile(recording);
        check("CloseMetaFile", GetObjectType(file), 9);
        check(
            "GetMetaFileBitsEx",
            GetMetaFileBitsEx(file, 0, null_mut()) > 18,
            true,
        );
        PlayMetaFile(context, file);
        check(
            "PlayMetaFile",
            (canvas.at(5, 5), canvas.at(30, 30), canvas.at(45, 45)),
            (0xFF_0000, WHITE, 0),
        );
        check("DeleteMetaFile", DeleteMetaFile(file), 1);
    }
}

pub fn run() {
    // SAFETY: cada una pasa a las funciones lo que piden.
    unsafe {
        transforms();
        paths();
        pieces();
        letters();
        metafiles();
    }
}
