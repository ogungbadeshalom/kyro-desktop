//! Phase 7 profiling hooks: process-level counters for the bench harness
//! and soak tests. These cover the roadmap metrics that pure timing
//! cannot see — working-set memory and live GUI handle counts (leaks).

#![cfg(windows)]

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS};

/// Current-process pseudo-handle (works for the *Info/GuiResources calls).
fn pseudo() -> HANDLE {
    HANDLE(-1isize as *mut core::ffi::c_void)
}

/// Working set in KiB (Phase 7 memory metric). 0 if the query fails.
pub fn working_set_kib() -> u64 {
    unsafe {
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()).unwrap();
        // windows 0.101 wraps the BOOL in a Result (Err on failure).
        let ok = GetProcessMemoryInfo(pseudo(), &mut counters, size).is_ok();
        if ok {
            counters.WorkingSetSize as u64 / 1024
        } else {
            0
        }
    }
}

/// Live GDI object count (handle-leak soak metric).
pub fn gdi_objects() -> u32 {
    unsafe { GetGuiResources(pseudo(), GR_GDIOBJECTS) }
}

/// Live USER object count (window/font/brush leak soak metric).
pub fn user_objects() -> u32 {
    unsafe { GetGuiResources(pseudo(), GR_USEROBJECTS) }
}
