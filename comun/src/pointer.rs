//! The shapes of the pointers of the system: the kernel shows them and `user32` draws them in the
//! windows.

use crate::window::cursor;

/// How many points a shape has on each side.
pub const SIDE: i32 = 16;

/// Pointer shapes: `#` is the border, `.` the fill. The first line has the column and row of the
/// hot spot.
#[rustfmt::skip]
static SHAPES: [((i32, i32), [&str; SIDE as usize]); cursor::LAST as usize] = [
    ((0, 0), [
        "#", "##", "#.#", "#..#", "#...#", "#....#", "#.....#", "#......#", "#.......#",
        "#........#", "#.....#####", "#..#..#", "#.# #..#", "##  #..#", "#    #..#", "     ###",
    ]),
    ((4, 8), [
        "#### ####", "#...#...#", "####.####", "   #.#", "   #.#", "   #.#", "   #.#", "   #.#",
        "   #.#", "   #.#", "   #.#", "   #.#", "   #.#", "####.####", "#...#...#", "#### ####",
    ]),
    ((6, 8), [
        "#############", "#...........#", "#############", " #.........#", " #.#.#.#.#.#", "  #.#.#.#.#",
        "   #.#.#.#", "    #.#.#", "    #...#", "   #..#..#", "  #...#...#", " #...#.#...#",
        " #..#.#.#..#", "#############", "#...........#", "#############",
    ]),
    ((7, 7), [
        "      ###", "      #.#", "      #.#", "      #.#", "      #.#", "      #.#", "#######.#######",
        "#.............#", "#######.#######", "      #.#", "      #.#", "      #.#", "      #.#",
        "      #.#", "      ###", "",
    ]),
    ((5, 0), [
        "     ##", "    #..#", "    #..#", "    #..#", "    #..###", "    #..#..###", "    #..#..#..#",
        " ## #..#..#..#", "#..##........#", "#...#........#", " #...........#", "  #..........#",
        "  #.........#", "   #........#", "    #......#", "    ########",
    ]),
    ((7, 7), [
        "       #", "      #.#", "     #...#", "    #.....#", "   ####.####", "      #.#", "      #.#",
        "      #.#", "      #.#", "      #.#", "   ####.####", "    #.....#", "     #...#", "      #.#",
        "       #", "",
    ]),
    ((7, 7), [
        "", "", "", "    #     #", "   ##     ##", "  #.#     #.#", " #..#######..#", "#.............#",
        " #..#######..#", "  #.#     #.#", "   ##     ##", "    #     #", "", "", "", "",
    ]),
    ((7, 7), [
        "########", "#.....#", "#....#", "#.....#", "#......#", "#.#.....#", "## #.....#", "#   #.....#   #",
        "     #.....# ##", "      #.....#.#", "       #......#", "        #.....#", "         #....#",
        "        #.....#", "       ########", "",
    ]),
    ((7, 7), [
        "       ########", "        #.....#", "         #....#", "        #.....#", "       #......#",
        "      #.....#.#", "     #.....# ##", "#   #.....#   #", "## #.....#", "#.#.....#", "#......#",
        "#.....#", "#....#", "#.....#", "########", "",
    ]),
    ((7, 7), [
        "       #", "      #.#", "     #...#", "    #######", "   #  #.#  #", "  ##  #.#  ##", " #.####.####.#",
        "#.............#", " #.####.####.#", "  ##  #.#  ##", "   #  #.#  #", "    #######", "     #...#",
        "      #.#", "       #", "",
    ]),
    ((7, 7), [
        "    #######", "  ##.......##", " #....###....#", " #..##   #...#", "#..#    #.....#", "#..#   #...#..#",
        "#.#   #...# #.#", "#.#  #...#  #.#", "#.# #...#   #.#", "#..#...#   #..#", "#.....#    #..#",
        " #...#   ##..#", " #....###....#", "  ##.......##", "    #######", "",
    ]),
];

/// The hot spot and the lines of one of the shapes in `cursor`.
pub fn shape(shape: u32) -> Option<&'static ((i32, i32), [&'static str; SIDE as usize])> {
    SHAPES.get((shape as usize).wrapping_sub(1))
}

/// What there is at a point of a shape that has been enlarged. Each of its points is a square of
/// `size` pixels, and the corners of the squares are cut where two of the same meet diagonally: that
/// way the slanted lines have no steps.
pub fn enlarged(rows: &[&str], (x, y): (i32, i32), size: i32) -> u8 {
    let dot = |column: i32, row: i32| -> u8 {
        let line = usize::try_from(row).ok().and_then(|row| rows.get(row));
        let dot = line.and_then(|line| line.as_bytes().get(usize::try_from(column).ok()?));
        dot.copied().unwrap_or(b' ')
    };
    let (column, row) = (x / size, y / size);
    let own = dot(column, row);
    // How far it is from the nearest corner, and which one it is.
    let from_side = |at: i32| match 2 * at + 1 < size {
        true => (at, -1),
        false => (size - 1 - at, 1),
    };
    let ((across, side), (down, end)) = (from_side(x % size), from_side(y % size));
    if 2 * (across + down + 1) > size {
        return own;
    }
    let (beside, above) = (dot(column + side, row), dot(column, row + end));
    let (other_side, other_end) = (dot(column - side, row), dot(column, row - end));
    match beside == above && beside != other_side && above != other_end {
        true => beside,
        false => own,
    }
}
