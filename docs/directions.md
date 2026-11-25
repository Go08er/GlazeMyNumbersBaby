# GMNB / DGMNB — Project Directions & Architecture Decisions

*Settled with the project owner on 2026-11-24. This document is the source of truth for `v0.4.0` and future work, superseding earlier adversarial-hardening rules and ad-hoc coordinator rulings.*

Active remote dev environment: **`protonvm`** (intentionally swapped from `goobvm`).

---

## 1. Threat Model for Third-Party Themes

**Model:** **Trusted desktop plugin model** (comparable to VS Code extensions or GTK themes).

- **Treat themes generally as not malware.** Keep clear user-facing warnings telling users to trust their theme source; GMNB is not responsible or accountable if a user installs malware through a third-party theme.
- **Keep:**
  - Basic containment: the Luau sandbox (`require`/`loadstring`/`getfenv`/`debug` removed, text-only chunks, folder-scoped file access) and zero-unauthorized-import Wasmtime sandbox.
  - Practical crash/slowness recovery so a buggy theme cannot permanently brick GMNB.
- **Drop:** Heavy in-process DoS mitigations and browser-grade adversarial hardening against crafted toolkit/compiler edge cases (GTK/Cairo/GL/Vulkan/Fontconfig/Pango/Cranelift internals). Pathological inputs crafted solely to abuse internal library edge cases are **out of scope**.

---

## 2. Review Loop & Release Gate Process

- **Gate:** Keep the multi-model confirmation gate — **Astra xhigh clean (0 Medium+) → Gemini Neon xhigh confirms clean (0 Medium+)** on the same commit — **strictly under the Decision 1 trusted-plugin / non-malware rubric.**
- **What counts as Medium+:** Real bugs an honest theme author or normal calculator user would hit (crashes on normal usage, settings/data loss, broken built-in themes, DGMNB regressions, basic sandbox escapes outside the theme folder/network/processes).
- **What does NOT block a release:** Adversarial DoS probes against GTK/Cairo/GL/Fontconfig/Cranelift, synthetic `v0.3` fuzz-frame parity, multi-process races fighting over shared config/state folders, and speculative/Low items.
- **Agent guardrail:** Coordinators and agents must **never** make autonomous architectural rulings or add new limits, lock protocols, or defensive subsystems without owner approval. Pause and ask instead.

---

## 3. Theming Architecture (Luau vs WASM, Parity, and Native Building Blocks)

