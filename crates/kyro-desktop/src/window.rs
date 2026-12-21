//! Window management behind the C ABI.
//!
//! Each `kd_window_*` function maps an integer handle to a Win32 `HWND`
//! through a process-global handle table. Handles are never reused
//! (ADR-0001): after `kd_window_destroy` the entry is gone and every
//! later call with that handle is a safe no-op. The Win32 message loop
//! runs inside `kd_window_poll` (host-owned pump; the Kyro app drives it
//! in a `while` loop — polling, not callbacks).

#![cfg(windows)]

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, IsWindow,
    PeekMessageW, PostQuitMessage, RegisterClassW, ShowWindow, TranslateMessage,
    CW_USEDEFAULT, MSG, PM_REMOVE, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CHAR, WM_CLOSE,
    WM_DESTROY, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS, WM_SIZE, WNDCLASSW,
};

/// Event tags returned by `kd_window_poll`; queried with `kd_event_int`.
pub const TAG_NONE: i64 = 0;
pub const TAG_CLOSE: i64 = 1;
pub const TAG_MOUSE_MOVE: i64 = 2;
pub const TAG_MOUSE_DOWN: i64 = 3;
pub const TAG_MOUSE_UP: i64 = 4;
pub const TAG_KEY_CHAR: i64 = 5;

/// Host-side record for one live window. `framebuffer` holds one BGRA u32
/// per pixel (draw.rs); `pending_text` is rasterized at paint time; the
/// event fields hold the most recent queued event until the app polls it.
pub(crate) struct WindowSlot {
    hwnd: isize,
    should_close: bool,
    event_tag: i64,
    event_x: i64,
    event_y: i64,
    event_char: i64,
    focused: bool,
    /// Typed characters waiting to be polled. Chars queue (keystrokes
    /// must not be dropped); mouse events coalesce into the single slot
    /// above (only the latest position matters).
    pending_chars: std::collections::VecDeque<i64>,
    /// Cached host-produced strings (Phase 6): the picked file path, the
    /// clipboard text, or the current file line — fetched via
    /// `kd_slot_text`; `result_lines` holds a kd_file_read split.
    pub(crate) result_text: String,
    pub(crate) result_lines: Vec<String>,
    pub(crate) width: i64,    pub(crate) height: i64,
    pub(crate) framebuffer: Vec<u32>,
}

/// Handle table: Kyro-visible i64 (always nonzero) -> window record.
/// Entries are removed on destroy and never reused.
static WINDOWS: OnceLock<Mutex<HashMap<i64, WindowSlot>>> = OnceLock::new();
/// Next handle value; monotonically increasing, so handles never repeat.
static NEXT_HANDLE: Mutex<i64> = Mutex::new(1);

pub(crate) fn table() -> &'static Mutex<HashMap<i64, WindowSlot>> {
    WINDOWS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_handle() -> i64 {
    let mut next = NEXT_HANDLE.lock().unwrap();
    let handle = *next;
    *next += 1;
    handle
}

