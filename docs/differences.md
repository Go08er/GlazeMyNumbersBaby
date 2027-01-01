# Deliberate differences from the original

Where GMNB and DGMNB knowingly behave differently from Windows Calculator,
and why.

- **A pasted text with several lines puts its first non-blank line in a
  field.** Upstream's equation box is single-line (`AcceptsReturn="false"`,
  `EquationInputArea.xaml:664`) and pastes with `Selection.Paste(0)`
  (`EquationTextBox.cs:509`); what the rich edit control does with a second
  line is not in the repository's source, so both twins take the first line
  that isn't blank, tabs as spaces, by one function
  (`appcore::input::single_line`) for field insertion, paste, the page's
  paste action and an assistive technology's text. GMNB also applies it
  to middle-click paste and text drops; DGMNB currently implements neither
  primary-selection paste nor text-drop reception.

- **Currency rates come from a public source.** Windows Calculator gets its
  rates from Bing, and Microsoft doesn't license that data for other use, so
  its open repository can only show static mock rates (fictional planet
  currencies). Both twins fetch central-bank reference rates (158
  currencies) from the keyless [Frankfurter](https://frankfurter.dev) API,
  cache them, and fall back to a bundled snapshot when offline.
- **A playful value under "About equal to" wider than the whole line**
  leaves the converter's other values shown (those that fit); Windows
  still reserves room for the playful one and shows the line empty.
- **Graphing uses a new numeric engine.** The original graphing engine is
  proprietary (open-source builds contain only a mock). This engine was
  written against the design's interfaces and reproduces its features:
  explicit, implicit and inequality plots, variables with sliders,
  tracing, and key-graph-feature analysis. The analysis panel shows only
  what is proven: every row comes from a certified analysis (interval
  arithmetic with directed rounding and an exact simplifier) that either
  proves the answer complete, proves the items it lists but not that they
  are all (the row then says where it is complete, or that there may be
  more), or says it can't tell ("Unable to calculate …"; "… is unknown"
  for parity, periodicity and monotonicity) rather than "none". Numbers
  are exact (`√2`, `π/2 + kπ`, `−9/4`) only when exact arithmetic confirms
  them; otherwise they get as many significant digits as the proof fixes,
  from three to six (written m×10ⁿ from 10⁶), marked "≈" because they
  aren't exact; two different numbers of a row that would read alike get
  up to fifteen, to tell them apart, and a value the proof fixes to fewer
  than three digits leaves its row unknown. A number typed in an equation,
  and a slider's value, is a decimal (`0.1` is one tenth, not the double
  nearest it), rounded to **Settings → Number precision**: 14 significant
  digits by default, as the TI-84 Plus CE keeps them, from 5 to 20, or Off
  for the decimal exactly as typed. Arithmetic on those numbers alone is
  done exactly (or, if an exact value would outgrow 2¹⁴ bits, left unknown
  rather than rounded), so `10^17·(0.1 + 0.2 − 0.3) + x` is the line y =
  x, and the curve drawn, its trace and its analysis all read the same
  function. This is more conservative than Windows' symbolic engine:
  functions it can't prove (some poles and far features) get fewer
  answers. A monotone piece or an extremum is placed at an end of the
  domain only where the proof of the slope reaches that end:
  √(x − 1000)·ln(x − 1000) + x falls from 1000, but its slope is proven
  only from the double after 1000, so its falling piece reads
  (≈1000, ≈1000.08) with "there may be more", and an extremum at such an
  end isn't listed. A list complete only over a window ("Complete for
  a ≤ x ≤ b") speaks for its ends too: a turn or an inflection on one,
  which the slope past the window would decide, leaves the row unknown
  ((x/16)³/3 − x + 0·tan x turns on both ends of its window [−64, 64]).
  The window's ends are written within what was proven: the low end
  rounded up and the high end down at the digits shown ("≈", unless
  exact), never to nearest (an end whose shortest decimal is short is
  that decimal: x-min 0.1 reads "≈0.1"), which could name a wider window; and a
  family's period is written exact only from its own claim or f's
  proven period, never because another family's lies in its enclosure.
  Windows-parity of the analysis is not claimed; the
  conventions it follows where Windows' choice isn't known are in
  [docs/ti-conventions.md](ti-conventions.md).
