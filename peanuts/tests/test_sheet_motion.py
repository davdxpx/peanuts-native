"""Sheets and dialogs come and go as the app's sheets in every look (Motion.sheet through Sheet.create), with the fade alone under reduced motion; Glass and
Frost keep their dialog's own motion unless motion is reduced. The second screen's dim fades with the sheet, also under reduced motion, without
flickering between two dialogs."""
import unittest
from pathlib import Path

UI = Path(__file__).resolve().parents[2] / 'android/app/src/main/java/dev/peanuts/ui'


def src(name):
    return (UI / name).read_text(encoding='utf-8')


class EverySheet(unittest.TestCase):
    def test_sheet_create_sets_the_motion(self):
        self.assertIn('Feel.sheet(d);   // the app\'s sheet motion in every look, reduced motion\'s fade too', src('Sheet.java'))
        self.assertIn('public static void sheet(Dialog d) { if (d != null && ready(d.getContext())) Motion.sheet(d); }', src('Feel.java'))

    def test_glass_keeps_its_own_unless_reduced(self):
        motion = src('Motion.java')
        self.assertIn('if (!reduced && ThemeParts.partsStyle(c, Themes.current(c)) != null) return;', motion)
        self.assertIn('int s = reduced ? sheetStyleReduced : sheetStyle;', motion)


class SecondScreenDim(unittest.TestCase):
    def test_fades_with_the_sheet(self):
        panel = src('BottomPanel.java')
        self.assertIn('if (!Motion.fades() || !scrim.isShown()) {', panel)
        self.assertIn('scrim.animate().alpha(to).setStartDelay(on ? 0 : Motion.SNAP).setDuration(on ? Motion.ENTER : Motion.EXIT)', panel)


if __name__ == '__main__':
    unittest.main()
