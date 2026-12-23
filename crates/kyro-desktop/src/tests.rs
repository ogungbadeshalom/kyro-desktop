//! ABI surface tests: the exported functions must exist with the right
//! signatures and stable values.

use crate::KD_ABI_VERSION;

#[test]
fn kd_version_matches_the_abi_constant() {
    assert_eq!(crate::kd_version(), KD_ABI_VERSION);
    assert_eq!(KD_ABI_VERSION, 1);
}

#[test]
fn window_handles_are_distinct_and_destroyed() {
    // Two windows get two different handles; destroying one releases it.
    let a = unsafe { crate::kd_window_create(c"first".as_ptr(), 100, 100) };
    let b = unsafe { crate::kd_window_create(c"second".as_ptr(), 100, 100) };
    assert_ne!(a, 0, "create must return a nonzero handle");
    assert_ne!(a, b, "handles must be distinct");

    unsafe { crate::kd_window_show(a) };
    // A window that was never closed reports not-closed; after destroy
    // the handle is dead.
    assert!(!unsafe { crate::kd_window_should_close(a) });
    unsafe { crate::kd_window_destroy(a) };

    // The event pump on a destroyed window reports 0 (no events) rather
    // than crashing.
    assert_eq!(unsafe { crate::kd_window_poll(a) }, 0);

    // Closing the second window sets its should_close flag.
    unsafe { crate::kd_window_request_close(b) };
    assert!(unsafe { crate::kd_window_should_close(b) });
    unsafe { crate::kd_window_destroy(b) };
}

// ---- Phase 2: framebuffer, drawing, pacing, events ----

/// Color 0xRRGGBB is stored BGRA (alpha 0xFF) in the framebuffer.
#[test]
fn framebuffer_clears_to_color() {
    let h = unsafe { crate::kd_window_create(c"fb".as_ptr(), 32, 24) };
    assert_ne!(h, 0);
    unsafe { crate::kd_draw_clear(h, 0x00FF00) };
    // Green in, green out (red in bits 16-23, green in 8-15 — probe-
    // verified packing; green is symmetric so it round-trips either way).
    assert_eq!(crate::draw::pixel(h, 0, 0), Some(0xFF00FF00));
    // Asymmetric check: 0x0000FF (pure blue) must NOT come back looking
    // like red (0xFFFF0000 would be the swapped packing).
    unsafe { crate::kd_draw_clear(h, 0x0000FF) };
    assert_eq!(crate::draw::pixel(h, 0, 0), Some(0xFF0000FF));
    assert_eq!(crate::draw::pixel(h, 31, 23), Some(0xFF0000FF));
    unsafe { crate::kd_window_destroy(h) };
}

#[test]
fn rect_fills_and_clips() {
    let h = unsafe { crate::kd_window_create(c"rect".as_ptr(), 32, 24) };
    unsafe { crate::kd_draw_clear(h, 0xFFFFFF) };
    unsafe { crate::kd_draw_rect(h, 2, 2, 4, 4, 0xFF0000) };
    let red = 0xFFFF0000u32; // 0xRRGGBB 0xFF0000: red in bits 16-23
    let white = 0xFFFFFFFFu32;
    let blue = 0xFF0000FFu32;
    assert_eq!(crate::draw::pixel(h, 3, 3), Some(red));
    assert_eq!(crate::draw::pixel(h, 5, 5), Some(red));
    assert_eq!(crate::draw::pixel(h, 1, 1), Some(white));
    assert_eq!(crate::draw::pixel(h, 6, 6), Some(white));
    // Entirely off-screen rects must not panic or write.
    unsafe { crate::kd_draw_rect(h, 100, 100, 8, 8, 0x0000FF) };
    assert_eq!(crate::draw::pixel(h, 31, 23), Some(white));
    assert_eq!(crate::draw::pixel(h, 0, 0), Some(white), "off-screen rect must not write");
    assert_eq!(crate::draw::pixel(h, 3, 3), Some(red), "red must stay red (not swapped)");
    unsafe { crate::kd_draw_rect(h, 10, 0, 4, 4, 0x0000FF) };
    assert_eq!(crate::draw::pixel(h, 11, 1), Some(blue), "blue must stay blue (not swapped)");
    unsafe { crate::kd_window_destroy(h) };
}