- **Numbers and separators in equations.** In every language, the point
  is always the decimal sign, `;` separates a function's inputs
  (`log(2;8)`), and thousands written with a space are one number
  (`y=2 500` draws y = 2500; real groups only, one to three digits then
  groups of exactly three, so `2 3`, `2 50`, `1000 500` and `2 x` stay
  multiplications). Where the desktop's language writes 1,5, a comma
  between two digits is the decimal sign wherever the other reading would
  be an error (`1,5x`, `sin(1,5x)`, `min(1,5;2)`). What can be read both
  ways (`log(2,8)`, `min(1,5)`, `max(1,5)`) keeps two inputs in every
  language. The difference from Windows that is left: with German or
  French settings, `log(2,8)` is the logarithm of 2.8 in Windows; here it
  has two inputs, and the line under the equation says how the number at
  the cursor was read and what to type for the other meaning (for
  example, "Log base 2 of 8. For 2,8 type log((2,8))"). Outside equations,
  the language's own sign counts: a variable's value and the bounds in
  Graph options read and show `1,5` in German, and the number fields
  beside Settings' sliders accept either.
- **Curves y = f(x) and x = g(y): what is joined is proven.** Two plotted
  points are joined only when interval arithmetic proves f defined and
  continuous between them, and the line between them within about a pixel
  of the curve. Elsewhere the plotter subdivides, leaving a gap where it
  can't prove that down to a hundred-thousandth of a pixel: at poles
  (`tan x`, `1/x`), jumps (`floor x`) and domain ends (`√x`). Apart from
  the known gaps below, spikes and oscillations narrower than a pixel
  (`sin(1/x)` near 0) are drawn through their true extremes. The boundary
  of an explicit inequality (`y < tan x`) is drawn the same way.

  - **Removable holes:** a hole (`(x²−1)/(x−1)` at 1, `x/x` at 0) is
    drawn as an open circle, where Windows and the TI-84 show nothing. A
    circle needs f proven undefined at a number in a gap far narrower
    than a pixel, proven defined on both sides, and its enclosures on
    both sides closing in on one value as they near the gap. That is a
    check, not a proof that the two limits are equal: a jump smaller
    than the enclosures can resolve may still get a circle (a pole of
    `x!` never does). A hole at a point that isn't a double
    (`tan x·cos x` at π/2) can't be proven undefined at any double, so
    it isn't marked; its gap is far narrower than a pixel.
  - **Point accuracy:** no point is drawn or traced more than a quarter
    pixel outside f's enclosure at its x, except where a stroke is cut
    at the edge of the graph (on the chord between two checked points).
    Where the value falls outside a wider enclosure, the curve breaks
    there. Where more than a pixel of that enclosure is in reach of the
    view, the point isn't certain but a guess (below), since the
    enclosure then says too little about where the curve is (as in
    `sin(x)/(sqrt(1-cos(x)^2)+10^-9)`). One exception is an enclosure
    wholly outside the view on one side when the lines to its neighbours
    span at most a pixel along the axis: whatever the value is, the line
    crosses the view within that pixel. Between two certain points in the
    view, the guess runs straight from one to the other, or as near to
    that line as the enclosure of each point between them allows;
    elsewhere it follows the samples. Tracing stays on the drawn line,
    and says "unknown" where the value can't be told.
  - **Work and guesses:** each curve has a fixed amount of work, spent
    on breaks first and shapes second. Except for the known gaps that
    follow, what it doesn't reach is drawn as a guess (below): a part
    whose shape wasn't refined is joined through point samples, so its
    chords may stray from the curve by more than a pixel; a part whose
    breaks weren't examined is joined only where samples find no jump;
    and a pixel column with more poles than a pixel can show (`tan 100x`
    at ±1000) is a stroke down the column, joined to neither side.
  - **Known gaps:** a peak narrower than a pixel right beside a hole or
    a break, or where other terms of the equation cancel out, can be
    drawn too low or missed, and isn't always marked as a guess.
    `y=(1-cos(x))/x^2+1/(1+10^18*x^2)` rises to almost 1.5 just beside
    its hole at x = 0, and is drawn at 1.0 there. A curve that rises or
    falls extremely steeply can also be missing, in whole or in part,
    with nothing marking it, whether checking is on or off: in the
    opening view, `y=10^5*sqrt(x-1)-4` gives an empty graph instead of a
    practically vertical line at x = 1 from y = −4 upwards (with 1000 or
    100 in place of 10^5 it is drawn).
