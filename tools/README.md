# tools

Development and diagnostic tools a developer runs by hand: disassembly, GPU profiles, lint, coverage, regression maps. No Android
build and no phone uses them, `app/build.gradle` packs none of them into `tools.zip`, and Peanuts Native Builder does not copy
this folder.

| Files | What they are |
|---|---|
| `sdis.py`, `nso_fnmap.py`, `il2cpp_sym.py`, `insn_census.py`, `nvn_slots_got.py`, `gen_protos.py`, `ghidra/` | reading a game's code: disassembly with symbols, carrying offsets to a new build, the NVN prototype table, a Ghidra decompile script |
| `gpuprof.py`, `longframes.py`, `passgpu_top.py`, `tbdr_*.py`, `library_caps.py`, `shader_regressions.py`, `dmsh_dryrun.py`, `fsr3_shaders.py` | graphics and frame time: GPU profiles, long frames, render passes, what a shader library needs of the GPU, shader regressions |
| `android_replay.py`, `nxctl.sh`, `nxrun` | the phone: the frame replay loop, live control of a running game, one scripted test run |
| `lint_python.py`, `lint_python_baseline.tsv`, `coverage_report.py` | the Python lint and type check with its ratchet, and the coverage summary |
| `pr_risk.py`, `recommend.py` | what a change can reach, what a reviewer should read, the recommended settings per game and phone |
| `docs_gallery.py` | writes the games gallery of `peanuts-docs/reference/nxnative.md` |

## When you touch it

A tool you run yourself to find a cause or to measure. A command other people run as part of their work goes in `scripts/`; a tool
a build calls goes in `packer/` ([AGENTS.md, Rules](../AGENTS.md#rules)).

## Rules

- **A fixed address never runs on a build it was not found in**: carry it over with `nso_fnmap.py` and check it by disassembly
  ([AGENTS.md, Rules](../AGENTS.md#rules)).
- **The lint ratchet only shrinks.** `lint_python_baseline.tsv` is written by `lint_python.py --update`, never by hand to add a
  finding ([06-dev-loop.md, Before you open a pull request](../peanuts-docs/agents/06-dev-loop.md#7-before-you-open-a-pull-request)).
- **A hand-run tool has no caller**, so "nothing calls it" is no proof that it is unused: check the docs and open pull requests
  before removing one.
- No game files, keys or extracted data in the output you commit or attach.

## Tests

A tool's tests sit with the tests of the code it reads: `tests/` or `packer/tests/` ([tests/README.md](../tests/README.md)).
The lint itself: `<venv>/bin/python3 tools/lint_python.py`, from a venv with `.github/requirements/lint.txt` installed.
