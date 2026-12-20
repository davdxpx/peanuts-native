#!/usr/bin/env python3
# A file lives in packer/ or in tools/, never in both: the app's tools.zip takes packer/*.py, so a dev tool left or put back in packer/ (a
# conflict resolved by adding the old file again) would ship with the app and nothing else would fail.
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]


class Folders(unittest.TestCase):
    def test_no_file_name_in_both(self):
        packer = {p.name for p in (REPO / 'packer').iterdir() if p.is_file() and p.name != 'README.md'}   # each folder has its own README
        tools = {p.name for p in (REPO / 'tools').iterdir() if p.is_file() and p.name != 'README.md'}
        self.assertEqual(sorted(packer & tools), [], 'in packer/ and in tools/: keep the one in tools/ and git rm the one in packer/')


if __name__ == '__main__':
    unittest.main()
