"""The replay corpus: captured frames replayed with nxreplay by several builds ("variants": old, new, poison) and judged.

  testlab.py corpus run   --corpus corpus.tsv --variant old=<dir> --variant new=<dir> [--variant poison=<dir>,KEY=VAL...]
                          [--serial S] [--package P] [--warm 5] [--repeat 3] [--out DIR]
  testlab.py corpus judge <report.json> [--baseline old] [--max-spread 3]
  testlab.py corpus job   <the run arguments> --job <script.sh>     a q.sh job script that runs `corpus run` on the device

corpus.tsv (a local work folder, never a repository: captures are game data) has the columns
  id, title_id, build, scene, capture_path, frame, device_class, tags      (tags comma separated; # starts a comment)
capture_path is the capture on the device. A variant is a folder with nxreplay and libnxhost.so built for the device, and
optional KEY=VAL settings for the replay (the poison variant: the build with the poison switch on; give it --expect-fail).
A <title_id>.profile.bin in the variant's folder is that build's game profile (engine/peanuts/profile/gen_runtime_profile.py
profile <title_id> <file>, from the same tree): needed when the test app's own profile has another layout than the build's.
Paths and values in --variant cannot hold commas. The device's work folder (/data/local/tmp/testlab-corpus) is removed after a run.

Per frame and variant the run records nxreplay's exit (0 equal to the live frame, 1 differs, 2 cannot replay), the largest
pixel difference, and the median over the fresh processes of each process's best warm GPU and CPU time, with their spread
((max - min) / median). The judgement fails a variant on a frame when it exits worse than the baseline (1 differs, 2 cannot replay), draws
another frame than the baseline (its digest differs from the baseline's single digest: the gate, old path against new path) or differs in more
pixels, fails the run when the baseline cannot replay a frame, and flags a GPU spread above --max-spread percent. A variant run with the pass
planner's shadow (DM_VK_RG_SHADOW=1) reports nxreplay's last "render graph comparison" line per frame, in a table of its own (not gated).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import shlex
import statistics
import subprocess
import sys
from dataclasses import asdict, dataclass, field
from pathlib import Path

from .errors import EnvironmentProblem, InputError

COLUMNS = ("id", "title_id", "build", "scene", "capture_path", "frame", "device_class", "tags")
REMOTE = "/data/local/tmp/testlab-corpus"
TITLE_RE = re.compile(r"^[0-9A-Fa-f]{16}$")
ID_RE = re.compile(r"^[A-Za-z0-9_.-]+$")
PROFILE_MAGIC = b"RPNP"   # DM_PROFILE_MAGIC (engine/peanuts/profile/profile_rt.h) as stored, little endian
REPLAY_TIMEOUT_S = 900   # one frame, all its processes, on the device


@dataclass
class Frame:
    id: str
    title_id: str
    build: str
    scene: str
    capture_path: str
    frame: str
    device_class: str
    tags: list[str]


@dataclass
class Variant:
    name: str
    path: Path
    env: dict[str, str] = field(default_factory=dict)


@dataclass
class Result:
    frame: str
    variant: str
    exit: int
    processes: int = 0
    matched: int = 0
    max_pixels: int | None = None
    gpu_ms: float | None = None
    gpu_spread_pct: float | None = None
    cpu_ms: float | None = None
    note: str = ""
    digests: list[str] = field(default_factory=list)   # the frame's digests over all its replays, each once (the gate compares old against new)
    shadow: str = ""   # the last "render graph comparison:" line of the replay (DM_VK_RG_SHADOW), the pass planner's shadow against the replay


def read_corpus(path: Path) -> list[Frame]:
    frames, seen = [], set()
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        cols = line.split("\t")
        if cols[0] == "id":
            continue
        if len(cols) != len(COLUMNS):
            raise InputError(f"{path}:{n}: {len(cols)} columns, want {len(COLUMNS)} ({', '.join(COLUMNS)})")
        f = Frame(*cols[:7], tags=[t for t in cols[7].split(",") if t])
        if not ID_RE.match(f.id):
            raise InputError(f"{path}:{n}: id {f.id!r}: letters, digits, '_', '.', '-' only (it names files)")
        if f.id in seen:
            raise InputError(f"{path}:{n}: id {f.id} twice")
        if not TITLE_RE.match(f.title_id):
            raise InputError(f"{path}:{n}: title_id {f.title_id!r} is not 16 hex digits")
        if not f.capture_path.startswith("/"):
            raise InputError(f"{path}:{n}: capture_path must be a device path")
        seen.add(f.id)
        frames.append(f)
    if not frames:
        raise InputError(f"{path}: no frames")
    return frames


def parse_variant(spec: str) -> Variant:
    name, sep, rest = spec.partition("=")
    if not sep or not name.isidentifier():
        raise InputError(f"--variant {spec!r}: expected name=<dir>[,KEY=VAL...]")
    parts = rest.split(",")
    env = {}
    for kv in parts[1:]:
        k, sep, v = kv.partition("=")
        if not sep or not re.fullmatch(r"[A-Z][A-Z0-9_]*", k):
            raise InputError(f"--variant {spec!r}: setting {kv!r} is not KEY=VAL")
        env[k] = v
    return Variant(name, Path(parts[0]), env)


_BEST = re.compile(r"best of the warm replays: submits CPU ([\d.]+) ms, GPU (-?[\d.]+) ms")
_MEDIAN = re.compile(r"median of the warm replays: submits CPU ([\d.]+) ms, GPU (-?[\d.]+) ms")
_PIX = re.compile(r"replay \d+: (\d+) pixels differ")
_EXIT = re.compile(r"^exit=(\d+)\s*$", re.M)
_MATCH = re.compile(r"(\d+) of (\d+) fresh replays match the live frame")
_DIGEST = re.compile(r"replay \d+: digest ([0-9a-f]{64}) (?:==|!=) live")
_SHADOW = re.compile(r"render graph comparison: (.*)")
_ONE = re.compile(r"replay \d+: submits CPU ([\d.]+) ms \(recording[^)]*\), GPU (-?[\d.]+) ms")


def spread_pct(values: list[float]) -> float | None:
    if len(values) < 2:
        return 0.0 if values else None
    med = statistics.median(values)
    return 100.0 * (max(values) - min(values)) / med if med > 0 else None


def parse_replay(text: str, frame: str, variant: str) -> Result:
    """nxreplay's output for one frame (--repeat n --warm m, then `echo exit=$?`)"""
    m = _EXIT.search(text)
    res = Result(frame, variant, int(m.group(1)) if m else 2)
    best = _MEDIAN.findall(text) or _BEST.findall(text) or _ONE.findall(text)   # --warm 1 prints no "best of" line: each process's one replay is its value
    gpu = [float(g) for _, g in best if float(g) > 0]
    cpu = [float(c) for c, _ in best]
    if gpu:
        res.gpu_ms = round(statistics.median(gpu), 3)
        sp = spread_pct(gpu)
        res.gpu_spread_pct = None if sp is None else round(sp, 2)
    if cpu:
        res.cpu_ms = round(statistics.median(cpu), 3)
    res.digests = sorted(set(_DIGEST.findall(text)))
    sh = _SHADOW.findall(text)
    res.shadow = sh[-1].strip() if sh else ""
    px = [int(p) for p in _PIX.findall(text)]
    res.max_pixels = max(px) if px else (0 if res.exit == 0 else None)
    mm = _MATCH.search(text)
    if mm:
        res.matched, res.processes = int(mm.group(1)), int(mm.group(2))
    else:
        res.processes = len(_BEST.findall(text)) or (1 if m else 0)
        res.matched = res.processes if res.exit == 0 else 0
    red = [ln for ln in text.splitlines() if "[RED] nxreplay:" in ln or ln.startswith("profile:") or ln.startswith("[RED] ")]
    if res.exit not in (0, 1):   # anything but "equal" or "differs" (2, a timeout 124, not runnable 126 / 127, a signal 128+) cannot be compared
        res.note = f"exit {res.exit}" + (": " + red[0].split("[RED] nxreplay:", 1)[-1].strip()[:200] if red else "") if m else "no exit status in the output"
        if res.exit == 124:
            res.note = "timed out on the device"
        elif res.exit == 125:
            res.note = "setup failed on the device"
        res.exit = 2
    elif red and res.exit:
        res.note = red[0].split("[RED] nxreplay:", 1)[-1].strip()[:200]
    return res