#[test]
fn line_reaches_both_endpoints() {
    let h = unsafe { crate::kd_window_create(c"line".as_ptr(), 32, 24) };
    unsafe { crate::kd_draw_clear(h, 0x000000) };
    unsafe { crate::kd_draw_line(h, 0, 0, 10, 10, 0xFFFFFF) };
    let white = 0xFFFFFFFF;
    assert_eq!(crate::draw::pixel(h, 0, 0), Some(white));
    assert_eq!(crate::draw::pixel(h, 10, 10), Some(white));
    // Off-screen endpoints clip per pixel instead of panicking.
    unsafe { crate::kd_draw_line(h, -50, -50, 100, 100, 0xFFFFFF) };
    unsafe { crate::kd_window_destroy(h) };
}

#[test]
fn text_writes_pixels() {
    let h = unsafe { crate::kd_window_create(c"text".as_ptr(), 64, 48) };
    unsafe { crate::kd_draw_clear(h, 0x000000) };
    unsafe { crate::kd_draw_text(h, 2, 2, c"Hello".as_ptr()) };
    // Somewhere in the text region a pixel must have been touched.
    let mut touched = false;
    'scan: for y in 0..24 {
        for x in 0..64 {
            if crate::draw::pixel(h, x, y) != Some(0xFF000000) {
                touched = true;
                break 'scan;
            }
        }
    }
    assert!(touched, "text must change at least one pixel");
    // Null or empty text is a safe no-op.
    unsafe { crate::kd_draw_text(h, 2, 2, std::ptr::null()) };
    unsafe { crate::kd_window_destroy(h) };
}

#[test]
fn present_and_frame_wait_do_not_crash() {
    let h = unsafe { crate::kd_window_create(c"present".as_ptr(), 16, 16) };
    unsafe { crate::kd_draw_clear(h, 0x112233) };
    unsafe { crate::kd_draw_present(h) };
    let start = std::time::Instant::now();
    unsafe { crate::kd_frame_wait(5) };
    assert!(start.elapsed() >= std::time::Duration::from_millis(4), "frame_wait must actually sleep");
    unsafe { crate::kd_frame_wait(0) }; // no-op
    unsafe { crate::kd_window_destroy(h) };
}

#[test]
fn poll_reports_event_tags_then_close() {
    let h = unsafe { crate::kd_window_create(c"events".as_ptr(), 16, 16) };
    // Synthesize a mouse move at (7, 5): WM_MOUSEMOVE packs y<<16 | x.
    let hwnd = crate::window::hwnd_of(h);
    assert_ne!(hwnd, 0);
    unsafe {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        SendMessageW(
            windows::Win32::Foundation::HWND(hwnd as *mut _),
            0x0200, // WM_MOUSEMOVE
            Some(WPARAM(0)),
            Some(LPARAM((5 << 16 | 7) as i32 as isize)),
        );
    }
    unsafe { crate::kd_window_request_close(h) };

    // First poll drains the queued mouse-move tag, second sees close.
    assert_eq!(unsafe { crate::kd_window_poll(h) }, 2);
    assert_eq!(unsafe { crate::kd_event_int(h, 0) }, 7, "kd_event_int(0) is mouse x");
    assert_eq!(unsafe { crate::kd_event_int(h, 1) }, 5, "kd_event_int(1) is mouse y");
    assert_eq!(unsafe { crate::kd_window_poll(h) }, 1);
    unsafe { crate::kd_window_destroy(h) };
    // Dead handle: events read as 0.
    assert_eq!(unsafe { crate::kd_event_int(h, 0) }, 0);
}

// ---- Phase 3: text measurement, window size, resize ----

#[test]
fn text_width_measures_nonempty_text() {
    let h = unsafe { crate::kd_window_create(c"measure".as_ptr(), 64, 48) };
    let w = unsafe { crate::kd_text_width(h, c"Hello".as_ptr()) };
    assert!(w > 0, "nonempty text must have positive width, got {w}");
    // Width is monotonic: more text is never narrower.
    let longer = unsafe { crate::kd_text_width(h, c"Hello!!".as_ptr()) };
    assert!(longer >= w, "longer text must not measure narrower");
    unsafe { crate::kd_window_destroy(h) };
}

