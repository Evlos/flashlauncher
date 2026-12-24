//! The launcher popup window view.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, InteractiveElement, MouseButton, MouseDownEvent,
    ParentElement, Render, ScrollStrategy, Styled, Subscription, UniformListScrollHandle, Window,
    div, img, prelude::*, px, rgba, uniform_list,
};

use crate::launcher::{copy_text_to_clipboard, launch_exe, show_launch_error};
use crate::layout::{
    FIELD_HEIGHT, GAP, ICON_PAD_X, ICON_SIZE, PAD, ROW_HEIGHT, TEXT_GAP_X, TEXT_PAD_R,
};
use crate::search::{
    CALCULATOR_TARGET_NAME, FilterResult, QueryMode, RowKind, SETTINGS_TARGET_NAME, StatusContext,
    StatusKind, build_status, classify_query,
};

use super::controller::Controller;
use super::text_input::{InputChanged, TextInput};
use super::theme::{POPUP, hsla};
use super::{Cancel, PageDown, PageUp, SelectNext, SelectPrev, Submit, window_hwnd};

pub struct LauncherView {
    controller: Entity<Controller>,
    input: Entity<TextInput>,
    scroll: UniformListScrollHandle,
    query: String,
    mode: QueryMode,
    filter: FilterResult,
    selected: usize,
    copied: bool,
    note: String,
    shown_at: Instant,
    _subscriptions: Vec<Subscription>,
}

