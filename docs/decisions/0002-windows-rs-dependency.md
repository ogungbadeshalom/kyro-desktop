# ADR-0002: Windows implementation via `windows-rs`

Date: 2026-12-21
Status: Accepted (Phase 0/1 scope)

## Context

The host needs Win32 (window registration, message pump, GDI drawing).
Options: raw `extern "system"` declarations, the `winapi` crate, Microsoft's
`windows-rs` crate, or a C shim compiled separately.

## Decision

Use Microsoft's official **`windows-rs`** crate (feature-gated: Win32_Foundation,
Win32_UI_WindowsAndMessaging, Win32_Graphics_Gdi first). License MIT/Apache —
compatible with this repo's dual license.

## Why

- Generated directly from Windows metadata; maintained by Microsoft — the
  raw-declaration and `winapi` paths are community-maintained snapshots of
  the same surface.
- Feature gates keep compile times bounded; unused Win32 surface never
  compiles in.
- The C ABI boundary (ADR-0001) keeps `windows-rs` types **entirely inside**
  the crate: no Windows type ever crosses to Kyro.

## Consequences

- First external dependency for a Kyro-family crate. The kyro repo's
  ADR-0002 ("zero external crates") applies to the compiler; this repo is
  the host and starts with windows-rs from day one.
- Cross-platform phases later add sibling platform modules behind the same
  ABI; `windows-rs` stays Windows-only.
