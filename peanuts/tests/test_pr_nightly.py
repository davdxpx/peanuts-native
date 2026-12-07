"""The nightly report on open pull requests (peanuts/scripts/pr_nightly.py, .github/workflows/nightly-rules.yml): which pull requests pr_ready.py
reruns on, and that the job only reads."""
import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / 'peanuts/scripts'))
import pr_nightly  # noqa: E402

YML = (REPO / '.github/workflows/nightly-rules.yml').read_text(encoding='utf-8')


def pr(n, committed, created='2026-12-01T00:00:00Z', edited=None, forced=None):
    return {'number': n, 'createdAt': created, 'lastEditedAt': edited, 'commits': {'nodes': [{'commit': {'committedDate': committed}}]},
            'timelineItems': {'nodes': [{'createdAt': forced}] if forced else []}}


class Select(unittest.TestCase):
    PRS = [pr(1, '2026-12-08T10:00:00Z'), pr(2, '2026-12-09T02:41:05Z'), pr(3, '2026-12-09T09:30:00Z')]

    def test_changed_since_the_last_run(self):
        self.assertEqual(pr_nightly.selected(self.PRS, '2026-12-09T02:41:05Z'), [3])   # changed exactly at the start: checked last run
        self.assertEqual(pr_nightly.selected(self.PRS, '2026-12-09T02:41:04Z'), [2, 3])
        self.assertEqual(pr_nightly.selected(self.PRS, '2026-12-10T02:41:00Z'), [])

    def test_what_counts_as_a_change(self):
        since, old = '2026-12-09T00:00:00Z', '2026-12-08T00:00:00Z'
        for p in (pr(4, old, created='2026-12-09T01:00:00Z'), pr(4, old, edited='2026-12-09T01:00:00Z'), pr(4, old, forced='2026-12-09T01:00:00Z')):
            self.assertEqual(pr_nightly.selected([p], since), [4], p)   # opened, body edited, force pushed
        self.assertEqual(pr_nightly.selected([pr(4, old, edited=old, forced=old)], since), [])

    def test_full_run_with_no_last_run(self):
        self.assertEqual(pr_nightly.selected(self.PRS, ''), [1, 2, 3])

    def test_main(self):
        d = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, d, ignore_errors=True)
        (d / 'prs.jsonl').write_text(''.join(json.dumps(p) + '\n' for p in self.PRS), encoding='utf-8')
        run = lambda *a: subprocess.run([sys.executable, str(REPO / 'peanuts/scripts/pr_nightly.py'), str(d / 'prs.jsonl'), *a],
                                        capture_output=True, text=True)
        self.assertEqual((run('2026-12-09T00:00:00Z').stdout, run('').stdout, run().stdout), ('2\n3\n', '1\n2\n3\n', '1\n2\n3\n'))


class Safety(unittest.TestCase):
    def test_report_only(self):
        self.assertIn('permissions: {}', YML)
        self.assertIn('permissions:\n      contents: read\n      pull-requests: read\n      actions: read', YML)
        self.assertNotIn('write', YML.replace('--write-tree', ''))   # no token that may label, comment or push
        self.assertIn('GITHUB_STEP_SUMMARY', YML)

    def test_only_dev_code_runs(self):
        self.assertIn('ref: dev', YML)
        self.assertNotIn('merge-tree --write-tree --quiet', YML)   # git 2.55 exits 0 for some conflicts with --quiet
        self.assertNotIn('pull_request', YML.split('\njobs:', 1)[0])   # no pull request event: schedule and by hand only
        self.assertNotIn('cache', YML)   # nothing a pull request touches is saved for a later run
        self.assertIn('pr_ready.py --base origin/dev --body "$RUNNER_TEMP/body" --labels "$labels" "$head"', YML)

    def test_incremental(self):
        self.assertIn('--workflow nightly-rules.yml --status success -L1 --json createdAt', YML)   # since the last successful run
        self.assertIn('[ "$FULL" = true ] ||', YML)   # a full run by hand


if __name__ == '__main__':
    unittest.main()
