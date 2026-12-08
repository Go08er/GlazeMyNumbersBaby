# Agents working on GMNB / DGMNB

Read [`docs/directions.md`](docs/directions.md) before anything else. It is the
owner's source of truth for `v0.4.0` and later work, and it supersedes earlier
rules: older plans, briefs, review rules and review notes, and any
"coordinator's ruling" recorded in commit messages.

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

The short version of `docs/directions.md`:

- Third-party themes are trusted desktop plugins, not malware. Fix real bugs an
  honest theme author or a normal user would hit; adversarial toolkit/compiler
  DoS probes are out of scope (directions §1–2).
- GMNB doesn't police themes (directions §12). There are no caps, clamps or
  refusals on what a theme draws, loads or costs; the frame-rate floor,
  `memory.rs`, the readability rules and the cost meter are gone. What stays
  is the crash marker (a crash or abort while a theme loads, compiles or
  paints brings the base look at the next start) and two guardrails for
  honest mistakes (§12.13, §12.14; `crates/gmnb-theme/src/guard.rs`): a call
  into a theme's code runs for 2 s of processor time at most (the calling
  thread's, counted from the call's start to within 2 ms), and its Luau
  heap and each module's memory are 256 MiB at most. Past either the whole
  theme is switched off for the session; an ordinary error or trap switches
  nothing off. Add nothing around them. Any other missing limit on what a
  theme asks for is by design, never a finding. Don't write code or docs
  that promise one.
- Theme tests in this repository are a lean smoke and contract suite
  (directions §12.13, which reverses §12.4), run by `cargo test --workspace`
  and CI: `crates/gmnb-theme/tests/smoke.rs` (Aurora, Swirls and Sprinkles
  load, style light and dark, and draw each layer with no note),
  `crates/gmnb-theme/tests/contract.rs` (the Luau and WebAssembly lifecycle,
  the both-files error, a refused `theme.wasm` and a module left out, the
  globals a theme's Luau has, the 0.3 upgrade of a built-in theme's folder),
  `crates/gmnb-theme/tests/sandbox.rs` (no `require`/`loadstring`, bytecode
  refused, files outside the theme's folder refused, links that lead out
  included) and `apps/gmnb/tests/theme_contract.rs` (on a compositor: the
  crash marker's round trip, 0.3's settings and built-in theme upgraded at
  start; its two tests of Settings and About opened while a theme compiles
  are `#[ignore]`d for timing, and `cargo test -p gmnb --test theme_contract
  -- --ignored` on a compositor runs them). Keep it
  lean: whether a shipped theme loads and paints, and what the host promises
  a theme. No adversarial, fuzz, limit, cost or parity tests come back.
  The thorough checks of the shipped themes, the SDK's examples, the
  installer's every case, live reload, the hub and Settings' previews are
  kept outside the repository, on the dev machine, in
  `/home/agent/gmnb-theme-checks/` (a standalone cargo package that depends
  on this checkout by path; its `README.md` says how to run each group). Run
  them while you work on a shipped theme, `modules/`, or the theme-facing
  code of `gmnb-theme` and `apps/gmnb`. The rest of the repo's tests: the
  calculator, graphing, settings, DGMNB, D-Bus and base-look app tests, and
  unit tests of GMNB's own code.
- Never make an architectural ruling, or add a new limit, lock protocol or
  defensive subsystem, without the owner's approval. Pause and ask (§2).
- Active remote dev environment: `protonvm`. Work for 0.4 lands on the
  `v0.4-cleanup` branch; follow the execution order at the end of
  `docs/directions.md`.
- Gates, as `.github/workflows/ci.yml` runs them; run them before you hand
  back: `nix develop -c cargo test --workspace --locked` once, under one
  private headless Weston (the app tests need it; the D-Bus tests in the
  same pass; `docs/testing.md` has the run), `nix develop -c cargo clippy
  --workspace --all-targets --locked -- -D warnings` (and `-p graphing
  --features mpfr-oracle`), `nix develop -c modules/build.sh --check`, the
  `--check` of `tools/theming/control_css.py` and Sprinkles'
  `make_assets.py`, `nix build -L .#gmnb .#dgmnb`, `nix flake check`.
  Graphing's bit-identity and MPFR checks are
  `.github/workflows/graphing.yml`'s, run when graphing or what builds it
  changes. Timing-sensitive tests are `#[ignore]`d; `docs/testing.md` lists
  them.
