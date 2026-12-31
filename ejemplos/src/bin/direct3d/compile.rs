//! Compiles shaders when starting, as games and programs with their own effects do, and uses them.
//! What comes out must be the same on Windows and on windrost.

use super::com::{Object, call, check};
use super::once::{Mapped, Renderer, picture};
use super::{Result, library, nueve};
use std::ffi::{CStr, c_char, c_void};
use std::mem::transmute;
use std::ptr;

/// A shader that does a little of everything, without drawing.
const COMPUTE: &str = r#"
#define COUNT 16
struct Item { float3 place; uint kind; int2 step; float weight; };
StructuredBuffer<Item> items : register(t0);
RWStructuredBuffer<float4> results : register(u0);
cbuffer Settings : register(b0) { row_major float3x3 turn; uint rounds; };
tbuffer Scales : register(t1) { float3 unused; float scales[2]; };
static const float table[4] = { 0.5, -1.25, 3, 8 };
groupshared uint total[4];

float wave(float x, uint kind)
{
    switch (kind & 3)
    {
    case 0: return sin(x);
    case 1: return sqrt(abs(x)) + frac(x);
    case 2: return floor(x * 4) / 4;
    default: return max(x, table[kind & 3]);
    }
}

[numthreads(4, 1, 1)]
void main(uint3 id : SV_DispatchThreadID, uint inside : SV_GroupIndex)
{
    Item item = items[id.x];
    float3 place = mul(turn, item.place) * scales[rounds & 1];
    float sum = 0;
    [loop] for (uint i = 0; i < rounds; i++)
    {
        if (i == item.kind + 2) continue;
        sum += wave(place.x + i * item.weight, item.kind + i);
        if (sum > 40) break;
    }
    total[inside] = (item.kind << 4) ^ (uint)(item.step.x * item.step.y);
    GroupMemoryBarrierWithGroupSync();
    uint joined = 0;
    for (uint j = 0; j < 4; j++) joined += total[j] >> (j & 1);
    results[id.x] = float4(sum, dot(place, place), joined, (int)(item.step.x % 5) - item.step.y / 3);
}
"#;

const NINE: &str = r#"
float4 side : register(c0);
struct Point { float4 place : POSITION; float4 color : COLOR; float2 where : TEXCOORD; };
Point vertices(float4 place : POSITION, float4 color : COLOR)
{
    Point result;
    result.where = place.xy / side.xy;
    // Direct3D 9 counts from the center of the pixels.
    result.place = float4(place.xy / side.xy * float2(2, -2) + float2(-1, 1)
        + float2(-1, 1) / side.xy, 0, 1);
    result.color = color;
    return result;
}
float4 pixels(Point one) : COLOR
{
    float light = 1;
    for (int i = 0; i < 3; i++)
        if (one.where.y > 0.5 + i * 0.1) light *= 0.75;
    return float4(one.color.rgb * light, 1);
}
"#;

/// What the model 5.1 adds: ranges of registers with their space, and which one is used can be known
/// when running.
const RANGES: &str = r#"
struct Look { float4 color; float4 steps[3]; };
ConstantBuffer<Look> looks[3] : register(b2, space1);
cbuffer Plain : register(b0) { float4 plain; };
Texture2D<float4> pictures[4] : register(t5, space3);
Texture2D<float4> alone;
StructuredBuffer<uint> chosen : register(t0, space255);
SamplerState samplers[2048] : register(s0, space0);
SamplerComparisonState comparing[2048] : register(s0, space1);
RWStructuredBuffer<uint> results[4] : register(u1, space7);
RWByteAddressBuffer raw : register(u0, space7);

float4 vertices(uint number : SV_VertexID) : SV_Position
{
    return looks[number].color + looks[1].steps[number] + looks[0].steps[2] + plain;
}

float4 pixels(float4 place : SV_Position, nointerpolation uint which : WHICH) : SV_Target
{
    SamplerState smooth = samplers[chosen[which]];
    float4 color = pictures[NonUniformResourceIndex(which + 1)].Sample(smooth, place.xy);
    return color + pictures[2].Load(0) * alone.SampleCmp(comparing[chosen[3]], place.xy, place.z);
}

