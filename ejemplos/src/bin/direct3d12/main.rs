//! Direct3D 12: draws a triangle and calculates in memory, and with `window` it turns it in a
//! window. In windrost it goes through vkd3d-proton, with the shaders of our `d3dcompiler_47.dll`: for
//! the model 5.0 or, with `model51`, for 5.1, in ranges of registers. With `model6`, with others
//! already compiled for model 6.0.

mod gpu;
mod ranges;

use gpu::{Gpu, buffer, code, create, transition};
use ranges::Ranges;
use std::error::Error;
use std::mem::ManuallyDrop;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_12_0};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCSTR, s, w};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const SIDE: u32 = 64;
/// What each row of an image occupies when copied to a buffer, at least.
const ROW: u32 = 256;
const COLORS: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const WINDOW: [u32; 2] = [400, 300];
/// How many numbers the card calculates.
const COUNT: usize = 256;

struct Shaders {
    vertices: Vec<u8>,
    pixels: Vec<u8>,
    compute: Vec<u8>,
    /// What they receive, when it comes on its own.
    root: Vec<u8>,
}

impl Shaders {
    fn model5() -> Result<Self> {
        const SOURCE: &str = include_str!("shaders.hlsl");
        Ok(Self {
            vertices: compile(SOURCE, s!("vertices"), s!("vs_5_0"))?,
            pixels: compile(SOURCE, s!("pixels"), s!("ps_5_0"))?,
            compute: compile(SOURCE, s!("compute"), s!("cs_5_0"))?,
            root: Vec::new(),
        })
    }

    fn model51() -> Result<Self> {
        const SOURCE: &str = include_str!("ranges.hlsl");
        Ok(Self {
            vertices: compile(SOURCE, s!("vertices"), s!("vs_5_1"))?,
            pixels: compile(SOURCE, s!("pixels"), s!("ps_5_1"))?,
            compute: compile(SOURCE, s!("compute"), s!("cs_5_1"))?,
            root: compile(SOURCE, s!("ROOT"), s!("rootsig_1_1"))?,
        })
    }

    fn model6() -> Self {
        Self {
            vertices: include_bytes!("vertices.dxil").to_vec(),
            pixels: include_bytes!("pixels.dxil").to_vec(),
            compute: include_bytes!("compute.dxil").to_vec(),
            root: Vec::new(),
        }
    }
}

fn compile(source: &str, entry: PCSTR, model: PCSTR) -> Result<Vec<u8>> {
    let (mut code, mut errors) = (None, None);
    // SAFETY: the text and what is received outlive the call.
    unsafe {
        let status = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            None,
            None,
            None,
            entry,
            model,
            0,
            0,
            &mut code,
            Some(&mut errors),
        );
        if let Some(errors) = errors {
            println!("{}", String::from_utf8_lossy(gpu::bytes(&errors)));
        }
        status?;
        Ok(gpu::bytes(&code.ok_or("no hay sombreador")?).to_vec())
    }
}

/// The pipeline of the triangle.
unsafe fn pipeline(
    gpu: &Gpu,
    root: &ID3D12RootSignature,
    shaders: &Shaders,
) -> Result<ID3D12PipelineState> {
    let samples = DXGI_SAMPLE_DESC {
        Count: 1,
        Quality: 0,
    };
    let mut description = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root.clone())),
        VS: code(&shaders.vertices),
        PS: code(&shaders.pixels),
        SampleMask: u32::MAX,
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
        NumRenderTargets: 1,
        SampleDesc: samples,
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        },
        ..Default::default()
    };
    description.RTVFormats[0] = COLORS;
    description.BlendState.RenderTarget[0].RenderTargetWriteMask =
        D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
    // SAFETY: the shaders outlive the call.
    let made = unsafe { gpu.device.CreateGraphicsPipelineState(&description) };
    drop(ManuallyDrop::into_inner(description.pRootSignature));
    Ok(made?)
}

/// What the triangle receives: how much it is turned.
fn turn_parameter() -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 0,
                RegisterSpace: 0,
                Num32BitValues: 4,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }
}