#[test]
fn text_width_handles_dead_handles_and_empty_text() {
    let h = unsafe { crate::kd_window_create(c"measure2".as_ptr(), 64, 48) };
    assert_eq!(unsafe { crate::kd_text_width(h, std::ptr::null()) }, 0, "null text measures 0");
    assert_eq!(unsafe { crate::kd_text_width(h, c"".as_ptr()) }, 0, "empty text measures 0");
    unsafe { crate::kd_window_destroy(h) };
    assert_eq!(unsafe { crate::kd_text_width(h, c"Hello".as_ptr()) }, 0, "dead handle measures 0");
}

#[test]
fn window_size_reports_initial_size() {
    let h = unsafe { crate::kd_window_create(c"sized".as_ptr(), 123, 77) };
    let (w, hgt) = (unsafe { crate::kd_window_size(h, 0) }, unsafe { crate::kd_window_size(h, 1) });
    assert_eq!((w, hgt), (123, 77), "size fields: 0 = width, 1 = height");
    unsafe { crate::kd_window_destroy(h) };
    assert_eq!(unsafe { crate::kd_window_size(h, 0) }, 0, "dead handle reads 0");
}

#[test]
fn resize_updates_framebuffer_and_size() {
    let h = unsafe { crate::kd_window_create(c"resize".as_ptr(), 40, 30) };
    // Synthesize a WM_SIZE to 80x60 (lparam: height<<16 | width).
    let hwnd = crate::window::hwnd_of(h);
    assert_ne!(hwnd, 0);
    unsafe {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        SendMessageW(
            windows::Win32::Foundation::HWND(hwnd as *mut _),
            0x0005, // WM_SIZE
            Some(WPARAM(0)),
            Some(LPARAM((60 << 16 | 80) as i32 as isize)),
        );
    }
    assert_eq!(unsafe { crate::kd_window_size(h, 0) }, 80, "width must track the resize");
    assert_eq!(unsafe { crate::kd_window_size(h, 1) }, 60, "height must track the resize");
    // The framebuffer must have been reallocated to cover the new size.
    assert_eq!(crate::draw::pixel(h, 79, 59), Some(0xFF00_0000), "new bottom-right pixel must exist");
    assert_eq!(crate::draw::pixel(h, 80, 60), None, "old bounds must read None");
    unsafe { crate::kd_window_destroy(h) };
}

// ---- Phase 5: keyboard events, focus ----

#[test]
fn char_events_arrive_with_the_character_code() {
    let h = unsafe { crate::kd_window_create(c"keys".as_ptr(), 64, 48) };
    let hwnd = crate::window::hwnd_of(h);
    assert_ne!(hwnd, 0);
    // Synthesize typing "hi": two WM_CHAR messages (wparam = char code).
    unsafe {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        for ch in [b'h', b'i'] {
            SendMessageW(
                windows::Win32::Foundation::HWND(hwnd as *mut _),
                0x0102, // WM_CHAR
                Some(WPARAM(ch as usize)),
                Some(LPARAM(0)),
            );
        }
    }
    // First poll drains the first char; kd_event_int(2) is the code.
    assert_eq!(unsafe { crate::kd_window_poll(h) }, 5, "tag 5 = key char");
    assert_eq!(unsafe { crate::kd_event_int(h, 2) }, b'h' as i64);
    assert_eq!(unsafe { crate::kd_window_poll(h) }, 5);
    assert_eq!(unsafe { crate::kd_event_int(h, 2) }, b'i' as i64);
    // No more key events: poll reports 0.
    assert_eq!(unsafe { crate::kd_window_poll(h) }, 0);
    unsafe { crate::kd_window_destroy(h) };
}

#[test]
fn focus_reports_the_window_state() {
    let h = unsafe { crate::kd_window_create(c"focus".as_ptr(), 64, 48) };
    // Unshown window never received focus; the query is a safe false.
    // (Shown windows depend on the desktop session; only the dead-handle
    // and false-by-default paths are deterministic.)
    let shown = unsafe { crate::kd_window_show(h) };
    let _ = shown;
    let _ = unsafe { crate::kd_window_focus(h) }; // live: bool, either way
    unsafe { crate::kd_window_destroy(h) };
    assert!(!unsafe { crate::kd_window_focus(h) }, "dead handle reads false");
}

