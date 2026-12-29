//! DX12 renders the normal GPU frame, but hands its final pixels to the
//! redirected window DC. A flip-model swapchain bypasses that DC, leaving
//! BitBlt consumers with black or stale pixels even in a window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use anyhow::{Result, bail, ensure};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetClipBox, GetDC, NULLREGION, ReleaseDC,
    SetDIBitsToDevice,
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

/// CPU readback is costly (about 1.85 GiB/s at 4K60, before GDI).
/// Only opt in for a legacy capture tool that actually needs a window DC.
pub(super) fn requested(backend: wgpu::Backend, hidden: bool, option: Option<&str>) -> bool {
    backend == wgpu::Backend::Dx12 && !hidden && option == Some("1")
}

impl Presenter {
    pub(super) fn failed(&self) -> bool {
        self.pixels.failed.load(Ordering::Acquire)
    }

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
        let presenter = Self::allocate(device, window, handle.hwnd.get(), config)?;
        log::info!("DX12 window capture enabled (BGRA window DC)");
        Ok(presenter)
    }

    pub(super) fn resized(&self, config: &wgpu::SurfaceConfiguration) -> Option<Self> {
        self.worker.waiter().wait();
        if self.failed() {
            return None;
        }
        let pixels = &self.pixels;
        match Self::allocate(&pixels.device, pixels.window.clone(), pixels.hwnd, config) {
            Ok(presenter) => Some(presenter),
            Err(e) => {
                // The old dimensions must never be copied into the new
                // window. Acquisition will recreate a DXGI surface.
                pixels.failed.store(true, Ordering::Release);
                log::warn!("DX12 window capture resize failed: {e:#}");
                None
            }
        }
    }

    fn allocate(
        device: &wgpu::Device,
        window: Arc<Window>,
        hwnd: isize,
        config: &wgpu::SurfaceConfiguration,
    ) -> Result<Self> {
        let pitch = checked_pitch(config.width, config.height, &device.limits())?;
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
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
        // Both allocations are optional. Pop every scope before handling
        // errors so a failed resize cannot swallow later device failures.
        let validation = super::block_on(validation.pop());
        let internal = super::block_on(internal.pop());
        let memory = super::block_on(memory.pop());
        if let Some(error) = validation.or(internal).or(memory) {
            bail!("cannot allocate window capture texture or staging buffer: {error}");
        }
        Ok(Self {
            worker: FrameHandoff::new(),
            pixels,
            target,
        })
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
        if self.failed() {
            return;
        }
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
        if let Err(error) = result {
            if !self.failed.swap(true, Ordering::Release) {
                log::warn!("DX12 window presentation failed: {error:#}");
            }
            return;
        }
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
        // Only unmap a successful mapping. A failed or timed-out request
        // retires this presenter, including its staging buffer.
        struct Mapped<'a>(&'a wgpu::Buffer);
        impl Drop for Mapped<'_> {
            fn drop(&mut self) {
                self.0.unmap();
            }
        }
        let _mapping = Mapped(&self.readback);
        let bytes = slice.get_mapped_range()?;
        let size = self.size;
        let info = bitmap_info(self.pitch, size.height);
        let hwnd = self.hwnd as _;
        // SAFETY: the pinned window owns the HWND. Acquire and release its DC
        // on this thread. The mapped buffer spans pitch * height bytes and
        // stays mapped for the entire synchronous copy.
        let (lines, hidden) = unsafe {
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
            // A window can be covered, clipped or minimized during the GPU copy.
            // A partial copy to the visible region is still a successful frame.
            let hidden = lines == 0
                && (IsIconic(hwnd) != 0
                    || GetClipBox(dc, &mut windows_sys::Win32::Foundation::RECT::default())
                        == NULLREGION);
            ReleaseDC(hwnd, dc);
            (lines, hidden)
        };
        ensure!(lines > 0 || hidden, "SetDIBitsToDevice returned {lines}");
        Ok(())
    }
}

