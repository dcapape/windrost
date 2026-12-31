//! One triangle with OpenGL 3.3. With `compare`, it draws it in memory and describes the result,
//! which must be the same on Windows and on windrost. With nothing, it spins it in a window.
//!
//! The `opengl32.dll` of windrost is that of Mesa, which draws with the CPU.

use std::error::Error;
use std::ffi::{CStr, c_char, c_void};
use std::mem::{offset_of, transmute_copy};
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

/// `PIXELFORMATDESCRIPTOR`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PixelFormat {
    size: u16,
    version: u16,
    flags: u32,
    kind: u8,
    color_bits: u8,
    /// The bits of each color and where they start, and those of the accumulation buffer.
    colors: [u8; 13],
    depth_bits: u8,
    stencil_bits: u8,
    others: [u8; 3],
    masks: [u32; 3],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const c_char) -> *const c_void;
    fn LoadLibraryW(name: *const u16) -> Handle;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn ChoosePixelFormat(context: Handle, wanted: *const PixelFormat) -> i32;
    fn DescribePixelFormat(context: Handle, format: i32, size: u32, f: *mut PixelFormat) -> i32;
    fn GetPixelFormat(context: Handle) -> i32;
    fn SetPixelFormat(context: Handle, format: i32, description: *const PixelFormat) -> i32;
    fn SwapBuffers(context: Handle) -> i32;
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
    fn GetClientRect(window: Handle, area: *mut [i32; 4]) -> i32;
    fn GetDC(window: Handle) -> Handle;
    fn LoadCursorW(instance: Handle, name: usize) -> Handle;
    fn PeekMessageW(m: *mut Message, window: Handle, first: u32, last: u32, how: u32) -> i32;
    fn PostQuitMessage(code: i32);
    fn RegisterClassW(class: *const Class) -> u16;
    fn TranslateMessage(message: *const Message) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The functions of `opengl32.dll` that are used. Those later than OpenGL 1.1 are requested from
/// `wglGetProcAddress`, which only gives them once there is a context in use.
macro_rules! functions {
    ($name:ident { $($function:ident($($kind:ty),*) $(-> $result:ty)?;)* }) => {
        #[allow(non_snake_case)]
        struct $name { $($function: unsafe extern "system" fn($($kind),*) $(-> $result)?,)* }

        impl $name {
            unsafe fn load(find: impl Fn(&CStr) -> *const c_void) -> Result<Self> {
                Ok(Self { $($function: {
                    let name = concat!(stringify!($function), "\0");
                    let address = find(CStr::from_bytes_with_nul(name.as_bytes())?);
                    if address.is_null() {
                        return Err(concat!("falta ", stringify!($function)).into());
                    }
                    // SAFETY: it is a function with those parameters.
                    unsafe { transmute_copy(&address) }
                },)* })
            }
        }
    };
}

functions! { Wgl {
    wglCreateContext(Handle) -> Handle;
    wglDeleteContext(Handle) -> i32;
    wglGetCurrentContext() -> Handle;
    wglGetProcAddress(*const c_char) -> *const c_void;
    wglMakeCurrent(Handle, Handle) -> i32;
} }

functions! { Modern {
    wglCreateContextAttribsARB(Handle, Handle, *const i32) -> Handle;
} }

functions! { Gl {
    glAttachShader(u32, u32);
    glBindBuffer(u32, u32);
    glBindFramebuffer(u32, u32);
    glBindRenderbuffer(u32, u32);
    glBindVertexArray(u32);
    glBufferData(u32, isize, *const c_void, u32);
    glCheckFramebufferStatus(u32) -> u32;
    glClear(u32);
    glClearColor(f32, f32, f32, f32);
    glCompileShader(u32);
    glCreateProgram() -> u32;
    glCreateShader(u32) -> u32;
    glDrawArrays(u32, i32, i32);
    glEnableVertexAttribArray(u32);
    glFramebufferRenderbuffer(u32, u32, u32, u32);
    glGenBuffers(i32, *mut u32);
    glGenFramebuffers(i32, *mut u32);
    glGenRenderbuffers(i32, *mut u32);
    glGenVertexArrays(i32, *mut u32);
    glGetError() -> u32;
    glGetProgramiv(u32, u32, *mut i32);
    glGetShaderInfoLog(u32, i32, *mut i32, *mut u8);
    glGetShaderiv(u32, u32, *mut i32);
    glGetString(u32) -> *const c_char;
    glGetUniformLocation(u32, *const c_char) -> i32;
    glLinkProgram(u32);
    glReadPixels(i32, i32, i32, i32, u32, u32, *mut c_void);
    glRenderbufferStorage(u32, u32, i32, i32);
    glShaderSource(u32, i32, *const *const c_char, *const i32);
    glUniform1f(i32, f32);
    glUniform2f(i32, f32, f32);
    glUseProgram(u32);
    glVertexAttribPointer(u32, i32, u32, u8, i32, *const c_void);
    glViewport(i32, i32, i32, i32);
} }

