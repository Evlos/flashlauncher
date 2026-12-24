mod common;

use common::{TempDir, run_bin, stdout_string, write_file};
use std::fs;

fn parse_layout_line(text: &str) -> std::collections::HashMap<String, i32> {
    let mut map = std::collections::HashMap::new();
    for part in text.trim().split_whitespace() {
        if let Some((k, v)) = part.split_once('=') {
            if let Ok(n) = v.parse::<i32>() {
                map.insert(k.to_string(), n);
            }
        }
    }
    map
}

#[test]
fn layout_check_delta_is_zero_across_dpis() {
    for dpi in ["96", "120", "144", "192"] {
        let out = run_bin(&["--layout-check", "--dpi", dpi]);
        assert_eq!(out.status.code(), Some(0), "dpi={dpi}");
        let text = stdout_string(&out);
        let map = parse_layout_line(&text);
        assert_eq!(map.get("delta").copied(), Some(0), "{text}");
        assert_eq!(
            map.get("iconCenter"),
            map.get("textCenter"),
            "dpi={dpi}: {text}"
        );
        let icon_top = map["iconTop"];
        let icon_size = map["iconSize"];
        let row_h = map["rowH"];
        assert!(icon_top >= 0 && icon_top + icon_size <= row_h, "{text}");
        let text_top = map["textTop"];
        let text_h = map["textBlockH"];
        assert!(text_top >= 0 && text_top + text_h <= row_h, "{text}");
    }
}

