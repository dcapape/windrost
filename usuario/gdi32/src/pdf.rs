//! Writes a PDF document page by page, each one an image. What is described is that of the
//! specification, ISO 32000-1.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::null;
use miniz_oxide::deflate::compress_to_vec_zlib;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const u8,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
}

/// The first three objects, which are written at the end.
const CATALOG: usize = 1;
const PAGES: usize = 2;
const INFORMATION: usize = 3;

pub struct Document {
    file: u64,
    path: Vec<u16>,
    written: u64,
    /// Where each object starts, from number one.
    starts: Vec<u64>,
    pages: Vec<usize>,
    failed: bool,
}

/// What a page measures, in tenths of a millimeter and in pixels.
#[derive(Clone, Copy)]
pub struct Size {
    pub paper: (i32, i32),
    pub width: usize,
    pub height: usize,
}

impl Document {
    /// `path` ends in a null.
    pub fn create(path: Vec<u16>) -> Option<Self> {
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const CREATE_ALWAYS: u32 = 2;
        const INVALID: u64 = u64::MAX;
        // SAFETY: the path ends in a null.
        let file =
            unsafe { CreateFileW(path.as_ptr(), GENERIC_WRITE, 1, null(), CREATE_ALWAYS, 0, 0) };
        if file == INVALID {
            return None;
        }
        let mut document = Self {
            file,
            path,
            written: 0,
            starts: alloc::vec![0; INFORMATION],
            pages: Vec::new(),
            failed: false,
        };
        // The second line says that it is not a text file.
        document.write(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
        Some(document)
    }

    fn write(&mut self, mut data: &[u8]) {
        const MOST: usize = 1 << 20;
        while !data.is_empty() && !self.failed {
            let mut done = 0;
            let size = data.len().min(MOST) as u32;
            // SAFETY: the data lives during the call.
            let ok = unsafe { WriteFile(self.file, data.as_ptr(), size, &mut done, 0) };
            self.failed |= ok == 0 || done == 0;
            self.written += done as u64;
            data = &data[done as usize..];
        }
    }

    fn object(&mut self, number: usize, content: &[u8]) {
        self.starts[number - 1] = self.written;
        self.write(format!("{number} 0 obj\n").as_bytes());
        self.write(content);
        self.write(b"\nendobj\n");
    }

    fn next(&mut self) -> usize {
        self.starts.push(0);
        self.starts.len()
    }

    /// Adds a page. The pixels are `0x..RRGGBB`, from top to bottom.
    pub fn add_page(&mut self, size: Size, pixels: &[u32], gray: bool) -> bool {
        const FAST: u8 = 2;
        let Size { width, height, .. } = size;
        let channels = if gray { 1 } else { 3 };
        let stride = width * channels;
        // Each row says what it changes from the one above: in a page they are almost all equal.
        const ABOVE: u8 = 2;
        let mut rows = Vec::with_capacity((stride + 1) * height);
        let mut before = alloc::vec![0u8; stride];
        let mut row = Vec::with_capacity(stride);
        for line in pixels.chunks_exact(width).take(height) {
            row.clear();
            for &pixel in line {
                let [blue, green, red, _] = pixel.to_le_bytes();
                match gray {
                    true => {
                        let light = red as u32 * 299 + green as u32 * 587 + blue as u32 * 114;
                        row.push((light / 1000) as u8);
                    }
                    false => row.extend([red, green, blue]),
                }
            }
            rows.push(ABOVE);
            rows.extend(
                row.iter()
                    .zip(&before)
                    .map(|(new, old)| new.wrapping_sub(*old)),
            );
            core::mem::swap(&mut row, &mut before);
        }
        let data = compress_to_vec_zlib(&rows, FAST);
        drop(rows);
        let (image, content, page) = (self.next(), self.next(), self.next());
        let space = if gray { "/DeviceGray" } else { "/DeviceRGB" };
        let head = format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} \
             /ColorSpace {space} /BitsPerComponent 8 /Filter /FlateDecode \
             /DecodeParms << /Predictor 15 /Colors {channels} /Columns {width} >> \
             /Length {} >>\nstream\n",
            data.len()
        );
        self.object(image, &[head.as_bytes(), &data, b"\nendstream"].concat());
        let (wide, high) = (points(size.paper.0), points(size.paper.1));
        let draw = format!("q {wide} 0 0 {high} 0 0 cm /Im Do Q");
        let draw = format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len());
        self.object(content, draw.as_bytes());
        let text = format!(
            "<< /Type /Page /Parent {PAGES} 0 R /MediaBox [0 0 {wide} {high}] \
             /Resources << /XObject << /Im {image} 0 R >> >> /Contents {content} 0 R >>"
        );
        self.object(page, text.as_bytes());
        self.pages.push(page);
        !self.failed
    }

    /// Writes what is missing and closes the file.
    pub fn finish(mut self, title: &[u16]) -> bool {
        let kids: String = self
            .pages
            .iter()
            .map(|page| format!("{page} 0 R "))
            .collect();
        let count = self.pages.len();
        self.object(
            CATALOG,
            format!("<< /Type /Catalog /Pages {PAGES} 0 R >>").as_bytes(),
        );
        let pages = format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>");
        self.object(PAGES, pages.as_bytes());
        // In UTF-16, starting with its mark.
        let title: String = title.iter().map(|unit| format!("{unit:04X}")).collect();
        let information = format!("<< /Title <FEFF{title}> /Producer (windrost) >>");
        self.object(INFORMATION, information.as_bytes());
        let table = self.written;
        let size = self.starts.len() + 1;
        let mut end = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for start in &self.starts {
            end += &format!("{start:010} 00000 n \n");
        }
        end += &format!(
            "trailer\n<< /Size {size} /Root {CATALOG} 0 R /Info {INFORMATION} 0 R >>\n\
             startxref\n{table}\n%%EOF\n"
        );
        self.write(end.as_bytes());
        let failed = self.failed;
        self.close();
        if failed {
            self.delete();
        }
        !failed
    }

    fn close(&mut self) {
        // SAFETY: it is our own handle, and it is not used again.
        unsafe { CloseHandle(core::mem::take(&mut self.file)) };
    }

    fn delete(&self) {
        // SAFETY: the path ends in a null.
        unsafe { DeleteFileW(self.path.as_ptr()) };
    }
}

impl Drop for Document {
    /// One that was not finished is of no use.
    fn drop(&mut self) {
        if self.file != 0 {
            self.close();
            self.delete();
        }
    }
}

/// From tenths of a millimeter to points, which here are 72 per inch.
fn points(tenths: i32) -> String {
    let hundredths = (tenths as i64 * 7200 + 127) / 254;
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}
