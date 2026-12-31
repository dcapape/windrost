//! windrost `d3dcompiler_47.dll`: compiles the shaders that programs write in HLSL and tells what a
//! compiled one needs.
//!
//! The compiler starts from that of WIE (Copyright (C) 2026 Vladislav Kalinkin), under the LGPL 3.0
//! or later, and so this DLL has that licence: see `NOTICE` and `LICENSE`, next to `Cargo.toml`.
//!
//! Still missing are the hull and domain shaders, `double`, the effects (`fx_*`), the libraries of
//! functions (`lib_*`), the assembler and the version for old cards of `*_level_9_*`.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod blob;
mod chunks;
mod disasm;
mod files;
mod hlsl;
#[path = "../../combase/src/object.rs"]
mod object;
mod parts;
mod reflect;

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{CStr, c_char};
use files::{Disk, Given, Nobody};
use hlsl::Target;
use hlsl::preprocess::preprocess;

comun::runtime!();

const S_OK: i32 = 0;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
/// `D3DERR_INVALIDCALL`.
const INVALID_CALL: i32 = 0x8876_086C_u32 as i32;

/// `D3D_COMPILE_STANDARD_FILE_INCLUDE`.
const STANDARD_INCLUDE: u64 = 1;

type Text = *const c_char;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_d3dcompiler(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// `D3D_SHADER_MACRO`; the last one has no name.
#[repr(C)]
pub struct Macro {
    name: Text,
    body: Text,
}

unsafe fn bytes<'a>(data: *const u8, size: usize) -> Option<&'a [u8]> {
    if size == 0 {
        return Some(&[]);
    }
    // SAFETY: the caller guarantees the memory.
    (!data.is_null()).then(|| unsafe { core::slice::from_raw_parts(data, size) })
}

unsafe fn text(text: Text) -> Option<String> {
    // SAFETY: the caller guarantees that it ends in zero.
    (!text.is_null()).then(|| {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    })
}

unsafe fn wide(name: *const u16) -> String {
    // SAFETY: the caller guarantees that it ends in zero.
    unsafe {
        let length = (0..).take_while(|at| *name.add(*at) != 0).count();
        String::from_utf16_lossy(core::slice::from_raw_parts(name, length))
    }
}

unsafe fn macros(mut list: *const Macro) -> Vec<(String, String)> {
    let mut all = Vec::new();
    // SAFETY: the caller guarantees that the last one has no name.
    unsafe {
        while !list.is_null()
            && let Some(name) = text((*list).name)
        {
            all.push((name, text((*list).body).unwrap_or_default()));
            list = list.add(1);
        }
    }
    all
}

/// The text with its `#include` and its macros already solved.
unsafe fn prepare(
    source: &[u8],
    name: Option<String>,
    defines: *const Macro,
    include: u64,
) -> Result<String, String> {
    let name = name.unwrap_or_else(|| alloc::format!("Shader@{:p}", source.as_ptr()));
    let name = files::full(&name);
    let source = files::text(source);
    // SAFETY: the caller guarantees the macros and the object.
    unsafe {
        let defines = macros(defines);
        match include {
            0 => preprocess(&source, &name, &defines, &mut Nobody),
            STANDARD_INCLUDE => preprocess(&source, &name, &defines, &mut Disk::new(&name)),
            object => preprocess(&source, &name, &defines, &mut Given::new(object)),
        }
    }
}

/// A text as it is given, with its zero.
fn ended(text: String) -> Vec<u8> {
    let mut bytes = text.into_bytes();
    bytes.push(0);
    bytes
}

/// Gives the result, or the code and the messages if it could not be done.
unsafe fn answer(result: Result<Vec<u8>, (i32, String)>, code: *mut u64, errors: *mut u64) -> i32 {
    // SAFETY: the caller guarantees the pointers that are not null.
    unsafe {
        for target in [code, errors] {
            if !target.is_null() {
                *target = 0;
            }
        }
        let (status, target, bytes) = match result {
            Ok(bytes) => (S_OK, code, bytes),
            Err((failure, message)) => (failure, errors, ended(message)),
        };
        if !target.is_null() {
            blob::give(target, bytes);
        }
        status
    }
}

unsafe fn compile(
    source: &[u8],
    name: Option<String>,
    defines: *const Macro,
    include: u64,
    entry: Text,
    target: Text,
    flags: u32,
    code: *mut u64,
    errors: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let Some(target) = text(target) else {
            return E_INVALIDARG;
        };
        let result = (|| {
            let invalid = |message| (INVALID_CALL, message);
            let entry = text(entry)
                .ok_or_else(|| invalid("D3DCompile: pEntrypoint pointer is invalid\n".into()))?;
            if let "rootsig_1_0" | "rootsig_1_1" = &target[..] {
                // The entry point is a macro, which has to be solved with the rest.
                let mut source = files::text(source);
                source.push_str(&alloc::format!("\n[RootSignature({entry})]"));
                let text = prepare(source.as_bytes(), name, defines, include);
                let is_first = target.ends_with('0');
                return text
                    .and_then(|text| hlsl::root_signature(&text, is_first))
                    .map_err(|message| (E_FAIL, message));
            }
            let target = Target::parse(&target).map_err(invalid)?;
            let text = prepare(source, name, defines, include);
            text.and_then(|text| hlsl::compile(&text, &entry, target, flags))
                .map_err(|message| (E_FAIL, message))
        })();
        answer(result, code, errors)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCompile(
    data: *const u8,
    size: usize,
    name: Text,
    defines: *const Macro,
    include: u64,
    entry: Text,
    target: Text,
    flags: u32,
    _effect_flags: u32,
    code: *mut u64,
    errors: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let Some(source) = bytes(data, size) else {
            return E_INVALIDARG;
        };
        compile(
            source,
            text(name),
            defines,
            include,
            entry,
            target,
            flags,
            code,
            errors,
        )
    }
}

/// The secondary data are only for the templates of the effects, so they change nothing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCompile2(
    data: *const u8,
    size: usize,
    name: Text,
    defines: *const Macro,
    include: u64,
    entry: Text,
    target: Text,
    flags: u32,
    effect_flags: u32,
    _secondary_flags: u32,
    _secondary: *const u8,
    _secondary_size: usize,
    code: *mut u64,
    errors: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        D3DCompile(
            data,
            size,
            name,
            defines,
            include,
            entry,
            target,
            flags,
            effect_flags,
            code,
            errors,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCompileFromFile(
    file: *const u16,
    defines: *const Macro,
    include: u64,
    entry: Text,
    target: Text,
    flags: u32,
    _effect_flags: u32,
    code: *mut u64,
    errors: *mut u64,
) -> i32 {
    if file.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        match files::read(file) {
            Ok(source) => {
                let name = Some(wide(file));
                compile(
                    &source, name, defines, include, entry, target, flags, code, errors,
                )
            }
            Err(failure) => {
                answer(Ok(Vec::new()), core::ptr::null_mut(), errors);
                if !code.is_null() {
                    *code = 0;
                }
                failure
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DPreprocess(
    data: *const u8,
    size: usize,
    name: Text,
    defines: *const Macro,
    include: u64,
    code: *mut u64,
    errors: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let Some(source) = bytes(data, size).filter(|_| !code.is_null()) else {
            return E_INVALIDARG;
        };
        let text = prepare(source, text(name), defines, include);
        answer(
            text.map(ended).map_err(|message| (E_FAIL, message)),
            code,
            errors,
        )
    }
}

/// What several functions do: with a shader, they give a piece of memory.
unsafe fn change(
    data: *const u8,
    size: usize,
    target: *mut u64,
    failure: i32,
    how: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        *target = 0;
        match bytes(data, size) {
            None => E_INVALIDARG,
            Some(bytes) => how(bytes).map_or(failure, |bytes| blob::give(target, bytes)),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DDisassemble(
    data: *const u8,
    size: usize,
    _flags: u32,
    comments: Text,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let comments = text(comments).unwrap_or_default();
        change(data, size, target, E_FAIL, |bytes| {
            disasm::disassemble(bytes, &comments).map(ended)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DGetBlobPart(
    data: *const u8,
    size: usize,
    part: u32,
    flags: u32,
    target: *mut u64,
) -> i32 {
    if flags != 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let failure = match bytes(data, size).and_then(chunks::open) {
            Some(_) => E_FAIL,
            None => INVALID_CALL,
        };
        change(data, size, target, failure, |bytes| {
            parts::part(bytes, part)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DGetInputSignatureBlob(
    data: *const u8,
    size: usize,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe { D3DGetBlobPart(data, size, 0, 0, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DGetOutputSignatureBlob(
    data: *const u8,
    size: usize,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe { D3DGetBlobPart(data, size, 1, 0, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DGetInputAndOutputSignatureBlob(
    data: *const u8,
    size: usize,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe { D3DGetBlobPart(data, size, 2, 0, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DGetDebugInfo(
    data: *const u8,
    size: usize,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe { D3DGetBlobPart(data, size, 5, 0, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DSetBlobPart(
    data: *const u8,
    size: usize,
    part: u32,
    flags: u32,
    new: *const u8,
    new_size: usize,
    target: *mut u64,
) -> i32 {
    if flags != 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let new = bytes(new, new_size).unwrap_or(&[]);
        change(data, size, target, INVALID_CALL, |bytes| {
            parts::set(bytes, part, new)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DStripShader(
    data: *const u8,
    size: usize,
    flags: u32,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        change(data, size, target, INVALID_CALL, |bytes| {
            parts::strip(bytes, flags)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DReflect(
    data: *const u8,
    size: usize,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        match bytes(data, size) {
            Some(bytes) if !id.is_null() && !target.is_null() => reflect::create(bytes, id, target),
            _ => E_INVALIDARG,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCreateBlob(size: usize, target: *mut u64) -> i32 {
    if target.is_null() {
        return INVALID_CALL;
    }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(size).is_err() {
        return E_OUTOFMEMORY;
    }
    bytes.resize(size, 0);
    // SAFETY: the caller guarantees the pointer.
    unsafe { blob::give(target, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DReadFileToBlob(file: *const u16, target: *mut u64) -> i32 {
    if file.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        *target = 0;
        match files::read(file) {
            Ok(bytes) => blob::give(target, bytes),
            Err(failure) => failure,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DWriteBlobToFile(
    blob: u64,
    file: *const u16,
    can_replace: i32,
) -> i32 {
    if blob == 0 || file.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees the name and the object, which may not be ours.
    unsafe {
        let pointer: unsafe extern "system" fn(u64) -> *const u8 = object::method(blob, 3);
        let size: unsafe extern "system" fn(u64) -> usize = object::method(blob, 4);
        let bytes = bytes(pointer(blob), size(blob)).unwrap_or(&[]);
        files::write(file, bytes, can_replace != 0)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DebugSetMute() {}

#[unsafe(no_mangle)]
pub extern "system" fn D3DReturnFailure1(_first: u32, _second: u32, _third: u32) -> i32 {
    E_FAIL
}

// What is not done yet, which says so.

/// Leaves nothing in `target`.
unsafe fn missing(target: *mut u64) -> i32 {
    if !target.is_null() {
        // SAFETY: the caller guarantees the pointer.
        unsafe { *target = 0 };
    }
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DAssemble(
    _data: *const u8,
    _size: usize,
    _name: Text,
    _defines: *const Macro,
    _include: u64,
    _flags: u32,
    code: *mut u64,
    errors: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        missing(errors);
        missing(code)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCompressShaders(
    _count: u32,
    _shaders: *const u8,
    _flags: u32,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointer.
    unsafe { missing(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DDecompressShaders(
    _data: *const u8,
    _size: usize,
    count: u32,
    _first: u32,
    _indices: *const u32,
    _flags: u32,
    shaders: *mut u64,
    total: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees the pointers, and that there is room for `count` shaders.
    unsafe {
        if !total.is_null() {
            *total = 0;
        }
        if !shaders.is_null() {
            shaders.write_bytes(0, count as usize);
        }
    }
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCreateFunctionLinkingGraph(_flags: u32, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees the pointer.
    unsafe { missing(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCreateLinker(target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees the pointer.
    unsafe { missing(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DLoadModule(
    _data: *const u8,
    _size: usize,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointer.
    unsafe { missing(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DReflectLibrary(
    _data: *const u8,
    _size: usize,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointer.
    unsafe { missing(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DDisassemble10Effect(
    _effect: u64,
    _flags: u32,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointer.
    unsafe { missing(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DDisassemble11Trace(
    _data: *const u8,
    _size: usize,
    _trace: u64,
    _first: u32,
    _count: u32,
    _flags: u32,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointer.
    unsafe { missing(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DDisassembleRegion(
    _data: *const u8,
    _size: usize,
    _flags: u32,
    _comments: Text,
    _start: usize,
    _count: usize,
    finish: *mut usize,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        if !finish.is_null() {
            *finish = 0;
        }
        missing(target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DGetTraceInstructionOffsets(
    _data: *const u8,
    _size: usize,
    _flags: u32,
    _start: usize,
    _count: usize,
    _offsets: *mut usize,
    total: *mut usize,
) -> i32 {
    if !total.is_null() {
        // SAFETY: the caller guarantees the pointer.
        unsafe { *total = 0 };
    }
    E_NOTIMPL
}
