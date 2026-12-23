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

Status: Phase 7 (performance and stability) in progress, harness and
leak tests done - a Kyro app opens a real window and renders at ~60 fps
(Phase 2), lays out components with buttons and text input (Phases
3-5), and reads files via the native open-file dialog and the clipboard
(Phase 6); `examples/viewer` is the exit-criterion app. The Phase 7
profiling harness (`examples/prof.rs`) measured ~35 ms startup to first
present, ~1400 fps uncapped frame rate, and a leak-clean 200-window
soak (docs/benchmarks.md); a rect-clipping panic it found is fixed.
Next: Phase 7b (benchmarks vs Electron/Tauri). The compiler side
(extern declarations in Kyro) lives in the
[kyro](https://github.com/ogungbadeshalom/kyro) repo.

## License

Dual-licensed under MIT or Apache-2.0, like Kyro.
