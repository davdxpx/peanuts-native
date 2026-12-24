#!/usr/bin/env python3
"""Linux-side portability checks for testlab and conformance.

Catches the Windows-only mistakes and stale counts that otherwise only show
up in a Windows CI run, or in maintenance after a suite changes:

  ndk-host-tag       literal NDK host tag outside testlab._ndk_host_tag()
  posix-abs-path     POSIX absolute path literal in a test not skipped on nt
  venv-bin-compare   .venv/bin or bin/python literal compared as a string
  golden-os-text     committed backslash path or OS error wording in golden data
  literal-count      literal scenario, known or verdict count in a test

An inline exception is ``# portability: allow <rule-id> <reason>`` (also
``//`` in Rust). Its ``file=<path>[:<line>]`` form allows a data file that
cannot carry a comment, optionally only one line of it.
"""

from __future__ import annotations

import argparse
import ast
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent

RULES = {
    "ndk-host-tag": "literal NDK host tag outside testlab._ndk_host_tag()",
    "posix-abs-path": "POSIX-only absolute path literal in a test not skipped on nt",
    "venv-bin-compare": ".venv/bin or bin/python literal compared as a string",
    "golden-os-text": "committed backslash path or OS error wording in golden/expected data",
    "literal-count": "literal scenario, known or verdict count in a test",
}

ALLOW_RE = re.compile(r"(?:#|//)\s*portability:\s*allow\s+([a-z0-9-]+)(?:\s+(.*))?$")
NDK_TAGS = ("linux-x86_64", "darwin-x86_64", "windows-x86_64")
POSIX_ABS_RE = re.compile(r"(?<![A-Za-z0-9_.-])/(?:bin/|usr/bin(?:/|$)|tmp(?:/|$))")
VENV_BIN_RE = re.compile(r"(?:\.venv[/\\]bin[/\\]|(?:^|[/\\])bin[/\\]python)")
OS_WORDING_RE = re.compile(
    r"No such file or directory|cannot find the file|\(os error \d+\)",
    re.IGNORECASE,
)
KNOWN_COUNT_RE = re.compile(r"\b(\d+)\s+(host-known|scenarios?)\b")
VERDICT_COUNT_RE = re.compile(
    r"(?<![A-Za-z0-9?-])(?:PASS|SKIP|NOT-RUN)=(\d+)\b"
)
RUST_VERDICT_COUNT_RE = re.compile(
    r'"[^"\n]*(?<![A-Za-z0-9?-])(?:PASS|SKIP|NOT-RUN)=\d+\b[^"\n]*"'
)
RUST_KNOWN_COUNT_RE = re.compile(r'"[^"\n]*\b\d+\s+(?:host-known|scenarios?)\b[^"\n]*"')
RUST_TOTAL_RE = re.compile(
    r"(?:known|scenarios?|scenario_count)\.len\(\)\s*,\s*\d+|"
    r"len\(\s*(?:known|scenarios?|scenario_count)\s*\)\s*,\s*\d+"
)
PY_TOTAL_RE = re.compile(
    r"(?i)(?:^|[^a-z0-9])(?:host_known|known|scenarios?|scenario_count|peanuts)\b"
)
EXPECTED_ANCHORS = (
    "scripts/testlab.py",
    "crates/conformance/tests/golden/",
)
RUST_STRING_RE = re.compile(r'"(?:\\.|[^"\\])*"')


