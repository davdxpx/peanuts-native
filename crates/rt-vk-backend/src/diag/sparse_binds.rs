// SPDX-License-Identifier: GPL-3.0-only
//! Pending Vulkan sparse buffer bindings, including those retained after a failed submit.

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Bind {
    pub offset: u64,
    pub size: u64,
    pub memory: u64,
    pub at: u64,
    pub flags: u32,
}

pub(super) fn forget_memory(buffers: &mut [(u64, usize, Bind)], memory: u64) {
    for (_, _, b) in buffers {
        if b.memory == memory {
            (b.memory, b.at) = (0, 0);
        }
    }
}

#[test]
fn forget_memory_unbinds_only_the_released_ranges() {
    let bind = |offset, memory, at| Bind {
        offset,
        size: 65536,
        memory,
        at,
        flags: 0,
    };
    let other = bind(65536, 8, 65536);
    let mut queued = [
        (1, 0, bind(0, 7, 65536)),
        (1, 1, other),
        (2, 2, bind(65536, 7, 131072)),
    ];
    forget_memory(&mut queued, 7);
    assert_eq!(
        queued,
        [
            (1, 0, bind(0, 0, 0)),
            (1, 1, other),
            (2, 2, bind(65536, 0, 0))
        ]
    );
}
