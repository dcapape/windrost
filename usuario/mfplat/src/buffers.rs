//! The memory where images and sound travel (`IMFMediaBuffer`), and the samples that carry it.

use crate::attributes::Store;
use crate::common::*;
use crate::has_attributes;
use crate::pixels::{Format, Surface};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CPU_ACCESS_WRITE, D3D11_MAP_READ_WRITE, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};

/// Memory with a given alignment.
struct Memory {
    start: *mut u8,
    layout: std::alloc::Layout,
}

impl Memory {
    fn new(size: usize, alignment: usize) -> Result<Self> {
        let alignment = alignment.next_power_of_two().max(64);
        let layout = std::alloc::Layout::from_size_align(size.max(1), alignment);
        let layout = layout.map_err(|_| Error::from_hresult(E_INVALIDARG))?;
        // SAFETY: the size is not zero.
        let start = unsafe { std::alloc::alloc_zeroed(layout) };
        if start.is_null() {
            return fail(E_OUTOFMEMORY);
        }
        Ok(Self { start, layout })
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: that is how it was asked for.
        unsafe { std::alloc::dealloc(self.start, self.layout) };
    }
}

#[implement(IMFMediaBuffer)]
struct Plain {
    memory: Memory,
    room: u32,
    length: AtomicU32,
}

impl IMFMediaBuffer_Impl for Plain_Impl {
    fn Lock(&self, start: *mut *mut u8, room: *mut u32, length: *mut u32) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            put(start, self.memory.start);
            put(room, self.room);
            put(length, self.length.load(Relaxed));
        }
        Ok(())
    }
    fn Unlock(&self) -> Result<()> {
        Ok(())
    }
    fn GetCurrentLength(&self) -> Result<u32> {
        Ok(self.length.load(Relaxed))
    }
    fn SetCurrentLength(&self, length: u32) -> Result<()> {
        if length > self.room {
            return fail(E_INVALIDARG);
        }
        self.length.store(length, Relaxed);
        Ok(())
    }
    fn GetMaxLength(&self) -> Result<u32> {
        Ok(self.room)
    }
}

pub fn memory(size: usize, alignment: usize) -> Result<IMFMediaBuffer> {
    let room = u32::try_from(size).map_err(|_| Error::from_hresult(E_INVALIDARG))?;
    let memory = Memory::new(size, alignment)?;
    Ok(Plain {
        memory,
        room,
        length: AtomicU32::new(0),
    }
    .into())
}

/// A buffer already filled in.
pub fn filled(data: &[u8]) -> Result<IMFMediaBuffer> {
    let buffer = memory(data.len(), 64)?;
    write(&buffer, |target| {
        target[..data.len()].copy_from_slice(data);
        data.len()
    })?;
    Ok(buffer)
}

/// Fills in a buffer. The function says how much it has written.
pub fn write(buffer: &IMFMediaBuffer, work: impl FnOnce(&mut [u8]) -> usize) -> Result<()> {
    let (mut start, mut room) = (std::ptr::null_mut(), 0);
    // SAFETY: calls to an object, and that is the memory it gives.
    unsafe {
        buffer.Lock(&mut start, Some(&mut room), None)?;
        let target = match start.is_null() {
            true => &mut [],
            false => std::slice::from_raw_parts_mut(start, room as usize),
        };
        let length = work(target);
        buffer.Unlock()?;
        buffer.SetCurrentLength(length as u32)
    }
}

pub fn read<T>(buffer: &IMFMediaBuffer, work: impl FnOnce(&[u8]) -> T) -> Result<T> {
    let (mut start, mut length) = (std::ptr::null_mut(), 0);
    // SAFETY: the same.
    unsafe {
        buffer.Lock(&mut start, None, Some(&mut length))?;
        let value = work(slice(start, length as usize));
        buffer.Unlock()?;
        Ok(value)
    }
}

