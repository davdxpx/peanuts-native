"""The menus over a game follow the launcher's motion rule (dev.peanuts.ui.MenuFeel.moves, Motion): with the app's reduced motion, battery saver, heat or a
screen reader, nothing slides or rises and the fades stay; Android's "Remove animations" takes the moves too. The quick menu, the bottom screen's menu,
the game menu, a tab's rows, the rail's block and lit tab, and the pop-ups over the game."""
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
JAVA = REPO / 'android/app/src/main/java'


def src(rel):
    return (JAVA / rel).read_text(encoding='utf-8')


class MovesRule(unittest.TestCase):
    def test_read_when_a_menu_opens(self):
        feel = src('dev/peanuts/ui/MenuFeel.java')
        self.assertIn('moves = !dev.peanuts.PeanutsPrefs.motionReduced(c) && !Haptics.strained(c) && android.animation.ValueAnimator.areAnimatorsEnabled();', feel)
        self.assertIn('public static boolean moves(Context c) {\n        if (!ready && c != null) refresh(c);\n        return moves;', feel)


class Menus(unittest.TestCase):
    def test_quick_menu_and_bottom_menu_fade_in_place(self):
        panel = src('dev/nxnative/android/InGamePanel.java')
        self.assertIn('boolean moves = dev.peanuts.ui.MenuFeel.moves(p.getContext());   // reduced motion: the sheet fades in where it stays', panel)
        self.assertIn('sheet.setTranslationY(moves ? p.getResources().getDisplayMetrics().heightPixels : 0);', panel)
        self.assertIn('sheet.setTranslationX(moves ? sheet.getLayoutParams().width : 0);', panel)
        self.assertIn('(moves ? sheet.animate().translationX(sheet.getLayoutParams().width) : sheet.animate().alpha(0f))', panel)
        self.assertIn('(moves ? sheet.animate().translationY(Math.max(sheet.getHeight(), 1)) : sheet.animate().alpha(0f))', panel)
        self.assertIn('box.setTranslationY(dev.peanuts.ui.MenuFeel.moves(p.getContext()) ? Look.dp(p.getContext(), 8) : 0);', panel)

    def test_game_menu_fades_in_place(self):
        menu = src('dev/peanuts/ingame/GameMenu.java')
        self.assertIn('sheet.setTranslationX(moves ? -widthPx : 0);', menu)
        self.assertIn('(MenuFeel.moves(getContext()) ? sheet.animate().translationX(-widthPx) : sheet.animate().alpha(0f))', menu)

    def test_rail(self):
        rail = src('dev/peanuts/ingame/Rail.java')
        self.assertIn('gameRows.setTranslationY(dev.peanuts.ui.MenuFeel.moves(c) ? Look.dp(c, 8) : 0);', rail)
        self.assertIn('if (slide && placed && dev.peanuts.ui.MenuFeel.moves(c)) block.animate()', rail)
        self.assertIn('if (!dev.peanuts.ui.MenuFeel.moves(c)) { if (ring != null) ring.setAlpha(255); return; }', rail)


class PopupsOverTheGame(unittest.TestCase):
    def test_fade_in_place(self):
        pop = src('dev/peanuts/ui/Popups.java')
        self.assertIn('boolean moves = MenuFeel.moves(a);   // reduced motion (the app\'s, battery saver, heat, a screen reader): it fades in at its place', pop)
        self.assertIn('if (!moves) c.animate().alpha(1f).setDuration(PopupQueue.MOVE_MS).setInterpolator(OUT).withEndAction(across ? null : done);', pop)
        self.assertIn('float k = MenuFeel.moves(a) ? drop : 0;   // reduced motion: it fades where it is', pop)
        self.assertIn('m.animate().translationYBy(MenuFeel.moves(a) ? -dir * drop : 0)', pop)


if __name__ == '__main__':
    unittest.main()
