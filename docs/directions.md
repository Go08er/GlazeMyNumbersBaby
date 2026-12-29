# GMNB / DGMNB: directions

The rules in force, as settled with the project owner. This page is kept
short and current: when a rule changes, its line here changes with it.

The long version, with each decision's date and reasons, is in git:
`git show v0.4.1:docs/directions.md`. A section number in a code comment, a
workflow or a commit message ("§12.13") is one of that version, or of the
owner's rulings after it, which are kept outside this repository.

## What the apps follow

- **Windows Calculator decides** how a control or a feature behaves, except
  where Windows itself is buggy. Its source is `reference/calculator`; name
  the file and line when a change rests on it.
- **Where GMNB and DGMNB differ from it on purpose** is in
  [differences.md](differences.md). The owner's own choices among them:
  - "." is always a decimal point, and "," is one too where the number
    format uses it. When the language can't be read, input is as in US
    English.
  - Graphing's variable field reads both, shows at most three decimals in the
    language's own way with no trailing zeros, and takes the value it shows.
    Text it can't read, and anything past ±1,000,000,000, leaves the value as
    it was.
  - A typed key whose button isn't on screen is heard, not drawn, in GMNB's
    own themes. Another theme may ask to draw it (`unseen`).
- **GMNB and DGMNB have the same default look.** What sets them apart is that
  DGMNB has no themes and is kept light on resources, so the look they share
  must be cheap enough for DGMNB to draw. Sizes come from `appcore::metrics`,
  which both apps read.
- DGMNB gets the best support and stability there is. GMNB aims for simple,
  neat, compact code.

## Themes

- **Themes are trusted, like desktop plugins.** Choosing a safe one is the
  user's part, and GMNB says so. What a malicious theme could do to GTK, a
  compiler or a font library is out of scope.
- **GMNB doesn't police themes.** There is no cap, clamp, time limit or
  memory limit on what a theme draws, loads or costs, and a missing one is
  never a finding. A check stays only if it keeps GMNB's own code correct (a
  panic, an overflow, a bad read).
- **Two protections stay:**
  - *The sandboxes.* Luau has no `require`, `loadstring` or bytecode, and
    reads only the theme's folder; a WebAssembly module gets no import it
    isn't given. No network, no other processes.
  - *The crash marker.* A theme that was running when GMNB crashed, or froze
    and was killed, stays off from the next start on, until the user chooses
    or reloads it. Every such theme is remembered, so two broken ones can't
    take turns.
- An ordinary error or trap fails that hook, with a note, and switches
  nothing off. Only an internal error of the engine unloads a theme.
- **Themes are always moving:** a theme moves for as long as its window can
  be seen, whether it is the window in use or not and however long nobody
  touches it. It stands still where the desktop says nobody can see the
  window (locked, asleep, covered, minimised or on another workspace),
  under reduced motion, and with its motion switch off. Where the desktop
  says nothing, its frames decide: sway and weston send none to a hidden
  window, niri about one a second.
- **Two routes, never both in one folder:** `theme.luau`, which may call
  WebAssembly helper modules, and `theme.wasm`. A helper for one or two
  themes belongs in a module; a Rust crate is for what themes in general need
  (drawing, pictures, sound).
- Modules are compiled when they are needed and kept in memory only, never on
  disk.
- A theme is made in the user's themes folder, never by changing GMNB. A 0.x
  release may break the theme API; its notes and
  [theming.md](theming.md) say how.
- The built-in themes must be good, and prefer speed. After a change to one,
  its version and its upgrade path change with it.

## Tests

- **A test earns its place** by holding a fixed bug, a behaviour of Windows
  Calculator, a user's saved data, or what the host promises a theme.
- The repository's theme tests are a small smoke and contract suite. No
  adversarial, fuzz, limit, cost or parity tests of themes. The thorough
  checks of the shipped themes are kept outside the repository and run when a
  shipped theme, the theme engine, the SDK, the media or sound crates or
  their dependencies change.
- Tests that depend on the machine's speed are `#[ignore]`d.
- Graphing's bit-identity and MPFR checks run when graphing or what builds it
  changes.
- **While developing,** check what the change touches: its own gates, and one
  reproduction in the real app of the bug it fixes.
- **Before a push to `main` or a release tag is recommended,** the full
  checks have passed on that exact commit: every gate
  ([`tools/gates.sh`](../tools/gates.sh)), the packages, every theme check,
  DGMNB, and an upgrade from the latest release (for 0.5.0, from 0.4.2). A
  step that couldn't run is reported and run again, never counted.
- **Typing with real key events,** the way a keyboard sends them, is part of
  the full checks only when the release changes something about input:
  shortcuts, focus, text fields, or the toolkit's version.
- **When only text has changed** since the full checks passed (Markdown
  files, release notes, comments), only the checks that compile nothing
  (`tools/gates.sh --quick`) and GitHub's own runs are repeated. Words in the
  apps, such as labels, are program: they need the full checks.

## Releases

- **The owner decides** what goes in, what holds it, and each push to `main`,
  tag and publication.
- **What blocks one:** a problem that is new since the last release and that
  someone can easily stumble into. What takes deliberate effort isn't an
  issue. What the last release already had goes to the next one, unless the
  owner says otherwise.