def judge(results: list[Result], baseline: str, max_spread: float, expect_fail: tuple[str, ...] = ()) -> tuple[list[dict], int]:
    """One row per frame and variant other than the baseline; exit 1 when any fails. A variant fails on a frame when it exits worse than the
    baseline, or draws another frame (its digests are not the baseline's one digest: old path against new path), or differs in more pixels.
    A baseline that cannot replay a frame (exit 2) fails the run too: then nothing was compared. A variant in expect_fail (a poison
    build) must differ where the baseline matches; matching there means the corpus cannot see what that variant breaks."""
    by = {(r.frame, r.variant): r for r in results}
    if baseline not in {r.variant for r in results}:
        raise InputError(f"baseline {baseline!r} is not among the variants")
    rows, bad = [], 0
    for r in results:
        if r.variant == baseline:
            if r.exit == 2:
                bad += 1
                rows.append({"frame": r.frame, "variant": r.variant, "verdict": "BASELINE-RED", "why": r.note or "exit 2: not replayed",
                             "gpu_ms": r.gpu_ms, "gpu_delta_pct": None, "cpu_ms": r.cpu_ms, "max_pixels": r.max_pixels})
            continue
        b = by.get((r.frame, baseline))
        verdict, why = "PASS", []
        if r.variant in expect_fail:
            if b is not None and b.exit == 0 and r.exit == 0:
                verdict = "FAIL"
                why.append("matches the live frame where it must differ (the corpus does not see this variant's change)")
            elif r.exit == 2:
                verdict = "FAIL"
                why.append(f"exit 2: not replayed ({r.note})" if r.note else "exit 2: not replayed")
            else:
                why.append("differs as expected" if r.exit == 1 else (f"no {baseline} row" if b is None else "baseline differs too: not a check"))
        elif b is None:
            verdict = "FAIL" if r.exit != 0 else "PASS"
            why.append(f"no {baseline} row" + (f", exit {r.exit}" if r.exit else ""))
        elif r.exit > b.exit:
            verdict = "FAIL"
            why.append(f"exit {r.exit}, {baseline} exit {b.exit}" + (f" ({r.note})" if r.note else ""))
        elif r.digests and len(b.digests) == 1 and set(r.digests) != set(b.digests):
            verdict = "FAIL"   # the gate: the new path draws the frame as the old one did (render-graph spec 03), whatever either does against the live frame
            other = next(d for d in r.digests if d != b.digests[0])
            why.append(f"digest {other[:12]} differs from {baseline}'s {b.digests[0][:12]}" + (f" ({len(r.digests)} digests over its replays)" if len(r.digests) > 1 else ""))
        elif r.exit != 0 and r.max_pixels is not None and b.max_pixels is not None and r.max_pixels > b.max_pixels:
            verdict = "FAIL"
            why.append(f"{r.max_pixels} pixels differ, {baseline} {b.max_pixels}")
        elif r.exit != 0:
            verdict = "SAME"
            why.append(f"exit {r.exit} as {baseline}")
        if len(b.digests if b else []) > 1 and r.variant not in expect_fail:
            why.append(f"digest gate skipped: {baseline} draws {len(b.digests)} different frames over its replays")
        if r.gpu_spread_pct is not None and r.gpu_spread_pct > max_spread:
            why.append(f"GPU spread {r.gpu_spread_pct:.1f} % > {max_spread:g} %")
            if verdict == "PASS":
                verdict = "UNSTABLE"
        delta = None
        if b and b.gpu_ms and r.gpu_ms:
            delta = round(100.0 * (r.gpu_ms - b.gpu_ms) / b.gpu_ms, 2)
        bad += verdict == "FAIL"
        rows.append({"frame": r.frame, "variant": r.variant, "verdict": verdict, "why": "; ".join(why),
                     "gpu_ms": r.gpu_ms, "gpu_delta_pct": delta, "cpu_ms": r.cpu_ms, "max_pixels": r.max_pixels})
    return rows, 1 if bad else 0


