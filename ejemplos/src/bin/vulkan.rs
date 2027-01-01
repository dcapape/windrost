//! One triangle with Vulkan. With `compare`, it draws it in memory and describes the result, which
//! must be the same on Windows and on windrost. With nothing, it spins it in a window,
//! and with `screen`, for ten seconds on the whole screen.
//!
//! The `vulkan-1.dll` of windrost uses lavapipe, the part of Mesa that draws it with the CPU.

use ash::{Device, Entry, Instance, khr, vk};
use std::error::Error;
use std::ffi::{CStr, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;
type Handle = isize;

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(Handle, u32, usize, isize) -> isize,
    extra: [i32; 2],
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}

/// `MSG`.
#[repr(C)]
#[derive(Default)]
struct Message {
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    point: [i32; 2],
    private: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const i8) -> *const c_void;
    fn LoadLibraryW(name: *const u16) -> Handle;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn AdjustWindowRectEx(area: *mut [i32; 4], style: u32, menu: i32, ex_style: u32) -> i32;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: *const c_void,
    ) -> Handle;
    fn DefWindowProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn GetSystemMetrics(which: i32) -> i32;
    fn LoadCursorW(instance: Handle, name: usize) -> Handle;
    fn PeekMessageW(m: *mut Message, window: Handle, first: u32, last: u32, how: u32) -> i32;
    fn PostQuitMessage(code: i32);
    fn RegisterClassW(class: *const Class) -> u16;
    fn ShowCursor(shown: i32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
}

/// A vertex: its position and its color.
#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    position: [f32; 2],
    color: [f32; 3],
}

const COLORS: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const BACKGROUND: [f32; 4] = [0.0, 0.0, 0.2, 1.0];

/// The two GPU programs, in SPIR-V. No compiler is needed: each instruction is its code and its
/// operands, and values are named with numbers.
mod shader {
    const VERTEX: u32 = 0;
    const FRAGMENT: u32 = 4;
    // The names of the values.
    const MAIN: u32 = 1;
    const VOID: u32 = 2;
    const FUNCTION: u32 = 3;
    const FLOAT: u32 = 4;
    const VEC2: u32 = 5;
    const VEC3: u32 = 6;
    const VEC4: u32 = 7;
    const IN_VEC2: u32 = 8;
    const IN_VEC3: u32 = 9;
    const OUT_VEC3: u32 = 10;
    const OUT_VEC4: u32 = 11;
    const POSITION: u32 = 12;
    const COLOR: u32 = 13;
    const RESULT: u32 = 14;
    const PASSED: u32 = 15;
    const ZERO: u32 = 16;
    const ONE: u32 = 17;
    /// The first one free for the calculations.
    const FREE: u32 = 18;
    const BOUND: u32 = 30;

    struct Code(Vec<u32>);

    impl Code {
        fn add(&mut self, operation: u32, operands: &[u32]) {
            self.0.push((operands.len() as u32 + 1) << 16 | operation);
            self.0.extend(operands);
        }
    }

    /// What both have in common: the header, the entry point `main` with its variables, the types.
    fn start(stage: u32, variables: &[u32], decorations: &[[u32; 3]]) -> Code {
        const NAME: u32 = u32::from_le_bytes(*b"main");
        let mut code = Code(vec![0x0723_0203, 0x0001_0000, 0, BOUND, 0]);
        code.add(17, &[1]); // OpCapability Shader
        code.add(14, &[0, 1]); // OpMemoryModel Logical GLSL450
        code.add(15, &[&[stage, MAIN, NAME, 0], variables].concat()); // OpEntryPoint
        if stage == FRAGMENT {
            code.add(16, &[MAIN, 7]); // OpExecutionMode OriginUpperLeft
        }
        for decoration in decorations {
            code.add(71, decoration); // OpDecorate
        }
        code.add(19, &[VOID]); // OpTypeVoid
        code.add(33, &[FUNCTION, VOID]); // OpTypeFunction
        code.add(22, &[FLOAT, 32]); // OpTypeFloat
        for (vector, size) in [(VEC2, 2), (VEC3, 3), (VEC4, 4)] {
            code.add(23, &[vector, FLOAT, size]); // OpTypeVector
        }
        for (pointer, class, kind) in [
            (IN_VEC2, INPUT, VEC2),
            (IN_VEC3, INPUT, VEC3),
            (OUT_VEC3, OUTPUT, VEC3),
            (OUT_VEC4, OUTPUT, VEC4),
        ] {
            code.add(32, &[pointer, class, kind]); // OpTypePointer
        }
        for (constant, value) in [(ZERO, 0.0_f32), (ONE, 1.0)] {
            code.add(43, &[FLOAT, constant, value.to_bits()]); // OpConstant
        }
        code
    }

