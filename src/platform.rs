//! Win32 platform service thread: single-instance notification, global hotkey
//! registration with fallback, system tray icon/menu/balloons, and window
//! message routing into the GPUI event loop.
//!
//! The platform thread owns a hidden top-level window with its own message
//! loop. GPUI runs on the main thread; events flow through an async channel.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT,
    SetLastError, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, HICON,
    HWND_BROADCAST, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SM_CXSMICON, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, TranslateMessage, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSEXW,
};
use windows::core::PCWSTR;

use crate::hotkey::{Hotkey, fallback_candidates, parse_hotkey};
use crate::launcher::{make_app_icon, make_tray_icon, wide};

const CLASS_NAME: &str = "FlashLauncher.PlatformWindow";
const SHOW_POPUP_MESSAGE: &str = "FlashLauncher.ShowPopup.v1";
const SINGLETON_MUTEX: &str = "Local\\FlashLauncher.Singleton.v1";

const HOTKEY_ID: i32 = 1;
const TRAY_ID: u32 = 1;
const WM_TRAY_CALLBACK: u32 = WM_APP + 20;
const WM_APP_WAKE: u32 = WM_APP + 21;
const CMD_TRAY_SHOW: u32 = 200;
const CMD_TRAY_EXIT: u32 = 201;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformEvent {
    /// Global hotkey pressed: toggle the popup.
    TogglePopup,
    /// Tray click or second-instance request: show/focus the popup.
    ShowPopup,
    /// Tray menu "exit" or equivalent.
    Quit,
    /// Result of (re-)registering the global hotkey.
    HotkeyApplied {
        configured: String,
        /// `None` when every candidate failed.
        effective: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformCommand {
    UpdateHotkey(String),
    Quit,
}

struct SharedState {
    hwnd_raw: isize,
    tray_icon_raw: isize,
    cmd_rx: Receiver<PlatformCommand>,
    event_tx: async_channel::Sender<PlatformEvent>,
    hotkey: Option<Hotkey>,
    effective: String,
    tray_added: bool,
}

static SHARED: Mutex<Option<SharedState>> = Mutex::new(None);

fn shared() -> MutexGuard<'static, Option<SharedState>> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

fn send_event(ev: PlatformEvent) {
    let tx = shared().as_ref().map(|s| s.event_tx.clone());
    if let Some(tx) = tx {
        let _ = tx.try_send(ev);
    }
}

fn show_popup_message_id() -> u32 {
    static ID: LazyLock<u32> = LazyLock::new(|| {
        let name = wide(SHOW_POPUP_MESSAGE);
        unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) }
    });
    *ID
}

/// Broadcast "show popup" to the already running instance.
pub fn signal_existing_instance_show() {
    let id = show_popup_message_id();
    for i in 0..3 {
        unsafe {
            let _ = PostMessageW(Some(HWND_BROADCAST), id, WPARAM(0), LPARAM(0));
        }
        if i < 2 {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
}

// ---------------------------------------------------------------------------
// Single instance
// ---------------------------------------------------------------------------
pub struct SingleInstance {
    handle: HANDLE,
    primary: bool,
}

pub fn acquire_single_instance() -> SingleInstance {
    let name = wide(SINGLETON_MUTEX);
    unsafe {
        SetLastError(WIN32_ERROR(0));
    }
    match unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) } {
        Ok(handle) => {
            let err = unsafe { GetLastError() };
            SingleInstance {
                handle,
                primary: err != ERROR_ALREADY_EXISTS,
            }
        }
        Err(_) => SingleInstance {
            handle: unsafe { zeroed() },
            primary: true,
        },
    }
}

impl SingleInstance {
    pub fn is_primary(&self) -> bool {
        self.primary
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            let _ = unsafe { CloseHandle(self.handle) };
        }
    }
}

// ---------------------------------------------------------------------------
// Handle to the platform thread
// ---------------------------------------------------------------------------
#[derive(Clone)]
pub struct PlatformClient {
    cmd_tx: Sender<PlatformCommand>,
    hwnd_slot: Arc<AtomicIsize>,
}

impl PlatformClient {
    pub fn update_hotkey(&self, configured: &str) {
        self.send(PlatformCommand::UpdateHotkey(configured.to_string()));
    }

    pub fn request_quit(&self) {
        self.send(PlatformCommand::Quit);
    }

    fn send(&self, cmd: PlatformCommand) {
        if self.cmd_tx.send(cmd).is_err() {
            return;
        }
        self.wake();
    }

    fn wake(&self) {
        let h = self.hwnd_slot.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(h as *mut c_void)),
                    WM_APP_WAKE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

pub struct PlatformThread {
    client: PlatformClient,
    join: Option<std::thread::JoinHandle<()>>,
}

impl PlatformThread {
    pub fn client(&self) -> PlatformClient {
        self.client.clone()
    }