/// A part of another buffer.
#[implement(IMFMediaBuffer)]
struct Part {
    whole: IMFMediaBuffer,
    start: u32,
    room: u32,
    length: AtomicU32,
}

impl IMFMediaBuffer_Impl for Part_Impl {
    fn Lock(&self, start: *mut *mut u8, room: *mut u32, length: *mut u32) -> Result<()> {
        let mut whole = std::ptr::null_mut();
        // SAFETY: a call to an object, and the caller guarantees the pointers.
        unsafe {
            self.whole.Lock(&mut whole, None, None)?;
            put(start, whole.add(self.start as usize));
            put(room, self.room);
            put(length, self.length.load(Relaxed));
        }
        Ok(())
    }
    fn Unlock(&self) -> Result<()> {
        // SAFETY: the same.
        unsafe { self.whole.Unlock() }
    }
    fn GetCurrentLength(&self) -> Result<u32> {
        Ok(self.length.load(Relaxed))
    }
    fn SetCurrentLength(&self, length: u32) -> Result<()> {
        if length > self.room {
            return fail(E_INVALIDARG);
        }
        self.length.store(length, Relaxed);
        Ok(())
    }
    fn GetMaxLength(&self) -> Result<u32> {
        Ok(self.room)
    }
}

/// An image, which can be locked by lines or as if it were all together. It already is.
#[implement(IMFMediaBuffer, IMF2DBuffer2)]
struct Flat {
    memory: Memory,
    format: Format,
    width: usize,
    height: usize,
    /// Only what is asked for by lines leaves room at the end of each one.
    stride: usize,
    length: AtomicU32,
    is_bottom_up: bool,
}

impl Flat {
    fn size(&self) -> usize {
        self.stride * self.format.lines(self.height)
    }

    fn surface(&self) -> Surface {
        let (stride, lines) = (self.stride as isize, self.format.lines(self.height));
        let (start, stride) = match self.is_bottom_up {
            true => (self.stride * (lines - 1), -stride),
            false => (0, stride),
        };
        Surface {
            format: self.format,
            width: self.width,
            height: self.height,
            // SAFETY: the last line is inside.
            first: unsafe { self.memory.start.add(start) },
            stride,
        }
    }

    unsafe fn together(&self, data: *mut u8) -> Surface {
        Surface {
            format: self.format,
            width: self.width,
            height: self.height,
            first: data,
            stride: self.format.stride(self.width) as isize,
        }
    }
}

impl IMFMediaBuffer_Impl for Flat_Impl {
    fn Lock(&self, start: *mut *mut u8, room: *mut u32, length: *mut u32) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            put(start, self.memory.start);
            put(room, self.size() as u32);
            put(length, self.length.load(Relaxed));
        }
        Ok(())
    }
    fn Unlock(&self) -> Result<()> {
        Ok(())
    }
    fn GetCurrentLength(&self) -> Result<u32> {
        Ok(self.length.load(Relaxed))
    }
    fn SetCurrentLength(&self, length: u32) -> Result<()> {
        self.length.store(length.min(self.size() as u32), Relaxed);
        Ok(())
    }
    fn GetMaxLength(&self) -> Result<u32> {
        Ok(self.size() as u32)
    }
}

