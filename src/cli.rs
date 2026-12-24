//! Command-line parsing and non-GUI modes:
//! `--calc`, `--list`, `--bench`, `--layout-check`, `--render-sample`, `--help`.
//! All diagnostic output is UTF-8; `--calc` output is pure ASCII (three exit
//! states: 0 = value, 1 = expression error, 2 = not an expression).

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::calc::{CalcOutcome, evaluate_calc, format_calc_value};
use crate::config::{CliOverrides, Config};
use crate::icon_cache::IconCache;
use crate::layout::{compute_row_layout, scale};
use crate::scanner::scan_directories;
use crate::search::SearchIndex;
use crate::usage::UsageStats;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    /// Start the GUI (optionally opening popup/settings immediately).
    Run {
        show_popup: bool,
        open_settings: bool,
    },
    Help,
    Calc(String),
    List(Option<PathBuf>),
    Bench {
        dpi: Option<u32>,
    },
    LayoutCheck {
        dpi: Option<u32>,
    },
    RenderSample {
        out: Option<PathBuf>,
        synthetic: bool,
        dpi: Option<u32>,
        layout_out: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOptions {
    pub config_path: Option<PathBuf>,
    pub overrides: CliOverrides,
    pub action: CliAction,
}

pub fn parse_args<I>(args: I) -> Result<CliOptions, String>
where
    I: IntoIterator<Item = OsString>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();

    let mut overrides = CliOverrides::default();
    let mut config_path = None;
    let mut calc: Option<String> = None;
    let mut list: Option<Option<PathBuf>> = None;
    let mut layout_check = false;
    let mut bench = false;
    let mut render: Option<(Option<PathBuf>, bool, Option<PathBuf>)> = None;
    let mut dpi: Option<u32> = None;
    let mut show_popup = false;
    let mut open_settings = false;
    let mut help = false;

    let mut i = 0;
    while i < args.len() {
        let raw = &args[i];
        let lower = raw.to_ascii_lowercase();
        match lower.as_str() {
            "--dir" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "--dir requires a path".to_string())?;
                overrides.directories.push(PathBuf::from(value));
            }
            "--hotkey" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "--hotkey requires a combination".to_string())?;
                overrides.hotkey = Some(value.clone());
            }
            "--recurse" => overrides.recursive = Some(true),
            "--no-recurse" => overrides.recursive = Some(false),
            "--max-results" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "--max-results requires a number".to_string())?;
                let n: i64 = value
                    .parse()
                    .map_err(|_| format!("invalid --max-results value: {value}"))?;
                overrides.max_results = Some(Config::clamp_max_results(n));
            }
            "--config" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "--config requires a path".to_string())?;
                config_path = Some(PathBuf::from(value));
            }
            "--calc" => {
                // Consume the next argument unconditionally: expressions may
                // begin with '-' (e.g. "-2^2").
                let expr = args.get(i + 1).cloned().unwrap_or_default();
                if i + 1 < args.len() {
                    i += 1;
                }
                calc = Some(expr);
            }
            "--list" => {
                let out = match args.get(i + 1) {
                    Some(next) if !next.starts_with('-') => {
                        i += 1;
                        Some(PathBuf::from(next))
                    }
                    _ => None,
                };
                list = Some(out);
            }
            "--layout-check" => layout_check = true,
            "--render-sample" => {
                let out = match args.get(i + 1) {
                    Some(next) if !next.starts_with('-') => {
                        i += 1;
                        Some(PathBuf::from(next))
                    }
                    _ => None,
                };
                let entry = render.get_or_insert((None, false, None));
                entry.0 = out;
            }
            "--synthetic-icons" => {
                let entry = render.get_or_insert((None, false, None));
                entry.1 = true;
            }
            "--layout-out" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "--layout-out requires a path".to_string())?;
                let entry = render.get_or_insert((None, false, None));
                entry.2 = Some(PathBuf::from(value));
            }
            "--bench" => bench = true,
            "--dpi" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "--dpi requires a number".to_string())?;
                dpi = Some(value.parse::<u32>().unwrap_or(0));
            }
            "--show" => show_popup = true,
            "--settings" => open_settings = true,
            "--help" | "-h" | "/?" => help = true,
            _ => {}
        }
        i += 1;
    }

    let action = if help {
        CliAction::Help
    } else if let Some(expr) = calc {
        CliAction::Calc(expr)
    } else if let Some(out) = list {
        CliAction::List(out)
    } else if layout_check {
        CliAction::LayoutCheck { dpi }
    } else if let Some((out, synthetic, layout_out)) = render {
        CliAction::RenderSample {
            out,
            synthetic,
            dpi,
            layout_out,
        }
    } else if bench {
        CliAction::Bench { dpi }
    } else {
        CliAction::Run {
            show_popup,
            open_settings,
        }
    };

    Ok(CliOptions {
        config_path,
        overrides,
        action,
    })
}