def markdown(results: list[Result], rows: list[dict]) -> str:
    out = ["| Frame | Variant | Exit | Matched | Max pixels | GPU ms (spread) | CPU ms | Verdict |", "|---|---|---|---|---|---|---|---|"]
    verdicts = {(r["frame"], r["variant"]): r for r in rows}
    for r in results:
        v = verdicts.get((r.frame, r.variant))
        gpu = "-" if r.gpu_ms is None else f"{r.gpu_ms:.2f} ({r.gpu_spread_pct:.1f} %)"
        cpu = "-" if r.cpu_ms is None else f"{r.cpu_ms:.2f}"
        verdict = "baseline" if v is None else v["verdict"] + (f": {v['why']}" if v["why"] else "")
        out.append(f"| {r.frame} | {r.variant} | {r.exit} | {r.matched}/{r.processes} | {'-' if r.max_pixels is None else r.max_pixels} | {gpu} | {cpu} | {verdict} |")
    shadow = [r for r in results if r.shadow]
    if shadow:   # the pass planner's shadow (DM_VK_RG_SHADOW) against what the replay did, per frame and variant: reported, not gated
        out += ["", "| Frame | Variant | Render graph comparison |", "|---|---|---|"] + [f"| {r.frame} | {r.variant} | {r.shadow.replace('|', '/')} |" for r in shadow]
    return "\n".join(out) + "\n"


