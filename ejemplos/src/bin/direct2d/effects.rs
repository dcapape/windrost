//! Device contexts (`ID2D1DeviceContext`) and their effects.

use crate::com::*;
use crate::context::{Board, CONTEXT, FACTORY_1, bounds, corners, image};
use crate::paint::Page;

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

/// All the properties of an object, with their values.
unsafe fn properties(object: Object, indent: &str) {
    unsafe {
        let count = call!(object, 3 => u32);
        let system = (0..10).map(|at| 0x8000_0000_u32 + at);
        for index in (0..count).chain(system) {
            let mut name = [0u16; 64];
            let status = call!(object, 4, u32: index, *mut u16: name.as_mut_ptr(), u32: 64 => i32);
            let kind = call!(object, 6, u32: index => u32);
            let size = call!(object, 12, u32: index => u32);
            let mut value = vec![0u8; size as usize];
            let read = call!(object, 11, u32: index, u32: 0, *mut u8: value.as_mut_ptr(),
                u32: size => i32);
            println!(
                "{indent}{index:#x} {:?} {status:#x} tipo {kind} {size}: {read:#x} {}",
                text(&name),
                value.iter().map(|b| format!("{b:02x}")).collect::<String>()
            );
        }
    }
}

/// Which effects there are, and what can be changed in each one.
pub fn list(factory: Object) {
    unsafe {
        let factory = ask(factory, &id(FACTORY_1)).expect("sin ID2D1Factory1");
        let (mut returned, mut all) = (0u32, 0u32);
        call!(factory, 25, u64: 0, u32: 0, *mut u32: &mut returned, *mut u32: &mut all => i32);
        let mut ids = vec![[0u8; 16]; all as usize];
        call!(factory, 25, *mut [u8; 16]: ids.as_mut_ptr(), u32: all, *mut u32: &mut returned,
            *mut u32: &mut all => i32);
        println!("efectos: {returned} de {all}");
        let page = Page::new(factory, 1, 0);
        let context = ask(page.target, &id(CONTEXT)).expect("sin ID2D1DeviceContext");
        for own in &ids {
            let hex = own.map(|b| format!("{b:02x}")).concat();
            let mut effect = 0;
            let status = call!(context, 63, *const [u8; 16]: own, *mut u64: &mut effect => i32);
            println!("{hex}: {status:#x}");
            if effect != 0 {
                properties(effect, "  ");
                release(effect);
            }
        }
        release(context);
        release(factory);
    }
}

