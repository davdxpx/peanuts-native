"""Pages that give their place to the next one (dev.peanuts.ui.Motion.leave): a Settings section leaves before the next comes, Back to a phone's
sections lands where the player left them, a game's page built again for another area shows its cover and facts at once, Builds' tabs enter as a game
page's do, and the Theme and Custom pages come back where the player was after a pick."""
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
UI = REPO / 'android/app/src/main/java/dev/peanuts/ui'


def src(name):
    return (UI / name).read_text(encoding='utf-8')


def body(java, head):
    at = java.index(head)
    indent = java[java.rindex('\n', 0, at) + 1:at]
    return java[at:java.index('\n' + indent + '}', at) + len(indent) + 2]


class Leave(unittest.TestCase):
    def setUp(self):
        self.leave = body(src('Motion.java'), 'static void leave(')

    def test_fades_on_the_snap_token(self):
        self.assertIn('page.animate().alpha(0f).setStartDelay(0).setDuration(SNAP).setInterpolator(IN).withEndAction(() -> {', self.leave)

    def test_animators_off_or_hidden_run_at_once(self):
        self.assertIn('if (!enabled || !page.isShown()) {', self.leave)   # reduced motion keeps the fade, as Motion's rule says

    def test_a_quicker_pick_keeps_the_fade_and_runs_the_newest(self):
        self.assertIn('if (fading) return;   // the fade goes on; at its end the newest then runs', self.leave)
        self.assertIn('page.setAlpha(1f);', self.leave)


class SettingsSections(unittest.TestCase):
    def setUp(self):
        self.page = src('SettingsPage.java')

    def test_a_section_leaves_before_the_next_comes(self):
        show = body(self.page, 'private static void show(String key, boolean animate) {')
        self.assertIn('if (animate && was != null && was != page) Motion.leave(was, swap);', show)
        self.assertIn('if (pane != in) return;   // Settings was built again meanwhile', show)
        self.assertLess(show.index('for (View e : entries) style('), show.index('Motion.leave(was, swap)'), 'the picked mark moves at once')

    def test_back_to_the_sections_where_they_were(self):
        show = body(self.page, 'private static void show(String key, boolean animate) {')
        self.assertIn('hubY = ((ScrollView) pane.getParent()).getScrollY();', show)
        hub = body(self.page, 'private static void showHub(boolean animate) {')
        self.assertIn('int y = animate ? hubY : 0;', hub)
        self.assertIn('if (animate && was != null && was != hub) Motion.leave(was, swap);', hub)


class GamePagePanel(unittest.TestCase):
    def test_cover_and_facts_at_once_for_the_same_game(self):
        cover = body(src('GamePage.java'), 'private static void cover(')
        self.assertIn('if (shownCover != null && key.equals(shownKey)) cover.setImageBitmap(shownCover);', cover)
        self.assertIn('facts(version, publisher, facts, shownVersion, shownPublisher);', cover)
        self.assertIn('String id = f.titleId, key = kept.length() + ":" + kept.lastModified();', cover)   # a new cover is a new file


class BuildsTabs(unittest.TestCase):
    def test_tabs_enter(self):
        page = src('BuildsPage.java')
        self.assertIn('if (box != null) Motion.enterPage(box, 2);', body(page, 'private static void toTab(String key) {'))
        self.assertEqual(page.count('toTab('), 3)   # the method, a tap, L1 / R1


class ThemePagePlace(unittest.TestCase):
    def test_comes_back_where_the_player_was(self):
        page = src('ThemePage.java')
        self.assertIn('again.putExtra(SCROLL_Y, ((View) content.getParent()).getScrollY());', page)
        self.assertEqual(page.count('        place();\n'), 2)   # Custom's page and the themes
        self.assertIn('if (path != null && v != null && v.isFocusable() && !v.isInTouchMode()) v.requestFocus();', body(page, 'private void place() {'))


if __name__ == '__main__':
    unittest.main()