- **Upgrades:** GMNB promises upgrades from 0.4 on, and only those are
  tested. It has no code of its own for anything older: what an older
  version saved is read as far as it still fits (History, memory, equations
  and 0.3's settings do), the rest takes its defaults, and the app starts
  normally. Nothing of the user's is deleted or overwritten for it: a
  settings file from 0.2 is kept as `settings.json.0.2`, and a theme that no
  longer loads stays in its folder.
- Release notes are checked against the last release's tag. On GitHub they
  have no line breaks inside a paragraph, because GitHub shows each one.
- **Checked on the commit to be tagged, and written down with the release's
  other results:**
  - `tools/gates.sh --release <tag>` passes.
  - Every job of CI's run is green, Clippy's and the Nix packages' too, and
    so are the Graphing checks and the packages.
  - Each packaged app, installed as a user has it, starts, calculates,
    saves a session and opens it again, and GMNB loads a theme. (The Arch
    job's tests are built without the link-time optimisation its apps
    have.) This trial is also made once in a session without the
    accessibility service (the AT-SPI bus that screen readers use), since
    an app once crashed only there.

  If only text has changed since these passed, the commit to be tagged
  needs only what [Tests](#tests) says for that: `tools/gates.sh --release
  <tag> --quick` and GitHub's own runs.
- `main` is only ever fast-forwarded. The tag goes on the commit that CI and
  the Packages workflow passed. After publication, the Flatpak and Arch
  sources are pinned to it.

## Working rules

- **No recursion in code written for this project.** Libraries may still use
  it inside themselves, and so may what a base project already had before we
  changed it; our Rust port of Windows Calculator's engine is ours. The rule
  holds in the apps, tests, tools, scripts, and themes' Luau and modules. In
  Rust the measure is the compiled program: what counts is a function that
  can be entered again before it has returned, directly or through other
  code (another function, a closure, a trait object or a library's
  callback), and any type that contains itself, because copying, comparing
  and dropping it is recursion written by the compiler. A general helper
  used inside its own closure with another closure (`map` in `map`, our
  `Part::up` in `Part::up`, a table in a table of the themes' SDK) doesn't
  count: that is loops within loops, their depth written in the source. In
  Python, Luau and shell scripts, which we don't compile, what counts is any
  function that calls itself, directly or through others, closures included.
  Use a loop with a list of its own instead, with the same results and the
  same limits on depth and size — limits people meet today stay or get
  higher, never lower.

  Handlers and timers don't count if the call that set them up has returned
  by the time they run; a handler that sets off its own signal while it is
  still running does count. What is left is listed in
  [`tools/recursion/known.txt`](../tools/recursion/known.txt), and that list
  only gets shorter: new code follows the rule. From 0.5.1 it names three
  places, each of a fixed depth: `Facts::modify`, which the egg library
  calls back and which ends after one step, and GMNB's `WidthBin` and
  `MaxWidth`, which GTK measures and places one inside the other, two deep
  at most (`apps/gmnb/tests/nesting.rs` holds that). The rest of the file
  names the places where the check sees a way back through a closure (a
  handler, a timer, a worker) whose calls don't nest, each with its reason,
  and the few functions a theme can make run again through Luau, which Luau
  ends.
- Never add a limit, a lock protocol or a defensive subsystem, or make an
  architectural ruling, without the owner's approval. Ask instead.
- Run or measure every example and side effect before offering the owner a
  choice.
- Compile and test on the dev VM. Delete only literal paths inside your own
  folder, sizes listed first; keep reusable tools in git or the VM's home
  folder, not in `/tmp`.
- Clear away what development no longer uses, once nothing cites it. A
  branch with work found nowhere else stays.
- **Read other projects, never write to them.** Reading their bug reports,
  pull requests and fixes is welcome, and a fix may be taken over where its
  licence allows, with credit. Nothing is sent to them: no issues, comments,
  reactions, pull requests or mails, and none is proposed, unless the other
  project is itself mostly written by AI; then it may be suggested, and the
  owner decides. A fault in a library is worked around here and noted as
  one. A commit message, pull request or release text of ours has no link to
  another project's issue or pull request, no `owner/repo#number` and no
  `@name`, since GitHub tells the other side; credit and references in files
  stay.

## Settled, and not to be reopened without a reason

- **CPU:** both apps are built for baseline x86-64; crmath and Cranelift pick
  faster code at run time.
- **Settings:** one JSON file, read with defaults for what is missing or
  wrong, saved by a temporary file and a rename, one `.bad` copy if it can't
  be read. A saved calculator fits its budget (`calcvm::fit_state`).
- **GPU cache:** GMNB sets GTK's to 1 s (`GSK_CACHE_TIMEOUT` in the
  environment wins). No setting for it.
- **Number locale:** GMNB sets it to "C" before GTK starts, so that themes
  load in every language.
- **Libraries:** wasmtime stays on its 36 LTS line. ureq uses AWS-LC. winit
  isn't forked; `THIRD-PARTY-LICENSES.txt` and the README carry the source
  offer for its LGPL file.
- **Graphing:** `certify/` is the only analysis engine. One plotter draws
  implicit equations and inequalities, proven by interval arithmetic, with
  its work counted, not timed; what it doesn't prove is drawn as a guess
  and marked as one.
