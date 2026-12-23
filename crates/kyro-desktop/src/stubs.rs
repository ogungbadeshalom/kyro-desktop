//! Non-Windows stub backend (Phase 9, cross-platform scaffolding).
//!
//! Exports the SAME `kd_*` ABI surface as the Windows modules so the
//! crate compiles and links on Linux/macOS. Behavior is conservative:
//! window creation reports a dead handle, drawing is a no-op, OS
//! integrations return their "absent" value. Real rendering on
//! non-Windows backends is future work (X11/Wayland/macOS).
//!
//! `cargo check` on CI (ubuntu) fails if the Windows surface grows and
//! this file does not — the `pub use` list in lib.rs is shared.

/// Dead handle: every window/draw/os call checks against this.
const DEAD: i64 = 0;

// ---- window.rs surface ----

#[no_mangle]
pub unsafe extern "C" fn kd_window_create(
    _title: *const core::ffi::c_char,
    _width: i64,
    _height: i64,
) -> i64 {
    DEAD
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_show(_handle: i64) {}

#[no_mangle]
pub unsafe extern "C" fn kd_window_should_close(_handle: i64) -> bool {
    true
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_request_close(_handle: i64) {}

#[no_mangle]
pub unsafe extern "C" fn kd_window_poll(_handle: i64) -> i64 {
    0
}

#[no_mangle]
pub unsafe extern "C" fn kd_event_int(_handle: i64, _field: i64) -> i64 {
    0
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_focus(_handle: i64) -> bool {
    false
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_size(_handle: i64, _field: i64) -> i64 {
    0
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_destroy(_handle: i64) {}

// ---- draw.rs surface ----

#[no_mangle]
pub unsafe extern "C" fn kd_draw_clear(_handle: i64, _color: i64) {}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_read_pixels(
    _handle: i64,
    _buffer: *mut u32,
    _cap: i64,
) -> i64 {
    -1
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_read_pixel(_handle: i64, _x: i64, _y: i64) -> i64 {
    -1
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_rect(
    _handle: i64,
    _x: i64,
    _y: i64,
    _width: i64,
    _height: i64,
    _color: i64,
) {
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_line(
    _handle: i64,
    _x0: i64,
    _y0: i64,
    _x1: i64,
    _y1: i64,
    _color: i64,
) {
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_text(
    _handle: i64,
    _x: i64,
    _y: i64,
    _text: *const core::ffi::c_char,
) {
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_present(_handle: i64) {}

#[no_mangle]
pub unsafe extern "C" fn kd_frame_wait(ms: i64) {
    // Pacing works anywhere: it is just a sleep.
    if ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(ms as u64));
    }
}

#[no_mangle]
pub unsafe extern "C" fn kd_text_width(
    _handle: i64,
    _text: *const core::ffi::c_char,
) -> i64 {
    0
}

// ---- os.rs surface ----

#[no_mangle]
pub unsafe extern "C" fn kd_slot_text(_handle: i64) -> *const core::ffi::c_char {
    core::ptr::null()
}

#[no_mangle]
pub unsafe extern "C" fn kd_file_open(_handle: i64) -> bool {
    false
}

#[no_mangle]
pub unsafe extern "C" fn kd_file_read(
    _handle: i64,
    _path: *const core::ffi::c_char,
) -> bool {
    false
}

#[no_mangle]
pub unsafe extern "C" fn kd_slot_line(_handle: i64, _index: i64) -> bool {
    false
}

#[no_mangle]
pub unsafe extern "C" fn kd_slot_line_count(_handle: i64) -> i64 {
    0
}

#[no_mangle]
pub unsafe extern "C" fn kd_clipboard_has_text() -> bool {
    false
}

#[no_mangle]
pub unsafe extern "C" fn kd_clipboard_read(_handle: i64) -> bool {
    false
}

#[no_mangle]
pub unsafe extern "C" fn kd_clipboard_write(_text: *const core::ffi::c_char) -> bool {
    false
}

#[no_mangle]
pub unsafe extern "C" fn kd_alert(
    _title: *const core::ffi::c_char,
    _body: *const core::ffi::c_char,
) {
}

#[no_mangle]
pub unsafe extern "C" fn kd_system_color(_index: i64) -> i64 {
    0
}