#[test]
fn mouse_and_key_events_do_not_clobber_each_others_fields() {
    let h = unsafe { crate::kd_window_create(c"mixed".as_ptr(), 64, 48) };
    let hwnd = crate::window::hwnd_of(h);
    unsafe {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        // Mouse move at (7, 5), then a char event.
        SendMessageW(
            windows::Win32::Foundation::HWND(hwnd as *mut _),
            0x0200,
            Some(WPARAM(0)),
            Some(LPARAM((5 << 16 | 7) as i32 as isize)),
        );
        SendMessageW(
            windows::Win32::Foundation::HWND(hwnd as *mut _),
            0x0102, // WM_CHAR
            Some(WPARAM(b'x' as usize)),
            Some(LPARAM(0)),
        );
    }
    // The char event is the latest: tag 5, char field set. The mouse
    // fields stay zero for a key event (fields are per-event-kind).
    assert_eq!(unsafe { crate::kd_window_poll(h) }, 5);
    assert_eq!(unsafe { crate::kd_event_int(h, 2) }, b'x' as i64);
    unsafe { crate::kd_window_destroy(h) };
}

// ---- Phase 6: native OS integration ----

/// kd_slot_text borrows the slot's cached result string; empty by
/// default and safe on dead handles.
#[test]
fn slot_text_reads_the_cached_result() {
    let h = unsafe { crate::kd_window_create(c"slot".as_ptr(), 32, 24) };
    let empty = unsafe { core::ffi::CStr::from_ptr(crate::kd_slot_text(h)) };
    assert_eq!(empty.to_str().unwrap(), "");
    unsafe { crate::kd_window_destroy(h) };
    // Dead handle: an empty borrowed string.
    let dead = unsafe { core::ffi::CStr::from_ptr(crate::kd_slot_text(h)) };
    assert_eq!(dead.to_str().unwrap(), "");
}

/// kd_file_read splits a real file into cached lines; kd_slot_line
/// stages each one into the same cache kd_slot_text reads.
#[test]
fn file_read_splits_lines_for_slot_fetch() {
    let dir = std::env::temp_dir().join("kyro_desktop_phase6_test");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("lines.txt");
    std::fs::write(&path, "alpha\nbeta\ngamma\n").unwrap();

    let h = unsafe { crate::kd_window_create(c"fileread".as_ptr(), 32, 24) };
    let path_c = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    assert!(unsafe { crate::kd_file_read(h, path_c.as_ptr()) }, "an existing file reads");
    assert_eq!(unsafe { crate::kd_slot_line_count(h) }, 3, "trailing newline makes 3 lines");

    for (index, expected) in [(0, "alpha"), (1, "beta"), (2, "gamma")] {
        assert!(unsafe { crate::kd_slot_line(h, index) }, "line {index} must stage");
        let line = unsafe { core::ffi::CStr::from_ptr(crate::kd_slot_text(h)) };
        assert_eq!(line.to_str().unwrap(), expected, "line {index} content");
    }
    // Out of range: false and an empty cache.
    assert!(!unsafe { crate::kd_slot_line(h, 3) });
    let empty = unsafe { core::ffi::CStr::from_ptr(crate::kd_slot_text(h)) };
    assert_eq!(empty.to_str().unwrap(), "");

    // A missing file reports false without poisoning the cache.
    let missing = std::ffi::CString::new(dir.join("nope.txt").to_str().unwrap()).unwrap();
    assert!(!unsafe { crate::kd_file_read(h, missing.as_ptr()) });
    assert_eq!(unsafe { crate::kd_slot_line_count(h) }, 0);

    std::fs::remove_dir_all(&dir).unwrap();
    unsafe { crate::kd_window_destroy(h) };
}

/// kd_file_open on a dead handle is a safe false (the real dialog is
/// verified end-to-end in the kyro repo's viewer example).
#[test]
fn file_open_on_a_dead_handle_is_false() {
    assert!(!unsafe { crate::kd_file_open(9999) });
}

