#!/usr/bin/env python3
"""The games table in games/README.md ("Games"): one row per profile, written from each game's own files, so a new game never edits the shared
README and two new-game pull requests never meet in it.

A row's cells come from:
- Game: the profile's name (game.tsv `name`), linked to the game's note; the note's `name=` replaces it;
- Title ID: the profile folder's name;
- Build: the display versions of game.tsv's `build` rows, in file order, the base game's (`v0`) marked "(base)" and a build without a display
  version shown by its version number; the note's `build=` replaces it;
- SDK, Engine: the note's `sdk=` and `engine=`, which every note has;
- Graphics: `NVN`, or the note's `graphics=`; the note's `comment=` adds an HTML comment after it.
A link in a field to a section of the note is written as in the note, `[text](#section)`; the table links it to the note.

Those fields are one line of the game's note (games/<title ID>/README.md), under its title, never shown:

    <!-- games table row: sdk=11.4.3 | engine=Vanillaware's engine -->

The rows are sorted by name as players read it (accents and case ignored, as on the Supported games page), then by title ID. The script writes
the table between its markers in games/README.md; the text around it is written by hand.

    python3 scripts/games_table.py                     # write the table
    python3 scripts/games_table.py --adopt             # first: a note without its row line gets one from the game's hand-written row in the
                                                       # table (a pull request from before this script, merged with its row), then write the table
    python3 scripts/games_table.py --check             # exit 1 when the table differs from what this script writes, or a note has no good row line
                                                       # (every note); a warning for a note's build= that names none of game.tsv's display versions
    python3 scripts/games_table.py --check-pr <base>   # a pull request's check (scripts/pr_checks.sh; pr_ready.py applies the same rule): each note
                                                       # and game.tsv the pull request changes gives a good row, and the table follows the rule below

A pull request that adds or changes a game leaves the table alone: a maintainer runs this script on dev (.github/workflows/tables.yml says when it is
behind). The rule for the table in a pull request (pr_rule): it may change the table only when it changes scripts/games_table.py, or when it changes
nothing but the table and the table is the one this script writes (a maintainer's refresh). Otherwise the table stays as at the merge-base (or as on
<base> now, which merges as no change). Standard library only.
"""
from pathlib import Path
import re
import subprocess
import sys
import unicodedata

ROOT = Path(__file__).resolve().parents[1]
README = 'games/README.md'
BEGIN = ('<!-- games table: written by scripts/games_table.py from each game\'s game.tsv and the "games table row" line of its note; '
         'do not edit it, change the note or the profile -->')
END = '<!-- end of games table -->'
HEAD = ['| Game | Title ID | Build | SDK | Engine | Graphics |', '|---|---|---|---|---|---|']
LINE = re.compile(r'^<!-- games table row: (.*) -->[ \t]*$', re.M)
FIELDS = ('name', 'build', 'sdk', 'engine', 'graphics', 'comment')
REQUIRED = ('sdk', 'engine')
TITLE = re.compile(r'[0-9A-F]{16}')
SCRIPT = 'scripts/games_table.py'
OLD_ROW = re.compile(r'^\| \[[^\]]+\]\([0-9A-Fa-f]{16}/README\.md\) \| ')   # a row of the table written by hand, from before the markers
NOTE = re.compile(r'^games/([0-9A-F]{16})/(README\.md|game\.tsv)$')
EDITED = (f'{README}: this pull request changes the games table, which {SCRIPT} writes from each game\'s note and game.tsv (a maintainer runs it on '
          f'dev). Put dev\'s table back: rebase on dev, run git checkout origin/dev -- {README}, then redo any edit of yours outside the table (such '
          f'as the Keys section). A new game gives its row with the line "<!-- games table row: sdk=<SDK> | engine=<engine> -->" under the title of '
          f'its note (python3 {SCRIPT} --adopt writes that line from a row you wrote by hand; then put dev\'s table back again)')


def note_fields(text):
    """The games table row line of a note as ({field: value}, None), or (None, what is wrong with it)"""
    found = LINE.findall(text)
    if not found:
        return None, 'no "<!-- games table row: sdk=<version> | engine=<engine> -->" line'
    if len(found) > 1:
        return None, f'{len(found)} "games table row" lines; a note has one'
    out = {}
    for cell in found[0].split(' | '):
        key, eq, value = cell.partition('=')
        key, value = key.strip(), value.strip()
        if not eq or key not in FIELDS:
            return None, f'"{cell.strip()}" in its games table row line: each field is <name>=<value>, the names {", ".join(FIELDS)}'
        if key in out:
            return None, f'{key} twice in its games table row line'
        if not value or '|' in value or '-->' in value:
            return None, f'{key} in its games table row line: a value is not empty and has no "|" or "-->"'
        out[key] = value
    missing = [k for k in REQUIRED if k not in out]
    if missing:
        return None, f'no {" and no ".join(missing)} in its games table row line'
    return out, None


