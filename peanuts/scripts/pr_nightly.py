#!/usr/bin/env python3
"""Which open pull requests the nightly report runs pr_ready.py on (.github/workflows/nightly-rules.yml).

  pr_nightly.py <prs.jsonl> [<since>]
      <prs.jsonl>: the workflow's GraphQL nodes, one pull request a line. <since>: when the last successful run started (ISO 8601).
      Prints the number of each pull request changed after <since>, or of every one when <since> is empty (a full run).

Changed: opened, pushed (the head commit's commit date or a force push) or its body edited. Not GitHub's updatedAt: a comment or a label moves it
too, and on 2026-12-10 it picked 233 of 395 open pull requests for one day against 131 by this rule. A push of a commit made before <since>
(not a force push) is missed until the next full run: GitHub no longer reports when a commit was pushed.
"""
import datetime
import json
import sys


def when(s):
    return datetime.datetime.fromisoformat(s.replace('Z', '+00:00')) if s else None


def changed(pr):
    """The newest of when it was opened, its body edited, its head commit committed and its last force push"""
    times = [pr['createdAt'], pr.get('lastEditedAt')] + [n['commit']['committedDate'] for n in pr['commits']['nodes']]
    times += [n.get('createdAt') for n in pr['timelineItems']['nodes']]
    return max(when(t) for t in times if t)


def selected(prs, since):
    """The pull requests to check: changed after since, or all of them when since is empty"""
    return [pr['number'] for pr in prs if not since or changed(pr) > when(since)]


def main(argv):
    if len(argv) not in (2, 3):
        print(__doc__, file=sys.stderr)
        return 2
    with open(argv[1], encoding='utf-8') as f:
        prs = [json.loads(line) for line in f if line.strip()]
    for n in selected(prs, argv[2] if len(argv) == 3 else ''):
        print(n)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
