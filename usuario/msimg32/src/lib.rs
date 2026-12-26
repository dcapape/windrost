//! `msimg32.dll` de mi-os: los nombres con los que se conocen tres funciones de
//! `gdi32.dll`.

#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

comun::runtime!();

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GdiAlphaBlend(
        context: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        source_width: i32,
        source_height: i32,
        function: u32,
    ) -> i32;
    fn GdiTransparentBlt(
        context: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        source_width: i32,
        source_height: i32,
        transparent: u32,
    ) -> i32;
    fn GdiGradientFill(
        context: u64,
        vertices: u64,
        count: u32,
        mesh: u64,
        meshes: u32,
        mode: u32,
    ) -> i32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlphaBlend(
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: u64,
    source_x: i32,
    source_y: i32,
    source_width: i32,
    source_height: i32,
    function: u32,
) -> i32 {
    unsafe {
        GdiAlphaBlend(
            context,
            x,
            y,
            width,
            height,
            source,
            source_x,
            source_y,
            source_width,
            source_height,
            function,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TransparentBlt(
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: u64,
    source_x: i32,
    source_y: i32,
    source_width: i32,
    source_height: i32,
    transparent: u32,
) -> i32 {
    unsafe {
        GdiTransparentBlt(
            context,
            x,
            y,
            width,
            height,
            source,
            source_x,
            source_y,
            source_width,
            source_height,
            transparent,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GradientFill(
    context: u64,
    vertices: u64,
    count: u32,
    mesh: u64,
    meshes: u32,
    mode: u32,
) -> i32 {
    unsafe { GdiGradientFill(context, vertices, count, mesh, meshes, mode) }
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_msimg32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
