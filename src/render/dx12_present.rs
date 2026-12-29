//! DX12 renders the normal GPU frame, but hands its final pixels to the
//! redirected window DC. A flip-model swapchain bypasses that DC, leaving
//! BitBlt consumers with black or stale pixels even in a window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use anyhow::{Result, bail, ensure};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, ReleaseDC, SetDIBitsToDevice,
};
use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;
use winit::window::Window;

use super::{CaptureTarget, web_present::WebPresent};
use crate::render::frame_handoff::FrameHandoff;

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmFlush() -> i32;
}

pub(super) struct Presenter {
    worker: FrameHandoff,
    pixels: Arc<WindowPixels>,
    pub(super) target: CaptureTarget,
}

struct WindowPixels {
    window: Arc<Window>,
    hwnd: isize,
    device: wgpu::Device,
    size: wgpu::Extent3d,
    readback: wgpu::Buffer,
    pitch: u32,
    failed: AtomicBool,
}

impl Presenter {
    pub(super) fn new(
        device: &wgpu::Device,
        window: Arc<Window>,
        config: &wgpu::SurfaceConfiguration,
    ) -> Result<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            bail!("DX12 presentation needs a Win32 window");
        };
        ensure!(
            matches!(
                config.format,
                wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Bgra8Unorm
            ),
            "Expected a BGRA DX12 frame, got {:?}",
            config.format
        );
        log::info!("DX12 window capture enabled (BGRA window DC)");
        Ok(Self::allocate(device, window, handle.hwnd.get(), config))
    }

    pub(super) fn resized(&self, config: &wgpu::SurfaceConfiguration) -> Self {
        self.worker.waiter().wait();
        let pixels = &self.pixels;
        Self::allocate(&pixels.device, pixels.window.clone(), pixels.hwnd, config)
    }

    fn allocate(
        device: &wgpu::Device,
        window: Arc<Window>,
        hwnd: isize,
        config: &wgpu::SurfaceConfiguration,
    ) -> Self {
        let pitch = row_pitch(config.width);
        let target = CaptureTarget::new(device, config, config.format);
        let pixels = Arc::new(WindowPixels {
            window,
            hwnd,
            device: device.clone(),
            size: target.texture.size(),
            readback: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("DX12 window pixels"),
                size: u64::from(pitch) * u64::from(config.height),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            pitch,
            failed: AtomicBool::new(false),
        });
        Self {
            worker: FrameHandoff::new(),
            pixels,
            target,
        }
    }

    pub(super) fn present(&self, queue: &wgpu::Queue, conversion: Option<&WebPresent>, vsync: bool) {
        // SAFETY: the Arc keeps the HWND alive throughout the handoff.
        if unsafe { IsIconic(self.pixels.hwnd as _) } != 0 {
            return;
        }
        // Only the copy needs the previous mapping to be released. Let the
        // next frame render while this one waits for the GPU and compositor.
        // One staging buffer bounds latency and keeps the last frame visible
        // even if no further draws are requested.
        self.worker.waiter().wait();
        let pixels = self.pixels.clone();
        let texture = &self.target.texture;
        let mut encoder = pixels.device.create_command_encoder(&Default::default());
        if let Some(conversion) = conversion {
            conversion.encode(&mut encoder, texture);
        }
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &pixels.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pixels.pitch),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        let submission = queue.submit([encoder.finish()]);
        self.worker.send(move || pixels.display(submission, vsync));
    }
}

impl WindowPixels {
    fn display(&self, submission: wgpu::SubmissionIndex, vsync: bool) {
        let result = self.blit(submission);
        self.readback.unmap();
        if let Err(error) = result {
            if !self.failed.swap(true, Ordering::Relaxed) {
                log::warn!("DX12 window presentation failed: {error:#}");
            }
            return;
        }
        self.failed.store(false, Ordering::Relaxed);
        if vsync {
            // SAFETY: waits for composition with no borrowed handles.
            unsafe {
                DwmFlush();
            }
        }
    }

    fn blit(&self, submission: wgpu::SubmissionIndex) -> Result<()> {
        const TIMEOUT: Duration = Duration::from_secs(5);
        let slice = self.readback.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(TIMEOUT),
        })?;
        rx.recv_timeout(TIMEOUT)??;
        let bytes = slice.get_mapped_range()?;
        let size = self.size;
        let info = bitmap_info(self.pitch, size.height);
        let hwnd = self.hwnd as _;
        // SAFETY: the pinned window owns the HWND. Acquire and release its DC
        // on this thread. The mapped buffer spans pitch * height bytes and
        // stays mapped for the entire synchronous copy.
        let lines = unsafe {
            let dc = GetDC(hwnd);
            ensure!(!dc.is_null(), "GetDC failed");
            let lines = SetDIBitsToDevice(
                dc,
                0,
                0,
                size.width,
                size.height,
                0,
                0,
                0,
                size.height,
                bytes.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(hwnd, dc);
            lines
        };
        ensure!(lines > 0, "SetDIBitsToDevice returned {lines}");
        Ok(())
    }
}

fn row_pitch(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

// Treat GPU row padding as extra columns, cropping to the client width
// when copying. A negative height keeps the first row at the top.
fn bitmap_info(pitch: u32, height: u32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: (pitch / 4) as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn padded_bgra_bitmap_is_top_down() {
    assert_eq!(row_pitch(1920), 1920 * 4);
    let header = bitmap_info(row_pitch(1370), 811).bmiHeader;
    assert_eq!(header.biWidth, 1408);
    assert_eq!(header.biHeight, -811);
    assert_eq!(header.biBitCount, 32);
}
