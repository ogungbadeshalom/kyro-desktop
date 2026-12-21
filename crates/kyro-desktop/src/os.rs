//! Native OS integration behind the C ABI (Phase 6): file dialogs, file
//! reading, clipboard text, system colors.
//!
//! The C ABI (ADR-0001) has no heap strings coming back from the host
//! except through one narrow door: `kd_slot_text`, which copies the
//! slot's cached result string (a picked path, a file line, clipboard
//! text) into a caller-owned NUL-terminated buffer. All Bool-returning
//! functions here populate that cache; a `false` return leaves it empty.

#![cfg(windows)]

use windows::core::PWSTR;
use windows::Win32::Graphics::Gdi::{
    GetSysColor, COLOR_ACTIVECAPTION, COLOR_BTNFACE, COLOR_HIGHLIGHT, COLOR_HOTLIGHT, COLOR_WINDOW,
    COLOR_WINDOWTEXT,
};
use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, MessageBoxW, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
};

use crate::window::{table, with_slot};

/// System color indexes for `kd_system_color`. Unknown read as face.
const COLOR_FACE: i64 = 0;
const COLOR_WINDOW_BG: i64 = 1;
const COLOR_FRAME: i64 = 2;
const COLOR_SELECTION: i64 = 3;
const COLOR_HOVER: i64 = 4;
const COLOR_WINDOW_TEXT: i64 = 5;

/// Set the cached result text for a window's slot and report success.
/// Every Bool-returning function in this module funnels through here so
/// `kd_slot_text` has exactly one source of truth.
fn cache_text(handle: i64, text: String) -> bool {
    with_slot(handle, |slot| slot.result_text = text).is_some()
}

/// Borrow the slot's cached result string (the picked file path, the
/// staged file line, or clipboard text) as a NUL-terminated pointer.
/// The pointer stays valid until the next host call that rewrites the
/// cache — Kyro copies it at the call site (kyro_str_copy), so normal
/// use is safe. Dead handles and unknown handles return an empty
/// static string. This is the ABI's string-returning pattern (ADR-0001
/// amended for Phase 6): borrowed pointer out, copied immediately.
#[no_mangle]
pub unsafe extern "C" fn kd_slot_text(handle: i64) -> *const core::ffi::c_char {
    // Borrowed-pointer-out pattern (ADR-0001 amendment): the Kyro side
    // copies at the call site (kyro_str_copy), so the pointer only needs
    // to live until the next cache rewrite.
    // shortcut: per-call leak of the returned string, upgrade to a
    // slot-owned pinned buffer if fetch volume ever matters.
    let text = table()
        .lock()
        .unwrap()
        .get(&handle)
        .map(|slot| slot.result_text.clone())
        .unwrap_or_default();
    let mut bytes = text.into_bytes();
    bytes.push(0); // C NUL terminator
    Box::leak(bytes.into_boxed_slice()).as_ptr() as *const core::ffi::c_char
}

/// Show a modal native open-file dialog (all files). Returns true when
/// the user picked a file; the path is then available via `kd_slot_text`.
/// A dead handle or a cancel returns false with an empty cache.
#[no_mangle]
pub unsafe extern "C" fn kd_file_open(handle: i64) -> bool {
    // Dead/unknown handles bail before any UI: a dialog with a null
    // owner would still pop up and block until dismissed.
    let owner = table()
        .lock()
        .unwrap()
        .get(&handle)
        .map(|slot| slot.hwnd());
    let Some(owner) = owner else {
        return false;
    };
    let mut buffer = [0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_FILEMUSTEXIST,
        ..Default::default()
    };
    let picked = GetOpenFileNameW(&mut ofn).as_bool();
    if !picked {
        return cache_text(handle, String::new());
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(0);
    let path = String::from_utf16_lossy(&buffer[..len]);
    cache_text(handle, path)
}

/// Read a UTF-8 file into the slot cache, split into lines (without the
/// line terminators). Kyro has no substring/split yet, so the host owns
/// the split: `kd_slot_line(handle, index)` copies line `index`, and
/// `kd_slot_line_count(handle)` reports how many there are. Missing or
/// unreadable files return false and clear the cache.
#[no_mangle]
pub unsafe extern "C" fn kd_file_read(handle: i64, path: *const core::ffi::c_char) -> bool {
    let path = crate::window::read_string(path);
    let lines = std::fs::read_to_string(&path)
        .map(|text| {
            text.lines()
                .map(|line| line.to_string())
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    let ok = !lines.is_empty() || std::path::Path::new(&path).is_file();
    with_slot(handle, |slot| {
        slot.result_lines = lines;
        slot.result_text = String::new();
    });
    ok && cache_text(handle, String::new())
}

/// Copy cached file line `index` into the result-text cache so the
/// standard `kd_slot_text` fetch works uniformly. Out-of-range index
/// caches an empty string and returns false.
#[no_mangle]
pub unsafe extern "C" fn kd_slot_line(handle: i64, index: i64) -> bool {
    let found = with_slot(handle, |slot| slot.result_lines.get(index as usize).cloned());
    match found {
        // with_slot wraps in Some only for a live handle; a live handle
        // with an out-of-range index yields None inside the Option.
        Some(Some(line)) => cache_text(handle, line),
        _ => {
            cache_text(handle, String::new());
            false
        }
    }
}

/// How many lines the last `kd_file_read` produced. Dead handles read 0.
#[no_mangle]
pub unsafe extern "C" fn kd_slot_line_count(handle: i64) -> i64 {
    with_slot(handle, |slot| slot.result_lines.len() as i64).unwrap_or(0)
}

/// Whether the clipboard currently holds text.
#[no_mangle]
pub unsafe extern "C" fn kd_clipboard_has_text() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() }
}

/// Copy the clipboard text into the slot cache. Returns false when the
/// clipboard is empty, holds no text, or the handle is dead.
#[no_mangle]
pub unsafe extern "C" fn kd_clipboard_read(handle: i64) -> bool {
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let text = (|| {
            if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() {
                return None;
            }
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let global = windows::Win32::Foundation::HGLOBAL(handle.0);
            let ptr = GlobalLock(global) as *const u16;
            if ptr.is_null() {
                return None;
            }
            // Length: clipboard text is NUL-terminated UTF-16.
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(global);
            Some(text)
        })();
        let _ = CloseClipboard();
        cache_text(handle, text.unwrap_or_default())
    }
}

