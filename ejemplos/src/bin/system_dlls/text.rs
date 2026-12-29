//! `usp10`: texts in two directions.

use crate::{check, hex};

#[link(name = "usp10", kind = "raw-dylib")]
unsafe extern "system" {
    fn ScriptItemize(
        text: *const u16,
        size: i32,
        room: i32,
        control: *const u32,
        state: *const u16,
        target: *mut Item,
        count: *mut i32,
    ) -> i32;
    fn ScriptShape(
        context: u64,
        cache: *mut u64,
        text: *const u16,
        size: i32,
        room: i32,
        analysis: *const [u16; 2],
        glyphs: *mut u16,
        clusters: *mut u16,
        attributes: *mut u16,
        count: *mut i32,
    ) -> i32;
    fn ScriptPlace(
        context: u64,
        cache: *mut u64,
        glyphs: *const u16,
        count: i32,
        attributes: *const u16,
        analysis: *const [u16; 2],
        widths: *mut i32,
        offsets: *mut [i32; 2],
        whole: *mut [i32; 3],
    ) -> i32;
    fn ScriptFreeCache(cache: *mut u64) -> i32;
    fn ScriptIsComplex(text: *const u16, size: i32, flags: u32) -> i32;
    fn ScriptLayout(count: i32, levels: *const u8, seen: *mut i32, places: *mut i32) -> i32;
    fn ScriptBreak(text: *const u16, size: i32, analysis: *const [u16; 2], target: *mut u8) -> i32;
    fn ScriptStringAnalyse(
        context: u64,
        text: *const u16,
        size: i32,
        room: i32,
        charset: i32,
        flags: u32,
        width: i32,
        control: u64,
        state: u64,
        widths: u64,
        tabs: u64,
        classes: u64,
        target: *mut u64,
    ) -> i32;
    fn ScriptString_pSize(line: u64) -> *const [i32; 2];
    fn ScriptStringCPtoX(line: u64, unit: i32, is_after: i32, target: *mut i32) -> i32;
    fn ScriptStringXtoCP(line: u64, x: i32, unit: *mut i32, is_after: *mut i32) -> i32;
    fn ScriptStringGetOrder(line: u64, target: *mut u32) -> i32;
    fn ScriptStringOut(
        line: u64,
        x: i32,
        y: i32,
        options: u32,
        rect: u64,
        from: i32,
        to: i32,
        is_disabled: i32,
    ) -> i32;
    fn ScriptStringFree(line: *mut u64) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateBitmap(width: i32, height: i32, planes: u32, bits: u32, data: u64) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn DeleteObject(object: u64) -> i32;
    fn GetPixel(context: u64, x: i32, y: i32) -> u32;
    fn PatBlt(context: u64, x: i32, y: i32, width: i32, height: i32, how: u32) -> i32;
    fn GetTextExtentPoint32W(
        context: u64,
        text: *const u16,
        size: i32,
        target: *mut [i32; 2],
    ) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Item {
    start: i32,
    analysis: [u16; 2],
}

pub unsafe fn run() {
    unsafe {
        let text: Vec<u16> = "hola שלום 12".encode_utf16().collect();
        let size = text.len() as i32;
        let (mut items, mut count) = ([Item::default(); 16], 0);
        let status = ScriptItemize(
            text.as_ptr(),
            size,
            16,
            &0,
            &0,
            items.as_mut_ptr(),
            &mut count,
        );
        check("partido", status, 0);
        let hebrew = items[..count as usize].iter().find(|item| item.start == 5);
        let is_backward = |item: &Item| item.analysis[0] & 0x400 != 0;
        check("el hebreo, al revés", hebrew.is_some_and(is_backward), true);
        check("el resto, no", is_backward(&items[0]), false);
        check("dónde acaba", items[count as usize].start, size);
        check("hace falta", ScriptIsComplex(text.as_ptr(), size, 1), 0);
        check("no hace falta", ScriptIsComplex(text.as_ptr(), 4, 1), 1);

        let mut seen = [0; 4];
        ScriptLayout(
            4,
            [0, 1, 2, 1].as_ptr(),
            seen.as_mut_ptr(),
            std::ptr::null_mut(),
        );
        check("orden de los trozos", seen, [0, 3, 2, 1]);
        let mut breaks = [0; 12];
        ScriptBreak(text.as_ptr(), size, &items[0].analysis, breaks.as_mut_ptr());
        check(
            "dónde se parte",
            (breaks[4] & 2, breaks[5] & 1, breaks[6] & 1),
            (2, 1, 0),
        );

        shape(&text[..4], &items[0].analysis);
        line(&text);
    }
}

unsafe fn shape(text: &[u16], analysis: &[u16; 2]) {
    const PENDING: u32 = 0x8000_000A;
    unsafe {
        let context = CreateCompatibleDC(0);
        let (mut glyphs, mut clusters, mut attributes) = ([0; 8], [0; 8], [0; 8]);
        let (mut cache, mut count) = (0, 0);
        let mut shape = |context| {
            ScriptShape(
                context,
                &mut cache,
                text.as_ptr(),
                text.len() as i32,
                8,
                analysis,
                glyphs.as_mut_ptr(),
                clusters.as_mut_ptr(),
                attributes.as_mut_ptr(),
                &mut count,
            )
        };
        check("sin dónde dibujar", hex(shape(0) as u32), hex(PENDING));
        check("letras", shape(context), 0);
        check("cuántas", (count, clusters[3]), (4, 3));
        let (mut widths, mut offsets, mut whole) = ([0; 8], [[0; 2]; 8], [0; 3]);
        let status = ScriptPlace(
            context,
            &mut cache,
            glyphs.as_ptr(),
            count,
            attributes.as_ptr(),
            analysis,
            widths.as_mut_ptr(),
            offsets.as_mut_ptr(),
            &mut whole,
        );
        let mut extent = [0; 2];
        GetTextExtentPoint32W(context, text.as_ptr(), 4, &mut extent);
        let total: i32 = whole.iter().sum();
        check("su ancho", (status, total), (0, extent[0]));
        ScriptFreeCache(&mut cache);
        DeleteDC(context);
    }
}

unsafe fn line(text: &[u16]) {
    const WHITENESS: u32 = 0x00FF_0062;
    unsafe {
        let context = CreateCompatibleDC(0);
        let bitmap = CreateBitmap(300, 40, 1, 32, 0);
        let old = SelectObject(context, bitmap);
        PatBlt(context, 0, 0, 300, 40, WHITENESS);
        let mut line = 0;
        let size = text.len() as i32;
        let (data, room) = (text.as_ptr(), size * 2 + 16);
        // `SSA_GLYPHS | SSA_FALLBACK`.
        let status = ScriptStringAnalyse(
            context, data, size, room, -1, 0xA0, 0, 0, 0, 0, 0, 0, &mut line,
        );
        check("una línea", (status, line != 0), (0, true));
        if line == 0 {
            return;
        }
        let [width, height] = *ScriptString_pSize(line);
        check("ocupa", width > 0 && height > 0, true);
        let mut order = [0; 12];
        ScriptStringGetOrder(line, order.as_mut_ptr());
        check("hebreo visto al revés", order[5] > order[8], true);
        let round = |unit| {
            let (mut start, mut end) = (0, 0);
            ScriptStringCPtoX(line, unit, 0, &mut start);
            ScriptStringCPtoX(line, unit, 1, &mut end);
            let (mut found, mut is_after) = (0, 0);
            ScriptStringXtoCP(line, (start + end) / 2, &mut found, &mut is_after);
            found
        };
        check(
            "de la letra al sitio y vuelta",
            [1, 6, 8].map(round),
            [1, 6, 8],
        );
        ScriptStringOut(line, 0, 0, 0, 0, 0, 0, 0);
        let is_painted =
            (0..height).any(|y| (0..width).any(|x| GetPixel(context, x, y) & 0xFF < 128));
        check("dibujada", is_painted, true);
        check("soltada", (ScriptStringFree(&mut line), line), (0, 0));
        SelectObject(context, old);
        DeleteObject(bitmap);
        DeleteDC(context);
    }
}
