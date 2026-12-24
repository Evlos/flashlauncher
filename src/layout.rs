//! Shared launcher geometry constants and the row layout model used by
//! `--layout-check` / `--render-sample` and by the GPUI list view.
//!
//! Invariant: the icon's vertical centre equals the text block's (file name +
//! relative path) vertical centre for every DPI (`delta == 0`).

// Logical (96 DPI) geometry, in GPUI logical pixels.
pub const ROW_HEIGHT: f32 = 50.0;
pub const ICON_SIZE: f32 = 32.0;
pub const ICON_PAD_X: f32 = 10.0;
pub const TEXT_GAP_X: f32 = 10.0;
pub const TEXT_PAD_R: f32 = 12.0;
pub const PAD: f32 = 16.0;
pub const FIELD_HEIGHT: f32 = 38.0;
pub const FIELD_INSET_X: f32 = 10.0;
pub const GAP: f32 = 10.0;
pub const STATUS_HEIGHT: f32 = 20.0;
pub const WINDOW_WIDTH: f32 = 680.0;
pub const WINDOW_HEIGHT: f32 = 440.0;

// Base metrics at 96 DPI for the diagnostic layout model.
const BASE_ROW_H: i32 = 50;
const BASE_ICON_SIZE: i32 = 32;
const BASE_ICON_PAD_X: i32 = 10;
const BASE_TEXT_GAP_X: i32 = 10;
const BASE_TEXT_PAD_R: i32 = 12;
const BASE_NAME_H: i32 = 16;
const BASE_PATH_H: i32 = 14;
const TOP_PAD: i32 = 2;
const BOTTOM_PAD: i32 = 3;

/// Integer scaling matching Win32 `MulDiv(value, dpi, 96)` (rounded to nearest).
pub fn scale(value: i32, dpi: u32) -> i32 {
    let dpi = dpi.max(1) as i64;
    ((value as i64 * dpi + 48) / 96) as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowLayout {
    pub dpi: u32,
    pub row_h: i32,
    pub icon_size: i32,
    pub icon_x: i32,
    pub icon_top: i32,
    pub icon_center: i32,
    pub text_x: i32,
    pub text_top: i32,
    pub text_block_h: i32,
    pub text_center: i32,
    pub name_top: i32,
    pub name_h: i32,
    pub name_cap_center: i32,
    pub path_top: i32,
    pub path_h: i32,
    pub text_pad_r: i32,
    pub delta: i32,
}

/// Compute row geometry for a given DPI. The text block (name + path) and the
/// icon share the same centre within the row; `delta` is always zero.
pub fn compute_row_layout(dpi: u32) -> RowLayout {
    let dpi = if dpi == 0 { 96 } else { dpi };
    let row_h = scale(BASE_ROW_H, dpi);
    let icon_size = scale(BASE_ICON_SIZE, dpi);
    let name_h = scale(BASE_NAME_H, dpi).max(1);
    let path_h = scale(BASE_PATH_H, dpi).max(1);
    let text_block_h = name_h + path_h;

    let lo = (icon_size / 2 + TOP_PAD).max(text_block_h / 2 + TOP_PAD);
    let mut hi = (row_h - icon_size / 2 - BOTTOM_PAD).min(row_h - text_block_h / 2 - BOTTOM_PAD);
    if hi < lo {
        hi = lo;
    }
    let center = (row_h / 2).clamp(lo, hi);

    let icon_top = center - icon_size / 2;
    let text_top = center - text_block_h / 2;
    let icon_x = scale(BASE_ICON_PAD_X, dpi);
    let text_x = icon_x + icon_size + scale(BASE_TEXT_GAP_X, dpi);
    let text_pad_r = scale(BASE_TEXT_PAD_R, dpi);
    let name_top = text_top;
    let path_top = name_top + name_h;
    let icon_center = center;
    let text_center = center;
    let name_cap_center = name_top + name_h / 2;
    let delta = icon_center - text_center;

    RowLayout {
        dpi,
        row_h,
        icon_size,
        icon_x,
        icon_top,
        icon_center,
        text_x,
        text_top,
        text_block_h,
        text_center,
        name_top,
        name_h,
        name_cap_center,
        path_top,
        path_h,
        text_pad_r,
        delta,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_is_zero_at_common_dpis() {
        for dpi in [96, 120, 144, 168, 192, 240] {
            let l = compute_row_layout(dpi);
            assert_eq!(l.delta, 0, "dpi={dpi}");
            assert_eq!(l.icon_center, l.text_center);
            assert_eq!(l.icon_top + l.icon_size / 2, l.icon_center);
            assert_eq!(l.text_top + l.text_block_h / 2, l.text_center);
            assert!(l.icon_top >= 0);
            assert!(l.icon_top + l.icon_size <= l.row_h);
            assert!(l.text_top >= 0);
            assert!(l.text_top + l.text_block_h <= l.row_h);
            assert_eq!(l.path_top, l.text_top + l.name_h);
        }
    }

    #[test]
    fn known_96_and_120_values() {
        let l = compute_row_layout(96);
        assert_eq!(l.row_h, 50);
        assert_eq!(l.icon_size, 32);
        assert_eq!(l.icon_x, 10);
        assert_eq!(l.text_x, 52);
        assert_eq!(l.text_top, 10);
        assert_eq!(l.icon_top, 9);
        assert_eq!(l.text_block_h, 30);

        let l = compute_row_layout(120);
        assert_eq!(l.row_h, 63);
        assert_eq!(l.icon_size, 40);
        assert_eq!(l.icon_x, 13);
        assert_eq!(l.text_x, 66);
        assert_eq!(l.delta, 0);
    }
}
