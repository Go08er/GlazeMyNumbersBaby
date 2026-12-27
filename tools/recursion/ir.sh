#!/usr/bin/env bash
# What recursion.py has cargo run in rustc's place for the crates written
# here: each also leaves its LLVM IR, with nothing optimised or inlined, in
# which every call is still to be seen. A program, a test or a theme's module
# leaves only that: no machine code is made of it and nothing is linked. (A
# build script has to run, and a library to be there for the next crate.)
args=("$@")
whole=0
case " $* " in
  *" --crate-name build_script_"*) ;;
  *" --test "* | *" --crate-type bin "* | *" --crate-type cdylib "*) whole=1 ;;
esac
for i in "${!args[@]}"; do
  case ${args[i]} in
    --emit=*link*) if [ $whole = 1 ]; then args[i]=--emit=dep-info,llvm-ir; else args[i]+=,llvm-ir; fi ;;
  esac
done
# (Cargo's profiles say nothing of lines for a build script. Without
# link-dead-code rustc leaves out a derived function that nothing calls.)
exec "${args[@]}" -C opt-level=0 -C codegen-units=1 -C link-dead-code -C symbol-mangling-version=v0 -C debuginfo=line-tables-only