- **Other equations and inequalities: proven, or by default marked as
  guesses, but for what follows.** An equation or inequality that can't be
  put as y = f(x) or x = g(y) (`x^2+y^2=4`, `sin(x*y)<0`) is drawn by one
  plotter. It divides the view into cells until interval arithmetic proves
  each cell inside, outside, or crossed by a single arc of the line, and
  draws that arc in it. The work is shared out among these equations, and
  counted rather than timed, so a view is drawn the same on any machine.
  What it leaves unknown is drawn from samples, as a guess.

  - **Crossings, junctions and sharp turns:** where lines cross, meet or
    turn too sharply for the smallest cells, they are drawn across a
    group of cells a few pixels wide, between the points where they are
    proven to enter and leave it, not along a proven path.
  - **Thin strips between two sides:** in an inequality, a strip up to
    about two pixels wide between two filled sides is filled without a
    proof and not marked, where the formula touches 0 there and no point
    outside the region is found in it (`x^3-x^2<=0` at x = 0, `x+1/x>=2`
    at x = 1, `e^x>=x+1`). A real gap narrower than that can be missed,
    and shows when zoomed in. With `<`, the same strip between two empty
    sides is left empty. Curves (`=`) have no such exception.
  - **Thin pieces at an edge:** where the edge of an inequality's region
    crosses the same pixel more than once, the plotter looks between the
    crossings (including repeated zeros of squared factors). A strip there
    longer than a pixel and more than about a third of a pixel from every
    line is drawn or marked as unknown instead of lost. Thinner parts
    right beside a line can still be missing, or filled where they
    shouldn't be, without a mark; zoom in to see a very thin strip. Curves
    (`=`) have no such pieces.
  - **Single-point graphs:** a graph that is a single point is drawn as
    a dot where the plotter can prove the point. That includes a point
    where an `arcsin` or a quotient has its domain end
    (`arcsin(x)+arcsin(y)=pi` at (1, 1), `1/(1+sqrt(1-x))=1+y^2` at
    (1, 0)), which 0.5.0 left empty. Where y is equal to, above or below
    f(x) at single values of x only, however, it finds nothing, so
    nothing is drawn and nothing is marked (`y=sqrt(-x^2)` at (0, 0), and
    the short upright lines of `ceil(x)-floor(x)<=y` at whole x). Written
    otherwise, the point is often there, so an empty graph doesn't prove
    that there is no solution.
  - **Bands of repeated zeros with `<` and `>`:** a strict inequality
    with several squared factors (absolute values too:
    `x*abs((x-1)*(x-2))>0`), zoomed out until the places where those
    factors are 0 lie less than about a pixel apart, could leave the band
    they lie in empty and unmarked in 0.5.0, though nearly all of it
    belongs to the solution. The plotter now looks between those places
    (thin pieces, above), and the band is filled or marked.
  - **Lines along the edge of where a function is defined:** a line that
    runs closer than about half a pixel to such an edge, mostly that of a
    logarithm, may be drawn as a best guess there. `ln(x+y)=x`, which
    0.5.0 stopped at about x = −4 in the opening view, is now followed to
    x = −6.8 within a pixel, drawn or guessed, as are `ln(x-y)=x` and
    `log(x+y)=y/4`. `ln(x+y)=-x^2` is now marked to its edge (*Too fine
    to draw*) in the opening view, where 0.5.1 left 239 of its 568 pixels
    missing without a mark. Not every gap is gone: nearer to the edge
    than a computer's numbers can tell, a line can still be missing
    without a mark (`ln(x+y)=-x^24` lacks about 130 pixels and
    `ln(x+y)=ln((x+y)/2)/2-x^2` about 330 in the opening view), and
    `y^2<tan(x)` can lose short pieces of its edge line beside the steep
    branches of `tan` where it jumps to infinity; the key is shown there,
    but the missing pieces themselves aren't marked, and zoomed in 4 times
    they're back. Gaps narrower than a pixel aren't ruled out either.
  - **Unsettled areas without a mark:** with checking on, an area that
    neither the proof nor the samples settle is striped even where the
    samples find nothing there, and places missed beside very dense
    curves (such as `exp(sin(x)+cos(y))=sin(exp(x+y))` in the opening
    view) are now striped too. Some places still go unmarked: in ordinary
    graphs, that can be a strip up to about 1.25 pixels wide (though
    possibly hundreds of pixels long).

  To be sure of an inequality zoomed far out, zoom in.