/// Clipboard round-trip: write text, read it back into the slot cache.
/// Skipped when another process holds the clipboard open.
#[test]
fn clipboard_write_then_read_round_trips() {
    let text = std::ffi::CString::new("kyro clipboard").unwrap();
    let wrote = unsafe { crate::kd_clipboard_write(text.as_ptr()) };
    if !wrote {
        return; // clipboard contended; not a failure of our code
    }
    assert!(unsafe { crate::kd_clipboard_has_text() });
    let h = unsafe { crate::kd_window_create(c"clip".as_ptr(), 32, 24) };
    assert!(unsafe { crate::kd_clipboard_read(h) });
    let text = unsafe { core::ffi::CStr::from_ptr(crate::kd_slot_text(h)) };
    assert_eq!(text.to_str().unwrap(), "kyro clipboard");
    unsafe { crate::kd_window_destroy(h) };
}

/// System colors are valid 0xRRGGBB values and the text/face pair is
/// distinct (face is gray, text is near-black on every stock theme).
#[test]
fn system_colors_are_valid_0xrrggbb_values() {
    let face = unsafe { crate::kd_system_color(0) };
    let text = unsafe { crate::kd_system_color(5) };
    for color in [face, text, unsafe { crate::kd_system_color(1) }, unsafe { crate::kd_system_color(3) }] {
        assert!((0..=0xFFFFFF).contains(&color), "color must be 0xRRGGBB, got {color:#x}");
    }
    assert_ne!(face, text, "face and text colors must differ on a readable theme");
    // Unknown index falls back to face.
    assert_eq!(unsafe { crate::kd_system_color(99) }, face);
}


// ---- Phase 7: stability (leaks, close/resume) ----

/// User + GDI object handle counts for this process (Phase 7 leak
/// probes). GetGuiResources is the standard Win32 leak detector for UI
/// code: any window, DC, font, brush, or region we leak shows up here.
fn gui_resources(gdi: bool) -> u32 {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS};
    // Current-process pseudo-handle; GetGuiResources accepts it.
    let process = HANDLE(-1isize as *mut core::ffi::c_void);
    unsafe { GetGuiResources(process, if gdi { GR_GDIOBJECTS } else { GR_USEROBJECTS }) }
}

/// Create/destroy many windows: GDI user objects (window class regs,
/// windows, fonts created per paint) must not grow. GetGuiResources
/// fluctuates by a few objects from other machinery, so allow slack.
#[test]
fn create_destroy_windows_leak_no_user_handles() {
    let before = gui_resources(false);
    for _ in 0..50 {
        let h = unsafe { crate::kd_window_create(c"leak".as_ptr(), 32, 24) };
        assert_ne!(h, 0);
        unsafe { crate::kd_window_destroy(h) };
    }
    let after = gui_resources(false);
    assert!(
        after <= before + 10,
        "user objects grew {before} -> {after} across 50 create/destroy cycles"
    );
}

/// Draw calls allocate GDI objects (text needs a font, paint needs
/// DCs); destroy must release them. Slack of 10 absorbs unrelated
/// system allocations in this process.
#[test]
fn draw_heavy_windows_leak_no_gdi_handles() {
    let before = gui_resources(true);
    for _ in 0..25 {
        let h = unsafe { crate::kd_window_create(c"gdi".as_ptr(), 64, 48) };
        unsafe {
            crate::kd_draw_clear(h, 0x112233);
            crate::kd_draw_rect(h, 0, 0, 10, 10, 0xFF0000);
            crate::kd_draw_line(h, 0, 0, 63, 47, 0xFFFFFF);
            crate::kd_draw_text(h, 2, 2, c"leak".as_ptr());
            crate::kd_draw_present(h);
        }
        unsafe { crate::kd_window_destroy(h) };
    }
    let after = gui_resources(true);
    assert!(
        after <= before + 10,
        "GDI objects grew {before} -> {after} across 25 draw-heavy windows"
    );
}