def profile(path):
    """game.tsv's name and build rows: (name, [(version, display)])"""
    return profile_text(path.read_text(encoding='utf-8'))


def profile_text(text):
    name, builds = None, []
    for line in text.splitlines():
        if not line or line.startswith('#'):
            continue
        c = line.split('\t')
        if c[0] == 'name' and len(c) > 1 and name is None:
            name = c[1].strip()
        elif c[0] == 'build' and len(c) > 1:
            builds.append((c[1].strip(), c[2].strip() if len(c) > 2 else ''))
    return name, builds


def build_cell(builds):
    """The Build cell from the build rows: display versions in file order, the base game's marked"""
    out = []
    for version, shown in builds:
        cell = shown if shown and shown != '?' else version
        out.append(f'{cell} (base)' if version == 'v0' else cell)
    return ', '.join(out)


def sort_key(name):
    return unicodedata.normalize('NFKD', name).encode('ascii', 'ignore').decode().casefold()


def game_row(read, tid):
    """One profile's row: ((sort key, title ID, the row's line), None), or (None, what is wrong). read(path) gives a file's text or None"""
    note = read(f'games/{tid}/README.md')
    if note is None:
        return None, f'games/{tid}: no note (README.md)'
    fields, why = note_fields(note)
    if why:
        return None, f'games/{tid}/README.md: {why}'
    name, builds = profile_text(read(f'games/{tid}/game.tsv') or '')
    name = fields.get('name', name)
    build = fields.get('build', build_cell(builds))
    if not name or not build:
        what = 'name' if not name else 'build'
        return None, f'games/{tid}: no {what} row in game.tsv and no {what}= in its note\'s games table row line'
    graphics = fields.get('graphics', 'NVN') + (f' <!-- {fields["comment"]} -->' if 'comment' in fields else '')
    cells = [f'[{name}]({tid}/README.md)', f'`{tid}`', build, fields['sdk'], fields['engine'], graphics]
    cells[2:] = [c.replace('](#', f']({tid}/README.md#') for c in cells[2:]]   # a link to a section of the note, from the table's folder
    return (sort_key(name), tid, '| ' + ' | '.join(cells) + ' |'), None


def reader(root=ROOT, files=None):
    """(the profiles' title IDs, read(path)) of the checkout under root, or of {path: text} (a revision's files, files_at)"""
    if files is None:
        tids = sorted(p.parent.name for p in (root / 'games').glob('*/game.tsv'))
        return [t for t in tids if TITLE.fullmatch(t)], lambda rel: (root / rel).read_text(encoding='utf-8') if (root / rel).is_file() else None
    return sorted({m[1] for p in files if (m := NOTE.match(p)) and m[2] == 'game.tsv'}), files.get


def rows(root=ROOT, files=None):
    """(the table's lines, [problems]); a profile with a problem has no row. files: a revision's files (files_at) in place of the checkout"""
    tids, read = reader(root, files)
    games, problems = [], []
    for tid in tids:
        row, why = game_row(read, tid)
        if why:
            problems.append(why)
        else:
            games.append(row)
    games.sort()
    return HEAD + [g[2] for g in games] + [''], problems   # a blank line ends the table before the end marker


def files_at(root, rev):
    """{path: text} of every games/<title ID>/game.tsv and README.md at a revision, read with one git cat-file"""
    ls = subprocess.run(['git', 'ls-tree', '-r', '--name-only', rev, '--', 'games/'], cwd=root, capture_output=True, text=True, encoding='utf-8', check=True)
    paths = [p for p in ls.stdout.splitlines() if NOTE.match(p)]
    r = subprocess.run(['git', 'cat-file', '--batch'], cwd=root, input=''.join(f'{rev}:{p}\n' for p in paths).encode(), capture_output=True, check=True)
    out, data, i = {}, r.stdout, 0
    for p in paths:   # "<blob> blob <size>\n<bytes>\n" each
        nl = data.index(b'\n', i)
        size = int(data[i:nl].split()[2])
        out[p] = data[nl + 1:nl + 1 + size].decode('utf-8', 'replace')
        i = nl + 1 + size + 1
    return out


