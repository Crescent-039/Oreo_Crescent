//! Request a physical mode only on the selected output. winit 0.30 assumes
//! the driver accepts the chosen mode, so dry-run its exact request first.
use super::{MonitorHandle, ScreenSize};
use windows_sys::Win32::Graphics::Gdi::{
    CDS_FULLSCREEN, CDS_TEST, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    DM_INTERLACED, EnumDisplaySettingsExW,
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
                CDS_TEST | CDS_FULLSCREEN,
                std::ptr::null(),
            )
        };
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
}