impl LauncherView {
    pub fn new(
        controller: Entity<Controller>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let dirs_label = controller.read(cx).directories_label();
        let placeholder = format!("在 {dirs_label} 中搜索 EXE…");
        let input = cx.new(|cx| {
            TextInput::new(
                cx,
                placeholder,
                "",
                hsla(POPUP.text),
                hsla(POPUP.dim),
                hsla(0xF2F3F5),
                rgba(0x3260AC99).into(),
            )
        });

        let mut this = Self {
            controller: controller.clone(),
            input: input.clone(),
            scroll: UniformListScrollHandle::new(),
            query: String::new(),
            mode: QueryMode::Search,
            filter: FilterResult::empty(),
            selected: 0,
            copied: false,
            note: String::new(),
            shown_at: Instant::now(),
            _subscriptions: Vec::new(),
        };

        let input_sub = cx.subscribe(&input, |this, _input, _ev: &InputChanged, cx| {
            this.recompute(true, cx);
        });
        let controller_sub = cx.observe(&controller, |this, _controller, cx| {
            this.recompute(false, cx);
        });
        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.schedule_blur_hide(window, cx);
            }
        });
        this._subscriptions.push(input_sub);
        this._subscriptions.push(controller_sub);
        this._subscriptions.push(activation_sub);

        this.recompute(true, cx);
        this
    }

    pub fn input_focus(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle()
    }

    pub fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.input.read(cx).focus_handle();
        window.focus(&handle, cx);
    }

    fn rows_count(&self) -> usize {
        self.filter.matches.len()
    }

    fn recompute(&mut self, reset_selection: bool, cx: &mut Context<Self>) {
        let query = self.input.read(cx).content().to_string();
        let query_changed = query != self.query;

        let (mode, filter, prefetch_paths) = {
            let c = self.controller.read(cx);
            let mode = classify_query(&c.index, &query);
            let filter = c.index.filter(&query, c.config.max_results, &c.usage);
            let paths: Vec<std::path::PathBuf> = filter
                .matches
                .iter()
                .filter_map(|m| match m.kind {
                    RowKind::Exe(index) => c.index.entries().get(index),
                    RowKind::Settings | RowKind::Calculator => None,
                })
                .map(|e| e.full_path.clone())
                .collect();
            (mode, filter, paths)
        };

        if query_changed {
            self.copied = false;
            self.note.clear();
        }
        self.query = query;
        self.mode = mode;
        self.filter = filter;

        let rows = self.rows_count();
        if reset_selection || query_changed {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(rows.saturating_sub(1));
        }

        self.controller
            .read(cx)
            .request_icon_prefetch(prefetch_paths);
        cx.notify();
    }

    fn selected_rel(&self, cx: &App) -> Option<String> {
        let m = self.filter.matches.get(self.selected)?;
        match m.kind {
            RowKind::Settings => Some("打开设置窗口".to_string()),
            RowKind::Calculator => self
                .controller
                .read(cx)
                .usage
                .last_calc()
                .map(|(expr, result)| format!("上次计算：{expr} = {result}")),
            RowKind::Exe(index) => self
                .controller
                .read(cx)
                .index
                .entries()
                .get(index)
                .map(|e| e.rel_path.clone()),
        }
    }

    fn selected_is_settings(&self) -> bool {
        matches!(
            self.filter.matches.get(self.selected),
            Some(m) if m.kind == RowKind::Settings
        )
    }

    fn selected_is_calculator(&self) -> bool {
        matches!(
            self.filter.matches.get(self.selected),
            Some(m) if m.kind == RowKind::Calculator
        )
    }

    fn selected_kind(&self) -> Option<RowKind> {
        self.filter.matches.get(self.selected).map(|m| m.kind)
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.rows_count();
        if rows == 0 {
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, rows as isize - 1) as usize;
        if next != self.selected {
            self.selected = next;
            self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn on_submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        self.submit(window, cx);
    }

    fn on_cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
    }

    fn on_select_prev(&mut self, _: &SelectPrev, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-1, cx);
    }

    fn on_select_next(&mut self, _: &SelectNext, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    fn on_page_up(&mut self, _: &PageUp, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-5, cx);
    }

    fn on_page_down(&mut self, _: &PageDown, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(5, cx);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode.clone() {
            QueryMode::CalcValue { formatted, .. } => {
                let owner = window_hwnd(window);
                let ok = copy_text_to_clipboard(&formatted, owner);
                self.copied = ok;
                self.note = if ok {
                    String::new()
                } else {
                    "剪贴板不可用".to_string()
                };
                if ok {
                    let expr = self.input.read(cx).content().trim().to_string();
                    let controller = self.controller.clone();
                    controller.update(cx, |c, cx| c.record_calc_use(&expr, &formatted, cx));
                }
                cx.notify();
            }
            QueryMode::CalcError { .. } => {
                cx.notify();
            }
            QueryMode::Search => match self.selected_kind() {
                Some(RowKind::Settings) => self.open_settings_and_close(window, cx),
                Some(RowKind::Calculator) => self.activate_calculator_target(window, cx),
                Some(RowKind::Exe(_)) => {
                    if let Some(path) = self.selected_path(cx) {
                        self.launch_path(&path, window, cx);
                    }
                }
                None => {}
            },
        }
    }

    fn selected_path(&self, cx: &App) -> Option<std::path::PathBuf> {
        let m = self.filter.matches.get(self.selected)?;
        match m.kind {
            RowKind::Settings | RowKind::Calculator => None,
            RowKind::Exe(index) => self
                .controller
                .read(cx)
                .index
                .entries()
                .get(index)
                .map(|e| e.full_path.clone()),
        }
    }

    fn launch_path(&mut self, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        let owner = window_hwnd(window);
        match launch_exe(path, owner) {
            Ok(()) => {
                let path = path.to_path_buf();
                self.controller
                    .update(cx, |c, cx| c.record_exe_open(&path, cx));
                self.close(window, cx);
            }
            Err(err) => show_launch_error(owner, &err),
        }
    }

    fn launch_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.filter.matches.get(ix).map(|m| m.kind) else {
            return;
        };
        match kind {
            RowKind::Settings => self.open_settings_and_close(window, cx),
            RowKind::Calculator => self.activate_calculator_target(window, cx),
            RowKind::Exe(index) => {
                let Some(path) = self
                    .controller
                    .read(cx)
                    .index
                    .entries()
                    .get(index)
                    .map(|e| e.full_path.clone())
                else {
                    return;
                };
                self.launch_path(&path, window, cx);
            }
        }
    }

    fn open_settings_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let controller = self.controller.clone();
        controller.update(cx, |c, cx| {
            c.record_settings_open(cx);
            c.open_settings(cx);
        });
        self.close(window, cx);
    }

    /// Re-use the Calculator target: copy the last result and count the use.
    fn activate_calculator_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let last = {
            let c = self.controller.read(cx);
            c.usage
                .last_calc()
                .map(|(expr, result)| (expr.to_string(), result.to_string()))
        };
        let Some((_expr, result)) = last else {
            self.copied = false;
            self.note = "没有可用的计算结果".to_string();
            cx.notify();
            return;
        };
        let owner = window_hwnd(window);
        let ok = copy_text_to_clipboard(&result, owner);
        self.copied = ok;
        self.note = if ok {
            String::new()
        } else {
            "剪贴板不可用".to_string()
        };
        if ok {
            let controller = self.controller.clone();
            controller.update(cx, |c, cx| c.record_calc_reuse(cx));
            self.recompute(false, cx);
            if let Some(index) = self
                .filter
                .matches
                .iter()
                .position(|m| m.kind == RowKind::Calculator)
            {
                self.selected = index;
            }
        }
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let controller = self.controller.clone();
        controller.update(cx, |c, cx| {
            c.popup_window = None;
            cx.notify();
        });
        window.remove_window();
    }

    fn on_row_mouse_down(
        &mut self,
        ix: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ix >= self.filter.matches.len() {
            return;
        }
        if self.selected != ix {
            self.selected = ix;
            cx.notify();
        }
        if event.click_count >= 2 {
            self.launch_row(ix, window, cx);
            return;
        }
        self.focus_input(window, cx);
    }

    fn schedule_blur_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if window.is_window_active() {
                    return;
                }
                if this.shown_at.elapsed() < Duration::from_millis(800) {
                    this.schedule_blur_hide(window, cx);
                    return;
                }
                this.close(window, cx);
            });
        })
        .detach();
    }

    fn render_row(&mut self, ix: usize, cx: &mut Context<Self>, selected: usize) -> AnyElement {
        let controller = self.controller.clone();
        let is_selected = ix == selected;
        let bg = if is_selected { POPUP.select } else { POPUP.bg };

        let row_kind = self.filter.matches.get(ix).map(|m| m.kind);
        let usage_count = self.filter.matches.get(ix).map(|m| m.usage).unwrap_or(0);
        let (name, rel, icon): (String, String, AnyElement) = match row_kind {
            Some(RowKind::Calculator) => {
                let data = {
                    let c = controller.read(cx);
                    c.usage
                        .last_calc()
                        .map(|(expr, result)| (expr.to_string(), result.to_string()))
                };
                let Some((expr, result)) = data else {
                    return div().into_any_element();
                };
                let calc_icon = controller.read(cx).calc_icon.clone();
                let icon = match calc_icon {
                    Some(image) => img(image).size(px(ICON_SIZE)).into_any_element(),
                    None => div()
                        .size(px(ICON_SIZE))
                        .rounded(px(6.))
                        .bg(hsla(if is_selected {
                            POPUP.icon_placeholder_selected
                        } else {
                            POPUP.icon_placeholder
                        }))
                        .into_any_element(),
                };
                (
                    CALCULATOR_TARGET_NAME.to_string(),
                    format!("上次计算：{expr} = {result}"),
                    icon,
                )
            }
            Some(RowKind::Settings) => {
                let app_icon = controller.read(cx).app_icon.clone();
                let icon = match app_icon {
                    Some(image) => img(image).size(px(ICON_SIZE)).into_any_element(),
                    None => div()
                        .size(px(ICON_SIZE))
                        .rounded(px(6.))
                        .bg(hsla(if is_selected {
                            POPUP.icon_placeholder_selected
                        } else {
                            POPUP.icon_placeholder
                        }))
                        .into_any_element(),
                };
                (
                    SETTINGS_TARGET_NAME.to_string(),
                    "打开设置窗口".to_string(),
                    icon,
                )
            }
            Some(RowKind::Exe(entry_index)) => {
                let data = {
                    let c = controller.read(cx);
                    c.index
                        .entries()
                        .get(entry_index)
                        .map(|e| (e.name.clone(), e.rel_path.clone(), e.full_path.clone()))
                };
                let Some((name, rel, full_path)) = data else {
                    return div().into_any_element();
                };
                let icon = match controller.read(cx).icons.peek(&full_path) {
                    Some(image) => img(image).size(px(ICON_SIZE)).into_any_element(),
                    None => div()
                        .size(px(ICON_SIZE))
                        .rounded(px(4.))
                        .bg(hsla(if is_selected {
                            POPUP.icon_placeholder_selected
                        } else {
                            POPUP.icon_placeholder
                        }))
                        .into_any_element(),
                };
                (name, rel, icon)
            }
            None => return div().into_any_element(),
        };

        div()
            .id(("launcher-row", ix))
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .bg(hsla(bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    this.on_row_mouse_down(ix, ev, window, cx);
                }),
            )
            .child(div().w(px(ICON_PAD_X)).flex_none())
            .child(icon)
            .child(div().w(px(TEXT_GAP_X)).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(13.5))
                            .line_height(px(16.))
                            .text_color(hsla(POPUP.text))
                            .truncate()
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(14.))
                            .text_color(hsla(POPUP.dim))
                            .truncate()
                            .child(rel),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .pl(px(8.))
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .text_color(hsla(if usage_count > 0 {
                        POPUP.text
                    } else {
                        POPUP.dim
                    }))
                    .child(format!("{usage_count} 次")),
            )
            .child(div().w(px(TEXT_PAD_R)).flex_none())
            .into_any_element()
    }
}