[numthreads(8, 2, 1)]
void compute(uint3 id : SV_DispatchThreadID)
{
    uint old;
    raw.InterlockedAdd(4, id.y, old);
    results[NonUniformResourceIndex(id.x & 3)][id.y] = old + looks[id.x % 3].steps[2].x;
}
"#;

/// What few use: constants in a texture, what the shader receives said by itself, writing in order
/// and choosing the stencil value.
const RARE: &str = r#"
tbuffer Steps : register(t2) { float4 steps[4]; };
RasterizerOrderedTexture2D<float4> drawn : register(u1);

[RootSignature("CBV(b0), DescriptorTable(SRV(t0, numDescriptors = 4), UAV(u1))")]
float4 main(float4 place : SV_Position, nointerpolation uint which : WHICH,
    out uint stencil : SV_StencilRef) : SV_Target
{
    drawn[place.xy] += steps[which];
    stencil = which;
    return steps[1];
}
"#;
const UNBOUND: &str = "Texture2D<float4> one : register(t4);
[RootSignature(\"DescriptorTable(SRV(t0, numDescriptors = 4))\")]
float4 main() : SV_Target { return one.Load(0); }";
const UNFINISHED: &str = "[RootSignature(\"DescriptorTable(SRV(t0)\")]
float4 main() : SV_Target { return 1; }";

const WRONG: &str = "float4 main() : SV_Target\n{\n    return nothing;\n}\n";
const SPACED: &str = "Texture2D<float4> one : register(t0, space1);
float4 main() : SV_Target { return one.Load(0); }";
const ENDLESS: &str = "Texture2D<float4> all[] : register(t0);
float4 main(nointerpolation uint which : WHICH) : SV_Target { return all[which].Load(0); }";

type Compile = unsafe extern "system" fn(
    source: *const u8,
    size: usize,
    name: *const c_char,
    defines: *const c_void,
    include: *const c_void,
    entry: *const c_char,
    target: *const c_char,
    flags: u32,
    effect_flags: u32,
    code: *mut *mut c_void,
    errors: *mut *mut c_void,
) -> i32;
type Disassemble =
    unsafe extern "system" fn(*const u8, usize, u32, *const c_char, *mut *mut c_void) -> i32;
type Reflect =
    unsafe extern "system" fn(*const u8, usize, *const [u32; 4], *mut *mut c_void) -> i32;

const COMPILER: &str = "d3dcompiler_47.dll";

/// What an `ID3DBlob` holds.
unsafe fn contents(blob: &Object) -> Vec<u8> {
    unsafe {
        let data = call!(blob, 3, () -> *const u8);
        let size = call!(blob, 4, () -> usize);
        std::slice::from_raw_parts(data, size).to_vec()
    }
}

unsafe fn compile(
    source: &str,
    entry: &CStr,
    target: &CStr,
) -> std::result::Result<Vec<u8>, String> {
    unsafe {
        let compile = library(COMPILER, c"D3DCompile").map_err(|error| error.to_string())?;
        let compile = transmute::<*const c_void, Compile>(compile);
        let (mut code, mut errors) = (ptr::null_mut(), ptr::null_mut());
        let result = compile(
            source.as_ptr(),
            source.len(),
            c"C:\\prueba.hlsl".as_ptr(),
            ptr::null(),
            ptr::null(),
            entry.as_ptr(),
            target.as_ptr(),
            0,
            0,
            &mut code,
            &mut errors,
        );
        let blob = |object: *mut c_void| {
            let object = Object::create("D3DCompile", |target| {
                *target = object;
                0
            });
            object.map(|object| contents(&object)).unwrap_or_default()
        };
        let errors = blob(errors);
        match result {
            0.. => Ok(blob(code)),
            _ => Err(String::from_utf8_lossy(&errors)
                .trim_end_matches(['\0', '\n'])
                .to_string()),
        }
    }
}

pub unsafe fn run() -> Result {
    unsafe {
        // The same picture with each model.
        let source = include_str!("triangulo.hlsl");
        for (vertices, pixels) in [(c"vs_4_0", c"ps_4_0"), (c"vs_5_0", c"ps_5_0")] {
            println!("{}", vertices.to_string_lossy());
            let shaders = [
                compile(source, c"vertices", vertices)?,
                compile(source, c"pixeles", pixels)?,
            ];
            let (renderer, _) = Renderer::with(None, [&shaders[0], &shaders[1]])?;
            picture(&renderer)?;
        }
        for (vertices, pixels) in [(c"vs_2_0", c"ps_2_0"), (c"vs_3_0", c"ps_3_0")] {
            println!("{}", vertices.to_string_lossy());
            let shaders = [
                compile(NINE, c"vertices", vertices)?,
                compile(NINE, c"pixels", pixels)?,
            ];
            nueve::compare(Some([&shaders[0], &shaders[1]]))?;
        }
        let code = compile(COMPUTE, c"main", c"cs_5_0")?;
        compute(&code)?;
        describe(&code)?;
        for (entry, target) in [
            (c"vertices", c"vs_5_1"),
            (c"pixels", c"ps_5_1"),
            (c"compute", c"cs_5_1"),
        ] {
            let code = compile(RANGES, entry, target)?;
            let text = disassemble(&code)?;
            let is_range = |line: &&str| line.contains(", space=") || line.contains("_5_1");
            text.lines()
                .filter(is_range)
                .for_each(|line| println!("{line}"));
        }
        for target in [c"ps_5_0", c"ps_5_1"] {
            let code = compile(RARE, c"main", target)?;
            println!(
                "{}, firma: {}",
                target.to_string_lossy(),
                code.windows(4).any(|tag| tag == b"RTS0")
            );
            let text = disassemble(&code)?;
            let is_rare = |line: &&str| {
                let known = ["dcl_resource_buffer", "_rov", "dcl_output oStencilRef"];
                known.iter().any(|part| line.contains(part))
            };
            text.lines()
                .filter(is_rare)
                .for_each(|line| println!("{line}"));
        }
        // Before 5.1 there are no spaces, and a range without end has to be asked for.
        for (what, target, source) in [
            ("con un fallo", c"ps_5_0", WRONG),
            ("con espacios", c"ps_5_0", SPACED),
            ("sin final", c"ps_5_1", ENDLESS),
            ("fuera de la firma", c"ps_5_1", UNBOUND),
            ("firma a medias", c"ps_5_0", UNFINISHED),
        ] {
            let error = compile(source, c"main", target).err().unwrap_or_default();
            // Only the first one: how many more there are depends on the compiler.
            let error = error.lines().next().unwrap_or_default();
            println!(
                "{what}: {}",
                error.split_once("error").map_or(error, |(_, rest)| rest)
            );
        }
    }
    println!("sombreadores compilados");
    Ok(())
}

unsafe fn disassemble(code: &[u8]) -> Result<String> {
    unsafe {
        let disassemble = library(COMPILER, c"D3DDisassemble")?;
        let disassemble = transmute::<*const c_void, Disassemble>(disassemble);
        let text = Object::create("D3DDisassemble", |target| {
            disassemble(code.as_ptr(), code.len(), 0, ptr::null(), target)
        })?;
        Ok(String::from_utf8_lossy(&contents(&text)).into_owned())
    }
}

/// What the program asks about the shader: its blocks of constants and its resources.
unsafe fn describe(code: &[u8]) -> Result {
    /// `IID_ID3D11ShaderReflection`.
    const REFLECTION: [u32; 4] = [0x8D53_6CA1, 0x4956_0CCA, 0x6978_37A8, 0x8455_7563];
    #[repr(C)]
    struct Buffer {
        name: *const c_char,
        kind: u32,
        variables: u32,
        size: u32,
        flags: u32,
    }
    /// `D3D11_SHADER_INPUT_BIND_DESC`.
    #[repr(C)]
    struct Binding {
        name: *const c_char,
        kind: u32,
        place: u32,
        others: [u32; 5],
    }
    unsafe {
        let reflect = library(COMPILER, c"D3DReflect")?;
        let reflect = transmute::<*const c_void, Reflect>(reflect);
        let shader = Object::create("D3DReflect", |target| {
            reflect(code.as_ptr(), code.len(), &REFLECTION, target)
        })?;
        let block = call!(shader, 5, (c"Settings".as_ptr() => *const c_char) -> *mut c_void);
        let mut buffer = std::mem::zeroed::<Buffer>();
        // It is not a COM object: its first function is `GetDesc`.
        let table = *block.cast::<*const *const c_void>();
        type GetDescription = unsafe extern "system" fn(*mut c_void, *mut Buffer) -> i32;
        let get = transmute::<*const c_void, GetDescription>(*table);
        check("GetDesc", get(block, &mut buffer))?;
        println!(
            "Settings: {} valores, {} bytes",
            buffer.variables, buffer.size
        );
        for index in 0.. {
            let mut binding = std::mem::zeroed::<Binding>();
            let result = call!(shader, 6, (index => u32, &mut binding => *mut Binding) -> i32);
            if result < 0 {
                break;
            }
            let name = CStr::from_ptr(binding.name).to_string_lossy();
            println!("{name}: clase {}, sitio {}", binding.kind, binding.place);
        }
        let mut threads = [0; 3];
        let [x, y, z] = &mut threads;
        call!(shader, 20, (x => *mut u32, y => *mut u32, z => *mut u32) -> u32);
        println!("hilos: {threads:?}");

        let text = disassemble(code)?;
        let declarations = text.lines().filter(|line| {
            let known = [
                "cs_5_0",
                "dcl_thread_group",
                "dcl_resource",
                "dcl_uav",
                "dcl_tgsm",
            ];
            known.iter().any(|start| line.starts_with(start))
        });
        declarations.for_each(|line| println!("{line}"));
    }
    Ok(())
}

/// `D3D11_BUFFER_DESC`.
#[repr(C)]
struct Buffer {
    size: u32,
    usage: u32,
    binding: u32,
    access: u32,
    others: u32,
    stride: u32,
}

/// `D3D11_SHADER_RESOURCE_VIEW_DESC`, of a buffer.
#[repr(C)]
struct View {
    format: u32,
    kind: u32,
    first: u32,
    count: u32,
    others: [u32; 2],
}

/// `D3D11_SUBRESOURCE_DATA`.
#[repr(C)]
struct Initial {
    data: *const c_void,
    pitch: [u32; 2],
}

#[repr(C)]
struct Item {
    place: [f32; 3],
    kind: u32,
    step: [i32; 2],
    weight: f32,
}

unsafe fn compute(code: &[u8]) -> Result {
    const CONSTANTS: u32 = 4;
    const SHADER_RESOURCE: u32 = 8;
    const UNORDERED: u32 = 0x80;
    const STAGING: u32 = 3;
    const CPU_READ: u32 = 0x20000;
    const STRUCTURED: u32 = 0x40;
    const COUNT: usize = 16;
    let items: Vec<Item> = (0..COUNT as i32)
        .map(|index| Item {
            place: [index as f32 * 0.75 - 4.0, 2.5 - index as f32, 0.125],
            kind: index as u32 % 7,
            step: [index * 3 - 11, 7 - index],
            weight: 0.3 + index as f32 * 0.05,
        })
        .collect();
    // Each row of the matrix takes four numbers; what is last fits in the third one.
    #[rustfmt::skip]
    let settings: [f32; 12] = [
        0.8, -0.6, 0.0, 0.0,
        0.6, 0.8, 0.0, 0.0,
        0.0, 0.0, 1.0, f32::from_bits(9),
    ];
    // Each one of a list takes a row.
    #[rustfmt::skip]
    let scales: [f32; 12] = [
        100.0, 100.0, 100.0, 100.0,
        8.0, 100.0, 100.0, 100.0,
        1.5, 100.0, 100.0, 100.0,
    ];
    unsafe {
        let (renderer, _) = Renderer::new(None)?;
        let (device, context) = (&renderer.device, &renderer.context);
        let buffer = |description: Buffer, data: *const c_void| {
            let initial = Initial {
                data,
                pitch: [0; 2],
            };
            Object::create("CreateBuffer", |target| {
                call!(device, 3, (
                    &description => *const Buffer,
                    if data.is_null() { ptr::null() } else { &initial } => *const Initial,
                    target => *mut *mut c_void,
                ) -> i32)
            })
        };
        let plain = |size: usize, binding| Buffer {
            size: size as u32,
            usage: 0,
            binding,
            access: 0,
            others: 0,
            stride: 0,
        };
        let input = Buffer {
            others: STRUCTURED,
            stride: size_of::<Item>() as u32,
            ..plain(size_of_val(&items[..]), SHADER_RESOURCE)
        };
        const RESULT: usize = size_of::<[f32; 4]>();
        let output = Buffer {
            others: STRUCTURED,
            stride: RESULT as u32,
            ..plain(COUNT * RESULT, UNORDERED)
        };
        let input = buffer(input, items.as_ptr().cast())?;
        let output = buffer(output, ptr::null())?;
        let settings = buffer(
            plain(size_of_val(&settings), CONSTANTS),
            settings.as_ptr().cast(),
        )?;
        let scales = buffer(
            plain(size_of_val(&scales), SHADER_RESOURCE),
            scales.as_ptr().cast(),
        )?;
        let copy = Buffer {
            usage: STAGING,
            access: CPU_READ,
            ..plain(COUNT * RESULT, 0)
        };
        let copy = buffer(copy, ptr::null())?;
        // CreateShaderResourceView and CreateUnorderedAccessView
        let view = |what, index, of: &Object, description: *const c_void| {
            Object::create(what, |target| {
                call!(device, index, (
                    of.raw() => *mut c_void, description => *const c_void,
                    target => *mut *mut c_void,
                ) -> i32)
            })
        };
        let input = view("CreateShaderResourceView", 7, &input, ptr::null())?;
        // In rows of four `float`, as the shader reads them.
        let rows = View {
            format: 2,
            kind: 1,
            first: 0,
            count: 3,
            others: [0; 2],
        };
        let scales = view(
            "CreateShaderResourceView",
            7,
            &scales,
            (&raw const rows).cast(),
        )?;
        let target = view("CreateUnorderedAccessView", 8, &output, ptr::null())?;
        let shader = Object::create("CreateComputeShader", |target| {
            call!(device, 18, (
                code.as_ptr() => *const u8, code.len() => usize,
                ptr::null_mut() => *mut c_void, target => *mut *mut c_void,
            ) -> i32)
        })?;
        // CSSetShaderResources, CSSetUnorderedAccessViews, CSSetShader and CSSetConstantBuffers
        let read = [input.raw(), scales.raw()];
        call!(context, 67, (0 => u32, 2 => u32, read.as_ptr() => *const *mut c_void));
        call!(context, 68, (
            0 => u32, 1 => u32, &target.raw() => *const *mut c_void, ptr::null() => *const u32,
        ));
        call!(context, 69, (shader.raw() => *mut c_void, ptr::null() => *const c_void, 0 => u32));
        call!(context, 71, (0 => u32, 1 => u32, &settings.raw() => *const *mut c_void));
        // Dispatch and CopyResource
        call!(context, 41, (COUNT as u32 / 4 => u32, 1 => u32, 1 => u32));
        call!(context, 47, (copy.raw() => *mut c_void, output.raw() => *mut c_void));
        let mut mapped = Mapped {
            data: ptr::null_mut(),
            pitch: 0,
            depth_pitch: 0,
        };
        check(
            "Map",
            call!(context, 14, (
                copy.raw() => *mut c_void, 0 => u32, 1 => u32, 0 => u32,
                &mut mapped => *mut Mapped,
            ) -> i32),
        )?;
        let results = std::slice::from_raw_parts(mapped.data.cast::<[f32; 4]>(), COUNT);
        for [sum, length, joined, step] in results {
            println!("{sum:.2} {length:.2} {joined} {step}");
        }
        call!(context, 15, (copy.raw() => *mut c_void, 0 => u32));
    }
    Ok(())
}
