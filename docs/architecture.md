# Kyro Desktop — Architecture

The desktop framework is a **Rust host library with a stable C ABI**, called
from Kyro programs through `extern fn` declarations. Kyro owns the language
and the compiler pipeline; this repo owns everything behind the window.

## Layers

```text
+----------------------------------------------------------+
| Kyro application (examples/window/main.kyro)             |
|   extern fn kd_window_create(...) -> Int                 |
+----------------------------------------------------------+
| Kyro compiler (separate repo)                            |
|   lex -> parse -> check -> IR -> textual LLVM IR -> clang |
|   extern decls become LLVM `declare`s;                   |
|   link step adds kyro_desktop.lib                        |
+----------------------------------------------------------+
| kyro-desktop (this repo)                                 |
|   C ABI surface (~30 functions, stable)                  |
|   window manager | event pump | renderer | (later) OS    |
|   Windows implementation: windows-rs                     |
+----------------------------------------------------------+
| Win32 (windowing, GDI/D2D)                               |
+----------------------------------------------------------+
```

## The boundary (ADR-0001)

The Kyro side and the Rust host meet at a **small stable C ABI**:

- **Functions are flat** — `kd_*` free functions, no vtables, no structs
  crossing by value. Every parameter and result is `Int`, `Float`, `Bool`,
  or `const char*`.
- **Framework objects are integer handles** (`kd_window_create` returns a
  `WindowId: Int`; every call takes it back). The Rust side keeps the real
  object in a table. Handles are never reused.
- **Strings cross one-way** (Kyro -> host) as UTF-8 `const char*`. Since
  Phase 6, the host can also return borrowed `const char*` (file paths,
  clipboard text, slot text); the Kyro call site copies the pointer at
  once (`kyro_str_copy`), so Kyro never holds host memory.
- **Polling, not callbacks** — Kyro has no closures or function pointers.
  `kd_window_poll` returns an event record as a small set of out-parameters
  / a status Int the app switches on.

## Renderer

Phase 2 ships a **GDI renderer** (present through the window DC):
rectangles, lines, text, color — drawn into a per-window 32bpp DIB
framebuffer; `WM_PAINT` blits it with SRCCOPY. Direct2D (GPU compositing)
comes later **behind the same ABI** — draw calls are backend-agnostic on
the Kyro side, so switching renderers never changes Kyro code.

## Why not the alternatives

- **Electron/Tauri-style web stack**: rejected by the project charter —
  Kyro Desktop is native by definition; the point is the performance gap.
- **Callbacks into Kyro** (Win32-style WndProc into the language): Kyro has
  no function pointers or closures; adding them for this would violate the
  language's value-semantics design. Polling keeps the boundary one-way.
- **Exposing Rust types across the ABI**: C ABI or nothing; opaque handles
  keep both sides independently compilable.

## Platform isolation

All `windows-rs` usage lives in `crates/kyro-desktop/src/win/`; the C ABI
surface and the handle table are platform-neutral. The cross-platform
phases (Linux/macOS) add sibling modules, not a rewrite.

## Relationship to the Kyro compiler

Additive only: Kyro gains `extern fn` declarations (parse -> check -> IR ->
LLVM `declare`), and `kyro build` links `kyro_desktop.lib`. No existing
compiler stage changes behavior; the full existing suite must stay green
at every step.
