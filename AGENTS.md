# Agents working on GMNB / DGMNB

Read [`docs/directions.md`](docs/directions.md) before anything else. It is the
owner's source of truth for `v0.4.0` and later work, and it supersedes earlier
rules: `theming-work/notes/plan.md`, `theming-work/briefs/*` (house rules,
review rules, peer-review templates), the root `REVIEW*.md` files, and any
"coordinator's ruling" recorded in commit messages.

The short version:

- Third-party themes are trusted desktop plugins, not malware. Fix real bugs an
  honest theme author or a normal user would hit; adversarial toolkit/compiler
  DoS probes are out of scope (directions §1–2).
- GMNB doesn't police themes (directions §12). There are no caps, clamps or
  refusals on what a theme draws, loads or costs; the frame-rate floor,
  `memory.rs`, the readability rules and the cost meter are gone. What stays
  is the crash marker (a crash or abort while a theme loads, compiles or
  paints brings the base look at the next start) and two guardrails for
  honest mistakes (§12.13, §12.14; `crates/gmnb-theme/src/guard.rs`): a call
  into a theme's code runs for 5 s of processor time at most, and its Luau
  heap and each module's memory are 256 MiB at most. Past either the whole
  theme is switched off for the session; an ordinary error or trap switches
  nothing off. Add nothing around them. Any other missing limit on what a
  theme asks for is by design, never a finding. Don't write code or docs
  that promise one.
- No theme tests in this repository (directions §12.4), with one exception of
  the owner's (§12.12): `crates/gmnb-theme/tests/sandbox.rs`, the sandbox's
  regression tests, for three things only: no `require`/`loadstring`, bytecode
  is refused, and files outside the theme's folder are refused, links that
  lead out included. The shipped themes
  (Aurora, Swirls, Sprinkles), the SDK's examples, the 0.3-upgrade fixtures,
  the installer, live reload, the hub and Settings' previews are checked by
  tests kept outside it, on the dev machine, in `/home/agent/gmnb-theme-checks/`
  (a standalone cargo package that depends on this checkout by path; its
  `README.md` says how to run each group). Run them while you work on a shipped
  theme, `modules/`, or the theme-facing code of `gmnb-theme` and `apps/gmnb`.
  Don't add theme tests, or fixtures that exist only for them, to the
  repository. What stays in the repo's tests: the calculator, graphing,
  settings, DGMNB, D-Bus and base-look app tests, and unit tests of GMNB's own
  code that run no theme.
- Never make an architectural ruling, or add a new limit, lock protocol or
  defensive subsystem, without the owner's approval. Pause and ask (§2).
- Active remote dev environment: `protonvm`. Work for 0.4 lands on the
  `v0.4-cleanup` branch; follow the execution order at the end of
  `docs/directions.md`.
- Gates: `nix develop -c cargo test --workspace --locked`,
  `nix develop -c modules/build.sh --check`, `nix build -L .#gmnb .#dgmnb`,
  `nix flake check` (see `.github/workflows/ci.yml`).