fn json_number(json: &str, key: &str) -> i32 {
    let needle = format!("\"{key}\": ");
    let start = json
        .find(&needle)
        .unwrap_or_else(|| panic!("missing {key}"))
        + needle.len();
    let rest = &json[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(rest.len());
    rest[..end].parse().unwrap()
}

fn bmp_pixel(bmp: &[u8], width: usize, height: usize, x: usize, y: usize) -> (u8, u8, u8) {
    let row_size = ((width * 3 + 3) / 4) * 4;
    let offset = 54 + (height - 1 - y) * row_size + x * 3;
    (bmp[offset + 2], bmp[offset + 1], bmp[offset]) // R, G, B
}

#[test]
fn render_sample_pixels_match_declared_geometry() {
    let dir = TempDir::new("render");
    let bmp_path = dir.path().join("sample.bmp");
    let json_path = dir.path().join("layout.json");
    let out = run_bin(&[
        "--config",
        &dir.path().join("nope.ini").to_string_lossy(),
        "--render-sample",
        &bmp_path.to_string_lossy(),
        "--synthetic-icons",
        "--dpi",
        "96",
        "--layout-out",
        &json_path.to_string_lossy(),
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout_string(&out));
    let json = fs::read_to_string(&json_path).unwrap();
    let bmp = fs::read(&bmp_path).unwrap();

    assert_eq!(&bmp[0..2], b"BM");
    let width = i32::from_le_bytes(bmp[18..22].try_into().unwrap()) as usize;
    let height = i32::from_le_bytes(bmp[22..26].try_into().unwrap()) as usize;
    assert_eq!(width, 680);
    let dpi = json_number(&json, "dpi");
    assert_eq!(dpi, 96);
    let row_h = json_number(&json, "rowH") as usize;
    let list_top = json_number(&json, "listTop") as usize;
    let row_left = json_number(&json, "rowLeft") as usize;
    let row_right = json_number(&json, "rowRight") as usize;
    let icon_x = json_number(&json, "iconX") as usize;
    let icon_top = json_number(&json, "iconTop") as usize;
    let icon_size = json_number(&json, "iconSize") as usize;
    let icon_center = json_number(&json, "iconCenter");
    let text_top = json_number(&json, "textTop");
    let text_h = json_number(&json, "textBlockH");
    let text_center = json_number(&json, "textCenter");
    assert_eq!(
        icon_center, text_center,
        "icon/text block centres must match"
    );
    assert_eq!(
        icon_top as i32 + icon_size as i32 / 2,
        text_top + text_h / 2
    );
    assert_eq!(height, list_top + row_h * 6 + 16);

    // For each of the 6 rows, the solid magenta icon must occupy exactly the
    // declared rectangle (no offset, no clipping) and stay inside its row.
    for row in 0..6 {
        let row_top = list_top + row * row_h;
        let x0 = row_left + icon_x;
        let y0 = row_top + icon_top;
        let mut min_x = usize::MAX;
        let mut min_y = usize::MAX;
        let mut max_x = 0usize;
        let mut max_y = 0usize;
        for y in row_top..row_top + row_h {
            for x in 0..width {
                let (r, g, b) = bmp_pixel(&bmp, width, height, x, y);
                if r > 200 && b > 200 && g < 60 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        assert_eq!(min_x, x0, "row {row} icon left");
        assert_eq!(min_y, y0, "row {row} icon top");
        assert_eq!(max_x, x0 + icon_size - 1, "row {row} icon right");
        assert_eq!(max_y, y0 + icon_size - 1, "row {row} icon bottom");
        // Icon centre vs text block centre in pixel space.
        let icon_center_px = (min_y + max_y) as f32 / 2.0;
        let text_center_px = row_top as f32 + text_top as f32 + text_h as f32 / 2.0;
        assert!(
            (icon_center_px - text_center_px).abs() <= 1.0,
            "row {row}: icon={icon_center_px} text={text_center_px}"
        );
    }

    // Selected row (index 1) uses the selection blue background; the others
    // use the dark popup background.
    let row0_mid = list_top + row_h / 2;
    let row1_mid = list_top + row_h + row_h / 2;
    let (r, g, b) = bmp_pixel(&bmp, width, height, row_right - 8, row0_mid);
    assert_eq!((r, g, b), (0x1E, 0x1F, 0x22));
    let (r, g, b) = bmp_pixel(&bmp, width, height, row_right - 8, row1_mid);
    assert_eq!((r, g, b), (0x32, 0x60, 0xAC));

    // Text ink exists in both the name and path cells (x beyond the icon).
    let text_x = row_left + json_number(&json, "textX") as usize;
    let name_top = json_number(&json, "nameTop") as usize;
    let path_top = json_number(&json, "pathTop") as usize;
    let name_h = json_number(&json, "nameH") as usize;
    let mut name_ink = 0;
    let mut path_ink = 0;
    for y in list_top + name_top..list_top + name_top + name_h {
        for x in text_x..row_right - 12 {
            let (r, g, b) = bmp_pixel(&bmp, width, height, x, y);
            if r > 150 && g > 150 && b > 150 {
                name_ink += 1;
            }
        }
    }
    for y in list_top + path_top..list_top + path_top + 14 {
        for x in text_x..row_right - 12 {
            let (r, g, b) = bmp_pixel(&bmp, width, height, x, y);
            if r > 90 && g > 90 && b > 90 {
                path_ink += 1;
            }
        }
    }
    assert!(name_ink > 20, "name_ink={name_ink}");
    assert!(path_ink > 20, "path_ink={path_ink}");

    // Nothing painted outside the list rows at the very top of the window.
    let (r, g, b) = bmp_pixel(&bmp, width, height, 5, 5);
    assert_eq!((r, g, b), (0x1E, 0x1F, 0x22));
}

#[test]
fn bench_reports_zero_ui_thread_icon_extractions() {
    let dir = TempDir::new("bench");
    for i in 0..4 {
        write_file(&dir.path().join(format!("tool{i}.exe")), b"not-a-real-pe");
    }
    write_file(&dir.path().join("readme.txt"), b"x");
    let config = dir.path().join("bench.ini");
    fs::write(
        &config,
        format!(
            "[Launcher]\nDirectory={}\nMaxResults=100\nRecursive=1\n",
            dir.path().display()
        ),
    )
    .unwrap();
    let out = run_bin(&[
        "--config",
        &config.to_string_lossy(),
        "--bench",
        "--dpi",
        "96",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout_string(&out));
    let text = stdout_string(&out);
    for needle in [
        "bench: scan",
        "bench: scan(warm)",
        "bench: filter key=''",
        "bench: icon cold",
        "bench: repaint COLD 1st frame",
        "icon-extracts during 1st frame = 0",
        "icon-extracts during all 50 frames = 0",
        "bench: repaint WARM-cache",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
    }
    assert!(text.contains("exe=4"), "{text}");
}
