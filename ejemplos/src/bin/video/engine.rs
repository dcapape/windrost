//! `IMFMediaEngine`, the one of the browsers, in a window and giving the images to a texture.

use crate::reader::attributes;
use crate::window::Window;
use crate::{Result, SIZE, create, function, named, second_of};
use std::ffi::c_void;
use std::path::Path;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{BSTR, GUID, HRESULT, Interface, implement};

const FACTORY: GUID = GUID::from_u128(0xb44392da_499b_446b_a4cb_005fead0e6d5);

type Heard = Arc<Mutex<Vec<i32>>>;

#[implement(IMFMediaEngineNotify)]
struct Listener(Heard);

impl IMFMediaEngineNotify_Impl for Listener_Impl {
    fn EventNotify(&self, event: u32, _first: usize, _second: u32) -> windows::core::Result<()> {
        self.0.lock().unwrap().push(event as i32);
        Ok(())
    }
}

/// The colours of the image that is seen now, in a texture, as games do.
fn sides_in_texture(
    engine: &IMFMediaEngine,
    device: &ID3D11Device,
    [texture, copy]: &[ID3D11Texture2D; 2],
) -> Result<[[u8; 3]; 2]> {
    let [width, height] = SIZE.map(|side| side as i32);
    let area = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    // SAFETY: the same, and the memory of the copy is there while it is mapped.
    unsafe {
        engine.TransferVideoFrame(texture, None, &area, None)?;
        let context = device.GetImmediateContext()?;
        context.CopyResource(copy, texture);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let line = mapped
            .pData
            .cast::<u8>()
            .add(height as usize / 2 * mapped.RowPitch as usize);
        let sides = [width / 4, width * 3 / 4].map(|x| {
            let pixel = std::slice::from_raw_parts(line.add(x as usize * 4), 4);
            [pixel[2], pixel[1], pixel[0]]
        });
        context.Unmap(copy, 0);
        Ok(sides)
    }
}

/// With Direct3D 11, which is asked for by hand because it needs more memory than the rest.
pub fn textures(folder: &Path) -> Result {
    let window = Window::new()?;
    let (mut device, mut token) = (None, 0);
    // SAFETY: calls to objects, with places to leave things.
    unsafe {
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let hardware = D3D_DRIVER_TYPE_HARDWARE;
        let none = HMODULE::default();
        let version = D3D11_SDK_VERSION;
        // Without asking for the DLL at the start: in the other tests it is not there.
        type Create = unsafe extern "system" fn(
            *mut c_void,
            D3D_DRIVER_TYPE,
            HMODULE,
            D3D11_CREATE_DEVICE_FLAG,
            *const c_void,
            u32,
            u32,
            *mut Option<ID3D11Device>,
            *mut c_void,
            *mut c_void,
        ) -> HRESULT;
        let start: Create = std::mem::transmute(named("d3d11.dll", "D3D11CreateDevice")?);
        let null = std::ptr::null_mut();
        start(
            null,
            hardware,
            none,
            flags,
            null,
            0,
            version,
            &mut device,
            null,
            null,
        )
        .ok()?;
        let device = device.ok_or("no hay Direct3D 11")?;
        let texture = |usage, uses: u32, access: u32| -> Result<ID3D11Texture2D> {
            let shape = D3D11_TEXTURE2D_DESC {
                Width: SIZE[0],
                Height: SIZE[1],
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: usage,
                BindFlags: uses,
                CPUAccessFlags: access,
                MiscFlags: 0,
            };
            let mut made = None;
            device.CreateTexture2D(&shape, None, Some(&mut made))?;
            Ok(made.ok_or("no hay textura")?)
        };
        let own = [
            texture(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET.0 as u32, 0)?,
            texture(D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32)?,
        ];
        type Make = unsafe extern "system" fn(*mut u32, *mut *mut c_void) -> HRESULT;
        let make: Make = std::mem::transmute(function("mfplat.dll", "MFCreateDXGIDeviceManager")?);
        let mut manager = std::ptr::null_mut();
        make(&mut token, &mut manager).ok()?;
        let manager = IMFDXGIDeviceManager::from_raw(manager);
        manager.ResetDevice(&device, token)?;
        let factory: IMFMediaEngineClassFactory = create(&FACTORY)?;
        let callback: IMFMediaEngineNotify = Listener(Heard::default()).into();
        let list = attributes()?;
        list.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &callback)?;
        list.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
        list.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, 87)?;
        let engine = factory.CreateInstance(0, &list)?;
        engine.SetMuted(true)?;
        engine.SetAutoPlay(true)?;
        engine.SetSource(&BSTR::from(folder.join("h264.mp4").display().to_string()))?;
        for second in 0..3 {
            window.wait("la textura con su color", || {
                engine.OnVideoStreamTick().ok()?;
                let own = second_of(sides_in_texture(&engine, &device, &own).ok()?);
                (own == Some(second)).then_some(())
            })?;
            println!("  una textura con el color {second}");
        }
        engine.Shutdown()?;
    }
    Ok(())
}

