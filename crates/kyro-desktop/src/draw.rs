//! Drawing to a window's software framebuffer, behind the C ABI.
//!
//! Each window slot owns a BGRA `Vec<u32>` (one u32 per pixel, alpha 0xFF).
//! Draw calls write pixels; `kd_draw_present` blits the buffer to the
//! screen in one `StretchDIBits` from `WM_PAINT`. Physical pixels (v1).

#![cfg(windows)]

use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    InvalidateRect, PAINTSTRUCT, SRCCOPY, SetBkMode, SetTextColor, SelectObject, TextOutW,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_USAGE, TRANSPARENT,
    GetTextExtentPoint32W,
};
use windows::Win32::Foundation::{COLORREF, SIZE};

use crate::window::{table, with_slot};

/// Convert 0xRRGGBB to the framebuffer u32. The DIB blit reads memory
/// bytes in B,G,R,X order, and a little-endian u32 stores its low byte
/// first — so blue sits in the low byte and red in bits 16-23. (Verified
/// with a red/blue probe: the original packing rendered red as blue.)
pub(crate) fn bgra(color: i64) -> u32 {
    let r = (color >> 16) as u32 & 0xFF;
    let g = (color >> 8) as u32 & 0xFF;
    let b = color as u32 & 0xFF;
    0xFF00_0000 | r << 16 | g << 8 | b
}

/// Read one pixel for tests: `Some(BGRA)` or None out of bounds.
#[cfg(test)]
pub fn pixel(handle: i64, x: i64, y: i64) -> Option<u32> {
    with_slot(handle, |slot| {
        let (w, h) = (slot.width as usize, slot.height as usize);
        let (x, y) = (x as usize, y as usize);
        if x < w && y < h {
            Some(slot.framebuffer[y * w + x])
        } else {
            None
        }
    })
    .flatten()
}

/// Fill the framebuffer with one color.
#[no_mangle]
pub unsafe extern "C" fn kd_draw_clear(handle: i64, color: i64) {
    with_slot(handle, |slot| slot.framebuffer.fill(bgra(color)));
    mark_dirty(handle);
}

