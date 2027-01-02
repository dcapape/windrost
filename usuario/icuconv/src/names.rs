//! The encodings and all their names.

use crate::convert;

pub struct Encoding {
    pub page: u32,
    /// The first one is the one it gives, and they all end in a null.
    names: &'static [&'static str],
}

impl Encoding {
    pub fn name(&self) -> *const u8 {
        self.names[0].as_ptr()
    }
}

macro_rules! encodings {
    ($($page:literal: $($name:literal)*;)*) => {
        static ENCODINGS: &[Encoding] = &[
            $(Encoding { page: $page, names: &[$(concat!($name, "\0")),*] },)*
        ];
    };
}

encodings! {
    65001: "UTF-8" "ibm-1208" "cp1208" "unicode-1-1-utf-8";
    20127: "US-ASCII" "ASCII" "ANSI_X3.4-1968" "ISO646-US" "646" "cp367" "us";
    28591: "ISO-8859-1" "ibm-819" "cp819" "latin1" "l1" "8859_1" "IBM819";
    28592: "ISO-8859-2" "ibm-912" "latin2" "l2" "8859_2";
    28593: "ISO-8859-3" "ibm-913" "latin3" "l3" "8859_3";
    28594: "ISO-8859-4" "ibm-914" "latin4" "l4" "8859_4";
    28595: "ISO-8859-5" "ibm-915" "cyrillic" "8859_5";
    28596: "ISO-8859-6" "ibm-1089" "arabic" "ECMA-114" "ASMO-708" "8859_6";
    28597: "ISO-8859-7" "ibm-813" "greek" "greek8" "ELOT_928" "ECMA-118" "8859_7";
    28598: "ISO-8859-8" "ibm-916" "hebrew" "hebrew8" "ISO-8859-8-I" "ISO-8859-8-E" "8859_8";
    28599: "ISO-8859-9" "ibm-920" "latin5" "l5" "ECMA-128" "8859_9";
    28600: "ISO-8859-10" "latin6" "l6";
    28603: "ISO-8859-13" "ibm-921" "8859_13";
    28605: "ISO-8859-15" "ibm-923" "latin9" "latin0" "8859_15";
    1250: "windows-1250" "ibm-5346" "cp1250";
    1251: "windows-1251" "ibm-5347" "cp1251" "ANSI1251";
    1252: "windows-1252" "ibm-5348" "cp1252";
    1253: "windows-1253" "ibm-5349" "cp1253";
    1254: "windows-1254" "ibm-5350" "cp1254";
    1255: "windows-1255" "ibm-9447" "cp1255";
    1256: "windows-1256" "ibm-9448" "cp1256";
    1257: "windows-1257" "ibm-9449" "cp1257";
    1258: "windows-1258" "ibm-5354" "cp1258";
    874: "TIS-620" "windows-874" "ISO-8859-11" "cp874" "ibm-1162";
    437: "IBM437" "cp437" "ibm-437" "437";
    737: "IBM737" "cp737" "ibm-737";
    775: "IBM775" "cp775" "ibm-775";
    850: "IBM850" "cp850" "ibm-850" "850";
    852: "IBM852" "cp852" "ibm-852" "852";
    855: "IBM855" "cp855" "ibm-855" "855";
    857: "IBM857" "cp857" "ibm-857" "857";
    858: "IBM00858" "cp858" "ibm-858" "CCSID00858" "CP00858" "PC-Multilingual-850+euro";
    860: "IBM860" "cp860" "ibm-860" "860";
    861: "IBM861" "cp861" "ibm-861" "861" "cp-is";
    862: "IBM862" "cp862" "ibm-862" "862" "DOS-862";
    863: "IBM863" "cp863" "ibm-863" "863";
    864: "IBM864" "cp864" "ibm-864";
    865: "IBM865" "cp865" "ibm-865" "865";
    866: "IBM866" "cp866" "ibm-866" "866";
    869: "IBM869" "cp869" "ibm-869" "869" "cp-gr";
    20866: "KOI8-R" "koi8" "ibm-878" "cp878" "csKOI8R";
    21866: "KOI8-U" "ibm-1168";
    10000: "macintosh" "mac" "x-mac-roman" "macRoman";
    932: "Shift_JIS" "sjis" "windows-31j" "MS_Kanji" "cp932" "ibm-943" "x-sjis" "windows-932" "csShiftJIS";
    51932: "EUC-JP" "eucjis" "X-EUC-JP" "ujis";
    936: "GBK" "GB2312" "windows-936" "cp936" "ibm-1386" "MS936" "chinese" "EUC-CN" "gb_2312-80";
    54936: "GB18030" "ibm-1392" "gb18030-2022";
    949: "EUC-KR" "windows-949" "cp949" "KS_C_5601-1987" "KSC_5601" "korean" "ibm-1363" "ibm-970" "csEUCKR";
    950: "Big5" "windows-950" "cp950" "x-big5" "csBig5" "ibm-1373";
}

pub unsafe fn text<'a>(start: *const u8) -> &'a [u8] {
    unsafe { core::ffi::CStr::from_ptr(start.cast()).to_bytes() }
}

/// Only the letters and the figures count, without leading zeros: `ISO_8859-01` is `iso88591`.
fn letters(name: &[u8]) -> impl Iterator<Item = u8> {
    let mut is_after_figure = false;
    let mut left = name.iter().copied().peekable();
    core::iter::from_fn(move || {
        loop {
            let letter = left.next()?;
            if !letter.is_ascii_alphanumeric() {
                is_after_figure = false;
                continue;
            }
            let goes_on = left.peek().is_some_and(u8::is_ascii_digit);
            if letter == b'0' && !is_after_figure && goes_on {
                continue;
            }
            is_after_figure = letter.is_ascii_digit();
            return Some(letter.to_ascii_lowercase());
        }
    })
}

pub fn find(name: &[u8]) -> Option<&'static Encoding> {
    // What goes after a comma are options, such as how it ends the lines.
    let name = name.split(|&c| c == b',').next()?;
    ENCODINGS.iter().find(|one| {
        let mut names = one.names.iter();
        names.any(|own| letters(&own.as_bytes()[..own.len() - 1]).eq(letters(name)))
    })
}

/// Those that this system can convert.
pub fn available() -> impl Iterator<Item = &'static Encoding> {
    ENCODINGS
        .iter()
        .filter(|one| convert::longest(one.page).is_some())
}