def build_warnings(root=ROOT, files=None):
    """A note's build= that names none of the display versions of game.tsv's build rows: the note may name a build the profile no longer has"""
    tids, read = reader(root, files)
    out = []
    for tid in tids:
        fields, _ = note_fields(read(f'games/{tid}/README.md') or '')
        if not fields or 'build' not in fields:
            continue
        shown = [s if s and s != '?' else v for v, s in profile_text(read(f'games/{tid}/game.tsv') or '')[1]]
        if shown and not any(s in fields['build'] for s in shown):
            out.append(f'warning: games/{tid}/README.md: build={fields["build"]} in its games table row line names none of the builds of its '
                       f'game.tsv ({", ".join(shown)}); check that the note names the builds the profile has')
    return out


def new_note_problems(tid, text):
    """What a note a pull request adds may not have, though an older note may: no SDK version ("sdk=?")"""
    fields, _ = note_fields(text)
    if fields and not re.search(r'\d', fields['sdk']):
        return [f'games/{tid}/README.md: sdk={fields["sdk"]} in its games table row line: a new game gives its SDK version (the survey names it, '
                'peanuts-docs/development/NEW-GAME.md)']
    return []


def pr_game_problems(tid, head, base, added):
    """The problems of a game whose note or game.tsv a pull request adds or changes, when they are the pull request's own: a new game, a note it adds,
    or a row it breaks (a note already without a good line at the merge-base is --check's, on dev). head, base: read(path) at the head and the
    merge-base; added: the paths the pull request adds"""
    _, why = game_row(head, tid)
    tsv = base(f'games/{tid}/game.tsv')
    if why and why.startswith((f'games/{tid}: no name', f'games/{tid}: no build')):   # game.tsv's: as at the merge-base?
        name, builds = profile_text(tsv) if tsv is not None else (None, [])
        return [] if tsv is not None and not (name if 'no name' in why else builds) else [why]
    if why:
        old = tsv is not None and f'games/{tid}/README.md' not in added
        return [] if old and game_row(base, tid)[1] else [why]
    return new_note_problems(tid, head(f'games/{tid}/README.md')) if f'games/{tid}/README.md' in added else []


def table_lines(text):
    """The table of games/README.md: the lines between its markers, or (a README from before them) the rows written by hand"""
    r = region(text)
    return r if r is not None else [l for l in text.split('\n') if OLD_ROW.match(l)]


def outside(text):
    """games/README.md without its table"""
    lines = text.split('\n')
    r = region(text)
    if r is None:
        return [l for l in lines if not OLD_ROW.match(l)]
    b = lines.index(BEGIN)
    return lines[:b + 1] + lines[b + 1 + len(r):]


def pr_rule(changed, before, after, generated, tip=None):
    """The one rule for the games table in a pull request (--check-pr and pr_ready.py): None when it holds, else what to do. changed: every path the
    pull request changes; before, after, tip: games/README.md at the merge-base, at the head and on the base now (None: no such file); generated():
    the table this script writes from the head's files"""
    if before is None:
        return None
    now = table_lines(after or '')
    if now == table_lines(before) or (tip is not None and now == table_lines(tip)):
        return None
    if SCRIPT in changed:
        return None   # the changed script's output; pr_ready.py warns
    if set(changed) == {README} and after is not None and outside(after) == outside(before) and now == generated():
        return None   # a maintainer's refresh
    return EDITED


def region(text):
    """The lines between the markers, or None without both markers in order"""
    lines = text.split('\n')
    try:
        b = lines.index(BEGIN)
        e = lines.index(END, b + 1)
    except ValueError:
        return None
    return lines[b + 1:e]


def written(text, table):
    """games/README.md with the table between its markers"""
    lines = text.split('\n')
    b = lines.index(BEGIN)
    e = lines.index(END, b + 1)
    return '\n'.join(lines[:b + 1] + table + lines[e:])


ROW = re.compile(r'^\| \[(.+)\]\(([0-9A-F]{16})/README\.md\) \| `\2` \| (.*?)(?: \|(?: (<!-- .* -->))?)?$')   # a closing pipe, a comment after it, or neither