    const INPUT: u32 = 1;
    const OUTPUT: u32 = 3;
    const LOCATION: u32 = 30;
    const BUILT_IN: u32 = 11;

    fn finish(mut code: Code) -> Vec<u32> {
        code.add(253, &[]); // OpReturn
        code.add(56, &[]); // OpFunctionEnd
        code.0
    }

    /// `gl_Position = vec4(position, 0, 1); passed = color;`
    pub fn vertex() -> Vec<u32> {
        let mut code = start(
            VERTEX,
            &[POSITION, COLOR, RESULT, PASSED],
            &[
                [POSITION, LOCATION, 0],
                [COLOR, LOCATION, 1],
                [RESULT, BUILT_IN, 0],
                [PASSED, LOCATION, 0],
            ],
        );
        for (pointer, variable, class) in [
            (IN_VEC2, POSITION, INPUT),
            (IN_VEC3, COLOR, INPUT),
            (OUT_VEC4, RESULT, OUTPUT),
            (OUT_VEC3, PASSED, OUTPUT),
        ] {
            code.add(59, &[pointer, variable, class]); // OpVariable
        }
        let [label, position, color, x, y, result] = [0, 1, 2, 3, 4, 5].map(|n| FREE + n);
        code.add(54, &[VOID, MAIN, 0, FUNCTION]); // OpFunction
        code.add(248, &[label]); // OpLabel
        code.add(61, &[VEC2, position, POSITION]); // OpLoad
        code.add(61, &[VEC3, color, COLOR]);
        code.add(81, &[FLOAT, x, position, 0]); // OpCompositeExtract
        code.add(81, &[FLOAT, y, position, 1]);
        code.add(80, &[VEC4, result, x, y, ZERO, ONE]); // OpCompositeConstruct
        code.add(62, &[RESULT, result]); // OpStore
        code.add(62, &[PASSED, color]);
        finish(code)
    }