/// A vertex: where it is, in turns from the top, and its color.
#[repr(C)]
struct Vertex {
    turn: f32,
    color: [f32; 3],
}

const VERTICES: [Vertex; 3] = [
    Vertex {
        turn: 0.0,
        color: [1.0, 0.0, 0.0],
    },
    Vertex {
        turn: 1.0 / 3.0,
        color: [0.0, 1.0, 0.0],
    },
    Vertex {
        turn: 2.0 / 3.0,
        color: [0.0, 0.0, 1.0],
    },
];

const VERTEX_SHADER: &CStr = c"#version 330 core
layout(location = 0) in float turn;
layout(location = 1) in vec3 color;
uniform float angle;
uniform vec2 scale;
out vec3 passed;
void main() {
    float place = angle + turn * 6.28318530718;
    gl_Position = vec4(vec2(sin(place), cos(place)) * scale, 0.0, 1.0);
    passed = color;
}
";
const FRAGMENT_SHADER: &CStr = c"#version 330 core
in vec3 passed;
out vec4 result;
void main() {
    result = vec4(passed, 1.0);
}
";

const FLOAT: u32 = 0x1406;

/// A window ready to draw with OpenGL, with the triangle prepared.
struct Renderer {
    wgl: Wgl,
    gl: Gl,
    device: Handle,
    context: Handle,
    angle: i32,
    scale: i32,
}

impl Renderer {
    /// `log` reports how far it has got.
    unsafe fn new(window: Handle, log: bool) -> Result<Self> {
        let say = |what: &str, value: &dyn std::fmt::Display| {
            if log {
                println!("{what}: {value}");
            }
        };
        unsafe {
            let library = LoadLibraryW(wide("opengl32.dll").as_ptr());
            if library == 0 {
                let error = std::io::Error::last_os_error();
                return Err(format!("no se puede cargar opengl32.dll: {error}").into());
            }
            let wgl = Wgl::load(|name| GetProcAddress(library, name.as_ptr()))?;
            let device = GetDC(window);
            say("formato antes de elegir", &GetPixelFormat(device));
            let format = choose_format(device, log)?;

            // Asking for a version takes a function that is only given with a context.
            let old = (wgl.wglCreateContext)(device);
            if old == 0 || (wgl.wglMakeCurrent)(device, old) == 0 {
                return Err("no se ha podido crear el contexto".into());
            }
            let find = |name: &CStr| {
                let address = (wgl.wglGetProcAddress)(name.as_ptr());
                if address.is_null() {
                    GetProcAddress(library, name.as_ptr())
                } else {
                    address
                }
            };
            let modern = Modern::load(find)?;
            const MAJOR: i32 = 0x2091;
            const MINOR: i32 = 0x2092;
            const PROFILE: i32 = 0x9126;
            const CORE: i32 = 1;
            let wanted = [MAJOR, 3, MINOR, 3, PROFILE, CORE, 0];
            let context = (modern.wglCreateContextAttribsARB)(device, 0, wanted.as_ptr());
            if context == 0 || (wgl.wglMakeCurrent)(device, context) == 0 {
                return Err("no hay OpenGL 3.3".into());
            }
            say("borrado el primero", &(wgl.wglDeleteContext)(old));
            say("en uso", &((wgl.wglGetCurrentContext)() == context));
            say("mismo formato", &(GetPixelFormat(device) == format));

            let gl = Gl::load(find)?;
            let text = |name| CStr::from_ptr((gl.glGetString)(name)).to_string_lossy();
            say("versión", &text(0x1F02));
            // After the name come the compiler and the width the processor computes with.
            let renderer = text(0x1F01);
            say("dibuja", &renderer.split(' ').next().unwrap_or(&renderer));

            let program = program(&gl)?;
            let mut buffers = [0; 2];
            (gl.glGenVertexArrays)(1, &mut buffers[0]);
            (gl.glBindVertexArray)(buffers[0]);
            (gl.glGenBuffers)(1, &mut buffers[1]);
            const ARRAY: u32 = 0x8892;
            const STATIC_DRAW: u32 = 0x88E4;
            (gl.glBindBuffer)(ARRAY, buffers[1]);
            let size = size_of_val(&VERTICES) as isize;
            (gl.glBufferData)(ARRAY, size, VERTICES.as_ptr().cast(), STATIC_DRAW);
            let stride = size_of::<Vertex>() as i32;
            for (index, count, offset) in [
                (0, 1, offset_of!(Vertex, turn)),
                (1, 3, offset_of!(Vertex, color)),
            ] {
                let offset = ptr::without_provenance(offset);
                (gl.glVertexAttribPointer)(index, count, FLOAT, 0, stride, offset);
                (gl.glEnableVertexAttribArray)(index);
            }
            let angle = (gl.glGetUniformLocation)(program, c"angle".as_ptr());
            let scale = (gl.glGetUniformLocation)(program, c"scale".as_ptr());
            Ok(Self {
                wgl,
                gl,
                device,
                context,
                angle,
                scale,
            })
        }
    }

