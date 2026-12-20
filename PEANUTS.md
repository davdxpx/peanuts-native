# Peanuts Native

A second-screen companion layer built on Banana Native, the sibling of Eden Duo, for Switch 1 games only: Banana Native's Switch 2
profiles and their host gates are not carried (`scripts/dropped.py`).

Peanuts Native is no longer synced from Banana Native: it was detached on 2026-12-02 and is developed on its own from there. No
`PEANUTS` markers or upstream edit rows are needed for new changes. The old `PEANUTS` markers were taken out of the comments on
2026-12-18; the files whose bytes a phone's caches are keyed on (the shader chain, the rewriter, the shader split) keep theirs until
their next real change. Banana Native's credit and license terms stay as they are (README, NOTICE,
LICENSE).

- What was built and checked, by date: the [status log](peanuts-docs/project/status-log.md).
- Which folder holds what: the table in [AGENTS.md](AGENTS.md#the-repository).
- Where Peanuts code hooked into the files that came from Banana Native, as of the detach:
  [hooks.md](peanuts-docs/development/hooks.md), kept as history.