- **By default, what the plotter knows it hasn't proven is shown as
  such.** Windows'
  engine reports missing data too (`hasSomeMissingDataOut`,
  `IGraphRenderer.h:25`), but its app ignores it both when drawing
  (`RenderMain.cpp:257`) and when copying the image (`Grapher.cpp:803`).
  Here, with checking on, a guessed line is thinner and in a less vivid
  shade of the equation's colour (lighter on a dark graph, darker on a
  light one), a guessed area has a fainter fill, and an area not even
  samples can tell is striped in the equation's colour.

  While any of these is in view, a key in the lower left corner of the
  graph (where it fits) names them — *Certain*, *Best guess*, *Too fine
  to draw* — with more detail when you point at a row. A screen reader
  is told the same in words, with the equations' names. If the first
  picture leaves part of one of these other equations unknown (some of
  the view, not nearly all of it), a second picture with eight times the
  work is made in the background and replaces it; whatever would start a
  new picture cancels it.
- **The shield between Trace and Copy,** *Check graphs*, turns checking
  on or off. Both apps start with it on and remember the choice. With it
  off, the plotter spends less time checking relations while the graph
  moves; a graph that is quick to draw moves as before. A point or a
  narrow band may disappear until the view stops. The plotter then gives
  unfinished relations the usual first pass. Very dense graphs can still
  lack detail.

  With checking off, guesses use the usual colour and width, and where
  even samples leave a gap, a curve uses solid colour and an inequality
  its usual fill. Where the picture has anything the plotter knows is
  unproven, *Approximate* replaces the key; a copy has the key of the
  picture copied. *Approximate* describes the picture at rest: while the
  view moves, or after an edit, a note already there stays and none
  appears until the new picture is drawn. A click on the shield shows it
  at once if the picture already there had something unproven.
- **Tracing shows only what is determined.** On y = f(x) the traced x is
  the decimal shown, and y comes from f's interval enclosure there, to the
  digits it fixes: the view's precision, as in Windows; up to three more
  for a value on a rounding boundary; fewer if the enclosure is wider, down to
  three significant digits. It is marked "≈" unless exact (read
  "approximately" by screen readers; exact also where f is a rational
  function of x whose value at the decimal is a double: `x/x − 1` at 0.26
  is 0), and reads
  "undefined" where f is proven undefined (at a hole's circle; a pole or
  domain edge is passed over) or "unknown" where the enclosure can't tell.
  On steep curves x is rounded finer, from f′, so tracing still moves
  pixel by pixel.

  On another equation or an inequality's boundary, one coordinate is the
  decimal shown (x where the line runs flat on the screen, y where it
  runs steep), and the other is proven where the equation changes sign
  along it, to the digits that fixes. Where the line only touches 0,
  crosses itself or has a sharp point, the point is found in floating
  point, and both coordinates are marked "≈". With checking on, a
  guessed line is traced the same way as a proven one. With it off,
  tracing a sampled line marks both coordinates "≈".