impl IMF2DBuffer_Impl for Flat_Impl {
    fn Lock2D(&self, start: *mut *mut u8, stride: *mut i32) -> Result<()> {
        self.GetScanline0AndPitch(start, stride)
    }
    fn Unlock2D(&self) -> Result<()> {
        Ok(())
    }
    fn GetScanline0AndPitch(&self, start: *mut *mut u8, stride: *mut i32) -> Result<()> {
        let surface = self.surface();
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            put(start, surface.first);
            put(stride, surface.stride as i32);
        }
        Ok(())
    }
    fn IsContiguousFormat(&self) -> Result<BOOL> {
        Ok((!self.is_bottom_up && self.stride == self.format.stride(self.width)).into())
    }
    fn GetContiguousLength(&self) -> Result<u32> {
        Ok(self.format.size(self.width, self.height) as u32)
    }
    fn ContiguousCopyTo(&self, target: *mut u8, room: u32) -> Result<()> {
        if (room as usize) < self.format.size(self.width, self.height) {
            return fail(E_INVALIDARG);
        }
        // SAFETY: there is room, and the caller guarantees the pointer.
        unsafe { crate::pixels::copy(&self.surface(), &self.together(target)) };
        Ok(())
    }
    fn ContiguousCopyFrom(&self, source: *const u8, length: u32) -> Result<()> {
        if (length as usize) < self.format.size(self.width, self.height) {
            return fail(E_INVALIDARG);
        }
        // SAFETY: the same.
        unsafe { crate::pixels::copy(&self.together(source.cast_mut()), &self.surface()) };
        Ok(())
    }
}

impl IMF2DBuffer2_Impl for Flat_Impl {
    fn Lock2DSize(
        &self,
        _how: MF2DBuffer_LockFlags,
        first: *mut *mut u8,
        stride: *mut i32,
        start: *mut *mut u8,
        length: *mut u32,
    ) -> Result<()> {
        self.GetScanline0AndPitch(first, stride)?;
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            put(start, self.memory.start);
            put(length, self.size() as u32);
        }
        Ok(())
    }
    fn Copy2DTo(&self, target: Ref<IMF2DBuffer2>) -> Result<()> {
        let mut data = vec![0; self.format.size(self.width, self.height)];
        self.ContiguousCopyTo(data.as_mut_ptr(), data.len() as u32)?;
        // SAFETY: a call to an object.
        unsafe { target.ok()?.ContiguousCopyFrom(&data) }
    }
}

pub fn flat(
    width: usize,
    height: usize,
    format: Format,
    is_bottom_up: bool,
) -> Result<IMFMediaBuffer> {
    if width == 0 || height == 0 || width.max(height) > 1 << 15 {
        return fail(E_INVALIDARG);
    }
    let stride = format.stride(width);
    let size = stride * format.lines(height);
    let length = AtomicU32::new(size as u32);
    let memory = Memory::new(size, 64)?;
    Ok(Flat {
        memory,
        format,
        width,
        height,
        stride,
        length,
        is_bottom_up,
    }
    .into())
}

/// A texture of Direct3D 11. To read it or write it there is a copy that the processor can see.
#[implement(IMFMediaBuffer, IMF2DBuffer2, IMFDXGIBuffer)]
struct Texture {
    texture: ID3D11Texture2D,
    index: u32,
    shape: D3D11_TEXTURE2D_DESC,
    format: Format,
    length: AtomicU32,
    /// While it is locked: the copy, and the memory for those who want it all together.
    copy: Mutex<Option<Copy>>,
    extras: Store,
}

struct Copy {
    context: ID3D11DeviceContext,
    texture: ID3D11Texture2D,
    map: D3D11_MAPPED_SUBRESOURCE,
    together: Vec<u8>,
    times: u32,
}

/// The formats of DXGI that are known.
pub fn dxgi_format(number: i32) -> Option<Format> {
    Some(match number {
        87 | 91 => Format::Argb32,
        88 | 93 => Format::Rgb32,
        28 | 29 => Format::Abgr32,
        85 => Format::Rgb565,
        103 => Format::Nv12,
        104 => Format::P010,
        107 => Format::Yuy2,
        _ => return None,
    })
}

impl Texture {
    fn size(&self) -> usize {
        self.format
            .size(self.shape.Width as usize, self.shape.Height as usize)
    }

    fn surface(&self, first: *mut u8, stride: usize) -> Surface {
        Surface {
            format: self.format,
            width: self.shape.Width as usize,
            height: self.shape.Height as usize,
            first,
            stride: stride as isize,
        }
    }

