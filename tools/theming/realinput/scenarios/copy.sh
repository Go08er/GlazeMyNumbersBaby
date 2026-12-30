# GMNB in the base look. Run with sw.sh 1000x800 and wl-paste on PATH.
# The copy message is over 0. Going on with 1 must uncover it at once.
app GMNB_MODE=standard GMNB_THEME=base GMNB_SIZE=360x600
keys '3+5='
keys -M ctrl -k c -m ctrl
click 46 494
click 135 561
shot after-copy
keys -M ctrl -k c -m ctrl
got=$(wl-paste -n)
if [ "$got" != 10 ]; then
  echo "After Copy, clicked 1 and 0, got '$got'" >&2
  exit 1
fi
