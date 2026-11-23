# GMNB & DGMNB

The open-source **Windows Calculator**, ported to Rust — twice.

- **GMNB — GlazeMyNumbers,Baby** looksmaxes: a GTK 4 / libadwaita interface
  that is considerably more beautiful than a calculator has any reason to be.
- **DGMNB — Don't Glaze My Numbers, Baby** resourcemaxes: the same calculator
  drawn in software with a plain interface, in about 13 MB of memory, doing
  nothing at all while it waits.

Both have every mode of the original: Standard, Scientific, Programmer,
Graphing, Date calculation, and thirteen converters (including live
currency), plus history, memory, keep-on-top, copy/paste and the full
keyboard map. The arithmetic is not a re-imagining: the original
arbitrary-precision engine (`Ratpack` + `CalcManager`) was ported
function-for-function and is checked against the real C++ engine.

> Not affiliated with or endorsed by Microsoft. Based on
> [microsoft/calculator](https://github.com/microsoft/calculator) (MIT).

## GMNB: pointlessly beautiful

<p align="center">
  <img src="docs/screenshots/standard.png" width="49%" alt="GMNB Standard mode with history, in the Aurora theme">
  <img src="docs/screenshots/graphing.png" width="49%" alt="GMNB Graphing mode, in the Swirls theme">
</p>
<p align="center">
  <img src="docs/screenshots/programmer.png" width="24%" alt="GMNB Programmer in the default look, light">
  <img src="docs/screenshots/currency.png" width="24%" alt="GMNB Currency, in the Sprinkles theme">
  <img src="docs/screenshots/scientific.png" width="24%" alt="GMNB Scientific, in the Sprinkles theme, dark">
  <img src="docs/screenshots/themes.png" width="24%" alt="GMNB's theme settings">
</p>

Out of the box GMNB looks exactly like DGMNB, and can be made see-through
(Settings → Window → Background opacity) with its text kept readable. Every
other look is a **theme**: a small [Luau](https://luau.org) script in a
folder of its own that restyles the calculator and can draw on it, with
pictures, animations and sounds of its own, run in a sandbox with time and
memory limits ([`docs/theming.md`](docs/theming.md)). No protection is
complete: GMNB is not responsible for the actions of third-party themes, so
make sure you trust a theme's author before you use it. GMNB comes with
three:

- **Aurora**, the look GMNB was born with: an aurora behind glass keys,
  curtains of light drifting over a night sky, in seven palettes.
- **Sprinkles**, an 8-bit doughnut shop: press = and your number comes out
  glazed, with sprinkles and chip-tune sounds. Five flavours, and two
  of your own: System, iced in your desktop's accent colour, and
  Freestyle, in colours you pick.
- **Swirls**, flowing paint inspired by ly's ColorMix, under a
  calculator of dark glass; the keys stir it. Six sets of colours, and
  two of your own: System, worked out from your desktop's accent colour,
  and Freestyle, from three colours you pick.

On a see-through window (Settings → Window → Background opacity)
Sprinkles becomes a shop window under its awning, and Swirls' paint
becomes ribbons under the glass keys.

They are installed into your themes folder the first time GMNB starts,
where they are folders like any you add: delete the ones you don't want
(Settings → Theme → *Restore built-in themes* brings them back), and drag
in new ones (*Open themes folder* opens it in your file manager).

A theme's WebAssembly modules (the built-in Aurora is one) are compiled
the first time it is applied and kept in `~/.cache/gmnb/modules`, so that
the next start reads them instead (16 MiB at most; safe to delete).
Settings → Window → *Keep compiled themes on disk* turns that off, and
removes what was kept ([`docs/theming.md`](docs/theming.md#compiled-modules-on-disk)).

## DGMNB: don't glaze my numbers

<p align="center">
  <img src="docs/screenshots/dgmnb-standard.png" width="49%" alt="DGMNB Standard mode with history">
  <img src="docs/screenshots/dgmnb-graphing.png" width="49%" alt="DGMNB Graphing mode">
</p>
<p align="center">
  <img src="docs/screenshots/dgmnb-currency.png" width="30%" alt="DGMNB Currency">
  <img src="docs/screenshots/dgmnb-programmer.png" width="33%" alt="DGMNB Programmer, dark">
</p>

Light or dark (following your desktop), your desktop's accent colour if it
shares one (kept readable), no GPU, no animations, no idle CPU.

## Memory

| App (760×700 at 1× scale, idle) | RSS | PSS | Idle CPU |
| --- | --- | --- | --- |
| GMNB, default (Vulkan) | 329 MiB | 252 MiB | 0.1–0.3% |
| GMNB, software renderer (`GSK_RENDERER=cairo`) | 70 MiB | 58 MiB | 0% |
| GMNB with a built-in theme, software renderer, once it settles | 74–79 MiB | 62–67 MiB | 0% |
| **DGMNB** | **11.7 MiB** | **8.6 MiB** | **0%** |
| DGMNB, Graphing with three equations | 13.7 MiB | 9.5 MiB | 0% |
| DGMNB at 2× scale (the window buffer quadruples) | 21.1 MiB | 12.8 MiB | 0% |
| *KCalc 26.08.1, for reference (Qt 6)* | *79 MiB* | *36 MiB* | |

DGMNB's toolkit was picked by measuring a bare window with keys in each
candidate: winit + softbuffer + tiny-skia 9 MB, iced (tiny-skia) 14 MB,
Slint (software) 21 MB, GTK 4 without libadwaita 50 MB. Those prototypes
and the measurement scripts are in [`tools/bench`](tools/bench). DGMNB draws
straight into the compositor's shared-memory buffer and only redraws when
something changes. Its figure includes AccessKit's screen-reader bridge
(idle when no screen reader is running), the Wayland clipboard, and live
desktop colours.

GMNB renders on the GPU so a theme's blur, glow and animations stay cheap on the CPU;
nearly all of its extra memory is the GPU driver (here NVIDIA's Vulkan
stack) loaded into the process. To trade animation smoothness for memory,
turn off **Settings → Window → Vulkan acceleration** (it applies from the
next launch), or for one run:

```sh
GSK_RENDERER=cairo gmnb
```

An explicit `GSK_RENDERER` always wins over the setting. The same group's
**Background opacity** slider makes the backdrop see-through, so the desktop
shows through the window; whether it's blurred into frosted glass is up to
your compositor (most blur translucent windows only when told to, e.g. a
window rule for GMNB's app ID).

Measured with [`tools/bench/mem.sh`](tools/bench) on NixOS with an RTX 3070
(NVIDIA driver 595.112.07), in a headless Wayland session (weston) at
760×700, idle in Standard mode unless noted. RSS counts shared libraries in
full; PSS splits them between the processes using them. Numbers will differ
with other GPUs, drivers and fonts. The Vulkan row most of all: it is mostly
the driver's own memory, and it has measured anywhere from 205 to 329 MiB
RSS (121 to 252 MiB PSS) on this machine; measured side by side on the same
day, 0.3's default look took 329 MiB where v0.2.0's took 393. It also takes a while to settle:
measured 6 seconds after start (`mem.sh`'s default), GMNB on Vulkan has
read 3–19% CPU and less memory while the GPU stack warms up; with
`SETTLE=30` it reads the 0.2–0.3% idle and the range above. The other
rows' RSS has held within a few percent; PSS moves more, since it depends
on which other processes share the same libraries at the time. The theme
row is Aurora, Sprinkles and Swirls, measured 70 seconds after start, once
their animations have settled; what each costs while it moves is in
[`docs/theming.md`](docs/theming.md).

GMNB may not grow past **4 GiB**, whatever the theme or the calculation:
a theme's frames may have the renderer hold 768 MiB off-screen between them,
whatever the window's size; past 3.5 GiB GMNB saves the session and
switches the theme off (a toast says so); and the kernel holds GMNB's own
memory (its heap, its threads, the software renderer's surfaces) at 4 GiB
(`RLIMIT_DATA`), past which an allocation fails and GMNB exits, its
settings saved. NVIDIA's buffers for what is drawn are the driver's,
shared with the card, and outside that count: the first two hold them
([`docs/theming.md`](docs/theming.md#the-memory-of-the-whole-of-gmnb)).

Every theme is also held to a frame-rate floor on the computer it runs on:
under 10 frames a second over 10 s of its frames, or two frames past half a
second within 10 s of each other (one alone is forgiven: a first use, a
hiccup); that is what the window's frames cost to paint, not how often the
theme asks for one. GMNB then switches it off, goes back to the base look and
marks it "Too slow on this computer" in Settings, where a switch uses it
anyway ([`docs/theming.md`](docs/theming.md#the-frame-rate-floor)).

## Install

Every release attaches all of these to its
[GitHub release](https://github.com/Go08er/GlazeMyNumbersBaby/releases).

| Platform | GMNB | DGMNB |
| --- | --- | --- |
| **Flatpak** (any distro) | `flatpak install --user GMNB.flatpak` (GNOME 51 runtime) | `flatpak install --user DGMNB.flatpak` (freedesktop 26.08 runtime) |
| **Arch Linux** | `sudo pacman -U gmnb-*.pkg.tar.zst` | `sudo pacman -U dgmnb-*.pkg.tar.zst` |
| **Debian 13+ / Ubuntu 25.04+** | `sudo apt install ./gmnb_*_amd64.deb` | `sudo apt install ./dgmnb_*_amd64.deb` |
| **Fedora** | `sudo dnf install ./gmnb-*.rpm` | `sudo dnf install ./dgmnb-*.rpm` |
| **NixOS / Nix** | `nix run github:Go08er/GlazeMyNumbersBaby` | `nix run github:Go08er/GlazeMyNumbersBaby#dgmnb` |

The Arch `PKGBUILD` is a split package that builds both
(`makepkg -si` in `packaging/arch`).

**CPU:** on x86-64 PCs, GMNB's packages are built for x86-64-v3, so GMNB
needs a CPU with AVX2 (x86-64-v3): Intel Core from Haswell (2013) or AMD
from Excavator (2015) on, though not every Pentium, Celeron or Atom has
it. On any other it says so and stops, rather than crashing:
`gmnb` is a small launcher, built for any x86-64, that checks the CPU and
then runs the real program from `libexec/gmnb/` (`lib/gmnb/` on Arch).
Its message goes to stderr, and, started from a desktop, to a notification
(given 5 seconds) or a dialog; with no display it doesn't try either.
DGMNB runs on any 64-bit PC. ARM builds of both have no such requirement.

**Display:** both apps need a Wayland session. There is no X11 support, not
even through XWayland: started without a Wayland display, each prints a
one-line message saying so and exits with status 1.

### NixOS module

```nix
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.gmnb.url = "github:Go08er/GlazeMyNumbersBaby";

  outputs = { nixpkgs, gmnb, ... }: {
    nixosConfigurations.myhost = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        ./configuration.nix # your existing configuration
        gmnb.nixosModules.default
        {
          programs.gmnb.enable = true;  # the glazed twin
          programs.dgmnb.enable = true; # the lean twin
        }
      ];
    };
  };
}
```

In an existing flake, add the input and the two module lines to your host.
There's also `gmnb.overlays.default` (adds `pkgs.gmnb` and `pkgs.dgmnb`) and
`gmnb.packages.<system>.{gmnb,dgmnb}` for Home Manager or
`environment.systemPackages`.

## Building from source

Everything goes through the flake; you don't need Rust installed.

| What | Command |
| --- | --- |
| Dev shell (cargo, rustc, clippy, rust-analyzer, GTK, Wayland) | `nix develop` |
| Run from source | `nix develop -c cargo run -p gmnb` / `-p dgmnb` |
| Native Nix packages | `nix build .#gmnb .#dgmnb`, or `nix run .#dgmnb` |
| **Flatpak bundles** | `nix run .#flatpak` → `dist/GMNB.flatpak`, `nix run .#flatpak-dgmnb` → `dist/DGMNB.flatpak` |
| Flatpak bundle + install | `nix run .#flatpak -- --install` (same for `flatpak-dgmnb`) |
| Refresh `cargo-sources.json` after changing dependencies | `nix run .#update-cargo-sources` |
| Check it against the manifests' pinned commit (at a release, once they are pinned; `HEAD` for the tree) | `packaging/flatpak/check-sources.py` |

Without Nix: Rust ≥ 1.92 and a C compiler for the vendored CORE-MATH (on
x86-64 one that knows `-march=x86-64-v3`: GCC ≥ 11 or Clang ≥ 12), then

- GMNB: GTK ≥ 4.18 (with its Wayland backend), libadwaita ≥ 1.7 and
  Pango ≥ 1.56, a C++17 compiler (g++) for Luau, which runs its theme
  scripts, and `cargo build --release -p gmnb`;
- DGMNB: libwayland-client (and libxkbcommon at run time), and
  `cargo build --profile lean -p dgmnb`. The `lean` profile optimises for
  size, since DGMNB's own code is most of its memory, but keeps the number
  crunchers at full speed.

> Flakes only see files git knows about. After adding files, `git add -A`
> (staging is enough); the Flatpak scripts refuse to build if they find
> untracked files.

### Packaging layout

```
packaging/
  io.github.Go08er.GlazeMyNumbersBaby.{desktop,metainfo.xml}       GMNB
  io.github.Go08er.DontGlazeMyNumbersBaby.{desktop,metainfo.xml}   DGMNB
  icons/
  flatpak/   canonical manifests (Flathub-style: git tag, and its commit once tagged, + cargo-sources.json)
  arch/      split PKGBUILD (gmnb + dgmnb)
  debian/    copy to ./debian, then dpkg-buildpackage -b (needs rustup's cargo)
  fedora/    gmnb.spec (+ the dgmnb subpackage)
  licences/  generate.sh: regenerates THIRD-PARTY-LICENSES.txt from Cargo.lock
nix/         package.nix, dgmnb.nix, NixOS module, Flatpak tooling
```

Until it is tagged, a release is marked unreleased: `type="development"`
in the metainfo files, `UNRELEASED` in `debian/changelog`. Tagging means
dating it there and in the Fedora `%changelog`; the `Packages` workflow
refuses a tag that's still marked. The `PKGBUILD` at the tag has
`sha256sums=('SKIP')` (it can't hold the sum of the archive it is in, and
the workflow refuses a tag where it doesn't): the workflow checks GitHub's
archive of the tag against the tag's tree and writes the `.SRCINFO`, and a
`PKGBUILD`, with the archive's sum, which a commit after the tag pins, as
0.3.0's was pinned.

`nix run .#flatpak` reuses the canonical Flatpak manifest verbatim, only
swapping its source for an offline tarball with every crate vendored by Nix.
So it doesn't build the canonical pair, the pinned tag with
`cargo-sources.json`: `packaging/flatpak/check-sources.py` compares that
commit's `Cargo.lock` with the list. Between releases the manifests pin the
last tag while the list follows the tree, and it says so.
The `Packages` workflow builds the Flatpak, Arch, Debian and Fedora packages
in their real distro containers and attaches them to the release.

## Layout

```
crates/ratpack      Ratpack + Number/Rational/RationalMath (arbitrary precision)
crates/calcmanager  CEngine + CalculatorManager + history + expression commands
crates/calcvm       StandardCalculatorViewModel & friends (UI-agnostic)
crates/unitconv     UnitConverter engine, unit tables, currency, view model
crates/datecalc     DateCalculator + its view model
crates/copypaste    CopyPasteManager (paste validation → key sequences)
crates/graphing     Graphing engine (parser, sampler, certified analysis)
crates/crmath       CORE-MATH's correctly rounded functions (vendored C),
                    built for x86-64 and x86-64-v3, picked at run time
crates/appcore      Everything the twins share that isn't drawing: modes, key
                    layouts and the keyboard map, settings, colour maths,
                    graph sessions, a tiny D-Bus client, time zone fix
crates/gmnb-theme   GMNB's themes (docs/theming.md): a sandboxed Luau VM
                    (mlua) with a heap cap and deadlines, the theme API's
                    values and its schema, the resolved style and the CSS
                    written from it, and the WebAssembly host (wasmtime) for
                    themes' modules and themes that are a module alone
                    (docs/theming-wasm.md); never linked into DGMNB
crates/gmnb-media   What a theme shows that is a picture (docs/theming-media.md):
                    the four still formats decoded by Rust crates behind
                    size caps, animations composited and played on one
                    thread; never linked into DGMNB
crates/gmnb-reference  The field pass and the grain's noise as GMNB made them
                    until 0.4, kept only as what the modules' tests are held
                    to; built by tests alone, never into an app
crates/gmnb-sound   A theme's sounds (docs/theming-media.md): the synthesiser,
                    sound files, the mixer and the PulseAudio-protocol
                    output; never linked into DGMNB
apps/gmnb           The GTK 4 / libadwaita application
apps/gmnb-launcher  Installed as `gmnb`: checks the CPU, then runs GMNB
apps/dgmnb          The software-drawn application (winit, softbuffer,
                    tiny-skia, swash, AccessKit)
modules/            The WebAssembly the built-in themes ship (Aurora, Swirls'
                    paint), the SDK a theme in Rust is built with, and the
                    template theme; built by modules/build.sh, committed
tools/oracle/       C++ drivers that generate the golden test data
tools/fonts/        How DGMNB's embedded font subsets are made
```

## Verification

`nix develop -c cargo test --workspace` runs **1,903 tests** (counts include
doctests; twenty-six more are `#[ignore]`d: a live currency fetch, the full
metamorphic graph sweep, 20,000 random saved sessions, the
cross-checking tester's long run, single-expression check and case list,
the theme engine's frame-call timing, the frame-cost probe against the software renderer (`tools/theming/README.md`), two measurements of what a
theme's pictures cost, what a pass of Swirls' paint costs against the field pass it came from, what Luau Aurora's light and grain cost against what they replace, Swirls' paint and Aurora's sky written out frame by
frame for looking at, the hostile Vorbis files their own test decodes in a child
process, three comparisons with v0.3.0 (every call of `gmnb` and `draw` with random arguments, Sprinkles through style, every layer, its tiles and its sounds, and what a layer's standing list shows of a picture another layer sets again: each is run on a checkout of v0.3.0 and on this one, and the files it writes compared), Swirls' paint given a size whose pixel count wraps (a Low left until the modules are next rebuilt), the four longest sweeps of the built-in themes, and three sweeps of
every built-in theme's frames for their cost against the frame cap).
`cargo run --release -p graphing --example sweep`
checks graph analysis against about 3,400 generated functions (shifted,
offset, scaled and stretched variants, close and far centres, jumps,
incommensurate sums, values beyond a double's range) for claims the
function's own values contradict, and exits with an error if it finds one;
`--legacy` checks the earlier sampling engine behind its own check, and
`--ungated` that engine alone.
`cargo run --release -p graphing --example oracle` is a second, deliberately
independent check of the same answers (it shares none of the app's checking
code, only its formatter and reference evaluator). The D-Bus
tests start their own `dbus-daemon` from the dev shell (and skip without
it). DGMNB's Wayland clipboard test copies text, so it only
runs against a compositor named in `DGMNB_TEST_WAYLAND_DISPLAY` (a headless
weston's socket, say), never your session's. [`tools/native`](tools/native) drives either app by real keystrokes in a headless private sway session and reads the display over AT-SPI, for development checks. The heart of it
is differential testing against the *real* C++ engine, compiled from the
upstream sources with g++:

| Crate | What's checked |
| --- | --- |
| ratpack (19) | 13,628 golden cases from the C++ Ratpack (every op and function, all angle types, radixes 2, 3, 8, 10, 16 and 36, formats, precisions, error codes), byte-for-byte but for the 87 that write a number below 1 in scientific notation, where the port keeps the digits upstream cuts (each checked to be the value rounded to the precision exactly, and upstream's to be the same value cut); that rounding checked with whole-number arithmetic for random values, exponents to ±9999; port of `RationalTest.cpp` |
| calcmanager (86) | 3,500 golden command sequences replayed against the C++ `CalculatorManager` (every display callback, expression token, history and memory state; 46 of them show a number F-E cut short upstream, 83 numbers listed with upstream's text and ours in `tests/data/golden_scientific_deviations.txt`, and nothing else may differ); ports of `CalcEngineTests`, `CalcInputTest`, `CalculatorManagerTest` |
| calcvm (187 + 1 ignored) | Ports of `StandardCalculatorViewModelTests`, `HistoryTests`, the snapshot tests, plus programmer/paste/event coverage and the saved-state size budget (long pasted sessions keep their newest History, memory and modes) |
| unitconv (145 + 1 ignored) | Ports of `UnitConverterTest.cpp`, `UnitConverterViewModelTests`, currency tests, a known value for every unit, network-policy cases, the fetch against a loopback server, a saved category the converter doesn't have ignored |
| datecalc (40), copypaste (40) | Ports of `DateCalculatorTests` and `CopyPasteManagerTests`, plus paste key-sequence tests |
| graphing (455 + 4 ignored) | Parser, certified explicit plots (no join across a pole, jump, domain edge or hole; nothing visible left out; chords within tolerance; holes marked and unjoined, and no false ones, at hundreds of canvas sizes; steep lines up to 10³⁰⁰·x) and holes, tracing values and steep-curve stepping, implicit/inequality plots, sliders (kept while their equation isn't drawn, remembered while no equation uses them), function analysis (the certified panel: no row certified wrong on the certify corpus truth table, exact forms only where proven, partial lists and unknown rows, a monotone piece or extremum at a domain end only where the proof reaches it, nothing read across a gap beside a hole or a cut of the domain; poles, zeros and domains far out, tiny bounds, points where an intermediate is undefined, values beyond a double's range), frame-time budgets, prompt cancellation of running plots and analyses (the heaviest known analyses bounded and cancellable), and regressions for hostile input (deep nesting, huge nCr/nPr, extreme ranges, runaway analysis, dense pole families) |
| appcore (73) | Keyboard map, key scripts, a text field's undo history (typed runs, its bound, redo cleared, the selection restored), converter paste validation, settings storage (huge/corrupt files, per-section budgets, a long calculator session that used to cost the whole file, a byte-order mark or a stray byte costing no other setting), colour contrast, saved-equation sanitising, D-Bus wire format (both byte orders), hostile and fuzzed messages, portal signals from impostors and the OpenURI request flow against a stand-in portal on a private bus; the base palette pinned, readable for any accent, and the least scrim that keeps text readable on a see-through window |
| crmath (1) | The vendored CORE-MATH's two builds (baseline and x86-64-v3) give the same bits |
| gmnb-theme (471 + 17 ignored) | The theme sandbox against hostile scripts: runaway loops at load and in calls (also inside `pcall`, coroutines, a sort comparator and a backtracking pattern), one library call past the deadline (a timeout, and four times past it switches the hook off at once), the contract's budgets and a span shared by several calls, recursion through Luau and C, memory bombs (fatal: the engine stops) and host work with the heap full, `require`/`loadstring`/`getfenv`/`debug` gone, the exact globals left, read-only libraries and host tables, bytecode refused, huge and odd error values; the value tree's caps (depth, values, 4 KiB strings), cycles, mixed and sparse tables, NaN and infinities, metamethods that never run; strikes disabling a hook; the frame-call cost (ignored: `--release -- --ignored`); the host's tables counted apart from the theme's heap; scales one inside another kept within what can be drawn, SVG data within reach, and circles and rounded corners far out drawn as curves; what a frame costs to draw capped (each call charged by what it covers and its kind, a dashed stroke too by its dashes, and a filled or stroked path by how its lines lie across each other: a star of 8000 corners stroked took the toolkit 12 s, and was 1.3% of a frame's allowance by area; and by more than what they cover: a box shadow by its blur, box and corners, inset or outset (a shadow under each of 36 keys at a blur of 30 and a glass keypad's two a key drawn; hostile ones refused), a rounded or turned clip for all drawn inside it, each font past eight, a tiled picture by its own pixels, a blend by its mode), and the built-in themes' busiest frames within it; what the window's layers have the renderer hold off-screen capped whatever the window's size and scale (Round 7's 64 circles over a window of 3840×2160 refused, a frosted-glass theme drawn there), and the built-in themes' within a third of it. The style pipeline: `{}` resolves to exactly the base, the base pinned against DGMNB's constants, unknown keys and wrong types noted with the base kept, numbers clamped, the load and `style` limits, `ctx` as the contract has it, theme files kept inside their folder, discovery; the built-in themes written into the themes folder once (a deleted one not again, restored, an update only over a folder as GMNB wrote it, never over or through a folder or link of the user's, GMNB's own copy standing in when a folder can't be written) and loading from their folders as from GMNB's copies; the built-in themes run for every palette or flavour, light and dark, at three opacities with no notes, and Aurora's keys asking for no more room than the base's; every property the stylesheet reads emitted, a theme's values as CSS, no theme string reaching the stylesheet as text, the main and live providers, and the readability rules, the keyboard's focus ring among them (never hidden: a floor for any theme, whether it lies outside its control or inside it, judged on the window, the keys, the header, the sidebar, the panels and the narrow window's sheet, and every built-in ring read on what it lies on, at every opacity from 0.1 to 1). Sprinkles, the theme made of pictures: its four layers at rest and mid-animation under the real limits, what they paint under and as text read out of the pictures themselves (the awning's stripes, every pixel of the icing on a glazed number), and its sounds in every flavour; its System and Freestyle flavours in rule 2's extreme colours, all round the accent wheel and in random picks, their pictures following a new colour, and a long drag through the colour chooser never filling its heap. Swirls, the theme made of one computed picture, coloured by the WebAssembly module it ships: its pictures byte for byte the field pass it came from (7.8 million pixels: random snapshots and glides, ramps with and without opacity, one and two channels, Swirls' own sizes from the tile's to 533×300 and the largest a field makes, and a field, glide, scale and offset of numbers that aren't finite or lie at the ends of a float), its paint written again after a timeout stopped it (the next frames those of a Swirls never stopped, flowing and still, and so when the frame after the stop brings a new ramp too), readouts drawn together as in a page's crossfade each painting its own slice with no take refused, an edited copy without its paint, or with a broken one, drawing no paint and saying so; what its layers ask for flowing, held still, stirred and under reduced motion, thirty pictures a second on the app's own clock on screens from 50 to 240 Hz, every pixel of its paint one of the 768 colours of its ramp that the readability tests put under every text, the background within its limits from 300×400 to 3840×2160 and within its memory while a window is resized, what a frame costs, every page fitting the least window and a shrunk readout fitting its width, its slow-machine guard not fooled by a machine busy for a moment, holding the paint coarse (no pumping) while the machine stays busy and as fine as a quiet one's once it is quiet, every event's push of the paint worn out by the time the event goes, and its sounds (the scale, a result's rings, the pours). Luau Aurora (the built-in until 0.4, kept in the tests as the reference the built-in module is held to), whose aurora is a field drawn as a mask, its light and its grain made by WebAssembly modules (its light Swirls' paint byte for byte, its grain `gmnb.noise`'s recipe: byte for byte what they replace, at Aurora's grids and sizes, and its two grains and 40 others), an edited copy missing either, or with a broken one, drawing nothing there and saying so, each grain filled once, in the first frame drawn in its scheme, and standing: every frame made of its stars, one mask and the palette's lights through it and nothing else, each pixel painted the light at its height and no more of it than its strength, in every palette, opaque and see-through, standing, drifting and with every pulse; every text and the focus ring read over every colour its window can show (the sky, each light, the blends, a star), at seven opacities over black and white; on a see-through window the lights staying while the sky, the stars and the grain go, and the frost coming in by sixty-fourths with no step; fifteen pictures a second and no light coloured for nothing; within its limits from 300×400 to 3840×2160 and its memory while a window is resized, its slow-machine guard not fooled by a machine busy for a moment and the sky as fine as a quiet machine's once it is quiet, a long drag through Freestyle's colour chooser leaving the other palettes' tiles remembered, and the Enter key held down dropping no frame; a background layer's `fade` key; a theme's font named like one the app or the desktop has left out (its family names read from the file as fontconfig reads them, and a file that can't be fully read refused); and what a hostile theme can reach since: the calls removed in 0.4 (`draw:field`, `gmnb.ramp`, `gmnb.noise`) saying so and what to use instead, a thousand times and given huge tables, `fade` given anything, `visible` and actions that fail, loop or return a million keys, colour and slider options given any value, a theme folder's links, FIFOs and odd files. A theme's WebAssembly modules: one that fills a picture, end to end and hashed; NaNs canonical, scalar and SIMD; every limit hit on purpose (five modules, 256 KiB together, a 32 MiB file refused by its size alone, memory grown past 64 MiB, 65 536 pages declared, an import, a start function, random, cut and text files, a component, a table too big to start); an endless loop in a frame (`Timeout(8ms)`, a strike each, off at three) and in a hook given a load's 250 ms; caught by `pcall`, once and a hundred times, for one deadline's worth; stopped on a thread that blocks the timer's signal; the module afresh after a timeout and keeping its memory after a trap; recursion, division by zero, memory out of bounds, `unreachable`; wrong calls doing nothing, noted once a call site; a module's picture premultiplied (colours over the opacity clamped as it is taken, a pixel a word at a time the same as a byte at a time for every colour and opacity) and kept per layer (two readouts taking one picture thirty times a second each, never refused; one refused drawing its own last, not the other's; a tile's take changing nothing a window layer draws or spends, and lasting for that tile only, the next taking nothing drawing what a layer that never took it draws; past 32 layers the one used longest ago let go, its allowance whole when it is back), a draw showing a picture as it was drawn, `ready()` owing the frame, charged at its size with the earlier versions still shown (refused past the image total and past 1024, a note and a frame owed, a `gmnb.pixels` set and a new layer taking what it shows too; the total kept always what the pictures hold, worked out afresh), a `gmnb.pixels` set called on a module's picture changing nothing, any shape of a field's 262 144 pixels (Swirls' at 1920×1080, Aurora's light a window wide); hooks held until the modules are ready; a module compiled once taken from memory, and six loads of one module while it compiles compiling it once; hostile shapes (60 000 nested blocks, one function at the cap) compiled on the thread; and the base look and the built-in theme without modules making no engine, signal handler, timer or thread, Swirls applied making one compile, Luau Aurora after it one more, its light taken from memory, and the built-in Aurora one more again (a process of its own). Aurora as a theme's own module (`theme.wasm`, built from `modules/aurora` with `modules/sdk`; the built-in Aurora since 0.4): its background beside Luau Aurora's file drawing what the Luau draws on one clock: every op, the light's and grain's pixels byte for byte, `again` and `retry`, over ten palettes, see-through, every event kind, still, resized, and busy and slow machines; and its limits: an import the host doesn't offer, or of another type, refused with a note; an endless frame stopped at its deadline, a strike each, off at three; a trap struck and the module started afresh, keeping the pictures it made; and a theme that is its `theme.wasm` alone: its values (the theme table, what its hooks return) read as Luau's converter reads the same Luau values, under its caps, the SDK's encoder round-tripped, every hostile value (outside the memory, a count past any value, not UTF-8, an unknown tag, bytes after it, NaN, a key twice, nil in a list, too deep) one strike and every hostile table one load error; its table read without compiling it, every kind of hook (each layer's draw, `place`, `style`, `sound`, `preview`, `visible`, an action) dispatched to its export, held while compiling without a strike, struck and off at three, a mark with no export or an export of the wrong type noted once and left out; a folder of `theme.wasm` alone listed, one with both running its Luau, and the built-in Aurora's copy missing its module or with a broken one saying so once; copies older GMNBs wrote of Aurora (0.3's, and the Luau one with its light and grain between) updated to the module alone with nothing left behind, changed ones never written over and still Luau, a deleted one restored as the module, and Luau Aurora's files dropped beside the module running Luau with the module's background; and the built-in Aurora's table, options, layers' flags, sounds and recipes Luau Aurora's but for its hooks, its options taking any saved settings as Luau Aurora's do, under Aurora's id too, and its background drawn alone as M1's hybrid draws it; and its `style` Luau Aurora's value for value (every number bit for bit) for every palette (System with and without a desktop's accent, Freestyle with saved, default and nonsense colours, a palette gone), light and dark, at every step of the opacity slider, motion on and off and any desktop font, the app's resolved style and its CSS the same, its palettes remembered as Luau's are (two accents of one hex), and its port of Luau's `table.sort` ordering ties as Luau's own; and its `sound` Luau Aurora's value for value over 6,000 events of every kind (keys numbered or not, buttons, actions, results of every cause, errors, modes, shows, option changes of every palette and of other options), palettes and the dark changing as they go, the app's decision of each the same, and `=` again and again on every palette; and the imports the keypad, the display and the tiles draw with (a clip, a blur, saves and transforms, a circle, a path stroked, a glyph) recording the op Luau's `draw:*` call records, given the same numbers, and refusing what it refuses, saying the same; and the built-in Aurora's keypad Luau Aurora's, op for op, and its `place` cell for cell: every page's pads (the calculator's modes, the converter's, the date page's, the graph's), every kind of key in every state, presses and shows at every age, the pointer on a key, its edge, between keys, far off or gone, motion on and off, all seven palettes, light or dark; and a key Luau can't clamp failing both; and its display Luau Aurora's, op for op: readouts of every role at either end, of any length and size, in error or not, each kind of change at every age it plays and past it, with the old value and without, in all seven palettes, light or dark; and a glow past the blur cap failing both; and its palettes' tiles Luau Aurora's, op for op and the light's pixels byte for byte, every choice light and dark and drawn twice, sharing the palettes the style remembers (two accents of one hex: a tile's first, then the style's) and the background's light, drawn between its frames on a quiet clock and a busy one; and, drawn from random contexts in place of the usual ones, the same as Luau Aurora's: 1,500 styles (any accent, any custom colour, any opacity), 560 background frames (windows from 1 to 4,500 pixels a side, times to a million seconds, any events; 44 million pixels of light byte for byte), 600 keypads of any shape and 500 readouts of any length, and a style with the longest font family a string may be. And every call a Luau theme can make, made from a theme that is its module alone (`docs/theming-wasm.md`): each import beside Luau's same call drawing the same ops, notes, pictures, pixels and sounds, and refusing what it refuses in the same words; pointers and lengths past the memory, text that isn't UTF-8, codes naming nothing, numbers that aren't finite, values the encoding can't hold, files outside the folder or not pictures, forged handles, handles of another kind or from an earlier start, and counts past their caps all refused; a restart forgetting the instance's SVG paths and keeping the theme's pictures; and the template theme and the SDK's tour held to their Luau twins. Compiled modules kept on disk (Settings' *Keep compiled themes on disk*): one kept read back as the same module, the built-in themes drawn from disk-read modules op for op and pixel for pixel as compiled; nineteen kinds of bad file (cut short, a byte flipped, a wrong checksum, another engine's, an older format, one wasmtime refuses, open to others, unreadable, a symlink, a FIFO, an empty folder…) each a miss and replaced; a folder removed while a module compiles made again for its write; a folder that is a symlink or open to others, or read-only, never written; threads and processes writing one module at once leaving one whole file; the folder under its cap, the longest unused going first; turned off, no file-system call at all (a seccomp filter on the compile thread), GMNB's files removed and a user's own left; and, since the first 0.4 review round, SVG path data a frame uses held to 4 MiB with every use counted (a path of 16,384 uses of a 1 MiB text took one call 36 s from a module, and from Luau copied the text for each use until the allocator aborted: both refused at the fifth use now), a theme's own module's text imports held to 4 KiB before a byte is copied, a theme that is its module alone starting the whole module afresh after a trap or a timeout in each of its ten hooks, and after a call that came back past its time, and a draw hook's infinite `again` a failure as Luau's is; a module that would ask the compiler for gigabytes or hours (a block type of 1,000 values over 70,000 nested blocks, loops nested over thousands of locals) refused before it is compiled, in a process of its own under a 1 GiB data limit, and shapes just inside each cap compiled; module pictures' accounting audited over random courses of takes, draws and lets-go across 40 layers, a version of a pixel never made in the memory of a megabyte one, and a fifth picture taken or readied from a module answered as Luau's is; Swirls' paint stopped before any of its calls for any of its layers (flowing, still with a new ramp, readouts sharing its slots, tiles), and the built-in Aurora's whole module stopped by its deadline, each drawing afterwards what one never stopped draws; and, in round 0's review of the API, the examples of `docs/theming.md` and `docs/theming-media.md` run as written (each taken from the document itself: a theme in twenty lines, Night, the keypad's `place`, the options, Lagoon, the pixel picture, the sounds, a field through Swirls' own paint and a grain through Aurora's, and a theme with a module of its own written from "Modules" alone), the tables a hook is handed (the frame, `ctx`, an event, a key, a readout's value, a preview's, the pictures' and a module's) held to `types/gmnb.d.luau`, the three removed calls reached every way a theme can (stored, through `pcall`, `xpcall` and a coroutine, looked up by a string; from `style`, `visible`, an action, a preview, `sound`, `place` and a layer's draw), and the room a `gmnb.pixels` picture changed every frame needs beside the version the frame before still holds |
| gmnb-media (53) | Each decoder with good and hostile files (cut short, the wrong first bytes, an animated PNG whose default image is smaller than its canvas, a header claiming 60 000×60 000, a GIF of more frames than allowed, a WebP whose bitstream claims another size than its header, a lossless WebP of one pixel declaring 65 536 groups of Huffman codes, a GIF whose frames are larger than its canvas, a decoder that panics); every frame of a GIF, an animated PNG and an animated WebP against pictures written out by hand, every disposal and blend; timing, loops and the next frame under a clock the test holds; the player's thread (not started for a first frame, a quarter core kept, also on the way to a frame far ahead, ending with its player mid-way, 0 wake-ups at rest, one that fails or panics); what playing and decoding hold, under a counting allocator |
| gmnb-reference (11 + 1 ignored) | The field pass byte for byte against its steps written out plainly, and a stored hash; the grain's noise the recipe the contract gave (two pinned hashes): what `modules/field` and `modules/grain` are held to |
| gmnb-sound (91 + 1 ignored) | The synthesiser against its own recipes (rendering twice gives the same samples, the ten example sounds and their digests, every layer and effect at and past its caps, any numbers at all, no sound over four seconds); WAV and Ogg Vorbis files read as recorded, and refused when they are too long, too big, of too many channels or rates outside 8 to 96 kHz, cut short or damaged, or Vorbis headers that ask for more memory than a sound needs, and Vorbis files with bytes changed (checksums made right) decoded without an abort or a stall; the mixer's twelve voices, a full queue dropped and never played late; the engine against a stand-in sound server: nothing exists until a theme with sounds is loaded or while sound is off, the stream corked at rest and the thread idle, a server that is slow, goes away and comes back, hangs up, never answers or greets a byte at a time, the thread joined when the engine goes; switching sound off, the theme or the volume heard at once while the sound thread renders |
| gmnb (84, and 74 on the test display), gmnb-launcher (5), dgmnb (68) | GDK key translation, a field's undo keys, the 0.2 settings brought forward (old keys kept, each theme entry loading by itself, the sound settings too), the theme hooks of the environment, theming installing no timers, licence text that parses as markup, the theme engine (linked, a hook called); a theme's font named like the base look's never setting its text; Settings asking a theme in passes of one budget (a slow theme never holding the window, one pass for one change, nothing asked once it has closed, an option action's changes costing one style pass, a closed Settings' rows let go of at the next opening), the Background opacity followed once a frame, and Settings fitting a new window; the focus ring's edge round a key, read in the pixels; a background layer faded with the window unless it thins itself, read in the pixels; a theme with WebAssembly modules ready at start (the window waits), one chosen in Settings switching in once its modules have compiled with no hook run before, Settings' list compiling nothing, and a module rebuilt while Settings is open reloading its theme (also one deleted and put back, one in a folder made again, and a `theme.wasm` mended after a broken or half-copied one), an option used while the next theme's modules compile saved for the theme showing it, and a theme's `theme.wasm` deleted told once; theme sounds from event to play (each event its designed sound, a typed key as a clicked one, the running total silent, an assistive press and what follows it silent, the theme's `sound` first), no thread and no connection to a (stand-in) sound server in the base look, with the switch off or the desktop's event sounds off, nothing waking at rest, and a press timed to its play and to the server, in `cargo test` and in the running app; Alt+digit under the open sidebar closing it; the least window, 300×400, kept on every page in the base look and in each built-in theme; the 4 GiB memory ceiling in force in a started GMNB and not passed to the app for folders, and its backstop saving the session and switching the theme off; the frame-rate floor on injected frame times (exactly 10 frames a second over 10 s not firing and just under firing, one frame past half a second forgiven and a second within 10 s firing, a 30 s hang caught by the rate, the first frames, a resize, a dialog, a suspend and the base look never counted, checked against a reference that keeps every frame over 3,000 made-up runs), a slow theme switched off, unselected and marked, *Use anyway* keeping it on, the mark gone when its files change or it runs fast, and no screenshot taken after a switch-off, a theme with no background or overlay layer (its style alone, a readout alone, or its only layer switched off) held to the floor too and left alone at rest, the mark just made always kept among the 32, and a rate under the line never shown as 10.0; Settings' *Reload theme* as wide as 0.3's; a module's picture, its colours over its opacity, drawn alike by cairo and GL, nearest, smooth and tiled; states of the base look the pairs against DGMNB don't reach, as DGMNB's (a long History result and a long radix value shrunk to their rows, the narrow Graphing switch as two header buttons, Analyze off for an equation with an error); a theme's name, errors and option groups shown as text, never markup; Settings drawing each preview tile once, and its sound switch and volume slider there; the built-in themes installed once and restored from Settings, Aurora's copy missing its module told once, themes dragged in or deleted shown while Settings is open (the chosen one deleted: the base look, told), nothing watching the themes folder once Settings is closed, and *Open themes folder* opening it in the app `mimeapps.list` names (not through the portal GTK would have used), or saying where it is; a theme whose style fails shown in the base look, and one that fails at start told; every bundled typeface and built-in credit in About and in every package; the launcher's CPU check on injected CPU flags (Haswell passes; Nehalem, Sandy Bridge and a Gemini Lake Celeron don't; each x86-64-v3 feature alone stops it), where it finds GMNB, and a notification that hangs given up on; DGMNB licence wrapping, text shaping and font coverage, SVG icons, text editing, accessibility tree soundness, hole markers, keyboard tracing up steep lines, scrolled-out controls, keyboard-scrollable panels, the display's spoken value, touch pinch, clipboard teardown and pipe deadlines |

The oracles live in `tools/oracle/` and need the upstream repository checked
out at `reference/calculator` to regenerate the golden files.

CI also runs checks that need more than `cargo test --workspace`:

- **Certificate replay** (`cargo test -p graphing --features mpfr-oracle
  --test certify_replay`): the certified analysis of each of the certify
  corpus's 204 functions, and of three with a monotone piece or extremum
  at an end of the domain, goes through JSON to a separate checker
  (`crates/graphing/tests/replay`) with its own MPFR interval arithmetic,
  sharing only graphing's parser and expression tree with the certifier. A
  claim is *strong* when it re-proves it on the function's own tree, *weak*
  when it can only prove it on a tree the certifier supplied (the
  simplifier's form, the derivatives) or check it at sample points, so it
  rests on the simplifier: today 75,437 strong, 172 weak. A claim refuted
  or left open, or a row that doesn't follow from its claims, fails it.
  Each row is derived, not matched: an exact limit is equal to the
  derived one, never just inside the same enclosure; a gap about a point
  where f is undefined, or holding a pole a claim places, is shown to hold
  nothing else excluded; one listed item stands for one zero, turn, pole
  or monotone piece, a turn of its own kind, and each member of a listed
  family for one of its own among every place the claims prove, not the
  window's alone (two families of one orbit list each member twice, so a
  family too wide to tell from another is refused, as is one whose
  members can't be counted); a point listed alone repeats by no family's
  period; a listed place is a number between two doubles, never ±∞, and
  a family's period one above 0; a gap cleared of zeros because f ≡ 0
  throughout it is a stretch of them, not a gap with none, and one where
  f′ ≡ 0 carries no sign of f′ across; a family's member only lies at a
  piece's end when shown there; a row complete over a window answers for
  its ends, a zero of f′ or f″ on one needing its sign past it and a gap's
  end on one a claim deciding it; a gap holds no turn or inflection only
  where f′ (f″) is shown to exist throughout it, so no cusp passes for a
  stretch of one sign; a fact at a double is no fact about the reals
  beside it (f′ = 0 at the next double is no flat stretch, a zero's sign
  is not carried across it into a gap, a monotone piece has length).
  The checker has no Γ of its own, so it doesn't model `n!`, `n!!`, `nCr`
  or `nPr`: a function that uses one anywhere, a constant like `5!`
  included, comes out *unsupported* (not checked, rather than wrong), and
  neither the replayed corpus nor the pool contains one. Those functions'
  rows rest on the certifier alone; the handful the review rounds turned up
  are checked against a hand-written truth table instead.
- **Certificate mutation** (`--test certify_mutants`, same feature): plants
  find a hole in the checker one at a time; this goes through them by
  construction. For each genuine certificate and each row it applies every
  operator that changes what the row says (an item removed, moved or
  changed, a piece cut or joined, a status or scope changed, claims
  withheld, a kink's sides changed, a row borrowed from another function or
  made up with no claims; an exact limit written as another number within
  10⁻⁶³ of it, two zeros or poles listed as one, a pole, zero or excluded
  family dropped with every claim about it and a gap in their place, pieces
  joined over the place between them, a value f takes split out of the
  range as a hole's, an extremum at an end of the domain read from past
  the turn beside it, a complete list made complete over a window from
  one of its places with that place left out; the claims about a zero,
  turn, inflection or kink swapped for others as true that leave it
  undecided, a gap from it on a window's end, two gaps meeting at it or a
  gap over a cusp, and the place left out; review 26's edits by hand: an
  item listed twice, a place at ±∞ or a zero pinned there, a place
  stretched over the next of either kind, and, over two periods of a row
  over one (its claims again a period on), a family's anchor listed
  alone, a family listed again a period on (as it is, every [0, P], from
  −∞, or over a window no member enters) or stretched over another
  kind's member and its repeat), and the replay must refuse each result,
  with the rest of the certificate there, withheld, or with every genuine
  claim given to the row. CI runs a fixed few (17 functions, three of them
  in degrees: 4,738 mutants, none accepted). The long runs (204 corpus
  functions, 46,802 mutants; 607 pool functions, 168,940) accept 17 and
  11: each a true statement the replay proved (a row borrowed from another
  function that happens to hold, an enclosure narrowed onto the number it
  holds), reviewed by hand in a table with the reason it is true. (A
  twelfth, an inflection moved onto the other one and listed twice, is
  refused since this round: two items for one place say there are two.) A
  long run fails on an accepted mutant not in the table and on a table
  entry it did not accept, so the table can't rot; an end of a Points-only
  partial monotone piece moved strictly inward is content-preserving by
  construction (a sub-piece of a monotone piece), as is a piece of the
  domain or the range listed twice (a set, the union of its pieces), and
  counted apart, not tabled. On 201 corpus functions the checker before
  review 19's fixes accepted 4,410 of 39,611. Of the operators added in
  round 20 the checker before its audit accepted 1 of the fixed few's 44,
  17 of the corpus's 574 and 195 of the pool's 2,427 (two zeros listed as
  one, a value f takes left out of the range; the certificates before
  this round's certifier changes) and 10 of the pool's 18 extrema at an
  end of the domain read from past a turn, and the one before review 20
  another 20 of the pool's exact limits written within 10⁻⁶³ of
  themselves. Of review 21's window from a place with the place left
  out, the checker before its audit accepted 2 of the fixed few's 36, 34
  of the corpus's 308 and 330 of the pool's 2,050 (x²'s "no extrema for
  0 ≤ x ≤ 4": a turn or an inflection on the window's end). Of review
  22's true claims in a place's stead, each premise proven by the replay's
  own claim check, the checker before its audit accepted 10 of the fixed
  few's 61, 44 of the corpus's 420 and 486 of the pool's 3,295 (a turn or
  an inflection on a window's end behind a gap from it; a cusp in a gap).
  Of review 26's edits by hand, the checker before review 26 (`9be43a7`)
  accepted 90 of the fixed few's 313, 569 of the corpus's 3,728 and 1,900
  of the pool's 12,282: the six findings' shapes (55, 239 and 773; a pole
  listed twice, a zero pinned at ∞, two families of one orbit, a point
  alone borrowing another family's period, a turn of the wrong kind) and a
  monotone piece listed twice (35, 330 and 1,127), which the reviewer's
  fix left open; it is refused now.
- **Claim fuzzer** (`--test replay_fuzz`, same feature): the mutation
  tester only meets the shapes the certifier writes, and three review
  rounds running a set of true claims built by hand made the replay
  accept a false row. This makes up its own: polynomials whose zeros,
  turns and inflections are planted at doubles, at adjacent doubles (1 and
  1 + 2⁻⁵²), at points between doubles and as multiple roots, some with a
  closed domain end or a hole; small sets of true claims from the
  replay's vocabulary about the doubles at and beside each feature (a
  point alone, a one-ulp gap and a point beside it, a box ending on it or
  a double off it, overlapping crossings), kept where the replay's own
  claim check proves them; and rows true and changed (an item dropped,
  moved a double, listed twice, a piece cut or joined, a range end moved
  or opened). Every row the replay accepts is held to the exact truth,
  worked in GMP rationals (Sturm sequences, square-free parts, signs at
  algebraic points), and so is every premise and every genuine
  certificate of the functions it makes. CI runs a fixed seed (24
  functions, about 2,000 cases); on 96 functions of it (7,994 cases) the
  checker before review 22 accepts 74 false rows, `a711963`'s 17 (R23-M-01
  and R23-M-02 among them), this round's proposal 9, and this checker
  none. The rows it found since (two crossing boxes about one zero taken
  for two, an item listed twice or for a turn of the other kind, a cleared
  gap given the sign of a stretch past a zero, a monotone piece of no
  length) have regressions; a long run of 600 functions on a fresh seed
  (50,090 cases) then found none. Holding the genuine certificates to the
  truth, it also found the certifier leaving out a turn or inflection at
  a double beside a hole (`1/6*(x-1/2)^3+2^(-56)*(x-1/2)^2+1/3+0/(x-(1/2))`
  certified "no extrema", its maximum at the double below 1/2, the panel
  saying "no maxima"): four such functions in two long runs, each refused
  by the strict replay (the turn's side across the hole not decided) and
  so let through by the run. A zero of f′ or f″ at the end of a box's
  claims was taken for the box's bound; past it lay the gap to the hole,
  where a `GapClear` says f′ has no zero, not which sign it has. Now such
  a zero is the bound only at a closed end of the domain at that very
  double; anywhere else it is no item and the row is not complete (the
  panel's minima and maxima unknown). And now any genuine row the truth
  refutes fails the run, whatever the replay says; the replay's refusals
  of true genuine rows are counted (on seeds 20261025 and 20261026, 253 of
  2,143 rows and 184 of 1,663 before the fix; 253 of 2,142 and 184 of
  1,660 after, the false rows unknown now). The audit that followed, of
  every place the certifier or the panel reads a sign, a zero's side or a
  value across a gap or from one double to the reals beside it
  (`tests/across_a_gap.rs` holds the panel's rows to the true answer),
  found a domain's later side conditions carried back from a piece's
  first double to the cut an earlier one made: 1/(x − 1) +
  ln(2⁶⁰·(x − 1) − ½) was certified defined on (1, ∞), from 1 + 2⁻⁶¹ in
  truth, and 1/(x − 1) + 1/(x − 1 − 2⁻⁵²) lost the reals between its
  poles, and with them its one inflection point ("none"). Each such
  sliver is now decided, or the domain is unknown. A long run of 600
  functions on a fresh seed (7331, 50,190 cases) then found no false row,
  genuine (1,730 rows; 238 true ones refused by the replay) or made up.
  It now also makes functions with corners and periodic ones, and has an
  exhaustive mode. Corners: |P|, P + a·|x − q| (one or two such terms),
  |x − q|·P, and the max or min of P and P − R or of a quadratic and
  lines, their corners at doubles, adjacent doubles and between them, at
  or beside a turn, a hole or a closed end; the truth worked piece by
  piece (a turn may be at a corner, an inflection only where f′ is
  continuous, and no complete row of inflections stands across a corner
  where f″ changes sign), with the claims the certifier writes about a
  corner (`Kink`, `KinkAt`, `KinkSides`, a flat side among them).
  Periodic: A·T(a·x + b) + C for T sin, cos, tan and cot, mostly in
  degrees, where every zero, turn, inflection and pole is at a rational
  and the truth stays exact, at times in radians, each comparison with a
  double decided by MPFR at a rising precision; rows over one period with
  families, over windows across poles and over points, the period row,
  the pole families' domain. The exhaustive mode takes fixed functions
  (the reviewers' rows, the turn beside a hole, corners of each kind,
  sin, tan) and, about each place a row's features sit at, every set of
  up to two (CI: 6 functions, 1,201,723 combinations, about 35 s) or
  three (all 20, 54,221,736 combinations about 126 places, 44 minutes at
  two threads) claims from a pool of proven true ones, crossed with
  every changed row; none accepted a false row. Coverage of
  `tests/replay` under the fuzzer's CI runs rose from 40.6% to 54.2% of
  lines (37.6% to 51.2% of regions), of `src/certify` from 50.8% to 68.5%
  (46.8% to 65.2%); with the replay suites, to 89.8% and 87.7% of lines.
  The generators were aimed at what the measure showed unreached (a
  kink's flat side, a row over one period without its fact or over half
  of one, the domain undecided, the period row, a piece listed constant
  or ending at two turns). It
  found two holes in the replay, each fixed with a regression in
  `tests/certify_replay.rs`: an item listed alone at a member of a family
  the row lists too passed for a number of its own (−3·tan(3x + 45)° with
  −75 alone beside every 60° from −15), and a monotone piece ending at a
  double inside a hole's enclosure, past the hole, lay "in" the domain
  piece before it (x + 0/(x + 2/7) "increasing" up to the double above
  its hole). No genuine row was false. A long run of 600 functions on
  seed 9103 (50,630 cases: half polynomials, three in ten with corners,
  one in five periodic) then found no false row, genuine (2,450 rows; 168
  true ones refused by the replay) or made up. Review 24 then found the
  truth itself calling four false things true, each with rows or claims
  built by hand: two items at one zero of f ≡ 0, crossing claims without
  monotonicity, a periodic list's count of turns overflowing, a family of
  f ≡ 0 read as one point. The audit that followed checked the truth
  whole, every claim kind against what the claim promises and every list
  and row branch against what the row says, and found it also calling true
  a complete monotonicity row whose pieces met at one enclosure holding
  two turns, the piece between left out (three of the periodic short run's
  rows the replay refused, counted as true, were such); a `TailChain` with
  a false chain; a periodic `GapClear` over an infinite box; items, ends
  and periods of a NaN enclosure, a low end "PosInf", directions and kinds
  of no known word, a range over a window; a plateau's pieces, range and
  zeros. Each is fixed with a regression that fails on the truth before;
  what it doesn't model is Unknown, which fails a run. A sampled refuter
  now checks the truth in turn: every claim and row it calls true is tried
  against f's own tree, evaluated by the replay's MPFR series on a grid
  over the box or the scope and at the doubles about each feature, and
  refuted only where an enclosure shows it false (a strict sign or
  monotone order broken, a listed zero that isn't, a change of sign
  between samples that no listed item meets, a value outside the range,
  f(x + P) ≠ f(x)); a refutation fails the run. Of what the truth before
  review 24 called true it refutes R24-L-02's crossing claims, the two
  items at one double, the sparse families and the family through −1, and
  it adds a few seconds to the fuzzer's CI run. A long run of 600
  functions on seed 5501 (50,160 cases, the refuter trying 896,383 claims
  and rows the truth called true at 1,648,097 doubles) then found no false
  row or premise, genuine (2,436 rows; 145 true ones refused by the
  replay) or made up, no row the truth couldn't judge, and the refuter
  nothing; the full exhaustive run on the audited truth (54,221,736
  combinations about 126 places, as before) none. Review 25 found the
  truth counting a periodic f's cycles in doubles, taking a family's
  period for the first multiple in its enclosure and misreading an end
  enclosed from −∞; the sweep after it found the same rounding in the
  domain's poles, in a period's repeats of the monotone pieces and in
  the order of a range's pieces, and a scope from −∞ sent to an exact
  conversion. Every count of periods is exact now (rational floors in
  degrees, MPFR's directed bounds in radians), the refuter's too, each
  fix with a regression. A long run on seed 7703 then found a hole in the
  replay: two families of one orbit, 1/2·tan(3x)° + ½'s inflections every
  60° from 60 and every 60° from 120, passed complete over a window, every
  premise strong; now each member of a listed family needs a proven place
  of its own. A long run on seed 9907 found another: y = 0's x-intercepts
  "none" over the window [5/7, 5/7], its one double inside a gap cleared
  because f ≡ 0 throughout it, every premise strong; a gap so cleared is
  now a stretch of zeros, not a gap with none. A periodic f's monotone
  piece past the span the truth works its stretches over is Unknown now,
  not false.
- **Random cross-checking** (`--test crossfuzz`, same feature): the checks
  above take ordinary functions, shifted and scaled. This one generates
  expressions aimed at the families the review rounds kept finding bugs in
  (how a typed number is read, definedness lost in a shortcut, counting
  functions and roots at extremes, numbers a hair apart, two spellings of
  one function, a step of an exact value a hair off its jump, a kink or a
  valley centred where no double is, an exact value just past a pole or
  the end of a domain), each under a random number-precision setting, with and
  without sliders, and compares every pair of the engine's views of the
  function that should agree: the compiled evaluator, the typed reference
  evaluator, the interval form and its decorations, the checker's own MPFR
  evaluation of f, f′ and f″ at 1280 bits, the certified panel against
  dense sampling (what the samples suggest is a finding only where an
  enclosure or MPFR proves it, and counted otherwise), the certificate
  through the strict replay, the text at N
  digits against the same text rounded by hand, and the plot against the
  enclosure. CI runs a short fixed run; the long run (`-- --ignored
  long_run`, release) is a function of its seed and range alone. It has
  not stopped finding things: of the fresh seeds of 4,000 cases run since
  it was written, about one in two turned up a kind of disagreement not
  seen before, most of them its own checks judging by a value the doubles
  don't resolve (made sound since), some of them engine faults. Each
  engine fault it found is a test in `crossfuzz_found`. What it can't
  show: a claim the checker can neither prove nor refute (about one case
  in thirty has one) is set aside, not failed, so a false claim the checker
  can't decide would pass; what the samples suggest but
  no proof bears out (a turn as flat as x⁴'s, a pole without MPFR, a
  shorter period, an oblique line not approached, a parity, period, range,
  monotonicity or y-intercept read off computed values that no enclosure
  or MPFR value separates) is counted, not found;
  and causes found but not fixed are listed in its
  known-open table and counted in every run. Those in the engine are all in
  the compiled evaluator, the one that draws (the panel and tracing read
  enclosures, which are right in each): a power with a written ratio
  past 2⁵³ as its exponent is undefined where its value is 0; and a root
  of a non-whole degree can be tens of ulps off next to zero. Known but not
  in the table: a count past even the extended range (beyond e^(2⁴⁷)) keeps
  only its side, so `ln(nCr(x^2,x))` at 10¹⁰⁰ (about 2.3·10¹⁰²) and
  `nCr(x^2,x)/nCr(x^2,x)` there are gaps. So does any value from 2⁵³
  binades on (e^(10³⁰⁰)): two on one side of the doubles are never put in
  order, nor their logarithms taken, so `e^(10^300)/e^(10^299)` is a gap
  too, though it is plainly past the doubles (review 20: such orders,
  taken from rounded exponents, drew false curves); and so is
  `e^6243314768165359/e^6243314768165358`, whose first exponent rounds to
  2⁵³ itself. Such a value keeps an exponent only where it describes the
  value (`Wide::far` states the rule): the min or max of two of one sign
  and side keeps the selected one's, while one past even the extended
  range is known only to be past 2⁴⁷ binades, so a min, max or
  same-signed sum with one is that far and no more:
  `min(e^(10^20),(5*10^12)!)^(1/100)` and
  `(e^(-10^300)+e/(5*10^12)!)^(10^-284)` are gaps (review 21: the first
  operand's exponent, or the lost one's, drew false curves). A kept
  exponent is within 2⁻⁴⁰ of the true one, relatively (under 2⁻⁵¹ in the
  property test below); a power's comes from its base's logarithm in
  double-double, so a base a hair from 1 loses nothing to cancellation
  (review 22: `((cos(0)-2^-44)^(10^300))^(1.0982801747529*10^-271)`,
  about e^(−6.243·10¹⁵), was drawn below e^(−6.2432·10¹⁵) and is a gap
  now; `(cos(0)-2^-52)^(2^70)`, about e^(−262144), is that value now,
  where it was a gap). The table's other
  entries are a documented limit (a circular function of a typed whole number of
  16 or more digits is taken at the number's double) and the tester's own
  reference evaluator on subnormal operands, where the compiled value is
  the closer one.
- **MPFR oracles** (same feature): `interval_oracle` checks every interval
  operation's enclosure against MPFR at 256 bits on adversarial boxes, and
  the value a count (n!, n!!, nCr, nPr) past the doubles or below them
  has inside a larger expression, within an ulp or two (not its double's
  0 or ∞: `nPr(x,62)/x^62` near −5.6·10¹⁴ is about 1), and the side of
  one far past even the extended range, with arguments up to 10³⁰⁸ (C(10²⁰⁰,
  10¹⁰⁰), about e^(2.3·10¹⁰²), was below it);
  `simplify_rules` checks every simplifier rule on both sides wherever its
  left side is defined. `far_invariant` makes `Wide::far`'s rule a tested
  property: it generates short programs past 2⁵³ binades (powers of bases
  a hair either side of 1, exactly 1 ± 2⁻ᵏ and m·2ᵉ, some at run time
  through x, to huge exponents written every way the compiler tells
  apart; e^c; n!, nCr and nPr; and chains of these through small powers
  aimed at the 2⁵³-binade edge, roots, products, quotients, sums,
  differences, min, max and comparisons with a value near their own),
  compiles and evaluates every subtree on its own, and checks each
  against MPFR holding log₂|v| at 1024 bits, taking an operand within
  reach as exactly what the evaluator holds (a literal is the double it
  reads): a far value's sign, side and exponent, within 2⁻⁴⁰ and within
  the bound its depth allows (an infinite one past 2⁴⁷ binades, less 2³⁰
  a product), and any other value within 2⁻⁴⁰. CI runs 3,000 cases;
  `-- --ignored long_run` takes `FAR_SEED`, `FAR_CASES` and
  `FAR_THREADS` and prints the largest error on each path. On the code
  review 22 read, 537 of CI's 3,000 cases fail, on powers like the one
  above; it also found a cube root next to 2⁵³ binades below 1 with half
  a binade in its exponent
  (`cbrt(exp(-6243314768165358))/exp(-2081104922721786)/1024` was 2/1024),
  fixed.
- **`bits`** (`cargo run --release -p graphing --example bits`): every
  built-in function's results, bit for bit, from a plain x86-64 build (which
  runs both CORE-MATH builds), an x86-64-v3 build and the plain build on an
  emulated Nehalem; any difference fails.
- **`identities`** (`--example identities`): two spellings of one function
  at extreme arguments (subnormals to 10³⁰⁰, both sides of ±1, the edge of
  eˣ) must read the same in the panel's formatting.
- The launcher on an emulated Nehalem must refuse with its message, and the
  D-Bus and Wayland tests must run rather than skip.

## Deliberate differences from the original

- **A pasted text with several lines puts its first non-blank line in a
  field.** Upstream's equation box is single-line (`AcceptsReturn="false"`,
  `EquationInputArea.xaml:664`) and pastes with `Selection.Paste(0)`
  (`EquationTextBox.cs:509`); what the rich edit control does with a second
  line is not in the repository's source, so both twins take the first line
  that isn't blank, tabs as spaces, by one function
  (`appcore::input::single_line`) for field insertion, paste, the page's
  paste action and an assistive technology's text. GMNB also applies it
  to middle-click paste and text drops; DGMNB currently implements neither
  primary-selection paste nor text-drop reception.

- **Currency rates come from a public source.** Windows Calculator gets its
  rates from Bing, and Microsoft doesn't license that data for other use, so
  its open repository can only show static mock rates (fictional planet
  currencies). Both twins fetch central-bank reference rates (158
  currencies) from the keyless [Frankfurter](https://frankfurter.dev) API,
  cache them, and fall back to a bundled snapshot when offline.
- **Graphing uses a new numeric engine.** The original graphing engine is
  proprietary (open-source builds contain only a mock). This engine was
  written against the design's interfaces and reproduces its features:
  explicit, implicit and inequality plots, variables with sliders,
  tracing, and key-graph-feature analysis. The analysis panel shows only
  what is proven: every row comes from a certified analysis (interval
  arithmetic with directed rounding and an exact simplifier) that either
  proves the answer complete, proves the items it lists but not that they
  are all (the row then says where it is complete, or that there may be
  more), or says it can't tell ("Unable to calculate …"; "… is unknown"
  for parity, periodicity and monotonicity) rather than "none". Numbers
  are exact (`√2`, `π/2 + kπ`, `−9/4`) only when exact arithmetic confirms
  them; otherwise they get as many significant digits as the proof fixes,
  from three to six (written m×10ⁿ from 10⁶), marked "≈" because they
  aren't exact; two different numbers of a row that would read alike get
  up to fifteen, to tell them apart, and a value the proof fixes to fewer
  than three digits leaves its row unknown. A number typed in an equation,
  and a slider's value, is a decimal (`0.1` is one tenth, not the double
  nearest it), rounded to **Settings → Number precision**: 14 significant
  digits by default, as the TI-84 Plus CE keeps them, from 5 to 20, or Off
  for the decimal exactly as typed. Arithmetic on those numbers alone is
  done exactly (or, if an exact value would outgrow 2¹⁴ bits, left unknown
  rather than rounded), so `10^17·(0.1 + 0.2 − 0.3) + x` is the line y =
  x, and the curve drawn, its trace and its analysis all read the same
  function. This is more conservative than Windows' symbolic engine:
  functions it can't prove (some poles and far features) get fewer
  answers. A monotone piece or an extremum is placed at an end of the
  domain only where the proof of the slope reaches that end:
  √(x − 1000)·ln(x − 1000) + x falls from 1000, but its slope is proven
  only from the double after 1000, so its falling piece reads
  (≈1000, ≈1000.08) with "there may be more", and an extremum at such an
  end isn't listed. A list complete only over a window ("Complete for
  a ≤ x ≤ b") speaks for its ends too: a turn or an inflection on one,
  which the slope past the window would decide, leaves the row unknown
  ((x/16)³/3 − x + 0·tan x turns on both ends of its window [−64, 64]).
  The window's ends are written within what was proven: the low end
  rounded up and the high end down at the digits shown ("≈", unless
  exact), never to nearest (an end whose shortest decimal is short is
  that decimal: x-min 0.1 reads "≈0.1"), which could name a wider window; and a
  family's period is written exact only from its own claim or f's
  proven period, never because another family's lies in its enclosure.
  Windows-parity of the analysis is not claimed; the
  conventions it follows where Windows' choice isn't known are in
  [docs/ti-conventions.md](docs/ti-conventions.md).
- **Explicit curves: joins are proven until a work budget runs out.**
  Within the budget, two plotted points of y = f(x) are joined only when
  interval arithmetic proves f defined and continuous between them and the
  line between them within about a pixel of the curve; elsewhere the
  sampler subdivides, and leaves a gap where it can't prove that down to a
  hundred-thousandth of a pixel: at poles (`tan x`, `1/x`), jumps (`floor
  x`) and domain edges (`√x`). Spikes and oscillations narrower than a
  pixel (`sin(1/x)` near 0) are drawn through their true extremes. A
  removable hole (`(x²−1)/(x−1)` at 1, `x/x` at 0) is drawn as an open
  circle, where Windows and the TI-84 show nothing. A hole at a point that
  isn't a double (`tan x·cos x` at π/2) can't be proven undefined at any
  double, so it isn't marked: its gap is far narrower than a pixel. A
  circle needs f proven undefined at a number in a gap far narrower than a
  pixel, proven defined on both sides, and its enclosures on the two sides
  closing in on one value as they near the gap. That is a check, not a
  proof that the two limits are equal: a jump smaller than the enclosures
  can resolve may still get a circle (a pole of `x!` never does). No
  sampled point is drawn or traced more than a quarter pixel outside f's
  enclosure at its x: where the evaluated value falls outside a wider
  enclosure, the curve breaks there. Not checked this way: dense-pole
  columns and what's drawn past the budget (both flagged as missing data),
  the points where a stroke is cut at the edge of the drawing area (on the
  chord between two checked points), and a hole's circle, which marks a
  point where f is undefined. A pixel column with more poles than a pixel
  shows (`tan 100x` at ±1000) is drawn as a stroke down the column, joined
  to neither side. Each curve has a fixed work budget, counted rather than
  timed (the same view draws the same on any machine), spent on the breaks
  first and the shapes second. Where it runs out (very long or wildly
  oscillating functions), the rest is drawn coarser: continuous parts are
  still joined only where proven, undecided ones only where sampling finds
  no jump, but chords there may stray from the curve by more than a pixel.
  The plot is then flagged as having missing data (the apps don't show
  that yet); so it is where the shape of a piece under a pixel wide can't
  be bounded, as in the pixel beside a removable hole (`x/x` next to its
  circle: the enclosure of x/x there doesn't know the two x are one),
  which is joined as proven continuous through point samples. The boundary
  of an explicit inequality (`y < tan x`) is drawn the same way, but
  implicit plots and inequality regions are unchanged in 0.2: still
  sampled in floating point (a certified plotter for them is planned for
  0.3).
- **Tracing shows only what is determined.** On y = f(x) the traced x is
  the decimal shown, and y comes from f's interval enclosure there, to the
  digits it fixes: the view's precision, as in Windows; up to three more
  for a value on a rounding boundary; fewer if the enclosure is wider, down to
  three significant digits. It is marked "≈" unless exact (read
  "approximately" by screen readers; exact also where f is a rational
  function of x whose value at the decimal is a double: `x/x − 1` at 0.26
  is 0), and reads
  "undefined" where f is proven undefined (at a hole's circle; a pole or
  domain edge is passed over) or "unknown" where the enclosure can't tell.
  On steep curves x is rounded finer, from f′, so tracing still moves
  pixel by pixel. Points traced on implicit curves and inequality
  boundaries are floating-point approximations, marked "≈".
- **Keep on top** switches to the design's compact overlay, but Wayland
  has no client-side "always on top": pin it with your compositor (e.g. a
  niri window rule for the app ID).
- **The graphing keypad can be used from the keyboard.** The original
  marks every key of its graphing keypad `IsTabStop="False"`: none of them
  can take the keyboard focus, by Tab, the arrows or otherwise, so that
  pad is for the pointer and touch only. Here its keys stay in the Tab
  order: Space presses the focused key, which types into the equation and
  gives it the focus back. A click still leaves the focus in the equation,
  and Enter on a key does nothing, both as in the original. Nothing
  depends on the pad: everything it inserts can be typed (`pi` for π).
- **Keys on a focused control: three small differences.** As in the
  original, whose controls read the key alone (`ButtonBase`'s `IsPress`,
  `ListViewBase::OnKeyDown`, `Slider`'s `KeyDown` in
  `SliderKeyProcess.h`), what else is held makes no difference to a
  focused control's own keys: Enter with Shift, Ctrl or Alt, and Space
  with Shift or Ctrl, activate a button, a toggle or a list item as the
  bare key does; Enter with any of them submits a text field (Space is
  typed into one, with Shift too, and does nothing there with Ctrl); a
  calculator key ignores Enter, and only the bare Enter is "="; a slider
  moves by the arrows, Home and End with Shift, Ctrl or Alt held as
  without (Ctrl+Right is one step; Ctrl+Home on a focused slider is its
  Home). What differs:
  **Alt+Space** is never a control's key. Windows opens the window's menu
  with it before the original has the key (`ListViewBase::OnKeyDown`
  skips it for that reason); here it is left to the window manager the
  same way, and does nothing where the window manager has no use for it.
  **Page Up and Page Down** also move a slider, whatever is held: a graph
  variable's by ten steps (GTK's binding for a scale, which DGMNB
  follows), Settings' number precision by five digits. The design's
  slider has no page keys.
  **GTK's own popups** in GMNB (a drop-down's list of units, the colour
  chooser) keep GTK's bindings: there only the bare Enter and Space
  activate.
- **Where the focus goes when its History or Memory item goes.** As in
  the original (`OnDeleteMenuItemClicked`, `OnHistoryEmptied`,
  `OnMemoryEmptied`), deleting an item leaves the focus on the item now
  in its place (or the last one), and emptying the memory puts it on M+,
  the Memory sheet closed first in a narrow window. Two differences: when
  the History is emptied the focus goes to the History tab in both
  layouts (the design's narrow layout puts it on the header's History
  button), and clearing a whole list with the focus in it is treated the
  same way (the original handles a deleted item only).
- **Ctrl+H in a wide window.** In a narrow window the key does what the
  design's does with its History flyout (`ToggleHistoryFlyout`): it
  opens the sheet on History, shows History over an open Memory sheet,
  closes the sheet that is showing History, and does nothing in
  Programmer, which has no History. In a wide window, where the lists
  are docked, it chooses the History list; the design's key does
  nothing there.
- **A slider keeps its settings while no equation uses it.** The
  original reads an equation only when it is submitted (Enter, or the
  focus leaving the box) and then forgets the variables no equation uses;
  both twins graph each text as it is typed, so typing `x+a*x+2` over
  `y=a*x+1` passes through `x`, and undo back through whatever the field
  held, with no `a` in it. A variable no equation uses keeps its value,
  range and step for the session (the 64 most recently used names), as
  the TI-84 Plus CE's A–Z keep theirs, and comes back with them when an
  equation uses it again: after typing, undo or redo, an assistive
  technology's replacement, or the equation removed and added again
  ([docs/ti-conventions.md](docs/ti-conventions.md)). Sliders are not
  saved with the session, in use or not.
- **Undo in a text field** (Ctrl+Z; Ctrl+Shift+Z or Ctrl+Y to redo). The
  design's equation box is a rich edit box with its own undo. Both
  twins keep one model of it (`appcore::history`) in every field typed
  into: the equations, the graph range fields, a variable's value, Date's
  offsets and the converter's unit search (GMNB instead of GtkText's own
  history, which an assistive technology's `SetTextContents` clears, and
  which takes the first character typed over a selection back apart from
  the rest). Each edit is taken back whole, and what it replaced is
  selected again: a run of typed characters, the first one typed over a
  selection included, is one edit; a keypad key, a paste, a drop or
  middle click (GMNB), a cut, a deletion, an input method's commit and an
  assistive technology's edit are each one of their own (its
  `SetTextContents`; in GMNB its `InsertText` and `DeleteText` too, which
  DGMNB's AccessKit doesn't offer). A text the app writes into a field
  itself (a variable's value when its slider moves, a range field
  following the graph, the unit search cleared as its list closes or
  opens) ends that field's history, as GTK's `set_text` does; the text a
  field has already, written again, changes nothing. GMNB's value and
  offset fields are spin buttons, which take a typed value on Enter or
  as the focus leaves them and then write it back in their own format
  (`0.3` as `0.300`): that is part of the user's edit, and one Ctrl+Z
  takes both back; a value from their arrows or Page keys, like one from
  the slider, is the app's text. DGMNB's fields take a value as it is
  typed. In both, undo in a value field gives the variable (or the
  offset) the value of the text it puts back, and Date's offsets take
  digits alone, refusing a whole insertion with anything else in it, as
  GTK's numeric spin buttons do (which also let a sign in at the start,
  and take a negative offset as 0). GMNB's fields' context menu has the
  design's Undo (its equation box's menu has one, enabled when there
  is something to undo), after GTK's own entries; GtkText's menu has no
  Undo, and DGMNB's fields have no context menu. GTK leaves that menu,
  its own entries too, out of the accessibility tree (Shift+F10 or the
  Menu key opens it).
- **What a screen reader is told** about the display and the parentheses
  follows the design's view model (`SetPrimaryDisplay`,
  `OnBinaryOperatorReceived`, `SetParenthesisCount`,
  `OnNoRightParenAdded`): the display each time the value shown changes
  and after a binary operator ("Display is 7 plus"), the open-parenthesis
  count each time it changes, and "There are no open parentheses to
  close." The display's own wording is simpler in two cases: while a
  decimal point has just been typed the original says "Display is 7
  point", and it spells out a hexadecimal, octal or binary value digit by
  digit (`CalculateNarratorDisplayValue`,
  `GetNarratorStringReadRawNumbers`); the twins read the value as shown.
  The design's other announcements aren't made: "Max digits reached",
  a memory slot changed or cleared, the history cleared, always on top,
  the Settings page opened, currency rates updating. (A copy shows a
  toast, "Copied to clipboard", in both twins.)
- Dates use the Gregorian calendar; strings are en-US.
- **A restored session continues where it left off.** The design's
  saved session shows the operand before a recalled value instead of the
  value, "0" instead of a result stored with MS, and reopens a finished
  calculation, so the next = evaluates it again rather than repeating its
  last step. The twins also save what the display, the expression line and
  the engine hold apart from the keys typed (a shown or History-selected
  value, what = repeats, how the number being typed stands, a paste error
  over a calculation, the operand % takes after =, the carry of a rotation
  through carry, whether the C key is CE, whether coming back to the
  calculator clears the expression line), so after a restart the keys
  carry on the same calculation. Its numbers come back as they were shown,
  though: a result, an operand of the expression and a memory slot return
  with the digits the display gave them (in Programmer mode a memory slot
  as the word size shows it), so a later answer that depends on the digits
  beyond those can change. After 9999999999999999 + 2 = (shown as
  1.e+16) and −, subtracting 9999999999999999 gives 2, or 1 after a
  restart; after 1 ÷ 3 = and −, subtracting 0.3333333333333333 gives
  about 3.3×10⁻¹⁷, or 0. On restore the session is saved again and
  compared with what was loaded; a state that doesn't come back the same,
  or that the saved keys can't rebuild, comes back as a new calculation
  from the value shown: the next digit replaces it, = repeats nothing, and
  memory, History and the modes are kept. That check compares what is
  saved; the randomized restore tests also compare the engine's own state.
  A saved session takes at most 3 MiB, so the settings file always loads:
  an ordinary History fits whole, but each item keeps every key of its
  calculation (40 pastes of a 100-term sum make one of 0.72 MB), so past
  that the oldest items go first, from whichever mode's History is larger;
  a calculation too long to replay (over 16,384 keys) is saved as its
  value. Memory, the modes, the equations and the other settings are never
  dropped for it, and a damaged or oversized part of the settings file
  resets only itself. Memory comes back slot for slot, all 100 of a full
  one and whatever each holds (to the digits shown, up to e±19999, beyond
  what keys can reach): a restore takes each slot as it was written and
  doesn't work its number out, so there is no arithmetic budget for a
  slot to fall outside, and a full memory doesn't slow startup. The
  number is worked out when the slot is first read (MR, a click on it) or
  the whole list is next written out (MS, M+, M−, a mode, radix or word
  size switch), and is the number the slot showed. Slots read together
  share the powers of ten they are scaled by, so with a hundred slots
  near e±9999 that first writing out takes at most half as long again as
  every later one (it took over three times as long). Only text that no
  display shows, as in a crafted file, is left out, slot by slot.
- The port fixes a handful of upstream bugs and undefined behaviour (e.g.
  deleting a history item removed the wrong entry; C left the engine in
  E-notation); each is commented at the fix. Two of them show in what the
  calculator displays. F-E keeps a number's digits below 1: upstream's
  scientific notation loses a digit for every decade below 1, so with F-E
  on 1 ÷ 3 ÷ 1e10 = reads 3.333333333333333333333e-11, 1 ÷ 3 ÷ 1e40 = reads
  0.e-41, and MS stores that text in the memory list; here both read 3.
  and 31 threes, as they do without F-E and as a TI-84 Plus CE's Sci mode
  keeps its mantissa. And a mode left while it shows an error comes back
  as its buttons show: upstream sends the mode change's commands to an
  engine that ignores them in an error, so Programmer, HEX, 1 ÷ 0 =,
  Scientific, Programmer shows DEC selected and takes A as a digit, and
  Scientific, F-E, 1 ÷ 0 =, Standard, Scientific shows F-E off and gives
  7.e+0 for 7 =; here the error is cleared before the mode changes.

## Notes

- **Flatpak on NixOS:** Flatpak can't translate NixOS's `/etc/localtime`
  and runs sandboxes in UTC. Both twins ask systemd-timedated for the real
  zone (read-only `org.freedesktop.timedate1` access), so "Updated …" times
  and Date's "today" are local.
- GMNB is a single-instance app; DGMNB isn't. Two DGMNB windows each keep
  their own history and settings, and the last one closed saves them.
- **Arrow keys in DGMNB.** GMNB and the original move the keyboard focus
  with the arrow keys within a key panel and within a History or Memory
  list. DGMNB doesn't yet: every control is reached with Tab and
  Shift+Tab. Arrow-key movement in DGMNB is planned for 0.3.
- DGMNB's clipboard is the Wayland one; copied graphs are offered as
  `image/png`. Pastes over 1 MiB are refused.
- NVIDIA's driver busy-waits on GPU fences by default, which costs ~20% of a
  core even for gentle animation; GMNB sets `__GL_YIELD=USLEEP` for its own
  process unless you've set it yourself. DGMNB doesn't touch the GPU.

## Licences

The code is MIT; see [LICENSE](LICENSE), which carries Microsoft's original
notice. Both embed *Inter* and subsets of *Noto Sans*
(`apps/dgmnb/assets/fonts/`); GMNB's Aurora theme brings the *Outfit*
typeface (`apps/gmnb/themes/aurora/fonts/`) and its Sprinkles theme
*Jersey 10* (`apps/gmnb/themes/sprinkles/fonts/`). All are under the SIL Open
Font License. Sprinkles' pictures are drawn by a script of its own
(`apps/gmnb/themes/sprinkles/make_assets.py`) and its sounds are recipes in
its `theme.luau`: MIT, like the code. GMNB's Swirls theme draws a field
inspired by and adapted from the ColorMix animation of
[ly](https://github.com/fairyglade/ly) (WTFPL; the theme's credits are in
`apps/gmnb/themes/swirls/credits/`), coloured by a WebAssembly module it
ships (`paint.wasm`), built from `modules/field` by `modules/build.sh`;
Aurora is a WebAssembly module of its own (`theme.wasm`, from
`modules/aurora`, which compiles in `modules/field`'s and
`modules/grain`'s code): MIT, like the code. Exchange-rate data comes from
Frankfurter (central bank reference rates).

Both also contain code by others:
[CORE-MATH](https://core-math.gitlabpages.inria.fr/)'s correctly rounded
functions (MIT; their authors are listed in
[`crates/crmath/vendor/COPYRIGHT`](crates/crmath/vendor/COPYRIGHT)), DGMNB's
Wayland clipboard code adapted from smithay-clipboard (MIT), and the Rust
crates they are built from (MIT, Apache 2.0, BSD, ISC and others).
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) has every one of those
notices; it is installed with each package, and both apps show it (GMNB:
About → Legal; DGMNB: Licences).
