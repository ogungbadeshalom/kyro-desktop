//! Kyro Desktop host library.
//!
//! Exposes a small stable C ABI (see docs/decisions/0001) that Kyro
//! programs link against: `kd_*` free functions, integer handles, UTF-8
//! strings one-way. Platform code lives in platform modules; nothing here
//! is Windows-specific.

/// ABI revision returned by `kd_version`. Bump when the exported surface
/// changes; the Kyro-side extern declarations pin against this.
pub const KD_ABI_VERSION: i64 = 1;

/// Returns the ABI revision. The first function every Kyro app calls to
/// prove the link works end to end.
#[no_mangle]
pub extern "C" fn kd_version() -> i64 {
    KD_ABI_VERSION
}

#[cfg(all(windows, test))]
mod tests;

#[cfg(windows)]
mod window;

#[cfg(windows)]
pub use window::{
    kd_event_int, kd_window_create, kd_window_destroy, kd_window_focus, kd_window_poll,
    kd_window_request_close, kd_window_should_close, kd_window_show, kd_window_size,
};

#[cfg(windows)]
mod draw;

#[cfg(windows)]
pub use draw::{
    kd_draw_clear, kd_draw_line, kd_draw_present, kd_draw_read_pixel, kd_draw_read_pixels,
    kd_draw_rect, kd_draw_text, kd_frame_wait,
    kd_text_width,
};

#[cfg(windows)]
mod os;

#[cfg(windows)]
pub use os::{
    kd_alert, kd_clipboard_has_text, kd_clipboard_read, kd_clipboard_write, kd_file_open,
    kd_file_read, kd_slot_line, kd_slot_line_count, kd_slot_text, kd_system_color,
};

/// Phase 7 profiling hooks: process-level counters the bench harness and
/// soak tests read (working-set memory, live GUI handle counts).
#[cfg(windows)]
pub mod prof;

// Non-Windows: the same ABI surface backed by conservative stubs.
// `cargo check` on CI keeps this in sync with the Windows surface.
#[cfg(not(windows))]
mod stubs;

#[cfg(not(windows))]
pub use stubs::{
    kd_alert, kd_clipboard_has_text, kd_clipboard_read, kd_clipboard_write, kd_draw_clear,
    kd_draw_line, kd_draw_present, kd_draw_read_pixel, kd_draw_read_pixels, kd_draw_rect,
    kd_draw_text, kd_event_int, kd_file_open, kd_file_read, kd_frame_wait, kd_slot_line,
    kd_slot_line_count, kd_slot_text, kd_system_color, kd_text_width, kd_window_create,
    kd_window_destroy, kd_window_focus, kd_window_poll, kd_window_request_close,
    kd_window_should_close, kd_window_show, kd_window_size,
};

#[cfg(not(windows))]
pub mod prof {
    /// 0: the Windows-only counters are absent off-Windows.
    pub fn working_set_kib() -> u64 {
        0
    }

    pub fn gdi_objects() -> u32 {
        0
    }

    pub fn user_objects() -> u32 {
        0
    }
}
