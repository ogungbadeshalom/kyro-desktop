//! Linux (X11) flavor of the windowing/drawing backend, Phase 9.
//!
//! Same polling model and software-framebuffer semantics as the Windows
//! flavor (`window.rs` + `draw.rs`): integer handles into a process-global
//! table that are never reused, a BGRA `Vec<u32>` framebuffer per window,
//! and draw calls that write pixels with the host owning the event pump
//! inside `kd_window_poll`. Backed by x11rb (pure-Rust X11 client).
//!
//! v1 scope: pixel drawing (clear/rect/line), present (XPutImage + flush),
//! events (expose, resize, close, mouse, key chars, focus), destroy.
//! Text (`kd_draw_text`/`kd_text_width`) is a no-op until a bitmap font
//! lands (v2); the dialogs/clipboard (`os.rs`) remain conservative stubs.

#![cfg(target_os = "linux")]

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ButtonPressEvent, ClientMessageEvent, ConfigureNotifyEvent, ConnectionExt,
    CreateGCAux, CreateWindowAux, EventMask, ExposeEvent, FocusInEvent, FocusOutEvent,
    ImageFormat, KeyPressEvent, MotionNotifyEvent, PropMode,
};
use x11rb::rust_connection::RustConnection;

/// Event tags returned by `kd_window_poll`; identical numbering to the
/// Windows flavor (window.rs).
pub const TAG_NONE: i64 = 0;
pub const TAG_CLOSE: i64 = 1;
pub const TAG_MOUSE_MOVE: i64 = 2;
pub const TAG_MOUSE_DOWN: i64 = 3;
pub const TAG_MOUSE_UP: i64 = 4;
pub const TAG_KEY_CHAR: i64 = 5;

/// Host-side record for one live X11 window (mirrors WindowSlot minus the
/// HWND; `window`/`gc` are the X11 resources and `dirty` is unused — X11
/// repaints on Expose by blitting the framebuffer directly).
pub(crate) struct XSlot {
    window: u32,
    gc: u32,
    should_close: bool,
    event_tag: i64,
    event_x: i64,
    event_y: i64,
    event_char: i64,
    focused: bool,
    pending_chars: VecDeque<i64>,
    width: i64,
    height: i64,
    framebuffer: Vec<u32>,
}

static SLOTS: OnceLock<Mutex<HashMap<i64, XSlot>>> = OnceLock::new();
static NEXT_HANDLE: Mutex<i64> = Mutex::new(1);

/// The single X11 connection, opened lazily on the first `kd_window_create`.
struct X11 {
    conn: RustConnection,
    screen_num: usize,
    /// WM_PROTOCOLS and WM_DELETE_WINDOW atoms, interned once when the
    /// connection opens (delete-window protocol, see kd_window_create).
    wm_protocols: u32,
    wm_delete_window: u32,
}

static DISPLAY: OnceLock<Mutex<Option<X11>>> = OnceLock::new();