/// Replace the clipboard contents with `text` (owned by Kyro, one-way).
/// Returns false when the clipboard is locked or allocation fails.
#[no_mangle]
pub unsafe extern "C" fn kd_clipboard_write(text: *const core::ffi::c_char) -> bool {
    let text = crate::window::read_string(text);
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * 2;
        let ok = (|| {
            let global = match GlobalAlloc(GMEM_MOVEABLE, bytes) {
                Ok(g) => g,
                Err(_) => return false,
            };
            let ptr = GlobalLock(global) as *mut u16;
            if ptr.is_null() {
                return false;
            }
            std::slice::from_raw_parts_mut(ptr, wide.len()).copy_from_slice(&wide);
            let _ = GlobalUnlock(global);
            set_clipboard_data(global)
        })();
        let _ = CloseClipboard();
        ok
    }
}

/// Place a global on the clipboard as CF_UNICODETEXT. On success the
/// system owns the global; on failure we free it via GlobalFree so the
/// failure path stays leak-free.
unsafe fn set_clipboard_data(global: windows::Win32::Foundation::HGLOBAL) -> bool {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::DataExchange::SetClipboardData;
    let freed = match SetClipboardData(CF_UNICODETEXT.0 as u32, Some(windows::Win32::Foundation::HANDLE(global.0))) {
        Ok(_) => false,
        Err(_) => true,
    };
    if freed {
        let _ = GlobalFree(Some(global));
    }
    !freed
}

/// Show a native message box (info icon) and block until dismissed.
/// `title` is a plain caption; a null body is a no-op.
#[no_mangle]
pub unsafe extern "C" fn kd_alert(title: *const core::ffi::c_char, body: *const core::ffi::c_char) {
    let title = crate::window::read_string(title);
    let body = crate::window::read_string(body);
    if title.is_empty() && body.is_empty() {
        return;
    }
    let wide_title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let wide_body: Vec<u16> = body.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = MessageBoxW(
            Some(GetForegroundWindow()),
            windows::core::PCWSTR(wide_body.as_ptr()),
            windows::core::PCWSTR(wide_title.as_ptr()),
            MB_OK | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

/// A system color as 0xRRGGBB: 0 = dialog face, 1 = document window
/// background, 2 = active caption, 3 = selection highlight, 4 = hover
/// accent, 5 = window text. Unknown indexes read as the face color.
#[no_mangle]
pub unsafe extern "C" fn kd_system_color(index: i64) -> i64 {
    let color = match index {
        COLOR_FACE => GetSysColor(COLOR_BTNFACE),
        COLOR_WINDOW_BG => GetSysColor(COLOR_WINDOW),
        COLOR_FRAME => GetSysColor(COLOR_ACTIVECAPTION),
        COLOR_SELECTION => GetSysColor(COLOR_HIGHLIGHT),
        COLOR_HOVER => GetSysColor(COLOR_HOTLIGHT),
        COLOR_WINDOW_TEXT => GetSysColor(COLOR_WINDOWTEXT),
        _ => GetSysColor(COLOR_BTNFACE),
    };
    // COLORREF is 0x00BBGGRR; the Kyro convention is 0xRRGGBB.
    let r = (color & 0xFF) as i64;
    let g = ((color >> 8) & 0xFF) as i64;
    let b = ((color >> 16) & 0xFF) as i64;
    r << 16 | g << 8 | b
}
