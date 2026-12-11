"""Blocks that open, close or change in place (dev.peanuts.ui.Motion: resize, replace, show): heights move instead of jumping, one block at a time, on the
app's own timings, never on the spring; reduced motion keeps only the fades and Android's "Remove animations" changes them at once. Settings › Users opens
one user's box at a time without drawing the part again."""
import re
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
JAVA = REPO / 'android/app/src/main/java'
UI = JAVA / 'dev/peanuts/ui'
USERS = JAVA / 'dev/peanuts/users'


def src(path):
    return path.read_text(encoding='utf-8')


def body(java, head):
    """The method that starts with head, to its closing brace at the same indent"""
    at = java.index(head)
    indent = java[java.rindex('\n', 0, at) + 1:at]
    return java[at:java.index('\n' + indent + '}', at) + len(indent) + 2]


class Tokens(unittest.TestCase):
    def setUp(self):
        self.motion = src(UI / 'Motion.java')

    def test_close_and_open_are_tokens(self):
        m = re.search(r'static final int CLOSE = (\d+), OPEN = (\d+);', self.motion)
        self.assertIsNotNone(m)
        close, open_ = int(m.group(1)), int(m.group(2))
        enter = int(re.search(r'ENTER = (\d+)', self.motion).group(1))
        self.assertGreater(close, enter - 1, 'a height needs at least a fade\'s time to read as a move')
        self.assertLess(close + open_, 500, 'closing one and opening the next stays under half a second')

    def test_heights_never_spring(self):
        resize = body(self.motion, 'static Animator resize(')
        self.assertIn('a.setDuration(closing ? CLOSE : OPEN);', resize)
        self.assertIn('a.setInterpolator(closing ? STANDARD : OUT);', resize)
        self.assertNotIn('ease()', resize)
        self.assertNotIn('time(', resize)


class ReducedMotion(unittest.TestCase):
    """Motion's rule: reduced motion takes the moves and keeps the fades; animators off take everything"""

    def setUp(self):
        self.motion = src(UI / 'Motion.java')

    def test_resize_runs_at_once_without_motion(self):
        resize = body(self.motion, 'static Animator resize(')
        self.assertIn('if (!on() || !on.isAttachedToWindow()) { step.accept(1f); end.run(); return null; }', resize)

    def test_show_fades_in_under_reduced_motion(self):
        show = body(self.motion, 'static void show(')
        self.assertIn('if (!on() || parent == null', show)
        self.assertIn('if (on && parent != null && parent.isShown()) { fadeIn(v); ', show)   # fadeIn itself does nothing with animators off

    def test_replace_fades_in_under_reduced_motion(self):
        replace = body(self.motion, 'static void replace(')
        self.assertIn('if (!on() || rapid', replace)
        self.assertIn('if (!on() && !rapid) fadeIn(next);', replace)

    def test_fade_in_follows_the_animator_setting(self):
        self.assertIn('static void fadeIn(View v) {\n        if (!enabled) return;', self.motion)


class OneBlockAtATime(unittest.TestCase):
    def setUp(self):
        self.motion = src(UI / 'Motion.java')

    def test_a_newer_change_ends_the_one_before(self):
        self.assertIn('if (was != null) was.end();   // a choice taken back while it moves', body(self.motion, 'static void show('))
        self.assertIn('if (was != null) was.end();', body(self.motion, 'static void replace('))

    def test_end_runs_once_and_on_detach(self):
        start = body(self.motion, 'private static Animator start(')
        self.assertIn('@Override public void onViewDetachedFromWindow(View v) { a.end(); }', start)
        self.assertIn('if (done) return;', start)

    def test_what_unfolds_comes_into_view(self):
        show = body(self.motion, 'static void show(')
        self.assertIn('if (on) v.post(() -> inView(v, false));', show)
        self.assertIn('{ fadeIn(v); v.post(() -> inView(v, true)); }', show)   # reduced motion: scrolled there at once

    def test_a_held_direction_swaps_at_once(self):
        self.assertIn('boolean rapid = now - replacedAt < RAPID_MS;', body(self.motion, 'static void replace('))


class UsersOpenInPlace(unittest.TestCase):
    """Settings › Users on an upright phone: the open user's box closes first, then the next one opens; the part is not drawn again (no picture blinks)"""

    def setUp(self):
        self.page = src(USERS / 'UsersPage.java')

    def test_a_row_tap_opens_without_drawing_again(self):
        row = body(self.page, 'private View row(')
        self.assertIn('r.setOnClickListener(Feel.row(v -> { if (!u.uid.equals(focused)) open(u.uid); }));', row)
        self.assertNotIn('refresh()', row)

    def test_close_then_open(self):
        open_ = body(self.page, 'private void open(')
        self.assertIn('moving = Feel.resize(part, true, f -> {', open_)
        self.assertIn('unfold(card, next, u, g);', open_[open_.index('}, () -> {'):])   # the next one only once the first has closed
        unfold = body(self.page, 'private void unfold(')
        self.assertIn('moving = Feel.resize(part, false, f -> {', unfold)

    def test_rows_move_not_rebuild(self):
        open_ = body(self.page, 'private void open(')
        self.assertIn('card.addView(was, at);', open_)
        self.assertNotIn('UserFace.box(', open_ + body(self.page, 'private void unfold('))

    def test_pictures_drawn_at_the_open_size(self):
        self.assertIn('UserFace.box(a, u.name, UserPictures.of(a.getFilesDir(), u.uid, index), 56, 13, false));', body(self.page, 'private View row('))

    def test_wide_box_follows_its_height(self):
        self.assertIn('if (boxHolder != null) Feel.replace(boxHolder, box(find(uid)));', body(self.page, 'private void pick('))

    def test_window_focus_draws_again_only_on_a_change(self):
        self.assertIn('if (has && col.isAttachedToWindow() && !p.sig().equals(p.shown)) p.refresh();', self.page)
        self.assertIn('shown = sig();', body(self.page, 'public void refresh()'))


class ExpandersUnfold(unittest.TestCase):
    def test_smooth_experience_parts(self):
        self.assertIn('if (smoothBox != null) Feel.show(smoothBox, on);', src(UI / 'LibrarySettings.java'))

    def test_sharpness_row(self):
        self.assertIn('dev.peanuts.ui.Feel.show(sharpRow.view, GameUpscaler.mode(this) == GameUpscaler.MODE_FSR);',
                      src(JAVA / 'dev/nxnative/android/MainActivity.java'))


if __name__ == '__main__':
    unittest.main()
