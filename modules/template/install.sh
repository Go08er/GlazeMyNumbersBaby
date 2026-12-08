#!/bin/sh
# install.sh [--flatpak] [ID]: builds this theme's module and installs it as
# the theme ID in GMNB's themes folder, as ID/theme.wasm (ID: this folder's
# name, unless given; lower-case letters, digits, `-` and `_`).
#
#   ${XDG_DATA_HOME:-$HOME/.local/share}/gmnb/themes/ID/theme.wasm
#   --flatpak: ~/.var/app/io.github.Go08er.GlazeMyNumbersBaby/data/gmnb/themes/ID/theme.wasm
#
# The module is written beside its place and renamed into it, so GMNB never
# reads half a file. While Settings is open with the theme chosen, GMNB
# loads it again by itself; otherwise choose it in Settings (Appearance →
# Theme), or start GMNB with `gmnb --theme ID`. Needs Rust's
# wasm32-unknown-unknown target: `rustup target add wasm32-unknown-unknown`.
set -eu
cd "$(dirname "$0")"
themes="${XDG_DATA_HOME:-$HOME/.local/share}/gmnb/themes"
if [ "${1:-}" = --flatpak ]; then
  themes="$HOME/.var/app/io.github.Go08er.GlazeMyNumbersBaby/data/gmnb/themes"
  shift
fi
id=${1:-$(basename "$PWD")}
case $id in
  [a-z0-9]*) ;;
  *) echo "install.sh: '$id' isn't a theme id: lower-case letters, digits, - and _, starting with a letter or digit" >&2; exit 2 ;;
esac
case $id in
  *[!a-z0-9_-]*) echo "install.sh: '$id' isn't a theme id: lower-case letters, digits, - and _, starting with a letter or digit" >&2; exit 2 ;;
  base | dev) echo "install.sh: '$id' is GMNB's own; give the theme another id" >&2; exit 2 ;;
esac
# The module cargo built: the last .wasm its messages name.
wasm=$(cargo build --release --target wasm32-unknown-unknown --message-format=json-render-diagnostics |
  sed -n 's/.*"filenames":\["\([^"]*\.wasm\)".*/\1/p' | tail -n 1)
[ -n "$wasm" ] || { echo "install.sh: cargo built no .wasm (is the crate a cdylib?)" >&2; exit 1; }
dir="$themes/$id"
mkdir -p "$dir"
if [ -e "$dir/theme.luau" ]; then
  echo "install.sh: $dir has a theme.luau: a theme is one or the other; move it away" >&2
  exit 1
fi
cp "$wasm" "$dir/.theme.wasm.new"
mv -f "$dir/.theme.wasm.new" "$dir/theme.wasm"
echo "installed $dir/theme.wasm ($(wc -c < "$dir/theme.wasm") bytes)"
