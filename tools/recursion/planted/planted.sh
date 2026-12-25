# shellcheck shell=bash
# What recursion.py must find ("bad…") and must not ("good…").
bad_direct() {
  [ "$1" = 0 ] || bad_direct $(($1 - 1))
}
bad_one() { bad_two "$1"; }
bad_two() {
  if [ "$1" -gt 0 ]; then bad_one 0; fi
}
bad_if() {
  if bad_if; then echo; fi
}
bad_value() {
  A=1 B=2 bad_value
}
bad_case() {
  case $1 in a) bad_case ;; esac
}
bad_pipe() {
  bad_pipe|cat
}
bad_first() { local n=${1:-0}
  A="1 2" bad_first>/dev/null
}
bad_below()
{
  echo "$(bad_below)"
}
function bad_word {
  bad_word
}
good_plain() { echo good_plain; }
good_other() {
  good_plain # good_other
}
