//! Windows-only presentation and desktop switching. Keep the real client
//! rectangle unchanged: the renderer and pointer both use its pixel grid.

use std::ptr::{null, null_mut};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, LWA_ALPHA, SW_SHOWNOACTIVATE, SetLayeredWindowAttributes,
    ShowWindow, WS_DISABLED, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WS_POPUP,
};
use winit::event::WindowEvent;
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{Fullscreen, Window};

use super::PlatformWindow;

#[derive(Default)]
pub(crate) struct WindowsFullscreen {
    suspended: bool,
    shortcut: DesktopShortcut,
    // An owned popup dies with its winit owner. Zero records a failed attempt
    // so that we don't retry on every frame.
    popup: Option<isize>,
}

#[derive(Default)]
struct DesktopShortcut {
    win: Option<KeyCode>,
    // The gameplay modifier snapshot does not include the Windows keys.
    // Track both edges even after another key has cancelled a standalone tap.
    super_down: u8,
    alt: bool,
}

impl DesktopShortcut {
    fn key(&mut self, key: KeyCode, down: bool, modifiers: ModifiersState) -> bool {
        use KeyCode::*;
        let win_bit = match key {
            SuperLeft => 1,
            SuperRight => 2,
            _ => 0,
        };
        if down {
            self.win = (win_bit != 0
                && self.super_down == 0
                && !self.alt
                && (modifiers - ModifiersState::SUPER).is_empty())
            .then_some(key);
            self.super_down |= win_bit;
            self.alt = match key {
                AltLeft | AltRight => {
                    self.super_down == 0 && !modifiers.control_key() && !modifiers.super_key()
                }
                Tab | ShiftLeft | ShiftRight => self.alt,
                _ => false,
            };
        } else if matches!(key, AltLeft | AltRight) {
            self.alt = false;
        } else if win_bit != 0 {
            self.super_down &= !win_bit;
            return self.win.take() == Some(key);
        }
        false
    }

    fn lost_focus(&mut self) -> bool {
        // Windows can take focus before delivering Win-up or Alt+Tab.
        let switch = self.alt || self.win.is_some();
        *self = Self::default();
        switch
    }
}

impl PlatformWindow {
    /// Hide before teardown. Dropping an exclusive winit window goes through
    /// set_fullscreen(None), which restores its saved, visible windowed
    /// placement (including the caption) before the HWND is destroyed.
    pub(crate) fn hide_for_exit(&self) {
        let Some(native) = self.as_winit() else {
            return;
        };
        if native.is_visible() != Some(false) {
            set_transitions_disabled(native, true);
            native.set_visible(false);
        }
        if matches!(native.fullscreen(), Some(Fullscreen::Exclusive(_))) {
            // Release the display mode while hidden, without ever restoring
            // the windowed placement. No display handle has to survive exit.
            native.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
    }
}

impl WindowsFullscreen {
    pub(crate) fn window_event(
        &mut self,
        window: &PlatformWindow,
        event: &WindowEvent,
        modifiers: ModifiersState,
    ) {
        let switch = match event {
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } if !event.repeat => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    self.shortcut.key(key, event.state.is_pressed(), modifiers)
                } else {
                    self.shortcut = DesktopShortcut::default();
                    false
                }
            }
            WindowEvent::Focused(false) => self.shortcut.lost_focus(),
            WindowEvent::Focused(true) | WindowEvent::MouseInput { .. } => {
                self.shortcut = DesktopShortcut::default();
                false
            }
            WindowEvent::Moved(_) => {
                // Re-anchor to the current screen after a display change.
                if !self.suspended && self.popup.is_some() {
                    self.sync_capture(window, false);
                }
                false
            }
            _ => false,
        };
        if switch && !self.suspended
            && let Some(native) = window.as_winit()
            && let Some(Fullscreen::Exclusive(mode)) = native.fullscreen()
        {
            self.suspended = true;
            set_transitions_disabled(native, true);
            self.sync_capture(window, false);
            // Release the display mode and topmost flag without restoring
            // winit's saved windowed placement. Windows then minimizes and
            // restores a monitor-sized client with no caption in between.
            native.set_fullscreen(Some(Fullscreen::Borderless(Some(mode.monitor()))));
            native.set_minimized(true);
            log::info!("Suspended exclusive full screen for desktop switch");
        }
    }

    pub(crate) fn suspended(&self) -> bool {
        self.suspended
    }

    pub(crate) fn resume(&mut self, window: &PlatformWindow) {
        self.suspended = false;
        if let Some(native) = window.as_winit() {
            set_transitions_disabled(native, false);
        }
        window.request_redraw();
        log::info!("Restored full screen after desktop switch");
    }

    pub(crate) fn sync_capture(&mut self, window: &PlatformWindow, fullscreen: bool) {
        if !fullscreen {
            if let Some(handle) = self.popup.take().filter(|h| *h != 0) {
                // SAFETY: created by this event-loop thread for this live owner.
                unsafe { DestroyWindow(handle as HWND) };
            }
        } else if self.popup.is_none()
            && let Some(native) = window.as_winit()
            && !native.is_minimized().unwrap_or(false)
        {
            self.popup = Some(match composition_popup(native) {
                Ok(handle) => {
                    log::info!("Full-screen desktop capture enabled");
                    handle as isize
                }
                Err(error) => {
                    log::warn!("Full-screen desktop capture unavailable: {error}");
                    0
                }
            });
        }
    }
}