    /// `result = vec4(color, 1);`
    pub fn fragment() -> Vec<u32> {
        let mut code = start(
            FRAGMENT,
            &[COLOR, RESULT],
            &[[COLOR, LOCATION, 0], [RESULT, LOCATION, 0]],
        );
        code.add(59, &[IN_VEC3, COLOR, INPUT]); // OpVariable
        code.add(59, &[OUT_VEC4, RESULT, OUTPUT]);
        let [label, color, result] = [0, 1, 2].map(|n| FREE + n);
        code.add(54, &[VOID, MAIN, 0, FUNCTION]); // OpFunction
        code.add(248, &[label]); // OpLabel
        code.add(61, &[VEC3, color, COLOR]); // OpLoad
        code.add(80, &[VEC4, result, color, ONE]); // OpCompositeConstruct
        code.add(62, &[RESULT, result]); // OpStore
        finish(code)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn entry() -> Result<Entry> {
    // SAFETY: the texts end in a null, and the function has the type Vulkan states.
    unsafe {
        let library = LoadLibraryW(wide("vulkan-1.dll").as_ptr());
        if library == 0 {
            return Err("no hay Vulkan: falta vulkan-1.dll".into());
        }
        let address = GetProcAddress(library, c"vkGetInstanceProcAddr".as_ptr().cast());
        if address.is_null() {
            return Err("vulkan-1.dll no tiene vkGetInstanceProcAddr".into());
        }
        Ok(Entry::from_static_fn(ash::StaticFn {
            get_instance_proc_addr: std::mem::transmute::<
                *const c_void,
                vk::PFN_vkGetInstanceProcAddr,
            >(address),
        }))
    }
}

/// Everything needed to draw the triangle in an image of a given format.
struct Renderer {
    instance: Instance,
    physical: vk::PhysicalDevice,
    device: Device,
    queue: vk::Queue,
    commands: vk::CommandBuffer,
    pass: vk::RenderPass,
    pipeline: vk::Pipeline,
    vertices: vk::Buffer,
    /// The vertices, visible to the program.
    mapped: *mut Vertex,
}

impl Renderer {
    /// `last` is how the image must be left when drawing ends.
    unsafe fn new(
        instance: Instance,
        extensions: &[*const i8],
        format: impl FnOnce(vk::PhysicalDevice) -> Result<vk::Format>,
        last: vk::ImageLayout,
    ) -> Result<Self> {
        unsafe {
            let all = instance.enumerate_physical_devices()?;
            let physical = *all.first().ok_or("Vulkan no ofrece ningún dispositivo")?;
            let families = instance.get_physical_device_queue_family_properties(physical);
            let draws = |family: &vk::QueueFamilyProperties| {
                family.queue_flags.contains(vk::QueueFlags::GRAPHICS)
            };
            let family = families.iter().position(draws).ok_or("no sabe dibujar")? as u32;
            let queues = [vk::DeviceQueueCreateInfo::default()
                .queue_family_index(family)
                .queue_priorities(&[1.0])];
            let info = vk::DeviceCreateInfo::default()
                .queue_create_infos(&queues)
                .enabled_extension_names(extensions);
            let device = instance.create_device(physical, &info, None)?;
            let queue = device.get_device_queue(family, 0);
            let info = vk::CommandPoolCreateInfo::default()
                .queue_family_index(family)
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
            let pool = device.create_command_pool(&info, None)?;
            let info = vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .command_buffer_count(1);
            let commands = device.allocate_command_buffers(&info)?[0];

            let pass = render_pass(&device, format(physical)?, last)?;
            let pipeline = pipeline(&device, pass)?;
            let size = size_of::<[Vertex; 3]>() as u64;
            let usage = vk::BufferUsageFlags::VERTEX_BUFFER;
            let (vertices, memory) = buffer(&instance, physical, &device, size, usage)?;
            let mapped = device.map_memory(memory, 0, size, vk::MemoryMapFlags::empty())?;
            Ok(Self {
                instance,
                physical,
                device,
                queue,
                commands,
                pass,
                pipeline,
                vertices,
                mapped: mapped.cast(),
            })
        }
    }

    /// Places the triangle rotated by an angle, without distorting it in an elongated image.
    unsafe fn place(&self, angle: f32, size: vk::Extent2D) {
        let (width, height) = (size.width as f32, size.height as f32);
        let shortest = width.min(height);
        for (index, color) in COLORS.into_iter().enumerate() {
            let angle = angle + index as f32 * std::f32::consts::TAU / 3.0;
            let position = [
                0.8 * angle.sin() * shortest / width,
                -0.8 * angle.cos() * shortest / height,
            ];
            unsafe { self.mapped.add(index).write(Vertex { position, color }) };
        }
    }

    unsafe fn framebuffer(
        &self,
        image: vk::Image,
        format: vk::Format,
        size: vk::Extent2D,
    ) -> Result<(vk::ImageView, vk::Framebuffer)> {
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1),
            );
        unsafe {
            let views = [self.device.create_image_view(&info, None)?];
            let info = vk::FramebufferCreateInfo::default()
                .render_pass(self.pass)
                .attachments(&views)
                .width(size.width)
                .height(size.height)
                .layers(1);
            Ok((views[0], self.device.create_framebuffer(&info, None)?))
        }
    }

    /// Records the drawing commands. `after` can add more.
    unsafe fn record(
        &self,
        target: vk::Framebuffer,
        size: vk::Extent2D,
        after: impl FnOnce(vk::CommandBuffer),
    ) -> Result {
        let (device, commands) = (&self.device, self.commands);
        let area = vk::Rect2D::default().extent(size);
        let clear = [vk::ClearValue {
            color: vk::ClearColorValue {
                float32: BACKGROUND,
            },
        }];
        let begin = vk::RenderPassBeginInfo::default()
            .render_pass(self.pass)
            .framebuffer(target)
            .render_area(area)
            .clear_values(&clear);
        let viewport = vk::Viewport::default()
            .width(size.width as f32)
            .height(size.height as f32)
            .max_depth(1.0);
        unsafe {
            device.begin_command_buffer(commands, &vk::CommandBufferBeginInfo::default())?;
            device.cmd_begin_render_pass(commands, &begin, vk::SubpassContents::INLINE);
            let point = vk::PipelineBindPoint::GRAPHICS;
            device.cmd_bind_pipeline(commands, point, self.pipeline);
            device.cmd_set_viewport(commands, 0, &[viewport]);
            device.cmd_set_scissor(commands, 0, &[area]);
            device.cmd_bind_vertex_buffers(commands, 0, &[self.vertices], &[0]);
            device.cmd_draw(commands, 3, 1, 0, 0);
            device.cmd_end_render_pass(commands);
            after(commands);
            device.end_command_buffer(commands)?;
        }
        Ok(())
    }
}

