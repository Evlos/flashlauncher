//! GPUI user interface: launcher popup, Settings window, controller.

use gpui::{App, AppContext as _, KeyBinding, Window, WindowAppearance, actions};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;

use crate::config::Config;
use crate::icon_cache::IconCache;
use crate::platform::{PlatformClient, PlatformEvent};

pub mod controller;
pub mod launcher_view;
pub mod settings_view;
pub mod text_input;
pub mod theme;

actions!(
    flashlauncher,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
        Cancel,
        SelectPrev,
        SelectNext,
        PageUp,
        PageDown,
        SettingsSave,
        SettingsCancel,
        AddDirectory,
    ]
);

/// Raw HWND of a GPUI window for Win32 helpers (clipboard owner, DWM, icon).
pub fn window_hwnd(window: &Window) -> Option<HWND> {
    // `Window::window_handle` (gpui handle) shadows the raw-window-handle trait
    // method, so call the trait method explicitly.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(HWND(win32.hwnd.get() as *mut std::ffi::c_void)),
        _ => None,
    }
}

pub fn is_dark_appearance(window: &Window) -> bool {
    matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

pub fn ui_bindings() -> Vec<KeyBinding> {
    let mut bindings = text_input::bindings();
    bindings.extend([
        KeyBinding::new("up", SelectPrev, Some("Launcher")),
        KeyBinding::new("down", SelectNext, Some("Launcher")),
        KeyBinding::new("pageup", PageUp, Some("Launcher")),
        KeyBinding::new("pagedown", PageDown, Some("Launcher")),
        KeyBinding::new("enter", Submit, Some("Launcher")),
        KeyBinding::new("escape", Cancel, Some("Launcher")),
        KeyBinding::new("escape", SettingsCancel, Some("Settings")),
        KeyBinding::new("ctrl-s", SettingsSave, Some("Settings")),
        KeyBinding::new("enter", AddDirectory, Some("AddDirectory")),
    ]);
    bindings
}

/// Wire up controller, platform event loops, icon worker and optional initial window.
pub fn start(
    cx: &mut App,
    cfg: Config,
    config_path: std::path::PathBuf,
    platform: PlatformClient,
    platform_rx: async_channel::Receiver<PlatformEvent>,
    show_popup: bool,
    open_settings: bool,
) {
    cx.bind_keys(ui_bindings());

    let icons_arc = std::sync::Arc::new(IconCache::new());
    let (icon_notify_tx, icon_notify_rx) = async_channel::unbounded::<()>();
    let prefetch_tx = controller::spawn_icon_worker(icons_arc.clone(), icon_notify_tx);

    let platform_for_controller = platform.clone();
    let controller = cx.new(|_cx| {
        controller::Controller::new(
            config_path,
            cfg,
            platform_for_controller,
            icons_arc,
            prefetch_tx,
        )
    });

    // Platform events -> controller (foreground).
    {
        let controller = controller.clone();
        cx.spawn(async move |cx| {
            while let Ok(ev) = platform_rx.recv().await {
                let _ = cx.update(|cx| {
                    controller.update(cx, |this, cx| this.handle_platform_event(ev, cx));
                });
            }
        })
        .detach();
    }

    // Icon worker notifications -> repaint popup (without rescanning/filtering).
    {
        let controller = controller.clone();
        cx.spawn(async move |cx| {
            while icon_notify_rx.recv().await.is_ok() {
                let _ = cx.update(|cx| {
                    controller.update(cx, |this, cx| this.on_icons_ready(cx));
                });
            }
        })
        .detach();
    }

    controller.update(cx, |this, cx| this.start_scan(cx));

    if open_settings {
        controller.update(cx, |this, cx| this.open_settings(cx));
    } else if show_popup {
        controller.update(cx, |this, cx| this.open_popup(cx));
    }
}