fn slots() -> &'static Mutex<HashMap<i64, XSlot>> {
    SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Lock the connection, opening it on first use. Panic (rather than
/// returning a dead handle) mirrors the Windows flavor: no display means
/// the environment is wrong, not the program.
fn with_display<R>(action: impl FnOnce(&mut X11) -> R) -> R {
    let mutex = DISPLAY.get_or_init(|| Mutex::new(None));
    let mut guard = mutex.lock().unwrap();
    if guard.is_none() {
        let (conn, screen_num) =
            x11rb::connect(None).expect("cannot open X display (is DISPLAY set?)");
        let intern = |name: &[u8]| -> u32 {
            conn.intern_atom(true, name)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .map(|reply| reply.atom)
                .expect("intern_atom")
        };
        let wm_protocols = intern(b"WM_PROTOCOLS");
        let wm_delete_window = intern(b"WM_DELETE_WINDOW");
        *guard = Some(X11 {
            conn,
            screen_num,
            wm_protocols,
            wm_delete_window,
        });
    }
    action(guard.as_mut().unwrap())
}

fn next_handle() -> i64 {
    let mut next = NEXT_HANDLE.lock().unwrap();
    let handle = *next;
    *next += 1;
    handle
}

/// Run the closure against the slot if the handle is live.
fn with_slot<R>(handle: i64, action: impl FnOnce(&mut XSlot) -> R) -> Option<R> {
    slots().lock().unwrap().get_mut(&handle).map(action)
}

/// Convert 0xRRGGBB to the framebuffer u32. X11's true-color visuals on
/// little-endian store pixels B,G,R,X in memory — the same BGRA u32 the
/// Windows DIB uses, so the bit layout is identical.
pub(crate) fn bgra(color: i64) -> u32 {
    let r = (color >> 16) as u32 & 0xFF;
    let g = (color >> 8) as u32 & 0xFF;
    let b = color as u32 & 0xFF;
    0xFF00_0000 | r << 16 | g << 8 | b
}

/// Blit one window's framebuffer to the screen (XPutImage of the whole
/// buffer). Called from Expose and from `kd_draw_present`.
fn paint(handle: i64) {
    let (window, gc, width, height, buffer) = match with_slot(handle, |slot| {
        (
            slot.window,
            slot.gc,
            slot.width as u16,
            slot.height as u16,
            slot.framebuffer.clone(),
        )
    }) {
        Some(parts) => parts,
        None => return,
    };
    with_display(|x11| {
        let data: Vec<u8> = buffer
            .iter()
            .flat_map(|px| px.to_ne_bytes())
            .collect();
        let depth = x11.conn.setup().roots[x11.screen_num].root_depth;
        x11.conn
            .put_image(
                ImageFormat::Z_PIXMAP,
                window,
                gc,
                width,
                height,
                0,
                0,
                0,
                depth,
                &data,
            )
            .ok();
        x11.conn.flush().ok();
    });
}

/// Drain every pending X event, updating slots (events, close, resize)
/// and repainting on Expose.
fn pump(x11: &mut X11) {
    loop {
        let event = match x11.conn.poll_for_event() {
            Ok(Some(event)) => event,
            Ok(None) => break,
            Err(_) => break,
        };
        translate(x11, event);
    }
    x11.conn.flush().ok();
}

fn translate(x11: &mut X11, event: x11rb::protocol::Event) {
    match event {
        x11rb::protocol::Event::Expose(ExposeEvent { window, .. }) => {
            for handle in find_by_window(&window) {
                paint(handle);
            }
        }
        x11rb::protocol::Event::ConfigureNotify(ConfigureNotifyEvent {
            window,
            width,
            height,
            ..
        }) => {
            let _ = window;
            for handle in slots().lock().unwrap().keys().copied().collect::<Vec<_>>() {
                with_slot(handle, |slot| {
                    if slot.width != width as i64 || slot.height != height as i64 {
                        slot.width = width as i64;
                        slot.height = height as i64;
                        slot.framebuffer = vec![0xFF00_0000; (width as usize) * (height as usize)];
                    }
                });
            }
        }
        x11rb::protocol::Event::ClientMessage(msg @ ClientMessageEvent { .. }) => {
            // WM_DELETE_WINDOW was chosen: the only client message we ask for.
            let (wm_protocols, wm_delete) = (x11.wm_protocols, x11.wm_delete_window);
            if msg.type_ == wm_protocols && msg.data.as_data32()[0] == wm_delete {
                for handle in slots().lock().unwrap().keys().copied().collect::<Vec<_>>() {
                    with_slot(handle, |slot| {
                        if slot.window == msg.window {
                            slot.should_close = true;
                        }
                    });
                }
            }
        }
        x11rb::protocol::Event::ButtonPress(ButtonPressEvent { event_x, event_y, .. }) => {
            queue_mouse(TAG_MOUSE_DOWN, event_x, event_y);
        }
        x11rb::protocol::Event::ButtonRelease(ButtonPressEvent { event_x, event_y, .. }) => {
            queue_mouse(TAG_MOUSE_UP, event_x, event_y);
        }
        x11rb::protocol::Event::MotionNotify(MotionNotifyEvent { event_x, event_y, .. }) => {
            queue_mouse(TAG_MOUSE_MOVE, event_x, event_y);
        }
        x11rb::protocol::Event::KeyPress(KeyPressEvent { detail: keycode, .. }) => {
            if let Some(code) = keycode_to_char(x11, keycode) {
                for handle in slots().lock().unwrap().keys().copied().collect::<Vec<_>>() {
                    with_slot(handle, |slot| {
                        slot.pending_chars.push_back(code);
                    });
                }
            }
        }
        x11rb::protocol::Event::FocusIn(FocusInEvent { .. }) => set_focus(true),
        x11rb::protocol::Event::FocusOut(FocusOutEvent { .. }) => set_focus(false),
        _ => {}
    }
}

/// X keysym -> character code, for the printable range and the
/// control keys a text input needs (Enter, Backspace). Keysym values for
/// Latin-1 characters are the Unicode code point; ignoring everything
/// else keeps v1 simple (no dead keys, no IME).
fn keycode_to_char(x11: &mut X11, keycode: u8) -> Option<i64> {
    let setup = x11.conn.setup();
    let (min, count) = (setup.min_keycode, setup.max_keycode - setup.min_keycode + 1);
    let reply = x11
        .conn
        .get_keyboard_mapping(min, count)
        .ok()?
        .reply()
        .ok()?;
    let per = reply.keysyms_per_keycode as usize;
    if per == 0 {
        return None;
    }
    let index = (keycode as usize).checked_sub(min as usize)?;
    let keysym = *reply.keysyms.get(index * per)?;
    match keysym {
        0xFF0D => Some(10),  // Return -> '\n'
        0xFF08 => Some(8),   // BackSpace
        0xFF09 => Some(9),   // Tab
        0x0020..=0x007E | 0x00A0..=0x00FF => Some((keysym & 0xFF) as i64),
        _ => None,
    }
}

fn queue_mouse(tag: i64, x: i16, y: i16) {
    for handle in slots().lock().unwrap().keys().copied().collect::<Vec<_>>() {
        with_slot(handle, |slot| {
            slot.event_tag = tag;
            slot.event_x = x as i64;
            slot.event_y = y as i64;
        });
    }
}

fn set_focus(focused: bool) {
    for handle in slots().lock().unwrap().keys().copied().collect::<Vec<_>>() {
        with_slot(handle, |slot| slot.focused = focused);
    }
}

fn find_by_window(window: &u32) -> Vec<i64> {
    slots()
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, slot)| &slot.window == window)
        .map(|(handle, _)| *handle)
        .collect()
}