def _read_text(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace")


def scope_files(repo: Path) -> list[str]:
    """The files this check owns, in stable order."""
    found: set[str] = set()

    def add(path: Path) -> None:
        if path.is_file():
            found.add(path.relative_to(repo).as_posix())

    add(repo / "scripts" / "testlab.py")
    testlab_dir = repo / "scripts" / "testlab"
    if testlab_dir.is_dir():
        for path in testlab_dir.rglob("*"):
            if "__pycache__" in path.parts:
                continue
            add(path)
    tests_dir = repo / "tests"
    if tests_dir.is_dir():
        for path in tests_dir.glob("test_testlab_*.py"):
            add(path)
    conformance = repo / "crates" / "conformance"
    if conformance.is_dir():
        for path in conformance.rglob("*"):
            rel = path.relative_to(conformance)
            if "target" in rel.parts:
                continue
            add(path)
    return sorted(found)


def missing_anchors(repo: Path) -> list[str]:
    """The required roots of the checked tree that are absent."""
    missing: list[str] = []
    for rel in EXPECTED_ANCHORS:
        path = repo / rel
        if not (path.is_dir() if rel.endswith("/") else path.is_file()):
            missing.append(rel)
    return missing


def _is_testlab_test(rel: str) -> bool:
    return rel.startswith("tests/test_testlab_") and rel.endswith(".py")


def _is_conformance(rel: str) -> bool:
    return rel.startswith("crates/conformance/")


def _is_conformance_test(rel: str) -> bool:
    return rel.startswith("crates/conformance/tests/") and rel.endswith(".rs")


def _is_golden_data(rel: str) -> bool:
    path = Path(rel)
    if not _is_conformance(rel):
        return False
    if path.suffix in (".rs", ".py", ".toml", ".md"):
        return False
    if rel.startswith("crates/conformance/tests/golden/"):
        return True
    name = path.name.lower()
    return "golden" in name or "expected" in name


def _parse_allow_marker(line: str) -> tuple[str, str | None, str] | None:
    match = ALLOW_RE.search(line)
    if not match:
        return None
    rule = match.group(1)
    rest = (match.group(2) or "").strip()
    target: str | None = None
    reason = rest
    if rest.startswith("file="):
        parts = rest.split(None, 1)
        target = parts[0][len("file=") :].strip()
        reason = parts[1].strip() if len(parts) > 1 else ""
    return rule, target, reason


def _parents(tree: ast.AST) -> dict[ast.AST, ast.AST]:
    out: dict[ast.AST, ast.AST] = {}
    for node in ast.walk(tree):
        for child in ast.iter_child_nodes(node):
            out[child] = node
    return out


def _docstrings(tree: ast.AST) -> set[int]:
    docs: set[int] = set()
    for node in ast.walk(tree):
        if isinstance(
            node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)
        ):
            if (
                node.body
                and isinstance(node.body[0], ast.Expr)
                and isinstance(node.body[0].value, ast.Constant)
                and isinstance(node.body[0].value.value, str)
            ):
                docs.add(id(node.body[0].value))
    return docs


def _is_os_name(node: ast.AST) -> bool:
    return (
        isinstance(node, ast.Attribute)
        and node.attr == "name"
        and isinstance(node.value, ast.Name)
        and node.value.id == "os"
    )


def _is_sys_platform(node: ast.AST) -> bool:
    return (
        isinstance(node, ast.Attribute)
        and node.attr == "platform"
        and isinstance(node.value, ast.Name)
        and node.value.id == "sys"
    )


def _is_str(node: ast.AST, text: str) -> bool:
    return isinstance(node, ast.Constant) and node.value == text


def _condition_on_nt(node: ast.AST) -> bool | None:
    """True/False when the condition's value on Windows is known, else None."""
    if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.Not):
        value = _condition_on_nt(node.operand)
        return None if value is None else not value
    if isinstance(node, ast.BoolOp):
        values = [_condition_on_nt(value) for value in node.values]
        if isinstance(node.op, ast.Or):
            if any(value is True for value in values):
                return True
            if all(value is False for value in values):
                return False
        else:
            if any(value is False for value in values):
                return False
            if all(value is True for value in values):
                return True
        return None
    if isinstance(node, ast.Compare) and len(node.ops) == 1:
        left, right = node.left, node.comparators[0]
        op = node.ops[0]
        if isinstance(op, (ast.Eq, ast.NotEq)):
            eq = (
                (_is_os_name(left) and _is_str(right, "nt"))
                or (_is_os_name(right) and _is_str(left, "nt"))
                or (_is_sys_platform(left) and _is_str(right, "win32"))
                or (_is_sys_platform(right) and _is_str(left, "win32"))
            )
            if eq:
                return isinstance(op, ast.Eq)
    if (
        isinstance(node, ast.Call)
        and isinstance(node.func, ast.Attribute)
        and node.func.attr == "startswith"
        and _is_sys_platform(node.func.value)
        and node.args
        and _is_str(node.args[0], "win")
    ):
        return True
    return None