    fn open(&self) -> Result<MutexGuard<'_, Option<Copy>>> {
        let mut copy = lock(&self.copy);
        if let Some(copy) = &mut *copy {
            copy.times += 1;
        } else {
            // SAFETY: calls to Direct3D with valid objects.
            unsafe {
                let device: ID3D11Device = self.texture.GetDevice()?;
                let context = device.GetImmediateContext()?;
                let shape = D3D11_TEXTURE2D_DESC {
                    MipLevels: 1,
                    ArraySize: 1,
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: (D3D11_CPU_ACCESS_READ.0 | D3D11_CPU_ACCESS_WRITE.0) as u32,
                    MiscFlags: 0,
                    ..self.shape
                };
                let mut texture = None;
                device.CreateTexture2D(&shape, None, Some(&mut texture))?;
                let texture = texture.ok_or(Error::from_hresult(E_FAIL))?;
                context.CopySubresourceRegion(
                    &texture,
                    0,
                    0,
                    0,
                    0,
                    &self.texture,
                    self.index,
                    None,
                );
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(&texture, 0, D3D11_MAP_READ_WRITE, 0, Some(&mut map))?;
                *copy = Some(Copy {
                    context,
                    texture,
                    map,
                    together: Vec::new(),
                    times: 1,
                });
            }
        }
        Ok(copy)
    }

    fn close(&self) -> Result<()> {
        let mut state = lock(&self.copy);
        let Some(copy) = &mut *state else {
            return fail(HRESULT::from_win32(158));
        };
        copy.times -= 1;
        if copy.times == 0 {
            // SAFETY: the same.
            unsafe {
                if !copy.together.is_empty() {
                    let from = self.surface(
                        copy.together.as_mut_ptr(),
                        self.format.stride(self.shape.Width as usize),
                    );
                    let to = self.surface(copy.map.pData.cast(), copy.map.RowPitch as usize);
                    crate::pixels::copy(&from, &to);
                }
                copy.context.Unmap(&copy.texture, 0);
                copy.context.CopySubresourceRegion(
                    &self.texture,
                    self.index,
                    0,
                    0,
                    0,
                    &copy.texture,
                    0,
                    None,
                );
            }
            *state = None;
        }
        Ok(())
    }
}

impl IMFMediaBuffer_Impl for Texture_Impl {
    fn Lock(&self, start: *mut *mut u8, room: *mut u32, length: *mut u32) -> Result<()> {
        let mut state = self.open()?;
        let Some(copy) = &mut *state else {
            return fail(E_UNEXPECTED);
        };
        // SAFETY: what is copied is the whole image, and the caller guarantees the pointers.
        unsafe {
            if copy.together.is_empty() {
                copy.together = vec![0; self.size()];
                let stride = self.format.stride(self.shape.Width as usize);
                let from = self.surface(copy.map.pData.cast(), copy.map.RowPitch as usize);
                crate::pixels::copy(&from, &self.surface(copy.together.as_mut_ptr(), stride));
            }
            put(start, copy.together.as_mut_ptr());
            put(room, self.size() as u32);
            put(length, self.length.load(Relaxed));
        }
        Ok(())
    }
    fn Unlock(&self) -> Result<()> {
        self.close()
    }
    fn GetCurrentLength(&self) -> Result<u32> {
        Ok(self.length.load(Relaxed))
    }
    fn SetCurrentLength(&self, length: u32) -> Result<()> {
        self.length.store(length, Relaxed);
        Ok(())
    }
    fn GetMaxLength(&self) -> Result<u32> {
        Ok(self.size() as u32)
    }
}