pub fn run(folder: &Path) -> Result {
    let window = Window::new()?;
    let factory: IMFMediaEngineClassFactory = create(&FACTORY)?;
    let heard = Heard::default();
    let callback: IMFMediaEngineNotify = Listener(heard.clone()).into();
    let list = attributes()?;
    let wait = |event: MF_MEDIA_ENGINE_EVENT, what: &str| {
        window.wait(what, || {
            let mut heard = heard.lock().unwrap();
            let failed = heard.contains(&MF_MEDIA_ENGINE_EVENT_ERROR.0);
            let at = heard.iter().position(|own| *own == event.0 || failed)?;
            heard.drain(..=at);
            Some(())
        })?;
        println!("  {what}");
        Result::Ok(())
    };
    // SAFETY: the same.
    unsafe {
        list.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &callback)?;
        list.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, 87)?;
        list.SetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND, window.0.0 as u64)?;
        let engine = factory.CreateInstance(0, &list)?;
        let can =
            engine.CanPlayType(&BSTR::from("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\""))?;
        let cannot = engine.CanPlayType(&BSTR::from("video/x-ms-wmv"))?;
        println!("  puede: {}, {}", can.0, cannot.0);
        engine.SetMuted(true)?;
        engine.SetSource(&BSTR::from(folder.join("hevc.mp4").display().to_string()))?;
        wait(MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA, "sabe cómo es")?;
        wait(MF_MEDIA_ENGINE_EVENT_CANPLAY, "puede empezar")?;
        if let Some(code) = engine.GetError().ok().map(|error| error.GetErrorCode()) {
            return Err(format!("el motor da el error {code}").into());
        }
        println!(
            "  dura {} s, parado {}",
            engine.GetDuration(),
            engine.IsPaused().as_bool()
        );
        if second_of(window.sides()) != Some(0) {
            return Err("la primera imagen no es la que toca".into());
        }
        engine.Play()?;
        wait(MF_MEDIA_ENGINE_EVENT_PLAYING, "empieza")?;
        window.wait("la imagen del segundo color", || {
            (second_of(window.sides()) == Some(1)).then_some(())
        })?;
        let time = engine.GetCurrentTime();
        if !(0.95..1.25).contains(&time) {
            return Err(format!("el segundo color llega en {time}").into());
        }
        engine.SetCurrentTime(2.5)?;
        wait(MF_MEDIA_ENGINE_EVENT_SEEKED, "salta")?;
        window.wait("la imagen del tercer color", || {
            (second_of(window.sides()) == Some(2)).then_some(())
        })?;
        wait(MF_MEDIA_ENGINE_EVENT_ENDED, "acaba")?;
        engine.Shutdown()?;
    }
    Ok(())
}
