# tools/theming

The screenshot comparison that decides whether GMNB's default look, the
base look, is "identical" to DGMNB's. This README is the definition of
"identical" (it used to be in `docs/theming.md`). A standalone crate (own `Cargo.lock`,
excluded from the workspace), depending only on `png` and
`serde_json`. It needs no display: it compares pictures. Capturing them does
(`goldens.sh`).

    cargo build --release --manifest-path tools/theming/Cargo.toml
    compare D.png G.png [--text D.json] [--exclude x,y,w,h]... [--report out.png]
    compare --batch DIR_D DIR_G [--map FILE] [--d-prefix dgmnb] [--g-prefix gmnb]
            [--skip SUBSTRING]... [--exclude x,y,w,h]... [--report-dir DIR]

`D` is DGMNB's picture, `G` GMNB's. The exit status is 0 on pass, 1 on
failure, 2 on a usage or read error (including pictures of different size).

Batch mode pairs `DIR_D/dgmnb-<case>.png` with `DIR_G/gmnb-<case>.png` and
reads `DIR_D/dgmnb-<case>.json` for the text boxes when it exists. A `--map`
file pairs other names, one pair a line: `dgmnb-standard-d0
gmnb-standard-aurora-d0 [exclude=x,y,w,h]...` (`#` comments). It prints a
table (flat %, edge %, failing text runs / runs, verdict). `--report` writes
the diff picture (batch: one per case in `--report-dir`): D faded, failing
flat pixels red, failing edge pixels yellow, failing text and curve boxes
outlined magenta.

## What is measured, and the thresholds

The constants are at the top of `src/main.rs`.

