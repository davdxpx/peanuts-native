"""A build's progress bar that is built again (the Builds page at each step, a game's page drawn again) shows where the build is at once and moves from
there; it ran up from 0 each time. Home's and the bottom screen's bars did so already (their fresh)."""
import unittest
from pathlib import Path

UI = Path(__file__).resolve().parents[2] / 'android/app/src/main/java/dev/peanuts/ui'


class Bars(unittest.TestCase):
    def test_a_new_bar_shows_its_value(self):
        for name, bar in (('BuildsPage.java', 'nowBar'), ('GameSheet.java', 'liveBar')):
            java = (UI / name).read_text(encoding='utf-8')
            self.assertIn(f'Motion.progress({bar}, Math.max(0, Math.min(100, n.percent)), {bar}.getTag() == null);', java, name)
            self.assertIn(f'{bar}.setTag(Boolean.TRUE);', java, name)
            self.assertNotIn(f'{bar}.setTag(', java.replace(f'{bar}.setTag(Boolean.TRUE);', ''), name)   # nothing else uses the tag

    def test_the_others_already_did(self):
        self.assertIn('Motion.progress(buildBar, b.percent, fresh);', (UI / 'Library.java').read_text(encoding='utf-8'))
        self.assertIn('if (!b.indeterminate) Motion.progress(buildBar, b.percent, fresh);', (UI / 'BottomPanel.java').read_text(encoding='utf-8'))
        self.assertIn('static void progress(ProgressBar p, int value, boolean first) { p.setProgress(Math.max(0, Math.min(p.getMax(), value)), enabled && !first); }',
                      (UI / 'Motion.java').read_text(encoding='utf-8'))


if __name__ == '__main__':
    unittest.main()
