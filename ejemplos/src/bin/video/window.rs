//! The window where it is played, and the colours that are seen in it.

use crate::Result;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub const WIDTH: i32 = 480;
pub const HEIGHT: i32 = 270;

pub struct Window(pub HWND);

unsafe extern "system" fn procedure(window: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // SAFETY: what the system gives is passed on.
    unsafe { DefWindowProcW(window, message, a, b) }
}

impl Window {
    pub fn new() -> Result<Self> {
        Self::with_size(WIDTH, HEIGHT)
    }

    pub fn with_size(width: i32, height: i32) -> Result<Self> {
        // SAFETY: calls with texts and structures that are there while they last.
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                lpszClassName: w!("VideoTest"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let style = WS_POPUP | WS_VISIBLE;
            let own = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                class.lpszClassName,
                w!("Vídeo"),
                style,
                100,
                80,
                width,
                height,
                None,
                None,
                None,
                None,
            )?;
            Ok(Self(own))
        }
    }

    /// The colour on each side.
    pub fn sides(&self) -> [[u8; 3]; 2] {
        // SAFETY: the window is ours.
        unsafe {
            let context = GetDC(Some(self.0));
            let sides = [WIDTH / 4, WIDTH * 3 / 4].map(|x| {
                let color = GetPixel(context, x, HEIGHT / 2).0.to_le_bytes();
                [color[0], color[1], color[2]]
            });
            ReleaseDC(Some(self.0), context);
            sides
        }
    }

    /// Attends to the messages until something happens.
    pub fn wait<T>(&self, what: &str, is_done: impl FnMut() -> Option<T>) -> Result<T> {
        self.wait_for(Duration::from_secs(12), what, is_done)
    }

    pub fn wait_for<T>(
        &self,
        most: Duration,
        what: &str,
        mut is_done: impl FnMut() -> Option<T>,
    ) -> Result<T> {
        let start = Instant::now();
        while start.elapsed() < most {
            // SAFETY: it fills in the message.
            unsafe {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&message);
                }
            }
            if let Some(done) = is_done() {
                return Ok(done);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(format!("no llega: {what}").into())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: it is ours.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