impl IMF2DBuffer_Impl for Texture_Impl {
    fn Lock2D(&self, start: *mut *mut u8, stride: *mut i32) -> Result<()> {
        let state = self.open()?;
        let Some(copy) = &*state else {
            return fail(E_UNEXPECTED);
        };
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            put(start, copy.map.pData.cast());
            put(stride, copy.map.RowPitch as i32);
        }
        Ok(())
    }
    fn Unlock2D(&self) -> Result<()> {
        self.close()
    }
    fn GetScanline0AndPitch(&self, start: *mut *mut u8, stride: *mut i32) -> Result<()> {
        let state = lock(&self.copy);
        let Some(copy) = &*state else {
            return fail(HRESULT::from_win32(158));
        };
        // SAFETY: the same.
        unsafe {
            put(start, copy.map.pData.cast());
            put(stride, copy.map.RowPitch as i32);
        }
        Ok(())
    }
    fn IsContiguousFormat(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn GetContiguousLength(&self) -> Result<u32> {
        Ok(self.size() as u32)
    }
    fn ContiguousCopyTo(&self, target: *mut u8, room: u32) -> Result<()> {
        let mut start = std::ptr::null_mut();
        self.Lock(&mut start, std::ptr::null_mut(), std::ptr::null_mut())?;
        // SAFETY: the caller guarantees that there is room.
        unsafe { target.copy_from_nonoverlapping(start, self.size().min(room as usize)) };
        self.close()
    }
    fn ContiguousCopyFrom(&self, source: *const u8, length: u32) -> Result<()> {
        let mut start = std::ptr::null_mut();
        self.Lock(&mut start, std::ptr::null_mut(), std::ptr::null_mut())?;
        // SAFETY: the same.
        unsafe { start.copy_from_nonoverlapping(source, self.size().min(length as usize)) };
        self.close()
    }
}

impl IMF2DBuffer2_Impl for Texture_Impl {
    fn Lock2DSize(
        &self,
        _how: MF2DBuffer_LockFlags,
        first: *mut *mut u8,
        stride: *mut i32,
        start: *mut *mut u8,
        length: *mut u32,
    ) -> Result<()> {
        self.Lock2D(first, stride)?;
        let state = lock(&self.copy);
        if let Some(copy) = &*state {
            let lines = self.format.lines(self.shape.Height as usize) as u32;
            // SAFETY: the caller guarantees the pointers.
            unsafe {
                put(start, copy.map.pData.cast());
                put(length, copy.map.RowPitch * lines);
            }
        }
        Ok(())
    }
    fn Copy2DTo(&self, target: Ref<IMF2DBuffer2>) -> Result<()> {
        let mut data = vec![0; self.size()];
        self.ContiguousCopyTo(data.as_mut_ptr(), data.len() as u32)?;
        // SAFETY: a call to an object.
        unsafe { target.ok()?.ContiguousCopyFrom(&data) }
    }
}

impl IMFDXGIBuffer_Impl for Texture_Impl {
    fn GetResource(&self, id: *const GUID, target: *mut *mut c_void) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe { give_as(target, &self.texture, id) }
    }
    fn GetSubresourceIndex(&self) -> Result<u32> {
        Ok(self.index)
    }
    fn GetUnknown(
        &self,
        key: *const GUID,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the same.
        unsafe { self.extras.raw_object(key, id, target) }
    }
    fn SetUnknown(&self, key: *const GUID, value: Ref<IUnknown>) -> Result<()> {
        // SAFETY: the same.
        let key = unsafe { *key };
        match value.cloned() {
            Some(value) => self
                .extras
                .set(key, crate::attributes::Value::Unknown(Some(value))),
            None => self.extras.remove(&key),
        }
        Ok(())
    }
}

pub fn texture(texture: ID3D11Texture2D, index: u32) -> Result<IMFMediaBuffer> {
    let mut shape = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: it fills it in.
    unsafe { texture.GetDesc(&mut shape) };
    let format = dxgi_format(shape.Format.0).ok_or(Error::from_hresult(MF_E_INVALIDMEDIATYPE))?;
    let size = format.size(shape.Width as usize, shape.Height as usize);
    Ok(Texture {
        texture,
        index,
        shape,
        format,
        length: AtomicU32::new(size as u32),
        copy: Mutex::default(),
        extras: Store::default(),
    }
    .into())
}

