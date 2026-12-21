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
    CW_USEDEFAULT, MSG, PM_REMOVE, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE,
    WM_DESTROY, WNDCLASSW,
};

/// Host-side record for one live window. GDI surface state joins this in
/// Phase 2 (framebuffer, draw calls); Phase 1 only needs the HWND and the
/// close flag. HWND is a raw pointer, so the table is the single
/// authority for it (wrapped, never aliased across threads by Kyro — the
/// ABI is called from one thread per process, the app's main thread).
struct WindowSlot {
    hwnd: isize,
    should_close: bool,
}

/// Handle table: Kyro-visible i64 (always nonzero) -> window record.
/// Entries are removed on destroy and never reused.
static WINDOWS: OnceLock<Mutex<HashMap<i64, WindowSlot>>> = OnceLock::new();
/// Next handle value; monotonically increasing, so handles never repeat.
static NEXT_HANDLE: Mutex<i64> = Mutex::new(1);

fn table() -> &'static Mutex<HashMap<i64, WindowSlot>> {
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
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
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
unsafe fn read_string(pointer: *const core::ffi::c_char) -> String {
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
    table().lock().unwrap().insert(
        handle,
        WindowSlot {
            hwnd: hwnd.0 as isize,
            should_close: false,
        },
    );
    handle
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_show(handle: i64) {
    with_slot(handle, |slot| {
        let _ = ShowWindow(slot.hwnd(), SW_SHOW);
    });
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
/// app to query: 0 = no event this frame, 1 = close. The Kyro app owns
/// the loop; this only dispatches what Windows queued between calls
/// (polling model, ADR-0001).
#[no_mangle]
pub unsafe extern "C" fn kd_window_poll(handle: i64) -> i64 {
    // Dispatch every queued message first so WM_CLOSE is observed.
    let mut message = MSG::default();
    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }

    with_slot(handle, |slot| if slot.should_close { 1 } else { 0 }).unwrap_or(0)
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
fn with_slot<R>(handle: i64, action: impl FnOnce(&mut WindowSlot) -> R) -> Option<R> {
    let mut windows = table().lock().unwrap();
    windows.get_mut(&handle).map(action)
}

impl WindowSlot {
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut core::ffi::c_void)
    }
}