unsafe fn render_pass(
    device: &Device,
    format: vk::Format,
    last: vk::ImageLayout,
) -> Result<vk::RenderPass> {
    let attachments = [vk::AttachmentDescription::default()
        .format(format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .final_layout(last)];
    let colors =
        [vk::AttachmentReference::default().layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
    let passes = [vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&colors)];
    // The image is waited for before drawing, and finished before copying it.
    let output = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
    let write = vk::AccessFlags::COLOR_ATTACHMENT_WRITE;
    let dependencies = [
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(output)
            .dst_stage_mask(output)
            .dst_access_mask(write),
        vk::SubpassDependency::default()
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(output)
            .src_access_mask(write)
            .dst_stage_mask(vk::PipelineStageFlags::TRANSFER)
            .dst_access_mask(vk::AccessFlags::TRANSFER_READ),
    ];
    let info = vk::RenderPassCreateInfo::default()
        .attachments(&attachments)
        .subpasses(&passes)
        .dependencies(&dependencies);
    Ok(unsafe { device.create_render_pass(&info, None)? })
}

unsafe fn pipeline(device: &Device, pass: vk::RenderPass) -> Result<vk::Pipeline> {
    let module = |code: Vec<u32>| {
        let info = vk::ShaderModuleCreateInfo::default().code(&code);
        // SAFETY: `code` is valid during the call.
        unsafe { device.create_shader_module(&info, None) }
    };
    let stage = |flag, module| {
        vk::PipelineShaderStageCreateInfo::default()
            .stage(flag)
            .module(module)
            .name(c"main")
    };
    let stages = [
        stage(vk::ShaderStageFlags::VERTEX, module(shader::vertex())?),
        stage(vk::ShaderStageFlags::FRAGMENT, module(shader::fragment())?),
    ];
    let bindings = [vk::VertexInputBindingDescription::default()
        .stride(size_of::<Vertex>() as u32)
        .input_rate(vk::VertexInputRate::VERTEX)];
    let attributes = [
        vk::VertexInputAttributeDescription::default().format(vk::Format::R32G32_SFLOAT),
        vk::VertexInputAttributeDescription::default()
            .location(1)
            .format(vk::Format::R32G32B32_SFLOAT)
            .offset(std::mem::offset_of!(Vertex, color) as u32),
    ];
    let input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attributes);
    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.0);
    let samples = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let blend = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend);
    let states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
    // SAFETY: everything the structures point to is valid during the calls.
    unsafe {
        let layout =
            device.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default(), None)?;
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(layout)
            .render_pass(pass);
        let made = device.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None);
        Ok(made.map_err(|(_, error)| error)?[0])
    }
}

/// Memory of a type that supports `needs` and has those properties.
unsafe fn allocate(
    instance: &Instance,
    physical: vk::PhysicalDevice,
    device: &Device,
    needs: vk::MemoryRequirements,
    properties: vk::MemoryPropertyFlags,
) -> Result<vk::DeviceMemory> {
    unsafe {
        let memory = instance.get_physical_device_memory_properties(physical);
        let kind = memory.memory_types_as_slice().iter().enumerate();
        let mut kind = kind.filter(|(index, kind)| {
            needs.memory_type_bits & 1 << index != 0 && kind.property_flags.contains(properties)
        });
        let (kind, _) = kind
            .next()
            .ok_or("no hay memoria del tipo que hace falta")?;
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(kind as u32);
        Ok(device.allocate_memory(&info, None)?)
    }
}

