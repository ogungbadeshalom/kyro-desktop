# Kyro Desktop

A native desktop application framework for the
[Kyro](https://github.com/ogungbadeshalom/kyro) language. No Electron, no
HTML/CSS/JS, no webview — real OS windows, real GPU/CPU rendering, real
native widgets, driven by Kyro programs.

- **Host crate** (`crates/kyro-desktop`): Rust, compiles to a static library
  (`kyro_desktop.lib`) exposing a small stable C ABI — window creation, an
  event pump, and drawing primitives.
- **Kyro side**: apps declare the host functions with `extern fn` and call
  them; the Kyro compiler resolves them at link time, the same way `printf`
  already links.
- **Design**: polling event model (Kyro has no closures or function
  pointers), framework objects cross the boundary as integer handles,
  strings cross one-way as `const char*`.
- **Performance-first**: startup, memory, and input latency are tracked
  from the first window; benchmarks against Electron and Tauri use the same
  methodology the Kyro compiler already uses.

Docs: [docs/architecture.md](docs/architecture.md) —
[docs/roadmap.md](docs/roadmap.md) —
[ADR-0001](docs/decisions/0001-c-abi-host-boundary.md) —
[ADR-0002](docs/decisions/0002-windows-rs-dependency.md).

Status: Phase 7 (performance and stability) complete — harness, leak
tests, and the Electron/Tauri comparison are published
(docs/benchmarks.md): a Kyro app opens a real window and renders at
~60 fps target with ~1400 fps uncapped headroom, starts in ~35 ms, and
soaks clean, against Tauri's ~19.7 MB webview working set and
Electron's ~262 MB. `examples/viewer` is the exit-criterion app.
Next: Phase 9 continues — a real Linux X11 backend now renders the
pixel core in CI (headless xvfb): windows, drawing, event polling, and
close all work on Linux; dialogs/clipboard/text are still stubs there.
Windows runs the full test suite; macOS ABI-checks. The language side
keeps growing for real apps: borrowed `&T` parameters (M36a) and file
I/O, environment, and time builtins (M37–M40: read_file/write_file/
append_file/file_exists/read_dir/env_get/remove_file/now_unix/
now_ms/sleep_ms) — the native runtime has POSIX flavors of the
time and directory helpers, so the same programs build on Linux.
The gallery example now includes a Kyro-side widget kit
(button/checkbox/label/text_input with click hit-testing and focus
handling) that runs identically on Windows and X11 — and its widget
functions take borrowed `&String` params, the first real-world use
of M36a borrows (widgets measure text, then draw it).
The compiler side (extern declarations in Kyro)
lives in the [kyro](https://github.com/ogungbadeshalom/kyro) repo.

## License

Dual-licensed under MIT or Apache-2.0, like Kyro.
