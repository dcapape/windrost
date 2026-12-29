//! What is passed between the program and the DLL, and the identifiers of the interfaces.

use tiny_skia::Transform;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub const INFINITE: Self = Self {
        left: f32::NEG_INFINITY,
        top: f32::NEG_INFINITY,
        right: f32::INFINITY,
        bottom: f32::INFINITY,
    };

    pub fn is_empty(&self) -> bool {
        !(self.left < self.right && self.top < self.bottom)
    }

    /// Without reaching infinity, with which no calculations can be done.
    pub fn limited(&self) -> Self {
        self.map(|value| value.clamp(-1e6, 1e6))
    }

    pub fn map(&self, change: impl Fn(f32) -> f32) -> Self {
        Self {
            left: change(self.left),
            top: change(self.top),
            right: change(self.right),
            bottom: change(self.bottom),
        }
    }

    /// What they have in common. Nothing, if they do not touch.
    pub fn within(&self, other: &Self) -> Self {
        let both = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        if both.is_empty() {
            Self::default()
        } else {
            both
        }
    }

    /// What both take up.
    pub fn joined(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn grown(&self, x: f32, y: f32) -> Self {
        Self {
            left: self.left - x,
            top: self.top - y,
            right: self.right + x,
            bottom: self.bottom + y,
        }
    }

    pub fn moved(&self, x: f32, y: f32) -> Self {
        Self {
            left: self.left + x,
            top: self.top + y,
            right: self.right + x,
            bottom: self.bottom + y,
        }
    }

    /// What some points take up.
    pub fn of(points: &[Point]) -> Self {
        let mut all = Self {
            left: f32::INFINITY,
            top: f32::INFINITY,
            right: f32::NEG_INFINITY,
            bottom: f32::NEG_INFINITY,
        };
        for point in points {
            all.left = all.left.min(point.x);
            all.top = all.top.min(point.y);
            all.right = all.right.max(point.x);
            all.bottom = all.bottom.max(point.y);
        }
        all
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Area {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rounded {
    pub rect: Rect,
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Ellipse {
    pub center: Point,
    pub x: f32,
    pub y: f32,
}

/// `D2D1_ARC_SEGMENT`.
#[repr(C)]
pub struct Arc {
    pub to: Point,
    pub size: Size,
    pub rotation: f32,
    pub is_clockwise: u32,
    pub is_large: u32,
}

/// Red, green, blue and opacity, not multiplied.
pub type Color = [f32; 4];

/// Points are rows: `x' = x·m[0] + y·m[2] + m[4]`.
pub type Matrix = [f32; 6];

pub const SAME: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

pub fn transform(matrix: &Matrix) -> Transform {
    let [a, b, c, d, x, y] = *matrix;
    Transform::from_row(a, b, c, d, x, y)
}

/// And the other way round.
pub fn matrix_of(transform: &Transform) -> Matrix {
    let Transform {
        sx,
        ky,
        kx,
        sy,
        tx,
        ty,
    } = *transform;
    [sx, ky, kx, sy, tx, ty]
}

/// The one that does one and then the other.
pub fn multiplied(first: &Matrix, second: &Matrix) -> Matrix {
    matrix_of(&transform(first).post_concat(transform(second)))
}

/// The matrix of a pointer, which can be null.
pub unsafe fn matrix_at(matrix: *const Matrix) -> Matrix {
    // SAFETY: the caller guarantees it.
    unsafe { matrix.as_ref() }.copied().unwrap_or(SAME)
}

/// `D2D1_PIXEL_FORMAT`: the DXGI one and what the opacity means.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Format {
    pub kind: u32,
    pub alpha: u32,
}

impl Format {
    pub const RGBA_32F: u32 = 2;
    pub const RGBA_16F: u32 = 10;
    pub const RGBA_16: u32 = 11;
    pub const RGB_10: u32 = 24;
    pub const RGBA: u32 = 28;
    pub const RGBA_SRGB: u32 = 29;
    pub const RED_GREEN: u32 = 49;
    pub const RED: u32 = 61;
    pub const ALPHA_ONLY: u32 = 65;
    pub const BGRA: u32 = 87;
    /// Without opacity.
    pub const BGRX: u32 = 88;
    pub const BGRA_SRGB: u32 = 91;

    pub const PREMULTIPLIED: u32 = 1;
    /// Not multiplied: no image supports it.
    pub const STRAIGHT: u32 = 2;
    /// Everything is opaque, whatever it says.
    pub const IGNORED: u32 = 3;
}

/// `D2D1_RENDER_TARGET_PROPERTIES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TargetProperties {
    pub kind: u32,
    pub format: Format,
    pub dpi: [f32; 2],
    pub usage: u32,
    pub level: u32,
}

/// `D2D1_BRUSH_PROPERTIES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BrushProperties {
    pub opacity: f32,
    pub matrix: Matrix,
}

pub const FACTORY: u128 = 0x06152247_6F50_465A_9245_118BFD3B6007;
pub const FACTORY_1: u128 = 0xBB12D362_DAEE_4B9A_AA1D_14BA401CFA1F;
/// From `ID2D1Factory2` to `ID2D1Factory6`.
pub const NEWER_FACTORIES: [u128; 5] = [
    0x94F81A73_9212_4376_9C58_B16A3A0D3992,
    0x0869759F_4F00_413F_B03E_2BDA45404D0F,
    0xBD4EC2D2_0662_4BEE_BA8E_6F29F032E096,
    0xC4349994_838E_4B0F_8CAB_44997D9EEACC,
    0xF9976F46_F642_44C1_97CA_DA32EA2A2635,
];
pub const IMAGE: u128 = 0x65019F75_8DA2_497C_B32C_DFA34E48EDE6;
pub const BITMAP: u128 = 0xA2296057_EA42_4099_983B_539FB6505426;
pub const STATE: u128 = 0x28506E39_EBF6_46A1_BB47_FD85565AB957;
pub const STROKE_1: u128 = 0x10A72A66_E91C_43F4_993F_DDF4B82B0B4A;
pub const GDI_INTEROP: u128 = 0xE0DB51C3_6F77_4BAE_B3D5_E47509B35838;
pub const DC_TARGET: u128 = 0x1C51BC64_DE61_46FD_9899_63A5D8F03950;

pub const CONTEXT: u128 = 0xE8F7FE7A_191C_466D_AD95_975678BDA998;
pub const CONTEXT_1: u128 = 0xD37F57E4_6908_459F_A199_E72F24F79987;
pub const CONTEXT_2: u128 = 0x394EA6A3_0C34_4321_950B_6CA20F0BE6C7;
pub const CONTEXT_3: u128 = 0x235A7496_8351_414C_BCD4_6672AB2D8E00;
pub const CONTEXT_4: u128 = 0x8C427831_3D90_4476_B647_C4FAE349E4DB;
pub const CONTEXT_5: u128 = 0x7836D248_68CC_4DF6_B9E8_DE991BF62EB7;
pub const DEVICE: u128 = 0x47DD575D_AC05_4CDD_8049_9B02CD16F44C;
/// From `ID2D1Device1` to `ID2D1Device5`.
pub const NEWER_DEVICES: [u128; 5] = [
    0xD21768E1_23A4_4823_A14B_7C3EBA85D658,
    0xA44472E1_8DFB_4E60_8492_6E2861C9CA8B,
    0x852F2087_802C_4037_AB60_FF2E7EE6FC01,
    0xD7BDB159_5683_4A46_BC9C_72DC720B858B,
    0xD55BA0A4_6405_4694_AEF5_08EE1A4358B4,
];
pub const BITMAP_1: u128 = 0xA898A84C_3873_4588_B08B_EBBF978DF041;
pub const COMMANDS: u128 = 0xB4F34A19_2383_4D76_94F6_EC343657C3DC;
pub const IMAGE_BRUSH: u128 = 0xFE9E984D_3F95_407C_B5DB_CB94D4E8F87C;
pub const BITMAP_BRUSH_1: u128 = 0x41343A53_E41A_49A2_91CD_21793BBB62E5;
pub const STOPS_1: u128 = 0xAE1572F4_5DD0_4777_998B_9279472AE63B;
pub const STATE_1: u128 = 0x689F1F85_C72E_4E33_8F19_85754EFD5ACE;
pub const PATH_1: u128 = 0x62BAA2D2_AB54_41B7_B872_787E0106A421;
pub const COLOR_CONTEXT: u128 = 0x1C4820BB_5771_4518_A581_2FE4DD0EC657;
pub const REALIZATION: u128 = 0xA16907D7_BC02_4801_99E8_8CF7F485F774;
pub const MULTITHREAD: u128 = 0x31E6E7BC_E0FF_4D46_8C64_A0A8C41C15D3;
pub const PROPERTIES: u128 = 0x483473D7_CD46_4F9D_9D3A_3112AA80159D;
pub const COLOR_CONTEXT_1: u128 = 0x1AB42875_C57F_4BE9_BD85_9CD78D6F55EE;
pub const INK: u128 = 0xB499923B_7029_478F_A8B3_432C7C5F5312;
pub const INK_STYLE: u128 = 0xBAE8B344_23FC_4071_8CB5_D05D6F073848;
pub const GRADIENT_MESH: u128 = 0xF292E401_C050_4CDE_83D7_04962D3B23C2;
pub const IMAGE_SOURCE: u128 = 0xC9B664E5_74A1_4378_9AC2_EEFC37A3F4D8;
pub const IMAGE_SOURCE_FROM_WIC: u128 = 0x77395441_1C8F_4555_8683_F50DAB0FE792;
pub const TRANSFORMED_IMAGE_SOURCE: u128 = 0x7F1F79E5_2796_416C_8F55_700F911445E5;
pub const LOOKUP_TABLE: u128 = 0x53DD9855_A3B0_4D5B_82E1_26E25C5E5797;
pub const GDI_METAFILE: u128 = 0x2F543DC3_CFC1_4211_864F_CFD91C6F3395;
pub const GDI_METAFILE_1: u128 = 0x2E69F9E8_DD3F_4BF9_95BA_C04F49D788DF;
pub const GDI_METAFILE_SINK: u128 = 0x82237326_8111_4F7C_BCF4_B5C1175564FE;
/// The first sink that knows about ink, gradient meshes and metafiles that are stretched.
pub const COMMAND_SINK_2: u128 = 0x3BAB440E_417E_47DF_A2E2_BC0BE6A00916;
pub const EFFECT: u128 = 0x28211A43_7D89_476F_8181_2D6159B220AD;

/// The others only change in the first number.
const fn own(number: u32) -> u128 {
    (number as u128) << 96 | 0x12E2_11DC_9FED_0011_43A0_55F9
}

pub const RESOURCE: u128 = own(0x2CD90691);
pub const TARGET: u128 = own(0x2CD90694);
pub const BITMAP_TARGET: u128 = own(0x2CD90695);
pub const WINDOW_TARGET: u128 = own(0x2CD90698);
pub const LAYER: u128 = own(0x2CD9069B);
pub const STROKE: u128 = own(0x2CD9069D);
pub const SIMPLE_SINK: u128 = own(0x2CD9069E);
pub const SINK: u128 = own(0x2CD9069F);
pub const GEOMETRY: u128 = own(0x2CD906A1);
pub const RECTANGLE: u128 = own(0x2CD906A2);
pub const ROUNDED: u128 = own(0x2CD906A3);
pub const ELLIPSE: u128 = own(0x2CD906A4);
pub const PATH: u128 = own(0x2CD906A5);
pub const GROUP: u128 = own(0x2CD906A6);
pub const TRANSFORMED: u128 = own(0x2CD906BB);
pub const STOPS: u128 = own(0x2CD906A7);
pub const BRUSH: u128 = own(0x2CD906A8);
pub const SOLID: u128 = own(0x2CD906A9);
pub const BITMAP_BRUSH: u128 = own(0x2CD906AA);
pub const LINEAR: u128 = own(0x2CD906AB);
pub const RADIAL: u128 = own(0x2CD906AC);
pub const TESSELLATION_SINK: u128 = own(0x2CD906C1);
pub const MESH: u128 = own(0x2CD906C2);
