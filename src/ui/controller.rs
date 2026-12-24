//! Application controller: owns configuration, search index, icon cache,
//! platform client and window handles; coordinates scanning, hotkey changes,
//! popup/settings windows and tray events.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_channel::Sender;
use gpui::{
    App, AppContext as _, Bounds, Context, DisplayId, RenderImage, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px,
    size,
};

use crate::config::{Config, save_config};
use crate::icon_cache::{IconCache, render_image_from_bgra};
use crate::launcher::{generate_calculator_icon_bgra, generate_launcher_icon_bgra};
use crate::platform::{self, PlatformClient, PlatformEvent};
use crate::scanner::{directories_label, scan_directories};
use crate::search::SearchIndex;
use crate::usage::{UsageStats, usage_path_for_config};

use super::launcher_view::LauncherView;
use super::settings_view::SettingsView;

pub struct Controller {
    pub config_path: PathBuf,
    pub config: Config,
    pub index: SearchIndex,
    pub usage: UsageStats,
    pub scanning: bool,
    pub effective_hotkey: String,
    pub icons: Arc<IconCache>,
    prefetch_tx: Sender<Vec<PathBuf>>,
    pub platform: PlatformClient,
    pub popup_window: Option<WindowHandle<LauncherView>>,
    pub settings_window: Option<WindowHandle<SettingsView>>,
    pub app_icon: Option<Arc<RenderImage>>,
    pub calc_icon: Option<Arc<RenderImage>>,
    popup_opening: bool,
    scan_generation: u64,
}

/// Visible work area of the monitor under the cursor, in GPUI logical pixels.
fn cursor_work_area(cx: &App) -> (Option<DisplayId>, f32, f32, f32, f32) {
    let monitor = platform::cursor_monitor_id();
    let displays = cx.displays();
    let display = displays
        .iter()
        .find(|d| d.id() == DisplayId::new(monitor))
        .or_else(|| displays.first());
    match display {
        Some(d) => {
            let b = d.visible_bounds();
            (
                Some(d.id()),
                b.origin.x.as_f32(),
                b.origin.y.as_f32(),
                b.size.width.as_f32(),
                b.size.height.as_f32(),
            )
        }
        None => (None, 0.0, 0.0, 1920.0, 1080.0),
    }
}

impl Controller {
    pub fn new(
        config_path: PathBuf,
        config: Config,
        platform: PlatformClient,
        icons: Arc<IconCache>,
        prefetch_tx: Sender<Vec<PathBuf>>,
    ) -> Self {
        let app_icon = render_image_from_bgra(48, 48, generate_launcher_icon_bgra(48));
        let calc_icon = render_image_from_bgra(48, 48, generate_calculator_icon_bgra(48));
        let usage = UsageStats::load(usage_path_for_config(&config_path));
        Self {
            config_path,
            effective_hotkey: config.hotkey.clone(),
            config,
            index: SearchIndex::empty(),
            usage,
            scanning: false,
            icons,
            prefetch_tx,
            platform,
            popup_window: None,
            settings_window: None,
            app_icon,
            calc_icon,
            popup_opening: false,
            scan_generation: 0,
        }
    }