// ---------------------------------------------------------------------------
// Console / output
// ---------------------------------------------------------------------------
#[cfg(windows)]
mod console {
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(nstdhandle: u32) -> isize;
        fn AttachConsole(dwprocessid: u32) -> i32;
    }

    pub fn ensure_console() {
        unsafe {
            let h = GetStdHandle(STD_OUTPUT_HANDLE);
            if h == 0 || h == INVALID_HANDLE_VALUE {
                let _ = AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }
}

#[cfg(not(windows))]
mod console {
    pub fn ensure_console() {}
}

pub fn ensure_console() {
    console::ensure_console();
}

/// Write text to stdout without panicking on broken pipes.
pub fn write_stdout(text: &str) {
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let _ = lock.write_all(text.as_bytes());
    let _ = lock.flush();
}

// ---------------------------------------------------------------------------
// --help
// ---------------------------------------------------------------------------
pub fn help_text() -> &'static str {
    "FlashLauncher — Alt+Space global EXE launcher (Rust + GPUI)\n\
\n\
USAGE:\n\
  flashlauncher [options]\n\
\n\
OPTIONS:\n\
  --dir <path>             Override search directory (repeatable for multiple dirs)\n\
  --hotkey <combination>   Override global hotkey (e.g. Alt+Space, Ctrl+Alt+K)\n\
  --recurse                Scan subdirectories (default)\n\
  --no-recurse             Only scan the top level\n\
  --config <path>          Use a specific INI file\n\
  --max-results <n>        Clamp override for result limit (10..5000)\n\
  --show                   Open the launcher popup immediately after startup\n\
  --settings               Open the Settings window immediately after startup\n\
  --list [file]            List scanned EXEs to stdout or a UTF-8 file\n\
  --calc \"<expression>\"    Evaluate an expression; exit 0=value, 1=error, 2=not expr\n\
  --bench                  Run performance benchmarks\n\
  --layout-check           Print row geometry and verify delta=0\n\
  --render-sample [bmp]    Render an offscreen sample (synthetic icons optional)\n\
  --synthetic-icons        Use solid magenta icons in --render-sample\n\
  --layout-out <json>      Write layout JSON for --render-sample\n\
  --dpi <n>                Override DPI for diagnostics\n\
  -h, --help               Show this help\n"
}