def _decorator_skips_on_nt(decorator: ast.AST) -> bool:
    if not isinstance(decorator, ast.Call):
        return False
    func = decorator.func
    name = func.attr if isinstance(func, ast.Attribute) else func.id if isinstance(func, ast.Name) else ""
    if name == "skip":
        return True
    if name in ("skipIf", "skipif"):
        return bool(decorator.args) and _condition_on_nt(decorator.args[0]) is True
    if name == "skipUnless":
        return bool(decorator.args) and _condition_on_nt(decorator.args[0]) is False
    return False


def _skipped_on_nt(node: ast.AST, parents: dict[ast.AST, ast.AST]) -> bool:
    current: ast.AST | None = node
    while current is not None:
        if isinstance(current, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            if any(_decorator_skips_on_nt(d) for d in current.decorator_list):
                return True
        current = parents.get(current)
    return False


def _has_as_posix(node: ast.AST) -> bool:
    return any(
        isinstance(child, ast.Attribute) and child.attr == "as_posix"
        for child in ast.walk(node)
    )


def _venv_compare_context(
    node: ast.AST, parents: dict[ast.AST, ast.AST]
) -> ast.AST | None:
    """The Compare or assertion/endswith call holding this path literal."""
    current = parents.get(node)
    while current is not None and not isinstance(current, (ast.stmt, ast.Module)):
        if isinstance(current, ast.Compare):
            return current
        if isinstance(current, ast.Call):
            func = current.func
            if (
                isinstance(func, ast.Attribute)
                and func.attr in ("endswith", "startswith")
            ):
                return current
            name = (
                func.attr
                if isinstance(func, ast.Attribute)
                else func.id
                if isinstance(func, ast.Name)
                else ""
            )
            if name in (
                "assertIn",
                "assertNotIn",
                "assertEqual",
                "assertNotEqual",
                "assertTrue",
                "assertFalse",
            ):
                return current
        current = parents.get(current)
    return None


def _collect_allowances(
    repo: Path,
    files: list[str],
    problems: list[tuple[str, int, str, str]],
) -> tuple[set[tuple[str, str, int]], set[tuple[str, str, int]]]:
    line_allows: set[tuple[str, str, int]] = set()
    file_allows: set[tuple[str, str, int]] = set()
    known_files = set(files)
    for rel in files:
        try:
            lines = _read_text(repo / rel).splitlines()
        except OSError as exc:
            problems.append((rel, 1, "check", f"cannot read file: {exc}"))
            continue
        for lineno, line in enumerate(lines, 1):
            parsed = _parse_allow_marker(line)
            if parsed is None:
                continue
            rule, target, reason = parsed
            if rule not in RULES:
                problems.append((rel, lineno, "allow", f"unknown rule {rule!r}"))
                continue
            if not reason:
                problems.append((rel, lineno, "allow", f"missing reason for {rule}"))
                continue
            if target is not None:
                target_path, sep, target_line = target.rpartition(":")
                if not sep or not target_line.isdigit():
                    target_path, target_line = target, ""
                target_path = target_path.replace("\\", "/").removeprefix("./")
                if target_path not in known_files:
                    problems.append(
                        (
                            rel,
                            lineno,
                            "allow",
                            f"file={target_path} is not in the checked scope",
                        )
                    )
                    continue
                line_number = int(target_line) if target_line else 0
                file_allows.add((rule, target_path, line_number))
            else:
                line_allows.add((rule, rel, lineno))
    return line_allows, file_allows


def _allow(
    rule: str,
    rel: str,
    lineno: int,
    line_allows: set[tuple[str, str, int]],
    file_allows: set[tuple[str, str, int]],
) -> bool:
    return (
        (rule, rel, lineno) in line_allows
        or (rule, rel, 0) in file_allows
        or (rule, rel, lineno) in file_allows
    )


def _add_hit(
    hits: list[tuple[str, int, str, str]],
    rel: str,
    lineno: int,
    rule: str,
    message: str,
) -> None:
    item = (rel, lineno, rule, message)
    if item not in hits:
        hits.append(item)


def _check_python(
    rel: str,
    source: str,
    hits: list[tuple[str, int, str, str]],
    problems: list[tuple[str, int, str, str]],
    *,
    is_test: bool,
) -> None:
    try:
        tree = ast.parse(source)
    except SyntaxError as exc:
        problems.append((rel, exc.lineno or 1, "check", f"cannot parse Python: {exc.msg}"))
        return
    parents = _parents(tree)
    docs = _docstrings(tree)

    for node in ast.walk(tree):
        if not isinstance(node, ast.Constant) or not isinstance(node.value, str):
            continue
        text = node.value
        is_doc = id(node) in docs
        lineno = getattr(node, "lineno", 1)

        for tag in NDK_TAGS:
            if tag in text:
                ancestor: ast.AST | None = node
                in_helper = False
                while ancestor is not None:
                    if (
                        isinstance(ancestor, ast.FunctionDef)
                        and ancestor.name == "_ndk_host_tag"
                    ):
                        in_helper = True
                        break
                    ancestor = parents.get(ancestor)
                if not in_helper:
                    _add_hit(
                        hits,
                        rel,
                        lineno,
                        "ndk-host-tag",
                        f"literal NDK host tag {tag!r}; use testlab._ndk_host_tag()",
                    )
                    break

        if not is_doc and VENV_BIN_RE.search(text):
            context = _venv_compare_context(node, parents)
            if context is not None and not _has_as_posix(context):
                _add_hit(
                    hits,
                    rel,
                    lineno,
                    "venv-bin-compare",
                    "path literal compared as a string; compare Path(py).as_posix() instead",
                )

        if is_test and not is_doc:
            if (
                POSIX_ABS_RE.search(text)
                and not _skipped_on_nt(node, parents)
            ):
                match = POSIX_ABS_RE.search(text)
                assert match is not None
                _add_hit(
                    hits,
                    rel,
                    lineno,
                    "posix-abs-path",
                    f"POSIX-only path literal {match.group(0)!r} in a test not skipped on nt",
                )

            if KNOWN_COUNT_RE.search(text):
                match = KNOWN_COUNT_RE.search(text)
                assert match is not None
                _add_hit(
                    hits,
                    rel,
                    lineno,
                    "literal-count",
                    f"literal count {match.group(0)!r}; derive it instead of hardcoding it",
                )
            if VERDICT_COUNT_RE.search(text):
                match = VERDICT_COUNT_RE.search(text)
                assert match is not None
                _add_hit(
                    hits,
                    rel,
                    lineno,
                    "literal-count",
                    f"literal verdict count {match.group(0)!r}; derive it instead of hardcoding it",
                )

    if is_test:
        for node in ast.walk(tree):
            if isinstance(node, ast.Call):
                func = node.func
                name = (
                    func.attr
                    if isinstance(func, ast.Attribute)
                    else func.id
                    if isinstance(func, ast.Name)
                    else ""
                )
                if name in ("assertEqual", "assertNotEqual"):
                    args = node.args
                    if len(args) >= 2:
                        left, right = args[0], args[1]
                        len_node = None
                        count_node = None
                        if (
                            isinstance(left, ast.Call)
                            and isinstance(left.func, ast.Name)
                            and left.func.id == "len"
                            and isinstance(right, ast.Constant)
                            and isinstance(right.value, int)
                        ):
                            len_node, count_node = left, right
                        elif (
                            isinstance(right, ast.Call)
                            and isinstance(right.func, ast.Name)
                            and right.func.id == "len"
                            and isinstance(left, ast.Constant)
                            and isinstance(left.value, int)
                        ):
                            len_node, count_node = right, left
                        if len_node is not None and count_node is not None:
                            target = ast.unparse(len_node.args[0]) if len_node.args else ""
                            if PY_TOTAL_RE.search(target):
                                _add_hit(
                                    hits,
                                    rel,
                                    getattr(node, "lineno", 1),
                                    "literal-count",
                                    f"literal total {count_node.value} for {target}; derive it instead",
                                )


def _check_rust_test(
    rel: str,
    lines: list[str],
    hits: list[tuple[str, int, str, str]],
) -> None:
    skipped = _rust_skipped_lines(lines)
    for lineno, line in enumerate(lines, 1):
        code = _rust_without_comments(line)
        for literal in RUST_STRING_RE.findall(code):
            match = POSIX_ABS_RE.search(literal)
            if match and lineno not in skipped:
                _add_hit(
                    hits,
                    rel,
                    lineno,
                    "posix-abs-path",
                    f"POSIX-only path literal {match.group(0)!r} in a Rust test not skipped on nt",
                )
                break
        if VENV_BIN_RE.search(line) and ("ends_with" in line or "starts_with" in line or "==" in line):
            if "as_posix" not in line and "replace" not in line:
                _add_hit(
                    hits,
                    rel,
                    lineno,
                    "venv-bin-compare",
                    "path literal compared as a string; compare the normalized POSIX path",
                )
        if RUST_VERDICT_COUNT_RE.search(line) or RUST_KNOWN_COUNT_RE.search(line):
            _add_hit(
                hits,
                rel,
                lineno,
                "literal-count",
                "literal scenario/known/verdict count; derive it instead of hardcoding it",
            )
        if RUST_TOTAL_RE.search(line):
            _add_hit(
                hits,
                rel,
                lineno,
                "literal-count",
                "literal scenario/known total; derive it instead of hardcoding it",
            )


def _rust_without_comments(line: str) -> str:
    out: list[str] = []
    in_string = False
    escaped = False
    index = 0
    while index < len(line):
        char = line[index]
        if in_string:
            out.append(char)
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            index += 1
            continue
        if char == '"':
            in_string = True
            out.append(char)
            index += 1
            continue
        if char == "/" and index + 1 < len(line) and line[index + 1] == "/":
            break
        out.append(char)
        index += 1
    text = "".join(out)
    return re.sub(r"/\*.*?\*/", "", text)


def _rust_skip_attribute(line: str) -> bool:
    stripped = line.strip()
    if not stripped.startswith("#["):
        return False
    if re.match(r"#\[\s*ignore\b", stripped):
        return True
    if "cfg_attr" in stripped and "windows" in stripped and "ignore" in stripped:
        return True
    return "cfg" in stripped and "not" in stripped and "windows" in stripped


def _rust_skipped_lines(lines: list[str]) -> set[int]:
    """Lines inside a test or module that is skipped on Windows."""
    skipped: set[int] = set()
    pending_skip = False
    in_skipped_block = False
    depth = 0
    saw_open = False
    for lineno, raw in enumerate(lines, 1):
        code = _rust_without_comments(raw)
        stripped = code.strip()
        braces = RUST_STRING_RE.sub('""', code)
        if in_skipped_block:
            skipped.add(lineno)
            if "{" in braces:
                saw_open = True
            depth += braces.count("{") - braces.count("}")
            if saw_open and depth <= 0:
                in_skipped_block = False
            continue
        if stripped.startswith("#["):
            if _rust_skip_attribute(stripped):
                pending_skip = True
            continue
        if pending_skip and re.search(r"\b(?:fn|mod)\s+\w+", stripped):
            in_skipped_block = True
            skipped.add(lineno)
            if "{" in braces:
                saw_open = True
            depth = braces.count("{") - braces.count("}")
            if saw_open and depth <= 0:
                in_skipped_block = False
            elif "{" not in braces and ";" in braces:
                in_skipped_block = False
            pending_skip = False
            continue
        if stripped:
            pending_skip = False
    return skipped


def _check_golden(
    rel: str,
    lines: list[str],
    hits: list[tuple[str, int, str, str]],
) -> None:
    suffix = Path(rel).suffix
    for lineno, line in enumerate(lines, 1):
        has_backslash = "\\\\" in line if suffix == ".json" else "\\" in line
        if has_backslash:
            _add_hit(
                hits,
                rel,
                lineno,
                "golden-os-text",
                "golden expectation has a backslash path; normalize it or allow this line",
            )
        match = OS_WORDING_RE.search(line)
        if match:
            _add_hit(
                hits,
                rel,
                lineno,
                "golden-os-text",
                f"golden expectation has OS-specific wording {match.group(0)!r}; normalize it or allow this line",
            )


def hits(
    repo: Path = REPO,
    files: list[str] | None = None,
) -> list[str]:
    repo = Path(repo)
    files = scope_files(repo) if files is None else sorted(files)
    problems: list[tuple[str, int, str, str]] = []
    raw_hits: list[tuple[str, int, str, str]] = []
    line_allows, file_allows = _collect_allowances(repo, files, problems)

    for rel in files:
        try:
            text = _read_text(repo / rel)
        except OSError as exc:
            problems.append((rel, 1, "check", f"cannot read file: {exc}"))
            continue
        if "\0" in text[:8192]:
            continue
        lines = text.splitlines()

        if rel.endswith(".py"):
            _check_python(
                rel,
                text,
                raw_hits,
                problems,
                is_test=_is_testlab_test(rel),
            )
        else:
            for lineno, line in enumerate(lines, 1):
                for tag in NDK_TAGS:
                    if tag in line:
                        _add_hit(
                            raw_hits,
                            rel,
                            lineno,
                            "ndk-host-tag",
                            f"literal NDK host tag {tag!r}; use testlab._ndk_host_tag()",
                        )
            if _is_conformance_test(rel):
                _check_rust_test(rel, lines, raw_hits)
            elif _is_golden_data(rel):
                _check_golden(rel, lines, raw_hits)

    kept = [
        (rel, lineno, rule, message)
        for rel, lineno, rule, message in raw_hits
        if not _allow(rule, rel, lineno, line_allows, file_allows)
    ]
    all_items = sorted(problems + kept)
    return [f"{rel}:{lineno}: {rule}: {message}" for rel, lineno, rule, message in all_items]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    parser.add_argument(
        "--root",
        default=str(REPO),
        help="checkout to inspect (default: this repository)",
    )
    args = parser.parse_args(argv)
    root = Path(args.root)
    if not root.is_dir():
        print(f"check_portability: {root} is not a directory", file=sys.stderr)
        return 1
    files = scope_files(root)
    missing = missing_anchors(root)
    if not files or missing:
        reasons: list[str] = []
        if not files:
            reasons.append("scope is empty")
        if missing:
            reasons.append("missing expected anchor(s): " + ", ".join(missing))
        print(
            f"check_portability: {'; '.join(reasons)} under {root}",
            file=sys.stderr,
        )
        return 1
    found = hits(root, files)
    if found:
        for line in found:
            print(line, file=sys.stderr)
        print(f"check_portability: {len(found)} issue(s)", file=sys.stderr)
        return 1
    print(f"check_portability: ok ({len(files)} files)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
