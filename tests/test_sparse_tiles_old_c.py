# SPDX-License-Identifier: GPL-3.0-only
"""The tiles of sparse images (rt-memory sparse_tiles) against the C of engine/gfx/vk_android/vka_sparse.c they were ported from (crates/rt-memory/tests/old_c)."""

import sys
import unittest

if __package__:
    from .native_tools import ROOT, c_host_lib, host_hal_lib, run_native
else:
    from native_tools import ROOT, c_host_lib, host_hal_lib, run_native


class TestSparseTilesOldC(unittest.TestCase):
    def test_same_slots_and_layout_as_the_old_c(self) -> None:
        # compare_sparse_tiles.c by its full path: run_native looks in tests/native
        run_native(str(ROOT / "crates/rt-memory/tests/old_c/compare_sparse_tiles.c"), "-O2", f"-I{ROOT / 'engine/include'}",
                   host_hal_lib(), "-lpthread", "-ldl", "-lm")


@unittest.skipUnless(sys.platform == "linux", "the replay host test uses Linux linker options")
class TestSparseQueue(unittest.TestCase):
    def test_sparse_queue(self) -> None:
        # Only the mock Vulkan calls in t_sparse are reached. Other replay
        # entry points in the static archive have no host in this test.
        lib = c_host_lib("rt-vk-backend")
        for mode in ([], ["-DTEST_SPARSE_TIMEOUT"]):
            run_native("t_sparse.c", *mode, "-O2", "-Iengine/include", "-Ithird_party/vulkan-headers/include",
                       lib, "-Wl,--gc-sections", "-Wl,--unresolved-symbols=ignore-all",
                       "-no-pie", "-lpthread", "-ldl", "-lm")


if __name__ == "__main__":
    unittest.main()
