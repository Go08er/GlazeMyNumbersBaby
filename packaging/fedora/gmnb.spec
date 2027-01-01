%global app_id io.github.Go08er.GlazeMyNumbersBaby
%global dapp_id io.github.Go08er.DontGlazeMyNumbersBaby
# The cargo profiles strip release builds (once %build drops the flags of
# Fedora's that would override them), so there is no debuginfo to package.
%global debug_package %{nil}

Name:           gmnb
Version:        0.5.3
Release:        1%{?dist}
Summary:        GlazeMyNumbers,Baby: a pointlessly beautiful calculator
# The Inter, Noto subset, Outfit, Ysabeau Office, Zen Maru Gothic and Jersey 10 typefaces embedded
# in the binary are OFL-1.1; Swirls'
# swirl is adapted from ly's ColorMix (WTFPL); the rest are the crates compiled in
# (THIRD-PARTY-LICENSES.txt), wasmtime's and Cranelift's under Apache-2.0 WITH LLVM-exception.
License:        MIT AND OFL-1.1 AND WTFPL AND Apache-2.0 AND Apache-2.0 WITH LLVM-exception AND BSD-3-Clause AND CDLA-Permissive-2.0 AND ISC AND Unicode-3.0 AND Zlib
URL:            https://github.com/Go08er/GlazeMyNumbersBaby
Source0:        %{url}/archive/v%{version}/GlazeMyNumbersBaby-%{version}.tar.gz

BuildRequires:  cargo >= 1.92
BuildRequires:  rust >= 1.92
BuildRequires:  gcc
# Luau, GMNB's theme scripting, is C++.
BuildRequires:  gcc-c++
BuildRequires:  pkgconfig(gtk4) >= 4.18
BuildRequires:  pkgconfig(libadwaita-1) >= 1.7
BuildRequires:  pkgconfig(pango) >= 1.56
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib
Requires:       hicolor-icon-theme
# Theme sounds go to a sound server that speaks PulseAudio's protocol, over
# its socket (no library is linked). Without one GMNB is silent.
Suggests:       pipewire-pulseaudio

%description
GMNB is a Rust port of the open-source Windows Calculator with a GTK 4
interface: Standard, Scientific, Programmer, Graphing, Date calculation and
13 unit converters including live currency rates, with history and memory.
The original arbitrary-precision engine was ported function-for-function.

Not affiliated with or endorsed by Microsoft.

%package -n dgmnb
Summary:        Don't Glaze My Numbers, Baby: the lean twin of GMNB
# The Inter and Noto font subsets embedded in the binary are OFL-1.1; KDE's
# blur protocol built into it (blur.xml) is LGPL-2.1-or-later; winit's and
# cursor-icon's keys and cursors, from W3C specifications, are W3C-20150513;
# the rest are the crates compiled in (THIRD-PARTY-LICENSES.txt).
License:        MIT AND OFL-1.1 AND Apache-2.0 AND BSD-2-Clause AND BSD-3-Clause AND CDLA-Permissive-2.0 AND ISC AND Unicode-3.0 AND Zlib AND LGPL-2.1-or-later AND W3C-20150513
Requires:       hicolor-icon-theme
# Loaded at run time, so not picked up automatically.
Requires:       libxkbcommon

%description -n dgmnb
DGMNB is the same Rust port of the open-source Windows Calculator as GMNB,
with every mode and feature, drawn in software with a plain interface. It
needs no GPU, uses around 13 MB of memory and stays idle while unused.

Not affiliated with or endorsed by Microsoft.

%prep
%autosetup -n GlazeMyNumbersBaby-%{version}