/// Reads or writes the image of a buffer, with its lines wherever they are.
pub fn with_surface<T>(
    buffer: &IMFMediaBuffer,
    format: Format,
    [width, height]: [usize; 2],
    stride: Option<i32>,
    work: impl FnOnce(&Surface) -> T,
) -> Result<T> {
    let (mut first, mut pitch) = (std::ptr::null_mut(), 0);
    // SAFETY: calls to an object, and what it gives has that size.
    unsafe {
        if let Ok(flat) = buffer.cast::<IMF2DBuffer>() {
            flat.Lock2D(&mut first, &mut pitch)?;
            let value = work(&Surface {
                format,
                width,
                height,
                first,
                stride: pitch as isize,
            });
            flat.Unlock2D()?;
            return Ok(value);
        }
        let mut room = 0;
        buffer.Lock(&mut first, Some(&mut room), None)?;
        let usual = format.stride(width) as i32;
        let pitch = stride
            .filter(|stride| stride.unsigned_abs() >= width as u32)
            .unwrap_or(usual);
        let size = pitch.unsigned_abs() as usize * format.lines(height);
        if first.is_null() || (room as usize) < size {
            buffer.Unlock()?;
            return fail(MF_E_BUFFERTOOSMALL);
        }
        if pitch < 0 {
            first = first.add(size - pitch.unsigned_abs() as usize);
        }
        let value = work(&Surface {
            format,
            width,
            height,
            first,
            stride: pitch as isize,
        });
        buffer.Unlock()?;
        Ok(value)
    }
}

// --- Samples ---

struct Times {
    start: Option<i64>,
    duration: Option<i64>,
    flags: u32,
}

#[implement(IMFSample)]
pub struct Sample {
    store: Store,
    times: Mutex<Times>,
    buffers: Mutex<Vec<IMFMediaBuffer>>,
}

has_attributes! { Sample_Impl }

pub fn sample() -> IMFSample {
    Sample {
        store: Store::default(),
        times: Mutex::new(Times {
            start: None,
            duration: None,
            flags: 0,
        }),
        buffers: Mutex::default(),
    }
    .into()
}

/// One with its data and when it goes.
pub fn sample_with(buffer: &IMFMediaBuffer, time: i64, duration: i64) -> Result<IMFSample> {
    let sample = sample();
    // SAFETY: calls to our object.
    unsafe {
        sample.AddBuffer(buffer)?;
        sample.SetSampleTime(time)?;
        if duration > 0 {
            sample.SetSampleDuration(duration)?;
        }
    }
    Ok(sample)
}

/// All that a sample carries, joined.
pub fn data_of(sample: &IMFSample) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    // SAFETY: calls to an object.
    unsafe {
        for index in 0..sample.GetBufferCount()? {
            read(&sample.GetBufferByIndex(index)?, |part| {
                data.extend_from_slice(part)
            })?;
        }
    }
    Ok(data)
}

pub fn time_of(sample: &IMFSample) -> i64 {
    // SAFETY: the same.
    unsafe { sample.GetSampleTime().unwrap_or(0) }
}

pub fn duration_of(sample: &IMFSample) -> i64 {
    // SAFETY: the same.
    unsafe { sample.GetSampleDuration().unwrap_or(0) }
}