def adopt(root, text):
    """For a row written by hand (a pull request from before this script) whose game's note has no row line: write the line into the note from the
    row, so the next run keeps the row. A row that differs from the one a note with its line gives is named with its text, not taken. [titles adopted]"""
    done = []
    _, read = reader(root)
    for line in region(text) or []:
        m = ROW.match(line)
        if not m:
            continue
        name, tid, rest, tail = m.groups()
        tsv, note = root / 'games' / tid / 'game.tsv', root / 'games' / tid / 'README.md'
        if not tsv.is_file() or not note.is_file():
            continue
        if LINE.search(note.read_text(encoding='utf-8')):
            row, _ = game_row(read, tid)
            if row and row[2] != line:
                print(f'{name} row differs from what its note gives; edit the note\'s line instead (games/{tid}/README.md; the row was: {line})')
            continue
        cells = [c.strip().replace(f']({tid}/README.md#', '](#') for c in rest.split(' | ')]
        if len(cells) != 4 or not all(cells[1:3]):
            print(f'games/{tid}: its hand-written row has not the Build, SDK, Engine and Graphics cells; write its note\'s row line by hand')
            continue
        build, sdk, engine, graphics = cells
        g = re.match(r'^(.*?)(?: <!-- (.*) -->)?$', graphics + (' ' + tail if tail else ''))
        profile_name, builds = profile(tsv)
        f = {'name': name if name != profile_name else None, 'build': build if build and build != build_cell(builds) else None, 'sdk': sdk,
             'engine': engine, 'graphics': g.group(1) if g.group(1) != 'NVN' else None, 'comment': g.group(2)}
        row = '<!-- games table row: ' + ' | '.join(f'{k}={f[k]}' for k in FIELDS if f[k]) + ' -->'
        lines = note.read_text(encoding='utf-8').split('\n')
        at = next((i + 1 for i, x in enumerate(lines) if x.startswith('# ')), 0)
        note.write_text('\n'.join(lines[:at] + [row] + lines[at:]), encoding='utf-8', newline='\n')
        done.append(tid)
    return done


def git_show(root, rev, path):
    r = subprocess.run(['git', 'show', f'{rev}:{path}'], cwd=root, capture_output=True, text=True, encoding='utf-8', errors='replace')
    return r.stdout if r.returncode == 0 else None


def git_lines(root, *a):
    r = subprocess.run(['git', *a], cwd=root, capture_output=True, text=True, encoding='utf-8', errors='replace')
    return r.stdout.splitlines() if r.returncode == 0 else []


def check_pr(root, base, text, table):
    """--check-pr: the table rule (pr_rule), and a good row from each note and game.tsv the pull request (the checkout against its merge-base with
    <base>) adds or changes. The other notes are --check's: one note without its line on dev does not fail every later pull request"""
    mb = subprocess.run(['git', 'merge-base', 'HEAD', base], cwd=root, capture_output=True, text=True)
    if mb.returncode:
        print(f'no merge-base of HEAD and {base}')
        return 2
    mb = mb.stdout.strip()
    untracked = set(git_lines(root, 'ls-files', '--others', '--exclude-standard'))
    changed = set(git_lines(root, 'diff', '--no-renames', '--name-only', mb)) | untracked
    added = set(git_lines(root, 'diff', '--no-renames', '--name-only', '--diff-filter=A', mb)) | untracked
    problems = []
    _, read = reader(root)
    for tid in sorted({m[1] for p in changed if (m := NOTE.match(p))}):
        if (root / 'games' / tid / 'game.tsv').is_file():   # else a profile taken out
            problems += pr_game_problems(tid, read, lambda p: git_show(root, mb, p), added)
    edited = pr_rule(changed, git_show(root, mb, README), text, lambda: table, git_show(root, base, README))
    for p in problems + ([edited] if edited else []):
        print(p)
    if not problems and not edited:
        print('games table: each note this pull request changes gives its row, and the table follows its rule')
    return 1 if problems or edited else 0


def main(argv, root=ROOT):
    path = root / README
    text = path.read_text(encoding='utf-8')
    if region(text) is None:
        print(f'{README}: no games table markers (the line "{BEGIN}", then "{END}")')
        return 1
    if '--adopt' in argv:
        for tid in adopt(root, text):
            print(f'games/{tid}/README.md: its games table row line written from its hand-written row')
    table, problems = rows(root)
    if '--check-pr' in argv:
        i = argv.index('--check-pr')
        if i + 1 >= len(argv):
            print('usage: games_table.py --check-pr <base ref>')
            return 2
        return check_pr(root, argv[i + 1], text, table)
    for p in problems:
        print(p)
    want = written(text, table)
    if '--check' in argv:
        for w in build_warnings(root):
            print(w)
        stale = text != want
        if stale:
            print(f'{README}: the games table is out of date (run python3 scripts/games_table.py)')
        elif not problems:
            print('games table: up to date')
        return 1 if stale or problems else 0
    if text != want:
        path.write_text(want, encoding='utf-8', newline='\n')
    print(f'games table: {len(table) - len(HEAD) - 1} games; {"written" if text != want else "nothing written, up to date"}'
          + (f'; {len(problems)} profiles left out (above)' if problems else ''))
    return 1 if problems else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
