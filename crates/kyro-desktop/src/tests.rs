//! ABI surface tests: the exported functions must exist with the right
//! signatures and stable values.

use crate::KD_ABI_VERSION;

#[test]
fn kd_version_matches_the_abi_constant() {
    assert_eq!(crate::kd_version(), KD_ABI_VERSION);
    assert_eq!(KD_ABI_VERSION, 1);
}

#[test]
fn window_handles_are_distinct_and_destroyed() {
    // Two windows get two different handles; destroying one releases it.
    let a = unsafe { crate::kd_window_create(c"first".as_ptr(), 100, 100) };
    let b = unsafe { crate::kd_window_create(c"second".as_ptr(), 100, 100) };
    assert_ne!(a, 0, "create must return a nonzero handle");
    assert_ne!(a, b, "handles must be distinct");

    unsafe { crate::kd_window_show(a) };
    // A window that was never closed reports not-closed; after destroy
    // the handle is dead.
    assert!(!unsafe { crate::kd_window_should_close(a) });
    unsafe { crate::kd_window_destroy(a) };

    // The event pump on a destroyed window reports 0 (no events) rather
    // than crashing.
    assert_eq!(unsafe { crate::kd_window_poll(a) }, 0);

    // Closing the second window sets its should_close flag.
    unsafe { crate::kd_window_request_close(b) };
    assert!(unsafe { crate::kd_window_should_close(b) });
    unsafe { crate::kd_window_destroy(b) };
}