    /// Draws the triangle rotated by an angle, without distorting it in an elongated image.
    unsafe fn draw(&self, angle: f32, [width, height]: [i32; 2]) -> Result {
        const COLOR: u32 = 0x4000;
        const TRIANGLES: u32 = 4;
        let gl = &self.gl;
        let shortest = 0.8 * width.min(height) as f32;
        unsafe {
            (gl.glViewport)(0, 0, width, height);
            (gl.glClearColor)(0.0, 0.0, 0.2, 1.0);
            (gl.glClear)(COLOR);
            (gl.glUniform1f)(self.angle, angle);
            (gl.glUniform2f)(
                self.scale,
                shortest / width as f32,
                shortest / height as f32,
            );
            (gl.glDrawArrays)(TRIANGLES, 0, 3);
            match (gl.glGetError)() {
                0 => Ok(()),
                error => Err(format!("OpenGL da el error {error:#x}").into()),
            }
        }
    }

    unsafe fn close(self) {
        unsafe {
            (self.wgl.wglMakeCurrent)(0, 0);
            (self.wgl.wglDeleteContext)(self.context);
        }
    }
}

/// Asks `gdi32.dll` for a 32-bit format with two images, the one seen and the one being drawn, and
/// sets it on the window.
unsafe fn choose_format(device: Handle, log: bool) -> Result<i32> {
    const DOUBLE: u32 = 1;
    const WINDOW: u32 = 4;
    const OPENGL: u32 = 0x20;
    const SIZE: u16 = size_of::<PixelFormat>() as u16;
    let wanted = PixelFormat {
        size: SIZE,
        version: 1,
        flags: DOUBLE | WINDOW | OPENGL,
        color_bits: 32,
        depth_bits: 24,
        stencil_bits: 8,
        ..PixelFormat::default()
    };
    unsafe {
        let format = ChoosePixelFormat(device, &wanted);
        if format == 0 {
            return Err("no hay ningún formato para OpenGL".into());
        }
        let mut found = PixelFormat::default();
        let count = DescribePixelFormat(device, format, SIZE.into(), &mut found);
        if SetPixelFormat(device, format, &found) == 0 {
            return Err("la ventana no admite el formato".into());
        }
        if log {
            println!("el formato existe: {}", (1..=count).contains(&format));
            println!(
                "formato: {} bits, {} de profundidad, dos imágenes: {}",
                found.color_bits,
                found.depth_bits,
                found.flags & DOUBLE != 0,
            );
            let other = if format == 1 { 2 } else { 1 };
            println!(
                "otra vez el mismo: {}, otro distinto: {}",
                SetPixelFormat(device, format, &found),
                SetPixelFormat(device, other, &found),
            );
        }
        Ok(format)
    }
}

unsafe fn program(gl: &Gl) -> Result<u32> {
    const COMPILED: u32 = 0x8B81;
    const LINKED: u32 = 0x8B82;
    unsafe {
        let program = (gl.glCreateProgram)();
        for (kind, source) in [(0x8B31, VERTEX_SHADER), (0x8B30, FRAGMENT_SHADER)] {
            let shader = (gl.glCreateShader)(kind);
            (gl.glShaderSource)(shader, 1, &source.as_ptr(), ptr::null());
            (gl.glCompileShader)(shader);
            let mut good = 0;
            (gl.glGetShaderiv)(shader, COMPILED, &mut good);
            if good == 0 {
                let (mut text, mut length) = ([0; 1024], 0);
                let size = text.len() as i32;
                (gl.glGetShaderInfoLog)(shader, size, &mut length, text.as_mut_ptr());
                let text = String::from_utf8_lossy(&text[..length as usize]);
                return Err(format!("el shader no compila: {text}").into());
            }
            (gl.glAttachShader)(program, shader);
        }
        (gl.glLinkProgram)(program);
        let mut good = 0;
        (gl.glGetProgramiv)(program, LINKED, &mut good);
        if good == 0 {
            return Err("los shaders no encajan".into());
        }
        (gl.glUseProgram)(program);
        Ok(program)
    }
}