impl Render for LauncherView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controller = self.controller.clone();
        let rows_count = self.rows_count();

        let (dirs_label, hotkey, scanning, has_entries) = {
            let c = controller.read(cx);
            (
                c.directories_label(),
                c.effective_hotkey.clone(),
                c.scanning,
                !c.index.is_empty(),
            )
        };
        let selected_rel = self.selected_rel(cx);
        let selected_settings = self.selected_is_settings();
        let selected_calculator = self.selected_is_calculator();
        let mode = self.mode.clone();
        let filter = self.filter.clone();
        let (status_text, status_kind) = build_status(&StatusContext {
            mode: &mode,
            filter: &filter,
            selected_rel: selected_rel.as_deref(),
            selected_settings,
            selected_calculator,
            scanning,
            has_entries,
            hotkey: &hotkey,
            dirs_label: &dirs_label,
            copied: self.copied,
            note: &self.note,
        });
        let status_color = match status_kind {
            StatusKind::Normal => POPUP.dim,
            StatusKind::CalcValue => POPUP.text,
            StatusKind::CalcError => POPUP.calc_err,
        };

        let selected_idx = self.selected;
        let list: AnyElement = if rows_count == 0 {
            div().size_full().into_any_element()
        } else {
            uniform_list(
                "launcher-rows",
                rows_count,
                cx.processor(
                    move |this: &mut Self,
                          range: Range<usize>,
                          _window: &mut Window,
                          cx: &mut Context<Self>| {
                        range
                            .map(|ix| this.render_row(ix, cx, selected_idx))
                            .collect::<Vec<AnyElement>>()
                    },
                ),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };

        div()
            .id("launcher-root")
            .key_context("Launcher")
            .on_action(cx.listener(Self::on_submit))
            .on_action(cx.listener(Self::on_cancel))
            .on_action(cx.listener(Self::on_select_prev))
            .on_action(cx.listener(Self::on_select_next))
            .on_action(cx.listener(Self::on_page_up))
            .on_action(cx.listener(Self::on_page_down))
            .flex()
            .flex_col()
            .size_full()
            .bg(hsla(POPUP.bg))
            .font_family("Segoe UI")
            .text_color(hsla(POPUP.text))
            // Top 10px strip used to drag the borderless window.
            .child(
                div()
                    .id("launcher-drag")
                    .h(px(10.))
                    .w_full()
                    .flex_none()
                    .on_mouse_down(MouseButton::Left, |_ev, window, _cx| {
                        window.start_window_move();
                    }),
            )
            // Search field
            .child(
                div()
                    .flex_none()
                    .mx(px(PAD))
                    .mt(px(6.))
                    .h(px(FIELD_HEIGHT))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(10.))
                    .bg(hsla(POPUP.field))
                    .border_1()
                    .border_color(hsla(POPUP.border))
                    .line_height(px(22.))
                    .text_size(px(15.))
                    .child(self.input.clone()),
            )
            // Results list
            .child(div().flex_1().min_h(px(0.)).mt(px(GAP)).child(list))
            // Status bar
            .child(
                div()
                    .flex_none()
                    .mx(px(PAD))
                    .mt(px(4.))
                    .mb(px(14.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(11.5))
                            .line_height(px(16.))
                            .text_color(hsla(status_color))
                            .child(status_text),
                    ),
            )
    }
}