/// What a property is set to.
enum Value {
    Whole(u32),
    Parts(&'static [f32]),
}

use Value::{Parts, Whole};

/// An effect with what is changed in it, by the number of each property.
type Case = (&'static str, u128, &'static [(u32, Value)]);

/// The ones that only look at one image.
const ALONE: &[Case] = &[
    (
        "Exposure",
        0xB56C8CFA_F634_41EE_BEE0_FFA617106004,
        &[(0, Parts(&[0.5]))],
    ),
    (
        "Vignette",
        0xC00C40BE_5E67_4CA3_95B4_F4B02C115135,
        &[(1, Parts(&[0.6]))],
    ),
    (
        "GaussianBlur",
        0x1FEB6D69_2FE6_4AC9_8C58_1D7F93E7A6A5,
        &[(0, Parts(&[2.0])), (1, Whole(2))],
    ),
    (
        "GaussianBlur",
        0x1FEB6D69_2FE6_4AC9_8C58_1D7F93E7A6A5,
        &[(0, Parts(&[2.0])), (1, Whole(2)), (2, Whole(1))],
    ),
    (
        "DirectionalBlur",
        0x174319A6_58E9_49B2_BB63_CAF2C811A3DB,
        &[(0, Parts(&[2.0])), (2, Whole(2))],
    ),
    (
        "Shadow",
        0xC67EA361_1863_4E69_89DB_695D3E9A5B6B,
        &[(0, Parts(&[1.5])), (1, Parts(&[0.5, 0.0, 0.0, 1.0]))],
    ),
    (
        "ColorMatrix",
        0x921F03D6_641C_47DF_852D_B4BB6153AE11,
        &[(
            0,
            Parts(&[
                0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                0.1, 0.0, 0.0, 0.0,
            ]),
        )],
    ),
    (
        "Saturation",
        0x5CB2D9CF_327D_459F_A0CE_40C0B2086BF7,
        &[(0, Parts(&[0.25]))],
    ),
    (
        "HueRotation",
        0x0F4458EC_4B32_491B_9E85_BD73F44D3EB6,
        &[(0, Parts(&[120.0]))],
    ),
    ("Invert", 0xE0C3784D_CB39_4E84_B6FD_6B72F0810263, &[]),
    ("Grayscale", 0x36DDE0EB_3725_42E0_836D_52FB20AEE644, &[]),
    ("Sepia", 0x3A1AF410_5F1D_4DBE_84DF_915DA79B7153, &[]),
    (
        "Contrast",
        0xB648A78A_0ED5_4F80_A94A_8E825ACA6B77,
        &[(0, Parts(&[-0.5]))],
    ),
    ("Posterize", 0x2188945E_33A3_4366_B7BC_086BD02D0884, &[]),
    (
        "GammaTransfer",
        0x409444C4_C419_41A0_B0C1_8CD0C0A18E42,
        &[(1, Parts(&[2.0]))],
    ),
    (
        "LinearTransfer",
        0xAD47C8FD_63EF_4ACC_9B51_67979C036C06,
        &[(0, Parts(&[0.25])), (1, Parts(&[0.5]))],
    ),
    (
        "DiscreteTransfer",
        0x90866FCD_488E_454B_AF06_E5041B66C36C,
        &[(0, Parts(&[0.0, 0.5, 1.0]))],
    ),
    (
        "LuminanceToAlpha",
        0x41251AB7_0BEB_46F8_9DA7_59E93FCCE5DE,
        &[],
    ),
    (
        "Tint",
        0x36312B17_F7DD_4014_915D_FFCA768CF211,
        &[(0, Parts(&[0.5, 1.0, 0.25, 1.0]))],
    ),
    (
        "ChromaKey",
        0x74C01F5B_2A0D_408C_88E2_C7A3C7197742,
        &[(0, Parts(&[0.0, 1.0, 0.0])), (1, Parts(&[0.2]))],
    ),
    ("RgbToHue", 0x23F3E5EC_91E8_4D3D_AD0A_AFADC1004AA1, &[]),
    ("EdgeDetection", 0xEFF583CA_CB07_4AA9_AC5D_2CC44C76460F, &[]),
    ("Emboss", 0xB1C5EB2B_0348_43F0_8107_4957CACBA2AE, &[]),
    (
        "Sharpen",
        0xC9B887CB_C5FF_4DC5_9779_273DCF417C7D,
        &[(0, Parts(&[2.0]))],
    ),
    (
        "Morphology",
        0xEAE6C40D_626A_4C2D_BFCB_391001ABE202,
        &[(1, Whole(5))],
    ),
    (
        "ConvolveMatrix",
        0x407F8C08_5533_4331_A341_23CC3877843E,
        &[(6, Parts(&[0.0]))],
    ),
    (
        "Turbulence",
        0xCF2BB6AE_889A_4AD7_BA29_A2FD732C9FC9,
        &[(1, Parts(&[40.0, 30.0])), (2, Parts(&[0.05, 0.05]))],
    ),
    (
        "Flood",
        0x61C23C20_AE69_4D8E_94CF_50078DF638F2,
        &[(0, Parts(&[0.5, 0.25, 0.4, 0.5]))],
    ),
    (
        "Border",
        0x2A2D49C0_4ACF_43C7_8C6A_7C4A27874D27,
        &[(0, Whole(2)), (1, Whole(1))],
    ),
    (
        "Crop",
        0xE23F7110_0E9A_4324_AF47_6A2C0C46F35B,
        &[(0, Parts(&[2.0, 1.0, 12.0, 6.0]))],
    ),
    (
        "Tile",
        0xB0784138_3B76_4BC5_B13B_0FA2AD02659F,
        &[(0, Parts(&[2.0, 2.0, 9.0, 9.0]))],
    ),
    (
        "Scale",
        0x9DAF9369_3846_4D0E_A44E_0C607934A5D7,
        &[(0, Parts(&[2.0, 1.5]))],
    ),
    (
        "2DAffineTransform",
        0x6AA97485_6354_4CFC_908C_E4A74F62C96C,
        &[(2, Parts(&[1.0, 0.5, -0.5, 1.0, 6.0, 0.0]))],
    ),
    (
        "3DPerspective",
        0xC2844D0B_3D86_46E7_85BA_526C9240F3FB,
        &[(4, Parts(&[0.0, 30.0, 0.0]))],
    ),
    (
        "PointDiffuse",
        0xB9E303C3_C08C_4F91_8B7B_38656BC48C20,
        &[(0, Parts(&[8.0, 8.0, 10.0]))],
    ),
    (
        "DistantSpecular",
        0x428C1EE5_77B8_4450_8AB5_72219C21ABDA,
        &[(1, Parts(&[60.0]))],
    ),
];

/// The ones that combine two.
const PAIRS: &[Case] = &[
    (
        "Blend",
        0x81C5B77B_13F8_4CDD_AD20_C890547AC65D,
        &[(0, Whole(0))],
    ),
    (
        "Blend",
        0x81C5B77B_13F8_4CDD_AD20_C890547AC65D,
        &[(0, Whole(1))],
    ),
    (
        "Blend",
        0x81C5B77B_13F8_4CDD_AD20_C890547AC65D,
        &[(0, Whole(11))],
    ),
    (
        "Composite",
        0x48FC9F51_F6AC_48F1_8B58_3B28AC46F76D,
        &[(0, Whole(1))],
    ),
    (
        "Composite",
        0x48FC9F51_F6AC_48F1_8B58_3B28AC46F76D,
        &[(0, Whole(8))],
    ),
    (
        "ArithmeticComposite",
        0xFC151437_049A_4784_A24A_F1C4DAF20987,
        &[(0, Parts(&[0.5, 0.25, 0.5, 0.0]))],
    ),
    (
        "CrossFade",
        0x12F575E8_4DB1_485F_9A84_03A07DD3829F,
        &[(0, Parts(&[0.75]))],
    ),
    ("AlphaMask", 0xC80ECFF0_3FD5_4F05_8328_C5D1724B4F0A, &[]),
    (
        "DisplacementMap",
        0xEDC48364_0417_4111_9450_43845FA9F890,
        &[(0, Parts(&[6.0]))],
    ),
];

/// What the effects draw.
pub fn draw(factory: Object) {
    const SPOTS: [(u32, u32); 7] = [
        (2, 2),
        (6, 3),
        (10, 5),
        (6, 12),
        (13, 13),
        (17, 8),
        (25, 17),
    ];
    unsafe {
        let board = Board::new(factory, 32, 24);
        let first = corners(&board);
        // A ramp, so that there are all the shades.
        let pixels: Vec<u32> = (0..256u32)
            .map(|at| 0xFF00_0000 | (at % 16 * 17) << 16 | (at / 16 * 17) << 8 | 0x40)
            .collect();
        let second = board.bitmap(16, 16, &pixels);
        let alone = ALONE.iter().map(|case| (case, [second, 0]));
        let holes = ALONE.iter().map(|case| (case, [first, 0]));
        let pairs = PAIRS.iter().map(|case| (case, [second, first]));
        for ((name, own, values), inputs) in alone.chain(holes).chain(pairs) {
            let effect = make!(board.context, 63, *const [u8; 16]: &id(*own));
            for (at, input) in inputs.into_iter().enumerate() {
                // The solid color and the clouds do not look at anything.
                if (at as u32) < call!(effect, 17 => u32) {
                    call!(effect, 14, u32: at as u32, u64: input, i32: 1 => ());
                }
            }
            let mut told = String::new();
            for (index, value) in *values {
                let bytes: Vec<u8> = match value {
                    Whole(value) => value.to_le_bytes().to_vec(),
                    Parts(parts) => parts.iter().flat_map(|part| part.to_le_bytes()).collect(),
                };
                let status = call!(effect, 9, u32: *index, u32: 0, *const u8: bytes.as_ptr(),
                    u32: bytes.len() as u32 => i32);
                told += &format!(" {index}={status:#x}");
            }
            let mut output = 0;
            call!(effect, 18, *mut u64: &mut output => ());
            let from = if inputs[0] == first {
                "esquinas"
            } else {
                "rampa"
            };
            let name = format!("{name} de {from}{told}");
            bounds(board.context, &name, output);
            board.show(&name, [0.0; 4], &SPOTS, |context| {
                image(context, output, Some([1.0, 1.0]), None, 1, 0);
            });
            release(output);
            release(effect);
        }
        release(first);
        release(second);
    }
}
