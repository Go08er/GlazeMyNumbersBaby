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

---

## 11. Owner Decisions on the Cleanup Details (2026-11-28)

*The open sub-decisions from the v0.4 prep dossier (§4 of `v04-cleanup-prep-map.md` and the scouts' open questions), all accepted by the owner as recommended. These are the owner's decisions, not coordinator rulings.*

1. **Graphing (§8):** Retire `crates/graphing/examples/sweep.rs` with `verify.rs`. Delete `analysis/numeric.rs`, `simplify::linear_in` and `compile::constant_where_defined` once nothing uses them.
2. **Settings and theme folders (§7):**
   - Reduce `crates/appcore/src/settings.rs` (shared with DGMNB) to the narrow promise. Drop the size budgets, the eviction loops, `.bad.1..99` and `renameat2`. Keep `calcvm::fit_state` and the NUL stripping.
   - In `apps/gmnb/src/theme.rs` `module_paths`, drop the 40-link symlink walk.
3. **Crash marker (§7):**
   - It marks unexpected exits only: a crash or abort while loading, compiling or painting.
   - When the 3.5 GiB backstop or Luau's memory limit switches a theme off, that lasts for the session only. A toast says so, and no mark persists. This supersedes the 2026-11-23 "the backstop marks the theme".
   - One clear toast. The mark stays until the user chooses the theme again or presses Reload.
   - One file, with no `flock` and no `.retry.lock`.
   - Reload in Settings also clears a slow mark, even when no file changed.
4. **Drawing (§6):**
   - Generous caps return: 16,384 draw ops per frame, and push/save nesting of 64.
   - `push_blur`, `draw:shadow` and `push_shadow` clamp a blur or shadow radius past 100 px to 100, with a note, instead of refusing the frame.
   - *(Owner, 2026-11-28 afternoon:)* `push_blur` also clamps at 1,000 px on screen, with the scale in force (its old on-screen refusal, now a clamp). Shadows get no on-screen bound beyond `DRAWN_REACH`.
   - Drop `OFF_WINDOW` culling, `Op::Ensure` and `SURFACE_SIDE`. Keep `FAR`, `DEVICE_REACH` and `DRAWN_REACH`.
   - Prune the dead geometry in `path.rs` and the unused `draw::Api` cost getters.
5. **Theme routes and the SDK (§3):**
   - A folder holding both `theme.luau` and `theme.wasm` fails to load with a clear error.
   - Fix the `modules/sdk` bugs (`NaN` sentinel, `Paint::gradient(Some(&[]))`) on the SDK side, with no change to the host ABI.
   - `math::clamp(lo > hi)` traps, as Rust's `f64::clamp` and Luau do.
   - Fix `Font::write` with empty `features`/`variations`.
   - Keep the `aurora-0.3/` and `swirls-0.3/` fixtures for the 0.3-upgrade tests, the standalone `grain.wasm` fixture for `docs_examples.rs`, and the `libm` feature in `modules/{sdk,aurora}`.
   - Delete `api_diff.rs` and `sprinkles_diff.rs`.
6. **Font caps from round 23:** Drop the 32,768 named-instance cap, the 16,384 faces cap and the `RECORD_BYTES` name-table charge (§1: crafted Fontconfig inputs are out of scope). Keep round 23's font sizes: 64 MiB a file, 256 MiB together, any number of files. *(Owner, 2026-11-28 afternoon: this supersedes the earlier "keep 0.3's caps: 8 font files, 16 MiB each, 32 MiB together", which assumed the branch still had them.)*
7. **Other theme caps:**
   - Keep: sound-recipe `LAYERS = 256`, `MAX_EVENTS = 32`, `NOTE_SHOWN = 256`, `MAX_CREDITS_BYTES = 512 KiB`, and `MAX_FAMILIES = 64` / `Fill::MAX = 64` (GTK aborts past 128 CSS list items).
   - Drop: `DrawLimits::module_pictures = 4`. The 32 MiB `image_bytes` budget bounds module pictures.
8. **WASM pre-compile checks (§5):**
   - Drop the `TableSection`/`ElementSection` pre-compile checks and rely on `store_limits()` at instantiation.
   - Keep `startable()` and `memory_guaranteed_dense_image_size(1 << 20)`.
   - The test `hostile_shapes_compile_or_are_refused_on_the_thread_without_harm` stays only if it still passes without the shape caps; otherwise it goes.
9. **Runtime behaviour:**
   - Drop `GSK_CACHE_TIMEOUT=1` (it served the Settings tile pool).
   - Keep the `frame.dt` cap at 0.25 s and the separate animation `play` clock.
   - Keep `START_WAIT = 2 s`, the 1 s audio `HOLD`, and `SETTLE = 45 s` / `MAX_RATE = 120 Hz`.
10. **CI (§9):**
    - Drop the emulated-Nehalem launcher step.
    - Keep the crmath dispatch and bit-identity check on emulated Nehalem.
    - Drop its `RUSTFLAGS="-C target-cpu=x86-64-v3"` comparison builds.
11. **LGPL written source offer (§9):** Put it in the top header of `THIRD-PARTY-LICENSES.txt` (via `packaging/licences/render.py`) and in `README.md`'s Licences section:
    > DGMNB includes code generated from `blur.xml` (wayland-protocols-plasma, LGPL-2.1-or-later, © KDE). The complete corresponding source of GMNB and DGMNB, that file and the build scripts included, is at https://github.com/Go08er/GlazeMyNumbersBaby. For at least three years after each release, the same source is also available on request by opening an issue there.
12. **Branches:** Delete `vm-notes`/`vm-notes-back` (backed up on the desktop). Keep `r23` until `v0.4.0` ships.

---

## 12. Owner Decision: GMNB Doesn't Police Themes (2026-11-28 afternoon)

*The owner's words: "If a theme fails to run, that should be the theme's fault. If a theme is malicious, that should be the user's fault. It is not like KDE or Minecraft are designed to block malicious mods from running." And: "Simpler code that does less checks is simpler code that does less checks." This section supersedes every part of §1 and §3–§11 that keeps a cap, clamp, refusal, time limit, memory limit or switch-off for themes.*

1. **The rule:** GMNB doesn't police themes. A check stays only if it keeps GMNB's *own* code correct (a Rust panic, an overflow or a bad read in GMNB's code) or is the crash marker. If a theme makes GTK, Cairo or anything else crash, GMNB crashes, and the crash marker brings the base look at the next start.
2. **Delete every cap, clamp and refusal on what a theme draws or loads:**
   - *Drawing:* the draw-op and nesting caps (§11.4's 16,384 and 64), the blur and shadow clamps (100 px as written, 1,000 px on screen), the style shadow count and blur cap, the shadow-value, path-segment, SVG, text and image caps, the reach checks (`FAR`, `DEVICE_REACH`, `DRAWN_REACH`, `SVG_REACH`, `CONTOUR_REACH`, `MAX_ZOOM`), and the WASM host's counts (paints, SVG paths and slots, serials, value depth and the like). `cost.rs` goes.
   - *Files and theme content:* font sizes, faces and instances; credits; images, animations, canvases and module pictures; sound recipes (sounds, layers, voices, bytes); CSS list items; events per layer; note truncation; option, choice and label counts and lengths; user theme folders; install tree sizes; source bytes; log caps.
3. **Runtime:** Only the crash marker stays (§11.3, minus its backstop and Luau-memory bullet). Delete:
   - the frame-rate floor (`floor.rs`, slow marks, *Use anyway*);
   - the memory ceiling and backstop (`memory.rs`);
   - the hook time limits (Luau interrupts, WASM epoch deadlines);
   - the Luau heap limit, and the WASM memory and table limits.
4. **Tests:** No theme tests in the repository. The shipped themes (Aurora, Swirls, Sprinkles) must be good. They are checked while someone works on them, with tests kept outside the repository. The calculator, graphing, settings and DGMNB tests stay.
5. **The review gate (§2):** A missing limit on what a theme asks for is by design, never a finding. Medium+ means a real bug an honest theme author or calculator user hits in GMNB's own code, a broken shipped theme, settings or data loss, or a DGMNB regression.
6. **Unchanged by this section:** the two theme routes, and the both-files error (§11.5). The `modules/field` overflow fix and the `Font::write` empty-features/variations fix (§11.5) still apply, because they are correctness fixes in code GMNB ships. *(Owner, same afternoon:)* the other three SDK items get no new traps. An explicit NaN where the wire format means "not given" stays "not given", `math::clamp` with `lo > hi` gives `hi`, and a gradient with an empty stop list spaces its colours evenly. The SDK docs say so. The Luau and Wasmtime sandboxes stay as the theme API is defined (no file access outside the theme folder, no network, no processes).
7. **Also deleted (owner, same afternoon):** the readability rules, so GMNB no longer adds or strengthens a theme's focus treatment or adjusts its contrast (`focus.rs`, *Readability rules*); and the refusal of a theme font whose family name a desktop or GMNB font already has. If a collision changes the base look until GMNB restarts, that is the theme's fault.
8. **What stays because it isn't a check on the theme:** caches and their sizes, buffer pools, compile-thread stack sizing, the audio backend's buffers and timeouts, media and audio conventions that define playback (GIF short-delay handling, the mono/stereo contract, the synthesiser's documented parameter domains), and §11.9's scheduling (`frame.dt` 0.25 s and the play clock, `START_WAIT`, `HOLD`, `SETTLE`, `MAX_RATE`). These stay unless the owner says otherwise.
9. **Aurora's own frame limit (owner, 2026-11-28 evening):** Aurora's `PULSES_UNTIL` (3.5 ms) goes, so Aurora always draws its key pulses, however long a frame takes. It used to skip them in a frame that ran past the limit, which in a release build on the dev VM happened to 10–14% of the frames that start a new light. Aurora's and Swirls' choice of field resolution by frame time is unchanged.
10. **The crash marker covers every run of a theme (owner, 2026-11-28 night; Astra round 1's top finding):** when Settings or About runs a theme's file (for its name, description or credits), the marker names that theme for that run, and the name it held before goes back afterwards. A crash or hang there marks the right theme. A theme the marker names is listed by its folder name with the marker's note, and it isn't run again (for its name or its credits) until the user chooses it or presses Reload.
11. **What blocks v0.4.0 (owner, 2026-11-29 afternoon; the review gate's scope):** nine Astra rounds each found 2–6 Medium findings. Since round 5, most were bugs 0.3.0 already had, or flaws in the author tools (the sound renderer), not breakage from the 0.4 cleanup. From round 10 on:
    - A Medium+ finding blocks v0.4.0 only if it is NEW IN 0.4 (a regression against 0.3.0), or if it loses data, crashes GMNB in ordinary use, or breaks a shipped theme.
    - Medium+ bugs that 0.3.0 already had, and author-tool flaws, are not fixed for 0.4.0. They are listed for 0.4.1.
    - The reviewer labels each finding "new in 0.4" or "also in 0.3.0", checking v0.3.0's code. The gate is 0 BLOCKING Medium+ from Astra, then Neon confirming 0 blocking Medium+ on the same commit, under this rule.
    - Fixes already made for pre-existing bugs stay.
12. **Owner's answers before the tag (2026-11-29).** Each is the option the owner picked, in answer to the desktop coordinator's questions:
    - **The text of §12.5, §12.6, §12.8 and §12.11 was the coordinator's wording.** It had been presented as the owner's decisions, and two phrases in §12.11 ("a regression against 0.3.0", "in ordinary use") were narrower than the option the owner had picked. Told this, the owner chose "Adopt them as they are".
    - **0.4 refuses themes that call `draw:field`, `gmnb.ramp` or `gmnb.noise`:** "Yes, intended". It goes in the README and the 0.4 release notes, with what authors should use instead.
    - **R12-1 (the WebAssembly template's fixed 4 KiB style buffer):** "Fix it now". Astra, the full verification and Neon run again on the new commit.
    - **The sandbox regression tests the cleanup deleted** (no `require`/`loadstring`, bytecode refused, files outside the theme folder refused): "Restore in the repo", so that CI runs them. This is an exception to §12.4 for those tests only.
13. **Changes for 0.4 (owner, 2026-11-29 evening).** In the thread "coordinator guy" the owner asked for a review of GMNB's decisions, read that agent's list, and typed "make those changes for .4". The desktop coordinator read the exchange there. The items are that agent's proposals, approved by the owner as a list; where they reverse earlier text in this section, these win.
    - **Tests (reverses §12.4):** a lean, fast smoke and contract suite returns to the repository for `cargo test --workspace` and CI: Aurora, Swirls and Sprinkles load, style and paint a frame with no unexpected note; the Luau and WebAssembly lifecycle; the both-files error; a refused `theme.wasm`; the crash marker; the sandbox; a 0.3-upgrade smoke test. The adversarial, fuzz, limit and parity harnesses stay dead. `every_built_in_credit_is_in_every_package` stays.
    - **Two guardrails for honest mistakes (reverses §12.3 for these two only):** a generous hook timeout and a generous VM memory cap, so that an endless loop or a runaway allocation fails that hook with a note instead of freezing or killing GMNB. The list the owner approved gave 2–5 s and 256–512 MiB; 5 s and 256 MiB are used. `cost.rs`, `floor.rs`, `memory.rs`, the readability rules and every draw, font and file cap stay deleted.
    - **`docs/theming.md`, Versions:** say honestly that a 0.x release may break the theme API, instead of "API 1 only grows" with an exception. The error stubs stay.
    - **Crash marker and Settings:** the marker is written to a temporary file and renamed. While a theme compiles, Settings' list and About's credits wait behind a short "Compiling…" placeholder.
    - **Aurora:** `modules/aurora/src/sort.rs` goes; use Rust's `sort_unstable_by`.
    - **Packaging and CI:** `check-versions.py` also checks the Flatpak tags and the metainfo screenshot URLs; CI checks `style.css` against `control_css.py`.
    - **Open questions:** Aurora's and Swirls' resolution by frame time stays; the two W2-B memory notes on protonvm are deleted; `crates/graphing`'s tests are left for 0.5.
    - **Reviews:** no ChatGPT or Codex (the owner, in that thread: "get them to stop"). At most 2–3 rounds; what isn't critical after round 2 goes to 0.4.1. The approved list dropped Astra for the W5-F12 diff. Whether that also covers these larger changes is the owner's to confirm before the gate is called passed.
14. **After a timeout or the memory cap (decided by the agent in the thread "coordinator guy", 2026-11-29; the owner, asked directly, delegated this one question to it: "pay it forward to the neon, coordinator, have it decide").**
    - A hook that hits the 5 s timeout, or a theme that hits the 256 MiB cap, switches the WHOLE THEME off for the session, on the path an internal error already takes: the base look, one toast naming the theme and the limit, and a note in Settings naming the hook. Reload, or choosing the theme again, brings it back. No crash marker is kept, and nothing persists.
    - An epoch timeout inside `module:call` counts the same. A `pcall` can't swallow it.
    - A timeout while Settings or About runs an inactive theme's file fails only that theme, with its note. The theme that is on stays on.
    - Ordinary Luau errors and ordinary WebAssembly traps switch nothing off. No strikes.
    - *Correction:* this first said "the path a Luau out-of-memory already takes", from a wrong fact the desktop coordinator gave that agent. In 0.4 a Luau out-of-memory is an ordinary error (since W3-B1); only an internal error unloads a theme. Told so, the agent confirmed the decision unchanged, over the internal-error path.
15. **Settings, About and an abandoned compile (decided by the agent in the thread "coordinator guy", 2026-11-29; the owner, asked each directly, delegated them to it: "send to the same coordinator", "same", "same").** These replace §12.13's "Compiling…" placeholder, which would have left no way to choose another theme.
    - **Settings opened while a theme compiles** lists the themes by folder name under a "Compiling…" line and runs no theme's file. Names, descriptions and tiles fill in when the compile ends, however it ends.
    - **About opened while a theme compiles** opens at once and runs no theme's file. It shows the three built-in themes' credits from the files in the app, and one line in Legal saying other themes' credits need About reopened once the compile ends.
    - **A compile the user switched away from** stays as it is, for 0.4.1: the marker names the new theme while the old compile's thread ends.
16. **The guardrails, after they were measured (decided by the agent in the thread "coordinator guy", 2026-11-30; the owner, asked each directly, delegated them: "Coordinator", "Coordinator", "Have the coordinator chose").** That agent had proposed the guardrails (§12.13).
    - **Cost per frame** (measured on one slow VM: Aurora +3–4%, Swirls +7.7% and a coarser picture, Sprinkles +20–32%): ONE bounded wave to make the checks cheaper, measured the same way. If Swirls and Sprinkles still aren't near what they were, the numbers are reported and the guardrails are dropped or accepted. No second wave.
    - **The timeout is 2 s**, not 5 s. The 256 MiB cap covers a theme's own memory and not what it makes GMNB hold (draw lists, printed text), and the docs say so. No limit on drawing or printing comes back.
    - **A theme's own `pcall` can catch a Luau out-of-memory:** accepted, and documented.
    - Clarification of §12.15: in a Settings opened while a theme compiles, the showing theme's option rows wait for the compile's end too. That is intended.
17. **Back to full development, and the split between models (the owner, 2026-12-04, typed in the thread "coordinator guy"):** "back to full dev on both projects. this time have them minimise use of gemini neon and gpt to less than 10% each, with Claude taking up 80%". This ends the stop of 2026-11-30 and the freeze on Codex: GPT (Codex, Astra or Sol) and Gemini Neon may each be used, but each for less than 10% of the work, and Claude for at least 80%. In practice: Claude implements, verifies and reviews. Neon and GPT are kept for a review at the final gate (one Astra round and one Neon review on the commit being gated, within §12.13's 2–3 review rounds), not for loops of rounds. Messages to the coordinator's thread run Neon too, so they're kept to milestones and blockers.
18. **Leaner tests and verification (the owner, 2026-12-05, typed in the thread "coordinator guy"):** "Id like an audit done to look for other tests that don't actually need to be there" ("Both projects"). A read-only Claude audit of 255b3c74 reported. Asked whether its directives should be sent ("all of them, or a subset"), the owner answered "Ye". So:
    - **Verification is scoped by the diff** (`git diff --stat <last verified>..HEAD`); briefs no longer stack. A fix wave runs its own gates, spot checks of what it changed and one real-app reproduction of the bug it fixes. The full verification runs once, at the final gate, after the reviews are clean, and never beside a review.
    - **Dropped from verification:**
      - the SIGKILL loop on the crash marker (`apps/gmnb/src/crash.rs`'s in-process test covers it);
      - `s8.sh` (`crates/gmnb-theme/tests/sandbox.rs` covers it);
      - the sounds' byte comparison while `gmnb-sound` and `gmnb-media` are untouched (`golden.rs` pins them);
      - the shipped themes' pixel diffs, their repeated runs, and Swirls' picture width;
      - a CI rerun on a commit whose wave already ran the same suites;
      - flaky-test triage loops;
      - doc-wording checks on the VM.
    - **In the repository:**
      - the five tests that only restate a constant go; where one guards a property (`Send`), a compile-time check replaces it;
      - CI runs the workspace's tests once, under one private Weston, D-Bus included;
      - `mpfr-oracle` leaves the MSRV job;
      - the MPFR oracles and the Nehalem bit-identity check run when graphing or crmath change (bit identity kept);
      - timing-sensitive tests are `#[ignore]`d;
      - `guard.rs` keeps its regression tests of real bugs and drops what only repeats them.
    - **Kept:** the Astra and Neon reviews, targeted spot checks, `smoke`/`contract`/`sandbox`, `crash.rs`'s tests, the C++ goldens, and one real-app run at the final gate. Graphing's test consolidation stays for 0.5.
19. **Before the tag (the owner, 2026-12-06, typed in the thread "coordinator guy", answering the five questions of the release summary).** The questions were: (1) six unreferenced commits on protonvm; (2) ship baf0c7ce as reviewed, or take W5-F20's two fixes (the sound renderer stops once a limit has switched the theme off; a timing test `#[ignore]`d) with a third review round; (3) Aurora's per-frame cost after W5-F18b (1.19× against 1.05× on the VM); (4) the housekeeping list (graphing.yml's paths, AGENTS.md's stale lines, 0.3 copies of Swirls and Aurora, DGMNB's screenshot tag, the desktop checkout's untracked folders); (5) the bump, merge, tag and push. The owner's words:
    > 1 prune if they are no longer of value
    > 2 you decide, we aren't protecting against malware, that is the user's job, but what is the most graceful fail state? imma let you decide what is the more finished product
    > 3 accept, also have the models see if they can make further perf improvements without sacrificing quality
    > 4 cleanup anything no longer of use to dev alwayse
    > 5 push to main, dont tag .4 until actually satisfied

    What follows from them (the agents' reading, not the owner's words):
    - **(1)** A commit is pruned only if nothing in it is missing from the branches. One that holds unique work gets a branch and is reported.
    - **(2)** Decided by the agents, as the owner asked: W5-F20 is taken. A render that stops with GMNB's own message is the more graceful failure than one that previews a theme GMNB switches off. Its review is the final gate's round (§12.13's third), held on the commit after the performance pass and the cleanup, with the one full verification (§12.18).
    - **(3)** Aurora's cost is accepted. A Claude-led performance pass looks for faster hot paths whose output is byte-identical (shipped themes' renders, the goldens, the sounds), with no change to the guardrails (§12.16). Finding nothing above the noise is an acceptable result.
    - **(4)** Clearing out what development no longer uses is a standing instruction: merged wave branches, old scratch folders, build output, and lines in AGENTS.md that are no longer true. What a later step still uses stays until that step is done.
    - **(5)** `main` is fast-forwarded and pushed to GitHub with no tag and no version bump, and GitHub's CI result is reported. The bump to 0.4.0 and the `v0.4.0` tag wait until the owner says they are satisfied.
    - The agent in that thread relayed a longer reading. Where it goes beyond the words above, it is that agent's proposal.
20. **The rounds after §12.19's gate, and the verification for the tag (the owner, 2026-12-06, typed in the thread "coordinator guy").**
    - **19:42Z.** Asked about Astra round 15's one Medium on e41dc6dc (the sound renderer, an author tool, left an earlier render's `index.txt` and `index.tsv` behind when a render stopped; also in 0.3.0, so not blocking under §12.11), with (1) ship e41dc6dc as reviewed and list it for 0.4.1, or (2) fix it now, with another Astra and Neon round and a short check:
      > 2
    - **20:12Z:**
      > in the case of review, don't worry about usage.
    - **22:08Z.** Asked whether W5-V17, the full verification of e41dc6dc, counts for c2b4fccd under §12.18 (everything since changes only the sound renderer example, `tools/theming/sound_check.py` and `sound_sheet.py`, and `docs/theming-media.md`; none of it is built into GMNB or DGMNB, and the sounds step was re-run after each fix), with (A) W5-V17 counts, plus a short app check on the version-bump commit, or (B) the full verification run again on the final commit:
      > a

      Two minutes later, at 22:10Z:
      > actually b to make certain

    What follows from them (the agents' reading, not the owner's words):
    - **19:42Z:** Astra 15's Medium was fixed for 0.4.0 (94139008). The next rounds each found one or two more non-blocking Mediums in the same author tools, also in 0.3.0, and those were fixed the same way (2d0e7058, c2b4fccd). Astra round 18 then found 0 BLOCKING and Neon final 8 found 0 Medium+ on c2b4fccd, and GitHub CI passed on it.
    - **20:12Z:** §12.17's under-10% shares for GPT and Neon don't hold back review rounds. Claude still does the implementing and verifying.
    - **22:10Z, which replaces 22:08Z's "a":** W5-V17 isn't carried over. The full verification (§12.18's one run at the final gate: the shipped themes, real input, DGMNB, the 0.3 upgrade, and the shipped sounds) runs again on the final commit, once the open question below is settled. protonvm's verification kit was cleared with its /tmp on 2026-12-06, so it is rebuilt first.
    - Still open when this was written: whether the sound tools must also handle a render folder changed after the render (a copy cut short, a re-exported WAV). Astra round 18's two Mediums are of that kind, and a fix is drafted, not landed (a12bda3a on `r041-tsv-header`).
21. **The sound tools' scope and DGMNB's screenshots (the owner, 2026-12-06 23:14Z, typed in the thread "coordinator guy").** The questions, as relayed at 23:03Z: (1) the sound tools are held only to render folders the renderer wrote: land a12bda3a (both tools want `index.tsv`'s header line, and `sound_sheet.py` a 16-bit stereo 48 kHz WAV) and run one more Astra and Neon round with that scope in the brief (the agents' pick); or stop at c2b4fccd, with Astra round 18's two Mediums on the 0.4.1 list; or close the class with a row count in `index.tsv`, a format change. (2) DGMNB's metainfo screenshots fetched from v0.4.0 instead of v0.2.0, the same four pictures, with `check-versions.py` holding them to the release's tag like GMNB's: keep (the agents' pick) or drop. The owner's words:
    > 1 do recommend
    > 2 keep

    What follows from them (the agents' reading, not the owner's words):
    - **(1)** a12bda3a lands. The sound author tools (`crates/gmnb-sound/examples/render.rs`, `tools/theming/sound_check.py`, `tools/theming/sound_sheet.py`) are held to what they do with render folders the renderer wrote, whole or stopped part-way. A folder changed after the render (an index cut after a whole row, a WAV re-exported in another format) is outside that scope: a review finding of that kind is not a finding for 0.4.0, and goes to the 0.4.1 list if it is worth having.
    - **(2)** f185e20e (8c4979c9 on top of a12bda3a) is kept.
    - The final Astra and Neon round runs on the commit that would be tagged (a12bda3a, the Flatpak vendor-list fix, the 0.4.0 bump and DGMNB's screenshots), and the full verification (§12.20's B) runs on that same commit. Nothing goes to `main` on GitHub with the bump, and nothing is tagged, until the owner says they are satisfied (§12.19).
22. **The release (the owner, 2026-12-07 03:23:43Z, typed in the thread "coordinator guy", createdBy user, web).** The request, as relayed at 02:55Z: GMNB 0.4.0 is ready to release on f3dab7be. Astra round 22 and Neon final 12 found 0 Medium+, and the full verification W5-V21 passed (its two harness reruns named, because neither first attempt tested GMNB). The request asked for a go-ahead on each step in order: (1) fast-forward `main` to f3dab7be and push it, which puts the 0.4.0 bump on GitHub; (2) run the Packages workflow by hand on `main`; (3) if both pass, tag v0.4.0 on f3dab7be and push the tag, which publishes the GitHub release; (4) push the post-tag pin commit to `main` (the Flatpak commit and the Arch PKGBUILD checksum). If CI or Packages fails, the agents stop before the tag. The owner's words:
    > go

    What follows from it (the agents' reading, not the owner's words): all four steps are approved, in that order, with the tag only if GitHub CI and the Packages run both pass on f3dab7be.
23. **0.4.1, the GPT review seat and the blocker rule (the owner, 2026-12-08, typed in the thread "coordinator guy", createdBy user).**
    - **16:18:59Z (mobile),** while proton-ge's P18 was at its final gate, on a blocking finding from GPT 6.2:
      > Did this come from GPT 6.2?
      > Just wanted to put out the quick warning: 6.2 loves non-issue issues
      > [a YouTube link]
      > I'ma ask first that the bugs from 6.2 ge revaluatied and second that reviews are done by 6.1 sol
      >
      > with a or b, chances might actually be fine
    - **17:36:08Z (mobile):**
      > Simply put, the new rule is that if a application can actually easily stumble into the issue, then it is a blocker, and if it actually takes deliberate effort to trigger it, then consider it a non-issue.
    - **22:54:46Z (web).** The owner pasted a Discord exchange with the author of a vector-drawn Luau theme (the PR david-alleyn/GlazeMyNumbersBaby#2). The author reported GPU memory growing by about 480 MiB a second while GMNB repainted the theme's vector shapes, and moved the artwork to images. The owner's own lines in it:
      > Idk sounds like bad theme design in the start
      > I intentionally left it wide open
      > Yea otherwise there's edge case after edge case to go after and it just ends up locking down to the point you can't actually theme it that much
      > Here's the funny thing, Wasm is supposed to be a runtime that supports Rust.
      > Any compiled language should be able to run on Wasm.
      >
      > for GMNB perhaps a .4.1 is in order with a clearer modding system for wasm and luau so that resourting to building themes directly into the calculator isnt needed, that or
      > .5 on both should ditch both runtimes and have the interface system be open ended for easy theming in direct rust as a separate calculator.
    - **22:58:21Z (web),** after the coordinator's summary of 0.4.1 against 0.5:
      > lets not do the .5 route if there truly is issues with the code base, set off the dev, try to keep it all on vm so i can turn off my laptop.
    - **23:05:01Z (web):**
      > i meant to tell the gmnb instance on my laptop to kick it off, but in a way that it could be continued with my laptop off
      >
      > well i guess alert the two now and have them hook up

    What follows from them (the agents' reading, not the owner's words):
    - **0.4.1 is in development; 0.5 is not.** The work runs on protonvm, on the branch `v0.4.1-dev` (from `main` at 22282b8b), led by the thread "GMNB 0.4.1 dev coordinator (protonvm)", and doesn't wait on the laptop. It covers three things:
      - the vector-shape memory growth, once it is reproduced, or shown from GTK's source, to be GMNB's (the "if there truly is issues");
      - clearer Luau and Rust-to-WebAssembly authoring, so that a theme is made in the user themes folder rather than built into GMNB;
      - the 0.4.1 list from the 0.4.0 reviews.

      Themes stay wide open (§12): a fix doesn't limit what a theme draws. A bound on GMNB's own cache is GMNB's limit, not the theme's.
    - **Nothing is pushed, bumped or tagged for 0.4.1** until the owner says so. §12.19(5) and §12.22 were for 0.4.0.
    - **The GPT review seat is `gpt-6.1-sol`, not 6.2.** Gemini Neon keeps its seat. Both rules were said while proton-ge's P18 was under review. The coordinator applies them to GMNB as standing rules, and the owner's 0.4.1 go came after.
    - **The blocker rule sharpens §12.11.** A finding blocks when an application, a theme or a user can easily run into it. One that takes deliberate effort to trigger is a non-issue. It reads with §12's trusted-plugin rubric.
