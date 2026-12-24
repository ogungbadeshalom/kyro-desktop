# Kyro Desktop — Roadmap

Ten phases. Each phase ends with a green test suite, a working build, and
documented decisions. Phase 0 is the critical path: nothing else starts
until Kyro can call one C function from this library.

## Phase 0 — FFI (compiler side lives in the kyro repo)

- [x] `extern fn` declarations in Kyro: parser, checker (E0954-class codes),
      IR lowering, LLVM `declare` emission, link step including
      `kyro_desktop.lib`.
- [x] `kyro-desktop` compiles to a static library with at least one trivial
      exported function (`kd_version() -> Int`).
- [x] End-to-end test: a Kyro program calls `kd_version`, gets the right
      number, prints it.
- Exit criteria: the existing kyro suite stays green (281+ tests); the new
  FFI tests pass on the both-repo integration path. **Met** (kyro repo at
  293 tests; `kyro run` fails cleanly on extern programs; E0802 when the
  host library is missing).

## Phase 1 — First window

- [x] `kd_window_create(title, w, h) -> Int`, `kd_window_show`,
      `kd_window_destroy`, `kd_window_poll(handle) -> Int`,
      `kd_window_should_close`.
- [x] Win32 implementation behind the platform-neutral ABI; handle table.
- [x] `examples/window/main.kyro`: create, show, pump events until close.
- Exit criteria: ~40-line Kyro app opens a real window and closes cleanly
  (**met** — X-button close verified end-to-end via `kyro build`);
  startup time and memory baseline recorded (**deferred to Phase 2**,
  where the benchmark harness lands).

## Phase 2 — Rendering foundation (GDI)

- [x] `kd_draw_clear`, `kd_draw_rect`, `kd_draw_line`, `kd_draw_text`,
      `kd_draw_present` (present = mark dirty + pump so the frame lands
      inside the call), `kd_frame_wait` for frame pacing,
      `kd_event_int` for polled event coordinates.
- [x] Paint driven by the event pump: `WM_PAINT` blits the DIB framebuffer
      with SRCCOPY; draw calls write straight into the framebuffer and
      invalidate. (Resize handling deferred to Phase 3, with layout.)
- [x] Hex integer literals (`0x101820`) in the Kyro compiler — needed for
      colors; lexer E0103 on bare `0x`, parser hex-aware.
- [x] `examples/paint/main.kyro`: three bouncing rects, text label,
      divider, click counting, ~60 fps pacing.
- Exit criteria: animated rectangles at a stable frame rate (**met** —
  verified end-to-end via `kyro build` + screenshot frames); input latency
  measured (**deferred to Phase 7**, with the profiling harness).

## Phase 3 — Layout

- [x] Text measurement (`kd_text_width`) and resize handling
      (WM_SIZE resizes the framebuffer; `kd_window_size` reports it) —
      no Kyro structs cross the boundary.
- [x] Measure/arrange primitives exposed over the ABI (layout math
      happens in Kyro, rendering in the host).
- Exit criteria: a box-in-box layout example positions correctly under
      resize. Verified with `examples/layout` in the kyro repo.

## Phase 4 — Components

- [x] Button, label, panel as Kyro-level components built on draw calls;
      hit-testing via polled mouse events.
- Exit criteria: clickable button example with hover/press states.
      **Met** — `examples/button` in the kyro repo, verified by
      screenshot (hover lighter, press darker).

## Phase 5 — Styling and interaction

- [x] Color helpers: colors are plain 0xRRGGBB ints, so channel math
      (`shade`) lives in Kyro — no ABI surface needed. Keyboard focus:
      `kd_window_focus(handle) -> Bool` backed by WM_SETFOCUS/
      WM_KILLFOCUS tracking.
- [x] Keyboard input: WM_CHAR becomes poll tag 5 with the character
      code on `kd_event_int(handle, 2)`. Characters queue (fast typing
      never drops a keystroke); mouse events still coalesce.
- [x] Color-correctness fix: the framebuffer packing was R/B-swapped on
      screen (found with a red/blue probe example; earlier phases had
      only verified brightness changes, which a swap survives). Unit
      tests now pin asymmetric red/blue round-trips.
- Exit criteria: styled form example (labels, text input via polled
      keys, button). **Met** — `examples/form` in the kyro repo: click
      to focus the field, type (chars append via `chr`), backspace
      clears, Submit button with hover/press/submitted states; the
      entered value prints at close. Verified end-to-end via
      `kyro build` + synthetic-message screenshots.

## Phase 6 — Native OS integration

- [x] Strings out of the host: the ABI's borrowed-pointer-return pattern
      (ADR-0001 amendment). `extern fn ... -> String` is legal Kyro; the
      native call site copies the host's pointer at once
      (`kyro_str_copy`), so Kyro never holds host memory.
- [x] File dialogs (`kd_file_open` → native GetOpenFileName, path in the
      slot cache), file reading (`kd_file_read` splits into cached lines
      host-side — Kyro has no substring yet; `kd_slot_line`,
      `kd_slot_line_count`, `kd_slot_text` fetch), clipboard
      (`kd_clipboard_has_text/read/write`), system colors
      (`kd_system_color`: face, document background, caption, selection,
      hover, text), message boxes (`kd_alert`).
