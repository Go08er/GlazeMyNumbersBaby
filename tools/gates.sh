#!/usr/bin/env bash
# The gates: what .github/workflows/ci.yml runs, and cargo fmt and the
# metainfo files' validation besides. Run it from anywhere in the checkout
# to test, on the commit to test.
#
#   tools/gates.sh                   the gates
#   tools/gates.sh --release v0.4.2  and the checks the Packages workflow
#                                    makes at a tag (versions, dates, the
#                                    Flatpaks' sources), before or after the
#                                    tag is made
#   tools/gates.sh [--release TAG] --quick
#                                    only what needs no compiling
#
# One line for each gate, PASS or FAIL with its seconds; the logs are in
# target/gates/. Exits 1 if any failed. What doesn't get in another's way
# runs at once; the tests run alone, since the app tests watch the clock.
set -u
cd "$(git rev-parse --show-toplevel)" || exit 2

release='' quick=''
while [ $# -gt 0 ]; do
  case $1 in
    --release) release=${2:?--release TAG}; shift 2 ;;
    --quick) quick=1; shift ;;
    *) echo "usage: tools/gates.sh [--release TAG] [--quick]" >&2; exit 2 ;;
  esac
done

logs=$PWD/target/gates
mkdir -p "$logs"
: > "$logs/results"

# gate NAME COMMAND…: runs it with its log, and says how it went.
gate() {
  local name=$1 from=$SECONDS how=PASS
  shift
  "$@" > "$logs/$name.log" 2>&1 || how=FAIL
  printf '%s %s (%s s)\n' "$how" "$name" $((SECONDS - from)) | tee -a "$logs/results"
}

metainfo=(packaging/io.github.Go08er.{,Dont}GlazeMyNumbersBaby.metainfo.xml)
# (No compiling or linking of the workspace in these.)
dgmnb_links_no_theme_engine() {
  nix develop -c cargo tree --locked -p dgmnb -e normal,build --prefix none \
    > "$logs/dgmnb-tree.txt" || return 1
  grep -q "^dgmnb v" "$logs/dgmnb-tree.txt" || return 1
  ! grep -Ei "^(mlua|luau|(gmnb-theme|gmnb-media|gmnb-sound|pulseaudio|lewton|ogg|hound|gif|weezl|image-webp|zune-jpeg|zune-core|wasmtime|wasmparser|cranelift-codegen) )" \
    "$logs/dgmnb-tree.txt"
}

# (Needs the network, for the RustSec advisories.)
no_known_vulnerabilities() {
  local lock
  for lock in Cargo.lock modules/Cargo.lock; do
    nix shell --inputs-from . nixpkgs#cargo-audit nixpkgs#cargo -c \
      cargo audit --file "$lock" || return 1
  done
}