- **Keep two cleanly separated theme routes:**
  1. **Luau (`theme.luau`)** — the easy route, optionally calling compute `.wasm` helper modules (e.g., Swirls' `paint.wasm`).
  2. **Full WebAssembly (`theme.wasm`)** — the high-performance route for comprehensive themes (e.g., Aurora).
- **Drop:**
  - The overlapping "hybrid Luau + own `theme.wasm`" mode.
  - The 100k-frame synthetic `v0.3` fuzz-parity gate (`base-vs-head` over synthetic `0.3` frames). Verify the real built-in themes and the documented `api = 1` contract instead.
  - The `.wasm` byte freeze: unfreeze shipped `.wasm` modules, fix the known bugs in `modules/sdk` (`math::clamp`, `Paint::gradient` empty stops, `NaN` sentinel) and `modules/field` (32-bit `width * height` overflow), and retire `crates/gmnb-reference` plus the archived `0.3`/Luau Aurora op-for-op parity harnesses once Aurora is verified visually and functionally.
- **Built-in example themes:** Use a creative mix showcasing the system while **preferring performance** (mostly WASM where performance matters).
- **Native Rust vs WASM boundary:**
  - Helpers specific to 1–2 themes belong in `.wasm`, **not** as integrated Rust crates.
  - Integrated Rust crates are reserved for broadly useful building blocks that serve general themes (sound stack, image/GIF/WebP media stack, basic drawing).

---

## 4. Compiled WASM Disk Cache (`module/kept.rs`)

- **Delete `crates/gmnb-theme/src/module/kept.rs` (~2,648 lines), its tests (~60 KB), and the Settings disk-cache toggle completely.**
- Compile `.wasm` modules on startup / background thread and keep them in the **in-memory session cache only** (~93 ms cold cost once on startup for Aurora).
- Removes `unsafe { Module::deserialize }`, cross-process `flock` / `openat` / eviction / toggle-race complexity, and any now-unused `ring`/`rustix` dependencies from `gmnb-theme`.

---

## 5. WASM Compile-Time Protections (`module.rs` Precheck)

- **Delete the Cranelift-internal bytecode precheck heuristics** in `crates/gmnb-theme/src/module.rs` (loop depth³ sums, `br_table` edge × local products, operand-stack live-across-calls validation, `blocks × locals` SSA-table estimates) and retire `precheck-diff`.
- **Keep:**
  - Cranelift `OptLevel::Speed` + SIMD for fast WASM theme execution.
  - Simple, obvious structural caps: module byte size cap, max modules per theme, max linear memory pages (e.g., 64 MiB), zero unauthorized imports, no `_start` function, and runtime epoch timeout during calls.
  - Unified crash recovery (Section 7) if a compiler bug ever aborts during load.

---

## 6. Static GTK Cost Meter (`cost.rs`) & Settings Tile Pool

- **Gut `crates/gmnb-theme/src/cost.rs` (~4,290 lines) down to ~100–200 lines of simple sanity checks:**
  - Reject NaN/infinite/extreme coordinates that crash Cairo/pixman, clamp blur/shadow radii to sane bounds, and keep generous draw-op / path-point / image-dimension caps so accidental theme bugs fail cleanly with an author-friendly note.
  - **Keep** the GTK 4.24 rotated-blur frame-push fix in `apps/gmnb/src/layers/replay.rs` so turned/uneven blurs render where requested.
- **Drop completely:**
  - All static CPU-point formulas, off-screen byte accounting, GTK snapshot-state / autopush / clip / GL atlas / glyph cache simulation.
  - `meter_matrix.rs`, `meter_fuzz.rs`, `blur_matrix.rs`, and `costprobe.rs`.
  - The 128 MiB Settings tile pool and device-byte tile accounting (render active theme option previews lazily/naturally).

---

## 7. Runtime Recovery, Frame-Rate Floor, Memory Ceiling & Settings

- **Unify `compile_guard.rs` + `marks.rs` into ONE simple active-theme crash marker (~100–150 lines):**
  - Write a single marker naming the active theme when loading/running it; remove it on clean switch, quit, or SIGTERM/SIGINT/SIGHUP.
  - No per-frame `pwrite`/`ftruncate` syscalls, no dual `compiling/` + `painting/` directories, no multi-process shared-state-folder lock choreography.
  - On unexpected exit (crash during load, compile, paint, or OOM abort), the next startup sees the marker, falls back to the base look with a clear toast, and lets the user retry by selecting or reloading the theme.
- **Keep & simplify `apps/gmnb/src/floor.rs`:**
  - Keep the user-facing rules: <10 fps averaged over 10 s, or a second >0.5 s frame within 10 s of a first (forgive one, catch two), with *Use anyway* override.
  - Simplify theme marking/fingerprinting (drop complex multi-pass code-cap re-reading and 40-link symlink walking; clear marks cleanly on reload/edit).
- **Keep `apps/gmnb/src/memory.rs`:** Keep the 3.5 GiB RSS backstop and 4 GiB `RLIMIT_DATA` ceiling.
- **Keep `apps/gmnb/src/settings.rs` simple (narrow promise):**
  - Generous file-size cap on read, standard `serde_json` parsing with defaults for missing/invalid fields, single `.bad` backup if unreadable, atomic temp+rename save. No multi-level eviction loops.

---

## 8. Graphing Engine Cleanup & Roadmap

- **Delete dead legacy analysis code:** Remove `crates/graphing/src/analysis/engine.rs` (179 KB) and `verify.rs` (200 KB), plus `analyze_legacy` / `analyze_ungated` and their example flags. `certify/` is the sole analysis engine.
- **Implicit/inequality certified plotting (Tupper):** Explicitly deferred to `v0.5`/backlog (not part of `v0.4`). Fix the stale "planned for 0.3" line in `README.md`.

---

## 9. CPU Target (`gmnb-launcher`) & DGMNB LGPL Attribution

- **Build GMNB for baseline `x86-64` (matching DGMNB):**
  - Delete `apps/gmnb-launcher`.
  - Remove the `libexec/gmnb/` (`lib/gmnb/` on Arch) split across Flatpak, Arch, Debian, Fedora, and Nix packaging, and drop the emulated-Nehalem launcher CI leg.
  - Runtime CPU dispatch in `crmath` and JIT compilation in Wasmtime/Cranelift automatically continue using AVX2/SIMD on CPUs that support them.
- **DGMNB `winit` LGPL `blur.xml` (`wayland-protocols-plasma`):**
  - Do not fork `winit`. Keep the LGPL-2.1 attribution (`COPYING.LIB` + notice) and add the short written-source-offer paragraph to `THIRD-PARTY-LICENSES.txt` and `README.md`.

---

## 10. Documentation & Repository Hygiene

- **Track this document (`docs/directions.md`) in git** so `protonvm` and all future sessions read the same ground rules directly from the repo.
- **Rewrite `README.md` for users (~5–10 KB):** crisp product overview, screenshots, memory comparison, install/build instructions, brief layout, and links to docs. Move concise verification/testing notes to `docs/testing.md`.
- **Clean `docs/`:**
  - Do **not** track `docs/experiment-wasm-only.md` (228 KB internal benchmark diary) on `main`.
  - Rewrite `docs/theming.md`, `docs/theming-media.md`, and `docs/theming-wasm.md` after the cuts above so they form a concise, readable **Theme Author Guide & API Reference** instead of a 400 KB internal limits spec.
- **Clean local/remote repo & disk clutter:**
  - Prune merged/stale branches (`p0-*`..`p13-*`, `r9-*`..`r11-*`, `worktree-agent-*`, `pf-app-r*-wip`, `codex/review-*-fixes`) and obsolete worktrees.
  - Move/archive or remove the 63 old `REVIEW*.md` / `RESEARCH*.md` files from the repository root and prune old `theming-work/` caches/screenshots to reclaim the ~54 GB disk footprint.

---

## Recommended Execution Order for `v0.4.0`

1. **Stop any in-flight `r23` review loops on `protonvm`** and branch a clean `v0.4-cleanup` off `protonvm/r23` (or bring `docs/directions.md` onto it).
2. **Execute the major deletions first** (biggest surface-area reductions):
   - Delete `kept.rs` + disk-cache toggle + unused deps (`ring`/`rustix` in `gmnb-theme`).
   - Delete Cranelift bytecode precheck heuristics in `module.rs`.
   - Gut `cost.rs` to ~150 lines of sanity checks; delete `meter_matrix`, `meter_fuzz`, `blur_matrix`, `costprobe`, and the 128 MiB tile pool.
   - Replace `compile_guard.rs` + `marks.rs` with one unified active-theme crash marker; simplify `floor.rs` and `settings.rs`.
   - Drop hybrid own-`theme.wasm`, unfreeze `.wasm` bytes (fix SDK & `modules/field` bugs), and retire `gmnb-reference` + old `0.3`/Luau Aurora parity harnesses.
3. **Standalone cleanups:**
   - Delete legacy `crates/graphing/src/analysis/{engine.rs,verify.rs}`.
   - Switch GMNB to baseline `x86-64`, delete `apps/gmnb-launcher`, simplify packaging + CI, add LGPL source-offer paragraph.
4. **Docs & hygiene:**
   - Slim `README.md`, add `docs/testing.md`, remove `docs/experiment-wasm-only.md`, tighten `docs/theming*.md`, prune stale branches/worktrees/root review logs.
5. **Release gate (`v0.4.0`):**
   - Full CI + built-in theme / real-input / DGMNB / `0.3`-upgrade verification.
   - Run **Astra xhigh** under the Decision 1/2 non-malware rubric → fix any real Medium+ bugs → re-verify Astra clean → **Gemini Neon xhigh** confirms clean → bump to `0.4.0`, merge to `main`, and tag **`v0.4.0`**.