// ---------------------------------------------------------------------------
// --calc
// ---------------------------------------------------------------------------
pub fn run_calc_mode(expr: &str) -> i32 {
    ensure_console();
    match evaluate_calc(expr) {
        CalcOutcome::Value(v) => {
            write_stdout(&format!("{}\n", format_calc_value(v)));
            0
        }
        CalcOutcome::Error(e) => {
            write_stdout(&format!("ERROR: {}\n", e.en));
            1
        }
        CalcOutcome::NotExpression => {
            write_stdout("NOT_EXPR\n");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// --list
// ---------------------------------------------------------------------------
pub fn run_list_mode(cfg: &Config, out_file: Option<&Path>) -> i32 {
    let mut entries = scan_directories(&cfg.directories, cfg.recursive);
    entries.sort_by(|a, b| a.lower_rel.cmp(&b.lower_rel));

    let dirs = cfg
        .directories
        .iter()
        .map(|d| d.display().to_string())
        .collect::<Vec<_>>()
        .join(";");
    let header = format!(
        "目录: {}  (递归={})  共 {} 个 EXE\n",
        dirs,
        if cfg.recursive { 1 } else { 0 },
        entries.len()
    );

    if let Some(path) = out_file {
        let mut text = header;
        for e in &entries {
            text.push_str(&e.rel_path);
            text.push('\n');
        }
        return match std::fs::write(path, text.as_bytes()) {
            Ok(()) => 0,
            Err(_) => 2,
        };
    }

    ensure_console();
    let mut text = header;
    for e in &entries {
        text.push_str("  ");
        text.push_str(&e.rel_path);
        text.push('\n');
    }
    write_stdout(&text);
    0
}

// ---------------------------------------------------------------------------
// --layout-check
// ---------------------------------------------------------------------------
pub fn run_layout_check(dpi: Option<u32>) -> i32 {
    ensure_console();
    let dpi = dpi.unwrap_or(96);
    let l = compute_row_layout(dpi);
    write_stdout(&format!(
        "layout dpi={} rowH={} iconSize={} iconX={} iconTop={} iconCenter={} textTop={} textBlockH={} textCenter={} nameTop={} nameH={} nameCapCenter={} pathTop={} pathH={} textX={} delta={}\n",
        l.dpi,
        l.row_h,
        l.icon_size,
        l.icon_x,
        l.icon_top,
        l.icon_center,
        l.text_top,
        l.text_block_h,
        l.text_center,
        l.name_top,
        l.name_h,
        l.name_cap_center,
        l.path_top,
        l.path_h,
        l.text_x,
        l.delta
    ));
    if l.delta == 0 { 0 } else { 1 }
}

// ---------------------------------------------------------------------------
// --render-sample
// ---------------------------------------------------------------------------
#[derive(Clone)]
struct SampleRow {
    name: String,
    rel_path: String,
    full_path: Option<PathBuf>,
}

pub fn run_render_sample(
    cfg: &Config,
    out_file: Option<&Path>,
    synthetic: bool,
    dpi_arg: Option<u32>,
    layout_out: Option<&Path>,
) -> i32 {
    ensure_console();
    let dpi = dpi_arg.filter(|d| *d > 0).unwrap_or_else(system_dpi);
    let l = compute_row_layout(dpi);

    let rows: Vec<SampleRow> = if synthetic {
        (0..6)
            .map(|_| SampleRow {
                name: "SAMPLE.EXE".into(),
                rel_path: "SampleDir\\SAMPLE.EXE".into(),
                full_path: None,
            })
            .collect()
    } else {
        let mut entries = scan_directories(&cfg.directories, cfg.recursive);
        if entries.is_empty() {
            write_stdout("render: no EXE found\n");
            return 3;
        }
        entries.sort_by(|a, b| a.lower_rel.cmp(&b.lower_rel));
        entries
            .into_iter()
            .take(6)
            .map(|e| SampleRow {
                name: e.name,
                rel_path: e.rel_path,
                full_path: Some(e.full_path),
            })
            .collect()
    };
    let count = rows.len();
    let rows_total = 6usize;
    let top = scale(64, dpi);
    let width = scale(680, dpi);
    let height = top + l.row_h * rows_total as i32 + scale(16, dpi);
    let row_left = scale(16, dpi);
    let row_right = width - scale(16, dpi);
    let selected_row = 1usize;

    let result = render_sample_bitmap(
        width as u32,
        height as u32,
        top,
        row_left,
        row_right,
        &l,
        &rows,
        rows_total,
        selected_row,
        synthetic,
        cfg,
    );
    let Some(pixels) = result else {
        write_stdout("render: failed to render sample\n");
        return 4;
    };

    if let Some(json_path) = layout_out {
        let json = format!(
            "{{\n  \"dpi\": {},\n  \"rowH\": {},\n  \"listTop\": {},\n  \"rowLeft\": {},\n  \"rowRight\": {},\n  \"rows\": {},\n  \"count\": {},\n  \"selectedRow\": {},\n  \"iconX\": {},\n  \"iconTop\": {},\n  \"iconSize\": {},\n  \"iconCenter\": {},\n  \"textX\": {},\n  \"textTop\": {},\n  \"textBlockH\": {},\n  \"textCenter\": {},\n  \"nameTop\": {},\n  \"nameH\": {},\n  \"nameCapCenter\": {},\n  \"pathTop\": {},\n  \"pathH\": {}\n}}\n",
            l.dpi,
            l.row_h,
            top,
            row_left,
            row_right,
            rows_total,
            count,
            selected_row,
            l.icon_x,
            l.icon_top,
            l.icon_size,
            l.icon_center,
            l.text_x,
            l.text_top,
            l.text_block_h,
            l.text_center,
            l.name_top,
            l.name_h,
            l.name_cap_center,
            l.path_top,
            l.path_h
        );
        if std::fs::write(json_path, json.as_bytes()).is_err() {
            write_stdout("render: failed to write layout json\n");
            return 6;
        }
    }

    let Some(out_path) = out_file else {
        write_stdout(&format!(
            "render: {} rows, {}x{} (no output file)\n",
            count, width, height
        ));
        return 0;
    };
    match write_bmp24(out_path, width as u32, height as u32, &pixels) {
        Ok(()) => {
            write_stdout(&format!(
                "render: {} rows, {}x{} -> {}\n",
                count,
                width,
                height,
                out_path.display()
            ));
            0
        }
        Err(_) => {
            write_stdout(&format!("render: failed to write {}\n", out_path.display()));
            5
        }
    }
}

fn system_dpi() -> u32 {
    use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, LOGPIXELSY, ReleaseDC};
    unsafe {
        let dc = GetDC(None);
        if dc.0.is_null() {
            return 96;
        }
        let dpi = GetDeviceCaps(Some(dc), LOGPIXELSY);
        let _ = ReleaseDC(None, dc);
        if dpi > 0 { dpi as u32 } else { 96 }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_sample_bitmap(
    width: u32,
    height: u32,
    top: i32,
    row_left: i32,
    row_right: i32,
    layout: &crate::layout::RowLayout,
    rows: &[SampleRow],
    rows_total: usize,
    selected_row: usize,
    synthetic: bool,
    _cfg: &Config,
) -> Option<Vec<u8>> {
    use std::mem::{size_of, zeroed};
    use std::ptr::null_mut;

    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
        DIB_RGB_COLORS, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC,
        DeleteObject, DrawTextW, FF_DONTCARE, FW_NORMAL, GdiFlush, GetDC, HGDIOBJ,
        OUT_DEFAULT_PRECIS, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx};
    use windows::core::PCWSTR;

    use crate::launcher::{create_hicon_from_bgra, extract_icon_bgra};

    let w = width as i32;
    let h = height as i32;
    let len = (width as usize) * (height as usize) * 4;

    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        if dc.0.is_null() {
            let _ = ReleaseDC(None, screen);
            return None;
        }
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..zeroed()
        };
        let mut bits: *mut std::ffi::c_void = null_mut();
        let bmp = match CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) if !bits.is_null() => b,
            Ok(b) => {
                let _ = DeleteObject(HGDIOBJ(b.0));
                let _ = DeleteDC(dc);
                let _ = ReleaseDC(None, screen);
                return None;
            }
            Err(_) => {
                let _ = DeleteDC(dc);
                let _ = ReleaseDC(None, screen);
                return None;
            }
        };
        let old_bmp = SelectObject(dc, HGDIOBJ(bmp.0));
        let dst = bits as *mut u8;
        std::ptr::write_bytes(dst, 0, len);

        // BGRA helper color [b, g, r, a].
        let fill_rect = |pixels: *mut u8, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 4]| {
            let x0 = x0.clamp(0, w) as usize;
            let x1 = x1.clamp(0, w) as usize;
            let y0 = y0.clamp(0, h) as usize;
            let y1 = y1.clamp(0, h) as usize;
            for y in y0..y1 {
                let row = (y * width as usize) * 4;
                for x in x0..x1 {
                    let off = row + x * 4;
                    let slice = std::slice::from_raw_parts_mut(pixels.add(off), 4);
                    slice.copy_from_slice(&color);
                }
            }
        };

        // Background #1E1F22.
        fill_rect(dst, 0, 0, w, h, [0x22, 0x1F, 0x1E, 0xFF]);

        // Fonts: 10pt item, 8pt path label.
        let face = crate::launcher::wide("Segoe UI");
        let item_px = -((10 * layout.dpi as i32 + 36) / 72);
        let sub_px = -((8 * layout.dpi as i32 + 36) / 72);
        let font_item = CreateFontW(
            item_px,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 as u32) | (FF_DONTCARE.0 as u32),
            PCWSTR(face.as_ptr()),
        );
        let font_sub = CreateFontW(
            sub_px,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 as u32) | (FF_DONTCARE.0 as u32),
            PCWSTR(face.as_ptr()),
        );
        let _ = SetBkMode(dc, TRANSPARENT);

        for i in 0..rows_total {
            let y0 = top + i as i32 * layout.row_h;
            let y1 = y0 + layout.row_h;
            let selected = i == selected_row;
            let bg = if selected {
                [0xAC, 0x60, 0x32, 0xFF]
            } else {
                [0x22, 0x1F, 0x1E, 0xFF]
            };
            fill_rect(dst, row_left, y0, row_right, y1, bg);

            let icon_x0 = row_left + layout.icon_x;
            let icon_y0 = y0 + layout.icon_top;
            let icon_x1 = icon_x0 + layout.icon_size;
            let icon_y1 = icon_y0 + layout.icon_size;
            if synthetic {
                // Solid magenta square: ink bounds == declared icon rect.
                fill_rect(
                    dst,
                    icon_x0,
                    icon_y0,
                    icon_x1,
                    icon_y1,
                    [0xFF, 0x00, 0xFF, 0xFF],
                );
            } else {
                let placeholder = if selected {
                    [0x60, 0x3A, 0x24, 0xFF]
                } else {
                    [0x2D, 0x29, 0x27, 0xFF]
                };
                let icon_size = layout.icon_size.max(1) as u32;
                let mut drew = false;
                if let Some(row) = rows.get(i)
                    && let Some(full) = &row.full_path
                    && let Some((iw, ih, px)) = extract_icon_bgra(full, icon_size)
                    && let Some(hicon) = create_hicon_from_bgra(iw.max(ih), &px)
                {
                    let _ = DrawIconEx(
                        dc,
                        icon_x0,
                        icon_y0,
                        hicon,
                        layout.icon_size,
                        layout.icon_size,
                        0,
                        None,
                        DI_NORMAL,
                    );
                    let _ = DestroyIcon(hicon);
                    drew = true;
                }
                if !drew {
                    fill_rect(dst, icon_x0, icon_y0, icon_x1, icon_y1, placeholder);
                }
            }

            // Text.
            if let Some(row) = rows.get(i) {
                let text_x = row_left + layout.text_x;
                let text_w = (row_right - layout.text_pad_r) - text_x;
                let mut name_wide: Vec<u16> = row.name.encode_utf16().collect();
                let old_font = SelectObject(dc, HGDIOBJ(font_item.0));
                let _ = SetTextColor(dc, COLORREF(rgb(0xE9, 0xEA, 0xED)));
                let mut rc = RECT {
                    left: text_x,
                    top: y0 + layout.name_top,
                    right: text_x + text_w,
                    bottom: y0 + layout.name_top + layout.name_h,
                };
                let _ = DrawTextW(
                    dc,
                    &mut name_wide,
                    &mut rc,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );

                let mut path_wide: Vec<u16> = row.rel_path.encode_utf16().collect();
                let _ = SelectObject(dc, HGDIOBJ(font_sub.0));
                let _ = SetTextColor(dc, COLORREF(rgb(0x8C, 0x92, 0x9C)));
                let mut rc = RECT {
                    left: text_x,
                    top: y0 + layout.path_top,
                    right: text_x + text_w,
                    bottom: y0 + layout.path_top + layout.path_h,
                };
                let _ = DrawTextW(
                    dc,
                    &mut path_wide,
                    &mut rc,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                let _ = SelectObject(dc, old_font);
            }
        }

        let _ = GdiFlush();
        let pixels = std::slice::from_raw_parts(dst, len).to_vec();

        let _ = SelectObject(dc, old_bmp);
        let _ = DeleteObject(HGDIOBJ(font_item.0));
        let _ = DeleteObject(HGDIOBJ(font_sub.0));
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(dc);
        let _ = ReleaseDC(None, screen);
        Some(pixels)
    }
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

