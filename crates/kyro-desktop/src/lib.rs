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

// Non-Windows: the same ABI surface. Linux gets a real X11 backend for
// windowing/drawing (Phase 9) plus conservative stubs for the OS
// integrations not yet ported (dialogs/clipboard); everything else gets
// all-stub. `cargo check` on CI keeps the stub surface in sync with the
// Windows surface.
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "linux")]
pub use x11::{
    kd_draw_clear, kd_draw_line, kd_draw_present, kd_draw_read_pixel, kd_draw_read_pixels,
    kd_draw_rect, kd_draw_text, kd_event_int, kd_frame_wait, kd_text_width,
    kd_window_create, kd_window_destroy, kd_window_focus, kd_window_poll,
    kd_window_request_close, kd_window_should_close, kd_window_show, kd_window_size,
};

// OS integrations not yet ported to X11 (v1): the stubs stand in.
#[cfg(target_os = "linux")]
pub use stubs::{
    kd_alert, kd_clipboard_has_text, kd_clipboard_read, kd_clipboard_write, kd_file_open,
    kd_file_read, kd_slot_line, kd_slot_line_count, kd_slot_text, kd_system_color,
};

#[cfg(not(windows))]
mod stubs;

#[cfg(not(any(windows, target_os = "linux")))]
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

// X11-backend tests: run only on Linux under a display (CI uses
// xvfb-run). Same expectations as the Windows framebuffer tests.
#[cfg(all(target_os = "linux", test))]
mod x11_tests {
    use super::*;

    #[test]
    fn x11_window_clears_and_reads_pixels() {
        unsafe {
            let h = kd_window_create(c"x11t".as_ptr(), 8, 6);
            assert!(h != 0, "window create failed (is DISPLAY set?)");
            kd_window_show(h);
            kd_draw_clear(h, 0x112233);
            kd_draw_rect(h, 1, 1, 3, 2, 0xFF0000);
            // Reading the software framebuffer needs no present round trip.
            assert_eq!(kd_draw_read_pixel(h, 0, 0), 0xFF112233_u32 as i64);
            assert_eq!(kd_draw_read_pixel(h, 1, 1), 0xFFFF0000_u32 as i64);
            assert_eq!(kd_draw_read_pixel(h, 9, 9), -1);
            kd_window_destroy(h);
        }
    }

    #[test]
    fn x11_poll_survives_headless_and_reports_close() {
        unsafe {
            let h = kd_window_create(c"x11p".as_ptr(), 8, 6);
            assert!(h != 0);
            kd_window_show(h);
            // No events under xvfb without input; poll returns TAG_NONE (0).
            let tag = kd_window_poll(h);
            assert_eq!(tag, 0);
            kd_window_request_close(h);
            let tag = kd_window_poll(h);
            assert_eq!(tag, 1);
            kd_window_destroy(h);
        }
    }

    #[test]
    fn x11_text_rasterizes_into_the_framebuffer() {
        unsafe {
            let h = kd_window_create(c"x11t".as_ptr(), 40, 16);
            assert!(h != 0);
            kd_draw_clear(h, 0);
            // The embedded font: 'l' is a 2-wide stem on the left of a
            // 10-wide cell; the text starts at (2, 1).
            kd_draw_text(h, 2, 1, c"l".as_ptr());
            // 'l' glyph (0x6C): column bytes [0x04,0x04,0x04,0x04,0x06]
            // scaled 2x — pixel (2, 1) is lit (top row, bit 0 of col 0).
            assert_eq!(kd_draw_read_pixel(h, 2, 1), 0xFFFFFFFF_u32 as i64);
            // The stem extends down: (2, 13) still lit (bit 6), (3, 1) is not.
            assert_eq!(kd_draw_read_pixel(h, 2, 13), 0xFFFFFFFF_u32 as i64);
            assert_eq!(kd_draw_read_pixel(h, 3, 1), 0);
            // Fixed metrics: 5x7 at 2x = 10px wide cell + 2px gap.
            assert_eq!(kd_text_width(h, c"l".as_ptr()), 10);
            assert_eq!(kd_text_width(h, c"ab".as_ptr()), 22);
            // Unclipped: text past the right edge writes nothing.
            kd_draw_text(h, 39, 1, c"l".as_ptr());
            assert_eq!(kd_draw_read_pixel(h, 39, 1), 0xFFFFFFFF_u32 as i64);
            kd_window_destroy(h);
        }
    }
}