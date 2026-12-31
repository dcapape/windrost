//! The blocks into which Unicode groups the characters.

use ordenes::language::is_english;

/// Where each one starts and ends, and its name in Spanish and in English.
const BLOCKS: &[(u32, u32, &str, &str)] = &[
    (0x20, 0x7F, "Latín básico", "Basic Latin"),
    (0x80, 0xFF, "Latín 1", "Latin-1 Supplement"),
    (0x100, 0x17F, "Latín extendido A", "Latin Extended-A"),
    (0x180, 0x24F, "Latín extendido B", "Latin Extended-B"),
    (0x250, 0x2AF, "Alfabeto fonético", "IPA Extensions"),
    (0x2B0, 0x2FF, "Modificadores", "Spacing Modifier Letters"),
    (
        0x300,
        0x36F,
        "Signos que se combinan",
        "Combining Diacritical Marks",
    ),
    (0x370, 0x3FF, "Griego y copto", "Greek and Coptic"),
    (0x400, 0x4FF, "Cirílico", "Cyrillic"),
    (0x500, 0x52F, "Cirílico, suplemento", "Cyrillic Supplement"),
    (0x530, 0x58F, "Armenio", "Armenian"),
    (0x590, 0x5FF, "Hebreo", "Hebrew"),
    (0x600, 0x6FF, "Árabe", "Arabic"),
    (0x700, 0x74F, "Siríaco", "Syriac"),
    (0x900, 0x97F, "Devanagari", "Devanagari"),
    (0x980, 0x9FF, "Bengalí", "Bengali"),
    (0xB80, 0xBFF, "Tamil", "Tamil"),
    (0xE00, 0xE7F, "Tailandés", "Thai"),
    (0x10A0, 0x10FF, "Georgiano", "Georgian"),
    (0x1100, 0x11FF, "Jamo coreanos", "Hangul Jamo"),
    (0x13A0, 0x13FF, "Cheroqui", "Cherokee"),
    (0x16A0, 0x16FF, "Runas", "Runic"),
    (
        0x1AB0,
        0x1AFF,
        "Signos que se combinan, ampliación",
        "Combining Diacritical Marks Extended",
    ),
    (
        0x1C80,
        0x1C8F,
        "Cirílico extendido C",
        "Cyrillic Extended-C",
    ),
    (
        0x1D00,
        0x1D7F,
        "Fonética, extensiones",
        "Phonetic Extensions",
    ),
    (
        0x1D80,
        0x1DBF,
        "Fonética, suplemento",
        "Phonetic Extensions Supplement",
    ),
    (
        0x1DC0,
        0x1DFF,
        "Signos que se combinan, suplemento",
        "Combining Diacritical Marks Supplement",
    ),
    (
        0x1E00,
        0x1EFF,
        "Latín extendido adicional",
        "Latin Extended Additional",
    ),
    (0x1F00, 0x1FFF, "Griego extendido", "Greek Extended"),
    (0x2000, 0x206F, "Puntuación general", "General Punctuation"),
    (
        0x2070,
        0x209F,
        "Superíndices y subíndices",
        "Superscripts and Subscripts",
    ),
    (0x20A0, 0x20CF, "Monedas", "Currency Symbols"),
    (
        0x20D0,
        0x20FF,
        "Signos que se combinan con símbolos",
        "Combining Marks for Symbols",
    ),
    (0x2100, 0x214F, "Símbolos con letras", "Letterlike Symbols"),
    (0x2150, 0x218F, "Formas de números", "Number Forms"),
    (0x2190, 0x21FF, "Flechas", "Arrows"),
    (
        0x2200,
        0x22FF,
        "Operadores matemáticos",
        "Mathematical Operators",
    ),
    (
        0x2300,
        0x23FF,
        "Símbolos técnicos",
        "Miscellaneous Technical",
    ),
    (
        0x2400,
        0x243F,
        "Imágenes de los controles",
        "Control Pictures",
    ),
    (
        0x2440,
        0x245F,
        "Reconocimiento óptico",
        "Optical Character Recognition",
    ),
    (
        0x2460,
        0x24FF,
        "Letras y números en círculos",
        "Enclosed Alphanumerics",
    ),
    (0x2500, 0x257F, "Líneas de cuadros", "Box Drawing"),
    (0x2580, 0x259F, "Bloques", "Block Elements"),
    (0x25A0, 0x25FF, "Formas geométricas", "Geometric Shapes"),
    (0x2600, 0x26FF, "Símbolos varios", "Miscellaneous Symbols"),
    (0x2700, 0x27BF, "Dingbats", "Dingbats"),
    (
        0x27C0,
        0x27EF,
        "Símbolos matemáticos A",
        "Miscellaneous Mathematical Symbols-A",
    ),
    (0x27F0, 0x27FF, "Flechas A", "Supplemental Arrows-A"),
    (0x2800, 0x28FF, "Braille", "Braille Patterns"),
    (0x2900, 0x297F, "Flechas B", "Supplemental Arrows-B"),
    (
        0x2980,
        0x29FF,
        "Símbolos matemáticos B",
        "Miscellaneous Mathematical Symbols-B",
    ),
    (
        0x2A00,
        0x2AFF,
        "Operadores matemáticos, suplemento",
        "Supplemental Mathematical Operators",
    ),
    (
        0x2B00,
        0x2BFF,
        "Símbolos y flechas",
        "Miscellaneous Symbols and Arrows",
    ),
    (0x2C60, 0x2C7F, "Latín extendido C", "Latin Extended-C"),
    (
        0x2DE0,
        0x2DFF,
        "Cirílico extendido A",
        "Cyrillic Extended-A",
    ),
    (
        0x2E00,
        0x2E7F,
        "Puntuación, suplemento",
        "Supplemental Punctuation",
    ),
    (
        0x3000,
        0x303F,
        "Puntuación china, japonesa y coreana",
        "CJK Symbols and Punctuation",
    ),
    (0x3040, 0x309F, "Hiragana", "Hiragana"),
    (0x30A0, 0x30FF, "Katakana", "Katakana"),
    (
        0x4DC0,
        0x4DFF,
        "Hexagramas del Yijing",
        "Yijing Hexagram Symbols",
    ),
    (0x4E00, 0x9FFF, "Ideogramas", "CJK Unified Ideographs"),
    (
        0xA640,
        0xA69F,
        "Cirílico extendido B",
        "Cyrillic Extended-B",
    ),
    (
        0xA700,
        0xA71F,
        "Modificadores de tono",
        "Modifier Tone Letters",
    ),
    (0xA720, 0xA7FF, "Latín extendido D", "Latin Extended-D"),
    (0xAB30, 0xAB6F, "Latín extendido E", "Latin Extended-E"),
    (0xAC00, 0xD7AF, "Sílabas coreanas", "Hangul Syllables"),
    (0xE000, 0xF8FF, "Uso privado", "Private Use Area"),
    (
        0xFB00,
        0xFB4F,
        "Formas de letras",
        "Alphabetic Presentation Forms",
    ),
    (
        0xFB50,
        0xFDFF,
        "Formas árabes A",
        "Arabic Presentation Forms-A",
    ),
    (
        0xFE00,
        0xFE0F,
        "Selectores de variante",
        "Variation Selectors",
    ),
    (
        0xFE20,
        0xFE2F,
        "Medios signos que se combinan",
        "Combining Half Marks",
    ),
    (
        0xFE70,
        0xFEFF,
        "Formas árabes B",
        "Arabic Presentation Forms-B",
    ),
    (
        0xFF00,
        0xFFEF,
        "Formas de ancho normal y medio",
        "Halfwidth and Fullwidth Forms",
    ),
    (0xFFF0, 0xFFFF, "Especiales", "Specials"),
    (0x10100, 0x1013F, "Números del Egeo", "Aegean Numbers"),
    (
        0x10140,
        0x1018F,
        "Números griegos antiguos",
        "Ancient Greek Numbers",
    ),
    (0x10190, 0x101CF, "Símbolos antiguos", "Ancient Symbols"),
    (0x101D0, 0x101FF, "Disco de Festo", "Phaistos Disc"),
    (0x10780, 0x107BF, "Latín extendido F", "Latin Extended-F"),
    (
        0x1D300,
        0x1D35F,
        "Símbolos del Tai Xuan Jing",
        "Tai Xuan Jing Symbols",
    ),
    (
        0x1D360,
        0x1D37F,
        "Varillas de contar",
        "Counting Rod Numerals",
    ),
    (
        0x1D400,
        0x1D7FF,
        "Letras matemáticas",
        "Mathematical Alphanumeric Symbols",
    ),
    (0x1DF00, 0x1DFFF, "Latín extendido G", "Latin Extended-G"),
    (0x1F000, 0x1F02F, "Fichas de mahjong", "Mahjong Tiles"),
    (0x1F030, 0x1F09F, "Fichas de dominó", "Domino Tiles"),
    (0x1F0A0, 0x1F0FF, "Cartas", "Playing Cards"),
    (
        0x1F100,
        0x1F1FF,
        "Letras y números en cuadros",
        "Enclosed Alphanumeric Supplement",
    ),
    (
        0x1F300,
        0x1F5FF,
        "Símbolos y dibujos",
        "Miscellaneous Symbols and Pictographs",
    ),
    (0x1F600, 0x1F64F, "Caras", "Emoticons"),
    (0x1F650, 0x1F67F, "Adornos", "Ornamental Dingbats"),
    (
        0x1F680,
        0x1F6FF,
        "Transportes y mapas",
        "Transport and Map Symbols",
    ),
    (
        0x1F700,
        0x1F77F,
        "Símbolos de la alquimia",
        "Alchemical Symbols",
    ),
    (
        0x1F780,
        0x1F7FF,
        "Formas geométricas, ampliación",
        "Geometric Shapes Extended",
    ),
    (0x1F800, 0x1F8FF, "Flechas C", "Supplemental Arrows-C"),
    (
        0x1F900,
        0x1F9FF,
        "Símbolos y dibujos, suplemento",
        "Supplemental Symbols and Pictographs",
    ),
    (0x1FA00, 0x1FA6F, "Piezas de ajedrez", "Chess Symbols"),
    (
        0x1FA70,
        0x1FAFF,
        "Símbolos y dibujos A",
        "Symbols and Pictographs Extended-A",
    ),
    (
        0x1FB00,
        0x1FBFF,
        "Símbolos de ordenadores antiguos",
        "Symbols for Legacy Computing",
    ),
];

/// The place of its block. `None` for those that are not in the list.
pub fn of(code: u32) -> Option<usize> {
    let after = BLOCKS.partition_point(|block| block.0 <= code);
    let at = after.checked_sub(1)?;
    (code <= BLOCKS[at].1).then_some(at)
}

pub fn name(block: Option<usize>) -> &'static str {
    match (block.map(|at| &BLOCKS[at]), is_english()) {
        (Some(block), false) => block.2,
        (Some(block), true) => block.3,
        (None, false) => "Otros bloques",
        (None, true) => "Other blocks",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_order_and_apart() {
        assert!(BLOCKS.windows(2).all(|two| two[0].1 < two[1].0));
        assert_eq!(name(of(0xF1)), "Latín 1");
        assert_eq!(of(0x860), None);
    }
}
