"""app/src/main/java/dev/peanuts/build/OtherApp.java: Prepare does not resume an unfinished build another app left beside the game files, whose
pack is in that app's Android/data folder (2026-12-15: a PermissionError at "Converting the game's code"); it starts its own. OtherAppJvmTest on the JVM,
skipped without a JDK."""
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
APP = REPO / 'app/src'
SRC = APP / 'main/java/dev/peanuts/build/OtherApp.java'
TEST = APP / 'jvmtest/java/dev/peanuts/build/OtherAppJvmTest.java'
PREPARE = APP / 'main/java/dev/peanuts/build/Prepare.java'


class Wiring(unittest.TestCase):
    def test_prepare_drops_another_apps_job_before_resuming(self):
        src = PREPARE.read_text(encoding='utf-8')
        check = src.index('OtherApp.foreign(otherPack.getPath(), c.getPackageName())')
        self.assertLess(check, src.index('long firstRead = existing == null'), 'the check comes right after the job is read, before anything uses it')
        self.assertIn('existing = null;', src[check:check + 600])


@unittest.skipUnless(shutil.which('javac') and shutil.which('java'), 'no JDK')
class Jvm(unittest.TestCase):
    def test_jvm(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            r = subprocess.run(['javac', '-Xlint:all', '-Werror', '-encoding', 'UTF-8', '-d', str(d / 'classes'), str(SRC), str(TEST)], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
            r = subprocess.run(['java', '-cp', str(d / 'classes'), 'dev.peanuts.build.OtherAppJvmTest'], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
            self.assertIn('ok', r.stdout)


if __name__ == '__main__':
    unittest.main()
