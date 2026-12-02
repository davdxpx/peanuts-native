"""Home's "Allow file access", against the sources: one row over the games (the lock, what the access is for, Allow), where a card with a heading,
a paragraph and a large button pushed the games half off a landscape screen. When it shows stays as it was."""
import unittest
from pathlib import Path

MAIN = Path(__file__).resolve().parents[2] / 'android/app/src/main/java/dev/nxnative/android/MainActivity.java'


class AccessRow(unittest.TestCase):
    def setUp(self):
        self.src = MAIN.read_text(encoding='utf-8')
        self.row = self.src[self.src.index('private View accessCard() {'):self.src.index('// ---- Settings page ----')]

    def test_one_row(self):
        self.assertIn('LinearLayout c = Ui.row(this);', self.row)
        for card in ('Ui.card(this)', 'Ui.heading(', 'Ui.body('):
            self.assertNotIn(card, self.row, 'no card, heading or paragraph')
        self.assertIn('Icons.get(this, "lock"', self.row)
        self.assertIn('if (icon != null) {', self.row, 'a build without the Peanuts icons gets no empty slot')
        self.assertIn('Ui.button(this, "Allow", Ui.Kind.PRIMARY, v -> openAccessSettings())', self.row)

    def test_when_it_shows(self):
        self.assertIn('accessCard.setVisibility(Environment.isExternalStorageManager() || !listNeedsAccess() ? View.GONE : View.VISIBLE);', self.src)


if __name__ == '__main__':
    unittest.main()