- **The signs on the keys grow with the keys, without Windows' jumps.**
  Windows Calculator gives its key labels a few fixed sizes based on the
  keypad or window size. (The figures below are calculated from its source
  files rather than measured on a running Windows, and percentages are
  shares of a key's height without gaps.) In Standard, by the keypad's own size:
  ordinary sizes have 18 px numbers and 14 px functions; from 468×500,
  24 px (29 %) and 20 px (24 %), with +/- at 24 px; from 780×814, 38 px
  (28 %) and 34 px (25 %). In the converters, by the window's size: 18 px
  numbers, and 14 px for CE and backspace with +/- at 16 px; from 640
  wide, 28 and 20 px; from 1280×768, 46 and 24 px. Here, in the
  calculators, the numbers are 28 % of a key's shorter side, from 24 up to
  38 px, and the other labels and the icons grow in proportion to them:
  the functions go from 17 up to 27 px, about 20 % of the side where
  Windows has 25 %. The converters' keys follow the same rule, so the
  numbers there are 24 px at 640 wide; from 700 wide, where the keypad
  stands beside the values and takes half the room (any odd pixel
  included), they grow with it and reach 38 px at 1280×768, where Windows
  has 46. A theme can set how far they may grow (`keys.grow`,
  [docs/theming.md](theming.md)).
- **The desktop's larger text size** scales Settings, lists, menus,
  navigation, History, Memory, tabs, labels, Date calculation, the
  graph's messages and analysis, licences, tooltips and short messages
  (and Programmer's HEX, DEC, OCT, BIN and their values within their
  rows). The result, the keys, the number and equation fields and a
  graph's own text don't follow it (in Windows the result, the
  converters' values and the bit panel don't either).
- **Keep on top** switches to the design's compact overlay, but Wayland
  has no client-side "always on top": pin it with your compositor (e.g. a
  niri window rule for the app ID). On leaving it, the window regains its
  previous size (the one from before it was maximised, if it was).
- **The graphing keypad can be used from the keyboard.** The original
  marks every key of its graphing keypad `IsTabStop="False"`: none of them
  can take the keyboard focus, by Tab, the arrows or otherwise, so that
  pad is for the pointer and touch only. Here its keys stay in the Tab
  order: Space presses the focused key, which types into the equation and
  gives it the focus back. A click still leaves the focus in the equation,
  and Enter on a key does nothing, both as in the original. Nothing
  depends on the pad: everything it inserts can be typed (`pi` for π).
  While an equation's analysis is shown, the pad is off: the original's
  analysis covers it.
- **Keys on a focused control: three small differences.** As in the
  original, whose controls read the key alone (`ButtonBase`'s `IsPress`,
  `ListViewBase::OnKeyDown`, `Slider`'s `KeyDown` in
  `SliderKeyProcess.h`), what else is held makes no difference to a
  focused control's own keys:
  - Enter with Shift, Ctrl or Alt, and Space with Shift or Ctrl, activate
    a button, a toggle or a list item as the bare key does.
  - Enter with any of them submits a text field. Space is typed into one,
    with Shift too, and does nothing there with Ctrl.
  - A calculator key ignores Enter, and only the bare Enter is "=".
    Programmer's bases, its two keypad switches and its shift modes
    ignore Enter too, so Enter calculates there and Space chooses; a wide
    window's History and Memory tabs ignore it as well.
  - A slider moves by the arrows, Home and End with Shift, Ctrl or Alt
    held as without: Ctrl+Right is one step, and Ctrl+Home on a focused
    slider is its Home.

  What differs:
  - **Alt+Space** is never a control's key. Windows opens the window's
    menu with it before the original has the key
    (`ListViewBase::OnKeyDown` skips it for that reason); here it is left
    to the window manager the same way, and does nothing where the window
    manager has no use for it.
  - **Page Up and Page Down** also move a slider, whatever is held: a
    graph variable's by ten steps (GTK's binding for a scale, which DGMNB
    follows), Settings' number precision by five digits. The design's
    slider has no page keys.
  - **GTK's own popups** in GMNB (a drop-down's list of units, the colour
    chooser) keep GTK's bindings: there only the bare Enter and Space
    activate.