impl IMFSample_Impl for Sample_Impl {
    fn GetSampleFlags(&self) -> Result<u32> {
        Ok(lock(&self.times).flags)
    }
    fn SetSampleFlags(&self, flags: u32) -> Result<()> {
        lock(&self.times).flags = flags;
        Ok(())
    }
    fn GetSampleTime(&self) -> Result<i64> {
        lock(&self.times)
            .start
            .ok_or(Error::from_hresult(MF_E_NO_SAMPLE_TIMESTAMP))
    }
    fn SetSampleTime(&self, time: i64) -> Result<()> {
        lock(&self.times).start = Some(time);
        Ok(())
    }
    fn GetSampleDuration(&self) -> Result<i64> {
        lock(&self.times)
            .duration
            .ok_or(Error::from_hresult(MF_E_NO_SAMPLE_DURATION))
    }
    fn SetSampleDuration(&self, duration: i64) -> Result<()> {
        lock(&self.times).duration = Some(duration);
        Ok(())
    }
    fn GetBufferCount(&self) -> Result<u32> {
        Ok(lock(&self.buffers).len() as u32)
    }
    fn GetBufferByIndex(&self, index: u32) -> Result<IMFMediaBuffer> {
        let buffers = lock(&self.buffers);
        buffers
            .get(index as usize)
            .cloned()
            .ok_or(Error::from_hresult(E_INVALIDARG))
    }
    fn ConvertToContiguousBuffer(&self) -> Result<IMFMediaBuffer> {
        let mut buffers = lock(&self.buffers);
        match &buffers[..] {
            [] => fail(E_UNEXPECTED),
            [only] => Ok(only.clone()),
            several => {
                let mut data = Vec::new();
                for buffer in several {
                    read(buffer, |part| data.extend_from_slice(part))?;
                }
                let joined = filled(&data)?;
                let old = std::mem::replace(&mut *buffers, vec![joined.clone()]);
                drop(buffers);
                drop(old);
                Ok(joined)
            }
        }
    }
    fn AddBuffer(&self, buffer: Ref<IMFMediaBuffer>) -> Result<()> {
        lock(&self.buffers).push(buffer.ok()?.clone());
        Ok(())
    }
    fn RemoveBufferByIndex(&self, index: u32) -> Result<()> {
        let mut buffers = lock(&self.buffers);
        if index as usize >= buffers.len() {
            return fail(E_INVALIDARG);
        }
        let old = buffers.remove(index as usize);
        drop(buffers);
        drop(old);
        Ok(())
    }
    fn RemoveAllBuffers(&self) -> Result<()> {
        let old = std::mem::take(&mut *lock(&self.buffers));
        drop(old);
        Ok(())
    }
    fn GetTotalLength(&self) -> Result<u32> {
        let buffers = lock(&self.buffers).clone();
        // SAFETY: calls to objects.
        buffers
            .iter()
            .map(|buffer| unsafe { buffer.GetCurrentLength() })
            .sum()
    }
    fn CopyToBuffer(&self, target: Ref<IMFMediaBuffer>) -> Result<()> {
        let buffers = lock(&self.buffers).clone();
        let mut data = Vec::new();
        for buffer in &buffers {
            read(buffer, |part| data.extend_from_slice(part))?;
        }
        let mut fits = true;
        write(target.ok()?, |target| {
            fits = target.len() >= data.len();
            let length = if fits { data.len() } else { 0 };
            target[..length].copy_from_slice(&data[..length]);
            length
        })?;
        if fits {
            Ok(())
        } else {
            fail(MF_E_BUFFERTOOSMALL)
        }
    }
}

// --- Collections ---

#[implement(IMFCollection)]
#[derive(Default)]
struct Collection(Mutex<Vec<Option<IUnknown>>>);