struct Triangle<'a> {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    ranges: Option<&'a Ranges>,
}

impl<'a> Triangle<'a> {
    unsafe fn new(gpu: &Gpu, shaders: &Shaders, ranges: Option<&'a Ranges>) -> Result<Self> {
        // SAFETY: the caller guarantees it.
        unsafe {
            let root = match ranges {
                Some(ranges) => ranges.roots[0].clone(),
                None => gpu.signature(&[turn_parameter()])?,
            };
            let pipeline = pipeline(gpu, &root, shaders)?;
            Ok(Self {
                root,
                pipeline,
                ranges,
            })
        }
    }

    unsafe fn draw(
        &self,
        gpu: &Gpu,
        view: D3D12_CPU_DESCRIPTOR_HANDLE,
        [width, height]: [u32; 2],
        angle: f32,
    ) {
        let list = &gpu.list;
        let turn = [angle.cos(), angle.sin(), 0.0, 0.0f32];
        // SAFETY: what is pointed to outlives each call.
        unsafe {
            list.OMSetRenderTargets(1, Some(&view), false, None);
            list.ClearRenderTargetView(view, &[0.0, 0.0, 0.2, 1.0], None);
            list.SetGraphicsRootSignature(&self.root);
            if let Some(ranges) = self.ranges {
                ranges.give_to_draw(list);
            }
            list.SetPipelineState(&self.pipeline);
            list.RSSetViewports(&[D3D12_VIEWPORT {
                Width: width as f32,
                Height: height as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]);
            list.RSSetScissorRects(&[RECT {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            }]);
            list.IASetPrimitiveTopology(TRIANGLES);
            list.SetGraphicsRoot32BitConstants(0, 4, turn.as_ptr().cast(), 0);
            list.DrawInstanced(3, 1, 0, 0);
        }
    }
}

const TRIANGLES: windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY =
    windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;

/// Draws in memory and copies it to a buffer that can be read.
unsafe fn draw_in_memory(gpu: &mut Gpu, triangle: &Triangle) -> Result {
    let image = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: SIDE.into(),
        Height: SIDE,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: COLORS,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    // SAFETY: everything outlives what the card does, which is waited for.
    unsafe {
        let target = create(
            &gpu.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &image,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        )?;
        let size = u64::from(ROW * SIDE);
        let copy = create(
            &gpu.device,
            D3D12_HEAP_TYPE_READBACK,
            &buffer(size, D3D12_RESOURCE_FLAG_NONE),
            D3D12_RESOURCE_STATE_COPY_DEST,
        )?;
        let views = gpu.views(1)?;
        let view = views.GetCPUDescriptorHandleForHeapStart();
        gpu.device.CreateRenderTargetView(&target, None, view);
        triangle.draw(gpu, view, [SIDE, SIDE], 0.0);
        transition(
            &gpu.list,
            &target,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        );
        let mut to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(copy.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: COLORS,
                        Width: SIDE,
                        Height: SIDE,
                        Depth: 1,
                        RowPitch: ROW,
                    },
                },
            },
        };
        let mut from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(target.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            ..Default::default()
        };
        gpu.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        ManuallyDrop::drop(&mut to.pResource);
        ManuallyDrop::drop(&mut from.pResource);
        gpu.run()?;
        let data: Vec<u8> = gpu::contents(&copy, size as usize)?;
        describe(|x, y| {
            let at = y * ROW as usize + x * 4;
            [data[at], data[at + 1], data[at + 2]]
        });
    }
    Ok(())
}

/// Shows the image with letters, and some rounded colors: the last bit is not the same with every
/// card.
fn describe(pixel: impl Fn(usize, usize) -> [u8; 3]) {
    for y in (1..SIDE as usize).step_by(4) {
        let letter = |x| match pixel(x, y) {
            [0, 0, 51] => '·',
            [r, g, b] if r >= g && r >= b => 'R',
            [_, g, b] if g >= b => 'V',
            _ => 'A',
        };
        let row: String = (0..SIDE as usize).step_by(2).map(letter).collect();
        println!("{row}");
    }
    for (x, y) in [(0, 0), (32, 14), (32, 36), (15, 46), (48, 46)] {
        let color = pixel(x, y).map(|part| (u16::from(part) + 4) / 8 * 8);
        println!("({x}, {y}): {color:?}");
    }
}