%build
# %%set_build_flags exports Fedora's RUSTFLAGS, whose optimisation, debuginfo,
# codegen-unit and strip settings would override the cargo profiles (DGMNB's
# is optimised for size; release builds are stripped). Keep the rest.
flags= c=
for f in ${RUSTFLAGS:-}; do
  # "-C x=y" is "-Cx=y" split in two.
  if [ "$f" = -C ]; then c=-C; continue; fi
  case "$c$f" in
    -Copt-level=*|-Cdebuginfo=*|-Ccodegen-units=*|-Cstrip=*) ;;
    *) flags="$flags $c$f" ;;
  esac
  c=
done
export RUSTFLAGS="$flags"
# Both apps are built for baseline x86-64; their CORE-MATH picks an x86-64-v3
# build of the C at run time on CPUs that have it.
cargo build --release --locked -p gmnb
cargo build --profile lean --locked -p dgmnb

%install
install -Dm755 target/release/gmnb %{buildroot}%{_bindir}/gmnb
install -Dm644 packaging/%{app_id}.desktop %{buildroot}%{_datadir}/applications/%{app_id}.desktop
install -Dm644 packaging/%{app_id}.metainfo.xml %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml
install -Dm644 packaging/icons/%{app_id}.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
install -Dm755 target/lean/dgmnb %{buildroot}%{_bindir}/dgmnb
install -Dm644 packaging/%{dapp_id}.desktop %{buildroot}%{_datadir}/applications/%{dapp_id}.desktop
install -Dm644 packaging/%{dapp_id}.metainfo.xml %{buildroot}%{_metainfodir}/%{dapp_id}.metainfo.xml
install -Dm644 packaging/icons/%{dapp_id}.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{dapp_id}.svg

%check
for id in %{app_id} %{dapp_id}; do
  desktop-file-validate %{buildroot}%{_datadir}/applications/$id.desktop
  appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/$id.metainfo.xml
done

%files
%license LICENSE THIRD-PARTY-LICENSES.txt apps/gmnb/themes/aurora/fonts/OFL-Outfit.txt apps/gmnb/themes/dapple/fonts/OFL-YsabeauOffice.txt apps/gmnb/themes/glaze/fonts/OFL-ZenMaruGothic.txt apps/gmnb/themes/sprinkles/fonts/OFL-Jersey10.txt apps/gmnb/themes/swirls/credits/ColorMix.txt apps/dgmnb/assets/fonts/OFL-Inter.txt apps/dgmnb/assets/fonts/OFL-Noto.txt
%doc README.md
%{_bindir}/gmnb
%{_datadir}/applications/%{app_id}.desktop
%{_metainfodir}/%{app_id}.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg

%files -n dgmnb
%license LICENSE THIRD-PARTY-LICENSES.txt apps/dgmnb/assets/fonts/OFL-Inter.txt apps/dgmnb/assets/fonts/OFL-Noto.txt apps/dgmnb/assets/LICENSE-smithay-clipboard.txt
%doc README.md
%{_bindir}/dgmnb
%{_datadir}/applications/%{dapp_id}.desktop
%{_metainfodir}/%{dapp_id}.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/%{dapp_id}.svg

%changelog
* Fri Jan 01 2027 Go08er <Go08er@users.noreply.github.com> - 0.5.3-1
- Graphing (both apps): for some equations where nearly everything
  cancels out, values the app can't pin down are now drawn as a marked
  best guess instead of wrong lines in the normal colour
- DGMNB: screen reader support now uses zbus 5.19.3 (RUSTSEC-2026-0752;
  no way for DGMNB to run into it was found)
* Thu Dec 31 2026 Go08er <Go08er@users.noreply.github.com> - 0.5.2-1
- Equations: thousands written with a space (such as 2 500) are now one
  number, saved equations included (change of meaning: write 2*500 for
  a product); semicolons separate function inputs in every language,
  and a decimal comma works where the language writes 1,5
- Both apps follow the desktop's larger text size in Settings, menus,
  lists and labels, without restarting
- Converters: from 700 px wide the keypad takes half the room with signs
  up to 38 px; Enter in unit search takes the marked match, and
  currencies can be found by code
