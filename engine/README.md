# engine

What runs while a game plays: C (and the companion runtime's C++) compiled into the APK's native libraries, the host
`libnxhost.so` above all ([app/host/CMakeLists.txt](../app/host/CMakeLists.txt)). The game's own ARM64 code calls into it.

| Folder | What it is |
|---|---|
| [host/](host/README.md) | the host core: loader, memory, threads, SVCs and the HLE services the game calls |
| [gfx/](gfx/README.md) | graphics: the NVN front (`gfx/nvn`), the Vulkan replay (`gfx/vk_android`), textures (`gfx/tex`), the chain version headers |
| [peanuts/](peanuts/README.md) | the Peanuts parts: the companion runtime, the importer, online and local play, runtime profiles, build reuse |
| [mods/](mods/README.md) | mod libraries, each its own `libpn_mod_<name>.so` beside the host |
| `sanitizers/` | the sanitizer and coverage settings the unit tests build with (`make asan`, `make tsan-threads`, `make coverage` in `host/tests`) |

## When you touch it

A crash, a hang, wrong sound or input, a missing service: `host/`. A wrong picture: `gfx/`, or `packer/` when the shader
translation is wrong. The second screen, dump import, Peanuts Local or Online: `peanuts/`. A feature for one game's mod: `mods/`.
A fact about one game is never here: it goes in its profile, `games/<title ID>/` ([games/README.md](../games/README.md)).

## Rules

- **One core for every game.** No title ID, build ID or game-only branch here; a game's difference is a row in its profile
  ([ARCHITECTURE.md, Rules](../peanuts-docs/project/ARCHITECTURE.md#rules), P1 and P5; `scripts/check_game_ids.py` warns on a new one).
- **An engine change and a profile change never share a pull request** (a maintainer's migration is the one exception,
  [CONTRIBUTING.md, Migrations](../CONTRIBUTING.md#migrations)). The engine change lands first, off by default or behind
  a switch ([CONTRIBUTING.md, The profile rules](../CONTRIBUTING.md#the-profile-rules)).
- **A new default that can change a game's look or timing ships as a default gate**
  ([development.md, Default gates](../peanuts-docs/development/development.md#default-gates)). A new switch gets its row in
  [env_switches.tsv](../peanuts-docs/reference/env_switches.tsv).
- **Find the cause, fix it there.** A stub, a clamp or a retry is a workaround, said as one in the comment
  ([AGENTS.md, Rules](../AGENTS.md#rules)).
- `engine/gfx/nvn/dmsh_chain.h` and `dmsh_chain_vk.h` are generated; a pull request never changes them
  ([shader-chain.md](../peanuts-docs/development/shader-chain.md)).

## Tests

`make -C engine/gfx/tests GAME=<title ID> run` when the change reaches graphics, `make -C engine/host/tests GAME=<title ID> run`
for the host (on Linux it skips the tests that build on no machine today and says so), or one test by name, such as
`make -C engine/host/tests GAME=<title ID> build/t_android_<name>` and then `engine/host/tests/build/t_android_<name>`
([host/README.md, Tests](host/README.md#tests)). No CI workflow runs these: run them yourself and say so in the pull request
([CONTRIBUTING.md, Testing](../CONTRIBUTING.md#testing)).