    pub fn request_icon_prefetch(&self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            let _ = self.prefetch_tx.try_send(paths);
        }
    }

    pub fn directories_label(&self) -> String {
        directories_label(&self.config.directories)
    }

    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;
        self.scanning = true;

        let dirs = self.config.directories.clone();
        let recursive = self.config.recursive;
        let task = cx
            .background_executor()
            .spawn(async move { scan_directories(&dirs, recursive) });

        cx.spawn(async move |this, cx| {
            let entries = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.scan_generation != generation {
                    return;
                }
                this.scanning = false;
                this.index = SearchIndex::new(entries);
                cx.notify();
            });
        })
        .detach();

        cx.notify();
    }

    pub fn handle_platform_event(&mut self, event: PlatformEvent, cx: &mut Context<Self>) {
        match event {
            PlatformEvent::TogglePopup => self.toggle_popup(cx),
            PlatformEvent::ShowPopup => self.show_popup(cx),
            PlatformEvent::Quit => cx.quit(),
            PlatformEvent::HotkeyApplied {
                configured: _,
                effective,
            } => {
                self.effective_hotkey = effective.unwrap_or_else(|| self.config.hotkey.clone());
                cx.notify();
            }
        }
    }

    /// Record a successful executable launch and persist the count.
    pub fn record_exe_open(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.usage.increment_path(path);
        cx.notify();
    }

    /// Record opening the built-in Settings target and persist the count.
    pub fn record_settings_open(&mut self, cx: &mut Context<Self>) {
        self.usage.increment_settings();
        cx.notify();
    }

    /// Record a successful calculator copy (expression/result + open count).
    pub fn record_calc_use(&mut self, expr: &str, result: &str, cx: &mut Context<Self>) {
        self.usage.record_calc(expr, result);
        cx.notify();
    }

    /// Re-use the last calculator result from the default target list.
    pub fn record_calc_reuse(&mut self, cx: &mut Context<Self>) {
        self.usage.bump_calc();
        cx.notify();
    }

    pub fn on_icons_ready(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.popup_window {
            let _ = handle.update(cx, |_view, _window, cx| cx.notify());
        }
    }

    pub fn toggle_popup(&mut self, cx: &mut Context<Self>) {
        if self.popup_opening {
            return;
        }
        if let Some(handle) = self.popup_window {
            if handle
                .update(cx, |_view, window, _cx| window.remove_window())
                .is_ok()
            {
                self.popup_window = None;
                cx.notify();
                return;
            }
            self.popup_window = None;
        }
        self.open_popup(cx);
    }

    pub fn show_popup(&mut self, cx: &mut Context<Self>) {
        if self.popup_opening {
            return;
        }
        if let Some(handle) = self.popup_window {
            if handle
                .update(cx, |view, window, cx| {
                    window.activate_window();
                    view.focus_input(window, cx);
                })
                .is_ok()
            {
                return;
            }
            self.popup_window = None;
        }
        self.open_popup(cx);
    }

    pub fn open_popup(&mut self, cx: &mut Context<Self>) {
        if self.popup_opening {
            return;
        }
        self.popup_opening = true;
        // Rescan on every show (results already available stay visible).
        self.start_scan(cx);

        let (display_id, left, top, area_w, area_h) = cursor_work_area(cx);
        let width = crate::layout::WINDOW_WIDTH;
        let height = crate::layout::WINDOW_HEIGHT;
        let x = left + (area_w - width) / 2.0;
        let y = top + (area_h - height) / 3.0;
        let bounds = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: None,
            focus: true,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: true,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };

        let controller = cx.entity();
        let build_controller = controller.clone();
        let opening = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| LauncherView::new(build_controller.clone(), window, cx));
            let focus = view.read(cx).input_focus(cx);
            window.focus(&focus, cx);
            view
        });

        cx.spawn(async move |_this, cx| {
            let result = opening.await;
            let _ = cx.update(|cx| {
                controller.update(cx, |this, cx| {
                    this.popup_opening = false;
                    if let Ok(handle) = result {
                        this.popup_window = Some(handle);
                        let _ = handle.update(cx, |_view, window, _cx| {
                            window.activate_window();
                        });
                    }
                    cx.notify();
                });
                cx.activate(true);
            });
        })
        .detach();
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.settings_window {
            if handle
                .update(cx, |view, window, cx| {
                    window.activate_window();
                    view.focus_root(window, cx);
                })
                .is_ok()
            {
                return;
            }
            self.settings_window = None;
        }

        let (display_id, left, top, area_w, area_h) = cursor_work_area(cx);
        let width = 780.0_f32.min((area_w - 32.0).max(640.0));
        let height = 740.0_f32.min((area_h - 32.0).max(540.0));
        let x = left + (area_w - width) / 2.0;
        let y = top + (area_h - height) / 2.0;
        let bounds = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(TitlebarOptions {
                title: Some("Settings — FlashLauncher".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_movable: true,
            is_resizable: true,
            is_minimizable: true,
            window_min_size: Some(size(px(640.0), px(540.0))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };

        let controller = cx.entity();
        let build_controller = controller.clone();
        let opening = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| SettingsView::new(build_controller.clone(), window, cx));
            let focus = view.read(cx).root_focus();
            window.focus(&focus, cx);
            view
        });

        cx.spawn(async move |_this, cx| {
            let result = opening.await;
            let _ = cx.update(|cx| {
                controller.update(cx, |this, cx| {
                    if let Ok(handle) = result {
                        this.settings_window = Some(handle);
                        let _ = handle.update(cx, |_view, window, _cx| {
                            window.activate_window();
                        });
                    }
                    cx.notify();
                });
                cx.activate(true);
            });
        })
        .detach();
    }

    /// Apply a new configuration from Settings: persist, re-register hotkey,
    /// rescan directories.
    pub fn apply_config(&mut self, new_cfg: Config, cx: &mut Context<Self>) -> std::io::Result<()> {
        save_config(&self.config_path, &new_cfg)?;
        self.config = new_cfg;
        self.effective_hotkey = self.config.hotkey.clone();
        self.platform.update_hotkey(&self.config.hotkey);
        self.index = SearchIndex::empty();
        self.start_scan(cx);
        cx.notify();
        Ok(())
    }
}

/// Send an icon prefetch order to the background worker. Returns the sender
/// expected by [`Controller::new`].
pub fn spawn_icon_worker(icons: Arc<IconCache>, notify_tx: Sender<()>) -> Sender<Vec<PathBuf>> {
    let (tx, rx) = async_channel::unbounded::<Vec<PathBuf>>();
    let spawn_result = std::thread::Builder::new()
        .name("flashlauncher-icons".to_string())
        .spawn(move || {
            while let Ok(mut order) = rx.recv_blocking() {
                'order_loop: loop {
                    // Coalesce pending orders: only the latest display order matters.
                    while let Ok(newer) = rx.try_recv() {
                        order = newer;
                    }
                    let mut extracted = 0usize;
                    let mut i = 0usize;
                    while i < order.len() {
                        if let Ok(newer) = rx.try_recv() {
                            order = newer;
                            continue 'order_loop;
                        }
                        let path = &order[i];
                        let already = icons.peek(path).is_some();
                        if !already && icons.extract_and_cache(path).is_some() {
                            extracted += 1;
                            if extracted % 4 == 0 {
                                let _ = notify_tx.try_send(());
                            }
                        }
                        i += 1;
                    }
                    let _ = notify_tx.try_send(());
                    break;
                }
            }
        });
    if spawn_result.is_err() {
        // If the worker cannot be spawned, icons simply stay placeholders;
        // the app remains functional.
    }
    tx
}
