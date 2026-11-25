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
- Never make an architectural ruling, or add a new limit, lock protocol or
  defensive subsystem, without the owner's approval. Pause and ask (§2).
- Active remote dev environment: `protonvm`. Work for 0.4 lands on the
  `v0.4-cleanup` branch; follow the execution order at the end of
  `docs/directions.md`.
- Gates: `nix develop -c cargo test --workspace --locked`,
  `nix build -L .#gmnb .#dgmnb`, `nix flake check` (see `.github/workflows/ci.yml`).
