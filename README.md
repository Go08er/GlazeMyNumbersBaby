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
  <img src="docs/screenshots/graphing.png" width="49%" alt="GMNB Graphing mode, in the Glaze theme">
</p>
<p align="center">
  <img src="docs/screenshots/programmer.png" width="24%" alt="GMNB Programmer in the default look, light">
  <img src="docs/screenshots/currency.png" width="24%" alt="GMNB Currency, in the Dapple theme">
  <img src="docs/screenshots/scientific.png" width="24%" alt="GMNB Scientific, in the Glaze theme, light">
  <img src="docs/screenshots/themes.png" width="24%" alt="GMNB's theme settings">
</p>

Out of the box GMNB looks exactly like DGMNB, and can be made see-through
(Settings → Window → Background opacity) with its text kept readable.
Every other look is a **theme**: a folder with a small
[Luau](https://luau.org) script, or a WebAssembly module, that restyles
the calculator and can draw on it, with pictures, animations and sounds
of its own. GMNB comes with three:

- **Aurora**: broad curtains of light that fill the whole window, behind
  glass keys, in seven palettes. It is the look GMNB was born with, seen
  from close by since 0.4.2.
- **Dapple**: a calculator in the shade of a tree. The leaves are never
  drawn, only their shadow: keys stir them, and a result shakes one loose.
  Four trees, plus System (your desktop's accent colour) and Custom
  (colours you pick).
- **Glaze**: your numbers in wet ceramic glaze, thick as syrup. It gathers
  along the lip, draws a thread and lets it go. Four glazes, plus System
  and Custom.

GMNB puts them in your themes folder the first time it starts. There they
are folders like any you add: delete the ones you don't want
(Settings → Theme → *Restore built-in themes* brings them back), and drag
in new ones (*Open themes folder* opens the folder). To write your own,
read the [theme guide](docs/theming.md).

GMNB came with **Sprinkles** and **Swirls** up to 0.4.1. If you have them,
they stay in your themes folder and keep working. A new installation
doesn't get them, and *Restore built-in themes* doesn't bring them back.

**Themes are trusted, like desktop plugins.** A theme runs in a sandbox:
no files outside its folder, no network, no processes. Within that, GMNB
doesn't limit what a theme draws or loads, how long its code runs or how
much memory it takes. GMNB is not responsible for what third-party themes
do: use themes from authors you trust.

A faulty theme can crash GMNB, or freeze it until you
[force it to quit](docs/theming.md#when-gmnb-ends-while-a-theme-is-on).
GMNB then keeps that theme off, and says so. If it is the theme you chose,
each start shows the base look until you choose it again or press
*Reload theme*. `gmnb --theme base` always starts in the base look.

### Creating a theme (without modifying GMNB)

A theme is a folder of its own in your themes folder, never a change to
GMNB's source: you don't patch or rebuild the calculator, and nothing
goes into `apps/gmnb/themes/` (that holds the themes GMNB ships).

| | Themes folder (the folder's name is the theme's id) |
|---|---|
| GMNB | `${XDG_DATA_HOME:-$HOME/.local/share}/gmnb/themes/<id>/` |
| Flatpak | `~/.var/app/io.github.Go08er.GlazeMyNumbersBaby/data/gmnb/themes/<id>/` |

Settings → Appearance → Theme → *Open themes folder* opens it. Then pick a
route:

- **Luau, `<id>/theme.luau`**: one text file, no build step, for most
  themes. Choose it in Settings; after each edit press *Reload theme*. Slow
  per-pixel work goes in a WebAssembly helper module the theme ships beside
  it. Start with the [quick start](docs/theming.md#quick-start-a-theme-of-your-own).
- **WebAssembly, `<id>/theme.wasm`**: the whole theme compiled, from Rust
  with GMNB's SDK (or any language that makes a WebAssembly module), for
  heavy effects. A crate of your own, anywhere, builds it: the
  [quick start](docs/theming-wasm.md#quick-start-a-rust-theme-of-your-own)
  gives its three files, and `modules/template` is a fuller start with an
  `install.sh`. While Settings is open with the theme chosen, GMNB loads
  each new build by itself.

A folder holds one of the two files, not both.

### Upgrading from 0.3: themes

0.4 removed `draw:field`, `gmnb.ramp` and `gmnb.noise`. Aurora and Swirls
as 0.3 installed them are updated, Swirls too though GMNB no longer comes
with it. Your copies and edits of them, and any
theme whose file calls one of the three as it loads, don't load: their
files are kept, Settings says "Doesn't load" and why, and the base look
shows. (A theme that calls one only in a hook loads; that hook fails, with
a note in Settings.) Authors make fields and grain in a WebAssembly module
the theme ships instead:
[Fields through a module](docs/theming-media.md#fields-through-a-module),
[Grain through a module](docs/theming-media.md#grain-through-a-module).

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

## Keyboard

In both apps the keyboard works as in Windows Calculator nearly
everywhere. What still differs is in [differences.md](docs/differences.md).

- **Moving about:** Tab goes from control to control, and the arrow keys
  move the focus about a keypad, a switch or a list.
- **Access keys:** tap Alt to see them, then type one to press its
  control. Alt, then H, opens the navigation, where each mode has its own.
- **Menus:** the Menu key or Shift+F10 opens the focused control's menu,
  as a right click does. The result, a converter value, a base in
  Programmer, a History or Memory item, an equation (its analysis, its
  line's style, its removal) and the graph (copying its image) have one.
- **A long result:** with the focus on it, Left and Right scroll a result
  that is too long for its place.
- **Graphing:** Ctrl with plus and minus zoom. Ctrl+0 fits the view to
  the equations, and it is fitted again as you edit them; in that view,
  Ctrl+0 leaves it where it is from then on. Enter in an equation goes to
  the next. While you trace, held arrows move the point, with
  Shift finely, and Escape ends it.
- **Date's calendar:** Home and End go to the first and last day of the
  month, Page Up and Page Down a month back or on. Ctrl+Up shows the
  year's months, then the decade's years; Ctrl+Down goes back.
- **Other layouts:** letter shortcuts also work on layouts without Latin
  letters, such as Russian, Greek or Hebrew.

## Memory

| App (760×700 at 1× scale, idle) | RSS | PSS | Idle CPU |
| --- | --- | --- | --- |
| GMNB, default (Vulkan) | 329 MiB | 252 MiB | 0.1–0.3% |
| GMNB, software renderer (`GSK_RENDERER=cairo`) | 70 MiB | 58 MiB | 0% |
| GMNB with a built-in theme, software renderer, once it settles | 80–92 MiB | 52–73 MiB | 0% |
| **DGMNB** | **11.7 MiB** | **8.6 MiB** | **0%** |
| DGMNB, Graphing with three equations | 13.7 MiB | 9.5 MiB | 0% |
| DGMNB at 2× scale (the window buffer quadruples) | 21.1 MiB | 12.8 MiB | 0% |
| *KCalc 26.08.1, for reference (Qt 6)* | *79 MiB* | *36 MiB* | |

Measured with [`tools/bench/mem.sh`](tools/bench) in a headless weston
session, on NixOS with an RTX 3070. The built-in themes' row was measured
on a virtual machine without a GPU, where GMNB's own look takes 64 MiB
RSS. RSS counts shared libraries in full; PSS splits them between the
processes using them. Numbers differ with other GPUs, drivers and fonts,
the Vulkan row most of all: it is mostly the driver's own memory (205 to
329 MiB RSS on that machine). DGMNB's toolkit was picked by measuring a
bare window with keys in each candidate (winit + softbuffer + tiny-skia
9 MB, iced 14 MB, Slint 21 MB, GTK 4 without libadwaita 50 MB); it draws
straight into the compositor's shared-memory buffer and only redraws
when something changes.

On Vulkan, GMNB's extra memory is nearly all the GPU driver. To trade animation
smoothness for memory, turn off **Settings → Window → Vulkan
acceleration**, or run `GSK_RENDERER=cairo gmnb`. On OpenGL and Vulkan,
GMNB asks GTK to free GPU-cached shapes that no frame has used for 1 s
(GTK's own default is 15 s): less memory with themes whose shapes keep
changing, for a first key after a pause that can draw a little more
slowly. An explicit `GSK_CACHE_TIMEOUT` wins; the software renderer has
no such cache.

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

The Arch `PKGBUILD` is a split package that builds both (`makepkg -si` in
`packaging/arch`).

- **CPU:** both apps run on any x86-64 PC, and ARM builds of both run too.
  Their CORE-MATH functions come in a baseline and an x86-64-v3 build;
  each call takes the faster one on a CPU with AVX2 and FMA (checked at
  run time), and gives the same bits either way.
- **Display:** both apps need a Wayland session. There is no X11 support,
  not even through XWayland: started without a Wayland display, each says
  so and exits with status 1.

**NixOS module:** add the flake as an input
(`inputs.gmnb.url = "github:Go08er/GlazeMyNumbersBaby"`), put
`gmnb.nixosModules.default` in your host's `modules`, and set
`programs.gmnb.enable = true;` and/or `programs.dgmnb.enable = true;`.
There's also `gmnb.overlays.default` (adds `pkgs.gmnb` and `pkgs.dgmnb`)
and `gmnb.packages.<system>.{gmnb,dgmnb}`.

## Building from source

Everything goes through the flake; you don't need Rust installed.

| What | Command |
| --- | --- |
| Dev shell (cargo, rustc, clippy, rust-analyzer, GTK, Wayland) | `nix develop` |
| Run from source | `nix develop -c cargo run -p gmnb` / `-p dgmnb` |
| Native Nix packages | `nix build .#gmnb .#dgmnb`, or `nix run .#dgmnb` |
| Flatpak bundles | `nix run .#flatpak` → `dist/GMNB.flatpak`, `nix run .#flatpak-dgmnb` → `dist/DGMNB.flatpak` |

Without Nix: Rust ≥ 1.92 and a C compiler for the vendored CORE-MATH (on
x86-64 one that knows `-march=x86-64-v3`: GCC ≥ 11 or Clang ≥ 12), then

- GMNB: GTK ≥ 4.18 (with its Wayland backend), libadwaita ≥ 1.7,
  Pango ≥ 1.56 and a C++17 compiler (for Luau), and
  `cargo build --release -p gmnb`;
- DGMNB: libwayland-client (and libxkbcommon at run time), and
  `cargo build --profile lean -p dgmnb`. The `lean` profile optimises for
  size but keeps the number crunchers at full speed.

> Flakes only see files git knows about. After adding files, `git add -A`
> (staging is enough); the Flatpak scripts refuse to build if they find
> untracked files.

How to run the tests is in [`docs/testing.md`](docs/testing.md). CI runs
the workspace's tests once, under a private headless compositor, the app
and D-Bus tests among them; timing-sensitive tests are `#[ignore]`d
(`cargo test -- --ignored` runs them). Graphing's MPFR oracles and CPU
bit-identity check run when `crates/graphing`, `crates/crmath` or what
builds them changes.

## Layout

```
crates/ratpack, calcmanager    The original engine, ported (arbitrary precision)
crates/calcvm, unitconv,       The view models: calculator, converter (and
  datecalc, copypaste            currency), date, paste validation
crates/graphing                Parser, sampler, certified analysis
crates/crmath                  CORE-MATH's correctly rounded functions (vendored C)
crates/appcore                 What the twins share that isn't drawing
crates/gmnb-theme, gmnb-media, GMNB's themes: Luau sandbox, theme API, WebAssembly
  gmnb-sound                     host, pictures, sounds (never in DGMNB)
apps/gmnb, apps/dgmnb          The two applications; apps/gmnb/themes the built-ins
modules/                       The built-in themes' WebAssembly, the SDK, a template
types/                         Luau type definitions for theme authors
packaging/, nix/               Desktop files, Flatpak, Arch, Debian, Fedora, Nix
tools/                         C++ oracles, font subsets, benches, theming tools
```

## Docs

- [Theme guide](docs/theming.md), with
  [pictures and sound](docs/theming-media.md) and
  [themes in WebAssembly](docs/theming-wasm.md)
- [Testing](docs/testing.md)
- [Deliberate differences from the original](docs/differences.md)
- [Graphing conventions](docs/ti-conventions.md)

## Notes

- **Flatpak on NixOS:** sandboxes run in UTC there, so both twins ask
  systemd-timedated for the real time zone.
- GMNB is a single-instance app; DGMNB isn't. Two DGMNB windows each keep
  their own history and settings, and the last one closed saves them.
- DGMNB's clipboard is the Wayland one; copied graphs are offered as
  `image/png`. Pastes over 1 MiB are refused.
- GMNB sets `__GL_YIELD=USLEEP` for its own process unless you've set it,
  since NVIDIA's driver otherwise busy-waits on GPU fences.
- **A key or panel turns black after a pause, on an NVIDIA card:** this is
  a fault in NVIDIA's OpenGL driver, and Vulkan, GMNB's default, isn't
  affected. It shows when GTK draws with OpenGL, because `GSK_RENDERER=gl`
  is set or Vulkan isn't working. Unset `GSK_RENDERER` to get Vulkan back.
  Without Vulkan, turn off **Settings → Window → Vulkan acceleration** and
  start GMNB again: it then draws in software.

## Licences

The code is MIT; see [LICENSE](LICENSE), which carries Microsoft's original
notice. Both embed *Inter* and subsets of *Noto Sans*
(`apps/dgmnb/assets/fonts/`); GMNB's Aurora theme brings the *Outfit*
typeface (`apps/gmnb/themes/aurora/fonts/`), Dapple *Ysabeau Office*
(`apps/gmnb/themes/dapple/fonts/`) and Glaze *Zen Maru Gothic*
(`apps/gmnb/themes/glaze/fonts/`), both subsets. All are under the SIL Open
Font License. Aurora is a WebAssembly module (`theme.wasm`, from
`modules/aurora`, which compiles in `modules/grain`'s code); Dapple and Glaze
ship one each (`shade.wasm` and `glaze.wasm`, from `modules/shade` and
`modules/glaze`): MIT, like the code.

GMNB also carries the last versions of Sprinkles and Swirls, which it no
longer installs, to update folders an older GMNB wrote. Sprinkles has *Jersey 10*
(`apps/gmnb/themes/sprinkles/fonts/`, SIL Open Font License), pictures drawn
by a script of its own (`apps/gmnb/themes/sprinkles/make_assets.py`) and
sounds that are recipes in its `theme.luau`: MIT, like the code. Swirls draws
a field inspired by and adapted from the ColorMix animation of
[ly](https://github.com/fairyglade/ly) (WTFPL; its credits are in
`apps/gmnb/themes/swirls/credits/`), coloured by a module it ships
(`paint.wasm`, from `modules/field`).

Exchange-rate data comes from Frankfurter (central bank reference rates).

Both also contain code by others:
[CORE-MATH](https://core-math.gitlabpages.inria.fr/)'s correctly rounded
functions (MIT; their authors are listed in
[`crates/crmath/vendor/COPYRIGHT`](crates/crmath/vendor/COPYRIGHT)), DGMNB's
Wayland clipboard code adapted from smithay-clipboard (MIT), and the Rust
crates they are built from (MIT, Apache 2.0, BSD, ISC and others).
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) has every one of those
notices; it is installed with each package, and both apps show it (GMNB:
About → Legal; DGMNB: Licences).

DGMNB includes code generated from `blur.xml` (wayland-protocols-plasma, LGPL-2.1-or-later, © KDE). The complete corresponding source of GMNB and DGMNB, that file and the build scripts included, is at https://github.com/Go08er/GlazeMyNumbersBaby. For at least three years after each release, the same source is also available on request by opening an issue there.