impl IMFCollection_Impl for Collection_Impl {
    fn GetElementCount(&self) -> Result<u32> {
        Ok(lock(&self.0).len() as u32)
    }
    fn GetElement(&self, index: u32) -> Result<IUnknown> {
        let items = lock(&self.0);
        let item = items
            .get(index as usize)
            .ok_or(Error::from_hresult(E_INVALIDARG))?;
        item.clone().ok_or(Error::from_hresult(E_UNEXPECTED))
    }
    fn AddElement(&self, item: Ref<IUnknown>) -> Result<()> {
        lock(&self.0).push(item.cloned());
        Ok(())
    }
    fn RemoveElement(&self, index: u32) -> Result<IUnknown> {
        let mut items = lock(&self.0);
        if index as usize >= items.len() {
            return fail(E_INVALIDARG);
        }
        items
            .remove(index as usize)
            .ok_or(Error::from_hresult(E_UNEXPECTED))
    }
    fn InsertElementAt(&self, index: u32, item: Ref<IUnknown>) -> Result<()> {
        let mut items = lock(&self.0);
        let index = index as usize;
        if index >= items.len() {
            items.resize(index + 1, None);
            items[index] = item.cloned();
        } else {
            items.insert(index, item.cloned());
        }
        Ok(())
    }
    fn RemoveAllElements(&self) -> Result<()> {
        let old = std::mem::take(&mut *lock(&self.0));
        drop(old);
        Ok(())
    }
}

pub fn collection(items: Vec<IUnknown>) -> IMFCollection {
    Collection(Mutex::new(items.into_iter().map(Some).collect())).into()
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateCollection(target: *mut *mut c_void) -> HRESULT {
    guard(|| unsafe { give(target, collection(Vec::new())) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateSample(target: *mut *mut c_void) -> HRESULT {
    guard(|| unsafe { give(target, sample()) })
}

/// With a surface of Direct3D, or without anything to fill in later.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateVideoSampleFromSurface(
    surface: Ref<IUnknown>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let sample = sample();
        if let Some(surface) = surface.as_ref() {
            let buffer = texture(surface.cast()?, 0)?;
            unsafe { sample.AddBuffer(&buffer)? };
        }
        unsafe { give(target, sample) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateMemoryBuffer(size: u32, target: *mut *mut c_void) -> HRESULT {
    guard(|| unsafe { give(target, memory(size as usize, 64)?) })
}

/// The alignment comes with one less: 15 is of 16.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateAlignedMemoryBuffer(
    size: u32,
    alignment: u32,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe { give(target, memory(size as usize, alignment as usize + 1)?) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateMediaBufferWrapper(
    whole: Ref<IMFMediaBuffer>,
    start: u32,
    length: u32,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let whole = whole.ok()?.clone();
        let room = unsafe { whole.GetMaxLength()? };
        if start.checked_add(length).is_none_or(|end| end > room) {
            return fail(E_INVALIDARG);
        }
        let part = Part {
            whole,
            start,
            room: length,
            length: AtomicU32::new(length),
        };
        unsafe { give(target, IMFMediaBuffer::from(part)) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreate2DMediaBuffer(
    width: u32,
    height: u32,
    format: u32,
    is_bottom_up: BOOL,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let format = Format::from_guid(&format_guid(format));
        let format = format.ok_or(Error::from_hresult(MF_E_INVALIDMEDIATYPE))?;
        let buffer = flat(
            width as usize,
            height as usize,
            format,
            is_bottom_up.as_bool(),
        )?;
        unsafe { give(target, buffer) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateMediaBufferFromMediaType(
    kind: Ref<IMFMediaType>,
    duration: i64,
    size: u32,
    alignment: u32,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let kind = kind.ok()?;
        if let Ok(image) = crate::types::Image::read(kind) {
            let buffer = flat(image.width, image.height, image.format, false)?;
            return unsafe { give(target, buffer) };
        }
        let sound = crate::types::Sound::read(kind)?;
        let frames = (duration as i128 * sound.rate as i128 / SECOND as i128) as usize;
        let size = (frames * sound.block()).max(size as usize);
        unsafe { give(target, memory(size, alignment as usize + 1)?) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateDXGISurfaceBuffer(
    _id: *const GUID,
    surface: Ref<IUnknown>,
    index: u32,
    _is_bottom_up: BOOL,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe { give(target, texture(surface.ok()?.cast()?, index)?) })
}
