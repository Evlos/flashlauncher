//! Windows 11-style Settings window: manages search directories, hotkey,
//! result limit and recursion. Uses a custom client-side titlebar with native
//! `WindowControlArea` hit tests (drag, snap, min/max/close).

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, FontWeight, InteractiveElement,
    PathPromptOptions, Render, Styled, Subscription, Window, WindowControlArea, div, img,
    prelude::*, px, rgba,
};

use crate::config::Config;
use crate::hotkey::parse_hotkey;
use crate::launcher::{make_app_icon, set_window_icon};
use crate::platform;

use super::controller::Controller;
use super::text_input::{InputChanged, TextInput};
use super::theme::{self, SettingsColors, TITLEBAR_HEIGHT, hsla};
use super::{AddDirectory, SettingsCancel, SettingsSave, is_dark_appearance, window_hwnd};

pub struct SettingsView {
    controller: Entity<Controller>,
    directories: Vec<PathBuf>,
    hotkey_input: Entity<TextInput>,
    max_input: Entity<TextInput>,
    add_input: Entity<TextInput>,
    recursive: bool,
    error: Option<String>,
    root_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    pub fn new(
        controller: Entity<Controller>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let config = controller.read(cx).config.clone();
        let colors = theme::settings_colors(is_dark_appearance(window));
        let text = hsla(colors.text);
        let muted = hsla(colors.muted);
        let accent = hsla(colors.accent);
        let selection = rgba(0x0067C066).into();

        let hotkey_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "例如 Alt+Space",
                config.hotkey.clone(),
                text,
                muted,
                accent,
                selection,
            )
        });
        let max_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "200",
                config.max_results.to_string(),
                text,
                muted,
                accent,
                selection,
            )
        });
        let add_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "输入目录路径，例如 D:\\Tools",
                "",
                text,
                muted,
                accent,
                selection,
            )
        });

        let hotkey_sub = cx.subscribe(&hotkey_input, |this, _e, _ev: &InputChanged, cx| {
            let _ = this;
            cx.notify();
        });
        let max_sub = cx.subscribe(&max_input, |this, _e, _ev: &InputChanged, cx| {
            let _ = this;
            cx.notify();
        });
        let add_sub = cx.subscribe(&add_input, |this, _e, _ev: &InputChanged, cx| {
            let _ = this;
            cx.notify();
        });
        let appearance_sub = cx.observe_window_appearance(window, |this, window, cx| {
            let _ = this;
            if let Some(hwnd) = window_hwnd(window) {
                platform::apply_dwm_appearance(hwnd.0 as isize, is_dark_appearance(window));
            }
            cx.notify();
        });

        // Native Windows 11 frame appearance (dark titlebar/DWM border, rounded
        // corners, taskbar icon).
        if let Some(hwnd) = window_hwnd(window) {
            platform::apply_dwm_appearance(hwnd.0 as isize, is_dark_appearance(window));
            if let Some(icon) = make_app_icon() {
                set_window_icon(hwnd, icon);
            }
        }

        Self {
            controller,
            directories: config.directories,
            hotkey_input,
            max_input,
            add_input,
            recursive: config.recursive,
            error: None,
            root_focus: cx.focus_handle(),
            _subscriptions: vec![hotkey_sub, max_sub, add_sub, appearance_sub],
        }
    }

    pub fn root_focus(&self) -> FocusHandle {
        self.root_focus.clone()
    }

    pub fn focus_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.root_focus.clone();
        window.focus(&handle, cx);
    }

    fn try_add_directory(&mut self, path: &Path) -> bool {
        let mut probe = Config {
            directories: self.directories.clone(),
            hotkey: String::new(),
            max_results: 200,
            recursive: true,
        };
        match probe.add_extra_directory(&path.to_string_lossy()) {
            Ok(p) => {
                self.directories.push(p);
                self.error = None;
                true
            }
            Err(e) => {
                self.error = Some(e.message_zh());
                false
            }
        }
    }

    fn on_add_click(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.add_from_input(window, cx);
    }

    fn on_add_action(&mut self, _: &AddDirectory, window: &mut Window, cx: &mut Context<Self>) {
        self.add_from_input(window, cx);
    }

    fn add_from_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.add_input.read(cx).content().trim().to_string();
        if text.is_empty() {
            self.error = Some("请输入目录路径".to_string());
            cx.notify();
            return;
        }
        if self.try_add_directory(Path::new(&text)) {
            self.add_input
                .update(cx, |input, cx| input.clear(window, cx));
        }
        cx.notify();
    }

    fn remove_directory(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.directories.len() <= 1 {
            self.error = Some("至少保留一个搜索目录".to_string());
            cx.notify();
            return;
        }
        if index < self.directories.len() {
            self.directories.remove(index);
            self.error = None;
        }
        cx.notify();
    }

    fn browse_directories(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("选择搜索目录".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    for path in paths {
                        this.try_add_directory(&path);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn toggle_recursive(&mut self, cx: &mut Context<Self>) {
        self.recursive = !self.recursive;
        cx.notify();
    }

    fn on_save_click(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.save(window, cx);
    }

    fn on_cancel_click(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
    }

    fn on_save_action(&mut self, _: &SettingsSave, window: &mut Window, cx: &mut Context<Self>) {
        self.save(window, cx);
    }

    fn on_cancel_action(
        &mut self,
        _: &SettingsCancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close(window, cx);
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hotkey = self.hotkey_input.read(cx).content().trim().to_string();
        if parse_hotkey(&hotkey).is_none() {
            self.error =
                Some("快捷键格式无效，示例：Alt+Space、Ctrl+Alt+K（必须包含修饰键）".to_string());
            cx.notify();
            return;
        }

        let max_text = self.max_input.read(cx).content().trim().to_string();
        let max_results = match max_text.parse::<i64>() {
            Ok(v) if (10..=5000).contains(&v) => v as usize,
            Ok(_) => {
                self.error = Some("最大结果数必须在 10 到 5000 之间".to_string());
                cx.notify();
                return;
            }
            Err(_) => {
                self.error = Some("最大结果数必须是整数".to_string());
                cx.notify();
                return;
            }
        };

        if self.directories.is_empty() {
            self.error = Some("至少保留一个搜索目录".to_string());
            cx.notify();
            return;
        }

        let new_cfg = Config {
            directories: self.directories.clone(),
            hotkey,
            max_results,
            recursive: self.recursive,
        };
        let controller = self.controller.clone();
        let result = controller.update(cx, |c, cx| c.apply_config(new_cfg, cx));
        match result {
            Ok(()) => self.close(window, cx),
            Err(e) => {
                self.error = Some(format!("保存失败：{e}"));
                cx.notify();
            }
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let controller = self.controller.clone();
        controller.update(cx, |c, cx| {
            c.settings_window = None;
            cx.notify();
        });
        window.remove_window();
    }

    fn render_titlebar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        c: &'static SettingsColors,
    ) -> AnyElement {
        let app_icon = self.controller.read(cx).app_icon.clone();
        let maximized = window.is_maximized();

        let icon = match app_icon {
            Some(image) => img(image).size(px(16.)).into_any_element(),
            None => div()
                .size(px(16.))
                .rounded(px(3.))
                .bg(hsla(c.accent))
                .into_any_element(),
        };

        let drag = div()
            .id("settings-drag")
            .flex_1()
            .h_full()
            .flex()
            .items_center()
            .gap_2()
            .pl(px(12.))
            .window_control_area(WindowControlArea::Drag)
            .child(icon)
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(hsla(c.text))
                    .child("Settings — FlashLauncher"),
            );

        let control_hover = c.control_hover;
        let close_hover = c.close_hover;
        let text_color = c.text;

        let min_btn = div()
            .id(("caption-btn", 0usize))
            .w(px(theme::CAPTION_BUTTON_WIDTH))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .window_control_area(WindowControlArea::Min)
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(hsla(text_color))
            .hover(move |s| s.bg(hsla(control_hover)))
            .child("─")
            .into_any_element();

        let max_btn = div()
            .id(("caption-btn", 1usize))
            .w(px(theme::CAPTION_BUTTON_WIDTH))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .window_control_area(WindowControlArea::Max)
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(hsla(text_color))
            .hover(move |s| s.bg(hsla(control_hover)))
            .child(if maximized { "❐" } else { "□" })
            .into_any_element();

        let close_btn = div()
            .id(("caption-btn", 2usize))
            .w(px(theme::CAPTION_BUTTON_WIDTH))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .window_control_area(WindowControlArea::Close)
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(hsla(text_color))
            .hover(move |s| s.bg(hsla(close_hover)))
            .child("✕")
            .into_any_element();

        div()
            .flex()
            .items_center()
            .w_full()
            .h(px(TITLEBAR_HEIGHT))
            .flex_none()
            .bg(hsla(c.titlebar_bg))
            .child(drag)
            .child(min_btn)
            .child(max_btn)
            .child(close_btn)
            .into_any_element()
    }

    fn field_frame(
        &self,
        c: &'static SettingsColors,
        focused: bool,
        child: impl IntoElement,
    ) -> gpui::Div {
        div()
            .h(px(34.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .bg(hsla(c.input_bg))
            .border_1()
            .border_color(hsla(if focused { c.accent } else { c.input_border }))
            .line_height(px(20.))
            .text_size(px(13.))
            .child(child)
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = is_dark_appearance(window);
        let c = theme::settings_colors(dark);
        let maximized = window.is_maximized();

        let titlebar = self.render_titlebar(window, cx, c);

        let hotkey_focused = self.hotkey_input.read(cx).focus_handle().is_focused(window);
        let max_focused = self.max_input.read(cx).focus_handle().is_focused(window);
        let add_focused = self.add_input.read(cx).focus_handle().is_focused(window);

        // ----- Directories card -----
        let dirs = self.directories.clone();
        let dir_rows: Vec<AnyElement> = dirs
            .iter()
            .enumerate()
            .map(|(idx, path)| {
                div()
                    .id(("dir-row", idx))
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(36.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .bg(hsla(c.input_bg))
                    .border_1()
                    .border_color(hsla(c.card_border))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(13.))
                            .text_color(hsla(c.text))
                            .child(path.display().to_string()),
                    )
                    .child(
                        div()
                            .id(("remove-dir", idx))
                            .px(px(10.))
                            .py(px(4.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(hsla(c.danger))
                            .hover(move |s| s.bg(hsla(c.button_hover)))
                            .on_click(cx.listener(move |this, _, _w, cx| {
                                this.remove_directory(idx, cx);
                            }))
                            .child("移除"),
                    )
                    .into_any_element()
            })
            .collect();

        let add_dir_field = self.field_frame(c, add_focused, self.add_input.clone());

        let add_row = div()
            .flex()
            .items_center()
            .gap_2()
            .key_context("AddDirectory")
            .on_action(cx.listener(Self::on_add_action))
            .child(div().flex_1().min_w(px(0.)).child(add_dir_field))
            .child(
                div()
                    .id("add-dir-btn")
                    .flex_none()
                    .h(px(34.))
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(hsla(c.accent))
                    .hover(move |s| s.bg(hsla(c.accent_hover)))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(hsla(c.accent_text))
                    .on_click(cx.listener(Self::on_add_click))
                    .child("添加"),
            )
            .child(
                div()
                    .id("browse-dir-btn")
                    .flex_none()
                    .h(px(34.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(hsla(c.button_bg))
                    .border_1()
                    .border_color(hsla(c.button_border))
                    .hover(move |s| s.bg(hsla(c.button_hover)))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(hsla(c.text))
                    .on_click(cx.listener(|this, _, _w, cx| this.browse_directories(cx)))
                    .child("浏览…"),
            );

        let directories_card = div()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(18.))
            .rounded(px(8.))
            .bg(hsla(c.card_bg))
            .border_1()
            .border_color(hsla(c.card_border))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hsla(c.text))
                            .child("搜索目录"),
                    )
                    .child(div().text_size(px(12.)).text_color(hsla(c.muted)).child(
                        "启动器会在这些目录中查找 EXE；支持添加多个额外目录并递归搜索子目录。",
                    )),
            )
            .children(dir_rows)
            .child(add_row);

        // ----- General card -----
        let hotkey_field = self.field_frame(c, hotkey_focused, self.hotkey_input.clone());
        let max_field = self.field_frame(c, max_focused, self.max_input.clone());

        let toggle = div()
            .id("recursive-toggle")
            .w(px(40.))
            .h(px(20.))
            .px(px(3.))
            .rounded(px(10.))
            .bg(hsla(if self.recursive {
                c.accent
            } else {
                c.toggle_off
            }))
            .flex()
            .items_center()
            .when(self.recursive, |d| d.justify_end())
            .when(!self.recursive, |d| d.justify_start())
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _w, cx| this.toggle_recursive(cx)))
            .child(div().size(px(14.)).rounded(px(7.)).bg(hsla(c.white)));

        let general_card = div()
            .flex()
            .flex_col()
            .gap_4()
            .p(px(18.))
            .rounded(px(8.))
            .bg(hsla(c.card_bg))
            .border_1()
            .border_color(hsla(c.card_border))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hsla(c.text))
                    .child("快捷键与搜索"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(hsla(c.text))
                                    .child("全局快捷键"),
                            )
                            .child(div().text_size(px(12.)).text_color(hsla(c.muted)).child(
                                "修饰键 + 主键，例如 Alt+Space、Ctrl+Alt+K；被占用时自动回退。",
                            )),
                    )
                    .child(div().w(px(260.)).flex_none().child(hotkey_field)),
            )
            .child(div().h(px(1.)).w_full().bg(hsla(c.divider)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(hsla(c.text))
                                    .child("最大结果数"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(hsla(c.muted))
                                    .child("范围 10–5000；超出范围在配置中会被限制到该区间。"),
                            ),
                    )
                    .child(div().w(px(120.)).flex_none().child(max_field)),
            )
            .child(div().h(px(1.)).w_full().bg(hsla(c.divider)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(hsla(c.text))
                                    .child("包含子目录"),
                            )
                            .child(div().text_size(px(12.)).text_color(hsla(c.muted)).child(
                                "开启后递归扫描每个目录下的所有子目录（跳过符号链接/目录联接）。",
                            )),
                    )
                    .child(toggle),
            );

        // Kept outside the scrollable area so validation errors are always visible.
        let error_banner: Option<AnyElement> = self.error.as_ref().map(|err| {
            div()
                .mx(px(24.))
                .mb(px(10.))
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px(px(14.))
                .py(px(10.))
                .rounded(px(6.))
                .bg(hsla(c.danger_bg))
                .border_1()
                .border_color(hsla(c.danger))
                .text_size(px(12.5))
                .text_color(hsla(c.danger))
                .child(err.clone())
                .into_any_element()
        });

        let scroll_content = div()
            .id("settings-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p(px(24.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(28.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(hsla(c.text))
                                    .child("Settings"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(hsla(c.muted))
                                    .child("FlashLauncher 启动器设置"),
                            ),
                    )
                    .child(directories_card)
                    .child(general_card),
            );

        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .gap_2()
            .px(px(24.))
            .py(px(14.))
            .bg(hsla(c.bg))
            .border_t_1()
            .border_color(hsla(c.divider))
            .child(
                div()
                    .id("settings-cancel")
                    .h(px(34.))
                    .px(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(hsla(c.button_bg))
                    .border_1()
                    .border_color(hsla(c.button_border))
                    .hover(move |s| s.bg(hsla(c.button_hover)))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(hsla(c.text))
                    .on_click(cx.listener(Self::on_cancel_click))
                    .child("取消"),
            )
            .child(
                div()
                    .id("settings-save")
                    .h(px(34.))
                    .px(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(hsla(c.accent))
                    .hover(move |s| s.bg(hsla(c.accent_hover)))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(hsla(c.accent_text))
                    .on_click(cx.listener(Self::on_save_click))
                    .child("保存"),
            );

        let _ = maximized;

        div()
            .id("settings-root")
            .key_context("Settings")
            .on_action(cx.listener(Self::on_cancel_action))
            .on_action(cx.listener(Self::on_save_action))
            .track_focus(&self.root_focus)
            .flex()
            .flex_col()
            .size_full()
            .bg(hsla(c.bg))
            .font_family("Segoe UI")
            .text_color(hsla(c.text))
            .child(titlebar)
            .child(scroll_content)
            .children(error_banner)
            .child(footer)
    }
}