- Graphing and controls: resolves the factorial freeze and missing
  x = 0 line, marks missed places beside dense curves and some
  logarithm edges, makes list scroll bars draggable without hitting
  buttons beside them, and stops the mouse wheel from moving GMNB's
  sliders and number fields
- GMNB: right-to-left navigation and page accents (ctx.rtl for themes)
* Wed Dec 30 2026 Go08er <Go08er@users.noreply.github.com> - 0.5.1-1
- Graphing: graph checking can be turned off so slow graphs can move
  more smoothly (the picture is then only approximate). The plotter
  draws or marks more of what 0.5.0 could leave out, and the angle
  unit is kept across restarts
- Every slider in Settings now has a number field beside it, and the
  signs on the keys grow with large keys
- Long values that are cut now show "…", and long binary numbers wrap
  onto two lines. Currency keeps both chosen currencies
- GMNB: in right-to-left languages, the converter, Programmer and Date
  sit on the right side, and Tab follows the order of the keys
* Tue Dec 29 2026 Go08er <Go08er@users.noreply.github.com> - 0.5.0-1
- Graphing: equations in x and y, and inequalities, use a new plotter
  that proves where the line runs. What it can't prove within its work
  budget is drawn as a marked guess, with a key on the graph, and a
  second picture with more work follows in the background
- Dragging a graph that takes time to draw moves its last picture
  until a new one is ready
- GMNB: a theme that moves keeps moving for as long as its window can
  be seen, and uses the processor all that time; its motion switch
  stops it
- A new plain look in both apps: digits and operators on plates of
  their own, function keys straight on the window
- GMNB: 0.2's saved palette is no longer carried over; a 0.2 settings
  file is kept as settings.json.0.2. GMNB_PALETTE is gone
* Wed Dec 23 2026 Go08er <Go08er@users.noreply.github.com> - 0.4.2-1
- GMNB comes with Aurora, Dapple and Glaze. Sprinkles and Swirls are no
  longer installed or restored; folders users already have stay
- Themes' code has no time or memory limit any more. A theme that
  freezes GMNB is kept off from the next start, until the user chooses
  it again or reloads it
- The keyboard follows Windows Calculator in both apps: access keys,
  the Menu key and Shift+F10, the focus after a change of mode, unit
  lists, Graphing, the date calendar, letter shortcuts on non-Latin
  layouts
- In a narrow window Enter opens History or Memory again after it is
  closed; 0.4.1 calculated
- Wasmtime 36.0.25
- Two new embedded fonts, both OFL-1.1: Ysabeau Office (Dapple)
  and Zen Maru Gothic (Glaze)
* Mon Dec 21 2026 Go08er <Go08er@users.noreply.github.com> - 0.4.1-1
- A theme that draws the same vector shapes on each repaint no longer
  makes GPU memory grow, up to about 8,000 different shapes a frame,
  and GPU-cached shapes are freed after 1 s unused; gmnb-sdk gets typed
  helpers, and the Rust theme template needs no build script and
  installs in one step; fixes to Restore, theme key presses,
  keep-on-top's memory keys and Settings' buttons
- Keys follow Windows Calculator more closely: under the narrow History
  and Memory sheet the keypad's keys, the memory keys and the
  keep-on-top keys do nothing, while Escape, Ctrl+H, Ctrl+Shift+D, copy
  and paste, the angle keys, F-E, the radix and word-size keys, Alt+1 to
  Alt+5 and Ctrl+E act; in keep-on-top Ctrl+H, Ctrl+Shift+D and the mode
  shortcuts do nothing; DGMNB's copy and paste do nothing under its
  navigation and Settings; a typed key lights its buttons up once it has
  run (in DGMNB now too, and the memory buttons, and for Ctrl+H the
  header's History button; GMNB's converter lit a key before it ran),
  for 50 ms, as Windows Calculator does (it was 110 ms), and Aurora's
  and Swirls' text buttons by the keys (the memory buttons, M▾, DEG,
  F-E, the word size, Bitwise and Bit shift) and every one of Swirls'
  header buttons fade into their pressed look within that, and in
  Sprinkles a typed key hops back up as it ends (it waited 110 ms); in
  Scientific E runs exp, Ctrl+D no longer runs →deg, and F3, F4 and F5
  set degrees, radians and gradians; in Programmer F2, F3, F4 and F12
  set DWORD, WORD, BYTE and QWORD; the main keyboard's comma types a
  decimal point only where the language's decimal separator is a comma,
  and the keypad's decimal key types it whatever character the layout
  gives it, known by its place; on a converter Space selects the focused
  value field and Enter no longer does
