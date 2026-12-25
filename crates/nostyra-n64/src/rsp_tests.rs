//! Instructions of the RSP that games use seldom.

use crate::rsp_core::Core;
use crate::rsp_op::decode;

/// Each half of a register comes back as it was stored.
#[test]
fn the_loads_of_every_fourth_byte_undo_the_stores() {
    for half in [0, 4] {
        let mut core = Core::new();
        core.r[1] = 0x100;
        core.vector.v[1] = std::array::from_fn(|n| (n as u16 + 1) << 7);
        let element = (half as u32 * 2) << 7;
        let store = 0xE800_0000 | 1 << 21 | 1 << 16 | 9 << 11 | element;
        let load = 0xC800_0000 | 1 << 21 | 2 << 16 | 9 << 11 | element;
        core.run(&[decode(store, 0), decode(load, 0)]);
        let lanes = half..half + 4;
        assert_eq!(core.vector.v[2][lanes.clone()], core.vector.v[1][lanes]);
    }
}
