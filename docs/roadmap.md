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

- [ ] `kd_draw_clear`, `kd_draw_rect`, `kd_draw_line`, `kd_draw_text`,
      `kd_draw_present` (swap/present semantics).
- [ ] Paint driven by the event pump; resize handling.
- Exit criteria: animated rectangles at a stable frame rate; input latency
  measured (keydown -> pixel change).

## Phase 3 — Layout

- [ ] Measure/arrange primitives exposed over the ABI (no Kyro structs
      crossing the boundary — layout math happens in Kyro, rendering in the
      host).
- Exit criteria: a box-in-box layout example positions correctly under
      resize.

## Phase 4 — Components

- [ ] Button, label, panel as Kyro-level components built on draw calls;
      hit-testing via polled mouse events.
- Exit criteria: clickable button example with hover/press states.

## Phase 5 — Styling and interaction

- [ ] Color/pen/brush helpers over the ABI; keyboard focus tracking.
- Exit criteria: styled form example (labels, text input via polled keys,
      button).

## Phase 6 — Native OS integration

- [ ] File dialogs, clipboard, system colors, high-DPI awareness.
- Exit criteria: open-file dialog feeding a Kyro text viewer.

## Phase 7 — Performance and stability

- [ ] Profiling harness (startup, memory, frame time, input latency);
      benchmarks vs Electron and Tauri with the documented methodology;
      crash-free close/resume; handle-leak tests.
- Exit criteria: published comparison table; no leaks under soak.

## Phase 8 — Tooling

- [ ] `kyro new --desktop` template; hot-reload-friendly dev loop;
      screenshot-based regression tests.

## Phase 9 — Cross-platform

- [ ] Linux (X11/Wayland) and macOS backends behind the same ABI;
      per-platform CI.
- Exit criteria: the window example builds and runs unchanged on all three
      platforms.

Deferred until the phases above land: GPU renderer swap (D2D), text
shaping/complex scripts, accessibility tree, multi-window, threads.
