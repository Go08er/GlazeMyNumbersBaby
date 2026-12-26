# Agents working on GMNB / DGMNB

Read [`docs/directions.md`](docs/directions.md) before anything else. It holds
the owner's rules in force, and it supersedes older plans, briefs, review
rules and any "coordinator's ruling" recorded in commit messages.

## Asked to make a theme?

A theme for GMNB is a folder in the user's themes folder, made without
touching this repository: never edit GMNB's code for it, never add it to
`apps/gmnb/themes/` (the three built-in themes only), never rebuild GMNB.
The folder is `${XDG_DATA_HOME:-$HOME/.local/share}/gmnb/themes/<id>/`, or in
the Flatpak `~/.var/app/io.github.Go08er.GlazeMyNumbersBaby/data/gmnb/themes/<id>/`
(the folder's name is the id: lower-case letters, digits, `-`, `_`). It
holds `theme.luau` (Luau: most themes, no build step,
[docs/theming.md](docs/theming.md#quick-start-a-theme-of-your-own)) or
`theme.wasm` (a module built from Rust with `modules/sdk`, as its own crate
outside this repository:
[docs/theming-wasm.md](docs/theming-wasm.md#quick-start-a-rust-theme-of-your-own)),
never both.

## Working on GMNB itself

What `docs/directions.md` means for the code:

- GMNB doesn't police themes: no cap, clamp, refusal or time or memory limit
  on what a theme draws, loads or costs. Don't write code or docs that
  promise one. What stays is the sandbox and the crash marker
  (`apps/gmnb/src/crash.rs`): a crash, an abort or a hang that is killed,
  while a theme loads, compiles, paints or is read by Settings, keeps that
  theme off from the next start on, until the user chooses it again.
- Theme tests in this repository are a lean smoke and contract suite
  ([docs/testing.md](docs/testing.md#themes) says what each file holds).
  Keep it lean: whether a shipped theme loads and paints, and what the host
  promises a theme. No adversarial, fuzz, limit, cost or parity tests come
  back. The thorough checks of the shipped themes, the SDK's examples, the
  installer's every case, live reload, the hub and Settings' previews are
  kept outside the repository, on the dev machine, in
  `/home/agent/gmnb-theme-checks/` (a standalone cargo package that depends
  on this checkout by path; its `README.md` says how to run each group). Run
  them while you work on a shipped theme, `modules/`, or the theme-facing
  code of `gmnb-theme` and `apps/gmnb`. The rest of the repo's tests: the
  calculator, graphing, settings, DGMNB, D-Bus and base-look app tests, and
  unit tests of GMNB's own code.
- Write no recursion in code written for this project
  ([docs/directions.md](docs/directions.md#working-rules));
  `nix develop -c python3 -I tools/recursion/recursion.py` checks it.
- Never make an architectural ruling, or add a new limit, lock protocol or
  defensive subsystem, without the owner's approval. Pause and ask.
- The dev VM is `protonvm`. Each release's work has its own branch
  (`v0.4.2-dev`), from the last release's commit.
- Run the gates before you hand back: `tools/gates.sh` runs them all, and
  `tools/gates.sh --release v0.4.2` adds the release's own checks.
  [docs/testing.md](docs/testing.md) gives each one's command, the private
  headless Weston the app tests need, the checks that run only when
  graphing changes, and the `#[ignore]`d tests.
