# ADR-0001: The Kyro/Rust boundary is a stable C ABI

Date: 2026-12-21
Status: Accepted

## Context

Kyro Desktop is two programs meeting: Kyro apps (compiled by the kyro
compiler to native code) and a Rust host library that owns windows and
drawing. Kyro has no closures or function pointers, no references
(ADR-0005 in the kyro repo — value semantics only), and no heap contract
to lean on. Whatever boundary we pick must survive the language staying
that way.

## Decision

The host exposes a **small stable C ABI** of flat `kd_*` free functions.
Framework objects cross as integer handles backed by a host-side table;
strings cross one-way as UTF-8 `const char*`; events are **polled**, not
delivered by callback.

## Alternatives considered

- **Rust ABI (`extern "Rust"`) / direct symbol exposure of Rust types** —
  ties both sides to the same Rust toolchain versions, cannot express the
  handle model cleanly, and breaks the "stable" part of stable ABI.
- **Callback-based event delivery (Win32 WndProc style)** — needs function
  pointers in Kyro; rejected (language has none by design).
- **Kyro-side `unsafe`/raw pointer types** — rejected; Kyro has no pointer
  types and ADR-0005 rules out references.

## Consequences

- Both sides compile independently; only the ~30-function list is a
  contract, versioned by `kd_version()`.
- Everything is `Int`/`Float`/`Bool`/`const char*` — no structs by value,
  so no ABI padding questions.
- Polling means the app owns the loop; the host never calls into Kyro,
  keeping the boundary one-way.
