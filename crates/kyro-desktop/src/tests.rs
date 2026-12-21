//! ABI surface tests: the exported functions must exist with the right
//! signatures and stable values.

use crate::KD_ABI_VERSION;

#[test]
fn kd_version_matches_the_abi_constant() {
    assert_eq!(unsafe { crate::kd_version() }, KD_ABI_VERSION);
    assert_eq!(KD_ABI_VERSION, 1);
}
