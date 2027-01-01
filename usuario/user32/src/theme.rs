//! The colors of the controls, in light and in dark and with the chosen accent. `comctl32` includes
//! this file too: each of the two says what is chosen in its `crate::palette`.

// Each of the two libraries uses its own.
#![allow(dead_code)]

/// What is chosen. The colors have blue in the high bits, as in the rest.
#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub accent: u32,
    pub is_dark: bool,
}

/// The accent of whoever has not chosen any, which is that of Windows.
pub const USUAL_ACCENT: u32 = 0xD7_7800;

/// Every color, with what it is worth in light and in dark.
macro_rules! colors {
    ($($(#[$note:meta])* $name:ident: $light:literal, $dark:literal;)*) => { $(
        $(#[$note])*
        pub fn $name() -> u32 {
            if crate::palette().is_dark { $dark } else { $light }
        }
    )* };
}

colors! {
    window: 0xFF_FFFF, 0x20_2020;
    face: 0xF0_F0F0, 0x2B_2B2B;
    text: 0x00_0000, 0xF0_F0F0;
    text_disabled: 0x6D_6D6D, 0x9A_9A9A;
    text_faint: 0xA0_A0A0, 0x78_7878;
    /// Selected without the keyboard, and under the mouse.
    selected_away: 0xD9_D9D9, 0x4A_4A4A;
    /// Separator lines.
    line: 0xE5_E5E5, 0x3D_3D3D;
    edge: 0xD9_D9D9, 0x4A_4A4A;
    /// Of a group of controls.
    group: 0xDC_DCDC, 0x4A_4A4A;
    border: 0xAC_ACAC, 0x6A_6A6A;
    button: 0xE1_E1E1, 0x3A_3A3A;
    button_border: 0xAD_ADAD, 0x60_6060;
    button_disabled: 0xCC_CCCC, 0x30_3030;
    /// The check boxes and what they have inside.
    mark: 0x33_3333, 0xD0_D0D0;
    arrow: 0x60_6060, 0xB8_B8B8;
    arrow_hot: 0xDA_DADA, 0x45_4545;
    arrow_disabled: 0xBF_BFBF, 0x5A_5A5A;
    /// The border of the fields and of the lists.
    field_border: 0x7A_7A7A, 0x80_8080;
    field_border_hot: 0x17_1717, 0xD0_D0D0;
    field_border_disabled: 0xCC_CCCC, 0x45_4545;
    track: 0xF0_F0F0, 0x2B_2B2B;
    thumb: 0xCD_CDCD, 0x4D_4D4D;
    thumb_hot: 0xA6_A6A6, 0x7A_7A7A;
    thumb_pressed: 0x60_6060, 0xA6_A6A6;
    /// On top of `thumb_pressed`.
    thumb_sign: 0xFF_FFFF, 0x20_2020;
    /// The two lines of the sunken and raised edges.
    light_edge: 0xFF_FFFF, 0x4A_4A4A;
    dark_edge: 0xA0_A0A0, 0x18_1818;
    inner_edge: 0x69_6969, 0x55_5555;
    /// The menus that open.
    menu: 0xF9_F9F9, 0x2B_2B2B;
    menu_border: 0xA0_A0A0, 0x55_5555;
    menu_line: 0xD7_D7D7, 0x45_4545;
    tip_text: 0x57_5757, 0xE0_E0E0;
    tip_border: 0x76_7676, 0x76_7676;
    /// The titles of the groups and of the dialogs, and the links.
    title: 0x99_3300, 0xFF_C899;
    link_hot: 0xCC_6600, 0xFF_C24C;
    /// The header of a list.
    header_text: 0x4C_4C4C, 0xD0_D0D0;
    /// The branch buttons of a tree.
    branch_closed: 0xA6_A6A6, 0x90_9090;
    branch_open: 0x40_4040, 0xD0_D0D0;
    branch_line: 0xC8_C8C8, 0x55_5555;
    /// The line of a slider, and what is left of a progress bar.
    rail: 0xEA_E7E7, 0x4A_4A4A;
    rail_border: 0xD6_D6D6, 0x5A_5A5A;
    tick: 0xC4_C4C4, 0x78_7878;
    rail_disabled: 0xCC_CCCC, 0x5A_5A5A;
    slider_hot: 0x17_1717, 0xE0_E0E0;
    progress_track: 0xE6_E6E6, 0x40_4040;
    progress_border: 0xBC_BCBC, 0x5A_5A5A;
    status_line: 0xD7_D7D7, 0x45_4545;
    grip: 0xBF_BFBF, 0x60_6060;
}

/// The one that acts as transparent in old drawings.
pub const GRAY: u32 = 0xC0_C0C0;

pub fn accent() -> u32 {
    crate::palette().accent
}

/// To write with it on the background.
pub fn accent_ink() -> u32 {
    match crate::palette().is_dark {
        true => mix(0xFF_FFFF, accent(), 45),
        false => accent(),
    }
}

fn parts(color: u32) -> [u32; 3] {
    [0, 8, 16].map(|shift| color >> shift & 0xFF)
}

/// So many hundredths of a color on top of another.
pub fn mix(over: u32, under: u32, hundredths: u32) -> u32 {
    let (over, under) = (parts(over), parts(under));
    let part = |at: usize| (over[at] * hundredths + under[at] * (100 - hundredths) + 50) / 100;
    part(2) << 16 | part(1) << 8 | part(0)
}

/// What is written on a color: black or white, whichever is read better.
pub fn text_on(color: u32) -> u32 {
    let [red, green, blue] = parts(color);
    match (299 * red + 587 * green + 114 * blue) / 1000 {
        // White is preferred: it is what goes on the accent of Windows and on almost all of them.
        0..160 => 0xFF_FFFF,
        _ => 0,
    }
}

/// On the accent.
pub fn accent_text() -> u32 {
    text_on(accent())
}

/// A light color that comes from the accent: with that of Windows, exactly the one of Windows.
fn tint(usual: u32, hundredths: u32) -> u32 {
    let palette = crate::palette();
    match palette.accent == USUAL_ACCENT && !palette.is_dark {
        true => usual,
        // On the dark one it takes a little more for it to be seen.
        false => mix(
            palette.accent,
            window(),
            hundredths + 12 * u32::from(palette.is_dark),
        ),
    }
}

pub fn hot() -> u32 {
    tint(0xFB_F1E5, 10)
}

pub fn pressed() -> u32 {
    tint(0xF7_E4CC, 20)
}

pub fn menu_hot() -> u32 {
    tint(0xF7_E8D9, 15)
}

/// The whole row of a tree, with its icon and its button, which stay as they are.
pub fn selected_row() -> u32 {
    tint(0xFF_E8CC, 20)
}

pub fn hot_border() -> u32 {
    tint(0xF0_B400, 70)
}

pub fn checked_border() -> u32 {
    tint(0xE8_C499, 40)
}

pub fn header_hot() -> u32 {
    tint(0xFB_EBD9, 15)
}

pub fn header_pressed() -> u32 {
    tint(0xF9_DCBC, 26)
}

/// The border of a field or of a list.
pub fn border_of(enabled: bool, focused: bool, hot: bool) -> u32 {
    match (enabled, focused, hot) {
        (false, ..) => field_border_disabled(),
        (_, true, _) => accent(),
        (.., true) => field_border_hot(),
        _ => field_border(),
    }
}
