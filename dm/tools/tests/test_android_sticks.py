"""The on-screen sticks' modes (TouchControls.java, StickFloat.java with android/app/src/jvmtest's StickFloatJvmTest), each stick its own from the layout: Fixed,
Floating (a touch near a stick takes it where it lands, the host's own hit test first), Hidden (each stick takes its half of the view) or, for the right stick,
Swipe (the finger's movement tilts it). The JVM part is skipped without a JDK."""
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
JAVA = REPO / 'android/app/src/main/java/dev/peanuts/app'
TESTS = REPO / 'android/app/src/jvmtest/java/dev/peanuts/app'


class Wiring(unittest.TestCase):
    def test_each_stick_its_mode_from_the_layout(self):
        t = (JAVA / 'TouchControls.java').read_text(encoding='utf-8')
        # the mode is the layout's (a screen without one: Settings' Left stick / Right stick); only a stick that is not Fixed is parked for the host
        self.assertIn('smode[right ? 1 : 0] = StickFloat.mode(gm != null ? gm : c.mode);', t)   # a game's own Left / Right stick (its page) over its layout's
        self.assertIn('if (!placed) c.mode = stickMode(getContext(), right);', t)
        self.assertIn('(kind[i] == STICK && smode[stick[i]] != StickFloat.FIXED ? PARK : 0)', t)
        # Swipe: the movement since the last event, back to the centre once the finger rests
        self.assertIn('StickFloat.swipe(x - swX[s], y - swY[s], floatR[s], swipeSens)', t)
        self.assertIn('postDelayed(rest[s], StickFloat.SWIPE_REST_MS)', t)


@unittest.skipUnless(shutil.which('javac') and shutil.which('java'), 'no JDK')
class SticksJvm(unittest.TestCase):
    def test_pick(self):
        with tempfile.TemporaryDirectory() as d:
            c = subprocess.run(['javac', '-Xlint:all', '-Werror', '-encoding', 'UTF-8', '-d', d, str(JAVA / 'StickFloat.java'), str(TESTS / 'StickFloatJvmTest.java')],
                               capture_output=True, text=True)
            self.assertEqual(c.returncode, 0, c.stderr)
            r = subprocess.run(['java', '-cp', d, 'dev.peanuts.app.StickFloatJvmTest'], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(r.stdout.strip(), 'ok')


if __name__ == '__main__':
    unittest.main()