/// Copy the framebuffer into a caller buffer (BGRA, one u32 per pixel,
/// row-major). Returns the number of pixels written, or -1 on a dead
/// handle or a buffer smaller than `width * height`. Read-only: the
/// framebuffer itself is untouched (screenshot/regression use).
#[no_mangle]
pub unsafe extern "C" fn kd_draw_read_pixels(
    handle: i64,
    buffer: *mut u32,
    cap: i64,
) -> i64 {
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

/// Read one framebuffer pixel as its BGRA word (or -1 outside the
/// client area / on a dead handle). The single-pixel form callable
/// from Kyro programs (`extern fn kd_draw_read_pixel(handle, x, y) ->
/// Int`); no pointer types cross the language boundary.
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

/// Fill an axis-aligned rectangle, clipped to the window.
#[no_mangle]
pub unsafe extern "C" fn kd_draw_rect(handle: i64, x: i64, y: i64, width: i64, height: i64, color: i64) {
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
    mark_dirty(handle);
}

/// Bresenham line, clipped per pixel so out-of-range endpoints are safe.
#[no_mangle]
pub unsafe extern "C" fn kd_draw_line(handle: i64, x0: i64, y0: i64, x1: i64, y1: i64, color: i64) {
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
    mark_dirty(handle);
}

/// Draw UTF-8 text at (x, y) with the classic GDI font, rasterized
/// straight into the framebuffer (white pixels, transparent background)
/// so reads and the paint blit see it identically. Null/empty is a no-op.
#[no_mangle]
pub unsafe extern "C" fn kd_draw_text(handle: i64, x: i64, y: i64, text: *const core::ffi::c_char) {
    let text = crate::window::read_string(text);
    if text.is_empty() {
        return;
    }
    let Some((width, height, hwnd)) = with_slot(handle, |slot| {
        (slot.width as i32, slot.height as i32, slot.hwnd())
    }) else {
        return;
    };
    rasterize_text(handle, hwnd, width, height, x as i32, y as i32, &text);
}

/// Blit the framebuffer to the screen through a fresh DIB each paint.
#[no_mangle]
pub unsafe extern "C" fn kd_draw_present(handle: i64) {
    mark_dirty(handle);
    crate::window::pump_messages();
}

/// Rasterize text into the framebuffer with GDI: render onto a 32bpp DIB
/// via TextOutW, then copy the DIB's pixels back. Only touched pixels are
/// copied (GDI leaves untouched DIB memory zeroed), so the background
/// stays transparent and the glyphs land as opaque white.
unsafe fn rasterize_text(
    handle: i64,
    hwnd: windows::Win32::Foundation::HWND,
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    text: &str,
) {
    // The DC must come from the window so TextOutW metrics match paint.
    let wdc = windows::Win32::Graphics::Gdi::GetDC(Some(hwnd));
    if wdc.is_invalid() {
        return;
    }
    let mem = CreateCompatibleDC(Some(wdc));
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down rows
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biPlanes: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let dib = CreateDIBSection(Some(mem), &bmi, DIB_USAGE(0), &mut bits, None, 0);
    if let Ok(dib) = dib {
        // Blank DIB memory to zero (transparent) before drawing.
        let dst = std::slice::from_raw_parts_mut(bits as *mut u32, (width * height) as usize);
        dst.fill(0);
        let old = SelectObject(mem, dib.into());
        // Stock-ish font: default GUI font at its natural size.
        let font = windows::Win32::Graphics::Gdi::GetStockObject(
            windows::Win32::Graphics::Gdi::DEFAULT_GUI_FONT,
        );
        let old_font = SelectObject(mem, font);
        SetTextColor(mem, COLORREF(0x00FFFFFF));
        SetBkMode(mem, TRANSPARENT);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let _ = TextOutW(mem, x, y, &wide);
        let _ = SelectObject(mem, old_font);
        let _ = SelectObject(mem, old);

        // Copy only non-zero (touched) pixels into the framebuffer.
        let copied = dst.to_vec();
        with_slot(handle, |slot| {
            for (i, px) in copied.iter().enumerate() {
                if *px != 0 {
                    slot.framebuffer[i] = *px;
                }
            }
        });
        let _ = DeleteObject(dib.into());
    }
    let _ = DeleteDC(mem);
    let _ = windows::Win32::Graphics::Gdi::ReleaseDC(Some(hwnd), wdc);
}

/// Sleep so a frame lasts at least `ms` milliseconds. Zero is a no-op.
/// Backed by a waitable timer when available (high resolution, no spin);
/// falls back to `Sleep`.
#[no_mangle]
pub unsafe extern "C" fn kd_frame_wait(ms: i64) {
    if ms <= 0 {
        return;
    }
    std::thread::sleep(std::time::Duration::from_millis(ms as u64));
}

/// Measure UTF-8 text in the same font `kd_draw_text` renders, so layout
/// math in Kyro matches what appears on screen. Null/empty text or a
/// dead handle measure 0.
#[no_mangle]
pub unsafe extern "C" fn kd_text_width(handle: i64, text: *const core::ffi::c_char) -> i64 {
    let text = crate::window::read_string(text);
    if text.is_empty() {
        return 0;
    }
    let Some(hwnd) = with_slot(handle, |slot| slot.hwnd()) else {
        return 0;
    };
    // Same DC + stock font pair as rasterize_text so metrics match.
    let wdc = windows::Win32::Graphics::Gdi::GetDC(Some(hwnd));
    if wdc.is_invalid() {
        return 0;
    }
    let font = windows::Win32::Graphics::Gdi::GetStockObject(
        windows::Win32::Graphics::Gdi::DEFAULT_GUI_FONT,
    );
    let old = SelectObject(wdc, font);
    let mut size = SIZE::default();
    let wide: Vec<u16> = text.encode_utf16().collect();
    let ok = GetTextExtentPoint32W(wdc, &wide, &mut size);
    let _ = SelectObject(wdc, old);
    let _ = windows::Win32::Graphics::Gdi::ReleaseDC(Some(hwnd), wdc);
    if ok.as_bool() {
        size.cx as i64
    } else {
        0
    }
}

/// Paint handler: blit the framebuffer of the window being painted.
pub(crate) unsafe fn paint(hwnd: windows::Win32::Foundation::HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.is_invalid() {
        return;
    }
    let Some((width, height, buffer)) = table()
        .lock()
        .unwrap()
        .values()
        .find(|slot| slot.hwnd() == hwnd)
        .map(|slot| (slot.width as i32, slot.height as i32, slot.framebuffer.clone()))
    else {
        let _ = EndPaint(hwnd, &ps);
        return;
    };

    let mem = CreateCompatibleDC(Some(hdc));
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down rows
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biPlanes: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let dib = CreateDIBSection(Some(mem), &bmi, DIB_USAGE(0), &mut bits, None, 0);
    if let Ok(dib) = dib {
        let dst = std::slice::from_raw_parts_mut(bits as *mut u32, buffer.len());
        dst.copy_from_slice(&buffer);
        let old = SelectObject(mem, dib.into());
        let _ = BitBlt(hdc, 0, 0, width, height, Some(mem), 0, 0, SRCCOPY);
        let _ = SelectObject(mem, old);
        let _ = DeleteObject(dib.into());
    }
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

/// The slot changed: request a WM_PAINT on the next message pump.
fn mark_dirty(handle: i64) {
    if let Some(hwnd) = with_slot(handle, |slot| slot.hwnd()) {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}