/// Suppress the shell's shrink/expand effect only for this game's desktop
/// switch. Leave the system animation preference and other windows alone.
fn set_transitions_disabled(window: &Window, disabled: bool) {
    const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: HWND,
            attribute: u32,
            value: *const std::ffi::c_void,
            size: u32,
        ) -> i32;
    }

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(native) = handle.as_raw() else {
        return;
    };
    let value = i32::from(disabled);
    // SAFETY: the borrowed window owns this live HWND. The attribute takes
    // a Win32 BOOL, and the pointer remains valid until DWM returns.
    let result = unsafe {
        DwmSetWindowAttribute(
            native.hwnd.get() as HWND,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            std::ptr::from_ref(&value).cast(),
            size_of::<i32>() as u32,
        )
    };
    if result < 0 {
        log::debug!("Cannot update fullscreen transition animation: {result:#x}");
    }
}

/// A monitor-sized flip surface can leave GDI desktop captures black or
/// frozen. On affected drivers an overlapping, fully transparent owned
/// window keeps desktop composition active, even for exclusive video modes.
/// It cannot receive clicks, focus, taskbar buttons or Alt+Tab entries.
fn composition_popup(window: &Window) -> anyhow::Result<HWND> {
    let RawWindowHandle::Win32(owner) = window.window_handle()?.as_raw() else {
        anyhow::bail!("Win32 window unavailable");
    };
    let pos = window.inner_position()?;
    // SAFETY: the owner lives through this call. STATIC is a built-in class,
    // the class string is terminated, and no custom window procedure or
    // pointer to borrowed data is installed. The popup starts hidden.
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            windows_sys::core::w!("STATIC"),
            null(),
            WS_POPUP | WS_DISABLED,
            pos.x, pos.y, 1, 1,
            owner.hwnd.get() as HWND,
            null_mut(), null_mut(), null(),
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        if SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA) == 0 {
            let error = std::io::Error::last_os_error();
            DestroyWindow(hwnd);
            return Err(error.into());
        }
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(hwnd)
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use KeyCode::*;

    #[test]
    fn win_tap_switches_once_on_release_or_shell_focus_loss() {
        let mut keys = DesktopShortcut::default();
        for key in [SuperLeft, SuperRight] {
            assert!(!keys.key(key, true, ModifiersState::empty()));
            assert!(keys.key(key, false, ModifiersState::SUPER));
            assert!(!keys.lost_focus());
            // Some input paths report the Win modifier before key-down.
            assert!(!keys.key(key, true, ModifiersState::SUPER));
            assert!(keys.lost_focus());
            assert!(!keys.key(key, false, ModifiersState::empty()));
        }
    }

    #[test]
    fn capture_shortcuts_leave_the_picture_visible() {
        let mut keys = DesktopShortcut::default();
        for chord in [
            &[SuperLeft, ShiftLeft, KeyS][..],
            &[ShiftLeft, SuperLeft, KeyS],
            &[SuperRight, ShiftRight],
            &[ControlLeft, AltLeft, KeyA],
            &[SuperLeft, KeyG],
        ] {
            let mut modifiers = ModifiersState::empty();
            for &key in chord {
                assert!(!keys.key(key, true, modifiers));
                modifiers |= match key {
                    ControlLeft => ModifiersState::CONTROL,
                    ShiftLeft | ShiftRight => ModifiersState::SHIFT,
                    SuperLeft | SuperRight => ModifiersState::SUPER,
                    _ => ModifiersState::empty(),
                };
            }
            assert!(!keys.lost_focus());
            for &key in chord.iter().rev() {
                assert!(!keys.key(key, false, modifiers));
            }
        }
    }

    #[test]
    fn windows_chords_survive_missing_super_modifier_including_both_sides() {
        let empty = ModifiersState::empty();
        for combo in [
            &[SuperLeft, AltRight][..],
            &[SuperRight, ShiftLeft, AltLeft],
            &[SuperRight, SuperLeft],
            &[AltLeft, SuperRight],
        ] {
            let mut keys = DesktopShortcut::default();
            for &k in combo {
                assert!(!keys.key(k, true, empty));
            }
            assert!(!keys.lost_focus());
            for &k in combo {
                assert!(!keys.key(k, true, empty));
            }
            for &k in combo.iter().rev() {
                assert!(!keys.key(k, false, empty));
            }
            assert!(!keys.lost_focus());
            assert!(!keys.key(SuperLeft, true, empty));
            assert!(keys.key(SuperLeft, false, empty));
        }
    }

    #[test]
    fn alt_tab_requires_focus_loss_and_alt_enter_is_left_to_the_game() {
        let mut keys = DesktopShortcut::default();
        assert!(!keys.lost_focus());
        assert!(!keys.key(AltLeft, true, ModifiersState::empty()));
        assert!(!keys.key(Tab, true, ModifiersState::ALT));
        assert!(keys.lost_focus());
        assert!(!keys.key(AltLeft, true, ModifiersState::empty()));
        assert!(!keys.key(Enter, true, ModifiersState::ALT));
        assert!(!keys.lost_focus());
    }
}