/// 256 squares, calculated by the card.
unsafe fn calculate(gpu: &mut Gpu, shader: &[u8], ranges: Option<&Ranges>) -> Result {
    let size = COUNT * size_of::<u32>();
    let parameter = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR {
                ShaderRegister: 0,
                RegisterSpace: 0,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    // SAFETY: everything outlives what the card does, which is waited for.
    unsafe {
        let root = match ranges {
            Some(ranges) => ranges.roots[1].clone(),
            None => gpu.signature(&[parameter])?,
        };
        let description = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(root.clone())),
            CS: code(shader),
            ..Default::default()
        };
        let made = gpu.device.CreateComputePipelineState(&description);
        drop(ManuallyDrop::into_inner(description.pRootSignature));
        let pipeline: ID3D12PipelineState = made?;
        let values = match ranges {
            Some(ranges) => ranges.values.clone(),
            None => create(
                &gpu.device,
                D3D12_HEAP_TYPE_DEFAULT,
                &buffer(size as u64, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS),
                D3D12_RESOURCE_STATE_COMMON,
            )?,
        };
        let copy = create(
            &gpu.device,
            D3D12_HEAP_TYPE_READBACK,
            &buffer(size as u64, D3D12_RESOURCE_FLAG_NONE),
            D3D12_RESOURCE_STATE_COPY_DEST,
        )?;
        let list = &gpu.list;
        let writing = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        transition(list, &values, D3D12_RESOURCE_STATE_COMMON, writing);
        list.SetComputeRootSignature(&root);
        list.SetPipelineState(&pipeline);
        match ranges {
            Some(ranges) => ranges.give_to_calculate(list),
            None => list.SetComputeRootUnorderedAccessView(0, values.GetGPUVirtualAddress()),
        }
        list.Dispatch(COUNT as u32 / 64, 1, 1);
        transition(list, &values, writing, D3D12_RESOURCE_STATE_COPY_SOURCE);
        list.CopyBufferRegion(&copy, 0, &values, 0, size as u64);
        gpu.run()?;
        let values: Vec<u32> = gpu::contents(&copy, COUNT)?;
        let right = |(at, &value): (usize, &u32)| value as usize == at * at + 7;
        let right = values
            .iter()
            .enumerate()
            .filter(|&pair| right(pair))
            .count();
        println!("calculados: {right} de {COUNT}");
        println!("algunos: {:?}", [values[1], values[100], values[255]]);
    }
    Ok(())
}

