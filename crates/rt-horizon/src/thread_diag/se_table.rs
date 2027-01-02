// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! Leaf mutex-protected SystemEvent binding table moved from `engine/host/hle_thread.c`.
//!
//! Lock order: C's `G` -> `SE_TABLE` (nothing acquires `G` or calls back into C under this lock).

use std::sync::Mutex;

pub const MAX_SE_BINDINGS: usize = 512;

#[derive(Clone, Copy)]
struct SeEntry {
    ev: usize,
    wh: u32,
    id: u64,
}

struct SeTable {
    entries: [SeEntry; MAX_SE_BINDINGS],
    len: usize,
    next_id: u64,
}

impl SeTable {
    const fn new() -> Self {
        Self {
            entries: [SeEntry {
                ev: 0,
                wh: 0,
                id: 0,
            }; MAX_SE_BINDINGS],
            len: 0,
            next_id: 1,
        }
    }

    fn find(&self, ev: usize) -> u32 {
        for e in &self.entries[..self.len] {
            if e.ev == ev {
                return e.wh;
            }
        }
        0
    }

    fn bind(&mut self, ev: usize, wh: u32) -> bool {
        if self.len >= MAX_SE_BINDINGS {
            return false;
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.entries[self.len] = SeEntry { ev, wh, id };
        self.len += 1;
        true
    }

    fn unbind_by_wh(&mut self, wh: u32) {
        let mut i = 0;
        while i < self.len {
            if self.entries[i].wh == wh {
                self.len -= 1;
                self.entries[i] = self.entries[self.len];
            } else {
                i += 1;
            }
        }
    }

    fn binding_of(&self, ev: usize) -> u64 {
        for e in &self.entries[..self.len] {
            if e.ev == ev {
                return e.id;
            }
        }
        0
    }

    fn wh_for_binding(&self, binding: u64) -> u32 {
        for e in &self.entries[..self.len] {
            if e.id == binding {
                return e.wh;
            }
        }
        0
    }
}

static SE_TABLE: Mutex<SeTable> = Mutex::new(SeTable::new());

fn lock_table() -> std::sync::MutexGuard<'static, SeTable> {
    match SE_TABLE.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub fn find(ev: usize) -> u32 {
    lock_table().find(ev)
}

pub fn bind(ev: usize, wh: u32) -> bool {
    lock_table().bind(ev, wh)
}

pub fn unbind_by_wh(wh: u32) {
    lock_table().unbind_by_wh(wh);
}

pub fn binding_of(ev: usize) -> u64 {
    lock_table().binding_of(ev)
}

pub fn wh_for_binding(binding: u64) -> u32 {
    lock_table().wh_for_binding(binding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_find_unbind_and_monotonic_ids() {
        let mut t = SeTable::new();
        assert_eq!(t.find(0x1000), 0);
        assert!(t.bind(0x1000, 0x1002));
        assert!(t.bind(0x2000, 0x1003));
        assert_eq!(t.find(0x1000), 0x1002);
        let id1 = t.binding_of(0x1000);
        let id2 = t.binding_of(0x2000);
        assert_eq!(id1, 1);
        assert_eq!(id2, 2);
        assert_eq!(t.wh_for_binding(id1), 0x1002);

        // Unbind removes entry and preserves monotonic IDs across address/handle reuse.
        t.unbind_by_wh(0x1002);
        assert_eq!(t.find(0x1000), 0);
        assert_eq!(t.wh_for_binding(id1), 0);
        assert_eq!(t.find(0x2000), 0x1003);

        assert!(t.bind(0x1000, 0x1002));
        let id3 = t.binding_of(0x1000);
        assert_eq!(id3, 3);
        assert_eq!(t.wh_for_binding(id1), 0);
        assert_eq!(t.wh_for_binding(id3), 0x1002);
    }

    #[test]
    fn unbind_removes_multiple_entries_with_same_handle() {
        let mut t = SeTable::new();
        assert!(t.bind(0x1000, 0x1010));
        assert!(t.bind(0x2000, 0x1010));
        assert!(t.bind(0x3000, 0x1020));
        t.unbind_by_wh(0x1010);
        assert_eq!(t.len, 1);
        assert_eq!(t.find(0x3000), 0x1020);
    }

    #[test]
    fn rejects_bind_when_full() {
        let mut t = SeTable::new();
        for i in 0..MAX_SE_BINDINGS {
            assert!(t.bind(i + 1, (i + 0x1000) as u32));
        }
        assert!(!t.bind(0x9999, 0x2000));
    }
}