fn write_bmp24(path: &Path, width: u32, height: u32, bgra: &[u8]) -> std::io::Result<()> {
    let row_size = ((width * 3 + 3) / 4) * 4;
    let data_size = row_size * height;
    let mut buf = vec![0u8; 54 + data_size as usize];
    buf[0] = b'B';
    buf[1] = b'M';
    buf[2..6].copy_from_slice(&((54 + data_size) as u32).to_le_bytes());
    buf[10..14].copy_from_slice(&54u32.to_le_bytes());
    buf[14..18].copy_from_slice(&40u32.to_le_bytes());
    buf[18..22].copy_from_slice(&(width as i32).to_le_bytes());
    buf[22..26].copy_from_slice(&(height as i32).to_le_bytes());
    buf[26..28].copy_from_slice(&1u16.to_le_bytes());
    buf[28..30].copy_from_slice(&24u16.to_le_bytes());
    buf[34..38].copy_from_slice(&data_size.to_le_bytes());

    let out = &mut buf[54..];
    for y in 0..height {
        let src_y = height - 1 - y;
        let src_row = src_y as usize * width as usize * 4;
        let dst_row = y as usize * row_size as usize;
        for x in 0..width {
            let s = src_row + x as usize * 4;
            let d = dst_row + x as usize * 3;
            out[d] = bgra[s];
            out[d + 1] = bgra[s + 1];
            out[d + 2] = bgra[s + 2];
        }
    }
    std::fs::write(path, buf)
}

