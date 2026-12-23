# Kyro Desktop — Benchmarks (Phase 7)

Methodology and first published numbers. All measurements from the
`prof` harness (`cargo run -p kyro-desktop --example prof [--release]`)
on the development machine (Windows 11, Rust 1.100, windows-rs 0.101),
December 2026.

## Metrics

| Metric | How measured |
|--------|--------------|
| Startup | `kd_window_create` -> `kd_window_show` -> first `kd_draw_present`, median of 10 |
| Frame time | 40 `kd_draw_rect` calls + `kd_draw_present`, 240x160 window, 100 frames, no pacing (median) |
| Poll cost | empty `kd_window_poll` (message pump + slot read), median and p95 of 200 |
| Memory | working set before/after a 200-window create/draw/destroy soak |
| Handles | GDI + USER object counts (GetGuiResources) across the same soak; any growth > 10 is a leak |

## Host numbers (Dec 2026)

| Metric | Debug | Release |
|--------|-------|---------|
| Startup to first present | ~35 ms | ~35 ms |
| Frame (40 rects + present, 240x160) | ~0.72 ms (~1400 fps uncapped) | ~0.81 ms (~1200 fps uncapped) |
| Empty poll | < 1 us | < 1 us |
| Soak memory delta (200 windows) | +288 KiB | +276 KiB |
| Soak handle delta | 0 GDI, -1 USER | 0 GDI, -1 USER |

Startup is dominated by Win32 window creation and first-paint
(`CreateWindowExW` + WM_PAINT round trip), not by library code. Uncapped
frame rate is far above the 60 fps target; real apps pace with
`kd_frame_wait(16)`. The soak delta is allocator noise (the slot
framebuffers are freed with the window); no handle growth.

## Stability results (same milestone)

- 50 create/destroy cycles: no USER-object growth (test)
- 25 draw-heavy windows (clear/rect/line/text/present): no GDI-object
  growth (test)
- Double destroy, use-after-destroy across the full ABI surface, and
  close-then-recreate x3: all safe, no crash (tests)
- Regression found and fixed by the harness itself: `kd_draw_rect` on a
  rect entirely right of / below the client area panicked on
  `(x1 - x0) as usize` underflow (and a start-index overflow on tiny
  windows). Both clipping paths now clamp against `x0`/`y0`; pinned by
  `rect_entirely_right_of_client_is_safe`.

## Comparison vs Electron and Tauri (Phase 7b, Dec 2026)

Same machine, same day, minimal empty-window app per framework
(240x160 window). Electron 45.8.2 (`about:blank` window, marks via its
own JS timers + process sampling). Tauri 2 (release, `WebviewWindowBuilder`,
`visible(false)` + `show()`; working set sampled externally). Kyro
numbers from the tables above. Startup definitions differ slightly:
kyro measures in-process create->present; Electron/Tauri marks are
framework events observed from outside the process.

| Metric | kyro-desktop (native) | Tauri 2 (release) | Electron 45.8.2 |
|--------|-----------------------|-------------------|-----------------|
| Steady working set, 1 window | single-digit MB (slot framebuffer only) | ~19.7 MB (median of 5) | ~262 MB across 4 processes |
| Runtime on disk | one small DLL | 8.0 MB exe + system WebView2 | 357.7 MB dist |
| Frame pacing | uncapped (~0.75 ms/frame at 240x160) | vsync-capped | vsync-capped (16.66 ms measured) |
| Startup shape | ~35 ms to first present (in-process) | ~40 ms process spawn + webview init | ~155-240 ms app-ready, ~460-700 ms window shown |
| Handle leaks (soak) | clean (0 GDI, -1 USER over 200 windows) | not measured | not measured |

Reading: the two webview stacks carry a browser runtime, so they cost
roughly an order of magnitude more memory and (for Electron) disk, and
neither can render faster than the compositor's vsync. kyro-desktop's
advantage is structural: no HTML/CSS/JS runtime, direct GDI writes, and
an uncapped present for apps that want to pace themselves. The honest
comparison for real apps is feature-for-feature, not empty-window;
these numbers bound the floor cost of each stack.
