//! Win32 integration helpers: launching executables, clipboard access,
//! extracting EXE icons into BGRA pixels and generating the launcher icon.

use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;

use windows::Win32::Foundation::{CloseHandle, GetLastError, GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DI_NORMAL, DestroyIcon, DrawIconEx, HICON, ICON_BIG, ICONINFO,
    MB_ICONERROR, MB_OK, MessageBoxW, PrivateExtractIconsW, SW_SHOWNORMAL, SendMessageW,
    WM_SETICON,
};
use windows::core::PCWSTR;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

// ---------------------------------------------------------------------------
// Launching
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchError {
    pub path: std::path::PathBuf,
    pub code: u32,
    pub message: String,
}

/// Launch an executable with the shell's "open" verb. On success the popup
/// should be hidden by the caller.
pub fn launch_exe(path: &Path, owner: Option<HWND>) -> Result<(), LaunchError> {
    let file = wide_path(path);
    let verb = wide("open");
    let mut info: SHELLEXECUTEINFOW = unsafe { zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.hwnd = owner.unwrap_or_default();
    info.lpVerb = PCWSTR(verb.as_ptr());
    info.lpFile = PCWSTR(file.as_ptr());
    info.nShow = SW_SHOWNORMAL.0;

    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => {
            if !info.hProcess.is_invalid() {
                let _ = unsafe { CloseHandle(info.hProcess) };
            }
            Ok(())
        }
        Err(err) => {
            let mut code = unsafe { GetLastError() }.0;
            if code == 0 {
                code = err.code().0 as u32;
            }
            let message = format!("无法启动：\n{}\n\n错误码：{}", path.display(), code);
            Err(LaunchError {
                path: path.to_path_buf(),
                code,
                message,
            })
        }
    }
}

/// Show a launch error in a modal native message box.
pub fn show_launch_error(owner: Option<HWND>, err: &LaunchError) {
    let text = wide(&err.message);
    let caption = wide("FlashLauncher");
    unsafe {
        MessageBoxW(
            owner,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_ICONERROR | MB_OK,
        );
    }
}

// ---------------------------------------------------------------------------
// Clipboard
// ---------------------------------------------------------------------------
const CF_UNICODETEXT_FORMAT: u32 = 13;

/// Write UTF-16 text to the Windows clipboard. Returns false if the clipboard
/// is busy/unavailable instead of silently succeeding.
pub fn copy_text_to_clipboard(text: &str, owner: Option<HWND>) -> bool {
    let mut utf16: Vec<u16> = text.encode_utf16().collect();
    utf16.push(0);
    let bytes = utf16.len() * size_of::<u16>();

    for attempt in 0..6 {
        let opened = unsafe { OpenClipboard(owner) };
        if opened.is_err() {
            if attempt < 5 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            continue;
        }
        let mut ok = false;
        unsafe {
            if EmptyClipboard().is_ok()
                && let Ok(hglobal) = GlobalAlloc(GMEM_MOVEABLE, bytes)
            {
                let ptr = GlobalLock(hglobal);
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr as *mut u16, utf16.len());
                    let _ = GlobalUnlock(hglobal);
                    if SetClipboardData(CF_UNICODETEXT_FORMAT, Some(HANDLE(hglobal.0))).is_ok() {
                        ok = true; // ownership transferred to the system
                    } else {
                        let _ = GlobalFree(Some(HGLOBAL(hglobal.0)));
                    }
                } else {
                    let _ = GlobalFree(Some(HGLOBAL(hglobal.0)));
                }
            }
            let _ = CloseClipboard();
        }
        if ok {
            return true;
        }
        if attempt < 5 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Runtime generated launcher icon (magnifier on a blue rounded square)
// ---------------------------------------------------------------------------
/// Generate `size x size` BGRA pixels (straight alpha) for the launcher icon.
pub fn generate_launcher_icon_bgra(size: u32) -> Vec<u8> {
    let size_f = size as f64;
    let mut px = vec![0u8; (size as usize) * (size as usize) * 4];

    let cx = size_f * 0.42;
    let cy = size_f * 0.42;
    let radius = size_f * 0.26;
    let stroke = (1.6_f64).max(size_f * 0.075);
    let ax = size_f * 0.62;
    let ay = size_f * 0.62;
    let bx = size_f * 0.86;
    let by = size_f * 0.86;
    let corner = size_f * 0.22;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f64 + 0.5;
            let fy = y as f64 + 0.5;

            // Rounded square background.
            let dx = (corner - fx).max(fx - (size_f - corner)).max(0.0);
            let dy = (corner - fy).max(fy - (size_f - corner)).max(0.0);
            if dx * dx + dy * dy > corner * corner {
                continue;
            }

            let mut bgra = [0xACu8, 0x60, 0x32, 0xFF]; // blue square (#3260AC)

            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let mut white = (d - radius).abs() <= stroke / 2.0;

            if !white {
                let vx = bx - ax;
                let vy = by - ay;
                let wx = fx - ax;
                let wy = fy - ay;
                let len2 = vx * vx + vy * vy;
                let mut t = if len2 > 0.0 {
                    (wx * vx + wy * vy) / len2
                } else {
                    0.0
                };
                t = t.clamp(0.0, 1.0);
                let px2 = ax + t * vx;
                let py2 = ay + t * vy;
                let dist = ((fx - px2).powi(2) + (fy - py2).powi(2)).sqrt();
                white = dist <= stroke / 2.0 + 0.4;
            }
            if white {
                bgra = [0xFF, 0xFF, 0xFF, 0xFF];
            }

            let off = ((y as usize) * (size as usize) + x as usize) * 4;
            px[off..off + 4].copy_from_slice(&bgra);
        }
    }
    px
}