/// Wide (UTF-16) string for Win32 APIs, null-terminated.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // The user clicked the X button or the taskbar close: mark the
        // window closed and keep pumping until the app sees the flag.
        WM_CLOSE => {
            mark_closed(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_PAINT => {
            crate::draw::paint(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            // Keep the slot's size and framebuffer in sync with the real
            // client rect so draw calls and blits cover the window.
            resize_slot(hwnd, lparam.0);
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP => {
            queue_mouse(hwnd, message, lparam.0);
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_CHAR => {
            queue_char(hwnd, wparam.0);
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let focused = message == WM_SETFOCUS;
            set_focus(hwnd, focused);
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

/// Record the latest mouse event for the owning window (polling model:
/// the app reads it out at the next `kd_window_poll`).
fn queue_mouse(target: HWND, message: u32, lparam: isize) {
    let x = (lparam & 0xFFFF) as i16 as i64;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as i64;
    let mut windows = table().lock().unwrap();
    for slot in windows.values_mut() {
        if slot.hwnd() == target {
            slot.event_tag = match message {
                WM_MOUSEMOVE => TAG_MOUSE_MOVE,
                WM_LBUTTONDOWN | WM_RBUTTONDOWN => TAG_MOUSE_DOWN,
                _ => TAG_MOUSE_UP,
            };
            slot.event_x = x;
            slot.event_y = y;
            return;
        }
    }
}

/// Record the latest keyboard character for the owning window (polling
/// model: the app reads them out at the next `kd_window_poll`). Chars
/// queue so fast typing never drops a keystroke; mouse fields are left
/// alone — a key event has no position.
fn queue_char(target: HWND, code: usize) {
    let mut windows = table().lock().unwrap();
    for slot in windows.values_mut() {
        if slot.hwnd() == target {
            slot.pending_chars.push_back(code as i64);
            return;
        }
    }
}

/// Track keyboard focus from WM_SETFOCUS/WM_KILLFOCUS.
fn set_focus(target: HWND, focused: bool) {
    let mut windows = table().lock().unwrap();
    for slot in windows.values_mut() {
        if slot.hwnd() == target {
            slot.focused = focused;
            return;
        }
    }
}

/// Find the handle whose HWND matches; called from the wnd proc.
fn mark_closed(target: HWND) {
    let mut windows = table().lock().unwrap();
    for slot in windows.values_mut() {
        if slot.hwnd() == target {
            slot.should_close = true;
            return;
        }
    }
}

/// Apply a new client size from WM_SIZE's lparam (height<<16 | width):
/// grow/shrink the framebuffer, filling new space with opaque black.
fn resize_slot(target: HWND, lparam: isize) {
    let w = (lparam & 0xFFFF) as i16 as i64;
    let h = ((lparam >> 16) & 0xFFFF) as i16 as i64;
    if w <= 0 || h <= 0 {
        return; // minimize sends 0x0; keep the last real size
    }
    for slot in table().lock().unwrap().values_mut() {
        if slot.hwnd() == target {
            slot.width = w;
            slot.height = h;
            slot.framebuffer = vec![0xFF00_0000; (w * h) as usize];
            return;
        }
    }
}

/// Register the window class and opt into per-monitor DPI awareness —
/// both once per process. Physical pixels all the way (v1 decision);
/// scaling helpers and a dpi-change event are on the M3+ backlog.
fn class_and_dpi() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| unsafe {
        // Per-monitor v2 DPI awareness: the window is scaled by the OS
        // bitmaps-on-mismatch instead of blurry text after a move.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let module = GetModuleHandleW(None).expect("GetModuleHandleW");
        let class = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: module.into(),
            lpszClassName: w!("kyro_desktop_window"),
            ..Default::default()
        };
        let atom = RegisterClassW(&class);
        assert!(atom != 0, "RegisterClassW failed");
    });
}

/// Read a one-way UTF-8 C string coming in from Kyro. The pointer is
/// borrowed for this call only (strings never cross back out).
pub(crate) unsafe fn read_string(pointer: *const core::ffi::c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    let len = core::ffi::CStr::from_ptr(pointer).to_bytes().len();
    let bytes = std::slice::from_raw_parts(pointer as *const u8, len);
    String::from_utf8_lossy(bytes).into_owned()
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_create(
    title: *const core::ffi::c_char,
    width: i64,
    height: i64,
) -> i64 {
    class_and_dpi();

    let title = wide(&read_string(title));
    let module = GetModuleHandleW(None).expect("GetModuleHandleW");
    // An overlapped, resizable window shown immediately. Position is the
    // system default; size is physical pixels (DPI-aware v2).
    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(w!("kyro_desktop_window").as_ptr()),
        PCWSTR(title.as_ptr()),
        WINDOW_STYLE(WS_OVERLAPPEDWINDOW),
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        width as i32,
        height as i32,
        None,
        None,
        Some(module.into()),
        None,
    )
    .expect("CreateWindowExW failed");

    let handle = next_handle();
    let width = width.max(1);
    let height = height.max(1);
    table().lock().unwrap().insert(
        handle,
        WindowSlot {
            hwnd: hwnd.0 as isize,
            should_close: false,
            width,
            height,
            framebuffer: vec![0xFF00_0000; (width * height) as usize],
            event_tag: TAG_NONE,
            event_x: 0,
            event_y: 0,
            event_char: 0,
            focused: false,
            pending_chars: std::collections::VecDeque::new(),
            result_text: String::new(),
            result_lines: Vec::new(),
        },
    );
    handle
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_show(handle: i64) {
    // ShowWindow dispatches WM_SIZE/WM_PAINT inline, and their handlers
    // lock the table — so the lock must be released before showing.
    let hwnd = table().lock().unwrap().get(&handle).map(|s| s.hwnd());
    if let Some(hwnd) = hwnd {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_should_close(handle: i64) -> bool {
    with_slot(handle, |slot| slot.should_close).unwrap_or(false)
}

/// Test/ABI hook that produces the app-visible behavior of the user
/// clicking the window's close button. Real WM_CLOSE input reaches
/// `wnd_proc` and sets the same flag.
#[no_mangle]
pub unsafe extern "C" fn kd_window_request_close(handle: i64) {
    with_slot(handle, |slot| slot.should_close = true);
}

/// Pump the Win32 message queue and return the next event tag for the
/// app to query: 0 = no event, 1 = close, 2 = mouse move, 3 = mouse
/// down, 4 = mouse up, 5 = key char. The queued event is kept until the app queries it
/// with `kd_event_int`. The Kyro app owns the loop; this only dispatches
/// what Windows queued between calls (polling model, ADR-0001).
#[no_mangle]
pub unsafe extern "C" fn kd_window_poll(handle: i64) -> i64 {
    pump_messages();
    with_slot(handle, |slot| {
        // A queued input event drains before the close flag so input is
        // never lost to a close that arrives the same frame. Chars come
        // first, then the single mouse slot.
        if let Some(code) = slot.pending_chars.pop_front() {
            slot.event_char = code;
            return TAG_KEY_CHAR;
        }
        let tag = core::mem::take(&mut slot.event_tag);
        if tag != TAG_NONE {
            tag
        } else if slot.should_close {
            TAG_CLOSE
        } else {
            TAG_NONE
        }
    })
    .unwrap_or(TAG_NONE)
}

/// Read a field of the most recent event: 0 = x, 1 = y, 2 = key char
/// code. Dead handles and unknown fields read as 0.
#[no_mangle]
pub unsafe extern "C" fn kd_event_int(handle: i64, field: i64) -> i64 {
    with_slot(handle, |slot| match field {
        0 => slot.event_x,
        1 => slot.event_y,
        2 => slot.event_char,
        _ => 0,
    })
    .unwrap_or(0)
}

/// Whether the window currently has keyboard focus (from
/// WM_SETFOCUS/WM_KILLFOCUS). Dead handles read as false.
#[no_mangle]
pub unsafe extern "C" fn kd_window_focus(handle: i64) -> bool {
    with_slot(handle, |slot| slot.focused).unwrap_or(false)
}

/// Read the window's current size: 0 = width, 1 = height (physical
/// pixels). Dead handles and unknown fields read as 0.
#[no_mangle]
pub unsafe extern "C" fn kd_window_size(handle: i64, field: i64) -> i64 {
    with_slot(handle, |slot| match field {
        0 => slot.width,
        1 => slot.height,
        _ => 0,
    })
    .unwrap_or(0)
}

/// Dispatch everything Windows queued between calls.
pub(crate) fn pump_messages() {
    let mut message = MSG::default();
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_destroy(handle: i64) {
    if let Some(slot) = table().lock().unwrap().remove(&handle) {
        // Guard with IsWindow so a WM_DESTROY that arrived behind our
        // back makes this a safe no-op.
        let hwnd = slot.hwnd();
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
    }
}

/// Run the closure against the slot if the handle is live.
pub(crate) fn with_slot<R>(handle: i64, action: impl FnOnce(&mut WindowSlot) -> R) -> Option<R> {
    let mut windows = table().lock().unwrap();
    windows.get_mut(&handle).map(action)
}

impl WindowSlot {
    pub(crate) fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut core::ffi::c_void)
    }
}

/// Test hook: raw HWND for a handle (0 if dead), for sending synthetic
/// messages in tests.
#[cfg(test)]
pub fn hwnd_of(handle: i64) -> isize {
    with_slot(handle, |slot| slot.hwnd).unwrap_or(0)
}