unsafe fn buffer(
    instance: &Instance,
    physical: vk::PhysicalDevice,
    device: &Device,
    size: u64,
    usage: vk::BufferUsageFlags,
) -> Result<(vk::Buffer, vk::DeviceMemory)> {
    let info = vk::BufferCreateInfo::default().size(size).usage(usage);
    let visible = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
    unsafe {
        let buffer = device.create_buffer(&info, None)?;
        let needs = device.get_buffer_memory_requirements(buffer);
        let memory = allocate(instance, physical, device, needs, visible)?;
        device.bind_buffer_memory(buffer, memory, 0)?;
        Ok((buffer, memory))
    }
}

unsafe fn instance(entry: &Entry, extensions: &[*const i8]) -> Result<Instance> {
    let application = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_0);
    let info = vk::InstanceCreateInfo::default()
        .application_info(&application)
        .enabled_extension_names(extensions);
    Ok(unsafe { entry.create_instance(&info, None)? })
}

/// Draws into an image that is not seen, copies it to memory and describes it.
unsafe fn compare() -> Result {
    const SIZE: vk::Extent2D = vk::Extent2D {
        width: 64,
        height: 48,
    };
    const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
    unsafe {
        let entry = entry()?;
        let instance = instance(&entry, &[])?;
        let last = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
        let renderer = Renderer::new(instance, &[], |_| Ok(FORMAT), last)?;
        let Renderer {
            instance,
            physical,
            device,
            ..
        } = &renderer;
        let properties = instance.get_physical_device_properties(*physical);
        let name = CStr::from_ptr(properties.device_name.as_ptr()).to_string_lossy();
        // After the name come the compiler and the processor.
        println!("dispositivo: {}", name.split(' ').next().unwrap_or(&name));
        println!(
            "por software: {}",
            properties.device_type == vk::PhysicalDeviceType::CPU
        );

        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(FORMAT)
            .extent(SIZE.into())
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC);
        let image = device.create_image(&info, None)?;
        let needs = device.get_image_memory_requirements(image);
        let local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
        let memory = allocate(instance, *physical, device, needs, local)?;
        device.bind_image_memory(image, memory, 0)?;
        let bytes = (SIZE.width * SIZE.height * 4) as u64;
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let (copy, memory) = buffer(instance, *physical, device, bytes, usage)?;

        renderer.place(0.0, SIZE);
        let (_, target) = renderer.framebuffer(image, FORMAT, SIZE)?;
        renderer.record(target, SIZE, |commands| {
            let region = vk::BufferImageCopy::default()
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .layer_count(1),
                )
                .image_extent(SIZE.into());
            device.cmd_copy_image_to_buffer(commands, image, last, copy, &[region]);
        })?;
        let commands = [renderer.commands];
        let work = [vk::SubmitInfo::default().command_buffers(&commands)];
        let fence = device.create_fence(&vk::FenceCreateInfo::default(), None)?;
        device.queue_submit(renderer.queue, &work, fence)?;
        device.wait_for_fences(&[fence], true, u64::MAX)?;

        let mapped = device.map_memory(memory, 0, bytes, vk::MemoryMapFlags::empty())?;
        let pixels = std::slice::from_raw_parts(mapped.cast::<[u8; 4]>(), bytes as usize / 4);
        describe(pixels, SIZE.width as usize);
        device.device_wait_idle()?;
        // The rest is freed by the end of the process.
        device.destroy_device(None);
        instance.destroy_instance(None);
    }
    println!("triángulo dibujado");
    Ok(())
}

/// The dominant color at each point, one out of two in both directions, and then a few with their
/// values, rounded: the last decimal depends on the processor.
fn describe(pixels: &[[u8; 4]], width: usize) {
    for row in pixels.chunks_exact(width).step_by(2) {
        let letter = |&[r, g, b, _]: &[u8; 4]| match () {
            () if [r, g, b] == [0, 0, 51] => '·',
            () if r >= g && r >= b => 'R',
            () if g >= b => 'V',
            () => 'A',
        };
        println!("{}", row.iter().step_by(2).map(letter).collect::<String>());
    }
    for (x, y) in [(0, 0), (32, 8), (32, 24), (32, 30), (24, 30), (40, 30)] {
        let color = pixels[y * width + x].map(|part| (part as u16 + 4) / 8 * 8);
        println!("({x}, {y}): {color:?}");
    }
}