    pub fn shutdown(mut self) {
        if self.join.is_some() {
            self.client.request_quit();
            self.client.wake();
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for PlatformThread {
    fn drop(&mut self) {
        if let Some(join) = self.join.take() {
            self.client.request_quit();
            self.client.wake();
            let _ = join.join();
        }
    }
}

pub fn start_platform(
    initial_hotkey: String,
    event_tx: async_channel::Sender<PlatformEvent>,
) -> (PlatformClient, PlatformThread) {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let hwnd_slot = Arc::new(AtomicIsize::new(0));
    let slot = hwnd_slot.clone();
    let join = std::thread::Builder::new()
        .name("flashlauncher-platform".to_string())
        .spawn(move || platform_thread_main(initial_hotkey, event_tx, cmd_rx, slot))
        .expect("spawn platform thread");
    let client = PlatformClient { cmd_tx, hwnd_slot };
    let thread = PlatformThread {
        client: client.clone(),
        join: Some(join),
    };
    (client, thread)
}

// ---------------------------------------------------------------------------
// Tray helpers
// ---------------------------------------------------------------------------
fn copy_wide_array<const N: usize>(dst: &mut [u16; N], s: &str) {
    dst.fill(0);
    for (slot, code) in dst
        .iter_mut()
        .zip(s.encode_utf16())
        .take(N.saturating_sub(1))
    {
        *slot = code;
    }
}

fn base_nid(hwnd: HWND, icon: HICON, tooltip: &str) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = icon;
    copy_wide_array(&mut nid.szTip, tooltip);
    nid
}

fn add_tray(hwnd: HWND, icon: HICON, tooltip: &str) {
    let nid = base_nid(hwnd, icon, tooltip);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn update_tray_tooltip(tooltip: &str) {
    let (hwnd_raw, icon_raw) = {
        let guard = shared();
        match guard.as_ref() {
            Some(s) if s.tray_added => (s.hwnd_raw, s.tray_icon_raw),
            _ => return,
        }
    };
    let tooltip_owned = tooltip.to_string();
    let hwnd = HWND(hwnd_raw as *mut c_void);
    let icon = HICON(icon_raw as *mut c_void);
    let nid = base_nid(hwnd, icon, &tooltip_owned);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn show_balloon(title: &str, text: &str) {
    let (hwnd_raw, icon_raw) = {
        let guard = shared();
        match guard.as_ref() {
            Some(s) if s.tray_added => (s.hwnd_raw, s.tray_icon_raw),
            _ => return,
        }
    };
    let hwnd = HWND(hwnd_raw as *mut c_void);
    let icon = HICON(icon_raw as *mut c_void);
    let mut nid = base_nid(hwnd, icon, "");
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO;
    copy_wide_array(&mut nid.szInfoTitle, title);
    copy_wide_array(&mut nid.szInfo, text);
    unsafe {
        nid.Anonymous.uTimeout = 8000;
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn remove_tray() {
    let (hwnd_raw, was_added) = {
        let mut guard = shared();
        match guard.as_mut() {
            Some(s) => {
                let added = s.tray_added;
                s.tray_added = false;
                (s.hwnd_raw, added)
            }
            None => (0, false),
        }
    };
    if !was_added || hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn show_tray_menu(hwnd: HWND) {
    let effective = {
        let guard = shared();
        guard
            .as_ref()
            .map(|s| s.effective.clone())
            .unwrap_or_default()
    };
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }

    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let show_text = wide(&format!("打开启动器\t{effective}"));
    let exit_text = wide("退出");
    unsafe {
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_TRAY_SHOW as usize,
            PCWSTR(show_text.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_TRAY_EXIT as usize,
            PCWSTR(exit_text.as_ptr()),
        );
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
        let res = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            Some(0),
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        // With TPM_RETURNCMD the command id is returned in the BOOL payload.
        let cmd = res.0 as u32;
        if cmd == CMD_TRAY_SHOW {
            send_event(PlatformEvent::ShowPopup);
        } else if cmd == CMD_TRAY_EXIT {
            send_event(PlatformEvent::Quit);
            remove_tray();
            let _ = DestroyWindow(hwnd);
        }
    }
}

// ---------------------------------------------------------------------------
// Hotkey registration
// ---------------------------------------------------------------------------
fn apply_hotkey(configured: String) {
    let (hwnd_raw, old_hotkey) = {
        let mut guard = shared();
        match guard.as_mut() {
            Some(s) => (s.hwnd_raw, s.hotkey.take()),
            None => return,
        }
    };
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    if old_hotkey.is_some() {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
        }
    }

    let mut registered_hotkey = None;
    let mut effective = None;
    for candidate in fallback_candidates(&configured) {
        let Some(hk) = parse_hotkey(&candidate) else {
            continue;
        };
        let modifiers = HOT_KEY_MODIFIERS(hk.register_modifiers());
        if unsafe { RegisterHotKey(Some(hwnd), HOTKEY_ID, modifiers, hk.vk) }.is_ok() {
            registered_hotkey = Some(hk);
            effective = Some(candidate);
            break;
        }
    }

    {
        let mut guard = shared();
        if let Some(s) = guard.as_mut() {
            s.hotkey = registered_hotkey;
            s.effective = effective.clone().unwrap_or_else(|| configured.clone());
        }
    }

    let display = effective.clone().unwrap_or_else(|| configured.clone());
    update_tray_tooltip(&format!("FlashLauncher  ({display})"));

    if effective.as_deref() != Some(configured.as_str()) {
        match &effective {
            Some(eff) => show_balloon(
                "快捷键已被占用",
                &format!(
                    "{configured} 已被其它程序占用，\n已自动改用 {eff}\n（可在 Settings 里修改）"
                ),
            ),
            None => show_balloon(
                "快捷键注册失败",
                &format!("以下快捷键都已被占用：\n{configured}\n仍可从托盘图标打开窗口。"),
            ),
        }
    }

    send_event(PlatformEvent::HotkeyApplied {
        configured,
        effective,
    });
}

// ---------------------------------------------------------------------------
// Message pump thread
// ---------------------------------------------------------------------------
fn platform_thread_main(
    initial_hotkey: String,
    event_tx: async_channel::Sender<PlatformEvent>,
    cmd_rx: Receiver<PlatformCommand>,
    hwnd_slot: Arc<AtomicIsize>,
) {
    let app_icon = make_app_icon();
    let tray_icon = make_tray_icon();

    let class_name = wide(CLASS_NAME);
    let window_name = wide("FlashLauncher");
    let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();

    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: Default::default(),
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance.into(),
        hIcon: app_icon.unwrap_or_default(),
        hCursor: Default::default(),
        hbrBackground: Default::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        hIconSm: tray_icon.unwrap_or_default(),
    };
    unsafe {
        let _ = RegisterClassExW(&wc);
    }

    let hwnd = match unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(window_name.as_ptr()),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(_) => {
            if let Some(icon) = app_icon {
                let _ = unsafe { DestroyIcon(icon) };
            }
            if let Some(icon) = tray_icon {
                let _ = unsafe { DestroyIcon(icon) };
            }
            return;
        }
    };

    let hwnd_raw = hwnd.0 as isize;
    let tray_raw = tray_icon.map(|i| i.0 as isize).unwrap_or(0);
    {
        let mut guard = shared();
        *guard = Some(SharedState {
            hwnd_raw,
            tray_icon_raw: tray_raw,
            cmd_rx,
            event_tx,
            hotkey: None,
            effective: initial_hotkey.clone(),
            tray_added: false,
        });
    }

    if let Some(icon) = tray_icon {
        add_tray(hwnd, icon, &format!("FlashLauncher  ({initial_hotkey})"));
        if let Some(s) = shared().as_mut() {
            s.tray_added = true;
        }
    }

    apply_hotkey(initial_hotkey);
    hwnd_slot.store(hwnd_raw, Ordering::SeqCst);

    // Drain any command that arrived before the HWND was published.
    process_commands();

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    remove_tray();
    {
        let mut guard = shared();
        *guard = None;
    }
    hwnd_slot.store(0, Ordering::SeqCst);
    if let Some(icon) = tray_icon {
        let _ = unsafe { DestroyIcon(icon) };
    }
    if let Some(icon) = app_icon {
        let _ = unsafe { DestroyIcon(icon) };
    }
}

fn process_commands() {
    loop {
        let cmd = {
            let mut guard = shared();
            guard.as_mut().and_then(|s| s.cmd_rx.try_recv().ok())
        };
        let Some(cmd) = cmd else { break };
        match cmd {
            PlatformCommand::UpdateHotkey(configured) => apply_hotkey(configured),
            PlatformCommand::Quit => {
                let hwnd_raw = shared().as_ref().map(|s| s.hwnd_raw).unwrap_or(0);
                remove_tray();
                if hwnd_raw != 0 {
                    let _ = unsafe { DestroyWindow(HWND(hwnd_raw as *mut c_void)) };
                }
            }
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let _ = wparam;
    match msg {
        WM_HOTKEY => {
            send_event(PlatformEvent::TogglePopup);
            LRESULT(0)
        }
        WM_TRAY_CALLBACK => {
            let ev = (lparam.0 as u32) & 0xFFFF;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                send_event(PlatformEvent::ShowPopup);
            } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_tray_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_APP_WAKE => {
            process_commands();
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_tray();
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        other => {
            if other != 0 && other == show_popup_message_id() {
                send_event(PlatformEvent::ShowPopup);
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Misc window helpers
// ---------------------------------------------------------------------------
/// Opt the process into PerMonitorV2 DPI awareness (also embedded in app.manifest).
pub fn enable_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Raw monitor id (HMONITOR) under the mouse cursor, matching GPUI's DisplayId.
pub fn cursor_monitor_id() -> u64 {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    monitor.0 as u64
}

/// Configure DWM dark titlebar and rounded corners for a native HWND.
pub fn apply_dwm_appearance(hwnd_raw: isize, dark: bool) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    let dark_flag: i32 = if dark { 1 } else { 0 };
    let corner = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_flag as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
    }
}

/// Small icon metrics (used by tests / diagnostics).
#[allow(dead_code)]
pub fn small_icon_size() -> i32 {
    unsafe { GetSystemMetrics(SM_CXSMICON) }
}