# ---------- the device side (inside a q.sh job: no lease taken here) ----------

def _adb(serial: str, *args: str, timeout: int = 600, binary: bool = False) -> subprocess.CompletedProcess:
    cmd = ["adb"] + (["-s", serial] if serial else []) + list(args)
    try:
        if binary:
            return subprocess.run(cmd, capture_output=True, stdin=subprocess.DEVNULL, timeout=timeout)
        return subprocess.run(cmd, capture_output=True, encoding="utf-8", errors="replace", stdin=subprocess.DEVNULL, timeout=timeout)
    except subprocess.TimeoutExpired as exc:
        raise EnvironmentProblem(f"adb {' '.join(args[:2])}: no answer in {timeout} s") from exc
    except OSError as exc:
        raise EnvironmentProblem(f"adb: {exc}") from exc


def _adb_ok(serial: str, *args: str) -> str:
    r = _adb(serial, *args)
    if r.returncode:
        raise EnvironmentProblem(f"adb {' '.join(args)[:120]}: {(r.stdout + r.stderr).strip()[-200:]}")
    return r.stdout


def _remote_md5(serial: str, path: str) -> str:
    r = _adb(serial, "shell", f"md5sum {shlex.quote(path)} 2>/dev/null")
    return (r.stdout.split() or [""])[0]


def _push_checked(serial: str, local: Path, remote: str) -> None:
    want = hashlib.md5(local.read_bytes()).hexdigest()
    r = _adb(serial, "push", str(local), remote)
    if r.returncode or _remote_md5(serial, remote) != want:
        raise InputError(f"push of {local} did not arrive whole: {(r.stdout + r.stderr).strip()[-200:]}")


def _profile(serial: str, package: str, title_id: str, out: Path) -> str:
    """The title's profile, copied from the test app (debuggable: run-as) to the device's work folder; refused unless it is one"""
    r = _adb(serial, "exec-out", "run-as", package, "cat", f"files/peanuts/profiles/{title_id}.profile.bin", binary=True)
    data = r.stdout or b""
    if r.returncode or not data.startswith(PROFILE_MAGIC):
        head = data[:100].decode("utf-8", "replace").strip() or (r.stderr or b"").decode("utf-8", "replace").strip()[:100]
        raise InputError(f"{package}: no profile for {title_id} ({head or 'empty'}): build the game in a debuggable test app first")
    local = out / f"profile-{title_id}.bin"
    local.write_bytes(data)
    remote = f"{REMOTE}/{title_id}.profile.bin"
    _push_checked(serial, local, remote)
    return remote