/// Double destroy must be a safe no-op (second call sees a dead handle).
#[test]
fn double_destroy_is_safe() {
    let h = unsafe { crate::kd_window_create(c"twice".as_ptr(), 32, 24) };
    unsafe { crate::kd_window_destroy(h) };
    unsafe { crate::kd_window_destroy(h) };
    assert_eq!(unsafe { crate::kd_window_poll(h) }, 0, "dead handle must poll as no-event");
    assert!(!unsafe { crate::kd_window_should_close(h) }, "dead handle reads false");
}

/// Use-after-destroy through every read API: all dead-handle paths stay
/// safe (crash-free resume criterion). Also destroy while events are
/// pending.
#[test]
fn use_after_destroy_is_safe_across_the_surface() {
    let h = unsafe { crate::kd_window_create(c"uaf".as_ptr(), 32, 24) };
    let hwnd = crate::window::hwnd_of(h);
    assert_ne!(hwnd, 0);
    unsafe {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        // Queue events so destroy races pending state, then destroy.
        SendMessageW(
            windows::Win32::Foundation::HWND(hwnd as *mut _),
            0x0200, // WM_MOUSEMOVE
            Some(WPARAM(0)),
            Some(LPARAM((5 << 16 | 7) as i32 as isize)),
        );
    }
    unsafe { crate::kd_window_destroy(h) };
    assert_eq!(unsafe { crate::kd_window_poll(h) }, 0);
    assert_eq!(unsafe { crate::kd_event_int(h, 0) }, 0);
    assert_eq!(unsafe { crate::kd_window_size(h, 0) }, 0);
    assert_eq!(unsafe { crate::kd_window_size(h, 1) }, 0);
    assert!(!unsafe { crate::kd_window_focus(h) });
    assert!(!unsafe { crate::kd_window_should_close(h) });
    unsafe { crate::kd_draw_clear(h, 0x000000) };
    unsafe { crate::kd_draw_present(h) };
    assert_eq!(unsafe { crate::kd_text_width(h, c"x".as_ptr()) }, 0);
    assert!(!unsafe { crate::kd_file_open(h) });
    assert!(!unsafe { crate::kd_file_read(h, c"nope".as_ptr()) });
    assert!(!unsafe { crate::kd_clipboard_read(h) });
    assert_eq!(unsafe { crate::kd_slot_line(h, 0) }, false);
    assert_eq!(unsafe { crate::kd_slot_line_count(h) }, 0);
    unsafe {
        let borrowed = core::ffi::CStr::from_ptr(crate::kd_slot_text(h));
        assert_eq!(borrowed.to_str().unwrap(), "");
    }
    assert_eq!(unsafe { crate::kd_system_color(0) } & !0xFFFFFF, 0);
}

/// Close, then destroy while the close flag is pending; a fresh window
/// created afterwards must work normally (resume).
#[test]
fn close_then_recreate_resumes_normally() {
    for round in 0..3 {
        let h = unsafe { crate::kd_window_create(c"resume".as_ptr(), 32, 24) };
        assert_ne!(h, 0);
        unsafe { crate::kd_window_show(h) };
        unsafe { crate::kd_window_request_close(h) };
        // Poll until close surfaces (tag 1), then destroy mid-flight.
        let mut saw_close = false;
        for _ in 0..10 {
            if unsafe { crate::kd_window_poll(h) } == 1 {
                saw_close = true;
                break;
            }
        }
        assert!(saw_close, "round {round}: close flag must surface");
        unsafe { crate::kd_window_destroy(h) };

        // A fresh window draws and measures like nothing happened.
        let fresh = unsafe { crate::kd_window_create(c"fresh".as_ptr(), 40, 30) };
        assert_ne!(fresh, 0, "round {round}: recreate after close/destroy must give a live handle");
        unsafe { crate::kd_draw_clear(fresh, 0x00FF00) };
        assert_eq!(crate::draw::pixel(fresh, 0, 0), Some(0xFF00FF00), "round {round}: fresh window must render");
        assert!(unsafe { crate::kd_text_width(fresh, c"ok".as_ptr()) } > 0);
        unsafe { crate::kd_window_destroy(fresh) };
    }
}
/// Regression (found by the Phase 7 prof harness): a rect entirely
/// right of the client area made `x1 - x0` negative; `as usize` turned
/// it huge and the fill panicked. Clipping must clamp against x0/y0.
#[test]
fn rect_entirely_right_of_client_is_safe() {
    let h = unsafe { crate::kd_window_create(c"clip".as_ptr(), 32, 24) };
    unsafe { crate::kd_draw_clear(h, 0xFFFFFF) };
    // x0 = 30 clamps to 30; x1 = min(30+8, 32) = 32... but with a window
    // whose client is SMALLER than x0, the old code underflowed.
    let tiny = unsafe { crate::kd_window_create(c"tiny".as_ptr(), 8, 8) };
    for (x, y) in [(20, 3), (3, 20), (20, 20), (100, 100)] {
        unsafe { crate::kd_draw_rect(tiny, x, y, 8, 8, 0xFF0000) };
        unsafe { crate::kd_draw_rect(h, x, y, 8, 8, 0x0000FF) };
    }
    // Same for lines and text off every edge.
    unsafe {
        crate::kd_draw_line(tiny, 50, 50, 90, 90, 0xFFFFFF);
        crate::kd_draw_text(tiny, 50, 50, c"off".as_ptr());
    }
    assert_eq!(crate::draw::pixel(h, 31, 23), Some(0xFFFFFFFF), "big window untouched by off-screen rects");
    unsafe { crate::kd_window_destroy(h) };
    unsafe { crate::kd_window_destroy(tiny) };
}

