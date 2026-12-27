//! Request a physical mode only on the selected output. winit 0.30 assumes
//! the driver accepts the chosen mode, so dry-run its exact request first.
use super::{MonitorHandle, ScreenSize};
use windows_sys::Win32::Graphics::Gdi::{
    CDS_TEST, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_INTERLACED,
    EnumDisplaySettingsExW,
};
use winit::monitor::VideoModeHandle;

fn priority(desktop: u32, refresh: u32) -> (u32, std::cmp::Reverse<u32>) {
    (desktop.abs_diff(refresh), std::cmp::Reverse(refresh))
}

pub(super) fn choose(monitor: &MonitorHandle, size: ScreenSize) -> Option<VideoModeHandle> {
    let device: Vec<_> = monitor.name()?.encode_utf16().chain([0]).collect();
    let desktop = monitor.refresh_rate_millihertz().unwrap_or(60_000);
    let mut candidates: Vec<_> = monitor
        .video_modes()
        .filter(|mode| {
            mode.size().width == size.width
                && mode.size().height == size.height
                && mode.bit_depth() == 32
                && mode.refresh_rate_millihertz() >= 30_000
        })
        .collect();
    #[cfg(all(test, tests_app))]
    eprintln!(
        "Output {:?} desktop {:?} @ {desktop} mHz, request {}x{}, matched {}",
        monitor.name(),
        monitor.size(),
        size.width,
        size.height,
        candidates.len()
    );
    candidates.sort_by_key(|mode| priority(desktop, mode.refresh_rate_millihertz()));
    candidates.into_iter().find(|mode| supported(&device, mode))
}

fn supported(device: &[u16], mode: &VideoModeHandle) -> bool {
    for index in 0..4096 {
        let mut config = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: device is a live null-terminated UTF-16 display name from
        // choose. config is writable and contains the documented byte size.
        if unsafe { EnumDisplaySettingsExW(device.as_ptr(), index, &mut config, 0) } == 0 {
            break;
        }
        if config.dmPelsWidth != mode.size().width
            || config.dmPelsHeight != mode.size().height
            || config.dmBitsPerPel != u32::from(mode.bit_depth())
            || config.dmDisplayFrequency.saturating_mul(1000) != mode.refresh_rate_millihertz()
        {
            continue;
        }
        // SAFETY: This DEVMODE describes a display, so dmDisplayFlags is the
        // active union member. Use the same first match as winit's mode set.
        if unsafe { config.Anonymous2.dmDisplayFlags } & DM_INTERLACED != 0 {
            return false;
        }
        // SAFETY: both pointers live for the call, and these are the driver's
        // own settings. CDS_TEST validates without changing the desktop.
        let test = unsafe {
            ChangeDisplaySettingsExW(
                device.as_ptr(),
                &config,
                std::ptr::null_mut(),
                CDS_TEST,
                std::ptr::null(),
            )
        };
        if test != DISP_CHANGE_SUCCESSFUL {
            log::debug!("Driver rejected exclusive display mode, result {test}");
        }
        #[cfg(all(test, tests_app))]
        eprintln!(
            "Display mode test {}x{} at {} Hz returned {test}",
            config.dmPelsWidth, config.dmPelsHeight, config.dmDisplayFrequency
        );
        return test == DISP_CHANGE_SUCCESSFUL;
    }
    false
}

#[cfg(all(test, tests_app))]
#[test]
fn keep_desktop_refresh_when_possible() {
    let best = |desktop| {
        [30, 60, 120, 144, 165]
            .into_iter()
            .min_by_key(|&hz| priority(desktop, hz))
    };
    assert_eq!(best(144), Some(144));
    assert_eq!(best(59), Some(60));
    assert_eq!(best(132), Some(144));
    assert_eq!(best(240), Some(165));
}

/// Run explicitly on a Windows desktop using its current, supported mode.
/// The window stays hidden; the driver and winit still execute both transitions.
#[cfg(all(test, tests_app))]
#[test]
#[ignore = "requires a Windows desktop and OREO_TEST_NATIVE_MODE=1"]
#[allow(
    deprecated,
    reason = "create a hidden test window before pumping events on Windows"
)]
fn native_window_roundtrip() {
    use winit::{
        dpi::PhysicalSize,
        event_loop::EventLoop,
        platform::windows::EventLoopBuilderExtWindows,
        window::{Fullscreen, Window},
    };
    if std::env::var("OREO_TEST_NATIVE_MODE").as_deref() != Ok("1") {
        return;
    }
    let loop_ = EventLoop::builder().with_any_thread(true).build().unwrap();
    let window = loop_
        .create_window(
            Window::default_attributes()
                .with_visible(false)
                .with_active(false)
                .with_inner_size(PhysicalSize::new(900, 600)),
        )
        .unwrap();
    let monitor = window.current_monitor().unwrap();
    let size = monitor.size();
    let saved = window.inner_size();
    let fallback = super::presentation(
        Some(monitor.clone()),
        Some(ScreenSize {
            width: 3211,
            height: 1607,
        }),
    );
    assert!(matches!(fallback, Fullscreen::Borderless(Some(_))));
    let mode = super::presentation(
        Some(monitor.clone()),
        Some(ScreenSize {
            width: size.width,
            height: size.height,
        }),
    );
    // Mode enumeration is not a guarantee. If Windows vetoed every
    // supported mode, exercise the actual fallback instead of forcing it.
    let kind = match &mode {
        Fullscreen::Exclusive(video) => {
            // The driver can reject the desktop rate while accepting a
            // lower refresh rate at this resolution.
            assert_eq!(video.monitor(), monitor);
            assert_eq!(video.size(), size);
            assert!(video.refresh_rate_millihertz() >= 30_000);
            "exclusive"
        }
        Fullscreen::Borderless(Some(output)) => {
            assert_eq!(output, &monitor);
            "borderless (driver declined exclusive)"
        }
        Fullscreen::Borderless(None) => panic!("lost the selected monitor"),
    };
    window.set_fullscreen(Some(mode.clone()));
    let active = window.fullscreen();
    let actual = window.inner_size();
    window.set_fullscreen(None);
    println!(
        "native window {saved:?} -> {actual:?} {kind} -> {:?}",
        window.inner_size()
    );
    assert_eq!(active, Some(mode));
    assert_eq!(actual, size);
    assert!(window.fullscreen().is_none());
    assert_eq!(window.inner_size(), saved);
    assert_eq!(window.current_monitor().unwrap().size(), size);
}