def run(frames: list[Frame], variants: list[Variant], serial: str, package: str, warm: int, repeat: int, out: Path) -> list[Result]:
    """Replays every frame with every variant; the device's work folder is removed afterwards (it holds profiles and builds)"""
    out.mkdir(parents=True, exist_ok=True)
    for v in variants:
        for f in ("nxreplay", "libnxhost.so"):
            if not (v.path / f).is_file():
                raise InputError(f"variant {v.name}: {v.path / f} missing")
        for own in v.path.glob("*.profile.bin"):   # its own game profiles: checked before any replay
            if not own.read_bytes().startswith(PROFILE_MAGIC):
                raise InputError(f"variant {v.name}: {own} is not a game profile")
    _adb_ok(serial, "get-state")
    results: list[Result] = []
    try:
        _adb_ok(serial, "shell", f"rm -rf {REMOTE} && mkdir -p {REMOTE}/out")
        titles = sorted({f.title_id for f in frames})
        profiles = {t: _profile(serial, package, t, out) for t in titles if any(not (v.path / f"{t}.profile.bin").is_file() for v in variants)}
        for v in variants:
            rd = f"{REMOTE}/{v.name}"
            _adb_ok(serial, "shell", f"mkdir -p {rd}")
            for name in ("libnxhost.so", "nxreplay"):
                _push_checked(serial, v.path / name, f"{rd}/{name}")
            _adb_ok(serial, "shell", f"chmod 755 {rd}/nxreplay")
            own = {t: v.path / f"{t}.profile.bin" for t in titles if (v.path / f"{t}.profile.bin").is_file()}   # the variant's own profiles win
            for t, local in own.items():
                _push_checked(serial, local, f"{rd}/{t}.profile.bin")
            for f in frames:
                # DM_VK_GPU_FLOOR=100 holds the GPU clock floor so replays time alike (TESTING.md); a variant's own settings win
                prof = f"{rd}/{f.title_id}.profile.bin" if f.title_id in own else profiles[f.title_id]
                env = {"DM_PROFILE_PATH": prof, "DM_VK_GPU_FLOOR": "100", **v.env, "LD_LIBRARY_PATH": rd}
                envs = " ".join(f"{k}={shlex.quote(val)}" for k, val in env.items())
                cmd = (f"cd {rd} || {{ echo 'setup: no {rd}'; echo exit=125; exit 0; }}; {envs} timeout -s KILL {REPLAY_TIMEOUT_S} ./nxreplay {shlex.quote(f.capture_path)} "
                       f"--warm {warm} --repeat {repeat} --out {REMOTE}/out --no-png; echo exit=$?")
                r = _adb(serial, "shell", cmd, timeout=REPLAY_TIMEOUT_S + 120)
                text = r.stdout + r.stderr
                (out / f"{f.id}.{v.name}.txt").write_text(text, encoding="utf-8")
                if r.returncode or not _EXIT.search(text):
                    raise EnvironmentProblem(f"{f.id} {v.name}: adb shell ended without an exit status (rc {r.returncode}): {text.strip()[-200:]}")
                res = parse_replay(text, f.id, v.name)
                results.append(res)
                print(f"{f.id} {v.name}: exit {res.exit}, GPU {res.gpu_ms} ms ({res.gpu_spread_pct} %), pixels {res.max_pixels}", flush=True)
    finally:
        if results:
            (out / "corpus-results.partial.json").write_text(json.dumps([asdict(r) for r in results], indent=1), encoding="utf-8")
        try:   # replays a timeout left behind (--repeat children), then the work folder; never hides the error that got here
            # by process name: pkill -f matched this shell's own command line on the RG406V (adb rc 137) and killed it before rm ran
            _adb(serial, "shell", f"pkill -9 -x nxreplay ; rm -rf {REMOTE}", timeout=30)
        except (EnvironmentProblem, OSError):
            pass
    return results