// ---------------------------------------------------------------------------
// --bench
// ---------------------------------------------------------------------------
pub fn run_bench_mode(cfg: &Config, dpi_arg: Option<u32>) -> i32 {
    ensure_console();
    let dpi = dpi_arg.filter(|d| *d > 0).unwrap_or_else(system_dpi);
    let dirs = cfg
        .directories
        .iter()
        .map(|d| d.display().to_string())
        .collect::<Vec<_>>()
        .join(";");
    let mut out = String::new();
    out.push_str(&format!(
        "bench: dir={} recursive={} dpi={}\n",
        dirs,
        if cfg.recursive { 1 } else { 0 },
        dpi
    ));

    // 1. Directory scanning.
    let t0 = Instant::now();
    let entries = scan_directories(&cfg.directories, cfg.recursive);
    let scan_ms = t0.elapsed().as_secs_f64() * 1000.0;
    out.push_str(&format!(
        "bench: scan        {:9.2} ms   exe={}\n",
        scan_ms,
        entries.len()
    ));

    let t0 = Instant::now();
    let warm = scan_directories(&cfg.directories, cfg.recursive);
    let warm_ms = t0.elapsed().as_secs_f64() * 1000.0;
    out.push_str(&format!(
        "bench: scan(warm)  {:9.2} ms   exe={}\n",
        warm_ms,
        warm.len()
    ));

    // 2. Filtering.
    let index = SearchIndex::new(entries);
    let usage = UsageStats::empty();
    for key in ["", "a", "s", "ex", "setup"] {
        let reps = 20;
        let t0 = Instant::now();
        let mut hits = 0usize;
        for _ in 0..reps {
            hits = index.filter(key, cfg.max_results, &usage).total;
        }
        let per = t0.elapsed().as_secs_f64() * 1000.0 / reps as f64;
        out.push_str(&format!(
            "bench: filter key='{}'  {:6.3} ms  hits={}\n",
            key, per, hits
        ));
    }

    // 3. Icon extraction (cold/warm via shell cache).
    let icon_size = crate::icon_cache::ICON_EXTRACTION_SIZE;
    let mut total = 0.0f64;
    let mut worst = 0.0f64;
    let mut first_screen = 0.0f64;
    for (i, e) in index.entries().iter().enumerate() {
        let t0 = Instant::now();
        let _ = crate::launcher::extract_icon_bgra(&e.full_path, icon_size);
        let d = t0.elapsed().as_secs_f64() * 1000.0;
        total += d;
        if i < 7 {
            first_screen += d;
        }
        if d > worst {
            worst = d;
        }
    }
    let n = index.entries().len();
    out.push_str(&format!(
        "bench: icon cold   {:9.2} ms   n={} avg={:.3} ms max={:.2} ms\n",
        total,
        n,
        if n == 0 { 0.0 } else { total / n as f64 },
        worst
    ));
    out.push_str(&format!(
        "bench:   first-screen 7 rows {:6.2} ms  (= worst UI-thread icon stall)\n",
        first_screen
    ));

    let mut total = 0.0f64;
    let mut worst = 0.0f64;
    for e in index.entries() {
        let t0 = Instant::now();
        let _ = crate::launcher::extract_icon_bgra(&e.full_path, icon_size);
        let d = t0.elapsed().as_secs_f64() * 1000.0;
        total += d;
        if d > worst {
            worst = d;
        }
    }
    out.push_str(&format!(
        "bench: icon warm   {:9.2} ms   n={} avg={:.3} ms max={:.2} ms\n",
        total,
        n,
        if n == 0 { 0.0 } else { total / n as f64 },
        worst
    ));

    // 4. UI-thread icon path: cache lookup only, never extraction.
    let visible = 7usize;
    if n > 0 {
        let cache = IconCache::new();
        let frames_visible = visible.min(n);
        let extracts_before = cache.extraction_count();

        let t0 = Instant::now();
        for e in index.entries().iter().take(frames_visible) {
            let _ = cache.peek(&e.full_path);
        }
        let first_frame = t0.elapsed().as_secs_f64() * 1000.0;
        let extracts_first = cache.extraction_count() - extracts_before;

        let reps = 49;
        let t0 = Instant::now();
        for _ in 0..reps {
            for e in index.entries().iter().take(frames_visible) {
                let _ = cache.peek(&e.full_path);
            }
        }
        let next_frames = t0.elapsed().as_secs_f64() * 1000.0;
        let extracts_all = cache.extraction_count() - extracts_before;

        out.push_str(&format!(
            "bench: repaint COLD 1st frame        {:8.3} ms   <- popup-open frame (cold cache)\n",
            first_frame
        ));
        out.push_str(&format!(
            "bench:   icon-extracts during 1st frame = {}   (must be 0: UI thread never extracts)\n",
            extracts_first
        ));
        out.push_str(&format!(
            "bench: repaint COLD next {} frames   {:8.2} ms  (= {:.3} ms/frame)\n",
            reps,
            next_frames,
            next_frames / reps as f64
        ));
        out.push_str(&format!(
            "bench:   icon-extracts during all {} frames = {}   (must be 0)\n",
            reps + 1,
            extracts_all
        ));

        // Warm cache: prefetch then measure lookup-only frames.
        let cache = IconCache::new();
        for e in index.entries().iter().take(frames_visible) {
            let _ = cache.extract_and_cache(&e.full_path);
        }
        let reps = 50;
        let t0 = Instant::now();
        for _ in 0..reps {
            for e in index.entries().iter().take(frames_visible) {
                let _ = cache.peek(&e.full_path);
            }
        }
        let warm_total = t0.elapsed().as_secs_f64() * 1000.0;
        out.push_str(&format!(
            "bench: repaint WARM-cache {} rows x{}  {:8.2} ms  (= {:.3} ms/frame)\n",
            frames_visible,
            reps,
            warm_total,
            warm_total / reps as f64
        ));
    }

    write_stdout(&out);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> CliOptions {
        parse_args(args.iter().map(OsString::from)).unwrap()
    }

    #[test]
    fn parses_cli_priority_and_flags() {
        let opts = parse(&[
            "--dir",
            "D:/A",
            "--recurse",
            "--hotkey",
            "Ctrl+Alt+K",
            "--max-results",
            "99999",
            "--config",
            "x.ini",
            "--show",
        ]);
        assert_eq!(opts.config_path, Some(PathBuf::from("x.ini")));
        assert_eq!(opts.overrides.directories, vec![PathBuf::from("D:/A")]);
        assert_eq!(opts.overrides.hotkey.as_deref(), Some("Ctrl+Alt+K"));
        assert_eq!(opts.overrides.recursive, Some(true));
        assert_eq!(opts.overrides.max_results, Some(5000));
        assert_eq!(
            opts.action,
            CliAction::Run {
                show_popup: true,
                open_settings: false
            }
        );
        let opts = parse(&["--no-recurse", "--settings"]);
        assert_eq!(opts.overrides.recursive, Some(false));
        assert_eq!(
            opts.action,
            CliAction::Run {
                show_popup: false,
                open_settings: true
            }
        );
    }

    #[test]
    fn calc_consumes_negative_expressions_and_action_precedence() {
        let opts = parse(&["--calc", "-2^2", "--list"]);
        assert_eq!(opts.action, CliAction::Calc("-2^2".into()));
        let opts = parse(&["--list", "out.txt", "--bench"]);
        assert_eq!(opts.action, CliAction::List(Some(PathBuf::from("out.txt"))));
        let opts = parse(&["--list", "--bench"]);
        assert_eq!(opts.action, CliAction::List(None));
        let opts = parse(&["--layout-check", "--dpi", "120"]);
        assert_eq!(opts.action, CliAction::LayoutCheck { dpi: Some(120) });
        let opts = parse(&["--bench", "--dpi", "96"]);
        assert_eq!(opts.action, CliAction::Bench { dpi: Some(96) });
        let opts = parse(&[
            "--render-sample",
            "a.bmp",
            "--synthetic-icons",
            "--layout-out",
            "a.json",
        ]);
        assert_eq!(
            opts.action,
            CliAction::RenderSample {
                out: Some(PathBuf::from("a.bmp")),
                synthetic: true,
                dpi: None,
                layout_out: Some(PathBuf::from("a.json"))
            }
        );
    }

    #[test]
    fn missing_values_and_help() {
        assert!(parse_args(vec![OsString::from("--dir")]).is_err());
        assert!(parse_args(vec![OsString::from("--hotkey")]).is_err());
        assert!(parse_args(vec![OsString::from("--config")]).is_err());
        assert!(parse_args(vec![OsString::from("--max-results"), OsString::from("abc")]).is_err());
        let opts = parse(&["--help"]);
        assert_eq!(opts.action, CliAction::Help);
    }

    #[test]
    fn unknown_args_are_ignored() {
        let opts = parse(&["--whatever", "value", "positional"]);
        assert_eq!(
            opts.action,
            CliAction::Run {
                show_popup: false,
                open_settings: false
            }
        );
    }
}