- **The arrow keys in GMNB** are GTK's. As in the original, they move the
  focus about a keypad, a row of toggles or a list. Unlike it, they go on
  past the edge to the next control that way, and Up and Down stop at the
  navigation's headings. Tab goes through a list row by row; in the
  original, and in DGMNB, a list is one stop. In Programmer's Bit shift
  menu, an arrow key chooses the next of its four modes at once, and the
  menu closes. In the original and in DGMNB an arrow key only moves the
  focus there, and Space chooses.
- **Access keys** (tap Alt to show them) are the original's English ones,
  on the same controls. While they show, a key they don't know does
  nothing. Escape takes back a letter typed, then hides them, and does
  nothing else; in the original the calculator gets that Escape too, and
  clears.
- **Escape closes Settings** in GMNB, where Settings is a dialog. In DGMNB
  it is a page, and only its Back button closes it. In a number field
  beside a slider, Escape first restores the value before the edit.
- **Each of Settings' sliders has a number field beside it**, to read the
  value and to type one. Enter, or leaving the field, takes what is
  typed; Up and Down step on from it; Escape discards it. The point and
  the comma are both the decimal sign there, in every language, and
  nothing groups digits; in a percentage, `40` and `40%` are the same.
  Text that isn't a number leaves the old value, and a number outside the
  slider's range goes to its nearest end. For Number precision, type
  `Off`: `21` gives 20 digits. The mouse wheel never moves a slider or a
  number field.
- **Graphing's keys** are the original's: Ctrl with plus and minus zoom,
  Ctrl+0 goes between the automatic and the manual view, Enter goes to the
  next equation or range field, and tracing lasts while the graph has the
  focus, its point moved by the held arrows every 10 ms. What differs:
  - **The trace cursor follows the curve.** The original draws its cursor
    apart from the point it traces, and the arrows move the cursor. Here
    only the point is drawn, so the cursor goes back to the curve after
    each step.
  - **The automatic view is fitted as an equation is typed**, like the
    graph itself, and stays as it is while the text can't be drawn
    (`x^`).
  - **A new row comes with Enter alone**: leaving the last equation adds
    none.
  - **A zoom key or button** zooms by four of the original's steps in
    GMNB, and by one, as in the original, in DGMNB.
  - **An equation's menu** has the original's commands in GMNB. In DGMNB
    it has the equation's own (analysis, line style, removal) but not the
    editing ones; its fields have those as Ctrl+Z, X, C, V and A.
  - **Escape closes a function's analysis** in DGMNB. In the original and
    in GMNB only its Back button does.
  - **When the window is made narrow, or wide again**, the focus stays on
    an equation that stays on screen in DGMNB, as in the original. In GMNB
    it goes on to another control.
- **Date's keys** are the original's where the controls are the same:
  - The choice between the two calculations is a switch of two halves,
    not a combo box. Up, Down, Home and End choose as in a closed combo
    box; F4 and Alt+Up or Down have no list to open.
  - The years, months and days are fields, not lists of 0 to 999. Up is
    one more and Down one fewer; the original's list, which begins at 0,
    has them the other way round.
  - In the calendar, Ctrl+Up shows the year and then the decade, as in
    the original. There a click on the heading does it too; ours is no
    button.
- **Where the focus goes when its History or Memory item goes.** As in
  the original (`OnDeleteMenuItemClicked`, `OnHistoryEmptied`,
  `OnMemoryEmptied`), deleting an item leaves the focus on the item now
  in its place (or the last one), and emptying the memory puts it on M+,
  the Memory sheet closed first in a narrow window. Two differences: when
  the History is emptied the focus goes to the History tab in both
  layouts (the design's narrow layout puts it on the header's History
  button), and clearing a whole list with the focus in it is treated the
  same way (the original handles a deleted item only).
- **History and Memory in a narrow window are one sheet with two tabs.**
  The original opens them as two separate panels, with no tabs
  (`Calculator.xaml.cs:664-688, 791-820`). In Programmer the sheet has the
  Memory tab only. In the sheet, which covers the keys, Enter on a tab
  chooses it.