/// Generate `size x size` BGRA pixels (straight alpha) for the Calculator
/// target icon: a white equals sign on a teal rounded square.
pub fn generate_calculator_icon_bgra(size: u32) -> Vec<u8> {
    let size_f = size as f64;
    let mut px = vec![0u8; (size as usize) * (size as usize) * 4];
    let corner = size_f * 0.22;
    let bar_x0 = size_f * 0.27;
    let bar_x1 = size_f * 0.73;
    let bar_thickness = (1.5_f64).max(size_f * 0.085);
    let bar_y1 = size_f * 0.39;
    let bar_y2 = size_f * 0.61;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f64 + 0.5;
            let fy = y as f64 + 0.5;

            // Rounded square background.
            let dx = (corner - fx).max(fx - (size_f - corner)).max(0.0);
            let dy = (corner - fy).max(fy - (size_f - corner)).max(0.0);
            if dx * dx + dy * dy > corner * corner {
                continue;
            }

            let white_bars = (bar_x0..=bar_x1).contains(&fx)
                && ((fy - bar_y1).abs() <= bar_thickness / 2.0
                    || (fy - bar_y2).abs() <= bar_thickness / 2.0);
            let mut bgra = [0x74u8, 0x8B, 0x2E, 0xFF]; // teal square (#2E8B74)
            if white_bars {
                bgra = [0xFF, 0xFF, 0xFF, 0xFF];
            }

            let off = ((y as usize) * (size as usize) + x as usize) * 4;
            px[off..off + 4].copy_from_slice(&bgra);
        }
    }
    px
}

/// Create an HICON from straight-alpha BGRA pixels.
pub fn create_hicon_from_bgra(size: u32, bgra: &[u8]) -> Option<HICON> {
    let w = size as i32;
    let h = size as i32;
    let expected = (size as usize) * (size as usize) * 4;
    if bgra.len() != expected {
        return None;
    }

    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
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
        let Ok(color_bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(dc);
            let _ = ReleaseDC(None, screen);
            return None;
        };
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(color_bmp.0));
            let _ = DeleteDC(dc);
            let _ = ReleaseDC(None, screen);
            return None;
        }
        std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, expected);
        let old = SelectObject(dc, HGDIOBJ(color_bmp.0));
        let _ = SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let _ = ReleaseDC(None, screen);

        // 1bpp AND mask: bit 1 = transparent.
        let row_bytes = (((size as usize) + 15) / 16) * 2;
        let mut mask_bits = vec![0xFFu8; row_bytes * size as usize];
        for y in 0..size as usize {
            for x in 0..size as usize {
                let a = bgra[(y * size as usize + x) * 4 + 3];
                if a >= 128 {
                    let byte = y * row_bytes + x / 8;
                    mask_bits[byte] &= !(0x80u8 >> (x % 8));
                }
            }
        }
        let mask = CreateBitmap(w, h, 1, 1, Some(mask_bits.as_ptr() as *const _));
        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&icon_info).ok();
        let _ = DeleteObject(HGDIOBJ(mask.0));
        let _ = DeleteObject(HGDIOBJ(color_bmp.0));
        icon
    }
}

/// System-metric sized tray icon generated at runtime.
pub fn make_tray_icon() -> Option<HICON> {
    let size = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows::Win32::UI::WindowsAndMessaging::SM_CXSMICON,
        )
    };
    let size = if (16..=64).contains(&size) {
        size as u32
    } else {
        16
    };
    let px = generate_launcher_icon_bgra(size);
    create_hicon_from_bgra(size, &px)
}

pub fn make_app_icon() -> Option<HICON> {
    let size = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows::Win32::UI::WindowsAndMessaging::SM_CXICON,
        )
    };
    let size = if (16..=128).contains(&size) {
        size as u32
    } else {
        32
    };
    let px = generate_launcher_icon_bgra(size);
    create_hicon_from_bgra(size, &px)
}

