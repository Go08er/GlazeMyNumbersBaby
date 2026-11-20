#!/usr/bin/env bash
# modules/build.sh [--check]: builds the WebAssembly modules the built-in
# themes ship (docs/theming.md, "Modules") from their source here, into
# every theme's folder that ships it, where they are committed:
#
#   modules/aurora ->  apps/gmnb/themes/aurora/theme.wasm  (Aurora: the
#                      theme as its own module alone, with modules/sdk, its
#                      table in its gmnb.theme section)
#   modules/field  ->  apps/gmnb/themes/swirls/paint.wasm  (Swirls' paint)
#                      crates/gmnb-theme/tests/themes/aurora-luau/light.wasm
#   modules/grain  ->  crates/gmnb-theme/tests/themes/aurora-luau/grain.wasm
#                      (the light and the grain of Luau Aurora, the
#                      reference the module is held to, kept in the tests)
#   modules/template -> crates/gmnb-theme/tests/themes/template/theme.wasm
#                      (the template theme docs/theming-wasm.md walks
#                      through: a test theme, not a built-in)
#   modules/tour   ->  crates/gmnb-theme/tests/themes/tour/theme.wasm
#                      (a test theme calling each of the SDK's wrappers,
#                      held to a Luau twin)
#
# A module two themes ship is built once and is the same bytes in each (the
# app compiles it once).
#
# The same bytes on every rebuild and from any checkout: built from a copy of
# modules/ in a temporary folder, from scratch, so that every build (and every
# --check) runs from a fresh absolute path and anything that depends on where
# the source is fails --check at once (the SDK, outside Aurora's own
# workspace, once did: cargo hashed its absolute path, and the link order
# followed); one codegen unit, no debug info, stripped, the copy's path
# remapped to the checkout's names (gmnb/modules/...), and with RUSTFLAGS of
# its own (the
# packages' `-C target-cpu=x86-64-v3` means nothing for wasm32): simd128,
# and no relaxed SIMD (the app turns it off). The bytes depend on the
# toolchain's build, not only its version, so run it in the dev shell (the
# flake's pinned rustc, and lld's wasm-ld):
#
#   nix develop -c modules/build.sh            # rebuild the committed files
#   nix develop -c modules/build.sh --check    # rebuild elsewhere and compare
#
# A nixpkgs or Rust update can change the bytes: rebuild the modules in the
# same commit.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
check=0
case "${1:-}" in
  --check) check=1 ;;
  "") ;;
  *) echo "usage: modules/build.sh [--check]" >&2; exit 2 ;;
esac
command -v wasm-ld >/dev/null || { echo "modules/build.sh: no wasm-ld; run it in the dev shell (nix develop)" >&2; exit 2; }
work=$(mktemp -d "${TMPDIR:-/tmp}/gmnb-modules.XXXXXX")
trap 'rm -rf "$work"' EXIT

# The source, copied (without anything built in it).
mkdir "$work/src"
tar -C "$root" --exclude=target -cf - modules | tar -C "$work/src" -xf -

# The builds below are --offline, and cargo then resolves every package in
# modules/Cargo.lock from its own cache, the SDK's optional `libm` (the `libm`
# feature, never built here) included: on a machine that never fetched it (a
# fresh clone, an empty CARGO_HOME) that fails before anything is built. So
# once, if resolving fails, fetch the locked packages; later runs, and CI
# (whose workspace build has fetched `libm` already), stay offline.
if ! (cd "$work/src/modules" && cargo metadata --offline --locked --format-version 1 >/dev/null 2>&1); then
  (cd "$work/src/modules" && cargo fetch --locked --quiet)
fi

# build CRATE: modules/CRATE's module, built as described from the copy, to
# $work/CRATE.wasm (once). (Of the remappings the last that fits a path is
# used: the copy's sources are named as in the checkout, what the build
# writes under build/.)
build() {
  local crate=$1
  [ -e "$work/$crate.wasm" ] && return
  (
    cd "$work/src/modules/$crate"
    env -u CARGO_ENCODED_RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS \
      -u CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS -u CARGO_BUILD_TARGET \
      CARGO_INCREMENTAL=0 CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER=wasm-ld \
      RUSTFLAGS="-C target-feature=+simd128 --remap-path-prefix=$root=gmnb --remap-path-prefix=$work=build --remap-path-prefix=$work/src=gmnb" \
      cargo build --release --locked --offline --quiet --target wasm32-unknown-unknown \
      --target-dir "$work/target-$crate"
  )
  cp "$work/target-$crate/wasm32-unknown-unknown/release/$crate.wasm" "$work/$crate.wasm"
}

status=0
for pair in \
  "aurora:apps/gmnb/themes/aurora/theme.wasm" \
  "field:apps/gmnb/themes/swirls/paint.wasm" \
  "field:crates/gmnb-theme/tests/themes/aurora-luau/light.wasm" \
  "grain:crates/gmnb-theme/tests/themes/aurora-luau/grain.wasm" \
  "template:crates/gmnb-theme/tests/themes/template/theme.wasm" \
  "tour:crates/gmnb-theme/tests/themes/tour/theme.wasm"; do
  crate=${pair%%:*}; dest=$root/${pair#*:}
  build "$crate"
  if [ $check = 1 ]; then
    if cmp -s "$work/$crate.wasm" "$dest"; then
      echo "${pair#*:}: the same as modules/$crate builds ($(sha256sum < "$dest" | cut -c1-16)…)"
    else
      echo "::error::${pair#*:} isn't what modules/$crate builds (committed $(sha256sum < "$dest" 2>/dev/null | cut -c1-16)…, built $(sha256sum < "$work/$crate.wasm" | cut -c1-16)…). Rebuild it with 'nix develop -c modules/build.sh' and commit it; a nixpkgs or Rust update must rebuild the modules in the same commit." >&2
      status=1
    fi
  else
    cp "$work/$crate.wasm" "$dest"
    echo "${pair#*:}: $(wc -c < "$dest") bytes, sha256 $(sha256sum < "$dest" | cut -c1-64)"
  fi
done
exit $status