1. **Flat pixels.** A pixel of D is flat when its 5x5 neighbourhood is one
   exact colour (a pixel within 2 px of the picture's edge is not flat). It
   passes when G's pixel at the same place is within 2/255 per channel. At
   least 99.5% must pass.
2. **Edges.** Every other pixel of D, outside text and curves, needs a pixel
   of G within 1 px (Chebyshev) within 24/255 (largest channel difference).
   At least 99% must pass.
3. **Text.** For each run in D's JSON, all of: the ink bounding box in G has
   each side within 1 px of D's; the mean ink colour is within 6/255; after a
   3x3 box blur of both, the mean absolute difference over D's box is at most
   12/255. Every run must pass.

Excluded always: 16x16 at each window corner. Others by `--exclude` (or a
map line): the drag handle, popups, Settings and About, the caret, text in
a script the bundled fonts do not cover. A run whose centre is excluded is
not compared.

### How the definition was made exact

- *Ink.* The text's background is the commonest colour on the border of D's
  box grown by 4 px (taken separately in D and G). Ink pixels are those
  differing from it by more than 24/255 in some channel; the ink box is
  measured the same way in both pictures within that window, so glyph
  anti-aliasing at the box edge counts equally on both sides. The mean ink
  colour weights each pixel by its difference from the background (over 6),
  so thin anti-aliased text is not diluted by background.
- *Curves.* The hook lists each graph curve's box with its colour
  (`"kind":"curve"`). Ink is what lies within 40/255 of the colour; the
  non-flat pixels within 2 px of such ink are curve, not edges. The three
  text rules then apply to it as to text.
- *Text pixels outside the edge rule* are the pixels inside D's box.
- *Text must pass for every run*, not for a share: the rules are per run,
  with no percentage.
- Alpha is ignored; the pictures are compared as RGB.

## DGMNB's boxes

`DGMNB_TEXT_BOXES=path.json` together with `DGMNB_SCREENSHOT` writes
`[{"x":..,"y":..,"w":..,"h":..,"text":"..","kind":"text"|"curve"}]` in
physical pixels (curves also `"color":[r,g,b]`): one entry per drawn run
(the box of its glyphs' ink, from `Text::draw`) and per graph curve (the
stroke's box clipped to the plot). Icons are paths, not text, and are not
listed; the edge rule covers them. Unset, nothing is recorded.

## The whole comparison, one command

From the repo root, inside the nix dev shell, with the private headless
weston running (socket `wincalc-shot`) and release builds of both apps in
`target/release`:

    tools/theming/goldens.sh OUT target/release

It captures every pair of `base.map` and `least.map`, both apps, each in a
fresh profile (temporary XDG directories, a private D-Bus with no
services, no display but the private weston), then compares them: the
table, every failing run of text, and a diff picture per pair in
`OUT/report`. The exit status is `compare`'s for `base.map`: 0 when every
pair passes.

- `base.map` is the set the base look is held to, light and dark: the seven pages at 760x640, Standard after
  `1234*56=789/3=`, the sidebar, Programmer with the bit grid, the compact
  window, Date with a result and adding days, Graphing with three
  equations, Standard at 360x600. Its only exclusion is
  the app's name in the sidebar's header.
- The pictures are taken offline, in a namespace with no network
  (`unshare -rn`): the converter shows the rates it is shipped with, and
  their time, in both apps, so there is no live data to exclude. `NET=online`
  takes them with the network (the currency's rates and their time are
  then whatever each app fetched, and when).
- GMNB is drawn by the toolkit's software renderer (`GSK_RENDERER=cairo`
  unless set), so the pixels don't depend on the GPU.
- `least.map`: Scientific and Programmer at DGMNB's least window,
  300x400. Reported after `base.map`, not in the exit status. Both fit
  the window as DGMNB's do; what still differs: in Scientific, four keys
  whose text is taller than their 15 px key (the glyphs are DGMNB's to
  1/255, but the key's edge under them is on a fraction of a pixel in
  DGMNB and on a whole one in GMNB, which moves the text rule's estimate
  of the background), and the edges of icons drawn by two rasterisers,
  which at this size are more than 1% of the picture's edges; in
  Programmer, `M▾` and `MS`, which DGMNB squeezes into no room at the
  bar's end and shrinks to 10 px, where GMNB's buttons keep their least
  width. The other pages at 300x400 (round 4): Standard, Date and
  Graphing pass; Currency and Length differ by the converter's scroll
  thumb alone, which both apps show, GMNB's 4 px to the right and 3 px
  taller (the page's ring room is inside its view).
- `ONLY=REGEX` captures and compares only the cases it matches
  (`ONLY='date|currency'`), keeping the other pictures in `OUT`.
- `COMPARE=path` uses that `compare` binary (else it is built here).

`BOXES= goldens.sh ...` leaves the hook unset (used to check the pictures are
byte-identical with and without it).

Tests: `cargo test` and `cargo clippy -- -D warnings` in `tools/theming`
(synthetic images: identical passes, a 3 px shift fails the flat rule, a 1 px
border shift passes, a recoloured text box fails the text rule).

## Does motion stop? (`motion/`)

A theme moves for as long as its window can be seen, in use or not, and
stops while nobody can see it. `motion/motion.py` measures that with a theme
that prints a line each time it is drawn (`motion/theme`), in three kinds of
motion: `frame` (every frame), `drift` (a timer, each half second) and
`same` (every frame, the picture never changing). A built-in theme's id
(`aurora`, `dapple`, `glaze`, `sprinkles`, `swirls`) is a kind too: GMNB
counts that theme's frames.

    python3 -I tools/theming/motion/motion.py sway|weston|kwin|mutter
            [--kinds K,...] [--cases C,...] [--renderer R]
            [--bin GMNB] [--jobs N]

It starts that compositor headless, on a D-Bus and in folders of its own,
with no network, hides GMNB in each way it can there, and prints for each
the calls and the processor time (% of one core) seen, hidden and seen
again, with the `dt` of the first frame after. The first 1.5 seconds hidden
are counted apart ("at first"; 4 on Mutter, which says that a window is
hidden only after 3). Each kind, and the 50 seconds of `alone`, has a
session of its own, as many at once as there are processors: about a minute
and a half in all. `--jobs 1` runs one at a time, for steadier processor
times.
A case passes when there are no calls after that (`alone` and `inactive`:
when the calls go on), and when the motion comes back with a `dt` of at
most 250 ms. The exit status is 1 when one doesn't pass and isn't known
(below).

It needs a release build of GMNB, and on `PATH` the compositor, with
`swaymsg` and `wtype` for sway and `dbus-send` for KWin. KWin needs a GPU;
Mutter, on a machine without GL, needs Mesa's software rendering
(`LIBGL_ALWAYS_SOFTWARE=1`, and the variables that say where Mesa is, which
`motion.py` passes on):

    nix shell --inputs-from . nixpkgs#sway nixpkgs#wtype -c python3 -I \
        tools/theming/motion/motion.py sway

| Case | What is done | sway | weston | kwin | mutter |
|---|---|---|---|---|---|
| `alone` | nothing for 50 s: it must still move | x | x | x | x |
| `inactive` | a small window beside it takes the focus: it must go on | x | | x | |
| `behind` | a full-screen window opens over it | x | x | x | x |
| `covered` | a layer covers it and leaves it the focus | x | | x | |
| `workspace` | another workspace is shown | x | | x | |
| `minimised` | minimised (sway: in the scratchpad) | x | | x | |
| `locked` | the session is locked | x | | | |
| `asleep` | the display is off | x | | x | |
| `frozen` | GMNB's process is stopped, and let go on | x | x | x | x |

Weston and Mutter have no keyboard when headless, so no window there is
ever the one in use, and they have no `inactive` case. niri isn't among
them: it says nothing of a hidden window and sends it about one frame a
second, so a theme there goes on at about one picture a second.

Known to go on ("GOES ON, as known"):

- KWin, `covered` and `behind`: it neither says that a covered window is
  hidden nor holds its frames back.
- sway and weston, `same`: they only hold back the answer to a new picture,
  and GTK's `gl` and `vulkan` renderers send none when nothing changed. (`cairo`, the default here,
  always sends one; `--renderer` picks.)

### On a real desktop

Five things no headless compositor here shows: the lock screens of KDE and
GNOME, GNOME's display asleep, workspaces and minimising, and the computer
asleep. For a person, on each desktop (then again with `--kinds drift`):

1. Run `python3 -I tools/theming/motion/motion.py here --why | tee motion.log`; bars move, and it prints a line a second with the calls.
2. Click GMNB, then touch nothing for a minute, then click another window beside it: the calls go on.
3. Ten seconds each, then back to GMNB: minimise it, show another workspace, cover it with a window.
4. Half a minute each, then back: lock the screen, let the display go off, put the computer to sleep.
5. Close GMNB and read `motion.log`: each time 0 calls within 4 seconds (on KDE, a window that is only covered goes on), and the first `dt` after at most 250.

`--why` adds what the desktop says of the window (`suspended` is the word
for "nobody sees it"); its printing costs processor time, so leave it out to
read that column.

## Real input: a private headless sway (`realinput/`)

`realinput/sw.sh` drives GMNB or DGMNB as a person would: real key events and
a real pointer, in a headless sway of its own, with `grim` screenshots. Use it
for bugs that only show with real input (focus, hover, grabs, popovers, the
History sheet), which the `GMNB_KEYS` / `DGMNB_CLICKS` hooks don't reproduce.

**Isolation.** It re-runs itself in a user and network namespace (no
network) that keeps the user's own uid, not root's (under `unshare -r` a
read-only folder stopped nothing), on the
private bus (`privbus.conf`), with a fresh `XDG_RUNTIME_DIR` and fresh XDG
config/data/cache/state folders (all in one temporary folder, removed on exit),
`DISPLAY`, `WAYLAND_DISPLAY`, `DBUS_SESSION_BUS_ADDRESS`, `PULSE_SERVER` and
`PULSE_RUNTIME_PATH` unset, and `GMNB_SOUND=null` on every app. Nothing touches
the owner's desktop or settings. Sway, wtype, grim and python3 come from
`nix shell --inputs-from . nixpkgs#sway nixpkgs#wtype nixpkgs#grim nixpkgs#python3`
(the repo's pinned nixpkgs; no store paths). Every process it starts (sway,
wtype, the pointer holder, the app) is killed by PID in a trap, whatever
happens:

    OUT=/tmp/x/out BIN=target/release \
        tools/theming/realinput/sw.sh 1000x800 tools/theming/realinput/scenarios/standard.sh

`WxH` is the screen's size; the app's window floats at 0,0. `BIN` holds
`gmnb` and `dgmnb` (default `target/release`), `OUT` is where `shot` writes,
`APP=dgmnb` runs the twin. `run.sh WxH SCENARIO [OUTDIR]` runs a scenario over
`THEMES` (default `base aurora dapple glaze`), `DARKS` (`0 1`) and
`OPACITIES` (default: the app's own; GMNB only), one compositor per
combination, into `OUTDIR/<theme>-d<D>[-o<O>]/`; each `app` call there gets
that combination's env (`THEME_ENV`). With `APP=dgmnb` there are no themes.

**Scenario functions** (a bash file, sourced inside the compositor):

| Function | Does |
|---|---|
| `app ENV...` | Starts the binary with `GSK_RENDERER=cairo GMNB_STILL=1 GMNB_SOUND=null GTK_A11Y=none NO_AT_BRIDGE=1`, `THEME_ENV` and the given env, then waits 3 s (`APP_WAIT`) |
| `keys ARGS` | `wtype -s 80 ARGS` (text, or `-k Escape`, `-M ctrl -k h -m ctrl`), then waits 0.4 s (`KEY_WAIT`) |
| `isokey` | Shift+Tab as a real keyboard sends it: Shift with the `ISO_Left_Tab` keysym. wtype's plain Shift+Tab (`-M shift -k Tab`) does not move GTK's focus backwards |
| `point X Y`, `press [BTN]`, `release [BTN]`, `click X Y` | The pointer, through sway's IPC (`swaymsg seat seat0 cursor set / press / release`) |
| `scroll X Y N` | The wheel, N notches (negative up), turned by `vptr.py` as a mouse's wheel turns. (Sway's `cursor press button5` / `button4` carry no wheel steps, and DGMNB doesn't scroll for them.) |
| `wait_ S` | Sleeps |
| `shot NAME` | `grim $OUT/NAME.png` |
| `size W H` | Resizes the window (`swaymsg resize set`) |

A headless sway has no pointer device, so the seat would have no pointer and a
click would reach nothing; `realinput/vptr.py` (standard-library Python, plain
Wayland wire protocol) holds a wlr virtual pointer open so the seat has one,
and turns its wheel when `scroll` asks; the IPC does the rest.

Example (`realinput/scenarios/standard.sh`, run at 1000x800: GMNB's Standard
page in a narrow window):

    app GMNB_MODE=standard GMNB_SIZE=420x640
    click 62 382                         # the 7 key
    keys '+2='
    shot sum
    keys -M ctrl -k h -m ctrl            # Ctrl+H: the History sheet
    wait_ 1
    shot history
    keys -k Escape                       # closes it
    isokey                               # Shift+Tab, as a keyboard sends it

DGMNB takes the `DGMNB_*` equivalents (`APP=dgmnb`); both scenarios pick them
by themselves. `scenarios/length.sh` opens the Length converter, in either app,
clicks its second field and types 5.