// ---- ABI surface ----

#[no_mangle]
pub unsafe extern "C" fn kd_window_create(
    title: *const core::ffi::c_char,
    width: i64,
    height: i64,
) -> i64 {
    let title = read_string(title);
    let width = width.max(1) as u16;
    let height = height.max(1) as u16;

    // The connection (and its atoms) must exist before the window does.
    with_display(|_x11| {});
    let (window, gc) = with_display(|x11| {
        let screen = &x11.conn.setup().roots[x11.screen_num];
        let window = x11.conn.generate_id().expect("generate_id");
        let gc = x11.conn.generate_id().expect("generate_id");
        x11.conn
            .create_window(
                screen.root_depth,
                window,
                screen.root,
                0,
                0,
                width,
                height,
                0,
                x11rb::protocol::xproto::WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &CreateWindowAux::new()
                    .background_pixel(screen.black_pixel)
                    .event_mask(
                        EventMask::EXPOSURE
                            | EventMask::STRUCTURE_NOTIFY
                            | EventMask::BUTTON_PRESS
                            | EventMask::BUTTON_RELEASE
                            | EventMask::POINTER_MOTION
                            | EventMask::KEY_PRESS
                            | EventMask::FOCUS_CHANGE,
                    ),
            )
            .expect("create_window");
        x11.conn.create_gc(gc, window, &CreateGCAux::new()).ok();

        // The delete-window protocol: without advertising it, clicking the
        // titlebar X kills the whole process instead of an event.
        let proto_bytes: Vec<u8> = [x11.wm_delete_window]
            .iter()
            .flat_map(|a| a.to_ne_bytes())
            .collect();
        x11.conn
            .change_property(
                PropMode::REPLACE,
                window,
                x11.wm_protocols,
                AtomEnum::ATOM,
                32,
                1,
                &proto_bytes,
            )
            .ok();
        if !title.is_empty() {
                x11.conn
                    .change_property(
                        PropMode::REPLACE,
                        window,
                        u32::from(AtomEnum::WM_NAME),
                        u32::from(AtomEnum::STRING),
                        8,
                        title.len() as u32,
                        title.as_bytes(),
                    )
                    .ok();
        }
        x11.conn.flush().ok();
        (window, gc)
    });

    let handle = next_handle();
    slots().lock().unwrap().insert(
        handle,
        XSlot {
            window,
            gc,
            should_close: false,
            event_tag: TAG_NONE,
            event_x: 0,
            event_y: 0,
            event_char: 0,
            focused: false,
            pending_chars: VecDeque::new(),
            width: width as i64,
            height: height as i64,
            framebuffer: vec![0xFF00_0000; (width as usize) * (height as usize)],
        },
    );
    handle
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_show(handle: i64) {
    with_display(|x11| {
        if let Some(window) = with_slot(handle, |slot| slot.window) {
            x11.conn.map_window(window).ok();
            x11.conn.flush().ok();
        }
    });
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_should_close(handle: i64) -> bool {
    with_slot(handle, |slot| slot.should_close).unwrap_or(false)
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_request_close(handle: i64) {
    with_slot(handle, |slot| slot.should_close = true);
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_poll(handle: i64) -> i64 {
    with_display(|x11| pump(x11));
    with_slot(handle, |slot| {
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

#[no_mangle]
pub unsafe extern "C" fn kd_window_focus(handle: i64) -> bool {
    with_slot(handle, |slot| slot.focused).unwrap_or(false)
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_size(handle: i64, field: i64) -> i64 {
    with_slot(handle, |slot| match field {
        0 => slot.width,
        1 => slot.height,
        _ => 0,
    })
    .unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn kd_window_destroy(handle: i64) {
    let window = with_slot(handle, |slot| slot.window);
    if let Some(window) = window {
        with_display(|x11| {
            x11.conn.destroy_window(window).ok();
            x11.conn.flush().ok();
        });
    }
    slots().lock().unwrap().remove(&handle);
}

// ---- Drawing ----

#[no_mangle]
pub unsafe extern "C" fn kd_draw_clear(handle: i64, color: i64) {
    with_slot(handle, |slot| slot.framebuffer.fill(bgra(color)));
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_read_pixels(handle: i64, buffer: *mut u32, cap: i64) -> i64 {
    with_slot(handle, |slot| {
        let needed = (slot.width as i64) * (slot.height as i64);
        if cap < needed {
            return -1;
        }
        for (index, pixel) in slot.framebuffer.iter().enumerate() {
            buffer.add(index).write_unaligned(*pixel);
        }
        needed
    })
    .unwrap_or(-1)
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_read_pixel(handle: i64, x: i64, y: i64) -> i64 {
    with_slot(handle, |slot| {
        let (w, h) = (slot.width as i64, slot.height as i64);
        if x < 0 || y < 0 || x >= w || y >= h {
            return -1;
        }
        slot.framebuffer[(y * w + x) as usize] as i64
    })
    .unwrap_or(-1)
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_rect(
    handle: i64,
    x: i64,
    y: i64,
    width: i64,
    height: i64,
    color: i64,
) {
    with_slot(handle, |slot| {
        let (w, h) = (slot.width, slot.height);
        let px = bgra(color);
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + width).min(w).max(x0);
        let y1 = (y + height).min(h).max(y0);
        for row in y0..y1 {
            let start = (row * w + x0).min(row * w + w) as usize;
            slot.framebuffer[start..start + (x1 - x0) as usize].fill(px);
        }
    });
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_line(
    handle: i64,
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    color: i64,
) {
    with_slot(handle, |slot| {
        let (w, h) = (slot.width, slot.height);
        let px = bgra(color);
        let mut x = x0;
        let mut y = y0;
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            if x >= 0 && y >= 0 && x < w && y < h {
                slot.framebuffer[(y * w + x) as usize] = px;
            }
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    });
}

/// v1: text is rasterized with an embedded 5x7 bitmap font (column
/// bytes, LSB = top row), scaled 2x so glyphs are 10x14 pixels plus 2
/// pixels of spacing — a fixed-metric stand-in for the Windows GDI
/// text. Non-ASCII code points render as '?' like GDI's fallback.
const GLYPH_W: usize = 5;
const GLYPH_H: usize = 7;
const GLYPH_SCALE: usize = 2;
const GLYPH_STEP: usize = (GLYPH_W + 1) * GLYPH_SCALE;

/// Columns of each printable-ASCII glyph, top row in bit 0. '?' doubles
/// as the fallback glyph for anything outside 0x20..=0x7E.
const FONT: [[u8; GLYPH_W]; 95] = [
    [0x0E, 0x11, 0x11, 0x11, 0x0E], // space (blank box keeps metrics even)
    [0x04, 0x04, 0x04, 0x00, 0x04], // !
    [0x0A, 0x0A, 0x00, 0x00, 0x00], // "
    [0x0A, 0x1F, 0x0A, 0x1F, 0x0A], // #
    [0x04, 0x0F, 0x14, 0x0E, 0x05], // $
    [0x19, 0x05, 0x02, 0x14, 0x13], // %
    [0x0C, 0x12, 0x0C, 0x12, 0x0D], // &
    [0x04, 0x04, 0x00, 0x00, 0x00], // '
    [0x02, 0x04, 0x04, 0x04, 0x02], // (
    [0x08, 0x04, 0x04, 0x04, 0x08], // )
    [0x0A, 0x04, 0x1F, 0x04, 0x0A], // *
    [0x00, 0x04, 0x0E, 0x04, 0x00], // +
    [0x00, 0x00, 0x00, 0x04, 0x08], // ,
    [0x00, 0x00, 0x1F, 0x00, 0x00], // -
    [0x00, 0x00, 0x00, 0x0C, 0x0C], // .
    [0x01, 0x02, 0x04, 0x08, 0x10], // /
    [0x0E, 0x11, 0x15, 0x11, 0x0E], // 0
    [0x04, 0x0C, 0x04, 0x04, 0x0E], // 1
    [0x0E, 0x01, 0x0E, 0x10, 0x1F], // 2
    [0x0E, 0x01, 0x06, 0x01, 0x0E], // 3
    [0x11, 0x11, 0x1F, 0x01, 0x01], // 4
    [0x1F, 0x10, 0x1E, 0x01, 0x0E], // 5
    [0x0E, 0x10, 0x1E, 0x11, 0x0E], // 6
    [0x1F, 0x02, 0x04, 0x08, 0x10], // 7
    [0x0E, 0x11, 0x0E, 0x11, 0x0E], // 8
    [0x0E, 0x11, 0x0F, 0x01, 0x0E], // 9
    [0x00, 0x0C, 0x0C, 0x00, 0x00], // :
    [0x00, 0x0C, 0x0C, 0x00, 0x00], // ;
    [0x02, 0x04, 0x08, 0x04, 0x02], // <
    [0x00, 0x0E, 0x00, 0x0E, 0x00], // =
    [0x08, 0x04, 0x02, 0x04, 0x08], // >
    [0x0E, 0x01, 0x06, 0x04, 0x00], // ?
    [0x0E, 0x15, 0x17, 0x15, 0x0E], // @
    [0x04, 0x0A, 0x11, 0x1F, 0x11], // A
    [0x1E, 0x11, 0x1E, 0x11, 0x1E], // B
    [0x0E, 0x11, 0x10, 0x11, 0x0E], // C
    [0x1C, 0x12, 0x11, 0x12, 0x1C], // D
    [0x1F, 0x10, 0x1E, 0x10, 0x1F], // E
    [0x1F, 0x10, 0x1E, 0x10, 0x10], // F
    [0x0E, 0x10, 0x17, 0x11, 0x0F], // G
    [0x11, 0x11, 0x1F, 0x11, 0x11], // H
    [0x0E, 0x04, 0x04, 0x04, 0x0E], // I
    [0x07, 0x02, 0x02, 0x12, 0x0C], // J
    [0x11, 0x12, 0x1C, 0x12, 0x11], // K
    [0x10, 0x10, 0x10, 0x10, 0x1F], // L
    [0x11, 0x1B, 0x15, 0x11, 0x11], // M
    [0x11, 0x19, 0x15, 0x13, 0x11], // N
    [0x0E, 0x11, 0x11, 0x11, 0x0E], // O
    [0x1E, 0x11, 0x1E, 0x10, 0x10], // P
    [0x0E, 0x11, 0x15, 0x12, 0x0D], // Q
    [0x1E, 0x11, 0x1E, 0x12, 0x11], // R
    [0x0F, 0x10, 0x0E, 0x01, 0x1E], // S
    [0x1F, 0x04, 0x04, 0x04, 0x04], // T
    [0x11, 0x11, 0x11, 0x11, 0x0E], // U
    [0x11, 0x11, 0x11, 0x0A, 0x04], // V
    [0x11, 0x15, 0x15, 0x15, 0x0A], // W
    [0x11, 0x0A, 0x04, 0x0A, 0x11], // X
    [0x11, 0x0A, 0x04, 0x04, 0x04], // Y
    [0x1F, 0x02, 0x04, 0x08, 0x1F], // Z
    [0x0E, 0x08, 0x08, 0x08, 0x0E], // [
    [0x10, 0x08, 0x04, 0x02, 0x01], // backslash
    [0x0E, 0x02, 0x02, 0x02, 0x0E], // ]
    [0x04, 0x0A, 0x00, 0x00, 0x00], // ^
    [0x00, 0x00, 0x00, 0x00, 0x1F], // _
    [0x0A, 0x04, 0x00, 0x00, 0x00], // `
    [0x00, 0x0E, 0x11, 0x11, 0x0E], // a
    [0x10, 0x1E, 0x11, 0x11, 0x1E], // b
    [0x00, 0x0E, 0x10, 0x10, 0x0E], // c
    [0x01, 0x0F, 0x11, 0x11, 0x0F], // d
    [0x00, 0x0E, 0x11, 0x1F, 0x10], // e
    [0x08, 0x1E, 0x09, 0x09, 0x12], // f
    [0x00, 0x0E, 0x11, 0x0F, 0x01], // g
    [0x10, 0x1E, 0x11, 0x11, 0x11], // h
    [0x04, 0x00, 0x04, 0x04, 0x04], // i
    [0x02, 0x00, 0x02, 0x02, 0x0C], // j
    [0x10, 0x12, 0x1C, 0x12, 0x11], // k
    [0x04, 0x04, 0x04, 0x04, 0x06], // l
    [0x00, 0x1B, 0x15, 0x15, 0x15], // m
    [0x00, 0x1E, 0x11, 0x11, 0x11], // n
    [0x00, 0x0E, 0x11, 0x11, 0x0E], // o
    [0x00, 0x1E, 0x11, 0x1E, 0x10], // p
    [0x00, 0x0F, 0x11, 0x0F, 0x01], // q
    [0x00, 0x0E, 0x10, 0x10, 0x10], // r
    [0x00, 0x0F, 0x10, 0x0E, 0x01], // s
    [0x0C, 0x0C, 0x1E, 0x0C, 0x08], // t
    [0x00, 0x11, 0x11, 0x13, 0x0D], // u
    [0x00, 0x11, 0x11, 0x0A, 0x04], // v
    [0x00, 0x15, 0x15, 0x0A, 0x0A], // w
    [0x00, 0x0A, 0x04, 0x0A, 0x04], // x
    [0x00, 0x11, 0x0A, 0x04, 0x04], // y
    [0x00, 0x1F, 0x02, 0x04, 0x1F], // z
    [0x06, 0x08, 0x06, 0x08, 0x06], // {
    [0x04, 0x04, 0x00, 0x04, 0x04], // |
    [0x0C, 0x02, 0x0C, 0x02, 0x0C], // }
    [0x00, 0x0E, 0x00, 0x0E, 0x00], // ~
];

fn glyph_for(byte: u8) -> &'static [u8; GLYPH_W] {
    match byte {
        0x20..=0x7E => &FONT[(byte - 0x20) as usize],
        _ => &FONT[3], // '?' fallback
    }
}

/// Text occupies `chars * GLYPH_STEP - GLYPH_SCALE` pixels horizontally
/// and 14 vertically (fixed metrics, matching the 5x7 scaled glyphs).
fn text_pixel_width(text: &str) -> i64 {
    let chars = text.chars().count();
    if chars == 0 {
        0
    } else {
        (chars * GLYPH_STEP - GLYPH_SCALE) as i64
    }
}

/// Draw `text` at (x, y) top-left into the framebuffer, scaled 2x, in
/// white (matching the Windows flavor's white glyphs).
fn rasterize_bitmap_text(handle: i64, x: i64, y: i64, text: &str) {
    with_display(|x11| {
        with_slot(handle, |slot| {
            let width = slot.width as i64;
            let height = slot.height as i64;
            let mut pen_x = x;
            for ch in text.chars() {
                let byte = if (ch as u32) >= 0x20 && (ch as u32) <= 0x7E {
                    ch as u8
                } else {
                    b'?'
                };
                let glyph = glyph_for(byte);
                for (col, col_bits) in glyph.iter().enumerate() {
                    for row in 0..GLYPH_H {
                        if col_bits & (1 << row) == 0 {
                            continue;
                        }
                        // Scale each glyph pixel to GLYPH_SCALE x GLYPH_SCALE.
                        for sy in 0..GLYPH_SCALE {
                            for sx in 0..GLYPH_SCALE {
                                let px = pen_x + (col * GLYPH_SCALE + sx) as i64;
                                let py = y + (row * GLYPH_SCALE + sy) as i64;
                                if px >= 0 && px < width && py >= 0 && py < height {
                                    slot.framebuffer[(py * width + px) as usize] =
                                        crate::x11::bgra(0xFFFFFF);
                                }
                            }
                        }
                    }
                }
                pen_x += GLYPH_STEP as i64;
            }
        });
        let _ = x11;
    });
}

#[no_mangle]
pub unsafe extern "C" fn kd_draw_text(
    handle: i64,
    x: i64,
    y: i64,
    text: *const core::ffi::c_char,
) {
    if x < 0 || y < 0 {
        return;
    }
    rasterize_bitmap_text(handle, x, y, &read_string(text));
}

/// Blit the framebuffer now (the polling model: Kyro apps call this every
/// frame; X11 has no invalidate-and-wait).
#[no_mangle]
pub unsafe extern "C" fn kd_draw_present(handle: i64) {
    paint(handle);
}

/// Sleep so a frame lasts at least `ms` milliseconds. Zero is a no-op.
#[no_mangle]
pub unsafe extern "C" fn kd_frame_wait(ms: i64) {
    if ms <= 0 {
        return;
    }
    std::thread::sleep(std::time::Duration::from_millis(ms as u64));
}

/// Measure text in the embedded bitmap font (fixed metrics).
#[no_mangle]
pub unsafe extern "C" fn kd_text_width(handle: i64, text: *const core::ffi::c_char) -> i64 {
    let _ = handle;
    text_pixel_width(&read_string(text))
}

/// Read a one-way UTF-8 C string coming in from Kyro (same helper as the
/// Windows flavor's `window::read_string`).
fn read_string(pointer: *const core::ffi::c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    unsafe {
        let len = core::ffi::CStr::from_ptr(pointer).to_bytes().len();
        let bytes = std::slice::from_raw_parts(pointer as *const u8, len);
        String::from_utf8_lossy(bytes).into_owned()
    }
}