/// Set the big window icon (taskbar/Alt+Tab) for a native HWND.
pub fn set_window_icon(hwnd: HWND, icon: HICON) {
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETICON,
            Some(windows::Win32::Foundation::WPARAM(ICON_BIG as usize)),
            Some(windows::Win32::Foundation::LPARAM(icon.0 as isize)),
        );
    }
}

// ---------------------------------------------------------------------------
// EXE icon extraction
// ---------------------------------------------------------------------------
/// Extract an icon for `path` as `size x size` straight-alpha BGRA pixels.
/// Never called from the GPUI render path (always from the background icon worker).
pub fn extract_icon_bgra(path: &Path, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    // The shell icon APIs are not reliable when called concurrently from
    // several COM apartments. Extraction in the app is a single background
    // worker; serialize here so tests and future multi-worker callers stay safe.
    static EXTRACT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _lock = EXTRACT_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Shell icon APIs require COM on the calling thread. Balance every
    // successful CoInitializeEx with CoUninitialize.
    struct ComGuard(bool);
    impl ComGuard {
        fn new() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self(hr.is_ok())
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let _com = ComGuard::new();

    let icon = extract_hicon(path, size)?;
    let result = icon_to_bgra(icon, size as i32, size as i32);
    let _ = unsafe { DestroyIcon(icon) };
    result.map(|pixels| (size, size, pixels))
}

fn extract_hicon(path: &Path, size: u32) -> Option<HICON> {
    let wide_file = wide_path(path);

    // Preferred: extract at the requested size straight from the PE resources.
    if wide_file.len() <= 260 {
        let mut arr = [0u16; 260];
        arr[..wide_file.len()].copy_from_slice(&wide_file);
        let mut icons: [HICON; 1] = unsafe { zeroed() };
        let count = unsafe {
            PrivateExtractIconsW(
                &arr,
                0,
                size as i32,
                size as i32,
                Some(&mut icons[..]),
                None,
                0,
            )
        };
        if count >= 1 && !icons[0].is_invalid() {
            return Some(icons[0]);
        }
    }

    // Fallback 1: shell icon for the actual path.
    let mut sfi: SHFILEINFOW = unsafe { zeroed() };
    let res = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide_file.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if res != 0 && !sfi.hIcon.is_invalid() {
        return Some(sfi.hIcon);
    }

    // Fallback 2: generic icon for the extension (covers executables with no
    // embedded icon resources, e.g. console tools).
    let dummy = wide("flashlauncher-placeholder.exe");
    let mut sfi: SHFILEINFOW = unsafe { zeroed() };
    let res = unsafe {
        SHGetFileInfoW(
            PCWSTR(dummy.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if res != 0 && !sfi.hIcon.is_invalid() {
        Some(sfi.hIcon)
    } else {
        None
    }
}

/// Draw the icon once on black and once on white; recover straight alpha and
/// colour from the two composites. Works for 1-bit mask icons and 32bpp alpha icons.
fn icon_to_bgra(icon: HICON, width: i32, height: i32) -> Option<Vec<u8>> {
    if width <= 0 || height <= 0 {
        return None;
    }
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
            biWidth: width,
            biHeight: -height,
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
        let old = SelectObject(dc, HGDIOBJ(bmp.0));
        let dst = bits as *mut u8;

        // Black background.
        std::ptr::write_bytes(dst, 0, len);
        let draw_ok_a = DrawIconEx(dc, 0, 0, icon, width, height, 0, None, DI_NORMAL).is_ok();
        let black = if draw_ok_a {
            std::slice::from_raw_parts(dst, len).to_vec()
        } else {
            vec![0u8; len]
        };

        // White background.
        std::ptr::write_bytes(dst, 0xFF, len);
        let draw_ok_b = DrawIconEx(dc, 0, 0, icon, width, height, 0, None, DI_NORMAL).is_ok();
        if !draw_ok_a || !draw_ok_b {
            let _ = SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(dc);
            let _ = ReleaseDC(None, screen);
            return None;
        }
        let white = std::slice::from_raw_parts(dst, len).to_vec();

        let _ = SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(dc);
        let _ = ReleaseDC(None, screen);

        let mut out = vec![0u8; len];
        let pixels = (width as usize) * (height as usize);
        for i in 0..pixels {
            let o = i * 4;
            // BGRA byte order from the DIB.
            let b0 = black[o] as f32;
            let g0 = black[o + 1] as f32;
            let r0 = black[o + 2] as f32;
            let b1 = white[o] as f32;
            let g1 = white[o + 1] as f32;
            let r1 = white[o + 2] as f32;

            let diff = ((b1 - b0) + (g1 - g0) + (r1 - r0)) / 3.0;
            let a = (1.0 - diff / 255.0).clamp(0.0, 1.0);
            if a <= 1.0 / 255.0 {
                continue; // fully transparent
            }
            let b = (b0 / a).round().clamp(0.0, 255.0) as u8;
            let g = (g0 / a).round().clamp(0.0, 255.0) as u8;
            let r = (r0 / a).round().clamp(0.0, 255.0) as u8;
            out[o] = b;
            out[o + 1] = g;
            out[o + 2] = r;
            out[o + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::DataExchange::{GetClipboardData, OpenClipboard};

    #[test]
    fn generated_icon_has_transparent_corners_and_white_magnifier() {
        let size = 32u32;
        let px = generate_launcher_icon_bgra(size);
        assert_eq!(px.len(), 32 * 32 * 4);
        // Corner transparent.
        assert_eq!(px[3], 0);
        // Center is opaque blue.
        let center = ((16 * 32 + 16) * 4) as usize;
        assert_eq!(px[center + 3], 255);
        // Some white pixels from the magnifier ring/handle.
        let white_count = px
            .chunks_exact(4)
            .filter(|p| p[0] == 255 && p[1] == 255 && p[2] == 255 && p[3] == 255)
            .count();
        assert!(white_count > 10, "white_count={white_count}");
    }

    #[test]
    fn generated_calculator_icon_has_equals_bars() {
        let size = 32u32;
        let px = generate_calculator_icon_bgra(size);
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0, "corner must be transparent");
        let white_count = px
            .chunks_exact(4)
            .filter(|p| p[0] == 255 && p[1] == 255 && p[2] == 255 && p[3] == 255)
            .count();
        assert!(white_count > 20, "white_count={white_count}");
        let teal_count = px
            .chunks_exact(4)
            .filter(|p| p[0] == 0x74 && p[1] == 0x8B && p[2] == 0x2E && p[3] == 255)
            .count();
        assert!(teal_count > 100, "teal_count={teal_count}");
    }

    #[test]
    fn creates_hicon_from_bgra_and_rejects_wrong_size() {
        let px = generate_launcher_icon_bgra(16);
        let icon = create_hicon_from_bgra(16, &px).expect("icon");
        assert!(!icon.is_invalid());
        unsafe {
            let _ = DestroyIcon(icon);
        }
        assert!(create_hicon_from_bgra(16, &px[..px.len() - 4]).is_none());
    }

    #[test]
    fn extracts_a_usable_icon_from_current_test_executable() {
        let exe = std::env::current_exe().unwrap();
        let (w, h, px) = extract_icon_bgra(&exe, 48).expect("icon extraction");
        assert_eq!((w, h), (48, 48));
        assert_eq!(px.len(), 48 * 48 * 4);
        let opaque = px.chunks_exact(4).filter(|p| p[3] > 0).count();
        assert!(opaque > 0, "no opaque pixels extracted");
        let has_color = px
            .chunks_exact(4)
            .any(|p| p[3] > 0 && (p[0] != p[1] || p[1] != p[2]));
        assert!(has_color, "extracted icon has no color variation");
    }

    #[test]
    fn concurrent_icon_extraction_is_stable() {
        let exe = std::env::current_exe().unwrap();
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let p = exe.clone();
                std::thread::spawn(move || {
                    for _ in 0..5 {
                        let (w, h, px) = extract_icon_bgra(&p, 48).expect("icon");
                        assert_eq!((w, h), (48, 48));
                        assert_eq!(px.len(), 48 * 48 * 4);
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
    }

    #[test]
    fn clipboard_roundtrip_works() {
        let sentinel = "FLASHLAUNCHER_CLIPBOARD_SENTINEL";
        assert!(copy_text_to_clipboard(sentinel, None));
        let text = "2+2=4 中文 ✓";
        assert!(copy_text_to_clipboard(text, None));

        unsafe {
            let mut read = None;
            for _ in 0..10 {
                if OpenClipboard(Some(HWND::default())).is_ok() {
                    if let Ok(h) = GetClipboardData(CF_UNICODETEXT_FORMAT) {
                        let ptr = GlobalLock(HGLOBAL(h.0));
                        if !ptr.is_null() {
                            let mut len = 0;
                            let p = ptr as *const u16;
                            while *p.add(len) != 0 {
                                len += 1;
                            }
                            let slice = std::slice::from_raw_parts(p, len);
                            read = Some(String::from_utf16_lossy(slice));
                            let _ = GlobalUnlock(HGLOBAL(h.0));
                        }
                    }
                    let _ = CloseClipboard();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(read.as_deref(), Some(text));
        }
    }
}