- Switching mode follows Windows Calculator: Alt+1 to Alt+5 switch as
  the digit's key comes up with Alt still held, and are known by the
  key's place on the top row whatever the layout types there (with Ctrl
  or Shift held too, or on the keypad, they do nothing); Ctrl+E opens
  Date wherever Alt+5 does; in DGMNB they do nothing while Settings is
  open, About and the licences included; leaving Programmer for
  Standard or Scientific turns its bit-toggling keypad off and shows
  the History list (or Memory, as below), and Programmer shows Memory
  again; switching between Standard, Scientific and Programmer, or to
  Date, closes the History and Memory sheet (in DGMNB, which closed it
  on the first already, switching to one of those three closes Date's
  calendar too)
- The History and Memory lists follow Windows Calculator: in DGMNB the
  narrow sheet closes as the window widens, the lists beside the keys
  showing the one it was on, and in a wide window Programmer's M▾
  shows the Memory list beside the keys and opens nothing, as in GMNB;
  in both, a wide window's lists go back to the one the narrow sheet
  was last on, until a click on them: as the window widens or keep on
  top ends, as the mode changes (out of Programmer), as the history
  changes or Standard or Scientific shows again (History) and as the
  memory empties or fills (Memory)
- In GMNB: the header's keep-on-top and History buttons, and Graphing's
  Equations and Graph, work after switching modes by keyboard (after a
  mode picked from the navigation they stayed greyed until the
  navigation was opened and closed again: keep on top at any window
  size, and the others in a narrow window, which is where the header
  shows them); themes load in languages that write decimals with a comma
  (German or French, for instance), where every theme showed the base
  look; Graphing's variable values read a typed or pasted value in the
  language, "." too where the language writes decimals with a comma, to
  the three decimals at most they show, and text they can't read keeps
  the value; they show "1,5" in German, where they showed "1,500"
- Undo after typing over a selected character, starting with that
  character (x^2 over a selected x, 15 over a selected 1), selects it
  again, in GMNB and DGMNB: it was left unselected with the caret after
  it, so what was typed next went after it
- Libraries updated: Wasmtime and serde_json for their security fixes,
  and Luau to 0.748
- Currency rates are now fetched with post-quantum hybrid key exchange
  (X25519MLKEM768): ureq 3.6, with AWS-LC's cryptography
* Sun Dec 06 2026 Go08er <Go08er@users.noreply.github.com> - 0.4.0-1
- Themes can be WebAssembly modules; themes are trusted like desktop
  plugins, with two limits for their mistakes; draw:field, gmnb.ramp and
  gmnb.noise removed from the theme API (a theme makes fields and grain in
  a WebAssembly module it ships)
* Fri Nov 13 2026 Go08er <Go08er@users.noreply.github.com> - 0.3.0-1
- GMNB gets scripted themes (Luau) with pictures, animations and sounds;
  the default look matches DGMNB's; Aurora, Sprinkles and Swirls built in
* Sun Nov 01 2026 Go08er <Go08er@users.noreply.github.com> - 0.2.0-1
- Add the dgmnb subpackage, the lean twin
* Fri Oct 02 2026 Go08er <Go08er@users.noreply.github.com> - 0.1.0-1
- Initial release
