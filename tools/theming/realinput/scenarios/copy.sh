# GMNB in the base look. Run with sw.sh 1000x800 and wl-paste on PATH.
# The copy message is over 0. Going on with 1 must uncover it at once.
app GMNB_MODE=standard GMNB_THEME=base GMNB_SIZE=360x600 GMNB_DATE_TO="$(date -d '+16 days' +%F)"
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

# In Date calculation, select just the number in "16 days".
keys -M ctrl -k e -m ctrl
click 16 340
keys -M shift -k Right -k Right -m shift
shot day-selected
if [ "$(wl-paste -p -n)" != 16 ]; then
  echo "Could not select the 16 in 16 days" >&2
  exit 1
fi
point 24 340
press button3
release button3
wait_ 0.3
shot days-menu
keys -k Return
got=$(wl-paste -n)
if [ "$got" != 16 ]; then
  echo "Copy on the selected 16 in 16 days gave '$got'" >&2
  exit 1
fi
