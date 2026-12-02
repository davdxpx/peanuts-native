"""The README's features and credits (peanuts/scripts/credits.py): both READMEs and CONTRIBUTORS.md are what the script writes, everyone who brought a game is named, and a row
that the script cannot use is refused."""
import importlib.util
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('credits_mod', REPO / 'peanuts/scripts/credits.py')
credits_mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(credits_mod)


class Credits(unittest.TestCase):
    def test_readmes_are_current(self):
        for name in credits_mod.READMES:
            text = (REPO / name).read_text(encoding='utf-8')
            self.assertEqual(credits_mod.readme(text), text, f'{name}: run python3 peanuts/scripts/credits.py')

    def test_contributors_md_is_whole(self):
        text = (REPO / credits_mod.LIST).read_text(encoding='utf-8')
        self.assertEqual(credits_mod.document(), text, 'run python3 peanuts/scripts/credits.py')
        self.assertNotIn('<details', text)
        for login in dict.fromkeys(r[0] for r in credits_mod.rows()):
            self.assertIn(f'### [{login}](', text)

    def test_each_person_is_in_one_place(self):
        logins = [r[0] for r in credits_mod.rows()]
        order = list(dict.fromkeys(logins))
        self.assertEqual([x for i, x in enumerate(logins) if i == 0 or logins[i - 1] != x], order, 'a person\'s rows stand together')
        self.assertEqual(order[:4], list(credits_mod.MAIN))
        self.assertNotIn('igawa6', order, 'the project owner is no contributor')

    def test_each_contributor_is_folded(self):
        text = credits_mod.contributors()
        logins = list(dict.fromkeys(r[0] for r in credits_mod.rows()))
        shut = [x for x in logins if x not in credits_mod.OPEN]
        self.assertEqual(text.count('<details>'), len(shut), 'one folded entry per person but the ones written out')
        self.assertEqual(text.count('</details>'), len(shut))
        for login in credits_mod.OPEN:
            self.assertIn(f'#### [{login}](https://github.com/{login})', text, 'written out')
            self.assertNotIn(f'<summary><b>{login}</b></summary>', text)
        at = [text.index(f'#### [{login}](') for login in credits_mod.OPEN] + [text.index(f'<summary><b>{login}</b></summary>') for login in shut]
        self.assertEqual(at[:4], sorted(at)[:4], 'the main contributors come first')
        for login in shut:
            self.assertIn(f'[github.com/{login}](https://github.com/{login})', text)
        self.assertNotIn('Other contributors', text)
        self.assertIn('#### [', credits_mod.contributors(fold=False), 'CONTRIBUTORS.md keeps its headings')

    def test_text(self):
        for login, area, feature, text, prs in credits_mod.rows():
            self.assertTrue(not text or text.endswith('.'), f'{login}: {text}')
            for bad in ('—', '–', '·', '|'):
                self.assertNotIn(bad, feature + text + prs, login)
            self.assertNotIn('http', text + prs, 'pull requests without a link')

    def test_a_game_without_its_contributor_is_refused(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / 'peanuts').mkdir()
            (root / 'peanuts/games.json').write_text('{"games": [{"name": "A", "contributors": ["someone"]}]}', encoding='utf-8')
            (root / 'peanuts/contributors.tsv').write_text('# x\nother\tApp\tThing\tDoes it.\t#1\n', encoding='utf-8')
            with self.assertRaisesRegex(ValueError, 'someone'):
                credits_mod.contributors(root)
            self.assertIn('| Thing | Does it. | [other](https://github.com/other) | #1 |', credits_mod.features(root))
            (root / 'peanuts/contributors.tsv').write_text('other\n', encoding='utf-8')
            with self.assertRaises(ValueError):
                credits_mod.rows(root)


if __name__ == '__main__':
    unittest.main()