- **Ctrl+H in a wide window.** In a narrow window the key does what the
  design's does with its History flyout (`ToggleHistoryFlyout`): it
  opens the sheet on History, shows History over an open Memory sheet,
  closes the sheet that is showing History, and does nothing in
  Programmer, which has no History. In keep on top it does nothing, as
  the design disables its History button there. In a wide window, where
  the lists are docked, it chooses the History list; the design's key
  does nothing there.
- **A slider keeps its settings while no equation uses it.** The
  original reads an equation only when it is submitted (Enter, or the
  focus leaving the box) and then forgets the variables no equation uses;
  both twins graph each text as it is typed, so typing `x+a*x+2` over
  `y=a*x+1` passes through `x`, and undo back through whatever the field
  held, with no `a` in it. A variable no equation uses keeps its value,
  range and step for the session (the 64 most recently used names), as
  the TI-84 Plus CE's A–Z keep theirs, and comes back with them when an
  equation uses it again: after typing, undo or redo, an assistive
  technology's replacement, or the equation removed and added again
  ([docs/ti-conventions.md](ti-conventions.md)). Sliders are not
  saved with the session, in use or not.
- **Undo in a text field** (Ctrl+Z; Ctrl+Shift+Z or Ctrl+Y to redo). The
  design's equation box is a rich edit box with its own undo. Both
  twins keep one model of it (`appcore::history`) in every field typed
  into: the equations, the graph range fields, a variable's value, Date's
  offsets, the converter's unit search and the number fields beside
  Settings' sliders (GMNB instead of GtkText's own
  history, which an assistive technology's `SetTextContents` clears, and
  which takes the first character typed over a selection back apart from
  the rest). Each edit is taken back whole, and what it replaced is
  selected again: a run of typed characters, the first one typed over a
  selection included, is one edit; a keypad key, a paste, a drop or
  middle click (GMNB), a cut, a deletion, an input method's commit and an
  assistive technology's edit are each one of their own (its
  `SetTextContents`; in GMNB its `InsertText` and `DeleteText` too, which
  DGMNB's AccessKit doesn't offer). A text the app writes into a field
  itself (a variable's value when its slider moves, a range field
  following the graph, the unit search cleared as its list closes or
  opens) ends that field's history, as GTK's `set_text` does; the text a
  field has already, written again, changes nothing. GMNB's value and
  offset fields are spin buttons, which take a typed value on Enter or
  as the focus leaves them and then write it back in their own format
  (a variable's `0.30` as `0.3`, in German `0,3`): that is part of the
  user's edit, and one Ctrl+Z takes both back; a value from their
  arrows or Page keys, like one from the slider, is the app's text.
  DGMNB's variable fields also take a typed value on Enter or as the focus
  leaves them, and then show the value taken (a typed `5.0004` as `5`),
  and one Ctrl+Z takes both back; its offsets take a value as it is typed.
  Undo gives a date's offset the value of the text it puts back at once,
  in both. A variable gets it at once in GMNB; in DGMNB it gets it as it
  gets a typed value, on Enter or as the focus leaves the field, which is
  Windows' way. Date's offsets take digits alone, and refuse a whole
  insertion with anything else in it, as GTK's numeric spin buttons do
  (which also let a sign in at the start, and take a negative offset as
  0). The number fields beside Settings' sliders aren't spin buttons, in
  either app: undo works in them while one types, and once a value is
  taken the app writes it as the slider shows it (`40` as `40%`), which,
  like any text the app writes, can end the field's history. In GMNB an
  equation's menu has the design's Undo, off when there is
  nothing to undo; GMNB's other fields have Undo after the entries of
  GTK's own menu, which GTK leaves out of the accessibility tree. Of
  DGMNB's text fields, only an equation has a menu.
- **What a screen reader is told** about the display and the parentheses
  follows the design's view model (`SetPrimaryDisplay`,
  `OnBinaryOperatorReceived`, `SetParenthesisCount`,
  `OnNoRightParenAdded`): the display each time the value shown changes
  and after a binary operator ("Display is 7 plus"), the open-parenthesis
  count each time it changes, and "There are no open parentheses to
  close." The display's own wording is simpler in two cases: while a
  decimal point has just been typed the original says "Display is 7
  point", and it spells out a hexadecimal, octal or binary value digit by
  digit (`CalculateNarratorDisplayValue`,
  `GetNarratorStringReadRawNumbers`); the twins read the value as shown.
  The design's other announcements aren't made: "Max digits reached",
  a memory slot changed or cleared, the history cleared, always on top,
  the Settings page opened, currency rates updating. (A copy shows a
  toast, "Copied to clipboard", in both twins.)