static CLOSED: AtomicBool = AtomicBool::new(false);
static RESIZED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn procedure(window: Handle, message: u32, w: usize, l: isize) -> isize {
    const DESTROY: u32 = 2;
    const SIZE: u32 = 5;
    match message {
        DESTROY => {
            CLOSED.store(true, Relaxed);
            unsafe { PostQuitMessage(0) };
            return 0;
        }
        SIZE => RESIZED.store(true, Relaxed),
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Without a size, it covers the whole screen and has no pointer.
unsafe fn create_window(size: Option<(i32, i32)>) -> Result<(Handle, Handle)> {
    const OVERLAPPED_WINDOW: u32 = 0x00CF_0000;
    const VISIBLE: u32 = 0x1000_0000;
    const POPUP: u32 = 0x8000_0000;
    const ARROW: usize = 32512;
    unsafe {
        let own = GetModuleHandleW(ptr::null());
        let name = wide("triangulo");
        let class = Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: own,
            icon: 0,
            cursor: size.map_or(0, |_| LoadCursorW(0, ARROW)),
            background: 0,
            menu: ptr::null(),
            name: name.as_ptr(),
        };
        RegisterClassW(&class);
        let (style, place, area) = match size {
            Some((width, height)) => {
                let mut area = [0, 0, width, height];
                AdjustWindowRectEx(&mut area, OVERLAPPED_WINDOW, 0, 0);
                (OVERLAPPED_WINDOW, 50, area)
            }
            None => {
                ShowCursor(0);
                (POPUP, 0, [0, 0, GetSystemMetrics(0), GetSystemMetrics(1)])
            }
        };
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("Triángulo con Vulkan").as_ptr(),
            style | VISIBLE,
            place,
            place,
            area[2] - area[0],
            area[3] - area[1],
            0,
            0,
            own,
            ptr::null(),
        );
        match window {
            0 => Err("no se ha podido crear la ventana".into()),
            _ => Ok((own, window)),
        }
    }
}

/// The images that take turns in the window, and what to draw on in each.
struct Chain {
    handle: vk::SwapchainKHR,
    size: vk::Extent2D,
    targets: Vec<(vk::ImageView, vk::Framebuffer)>,
    /// Signal that each image has been drawn.
    drawn: Vec<vk::Semaphore>,
}

