# Memory and idle CPU

`mem.sh` made the README's memory table. It measures the process it
launches (and checks it's still the named app throughout), so an already
running copy of an app is never measured or stopped. The command must exec
the app (an `env ...` prefix does); a wrapper that forks instead is
reported, and everything it started is stopped with it. A successful run
exits 0.

From the repository root, with both apps built (DGMNB with `--profile lean`):

```sh
nix shell --inputs-from . nixpkgs#weston nixpkgs#bc
export BENCH_SOCKET=bench && tools/bench/weston.sh
tools/bench/mem.sh dgmnb  dgmnb   env DGMNB_SIZE=760x700 target/lean/dgmnb
tools/bench/mem.sh gmnb   gmnb    env GMNB_SIZE=760x700 GDK_BACKEND=wayland target/release/gmnb
```

Numbers depend on the GPU, driver, fonts and compositor; the README's were
taken on NixOS with an RTX 3070 (driver 595) under headless weston at 1×
scale. GMNB's default renderer loads the GPU driver into the process, which
is most of its footprint.

The bare windows DGMNB's toolkit was chosen with are in git up to v0.4.2;
`git show v0.4.2:tools/bench/README.md` lists them.