- Dates use the Gregorian calendar; strings are en-US.
- **A restored session continues where it left off.** The design's
  saved session shows the operand before a recalled value instead of the
  value, "0" instead of a result stored with MS, and reopens a finished
  calculation, so the next = evaluates it again rather than repeating its
  last step. The twins also save what the display, the expression line and
  the engine hold apart from the keys typed (a shown or History-selected
  value, what = repeats, how the number being typed stands, a paste error
  over a calculation, the operand % takes after =, the carry of a rotation
  through carry, whether the C key is CE, whether coming back to the
  calculator clears the expression line), so after a restart the keys
  carry on the same calculation. Its numbers come back as they were shown,
  though: a result, an operand of the expression and a memory slot return
  with the digits the display gave them (in Programmer mode a memory slot
  as the word size shows it), so a later answer that depends on the digits
  beyond those can change. After 9999999999999999 + 2 = (shown as
  1.e+16) and −, subtracting 9999999999999999 gives 2, or 1 after a
  restart; after 1 ÷ 3 = and −, subtracting 0.3333333333333333 gives
  about 3.3×10⁻¹⁷, or 0. On restore the session is saved again and
  compared with what was loaded; a state that doesn't come back the same,
  or that the saved keys can't rebuild, comes back as a new calculation
  from the value shown: the next digit replaces it, = repeats nothing, and
  memory, History and the modes are kept. That check compares what is
  saved; the randomized restore tests also compare the engine's own state.
  A saved session takes at most 3 MiB, so the settings file always loads:
  an ordinary History fits whole, but each item keeps every key of its
  calculation (40 pastes of a 100-term sum make one of 0.72 MB), so past
  that the oldest items go first, from whichever mode's History is larger;
  a calculation too long to replay (over 16,384 keys) is saved as its
  value. Memory, the modes, the equations and the other settings are never
  dropped for it, and a damaged or oversized part of the settings file
  resets only itself. Memory comes back slot for slot, all 100 of a full
  one and whatever each holds (to the digits shown, up to e±19999, beyond
  what keys can reach): a restore takes each slot as it was written and
  doesn't work its number out, so there is no arithmetic budget for a
  slot to fall outside, and a full memory doesn't slow startup. The
  number is worked out when the slot is first read (MR, a click on it) or
  the whole list is next written out (MS, M+, M−, a mode, radix or word
  size switch), and is the number the slot showed. Slots read together
  share the powers of ten they are scaled by, so with a hundred slots
  near e±9999 that first writing out takes at most half as long again as
  every later one (it took over three times as long). Only text that no
  display shows, as in a crafted file, is left out, slot by slot.
- The port fixes a handful of upstream bugs and undefined behaviour (e.g.
  deleting a history item removed the wrong entry; C left the engine in
  E-notation); each is commented at the fix. Two of them show in what the
  calculator displays. F-E keeps a number's digits below 1: upstream's
  scientific notation loses a digit for every decade below 1, so with F-E
  on 1 ÷ 3 ÷ 1e10 = reads 3.333333333333333333333e-11, 1 ÷ 3 ÷ 1e40 = reads
  0.e-41, and MS stores that text in the memory list; here both read 3.
  and 31 threes, as they do without F-E and as a TI-84 Plus CE's Sci mode
  keeps its mantissa. And a mode left while it shows an error comes back
  as its buttons show: upstream sends the mode change's commands to an
  engine that ignores them in an error, so Programmer, HEX, 1 ÷ 0 =,
  Scientific, Programmer shows DEC selected and takes A as a digit, and
  Scientific, F-E, 1 ÷ 0 =, Standard, Scientific shows F-E off and gives
  7.e+0 for 7 =; here the error is cleared before the mode changes.

