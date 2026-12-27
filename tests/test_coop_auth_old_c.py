# SPDX-License-Identifier: GPL-3.0-only
"""Internet co-op's room code and message authentication of rt-horizon (coop_auth) against the C of
engine/peanuts/coop/coop_auth.c they were ported from (crates/rt-horizon/tests/old_c)."""

import unittest

if __package__:
    from .native_tools import ROOT, host_hal_lib, run_native
else:
    from native_tools import ROOT, host_hal_lib, run_native


class TestCoopAuthOldC(unittest.TestCase):
    def test_same_crypto_room_codes_and_replay_window_as_the_old_c(self) -> None:
        # compare_coop_auth.c by its full path: run_native looks in tests/native
        run_native(
            str(ROOT / "crates/rt-horizon/tests/old_c/compare_coop_auth.c"),
            "-O2",
            f"-I{ROOT / 'engine/include'}",
            host_hal_lib(),
            "-lpthread",
            "-ldl",
            "-lm",
        )


if __name__ == "__main__":
    unittest.main()
