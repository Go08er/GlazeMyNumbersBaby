# GMNB & DGMNB

Windows Calculator, ported to Rust for Linux, twice:

- **GMNB** (GlazeMyNumbers,Baby), pointlessly beautiful: a GTK 4 /
  libadwaita interface, with themes that draw, move and play sounds.
- **DGMNB** (Don't Glaze My Numbers, Baby): the same calculator with a
  plain interface, drawn in software, in about 12 MiB of memory and using
  no processor time while it waits.

<p align="center">
  <img src="docs/screenshots/standard.png" width="49%" alt="GMNB Standard mode with history, in the Aurora theme">
  <img src="docs/screenshots/dgmnb-standard.png" width="49%" alt="DGMNB Standard mode with history">
</p>

Both have every mode of the original: Standard, Scientific, Programmer,
Graphing, Date calculation and thirteen converters (including live
currency rates), with history, memory, keep-on-top, copy and paste, and
Windows Calculator's keyboard shortcuts. The arithmetic is the
original's: its arbitrary-precision engine (`Ratpack` and `CalcManager`)
was ported function for function and is checked against the real C++
engine. Graphing draws what interval arithmetic proves as certain and,
by default, marks the rest as a guess, apart from a few exceptions
([differences.md](docs/differences.md)). Both follow the desktop's
larger text size in Settings, menus, lists and labels, while keeping the
result, keys, fields and graphs fitted to the window.

> Not affiliated with or endorsed by Microsoft. Based on
> [microsoft/calculator](https://github.com/microsoft/calculator) (MIT).

## Install

Each [GitHub release](https://github.com/Go08er/GlazeMyNumbersBaby/releases)
has all of these.

| Platform | GMNB | DGMNB |
| --- | --- | --- |
| **Flatpak** (any distro) | `flatpak install --user GMNB.flatpak` (GNOME 51 runtime) | `flatpak install --user DGMNB.flatpak` (freedesktop 26.08 runtime) |
| **Arch Linux** | `sudo pacman -U gmnb-*.pkg.tar.zst` | `sudo pacman -U dgmnb-*.pkg.tar.zst` |
| **Debian 13+ / Ubuntu 25.04+** | `sudo apt install ./gmnb_*_amd64.deb` | `sudo apt install ./dgmnb_*_amd64.deb` |
| **Fedora** | `sudo dnf install ./gmnb-*.rpm` | `sudo dnf install ./dgmnb-*.rpm` |
| **NixOS / Nix** | `nix run github:Go08er/GlazeMyNumbersBaby` | `nix run github:Go08er/GlazeMyNumbersBaby#dgmnb` |

Both apps need a **Wayland** session. There is no X11 support, not even
through XWayland: started without a Wayland display, each says so and
exits with status 1. They run on any x86-64 PC; the Nix flake also
builds them for 64-bit ARM (`aarch64-linux`). In the Flatpak on NixOS,
whose sandboxes run in UTC, both apps ask systemd-timedated for the real
time zone.

**NixOS module:** add the flake as an input
(`inputs.gmnb.url = "github:Go08er/GlazeMyNumbersBaby"`), put
`gmnb.nixosModules.default` in your host's `modules`, and set
`programs.gmnb.enable = true;` and/or `programs.dgmnb.enable = true;`.
There's also `gmnb.overlays.default` (adds `pkgs.gmnb` and `pkgs.dgmnb`)
and `gmnb.packages.<system>.{gmnb,dgmnb}`.

## GMNB

<p align="center">
  <img src="docs/screenshots/graphing.png" width="49%" alt="GMNB Graphing mode, in the Glaze theme">
  <img src="docs/screenshots/programmer.png" width="16%" alt="GMNB Programmer in the default look, light">
  <img src="docs/screenshots/currency.png" width="16%" alt="GMNB Currency, in the Dapple theme">
  <img src="docs/screenshots/scientific.png" width="16%" alt="GMNB Scientific, in the Glaze theme, light">
</p>

Out of the box GMNB looks like DGMNB. It can be made see-through
(Settings → Window → Background opacity), with its text kept readable.
Every other look is a **theme**: a folder with a small
[Luau](https://luau.org) script, or a WebAssembly module, that restyles
the calculator and can draw on it, with pictures, animations and sounds
of its own. GMNB comes with three:

- **Aurora**: broad curtains of light that fill the whole window, behind
  glass keys, in seven palettes. It is the look GMNB was born with, seen
  from close by since 0.4.2.
- **Dapple**: a calculator in the shade of a tree. The leaves are never
  drawn, only their shadow, in a gentle breeze: keys stir them, and a
  result shakes one loose.
  Four trees, plus System (your desktop's accent colour) and Custom
  (colours you pick).
- **Glaze**: your numbers in wet ceramic glaze, thick as syrup. It gathers
  along the lip, draws a thread and lets it go. Four glazes, plus System
  and Custom.

<p align="center">
  <img src="docs/screenshots/themes.png" width="40%" alt="GMNB's theme settings">
</p>

GMNB puts them in your themes folder the first time it starts. There they
are folders like any you add: delete the ones you don't want
(Settings → Theme → *Restore built-in themes* brings them back), and drag
in new ones (*Open themes folder* opens the folder).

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

GMNB is a single-instance app: starting it again shows the window that is
open.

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

## DGMNB

<p align="center">
  <img src="docs/screenshots/dgmnb-graphing.png" width="49%" alt="DGMNB Graphing mode">
  <img src="docs/screenshots/dgmnb-currency.png" width="24%" alt="DGMNB Currency">
  <img src="docs/screenshots/dgmnb-programmer.png" width="24%" alt="DGMNB Programmer, dark">
</p>

DGMNB has no themes. It has the plain look the two apps share: the digits
on one plate, the operators on another, the function keys on the window.
It is light or dark, following your desktop, in your desktop's accent
colour if it shares one (kept readable). It uses no graphics card, has no
animations and takes no processor time while idle.

- Each start of DGMNB opens a window of its own, with its own history and
  settings; the last one closed saves them.
- Its clipboard is Wayland's. A copied graph is offered as `image/png`.
  Pastes over 1 MiB are refused.

## Keyboard

In both apps the keyboard works as in Windows Calculator nearly
everywhere. What still differs is in [differences.md](docs/differences.md).

- **Moving about:** Tab goes from control to control, and the arrow keys
  move the focus about a keypad, a switch or a list.
- **Access keys:** tap Alt to see them, then type one to press its
  control. Alt, then H, opens the navigation, where each mode has its own.
- **Menus:** the Menu key or Shift+F10 opens the focused control's menu,
  as a right click does. The result, a converter value, a base in
  Programmer, a Date calculation result, a History or Memory item, an
  equation (its analysis, its line's style, its removal) and the graph
  (copying its image) have one.
- **A long result:** with the focus on it, Left and Right scroll a result
  that is too long for its place.
- **Settings' sliders:** type a value in the field beside a slider; Enter
  or leaving the field takes it, Up and Down step on from it, and Escape
  discards what you typed. A number outside the slider's range goes to its
  nearest end. For Number precision, type `Off`. The mouse wheel never
  moves a slider or a number field.
- **Graphing:** Ctrl with plus and minus zoom. Ctrl+0 fits the view to
  the equations, and it is fitted again as you edit them; in that view,
  Ctrl+0 leaves it where it is from then on. Enter in an equation goes to
  the next. While you trace, held arrows move the point, with
  Shift finely, and Escape ends it. In equations, thousands written with
  a space (`2 500`) are read as one number, and `;` separates function
  inputs in every language. Where the desktop's language writes `1,5`, a
  comma between two digits is the decimal sign wherever it can't separate
  inputs, while `log(2,8)` keeps two inputs with a line under the equation
  saying so.
- **Date's calendar:** Home and End go to the first and last day of the
  month, Page Up and Page Down a month back or on. Ctrl+Up shows the
  year's months, then the decade's years; Ctrl+Down goes back.
- **Other layouts:** letter shortcuts also work on layouts without Latin
  letters, such as Russian, Greek or Hebrew.

## Known faults in NVIDIA's driver

These come from NVIDIA's own Linux driver, not from GMNB. DGMNB doesn't
use the graphics card, so they don't concern it.

### A key or panel turns black after a pause

<img src="docs/screenshots/nvidia-black-key.png" width="50%" alt="GMNB twice, drawn with OpenGL on an NVIDIA card. In the first, the 7 key just pressed is black. In the second, the 7 is right again and the 8 key just pressed is black.">

- **What you see:** after a pause of a couple of seconds, the key you
  press, or another part of the window, is black until it is drawn again.
- **When:** only with NVIDIA's own driver, and only where GTK draws with
  OpenGL. GMNB uses Vulkan by default, which isn't affected. GTK uses
  OpenGL when Vulkan doesn't work, or when `GSK_RENDERER=gl` (or `ngl`) is
  set.
- **Why it is the driver:** a small OpenGL program without GMNB or GTK
  shows the same fault. On an RTX 3070 with NVIDIA's driver 620.85.02 it
  drew wrong 299 times in 300; on an AMD card with Mesa's driver it drew
  right 300 times in 300. Other GTK programs show it too
  ([GTK issue 8523](https://gitlab.gnome.org/GNOME/gtk/-/issues/8523)).
- **What to do:** if you set `GSK_RENDERER`, unset it, which brings Vulkan
  back. If Vulkan doesn't work on that computer, turn off **Settings →
  Window → Vulkan acceleration** and start GMNB again. That turns on
  software rendering, which has no black shapes. It costs smoothness: a
  moving theme can stutter while you type in a large window, most of all
  at 2× scale. GMNB never switches by itself.

## Memory and processor use

| App (760×700 at 1× scale, idle) | RSS | PSS | Idle CPU |
| --- | --- | --- | --- |
| GMNB, default (Vulkan) | 258 MiB | 179 MiB | 0% |
| GMNB, software renderer (`GSK_RENDERER=cairo`) | 69 MiB | 54 MiB | 0% |
| GMNB with a theme, default (Vulkan) | 281–308 MiB | 199–220 MiB | 1.5–15% |
| GMNB with a theme, software renderer | 73–97 MiB | 60–86 MiB | 6–37% |
| **DGMNB** | **11.7 MiB** | **8.6 MiB** | **0%** |
| DGMNB, Graphing with three equations | 13.7 MiB | 9.5 MiB | 0% |
| DGMNB at 2× scale (the window buffer quadruples) | 21.1 MiB | 12.8 MiB | 0% |
| *KCalc 26.08.1, for reference (Qt 6)* | *79 MiB* | *36 MiB* | |

Measured with [`tools/bench/mem.sh`](tools/bench) in a headless weston
session on NixOS with an RTX 3070. Idle CPU is a percentage of one
processor thread. RSS counts shared libraries in full; PSS splits them
between the processes using them. Numbers vary with GPU, driver and
fonts, especially the Vulkan rows, which are mostly driver memory (the
same program has taken between 205 and 329 MiB RSS there at different
times).

The theme rows cover Aurora, Dapple and Glaze, plus Sprinkles and Swirls
(shipped up to 0.4.1), measured one at a time. Their idle CPU isn't 0%
because a theme's picture keeps moving while its window can be seen,
whereas GMNB's own look doesn't move. Swirls is the top of each CPU
range; the other four use at most 8% with Vulkan and 11% in software. A
theme's motion switch (such as Dapple's *Breeze*) brings it back to 0%.

To use less memory in GMNB, turn off **Settings → Window → Vulkan
acceleration** (software rendering, plainer motion), or run
`GSK_RENDERER=cairo gmnb`. With OpenGL or Vulkan, GMNB has GTK free
unused shapes on the graphics card after 1 second instead of GTK's
default 15; `GSK_CACHE_TIMEOUT` in the environment overrides this.

GMNB tells NVIDIA's driver to sleep while waiting for the graphics card
(`__GL_YIELD=USLEEP`, for GMNB alone), unless you have set `__GL_YIELD`
yourself. Otherwise the driver
[keeps checking in a loop](https://download.nvidia.com/XFree86/Linux-x86_64/580.95.05/README/openglenvvariables.html)
whether it can go on.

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

Flakes only see files git knows about: after adding files, `git add -A`
(staging is enough). The Flatpak scripts refuse to build with untracked
files. How to run the tests is in [docs/testing.md](docs/testing.md).

`packaging/` has the Arch `PKGBUILD` (a split package that builds both:
`makepkg -si` in `packaging/arch`), the Debian and Fedora packaging, the
Flatpak manifests and the desktop and metainfo files.

## Layout

```
crates/ratpack, calcmanager    The original engine, ported (arbitrary precision)
crates/calcvm, unitconv,       The view models: calculator, converter (and
  datecalc, copypaste            currency), date, paste validation
crates/graphing                Parser, proven plotters, certified analysis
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