/// Draws in the window until it is closed, or on the whole screen for a few seconds.
unsafe fn show(covers_all: bool) -> Result {
    const LONGEST: f32 = 10.0;
    unsafe {
        let entry = entry()?;
        let names = [
            khr::surface::NAME.as_ptr(),
            khr::win32_surface::NAME.as_ptr(),
        ];
        let instance = instance(&entry, &names)?;
        let (own, window) = create_window((!covers_all).then_some((400, 300)))?;
        let info = vk::Win32SurfaceCreateInfoKHR::default()
            .hinstance(own)
            .hwnd(window);
        let surface = khr::win32_surface::Instance::new(&entry, &instance)
            .create_win32_surface(&info, None)?;
        let surfaces = khr::surface::Instance::new(&entry, &instance);
        let mut format = vk::SurfaceFormatKHR::default();
        let choose = |physical| {
            // The first one will do, unless there is one of those that do not change the colors.
            let all = surfaces.get_physical_device_surface_formats(physical, surface)?;
            let plain = |found: &&vk::SurfaceFormatKHR| found.format == vk::Format::B8G8R8A8_UNORM;
            let found = all.iter().find(plain).or(all.first());
            format = *found.ok_or("la ventana no admite ningún formato")?;
            Ok(format.format)
        };
        let last = vk::ImageLayout::PRESENT_SRC_KHR;
        let names = [khr::swapchain::NAME.as_ptr()];
        let renderer = Renderer::new(instance, &names, choose, last)?;
        let device = &renderer.device;
        let swapchains = khr::swapchain::Device::new(&renderer.instance, device);

        let plain = vk::SemaphoreCreateInfo::default();
        let ready = device.create_semaphore(&plain, None)?;
        let info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
        let done = device.create_fence(&info, None)?;

        let release = |chain: Option<Chain>| -> Result {
            device.device_wait_idle()?;
            let Some(chain) = chain else { return Ok(()) };
            for (view, target) in chain.targets {
                device.destroy_framebuffer(target, None);
                device.destroy_image_view(view, None);
            }
            for semaphore in chain.drawn {
                device.destroy_semaphore(semaphore, None);
            }
            swapchains.destroy_swapchain(chain.handle, None);
            Ok(())
        };
        // `None` if the window has no room to draw, as when it is minimized.
        let create = || -> Result<Option<Chain>> {
            let limits =
                surfaces.get_physical_device_surface_capabilities(renderer.physical, surface)?;
            let size = limits.current_extent;
            if size.width == 0 || size.height == 0 {
                return Ok(None);
            }
            let count = limits.min_image_count.max(2);
            let info = vk::SwapchainCreateInfoKHR::default()
                .surface(surface)
                .min_image_count(count)
                .image_format(format.format)
                .image_color_space(format.color_space)
                .image_extent(size)
                .image_array_layers(1)
                .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
                .pre_transform(limits.current_transform)
                .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                .present_mode(vk::PresentModeKHR::FIFO)
                .clipped(true);
            let handle = swapchains.create_swapchain(&info, None)?;
            let images = swapchains.get_swapchain_images(handle)?;
            let targets = images
                .iter()
                .map(|&image| renderer.framebuffer(image, format.format, size));
            let drawn = images.iter().map(|_| device.create_semaphore(&plain, None));
            Ok(Some(Chain {
                handle,
                size,
                targets: targets.collect::<Result<_>>()?,
                drawn: drawn.collect::<std::result::Result<_, _>>()?,
            }))
        };

        let mut chain = create()?;
        let mut announced = vk::Extent2D::default();
        let start = std::time::Instant::now();
        let mut frames = 0;
        loop {
            const REMOVE: u32 = 1;
            let mut message = Message::default();
            while PeekMessageW(&mut message, 0, 0, 0, REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            let is_over = covers_all && start.elapsed().as_secs_f32() > LONGEST;
            if is_over || CLOSED.load(Relaxed) {
                break;
            }
            if RESIZED.swap(false, Relaxed) {
                release(chain.take())?;
                chain = create()?;
            }
            let Some(Chain {
                handle,
                size,
                targets,
                drawn,
            }) = &chain
            else {
                std::thread::sleep(std::time::Duration::from_millis(50));
                continue;
            };

            device.wait_for_fences(&[done], true, u64::MAX)?;
            let index =
                match swapchains.acquire_next_image(*handle, u64::MAX, ready, vk::Fence::null()) {
                    Ok((index, _)) => index,
                    Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                        RESIZED.store(true, Relaxed);
                        continue;
                    }
                    Err(error) => return Err(error.into()),
                };
            device.reset_fences(&[done])?;
            renderer.place(start.elapsed().as_secs_f32(), *size);
            renderer.record(targets[index as usize].1, *size, |_| {})?;
            let (commands, wait) = ([renderer.commands], [ready]);
            let signal = [drawn[index as usize]];
            let work = [vk::SubmitInfo::default()
                .command_buffers(&commands)
                .wait_semaphores(&wait)
                .wait_dst_stage_mask(&[vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT])
                .signal_semaphores(&signal)];
            device.queue_submit(renderer.queue, &work, done)?;
            let (chains, images) = ([*handle], [index]);
            let info = vk::PresentInfoKHR::default()
                .wait_semaphores(&signal)
                .swapchains(&chains)
                .image_indices(&images);
            match swapchains.queue_present(renderer.queue, &info) {
                Ok(_) => {}
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => RESIZED.store(true, Relaxed),
                Err(error) => return Err(error.into()),
            }
            frames += 1;
            if announced != *size {
                announced = *size;
                println!("en pantalla: {}x{}", size.width, size.height);
            }
        }
        let rate = frames as f32 / start.elapsed().as_secs_f32();
        println!("ventana cerrada: {frames} fotogramas, {rate:.1} por segundo");
        release(chain)?;
    }
    Ok(())
}

fn main() -> Result {
    // SAFETY: each call to Vulkan receives live objects and complete structures.
    unsafe {
        match std::env::args().nth(1).as_deref() {
            Some("compare") => compare(),
            Some("screen") => show(true),
            _ => show(false),
        }
    }
}