unsafe extern "system" fn procedure(window: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // SAFETY: what Windows gives is passed on.
    unsafe {
        if message == WM_DESTROY {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        DefWindowProcW(window, message, a, b)
    }
}

unsafe fn create_window() -> Result<HWND> {
    // SAFETY: the texts are constants, and what is pointed to outlives each call.
    unsafe {
        let own = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: own,
            lpszClassName: w!("triangulo"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let mut area = RECT {
            left: 0,
            top: 0,
            right: WINDOW[0] as i32,
            bottom: WINDOW[1] as i32,
        };
        AdjustWindowRect(&mut area, WS_OVERLAPPEDWINDOW, false)?;
        Ok(CreateWindowExW(
            Default::default(),
            w!("triangulo"),
            w!("Triángulo con Direct3D 12"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            50,
            50,
            area.right - area.left,
            area.bottom - area.top,
            None,
            None,
            Some(own),
            None,
        )?)
    }
}

/// Handles the messages, and says whether the window is still there.
unsafe fn is_open() -> bool {
    let mut message = MSG::default();
    // SAFETY: the message outlives each call.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    true
}

/// Turns the triangle until the window is closed, and changes the size of the images with it.
unsafe fn show(gpu: &mut Gpu, triangle: &Triangle) -> Result {
    const IMAGES: u32 = 3;
    const DRAWING: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RENDER_TARGET;
    // SAFETY: before letting go of the images, what the card does with them is waited for.
    unsafe {
        let window = create_window()?;
        let description = DXGI_SWAP_CHAIN_DESC1 {
            Width: WINDOW[0],
            Height: WINDOW[1],
            Format: COLORS,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: IMAGES,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let chain: IDXGISwapChain3 = gpu
            .factory
            .CreateSwapChainForHwnd(&gpu.queue, window, &description, None, None)?
            .cast()?;
        let views = gpu.views(IMAGES)?;
        let first = views.GetCPUDescriptorHandleForHeapStart();
        let step = gpu
            .device
            .GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
        let view = |at: usize| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: first.ptr + at * step as usize,
        };
        /// `Present` returns before the image is on the screen.
        const ENOUGH: u32 = 10;
        let mut size = [0, 0];
        let mut with_size = 0;
        let mut images: Vec<ID3D12Resource> = Vec::new();
        let start = Instant::now();
        let mut frames = 0u32;
        while is_open() {
            let mut area = RECT::default();
            GetClientRect(window, &mut area)?;
            let now = [area.right as u32, area.bottom as u32];
            // Minimized, it has no room to draw.
            if now.contains(&0) {
                std::thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }
            if now != size {
                images.clear();
                let flags = DXGI_SWAP_CHAIN_FLAG(0);
                chain.ResizeBuffers(IMAGES, now[0], now[1], COLORS, flags)?;
                for at in 0..IMAGES {
                    let image: ID3D12Resource = chain.GetBuffer(at)?;
                    let view = view(at as usize);
                    gpu.device.CreateRenderTargetView(&image, None, view);
                    images.push(image);
                }
                size = now;
                with_size = 0;
            }
            let at = chain.GetCurrentBackBufferIndex() as usize;
            let shown = D3D12_RESOURCE_STATE_PRESENT;
            transition(&gpu.list, &images[at], shown, DRAWING);
            triangle.draw(gpu, view(at), size, start.elapsed().as_secs_f32());
            transition(&gpu.list, &images[at], DRAWING, shown);
            gpu.run()?;
            chain.Present(1, DXGI_PRESENT(0)).ok()?;
            frames += 1;
            with_size += 1;
            if with_size == ENOUGH {
                println!("en pantalla: {}x{}", size[0], size[1]);
            }
        }
        let seconds = start.elapsed().as_secs_f32();
        println!("{:.0} imágenes por segundo", frames as f32 / seconds);
        println!("ventana cerrada");
    }
    Ok(())
}

fn main() -> Result {
    let what = std::env::args().nth(1).unwrap_or_default();
    let shaders = match what.as_str() {
        "model51" => Shaders::model51()?,
        "model6" => Shaders::model6(),
        _ => Shaders::model5()?,
    };
    // SAFETY: each call receives valid pointers, to objects that are still alive.
    unsafe {
        // Those that need more have to find it out here, and not fail later. It is asked first,
        // because while there is a device the same one is given.
        if what != "window" {
            let more = Gpu::new(D3D_FEATURE_LEVEL_12_0).is_ok();
            println!("nivel 12.0: {}", if more { "sí" } else { "no" });
        }
        let mut gpu = Gpu::new(D3D_FEATURE_LEVEL_11_0)?;
        let ranges = match what.as_str() {
            "model51" => Some(Ranges::new(&mut gpu, [&shaders.vertices, &shaders.root])?),
            _ => None,
        };
        let ranges = ranges.as_ref();
        let triangle = Triangle::new(&gpu, &shaders, ranges)?;
        if what == "window" {
            return show(&mut gpu, &triangle);
        }
        println!("nivel más alto: {:#x}", gpu.highest_level()?.0);
        draw_in_memory(&mut gpu, &triangle)?;
        calculate(&mut gpu, &shaders.compute, ranges)?;
    }
    println!("Direct3D 12 terminado");
    Ok(())
}