def cmd_corpus(args: argparse.Namespace) -> int:
    if args.corpus_cmd == "judge":
        data = json.loads(Path(args.report).read_text(encoding="utf-8"))
        results = [Result(**r) for r in data["results"]]
        rows, rc = judge(results, args.baseline, args.max_spread, tuple(args.expect_fail))
        print(markdown(results, rows), end="")
        return rc
    frames = read_corpus(Path(args.corpus))
    variants = [parse_variant(s) for s in args.variant]
    if len({v.name for v in variants}) != len(variants):
        raise InputError("two variants with one name")
    if args.baseline not in {v.name for v in variants}:
        raise InputError(f"--baseline {args.baseline}: no such variant")
    for name in args.expect_fail:
        if name not in {v.name for v in variants} or name == args.baseline:
            raise InputError(f"--expect-fail {name}: not a variant other than the baseline")
    for v in variants:
        for f in ("nxreplay", "libnxhost.so"):
            if not (v.path / f).is_file():
                raise InputError(f"variant {v.name}: {v.path / f} missing")
    if args.corpus_cmd == "job":
        argv = [sys.executable, str(Path(__file__).resolve().parents[1] / "testlab.py"), "corpus", "run", "--corpus", str(Path(args.corpus).resolve()),
                "--warm", str(args.warm), "--repeat", str(args.repeat), "--baseline", args.baseline, "--max-spread", str(args.max_spread), "--package", args.package]
        for name in args.expect_fail:
            argv += ["--expect-fail", name]
        for v in variants:
            argv += ["--variant", f"{v.name}={v.path.resolve()}" + "".join(f",{k}={val}" for k, val in v.env.items())]
        script = ("#!/usr/bin/env bash\n# testlab corpus replay (q.sh job: no lease, nothing of the app is changed; the replayer runs as the shell user)\n"
                  "export MSYS_NO_PATHCONV=1 PYTHONUTF8=1\nset -u\n"
                  + " ".join(shlex.quote(a) for a in argv) + ' --serial "${ANDROID_SERIAL:?}" --out "${JOB_OUT:?}/corpus"\n')
        Path(args.job).write_text(script, encoding="utf-8", newline="\n")
        print(f"wrote {args.job}: bash devenv/thor/q.sh --dev <device> submit <name> {args.job} <minutes>")
        return 0
    out = Path(args.out)
    results = run(frames, variants, args.serial or "", args.package, args.warm, args.repeat, out)
    rows, rc = judge(results, args.baseline, args.max_spread, tuple(args.expect_fail))
    report = {"schema": "peanuts-corpus/1", "baseline": args.baseline, "warm": args.warm, "repeat": args.repeat,
              "variants": [{"name": v.name, "path": str(v.path), "env": v.env} for v in variants],
              "results": [asdict(r) for r in results], "verdicts": rows}
    (out / "corpus-report.json").write_text(json.dumps(report, indent=1), encoding="utf-8")
    md = markdown(results, rows)
    (out / "corpus-report.md").write_text(md, encoding="utf-8")
    print(md, end="")
    return rc


def add_parser(sub) -> None:
    corpus = sub.add_parser("corpus", help="replay the frame corpus with several builds and judge them")
    cs = corpus.add_subparsers(dest="corpus_cmd", required=True)
    for name in ("run", "job"):
        p = cs.add_parser(name, help="replay on a device (inside a q.sh job)" if name == "run" else "write a q.sh job script for `corpus run`")
        p.add_argument("--corpus", required=True, help="corpus.tsv (local work folder)")
        p.add_argument("--variant", action="append", required=True, metavar="NAME=DIR[,KEY=VAL...]")
        p.add_argument("--baseline", default="old", help="the variant others are judged against (default old)")
        p.add_argument("--package", default="dev.peanuts.android.test", help="the test app holding the titles' profiles")
        p.add_argument("--warm", type=int, default=5)
        p.add_argument("--repeat", type=int, default=3)
        p.add_argument("--max-spread", type=float, default=3.0, help="GPU spread percent above which a frame is UNSTABLE")
        p.add_argument("--expect-fail", action="append", default=[], metavar="NAME", help="a variant that must differ where the baseline matches (poison)")
        if name == "run":
            p.add_argument("--serial", default="")
            p.add_argument("--out", default="corpus-out")
        else:
            p.add_argument("--job", required=True, help="the job script to write")
    j = cs.add_parser("judge", help="judge a corpus-report.json again")
    j.add_argument("report")
    j.add_argument("--baseline", default="old")
    j.add_argument("--max-spread", type=float, default=3.0)
    j.add_argument("--expect-fail", action="append", default=[], metavar="NAME")