- [x] Compiler: extern-returning-String support across semantics, IR
      validation, and codegen (call the host, then copy) with native
      round-trip tests; host slot cache with borrowed-pointer fetch.
- Exit criteria: open-file dialog feeding a Kyro text viewer. **Met** —
      `examples/viewer` in the kyro repo: Open button pops the real
      native dialog, picking a file draws its lines; verified end-to-end
      via `kyro build` + synthetic-message automation (dialog screenshot
      and loaded viewer captured).

## Phase 7 — Performance and stability

- [x] Profiling harness (`crates/kyro-desktop/examples/prof.rs` +
      `src/prof.rs` counters): startup to first present, frame time,
      poll cost, working-set memory, GDI/USER handle soak. Methodology
      and first numbers in `docs/benchmarks.md`.
- [x] Stability: handle-leak tests (GetGuiResources across create /
      draw / destroy soaks), double-destroy and use-after-destroy
      safety across the ABI surface, close-then-recreate round trips.
      Regression found and fixed: `kd_draw_rect` panicked on rects
      entirely right of / below the client area (clip underflow).
- [x] Benchmarks vs Electron and Tauri with the documented methodology
      (7b): minimal empty-window apps on the same machine. Comparison
      table and reading in `docs/benchmarks.md` — Tauri ~19.7 MB
      working set / 8 MB exe, Electron ~262 MB / 357.7 MB dist, both
      vsync-capped; kyro-desktop single-digit MB and uncapped frames.
- Exit criteria: published comparison table; no leaks under soak.
  **Done: leaks none (soak clean), comparison table published.**

## Phase 8 - Tooling

- [x] `kyro new --desktop` template — delivered in the kyro repo's CLI
      (2026-12-23): scaffolds a windowed app (kd_* externs, event loop,
      animated draw), passes `kyro check`, and `kyro build` links it
      against the kyro-desktop host library into a native exe.
- [x] Hot-reload-friendly dev loop — delivered in the kyro repo's CLI
      (2026-12-23): `kyro dev <file.kyro>` builds, runs, and watches the
      entry's directory; any save rebuilds and relaunches, and a failed
      build keeps the watcher alive. Screenshot-based regression tests
      still open (needs a host pixel-read API).
- [x] Pixel-read ABI + deterministic checksum regression (8c, in the
      host): `kd_draw_read_pixel(handle, x, y) -> i64` (BGRA word or -1)
      and `kd_draw_read_pixels` (bulk) read the software framebuffer
      directly — headless, no image files. A Kyro program draws a fixed
      scene, sums the pixel words, and prints the total; the kyro repo's
      native test asserts the exact checksum (394 tests). Host tests
      29 green (roundtrip, bounds, dead handle).

## Language side benefits desktop apps (M36a, 2026-12-23)

- [x] Borrowed parameters (`&T`) shipped in the kyro repo: `fn
      tick(w: &Window)`-style read-only parameters across the host ABI
      skip the per-call string/array copies entirely. For desktop apps
      this means hot loops that pass strings/arrays to user functions
      (UI text, status lines, item lists) no longer pay the ~220–250 ns
      boundary copy per call — the borrowed string-pass bench runs 2.7×
      faster. Checked statically (E0905/E0906).

## Phase 9 — Cross-platform

- [x] Linux compile scaffolding (9a, 2026-12-23): the `windows`
      dependency is target-gated, all four platform modules are
      `#[cfg(windows)]`, and a stub backend (`src/stubs.rs`, same 28
      `kd_*` symbols, conservative returns) makes the crate type-check
      on Linux (`cargo check --target x86_64-unknown-linux-gnu` clean).
      CI added (`.github/workflows/ci.yml`): windows-latest builds +
      tests fully; ubuntu-latest `cargo check`s with the stub ABI so
      symbol drift is caught. Real rendering/GDI stays Windows-only —
      real Linux/macOS backends behind the same ABI are the remaining
      work; macOS not yet checked.
- [x] Language-side Linux portability (9a, 2026-12-23): the kyro repo's
      CI linux job runs the full portable test subset green — the native
      codegen pipeline needed three fixes: Win32 runtime helpers
      (time/read_dir) split behind cfg, `-lm` + `-no-pie` on Linux
      links, and `lld` (not `lld-link`) for ReleaseLto. Windows jobs run
      the complete suite incl. native + host-library extern tests.
- [x] Linux (X11) windowing/drawing backend behind the same ABI (9b):
      pixel core (clear/rect/line/read_pixel/read_pixels/present) via
      x11rb pure-Rust X client; event loop (close/mouse/key/focus/resize)
      in kd_window_poll; framebuffer model identical to Windows so
      checksum-style tests work unchanged. OS integrations (dialogs,
      clipboard, text) remain stubs on Linux for now. CI: the ubuntu job
      runs the backend headless under xvfb. macOS stays stub-checked.
- Exit criteria: the window example builds and runs unchanged on all three
      platforms. **Linux pixel core runs in CI (xvfb); Windows full;
      macOS ABI-check only.**

Deferred until the phases above land: GPU renderer swap (D2D), text
shaping/complex scripts, accessibility tree, multi-window, threads.