# The lowest Rust we promise (rust-version in Cargo.toml) still builds
# everything, as in ci.yml's msrv job. Its toolchain is one of our own in
# target/gates/rustup, so the user's rustup, if there is one, isn't touched.
# A toolchain's linker needs the nixpkgs rustup that installed it to stay in
# the store. So the toolchain's folder has that rustup's name: nix shell
# brings the same one back, and another one installs its own. (Needs the
# network.)
builds_with_the_lowest_rust() {
  local version tc
  version=$(python3 -I -c 'import tomllib; v = tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["rust-version"]; print(v if v.count(".") == 2 else v + ".0")') || return 1
  # shellcheck disable=SC2016 # expanded inside nix shell
  tc=$(nix shell --inputs-from . nixpkgs#rustup -c bash -c '
    rustup=$(command -v rustup) || exit 1
    rustup=${rustup%/bin/rustup}
    export RUSTUP_HOME=$1/${rustup##*/}
    rustup toolchain install "$2" --profile minimal --no-self-update >&2 &&
      cargo=$(rustup which --toolchain "$2" cargo) && echo "${cargo%/cargo}"' \
    _ "$logs/rustup" "$version") || return 1
  "$tc/rustc" --version || return 1
  # (A target folder of its own, as clippy has.)
  # shellcheck disable=SC2016 # expanded inside the dev shell
  CARGO_TARGET_DIR=target/gates/msrv nix develop -c \
    bash -c 'PATH="$1:$PATH" RUSTC="$1/rustc" "$1/cargo" "${@:2}"' _ "$tc" \
    check --workspace --all-targets --locked
}

# What the Packages workflow holds a tag to ($release, on this commit unless
# the tag is there already).
dated() {
  ! grep -n 'type="development"' "${metainfo[@]}" &&
    ! grep -n UNRELEASED packaging/debian/changelog &&
    python3 -I packaging/check-dated.py
}
tag_is_the_version() {
  local version
  version=$(python3 -I -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
  echo "the tag $release, the workspace's version $version"
  [ "$release" = "v$version" ]
}
release_sources() {
  if git rev-parse --verify --quiet "refs/tags/$release" > /dev/null; then
    python3 -I packaging/flatpak/check-sources.py --release "$release"
  else
    python3 -I packaging/flatpak/check-sources.py --release "$release" HEAD
  fi
}

clippy() {
  # (A target folder of its own: cargo locks the one it builds in.)
  CARGO_TARGET_DIR=target/gates/clippy nix develop -c bash -c '
    cargo clippy --workspace --all-targets --locked -- -D warnings &&
    cargo clippy -p graphing --all-targets --features mpfr-oracle --locked -- -D warnings'
}

# The workspace's tests under a private headless weston, as ci.yml has them.
# A test that skips fails the gate.
tests() {
  local run weston status t
  : > "$logs/counts"
  run=$(mktemp -d /tmp/gmnb-gates.XXXXXX) || return 1
  XDG_RUNTIME_DIR=$run nix shell --inputs-from . nixpkgs#weston -c weston --backend=headless \
    --renderer=pixman --socket=gates-wayland --idle-time=0 > "$logs/weston.log" 2>&1 &
  weston=$!
  for _ in $(seq 150); do [ -S "$run/gates-wayland" ] && break; sleep 0.2; done
  XDG_RUNTIME_DIR=$run TMPDIR=/tmp GMNB_SOUND=null WAYLAND_DISPLAY=gates-wayland \
    GMNB_TEST_WAYLAND_DISPLAY=gates-wayland DGMNB_TEST_WAYLAND_DISPLAY=gates-wayland \
    nix shell --inputs-from . nixpkgs#util-linux -c nix develop -c \
    cargo test --workspace --locked -- --show-output 2>&1 | tee "$logs/test.log"
  status=${PIPESTATUS[0]}
  kill "$weston"
  wait "$weston"
  rmdir "$run" 2> /dev/null || echo "left behind: $run"
  [ "$status" = 0 ] || return 1
  for t in least settings focus base_states layer_keys saved_state themes_folder theme_contract focus_in_view; do
    awk -v t="Running tests/$t.rs" 'index($0, t) {f = 1; next} f && /^test result:/ {print; exit}' \
      "$logs/test.log" | grep -Eq "^test result: ok\. [1-9][0-9]* passed; 0 failed;" ||
      { echo "tests/$t.rs didn't run"; return 1; }
  done
  grep -q "^test clipboard::wayland::tests::worker_stops_before_the_display_goes \.\.\. ok$" "$logs/test.log" ||
    { echo "DGMNB's clipboard test didn't run"; return 1; }
  awk 'index($0, "Running unittests src/lib.rs") && index($0, "/deps/appcore-") {f = 1; next}
    f && /^test result:/ {exit} f' "$logs/test.log" | grep -Eq "^test dbus::[a-z0-9_:]+ \.\.\. ok$" ||
    { echo "appcore's D-Bus tests didn't run"; return 1; }
  if grep -E "(^|; )skipped" "$logs/test.log"; then
    echo "a test skipped"
    return 1
  fi
  # The workspace run has no filter. GMNB's square-cap test runs itself
  # with --exact in a child, whose result would count that test twice.
  awk '/^test result:/ && /; 0 filtered out;/ {p += $4; f += $6; i += $8} END {print p " passed, " f " failed, " i " ignored"}' \
    "$logs/test.log" | tee "$logs/counts"
}

echo "$(git rev-parse HEAD) $(git log -1 --format=%s)"
[ -z "$(git status --porcelain)" ] || echo "(with changes not committed)"

gate fmt nix develop -c cargo fmt --all -- --check &
gate versions python3 -I packaging/check-versions.py &
gate sprinkles python3 -I apps/gmnb/themes/sprinkles/make_assets.py --check &
gate stylesheet python3 -I tools/theming/control_css.py --check apps/gmnb/src/style.css &
gate appstream-util nix shell --inputs-from . nixpkgs#appstream-glib.dev -c \
  appstream-util validate-relax --nonet "${metainfo[@]}" &
gate appstreamcli nix shell --inputs-from . nixpkgs#appstream -c \
  appstreamcli validate --no-net "${metainfo[@]}" &
gate dgmnb-tree dgmnb_links_no_theme_engine &
gate audit no_known_vulnerabilities &
if [ -n "$release" ]; then
  gate release-version tag_is_the_version &
  gate release-dated dated &
  gate release-sources release_sources &
fi
wait

if [ -z "$quick" ]; then
  gate modules nix develop -c modules/build.sh --check
  gate clippy clippy &
  gate msrv builds_with_the_lowest_rust &
  gate tests-build nix develop -c cargo test --workspace --locked --no-run &
  gate recursion nix develop -c python3 -I tools/recursion/recursion.py &
  wait
  gate tests tests
  [ -s "$logs/counts" ] && cat "$logs/counts"
  gate nix-build nix build -L --no-link .#gmnb .#dgmnb
  gate flake-check nix flake check
fi

if grep -q '^FAIL' "$logs/results"; then
  echo "failed: $(awk '$1 == "FAIL" {print $2}' "$logs/results" | xargs)"
  exit 1
fi
echo "all $(wc -l < "$logs/results") gates passed"