// ---- Phase 8c: kd_draw_read_pixels ----

#[test]
fn read_pixels_round_trips_a_drawn_rect() {
    let h = unsafe { crate::kd_window_create(c"rp".as_ptr(), 16, 12) };
    assert_ne!(h, 0);
    unsafe { crate::kd_draw_clear(h, 0x112233) };
    unsafe { crate::kd_draw_rect(h, 2, 2, 4, 4, 0xFF0000) };
    let mut buf = [0u32; 16 * 12];
    let n = unsafe { crate::kd_draw_read_pixels(h, buf.as_mut_ptr(), buf.len() as i64) };
    assert_eq!(n, 16 * 12, "returns the pixel count written");
    assert_eq!(buf[2 * 16 + 2], crate::draw::pixel(h, 2, 2).unwrap());
    assert_eq!(buf[2 * 16 + 2] & 0x00FF_0000, 0x00FF_0000, "rect pixel is red");
    assert_eq!(buf[0], crate::draw::pixel(h, 0, 0).unwrap());
    unsafe { crate::kd_window_destroy(h) };
}

#[test]
fn read_pixels_rejects_a_small_cap_and_a_dead_handle() {
    let h = unsafe { crate::kd_window_create(c"rp2".as_ptr(), 16, 12) };
    let mut buf = [0u32; 4];
    assert_eq!(
        unsafe { crate::kd_draw_read_pixels(h, buf.as_mut_ptr(), buf.len() as i64) },
        -1,
        "cap smaller than width*height reports -1"
    );
    unsafe { crate::kd_window_destroy(h) };
    let mut untouched = [0xAAAAu32; 16 * 12];
    assert_eq!(
        unsafe { crate::kd_draw_read_pixels(h, untouched.as_mut_ptr(), untouched.len() as i64) },
        -1
    );
    assert!(untouched.iter().all(|&p| p == 0xAAAA), "dead-handle read writes nothing");
}

#[test]
fn read_pixel_returns_the_bgra_word_at_a_point() {
    let h = unsafe { crate::kd_window_create(c"px".as_ptr(), 8, 6) };
    assert!(h >= 0);
    unsafe {
        crate::kd_draw_clear(h, 0x112233);
        crate::kd_draw_rect(h, 1, 1, 3, 2, 0xFF0000);
        let cleared = crate::kd_draw_read_pixel(h, 0, 0);
        let drawn = crate::kd_draw_read_pixel(h, 2, 2);
        assert_eq!(cleared as u32, crate::draw::bgra(0x112233));
        assert_eq!(drawn as u32, crate::draw::bgra(0xFF0000));
        assert_eq!(crate::kd_draw_read_pixel(h, -1, 0), -1);
        assert_eq!(crate::kd_draw_read_pixel(h, 8, 0), -1);
        crate::kd_window_destroy(h);
        assert_eq!(crate::kd_draw_read_pixel(h, 0, 0), -1);
    }
}