/// Draws into an image that is not seen, copies it to memory and describes it.
unsafe fn compare() -> Result {
    const SIZE: [i32; 2] = [64, 48];
    const FRAMEBUFFER: u32 = 0x8D40;
    const RENDERBUFFER: u32 = 0x8D41;
    const COLOR: u32 = 0x8CE0;
    const COMPLETE: u32 = 0x8CD5;
    const RGBA: u32 = 0x1908;
    const RGBA8: u32 = 0x8058;
    const BYTES: u32 = 0x1401;
    unsafe {
        let renderer = Renderer::new(create_window(SIZE, false)?, true)?;
        let gl = &renderer.gl;
        let mut target = [0; 2];
        (gl.glGenFramebuffers)(1, &mut target[0]);
        (gl.glBindFramebuffer)(FRAMEBUFFER, target[0]);
        (gl.glGenRenderbuffers)(1, &mut target[1]);
        (gl.glBindRenderbuffer)(RENDERBUFFER, target[1]);
        (gl.glRenderbufferStorage)(RENDERBUFFER, RGBA8, SIZE[0], SIZE[1]);
        (gl.glFramebufferRenderbuffer)(FRAMEBUFFER, COLOR, RENDERBUFFER, target[1]);
        if (gl.glCheckFramebufferStatus)(FRAMEBUFFER) != COMPLETE {
            return Err("no se puede dibujar en memoria".into());
        }
        renderer.draw(0.0, SIZE)?;
        let [width, height] = SIZE;
        let mut pixels = vec![[0_u8; 4]; (width * height) as usize];
        let data = pixels.as_mut_ptr().cast();
        (gl.glReadPixels)(0, 0, width, height, RGBA, BYTES, data);
        // The first row is the bottom one.
        let rows = pixels.chunks_exact(width as usize).rev();
        describe(&rows.flatten().copied().collect::<Vec<_>>(), width as usize);
        renderer.close();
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

unsafe extern "system" fn procedure(window: Handle, message: u32, w: usize, l: isize) -> isize {
    const DESTROY: u32 = 2;
    if message == DESTROY {
        CLOSED.store(true, Relaxed);
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

unsafe fn create_window([width, height]: [i32; 2], visible: bool) -> Result<Handle> {
    /// One drawing context for the whole life of the window, as OpenGL requires.
    const OWN_CONTEXT: u32 = 0x20;
    const OVERLAPPED_WINDOW: u32 = 0x00CF_0000;
    const VISIBLE: u32 = 0x1000_0000;
    const ARROW: usize = 32512;
    unsafe {
        let own = GetModuleHandleW(ptr::null());
        let name = wide("triangulo");
        let class = Class {
            style: OWN_CONTEXT,
            procedure,
            extra: [0; 2],
            instance: own,
            icon: 0,
            cursor: LoadCursorW(0, ARROW),
            background: 0,
            menu: ptr::null(),
            name: name.as_ptr(),
        };
        RegisterClassW(&class);
        let mut area = [0, 0, width, height];
        AdjustWindowRectEx(&mut area, OVERLAPPED_WINDOW, 0, 0);
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("Triángulo con OpenGL").as_ptr(),
            OVERLAPPED_WINDOW | if visible { VISIBLE } else { 0 },
            50,
            50,
            area[2] - area[0],
            area[3] - area[1],
            0,
            0,
            own,
            ptr::null(),
        );
        match window {
            0 => Err("no se ha podido crear la ventana".into()),
            _ => Ok(window),
        }
    }
}

/// Draws in the window until it is closed.
unsafe fn show() -> Result {
    unsafe {
        let window = create_window([400, 300], true)?;
        let renderer = Renderer::new(window, false)?;
        let mut announced = [0; 2];
        let start = std::time::Instant::now();
        let mut frames = 0;
        loop {
            const REMOVE: u32 = 1;
            let mut message = Message::default();
            while PeekMessageW(&mut message, 0, 0, 0, REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            if CLOSED.load(Relaxed) {
                break;
            }
            let mut area = [0; 4];
            GetClientRect(window, &mut area);
            let size = [area[2], area[3]];
            // Minimized, it has no room to draw.
            if size.contains(&0) {
                std::thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }
            renderer.draw(start.elapsed().as_secs_f32(), size)?;
            if SwapBuffers(renderer.device) == 0 {
                return Err("la ventana no enseña lo dibujado".into());
            }
            frames += 1;
            if announced != size {
                announced = size;
                println!("en pantalla: {}x{}", size[0], size[1]);
            }
        }
        let rate = frames as f32 / start.elapsed().as_secs_f32();
        println!("ventana cerrada: {frames} fotogramas, {rate:.1} por segundo");
        renderer.close();
    }
    Ok(())
}

fn main() -> Result {
    // SAFETY: each call to OpenGL receives valid pointers, with the context in use.
    unsafe {
        match std::env::args().nth(1).as_deref() {
            Some("compare") => {
                // Otherwise, on Windows it would use the graphics card. There are no other threads
                // yet.
                std::env::set_var("GALLIUM_DRIVER", "llvmpipe");
                compare()
            }
            _ => show(),
        }
    }
}
