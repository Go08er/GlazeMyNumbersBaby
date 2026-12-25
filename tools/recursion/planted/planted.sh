# shellcheck shell=bash
# What recursion.py must find ("bad…") and must not ("good…").
bad_direct() {
  [ "$1" = 0 ] || bad_direct $(($1 - 1))
}
bad_one() { bad_two "$1"; }
bad_two() {
  if [ "$1" -gt 0 ]; then bad_one 0; fi
}
good_plain() { echo good_plain; }
good_other() {
  good_plain # good_other
}
