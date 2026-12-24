//! Color palettes: dark launcher popup, and Windows 11-style light/dark
//! palettes for the Settings window.

use gpui::{Hsla, rgb};

pub fn hsla(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub struct PopupColors {
    pub bg: u32,
    pub field: u32,
    pub border: u32,
    pub text: u32,
    pub dim: u32,
    pub select: u32,
    pub calc_err: u32,
    pub icon_placeholder: u32,
    pub icon_placeholder_selected: u32,
}

pub const POPUP: PopupColors = PopupColors {
    bg: 0x1E1F22,
    field: 0x27292D,
    border: 0x3E4249,
    text: 0xE9EAED,
    dim: 0x8C929C,
    select: 0x3260AC,
    calc_err: 0xE28A7D,
    icon_placeholder: 0x27292D,
    icon_placeholder_selected: 0x243A60,
};

pub struct SettingsColors {
    pub bg: u32,
    pub card_bg: u32,
    pub card_border: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_text: u32,
    pub input_bg: u32,
    pub input_border: u32,
    pub danger: u32,
    pub danger_bg: u32,
    pub titlebar_bg: u32,
    pub control_hover: u32,
    pub close_hover: u32,
    pub button_bg: u32,
    pub button_border: u32,
    pub button_hover: u32,
    pub divider: u32,
    pub toggle_off: u32,
    pub white: u32,
}

pub const SETTINGS_LIGHT: SettingsColors = SettingsColors {
    bg: 0xF3F3F3,
    card_bg: 0xFFFFFF,
    card_border: 0xE5E5E5,
    text: 0x1B1B1B,
    muted: 0x5F5F5F,
    accent: 0x0067C0,
    accent_hover: 0x005A9E,
    accent_text: 0xFFFFFF,
    input_bg: 0xFBFBFB,
    input_border: 0xD6D6D6,
    danger: 0xC42B1C,
    danger_bg: 0xFDE7E9,
    titlebar_bg: 0xF3F3F3,
    control_hover: 0xE5E5E5,
    close_hover: 0xC42B1C,
    button_bg: 0xFDFDFD,
    button_border: 0xD6D6D6,
    button_hover: 0xF0F0F0,
    divider: 0xE5E5E5,
    toggle_off: 0x9E9E9E,
    white: 0xFFFFFF,
};

pub const SETTINGS_DARK: SettingsColors = SettingsColors {
    bg: 0x202020,
    card_bg: 0x2B2B2B,
    card_border: 0x3A3A3A,
    text: 0xFFFFFF,
    muted: 0xB3B3B3,
    accent: 0x60CDFF,
    accent_hover: 0x4CC2F1,
    accent_text: 0x000000,
    input_bg: 0x2D2D2D,
    input_border: 0x3F3F3F,
    danger: 0xFF99A4,
    danger_bg: 0x442726,
    titlebar_bg: 0x202020,
    control_hover: 0x2F2F2F,
    close_hover: 0xC42B1C,
    button_bg: 0x2D2D2D,
    button_border: 0x3F3F3F,
    button_hover: 0x3A3A3A,
    divider: 0x3A3A3A,
    toggle_off: 0x9E9E9E,
    white: 0xFFFFFF,
};

pub fn settings_colors(dark: bool) -> &'static SettingsColors {
    if dark {
        &SETTINGS_DARK
    } else {
        &SETTINGS_LIGHT
    }
}

pub const TITLEBAR_HEIGHT: f32 = 36.0;
pub const CAPTION_BUTTON_WIDTH: f32 = 46.0;