fn checked_pitch(width: u32, height: u32, limits: &wgpu::Limits) -> Result<u32> {
    let max = limits.max_texture_dimension_2d;
    ensure!(
        width > 0 && height > 0 && width <= max && height <= max && height <= i32::MAX as u32,
        "window capture size {width}x{height} exceeds device limits"
    );
    ensure!(
        width <= (u32::MAX - wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) / 4,
        "invalid BGRA row width"
    );
    let pitch = row_pitch(width);
    let bytes = u64::from(pitch) * u64::from(height);
    ensure!(
        bytes <= limits.max_buffer_size,
        "capture buffer needs {bytes} bytes, device allows {}",
        limits.max_buffer_size
    );
    Ok(pitch)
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
fn reject_oversized_padded_readback_before_allocating() {
    let mut limits = wgpu::Limits {
        max_texture_dimension_2d: 16384,
        max_buffer_size: 256 << 20,
        ..Default::default()
    };
    assert_eq!(checked_pitch(3840, 2160, &limits).unwrap(), 15360);
    assert!(checked_pitch(12288, 5760, &limits).is_err());
    assert!(checked_pitch(u32::MAX, 1, &limits).is_err());
    assert!(checked_pitch(0, 1, &limits).is_err());
    assert!(checked_pitch(1, 0, &limits).is_err());
    limits.max_buffer_size = 4 * 1370 * 811;
    assert!(checked_pitch(1370, 811, &limits).is_err());
    limits.max_buffer_size = 4 * 1408 * 811;
    assert_eq!(checked_pitch(1370, 811, &limits).unwrap(), 1408 * 4);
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

#[cfg(all(test, tests_render_a_r))]
#[test]
fn dx12_window_dc_only_for_opted_in_visible_windows() {
    use wgpu::Backend::*;
    for opt in [None, Some("0"), Some("true"), Some("")] {
        assert!(!requested(Dx12, false, opt));
    }
    assert!(requested(Dx12, false, Some("1")));
    assert!(!requested(Dx12, true, Some("1")));
    assert!(!requested(Vulkan, false, Some("1")));
}

// Run in an isolated test process (winit permits only one event loop).
#[cfg(all(test, tests_render_a_r))]
#[test]
#[ignore = "requires a Windows DX12 desktop and OREO_DX12_WINDOW_CAPTURE=1"]
#[allow(
    deprecated,
    reason = "create a non-activating test HWND before pumping events"
)]
fn dx12_window_stages_resizes_and_restores_dxgi() {
    use winit::{
        dpi::PhysicalSize, event_loop::EventLoop, platform::windows::EventLoopBuilderExtWindows,
        window::Window,
    };
    if std::env::var("OREO_DX12_WINDOW_CAPTURE").as_deref() != Ok("1") {
        return;
    }
    let events = EventLoop::builder().with_any_thread(true).build().unwrap();
    // Exercise the normal presentation code without putting anything on
    // the user's desktop. A hidden-capture context would skip this path.
    let window = Arc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_active(false)
                    .with_inner_size(PhysicalSize::new(531, 287)),
            )
            .unwrap(),
    );
    let mut gpu = super::GpuContext::new(
        window,
        events.owned_display_handle(),
        false,
        wgpu::Backends::DX12,
        false,
        |a| eprintln!("DX12 DC test on {}", a.name),
    )
    .unwrap();
    for (w, h) in [(531, 287), (801, 451)] {
        gpu.resize(w, h);
        let frame = gpu.acquire_frame().unwrap().unwrap();
        let (p, _) = frame.dx12_present.as_ref().expect("DC must be active");
        let presenter = p.clone();
        assert_eq!(
            [presenter.pixels.size.width, presenter.pixels.size.height],
            [w, h]
        );
        frame.present(gpu.queue());
        presenter.worker.waiter().wait();
        assert!(
            !presenter.failed(),
            "copy must survive a fully occluded client"
        );
        eprintln!("DC copy {w}x{h}, row pitch {}", presenter.pixels.pitch);
    }
    let failed = gpu.dx12_present.lock().unwrap().as_ref().unwrap().clone();
    let mut refused = gpu.config().clone();
    refused.width = u32::MAX;
    assert!(failed.resized(&refused).is_none());
    assert!(failed.failed());
    gpu.resize(531, 287);
    let recovered = gpu.acquire_frame().unwrap();
    assert!(gpu.dx12_present.lock().unwrap().is_none());
    assert!(gpu.surface.lock().unwrap().is_some());
    // Hidden windows may return no swapchain frame.
    if let Some(frame) = recovered {
        assert!(frame.dx12_present.is_none());
        assert!(frame.surface.is_some());
        frame.present(gpu.queue());
    }
    eprintln!("DXGI restored after oversized window allocation was refused");
}
