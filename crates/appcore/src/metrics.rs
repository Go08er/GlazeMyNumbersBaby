//! The base look's measurements: DGMNB's, named once.
//!
//! GMNB's default theme must look as DGMNB does, so every size, radius,
//! weight, gap and inset DGMNB draws with lives here, and both apps read
//! it from here (`tools/theming/README.md` defines "identical"). GMNB's resolved base style is pinned against these
//! constants by importing them, not by copying numbers.
//!
//! All lengths are logical pixels. Where one number serves two unrelated
//! purposes, each purpose has its own constant with the same value, so a
//! theme can change one without the other.
//!
//! The modules follow the element tables of the theming reference: text,
//! shape, focus, the window's chrome, shared controls, then the pages.

/// A text style: a size in px and a weight (100 to 900).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: f32,
}

impl TextStyle {
    pub const fn new(size: f32, weight: f32) -> TextStyle {
        TextStyle { size, weight }
    }
}

/// `text.*` and the sizes pages set in their own styles.
pub mod text {
    use super::TextStyle;

    /// `text.body`.
    pub const BODY: TextStyle = TextStyle::new(15.0, 400.0);
    /// `text.strong`.
    pub const STRONG: TextStyle = TextStyle::new(15.0, 600.0);
    /// `text.small`.
    pub const SMALL: TextStyle = TextStyle::new(13.0, 400.0);
    /// `text.caption`.
    pub const CAPTION: TextStyle = TextStyle::new(12.0, 500.0);
    /// `text.key`.
    pub const KEY: TextStyle = TextStyle::new(17.0, 400.0);
    /// `text.title`.
    pub const TITLE: TextStyle = TextStyle::new(15.0, 600.0);
    /// Where the title stops shrinking beside the header's buttons.
    pub const TITLE_MIN_SIZE: f32 = 11.0;

    /// A number key's label is `KEY` this much larger.
    pub const NUMBER_KEY_SIZE_ADD: f32 = 7.0;
    /// A number key's label weight.
    pub const NUMBER_KEY_WEIGHT: f32 = 400.0;
    /// Inter's open 3, 4, 6 and 9: the digits on the number keys...
    pub const OPEN_DIGITS: &str = "ss01";
    /// ...and in every value, there of one width too.
    pub const VALUE_FEATURES: [&str; 2] = ["tnum", OPEN_DIGITS];
    /// A paragraph's line height, times its size, rounded.
    pub const PARAGRAPH_LINE: f32 = 1.4;
    /// A button's label shrinks to fit down to this size.
    pub const BUTTON_MIN_SIZE: f32 = 10.0;

    /// Where a glyph is drawn across: the nearest quarter pixel, a tie (or
    /// what the two apps' arithmetic makes of one) to the left.
    pub fn quarter(x: f32) -> f32 {
        // Allow a twentieth of a quarter pixel for the two text engines
        // to disagree on a tie.
        const TIE: f32 = 0.05;
        (x * 4.0 - TIE).round() / 4.0
    }

    /// The two lines a binary number is set in where it is too long for one
    /// at its least size, the lower 32 bits in the second: 64 digits need a
    /// row of 410 px at 9 px, and the narrowest window has 216. Windows breaks
    /// them where the line ends (CalculatorProgrammerOperators.xaml:185,
    /// MemoryListItem.xaml:53-63). None for a number that is never as long.
    pub fn halves(number: &str) -> Option<(&str, &str)> {
        const GROUPS: usize = 8;
        let (at, _) = number.rmatch_indices(' ').nth(GROUPS - 1)?;
        Some((&number[..at], &number[at + 1..]))
    }

    /// The largest size of [`halves`]'s two lines, times their row's height.
    pub const HALVES_SIZE: f32 = 1.0 / 2.6;

    /// The calculator display's value: largest size and weight.
    pub const DISPLAY_VALUE: TextStyle = TextStyle::new(60.0, 300.0);
    /// The compact (keep on top) display's value.
    pub const DISPLAY_VALUE_COMPACT: TextStyle = TextStyle::new(44.0, 300.0);
    /// Where the display value stops shrinking.
    pub const DISPLAY_MIN_SIZE: f32 = 16.0;
    /// Where a long expression stops shrinking.
    pub const EXPRESSION_MIN_SIZE: f32 = 9.0;
    /// The programmer radix list's value.
    pub const RADIX_VALUE: TextStyle = TextStyle::new(14.0, 400.0);
    /// Where a radix value stops shrinking.
    pub const RADIX_VALUE_MIN_SIZE: f32 = 9.0;
    /// A programmer bit button.
    pub const BIT: TextStyle = TextStyle::new(16.0, 400.0);
    /// A programmer bit button that is set.
    pub const BIT_ON: TextStyle = TextStyle::new(16.0, 700.0);
    /// A history result and a memory value.
    pub const PANEL_RESULT: TextStyle = TextStyle::new(22.0, 500.0);
    /// Where a history result stops shrinking.
    pub const PANEL_RESULT_MIN_SIZE: f32 = 10.0;
    /// Where a history expression stops shrinking.
    pub const PANEL_EXPRESSION_MIN_SIZE: f32 = 9.0;
    /// The date page's results.
    pub const DATE_RESULT: TextStyle = TextStyle::new(28.0, 400.0);
    /// Where a date result stops shrinking.
    pub const DATE_RESULT_MIN_SIZE: f32 = 14.0;
    /// The converter's values; `CONVERTER_VALUE_CHECKED_WEIGHT` while
    /// the field is the one typed into.
    pub const CONVERTER_VALUE: TextStyle = TextStyle::new(38.0, 300.0);
    pub const CONVERTER_VALUE_CHECKED_WEIGHT: f32 = 500.0;
    /// Where a converter value stops shrinking.
    pub const CONVERTER_VALUE_MIN_SIZE: f32 = 14.0;
    /// The converter's currency symbol.
    pub const CONVERTER_SYMBOL: TextStyle = TextStyle::new(26.0, 400.0);
    /// The currency status line's shrink floor.
    pub const STATUS_MIN_SIZE: f32 = 9.0;
    /// A unit list abbreviation's shrink floor.
    pub const UNIT_ABBR_MIN_SIZE: f32 = 9.0;
    /// A converter unit list row's shrink floor.
    pub const UNIT_ROW_MIN_SIZE: f32 = 10.0;
    /// An equation's error line's shrink floor.
    pub const GRAPH_ERROR_MIN_SIZE: f32 = 9.0;
    /// Where a bound with an exponent stops shrinking, in the graph's options.
    pub const BOUND_MIN_SIZE: f32 = 12.0;
    /// A graph variable's name.
    pub const GRAPH_VARIABLE: TextStyle = TextStyle::new(15.0, 600.0);
    /// The function analysis title.
    pub const ANALYSIS_TITLE: TextStyle = TextStyle::new(18.0, 600.0);
    /// Where the analysis title stops shrinking.
    pub const ANALYSIS_TITLE_MIN_SIZE: f32 = 10.0;
    /// The graph's axis labels.
    pub const CANVAS_LABEL: TextStyle = TextStyle::new(11.0, 400.0);
    /// Settings' About card's app name.
    pub const ABOUT_TITLE: TextStyle = TextStyle::new(22.0, 700.0);
}

/// `shape.*` and the other corner radii, and the icons' stroke.
pub mod shape {
    /// `shape.radius`: keys, buttons, date and unit buttons.
    pub const RADIUS: f32 = 12.0;
    /// `shape.row_radius`: list rows.
    pub const ROW_RADIUS: f32 = 8.0;
    /// A text field's radius (same value as the rows').
    pub const FIELD_RADIUS: f32 = 8.0;
    /// `shape.card_radius`: panels, cards, popovers.
    pub const CARD_RADIUS: f32 = 16.0;
    /// A popup card's radius (same value as `CARD_RADIUS`).
    pub const POPUP_RADIUS: f32 = 16.0;
    /// `menu` radius: the display's right-click menu.
    pub const MENU_RADIUS: f32 = 12.0;
    /// `panel.sheet` radius: the narrow window's bottom sheet.
    pub const SHEET_RADIUS: f32 = 18.0;
    /// `converter.chip` radius.
    pub const CHIP_RADIUS: f32 = 14.0;
    /// `toast` radius.
    pub const TOAST_RADIUS: f32 = 19.0;
    /// `graph.canvas.trace.bubble` radius.
    pub const BUBBLE_RADIUS: f32 = 8.0;
    /// `graph.analysis.card` radius.
    pub const ANALYSIS_CARD_RADIUS: f32 = 8.0;
    /// `graph.toolbar` radius.
    pub const TOOLBAR_RADIUS: f32 = 10.0;
    /// `icons.stroke`: line width of an icon on its 24-unit grid.
    pub const ICON_STROKE: f32 = 1.8;
    /// The grid an icon is drawn on.
    pub const ICON_GRID: f32 = 24.0;
    /// A border's width.
    pub const BORDER: f32 = 1.0;
    /// A focused or erroneous text field's border width.
    pub const FIELD_BORDER_ACTIVE: f32 = 2.0;
    /// `popover` shadow: three rings, as (spread, black alpha).
    pub const POPOVER_SHADOW: [(f32, f32); 3] = [(6.0, 0.05), (3.0, 0.07), (1.0, 0.10)];
    /// `scrim`: black at this alpha.
    pub const SCRIM_ALPHA: f32 = 0.30;
}

/// `focus`: the ring drawn for keyboard focus.
pub mod focus {
    /// The ring's line width.
    pub const WIDTH: f32 = 2.0;
    /// The ring's outer edge from the control's, and its corners' radius
    /// beyond the control's.
    pub const OFFSET: f32 = 2.0;
    /// It stands this much further off a control filled with the accent
    /// ("="), which would only look a little larger with it.
    pub const LIT_GAP: f32 = 2.0;
    /// A scroll view's ring: its distance inside the view...
    pub const SCROLL_INSET: f32 = 3.0;
    /// ...and its corner radius.
    pub const SCROLL_RADIUS: f32 = 6.0;
    /// A slider's ring: the box round the knob...
    pub const SLIDER_BOX: f32 = 18.0;
    /// ...and its corner radius.
    pub const SLIDER_RADIUS: f32 = 9.0;
}

/// Window chrome: header, resize edge, navigation, toast.
pub mod window {
    /// A new window's size.
    pub const DEFAULT_WIDTH: i32 = 360;
    pub const DEFAULT_HEIGHT: i32 = 600;
    /// The smallest window.
    pub const MIN_SIZE: (f64, f64) = (300.0, 400.0);
    /// `header.height`.
    pub const HEADER_H: f32 = 46.0;
    /// The header's padding, left and right...
    pub const HEADER_PAD_X: f32 = 6.0;
    /// ...and top and bottom.
    pub const HEADER_PAD_Y: f32 = 5.0;
    /// The grab area at the window's edges for resizing.
    pub const RESIZE_EDGE: f32 = 6.0;
    /// The space after a button on the left.
    pub const HEADER_BUTTON_STEP: f32 = 38.0;
    /// The space between buttons on the right.
    pub const HEADER_BUTTON_GAP: f32 = 2.0;
    /// The space between the window controls and the page's buttons.
    pub const HEADER_CONTROLS_GAP: f32 = 8.0;
    /// A page title's gap from the button before it.
    pub const HEADER_TITLE_GAP: f32 = 6.0;
    /// The title's room, for a page's name...
    pub const HEADER_TITLE_W: f32 = 220.0;
    /// ...and for Settings'.
    pub const HEADER_SETTINGS_TITLE_W: f32 = 200.0;
    /// A scroll view moves this far for an arrow key.
    pub const SCROLL_LINE: f32 = 40.0;
    /// A mouse wheel notch.
    pub const WHEEL_LINE: f32 = 48.0;
}

/// The navigation drawer.
pub mod nav {
    /// `nav.width`.
    pub const WIDTH: f32 = 280.0;
    /// The strip of the window left uncovered beside the drawer.
    pub const MIN_UNCOVERED: f32 = 40.0;
    /// The line down the drawer's right edge.
    pub const EDGE: f32 = 1.0;
    /// The menu button in the drawer's header, and the title after it.
    pub const TITLE_X: f32 = 48.0;
    pub const TITLE_W: f32 = 200.0;
    /// The settings row's room at the bottom.
    pub const FOOT_H: f32 = 52.0;
    /// The settings row's inset.
    pub const FOOT_INSET: f32 = 6.0;
    /// The list's top padding.
    pub const LIST_PAD: f32 = 4.0;
    /// A group header's x offset and height.
    pub const HEADER_X: f32 = 18.0;
    pub const HEADER_W: f32 = 200.0;
    pub const HEADER_H: f32 = 28.0;
    /// `nav.row`: x margin, height and the step to the next.
    pub const ROW_MARGIN_X: f32 = 6.0;
    pub const ROW_H: f32 = 40.0;
    pub const ROW_STEP: f32 = 42.0;
    /// `nav.row` icon size, its box and offset...
    pub const ROW_ICON: f32 = 18.0;
    pub const ROW_ICON_X: f32 = 8.0;
    pub const ROW_ICON_BOX: f32 = 28.0;
    /// ...and the label's offset and the room it leaves on the right.
    pub const ROW_LABEL_X: f32 = 44.0;
    pub const ROW_LABEL_TRIM: f32 = 50.0;
}

/// Toast.
pub mod toast {
    pub const MIN_HEIGHT: f32 = 38.0;
    /// Padding, left and right.
    pub const PAD_X: f32 = 16.0;
    /// The distance from the window's bottom edge to the toast's top.
    pub const BOTTOM: f32 = 64.0;
    /// `fg` at this alpha.
    pub const ALPHA: f32 = 0.92;
}

/// Shared controls.
pub mod controls {
    /// How long, in milliseconds, a button is shown pressed for a key
    /// typed for it (GMNB's `wc-flash`, DGMNB's pressed look): Windows
    /// Calculator's 50 ms (KeyboardShortcutManager.cs:54, LightUpButton),
    /// under three frames at 60 Hz. (110 before 0.4.1.) Aurora's and
    /// Swirls' text buttons (`text_button`) and Swirls' header buttons
    /// fade into their pressed look in 40 ms, within it, as Swirls' keys'
    /// colour does; their keys' shrink takes longer (Aurora's, with its
    /// brightness, 70 ms; Swirls', 60), so a typed key is most of the way
    /// down, not all, when it ends. Sprinkles' presses don't fade.
    pub const TYPED_LIGHT_UP_MS: u64 = 50;
    /// `icon_button`.
    pub const ICON_BUTTON: f32 = 36.0;
    /// `icon_button` icon size.
    pub const ICON_BUTTON_ICON: f32 = 18.0;
    /// An icon button that is on: the accent's alpha behind it.
    pub const ICON_BUTTON_ON_ALPHA: f32 = 0.18;
    /// `text_button` padding, left and right.
    pub const BUTTON_PAD_X: f32 = 6.0;
    /// `text_button` height.
    pub const TEXT_BUTTON_H: f32 = 34.0;
    /// `text_button_gap`.
    pub const TEXT_BUTTON_GAP: f32 = 2.0;
    /// `segmented.gap`.
    pub const SEGMENTED_GAP: f32 = 4.0;
    /// `segmented.item` height.
    pub const SEGMENTED_H: f32 = 36.0;
    /// `row` height (menus, dropdown lists).
    pub const ROW_H: f32 = 36.0;
    /// A selected row's accent alpha.
    pub const ROW_CHECKED_ALPHA: f32 = 0.16;
    /// A key or control that is disabled is faded to this alpha.
    pub const DISABLED_ALPHA: f32 = 0.35;
    /// `keys.icon` size.
    pub const KEY_ICON: f32 = 24.0;
    /// A key's label is shrunk to fit inside its width less this.
    pub const KEY_LABEL_MARGIN: f32 = 8.0;
    /// A key's icon shrunk to fit keeps a line at least this wide.
    pub const KEY_ICON_LINE_MIN: f32 = 1.2;

    /// The largest a label or icon is in a key `height` high: the tallest
    /// label, `|x|`, stays inside it.
    pub fn key_label_most(height: f32) -> f32 {
        // Leave a tenth of the height free above and below.
        (height * 0.8).max(super::text::BUTTON_MIN_SIZE)
    }

    /// `keys.grow`: the most a keypad's numbers grow with its keys, times their
    /// own size. The other labels and the icons grow by the numbers' factor and
    /// are then rounded ([`KeyGrowth::label`], [`KeyGrowth::icon`]), so that one
    /// may grow more: by up to half a step.
    pub const KEY_GROW: f32 = 1.6;
    /// `keys.grow_step`: labels grow to whole pixels, so that they aren't
    /// shaped again at every step of a resize.
    pub const KEY_GROW_STEP: f32 = 1.0;
    /// A number's size in a large key, times the key's shorter side: Windows
    /// Calculator's at the start of its Medium and Large sizes
    /// (CalculatorStandardOperators.xaml:52-98).
    const NUMBER_SHARE: f32 = 0.28;

    /// How much the labels and icons of a keypad grow with its keys: all by
    /// one factor, the numbers', and so in proportion.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct KeyGrowth {
        factor: f32,
        step: f32,
    }

    /// `size` as a multiple of `step`, in f64: a size over a tiny step may be
    /// more than an f32 holds.
    fn rounded(size: f32, step: f32, to_whole: fn(f64) -> f64) -> f32 {
        (to_whole(f64::from(size) / f64::from(step)) * f64::from(step)) as f32
    }

    impl KeyGrowth {
        /// None: a keypad without numbers, as a flyout's.
        pub const NONE: Self = Self {
            factor: 1.0,
            step: KEY_GROW_STEP,
        };

        /// For keys whose shorter side is `side` and numbers whose own size is
        /// `number`; `most` is [`KEY_GROW`] and `step` [`KEY_GROW_STEP`], or a
        /// theme's (0: any size).
        pub fn new(side: f32, number: f32, most: f32, step: f32) -> Self {
            let room = (NUMBER_SHARE * side).min(number * most);
            let size = if step > 0.0 {
                rounded(room, step, f64::floor)
            } else {
                room
            };
            Self {
                factor: (size / number).max(1.0),
                step,
            }
        }

        /// The size of a label whose own is `own`.
        pub fn label(&self, own: f32) -> f32 {
            self.size(own, self.step)
        }

        /// The size of an icon whose own is `own`: whole pixels.
        pub fn icon(&self, own: f32) -> f32 {
            self.size(own, KEY_GROW_STEP)
        }

        fn size(&self, own: f32, step: f32) -> f32 {
            let grown = own * self.factor;
            if step > 0.0 && self.factor > 1.0 {
                own.max(rounded(grown, step, f64::round))
            } else {
                grown
            }
        }
    }

    /// `field` padding, left and right.
    pub const FIELD_PAD_X: f32 = 10.0;
    /// `field` height in a dialog-like place (the unit search).
    pub const FIELD_H: f32 = 38.0;
    /// The selection's accent alpha.
    pub const SELECTION_ALPHA: f32 = 0.30;
    /// The text line's height, for the selection and the caret.
    pub const FIELD_LINE_H: f32 = 20.0;
    /// The caret's width.
    pub const CARET_W: f32 = 1.5;
    /// An IME preedit underline: its distance below the baseline...
    pub const PREEDIT_DROP: f32 = 3.0;
    /// ...and its thickness.
    pub const PREEDIT_H: f32 = 1.0;
    /// How far the caret is kept from the field's edge.
    pub const CARET_MARGIN: f32 = 2.0;
    /// `slider.track` height.
    pub const SLIDER_TRACK_H: f32 = 4.0;
    /// `slider.track` radius.
    pub const SLIDER_TRACK_RADIUS: f32 = 2.0;
    /// The track's inset from the slider's ends.
    pub const SLIDER_INSET: f32 = 8.0;
    /// `slider.knob` radius (size 16).
    pub const SLIDER_KNOB_RADIUS: f32 = 8.0;
    /// `slider.knob` halo radius (halo_size 24) and its accent alpha.
    pub const SLIDER_HALO_RADIUS: f32 = 12.0;
    pub const SLIDER_HALO_ALPHA: f32 = 0.16;
    /// `switch`: size and the knob's radius.
    pub const SWITCH_W: f32 = 46.0;
    pub const SWITCH_H: f32 = 24.0;
    pub const SWITCH_KNOB_RADIUS: f32 = 9.0;
    /// The knob's centre from the switch's end.
    pub const SWITCH_KNOB_INSET: f32 = 12.0;
    /// `scrollbar`: width, radius, the least height of its thumb and its
    /// distance from the view's right edge.
    pub const SCROLLBAR_W: f32 = 3.0;
    pub const SCROLLBAR_RADIUS: f32 = 1.5;
    pub const SCROLLBAR_MIN_THUMB: f32 = 24.0;
    pub const SCROLLBAR_INSET: f32 = 5.0;
    /// Room at the end of a scrolling list for its thumb and a press beside it.
    pub const SCROLLBAR_TRACK: f32 = 10.0;
    /// A popup menu's padding (the display's right-click menu)...
    pub const MENU_PAD: f32 = 4.0;
    /// ...and a list popup's (bit shift).
    pub const LIST_POPUP_PAD: f32 = 6.0;
    /// A row's label inset in a menu or list.
    pub const MENU_LABEL_X: f32 = 12.0;
}

/// The calculator page.
pub mod calc {
    /// The calculator goes wide at this width.
    pub const WIDE: f32 = 620.0;

    /// A layout with the History and Memory lists docked beside the keys.
    /// Upstream has three, which look alike here; going from one to another
    /// shows the list last opened from the narrow window again, as docking
    /// does (each `LayoutVisualStates` storyboard runs
    /// OnLayoutVisualStateCompleted, Calculator.xaml:489-523).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Docked {
        /// `DockVisible`.
        Wide,
        /// `LargeWideView`.
        Large,
        /// `Portrait768x1366`.
        Portrait,
    }

    /// The docked layout of a window this large, if it has one. (Of two
    /// `AdaptiveTrigger`s that hold, the wider one's is it.)
    pub fn docked(width: f32, height: f32) -> Option<Docked> {
        if width < WIDE {
            None
        } else if width >= 1024.0 && height >= 768.0 {
            Some(Docked::Large)
        } else if width >= 768.0 && height >= 1366.0 {
            Some(Docked::Portrait)
        } else {
            Some(Docked::Wide)
        }
    }

    /// The wide window's side panel strip; the panel is drawn
    /// `PANEL_MARGIN_RIGHT` narrower than it.
    pub const PANEL_W: f32 = 300.0;
    /// The space between the panel and the window's right edge.
    pub const PANEL_MARGIN_RIGHT: f32 = 8.0;
    /// `layout.calculator.margin`: left and right...
    pub const MARGIN_X: f32 = 8.0;
    /// ...top and bottom.
    pub const MARGIN_Y: f32 = 4.0;
    /// The panel's top and bottom margin: it ends where the keypad does.
    pub const PANEL_MARGIN_TOP: f32 = 4.0;
    pub const PANEL_MARGIN_BOTTOM: f32 = MARGIN_Y + KEYPAD_PAD_Y;
    /// `display.heights`.
    pub const DISPLAY_H_STANDARD: f32 = 116.0;
    pub const DISPLAY_H_SCIENTIFIC: f32 = 104.0;
    pub const DISPLAY_H_PROGRAMMER: f32 = 84.0;
    pub const DISPLAY_H_COMPACT: f32 = 86.0;
    /// `display.padding_x`.
    pub const DISPLAY_PAD_X: f32 = 8.0;
    /// The expression line's height, and the compact one's.
    pub const EXPRESSION_H: f32 = 30.0;
    pub const EXPRESSION_H_COMPACT: f32 = 24.0;
    /// `keys.gap`, `keys.gap_compact`.
    pub const KEY_GAP: f32 = 4.0;
    pub const KEY_GAP_COMPACT: f32 = 3.0;
    /// A popup keypad's gap.
    pub const POPUP_KEY_GAP: f32 = 4.0;
    /// The keypad's top and bottom padding.
    pub const KEYPAD_PAD_Y: f32 = 4.0;
    /// Scientific's angle row, its DEG and F-E buttons' widths.
    pub const ANGLE_ROW_H: f32 = 32.0;
    pub const ANGLE_W: f32 = 64.0;
    pub const FE_W: f32 = 52.0;
    /// Scientific's flyout row, its two buttons' widths and the
    /// buttons' top and bottom inset.
    pub const FLYOUT_ROW_H: f32 = 36.0;
    pub const TRIG_W: f32 = 130.0;
    pub const FUNCTION_W: f32 = 110.0;
    pub const FLYOUT_BUTTON_PAD_Y: f32 = 3.0;
    /// The Function button's inset, left and right.
    pub const FUNCTION_INSET_X: f32 = 4.0;
    /// A flyout's or list's distance from the page's edge.
    pub const FLYOUT_EDGE: f32 = 8.0;
    /// A flyout's size: trigonometry, function and bitwise.
    pub const TRIG_FLYOUT: (f32, f32) = (320.0, 104.0);
    pub const FUNCTION_FLYOUT: (f32, f32) = (260.0, 104.0);
    pub const BITWISE_FLYOUT: (f32, f32) = (260.0, 104.0);
    /// A flyout's distance below its button, and its keypad's inset.
    pub const FLYOUT_GAP: f32 = 4.0;
    pub const FLYOUT_INSET: f32 = 8.0;
    /// The bit shift list's width.
    pub const SHIFT_W: f32 = 270.0;
    /// The display's right-click menu: size and distance from the edge.
    pub const DISPLAY_MENU: (f32, f32) = (132.0, 80.0);
    pub const DISPLAY_MENU_EDGE: (f32, f32) = (140.0, 84.0);
    /// The bottom sheet (narrow window): its share of the height, the
    /// least height and the margin round it.
    pub const SHEET_SHARE: f32 = 0.62;
    pub const SHEET_MIN_H: f32 = 260.0;
    pub const SHEET_MARGIN: f32 = 6.0;
    pub const SHEET_VERTICAL_MARGIN: f32 = 16.0;
}

/// The history and memory panel.
pub mod panel {
    /// `panel` padding.
    pub const PADDING: f32 = 8.0;
    /// `panel.tabs.item` height.
    pub const TAB_H: f32 = 34.0;
    /// The bar under the list, holding the trash button.
    pub const BAR_H: f32 = 40.0;
    /// The trash button: its width and inset.
    pub const TRASH_W: f32 = 36.0;
    pub const TRASH_INSET: f32 = 2.0;
    /// `panel.row` height, and the step to the next row.
    pub const HISTORY_ROW_H: f32 = 64.0;
    pub const HISTORY_ROW_STEP: f32 = 66.0;
    /// A memory row's height and step.
    pub const MEMORY_ROW_H: f32 = 70.0;
    pub const MEMORY_ROW_STEP: f32 = 72.0;
    /// A row's content inset: left and right, top and bottom.
    pub const ROW_PAD_X: f32 = 10.0;
    pub const ROW_PAD_Y: f32 = 6.0;
    /// A history row's expression line height and the room kept for the
    /// delete button.
    pub const EXPRESSION_H: f32 = 20.0;
    pub const EXPRESSION_TRIM: f32 = 24.0;
    /// A memory row's value height.
    pub const MEMORY_VALUE_H: f32 = 32.0;
    /// Reserve whole line boxes for large text. A result still has room
    /// for two binary halves, and small text keeps the usual hit targets.
    pub fn line_height(base: f32, scale: f32) -> f32 {
        if scale > 1.0 {
            (base * scale).ceil()
        } else {
            base
        }
    }

    /// `panel.delete`: size, and its distance from the row's right and top.
    pub const DELETE: f32 = 22.0;
    pub const DELETE_RIGHT: f32 = DELETE + super::controls::SCROLLBAR_TRACK;
    pub const DELETE_TOP: f32 = 4.0;
    /// A memory row's three buttons: the width they share and their gap.
    pub const MEMORY_BUTTONS_W: f32 = 126.0;
    pub const MEMORY_BUTTONS_GAP: f32 = 4.0;
}

/// The programmer calculator.
pub mod programmer {
    /// `programmer.radix.row` height.
    pub const RADIX_ROW_H: f32 = 26.0;
    /// The radix list's rows (hexadecimal, decimal, octal, binary).
    pub const RADIX_ROWS: f32 = 4.0;
    /// The list's extra room below the rows.
    pub const RADIX_LIST_PAD: f32 = 4.0;
    /// `programmer.radix.row` padding, left and right.
    pub const RADIX_PAD_X: f32 = 8.0;
    /// The radix name's width.
    pub const RADIX_NAME_W: f32 = 52.0;
    /// The bar of word size, bitwise and shift buttons: its height and
    /// padding top and bottom.
    pub const BAR_H: f32 = 36.0;
    pub const BAR_PAD_Y: f32 = 2.0;
    /// The two keypad switches' width.
    pub const BAR_SWITCH_W: f32 = 36.0;
    /// Word size, bitwise and bit shift buttons' widths and inset.
    pub const WORD_W: f32 = 76.0;
    pub const BITWISE_W: f32 = 86.0;
    pub const SHIFT_W: f32 = 86.0;
    pub const BAR_BUTTON_INSET: f32 = 2.0;
    /// The M▾ and MS buttons' widths.
    pub const MEMORY_BUTTON_W: f32 = 40.0;

    /// How much of its width each of the bar's text buttons (word size,
    /// Bitwise, Bit shift, MS, M▾) has in a bar `width` wide: all of it,
    /// or the same part each where they don't fit beside the two keypad
    /// switches (in the default window they don't), as Windows
    /// Calculator's columns narrow with the window.
    pub fn bar_share(width: f32) -> f32 {
        let text_buttons = WORD_W + BITWISE_W + SHIFT_W + 2.0 * MEMORY_BUTTON_W;
        ((width - 2.0 * BAR_SWITCH_W) / text_buttons).clamp(0.0, 1.0)
    }

    /// The bit grid: padding top and bottom, rows, gap between
    /// nibbles, gap between bits, the index's height and a bit
    /// button's inset top and bottom.
    pub const BITS_PAD_Y: f32 = 8.0;
    pub const BITS_ROWS: f32 = 4.0;
    pub const NIBBLE_GAP: f32 = 10.0;
    pub const BIT_GAP: f32 = 2.0;
    pub const BIT_INDEX_H: f32 = 16.0;
    pub const BIT_INSET_Y: f32 = 4.0;
    /// A bit's and an index's digits are no larger than their height times
    /// this.
    pub const BIT_TEXT_FILL: f32 = 1.1;

    /// The index's height and a bit button's inset in a row of the grid
    /// `row` high: less of both in a short window, where they would leave
    /// the bits no room.
    pub fn bit_row(row: f32) -> (f32, f32) {
        // Keep at least three fifths for the bit. Past 24 px each
        // four more pixels give it one more pixel of inset on each side.
        const INSET_START: f32 = 24.0;
        (
            BIT_INDEX_H.min(row * 0.4),
            ((row - INSET_START) / 4.0).clamp(1.0, BIT_INSET_Y),
        )
    }
}

/// The date page.
pub mod date {
    /// `layout.date.margin`: left and right, top and bottom.
    pub const MARGIN_X: f32 = 16.0;
    pub const MARGIN_Y: f32 = 8.0;
    /// `layout.date.max_width`.
    pub const MAX_WIDTH: f32 = 480.0;
    /// The add/subtract switch's height and width.
    pub const OP_SWITCH_H: f32 = 34.0;
    pub const OP_SWITCH_W: f32 = 240.0;
    /// The space under the mode switch.
    pub const SWITCH_GAP: f32 = 16.0;
    /// A date's label and button block, and the button's width at most.
    pub const FIELD_BLOCK_H: f32 = 64.0;
    pub const FIELD_LABEL_H: f32 = 22.0;
    pub const FIELD_TOP: f32 = 24.0;
    /// `date.field` height, and its width at most.
    pub const FIELD_H: f32 = 38.0;
    pub const FIELD_MAX_W: f32 = 320.0;
    /// The steps down the difference page.
    pub const STEP_FROM_TO: f32 = 72.0;
    pub const STEP_TO_LABEL: f32 = 80.0;
    pub const STEP_LABEL_RESULT: f32 = 24.0;
    pub const STEP_RESULT_NEXT: f32 = 46.0;
    /// The result's row height.
    pub const RESULT_H: f32 = 44.0;
    /// The days-only line's height.
    pub const SUBRESULT_H: f32 = 24.0;
    /// The steps down the add/subtract page.
    pub const STEP_FROM_OP: f32 = 76.0;
    pub const STEP_OP_OFFSETS: f32 = 46.0;
    pub const STEP_OFFSETS_LABEL: f32 = 82.0;
    /// The year, month and day boxes: row height, gap, label height,
    /// the row's top below the label, the box's height, the width of a
    /// step button and its inset.
    pub const OFFSETS_H: f32 = 66.0;
    pub const OFFSETS_GAP: f32 = 10.0;
    pub const OFFSET_LABEL_H: f32 = 22.0;
    pub const OFFSET_LINE_TOP: f32 = 24.0;
    pub const OFFSET_LINE_H: f32 = 36.0;
    pub const OFFSET_STEP_W: f32 = 30.0;
    pub const OFFSET_STEP_INSET: f32 = 1.0;
    pub const OFFSET_FIELD_INSET: f32 = 2.0;
    /// A box's padding in a row too narrow for `controls::FIELD_PAD_X`, and
    /// the room three digits and the caret need between the paddings.
    pub const OFFSET_NARROW_PAD_X: f32 = 4.0;
    pub const OFFSET_NUMBER_W: f32 = 30.0;

    /// Horizontal sizes for the three [−][number][+] cells.
    #[derive(Clone, Copy)]
    pub struct Offsets {
        pub gap: f32,
        pub step: f32,
        pub step_inset: f32,
        pub field_inset: f32,
        pub pad: f32,
    }

    /// Keep three digits and the caret in view. When reducing the padding
    /// alone won't do, bring the controls closer with at least 24 px per button.
    pub fn offsets(row: f32) -> Offsets {
        let field = (row - 2.0 * OFFSETS_GAP) / 3.0 - 2.0 * (OFFSET_STEP_W + OFFSET_FIELD_INSET);
        let narrow = OFFSET_NUMBER_W + 2.0 * OFFSET_NARROW_PAD_X;
        if field < narrow {
            // As space returns, give it to the buttons first. At 50 px
            // DGMNB would resume its usual padding and scroll the widest
            // three digits a pixel to make room for the caret.
            let gap = 4.0;
            let field_inset = 1.0;
            let room = (row - 2.0 * gap) / 3.0 - 2.0 * field_inset;
            let button = OFFSET_STEP_W - 2.0 * OFFSET_STEP_INSET;
            let step = ((room - narrow) / 2.0).floor().clamp(24.0, button);
            return Offsets {
                gap,
                step,
                step_inset: 0.0,
                field_inset,
                pad: if room - 2.0 * step < narrow {
                    2.0
                } else {
                    OFFSET_NARROW_PAD_X
                },
            };
        }
        let usual = super::controls::FIELD_PAD_X;
        Offsets {
            gap: OFFSETS_GAP,
            step: OFFSET_STEP_W,
            step_inset: OFFSET_STEP_INSET,
            field_inset: OFFSET_FIELD_INSET,
            pad: if field - 2.0 * usual < OFFSET_NUMBER_W {
                OFFSET_NARROW_PAD_X
            } else {
                usual
            },
        }
    }

    /// The calendar popover: size, distance from its button, padding.
    pub const CALENDAR: (f32, f32) = (300.0, 316.0);
    pub const CALENDAR_GAP: f32 = 4.0;
    pub const CALENDAR_EDGE: f32 = 8.0;
    pub const CALENDAR_PAD: f32 = 10.0;
    /// The calendar's header height, the room its title leaves for the
    /// arrows, the weekday row and the grid's gap.
    pub const CALENDAR_HEAD_H: f32 = 36.0;
    pub const CALENDAR_ARROWS_W: f32 = 36.0;
    pub const CALENDAR_TITLE_INSET: f32 = 76.0;
    pub const CALENDAR_WEEKDAY_H: f32 = 26.0;
    pub const CALENDAR_GRID_GAP: f32 = 2.0;
    /// `date.calendar.today`'s border width.
    pub const TODAY_BORDER: f32 = 1.0;
}

/// The converter page.
pub mod converter {
    /// The converter goes wide at this width.
    pub const WIDE: f32 = 700.0;
    /// `layout.converter.margin`: left and right, top and bottom.
    pub const MARGIN_X: f32 = 12.0;
    pub const MARGIN_Y: f32 = 6.0;
    /// The wide window's space between the values and the keypad.
    pub const WIDE_GAP: f32 = 20.0;
    /// `layout.converter.keypad_width = "half"`: two equal columns
    /// (UnitConverter.xaml:333-334). `page` is the width inside the margins.
    pub fn keypad_w(page: f32, gap: f32) -> f32 {
        ((page - gap) / 2.0).round()
    }
    /// The narrow keypad: its share of the page at most, what [`needed`]
    /// leaves it, and its least and greatest heights.
    pub const PAD_SHARE: f32 = 0.5;
    pub const PAD_MIN_H: f32 = 168.0;
    pub const PAD_MAX_H: f32 = 330.0;
    /// The values' space above the keypad when narrow.
    pub const NARROW_GAP: f32 = 6.0;
    /// The keypad's rows, columns and `layout.converter.gap`.
    pub const KEY_ROWS: usize = 5;
    pub const KEY_COLS: usize = 3;
    pub const KEY_GAP: f32 = 4.0;
    /// A value's field height, the step past it, and its padding.
    pub const FIELD_H: f32 = 58.0;
    pub const FIELD_STEP: f32 = 60.0;
    pub const FIELD_PAD_X: f32 = 2.0;
    /// `converter.marker`: width and height.
    pub const MARKER_W: f32 = 36.0;
    pub const MARKER_H: f32 = 3.0;
    /// The symbol's gap from the value.
    pub const SYMBOL_GAP: f32 = 8.0;
    /// `converter.unit` height, the room its label leaves for the arrow
    /// and the step past it.
    pub const UNIT_H: f32 = 34.0;
    pub const UNIT_ARROW: f32 = 44.0;
    pub const UNIT_STEP: f32 = 38.0;
    /// `converter.swap` (an icon button): its distance below, and the step
    /// past it.
    pub const SWAP_TOP: f32 = 2.0;
    pub const SWAP_STEP: f32 = 42.0;
    /// The space before the currency lines or the chips.
    pub const SECTION_GAP: f32 = 6.0;
    /// The currency ratio, timestamp and status lines' heights, and the
    /// steps past them.
    pub const RATIO_H: f32 = 22.0;
    pub const TIMESTAMP_H: f32 = 26.0;
    pub const TIMESTAMP_STEP: f32 = 28.0;
    pub const STATUS_H: f32 = 20.0;
    pub const STATUS_STEP: f32 = 22.0;
    /// The least height the page keeps above the narrow keypad, so that
    /// none of it scrolls: the two values, and `below` them the currency
    /// lines, or [`ABOUT_H`].
    pub const fn needed(below: f32) -> f32 {
        let units = 2.0 * (FIELD_STEP + UNIT_STEP) + SWAP_STEP;
        units + SECTION_GAP + below + BOTTOM_PAD + NARROW_GAP
    }
    /// The currency lines' height, with the `status` line or without it.
    pub const fn currency_h(status: bool) -> f32 {
        RATIO_H + TIMESTAMP_STEP + if status { STATUS_STEP } else { 0.0 }
    }
    /// The "Updating…" line's gap from the timestamp and its width; the
    /// refresh button's gap and width.
    pub const UPDATING_GAP: f32 = 10.0;
    pub const UPDATING_W: f32 = 120.0;
    pub const REFRESH_GAP: f32 = 6.0;
    pub const REFRESH_W: f32 = 116.0;
    /// `converter.caption` line height and its step.
    pub const CAPTION_H: f32 = 24.0;
    pub const CAPTION_STEP: f32 = 26.0;
    /// `converter.chip`: height, padding (twice) and the gaps.
    pub const CHIP_H: f32 = 28.0;
    pub const CHIP_PAD_X: f32 = 10.0;
    pub const CHIP_GAP: f32 = 6.0;
    pub const CHIP_ROW_STEP: f32 = 32.0;
    /// "About equal to" and one row of values: there is always room for it.
    pub const ABOUT_H: f32 = CAPTION_STEP + CHIP_H;
    /// The room left under the last thing.
    pub const BOTTOM_PAD: f32 = 6.0;
    /// The unit list popup: width at most, least height below it, height
    /// at most, its gap from the button and edge, and its padding.
    pub const LIST_MAX_W: f32 = 340.0;
    pub const LIST_EDGE: f32 = 8.0;
    pub const LIST_GAP: f32 = 4.0;
    pub const LIST_MIN_BELOW: f32 = 200.0;
    pub const LIST_MAX_H: f32 = 420.0;
    pub const LIST_PAD: f32 = 8.0;
    /// The search field's height and the list's padding below it.
    pub const SEARCH_H: f32 = 38.0;
    pub const LIST_INNER_PAD_Y: f32 = 4.0;
    /// A unit row's step (its height is `ROW_STEP - ROW_GAP`).
    pub const UNIT_ROW_STEP: f32 = 36.0;
    pub const UNIT_ROW_GAP: f32 = 2.0;
    /// A unit row's padding and the abbreviation's width.
    pub const UNIT_ROW_PAD_X: f32 = 10.0;
    pub const UNIT_ABBR_W: f32 = 70.0;
    /// "No matching units" line's height.
    pub const EMPTY_H: f32 = 40.0;
}

/// The graphing page.
pub mod graph {
    /// Graphing goes wide at this width.
    pub const WIDE: f32 = 760.0;
    /// `layout.graph.margin`: left and right, top and bottom.
    pub const MARGIN_X: f32 = 8.0;
    pub const MARGIN_Y: f32 = 4.0;
    /// `layout.graph.side_width`.
    pub const SIDE_W: f32 = 340.0;
    /// `layout.graph.gap`: between the side panel and the canvas.
    pub const GAP: f32 = 8.0;
    /// `layout.graph.pad_height`.
    pub const PAD_H: f32 = 214.0;
    /// The side panel's padding top and bottom.
    pub const SIDE_PAD_Y: f32 = 4.0;
    /// `graph.divider`'s width.
    pub const DIVIDER: f32 = 1.0;
    /// The keypad's room, less this, under the divider.
    pub const PAD_TRIM: f32 = 8.0;
    /// `keys.pad.gap`.
    pub const PAD_GAP: f32 = 3.0;
    /// An equation row: height, the swatch's box, its inset and top,
    /// its dot's radius and hidden alpha, the row's field top and
    /// height, the field's left, and the step past it.
    pub const ROW_H: f32 = 40.0;
    pub const SWATCH_BOX: f32 = 28.0;
    pub const SWATCH_X: f32 = 2.0;
    pub const SWATCH_Y: f32 = 6.0;
    pub const SWATCH_RADIUS: f32 = 9.0;
    pub const SWATCH_HIDDEN_ALPHA: f32 = 0.3;
    pub const SWATCH_HOVER_RADIUS: f32 = 14.0;
    pub const ROW_FIELD_X: f32 = 34.0;
    pub const ROW_FIELD_Y: f32 = 2.0;
    pub const ROW_FIELD_H: f32 = 36.0;
    pub const ROW_STEP: f32 = 42.0;
    /// The row's three buttons (`graph.row_button`): the width they
    /// share, each one's size and its top.
    pub const ROW_BUTTONS_W: f32 = 96.0;
    pub const ROW_BUTTON: f32 = 32.0;
    pub const ROW_BUTTON_Y: f32 = 2.0;
    /// The field's gap from the buttons.
    pub const ROW_FIELD_TRIM: f32 = 4.0;
    /// `graph.error`: its left, the room it leaves on the right, its
    /// height, and the step past it.
    pub const ERROR_X: f32 = 36.0;
    pub const ERROR_TRIM: f32 = 40.0;
    pub const ERROR_H: f32 = 18.0;
    pub const ERROR_UP: f32 = 2.0;
    /// `graph.add`: its top, height and step past it.
    pub const ADD_Y: f32 = 2.0;
    pub const ADD_H: f32 = 36.0;
    pub const ADD_STEP: f32 = 44.0;
    /// The variables: heading left, height and step; a row's height,
    /// name width and inset, the value box's width, its inset and the
    /// step past a row.
    pub const VARIABLES_X: f32 = 4.0;
    pub const VARIABLES_H: f32 = 26.0;
    pub const VARIABLES_STEP: f32 = 28.0;
    pub const VARIABLE_ROW_H: f32 = 36.0;
    pub const VARIABLE_NAME_W: f32 = 34.0;
    pub const VARIABLE_NAME_INSET: f32 = 6.0;
    pub const VARIABLE_VALUE_W: f32 = 84.0;
    pub const VARIABLE_FIELD_INSET: f32 = 2.0;
    pub const VARIABLE_STEP: f32 = 40.0;
    /// The analysis: header height and back button width, the title's
    /// inset, height and step, the lines' heights, the card's insets
    /// (left, top) and the steps between cards.
    pub const ANALYSIS_HEAD_H: f32 = 40.0;
    pub const ANALYSIS_BACK_W: f32 = 190.0;
    pub const ANALYSIS_TITLE_X: f32 = 6.0;
    pub const ANALYSIS_TITLE_H: f32 = 30.0;
    pub const ANALYSIS_TITLE_STEP: f32 = 36.0;
    pub const ANALYSIS_NOTE_H: f32 = 24.0;
    pub const ANALYSIS_NOTE_STEP: f32 = 28.0;
    pub const ANALYSIS_ERROR_STEP: f32 = 20.0;
    pub const ANALYSIS_CARD_X: f32 = 12.0;
    pub const ANALYSIS_CARD_TOP: f32 = 6.0;
    pub const ANALYSIS_CARD_TITLE_H: f32 = 20.0;
    pub const ANALYSIS_CARD_TITLE_STEP: f32 = 26.0;
    pub const ANALYSIS_VALUE_STEP: f32 = 22.0;
    pub const ANALYSIS_CARD_NOTE_STEP: f32 = 18.0;
    pub const ANALYSIS_CARD_BOTTOM: f32 = 8.0;
    pub const ANALYSIS_CARD_INSET: f32 = 4.0;
    pub const ANALYSIS_CARD_GAP: f32 = 6.0;
    pub const ANALYSIS_GRID_SHARE: f32 = 0.6;
    /// `graph.canvas.radius`.
    pub const CANVAS_RADIUS: f32 = 12.0;
    /// `graph.canvas.grid_minor` and `grid_major` alphas, dark and light.
    pub const GRID_MINOR_ALPHA: (f32, f32) = (0.05, 0.06);
    pub const GRID_MAJOR_ALPHA: (f32, f32) = (0.11, 0.13);
    /// A grid line's width.
    pub const GRID_WIDTH: f32 = 1.0;
    /// `graph.canvas.axis`: alpha and width.
    pub const AXIS_ALPHA: f32 = 0.55;
    pub const AXIS_WIDTH: f32 = 1.3;
    /// `graph.canvas.fill_opacity`.
    pub const FILL_OPACITY: f32 = 0.18;
    /// The same of a region that is a guess, times that: fainter, not darker.
    pub const GUESS_FILL: f32 = 0.6;
    /// The width of a line that is a guess, times that of one that is
    /// certain, and its least. (Of 2 pixels a little more than 1: tiny-skia
    /// draws a thinner one as a hairline, which takes it many times as long.)
    pub const GUESS_WIDTH: f32 = 0.55;
    pub const GUESS_WIDTH_LEAST: f32 = 0.8;
    /// The stripes over an area where a relation isn't known
    /// (`appcore::graph::Stripes`): from one to the next, how wide one is,
    /// its opacity, and that of the wash between them.
    pub const UNKNOWN_PERIOD: f32 = 8.0;
    pub const UNKNOWN_STRIPE: f32 = 1.25;
    pub const UNKNOWN_STRIPE_OPACITY: f32 = 0.7;
    pub const UNKNOWN_WASH_OPACITY: f32 = 0.05;
    /// `graph.canvas.trace.hair_opacity` and the hair's width.
    pub const HAIR_OPACITY: f32 = 0.45;
    pub const HAIR_WIDTH: f32 = 1.0;
    /// The trace dot's radius is the curve's plus this; the halo grows
    /// it by `TRACE_HALO_GROW` (`graph.canvas.trace.halo.grow`).
    pub const TRACE_DOT_ADD: f32 = 2.0;
    pub const TRACE_HALO_GROW: f32 = 1.5;
    /// The bubble: padding added to the text (twice), height, its
    /// distance from the point and from the canvas edge.
    pub const BUBBLE_PAD: f32 = 18.0;
    pub const BUBBLE_H: f32 = 28.0;
    pub const BUBBLE_OFFSET: f32 = 14.0;
    pub const BUBBLE_EDGE: f32 = 6.0;
    /// The key to what isn't certain of a graph (`appcore::graph::KeyLayout`),
    /// a bubble in the canvas's bottom left corner: a row's height, the
    /// bubble's padding above and below them, a sample's length and height,
    /// and what is between it and the next (or the words).
    pub const KEY_ROW: f32 = 20.0;
    pub const KEY_PAD_Y: f32 = 5.0;
    pub const KEY_SAMPLE: f32 = 24.0;
    pub const KEY_SAMPLE_H: f32 = 12.0;
    pub const KEY_GAP: f32 = 8.0;
    /// The most equations it has samples of, and how much of the canvas it
    /// may cover: it is left out of a smaller one.
    pub const KEY_EQUATIONS: usize = 4;
    pub const KEY_COVERS: f32 = 0.25;
    /// `graph.toolbar`: its distance from the canvas's right and top,
    /// width, padding left and top (the same below), the button's size
    /// and the step past it.
    pub const TOOLBAR_RIGHT: f32 = 46.0;
    pub const TOOLBAR_TOP: f32 = 8.0;
    pub const TOOLBAR_W: f32 = 38.0;
    pub const TOOLBAR_PAD_X: f32 = 2.0;
    pub const TOOLBAR_PAD_Y: f32 = 4.0;
    pub const TOOLBAR_BUTTON: f32 = 34.0;
    pub const TOOLBAR_STEP: f32 = 36.0;
    pub const TOOLBAR_BUTTONS: f32 = 7.0;
    pub const TOOLBAR_FILL_ALPHA: f32 = 0.94;
    /// The style popup: size, and its padding.
    pub const STYLE_POPUP: (f32, f32) = (264.0, 150.0);
    pub const STYLE_PAD: f32 = 12.0;
    /// The options popup: size.
    pub const OPTIONS_POPUP: (f32, f32) = (300.0, 300.0);
    pub const OPTIONS_PAD: f32 = 12.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Even at the least width, every box of "Add or subtract days" has
    /// room for three digits and its two buttons.
    #[test]
    fn an_offset_has_room_for_three_digits() {
        for window in (300..=400).chain([900]) {
            let row = window as f32 - 2.0 * date::MARGIN_X;
            let m = date::offsets(row);
            let cell = ((row - 2.0 * m.gap) / 3.0).floor();
            assert!(
                (24.0..=30.0).contains(&(m.step - 2.0 * m.step_inset)),
                "{window}"
            );
            assert!(
                cell - 2.0 * (m.step + m.field_inset + m.pad) >= date::OFFSET_NUMBER_W,
                "{window}"
            );
            if window >= 360 {
                assert_eq!((m.gap, m.step, m.field_inset), (10.0, 30.0, 2.0));
                assert_eq!(m.pad, if window < 394 { 4.0 } else { 10.0 });
            }
        }
    }

    /// Labels and icons have their own size on the keys of a new window, and
    /// on larger ones grow all in proportion, in whole pixels, to the most.
    #[test]
    fn labels_grow_with_their_keys() {
        use super::controls::{KEY_GROW, KEY_GROW_STEP, KeyGrowth};
        let sizes = |side| {
            let growth = KeyGrowth::new(side, 24.0, KEY_GROW, KEY_GROW_STEP);
            [growth.label(24.0), growth.label(17.0), growth.icon(24.0)]
        };
        assert_eq!(sizes(15.0), [24.0, 17.0, 24.0]);
        assert_eq!(sizes(85.0), [24.0, 17.0, 24.0]);
        assert_eq!(sizes(101.0), [28.0, 20.0, 28.0]);
        assert_eq!(sizes(1000.0), [38.0, 27.0, 38.0]);
        for side in 1..300 {
            let (small, large) = (sizes(side as f32), sizes(side as f32 + 1.0));
            assert!(small.iter().zip(large).all(|(s, l)| *s <= l), "{side}");
        }

        assert_eq!(KeyGrowth::new(200.0, 24.0, 1.0, 1.0).label(24.0), 24.0);
        // A step so small that a size has more of them than an f32 can count.
        assert_eq!(KeyGrowth::new(200.0, 24.0, 1.0, 5e-38).label(24.0), 24.0);
        let grown = KeyGrowth::new(200.0, 24.0, KEY_GROW, 5e-38).label(17.0);
        assert!((grown - 17.0 * KEY_GROW).abs() < 0.001, "{grown}");
        // A pixel font, sharp at whole multiples of 16.
        let pixels = |side| KeyGrowth::new(side, 32.0, KEY_GROW, 16.0);
        assert_eq!(pixels(170.0).label(32.0), 32.0);
        assert_eq!(pixels(180.0).label(32.0), 48.0);
        assert_eq!(pixels(180.0).label(20.0), 32.0);
    }

    /// Calculator.xaml:489-523's sizes, with our own least width.
    #[test]
    fn the_docked_layouts_are_upstreams() {
        use super::calc::{Docked, WIDE, docked};
        for (w, h, want) in [
            (WIDE - 1.0, 1400.0, None),
            (WIDE, 1400.0, Some(Docked::Wide)),
            (768.0, 1366.0, Some(Docked::Portrait)),
            (1024.0, 1366.0, Some(Docked::Large)),
            (1024.0, 768.0, Some(Docked::Large)),
            (1023.0, 768.0, Some(Docked::Wide)),
            (1024.0, 767.0, Some(Docked::Wide)),
        ] {
            assert_eq!(docked(w, h), want, "{w} x {h}");
        }
    }

    /// Only a binary number of more than 32 bits has two lines, 32 digits in
    /// the second; none is left out.
    #[test]
    fn a_long_binary_number_has_two_lines() {
        let nibbles = |n: usize| vec!["1011"; n].join(" ");
        let (first, second) = (nibbles(8), nibbles(8));
        let whole = nibbles(16);
        assert_eq!(text::halves(&whole), Some((&*first, &*second)));
        assert_eq!(text::halves(&nibbles(9)), Some(("1011", &*second)));
        for one_line in [
            &*nibbles(8),
            "1 777 777 777 777 777 777 773",
            "FFFF FFFF FFFF FFFB",
            "-9,223,372,036,854,775,808",
            "0",
        ] {
            assert_eq!(text::halves(one_line), None, "{one_line}");
        }
    }

    /// The six text styles of the theming reference, as DGMNB draws them.
    #[test]
    fn the_text_styles_are_the_references() {
        let all = [
            (text::BODY, 15.0, 400.0),
            (text::STRONG, 15.0, 600.0),
            (text::SMALL, 13.0, 400.0),
            (text::CAPTION, 12.0, 500.0),
            (text::KEY, 17.0, 400.0),
            (text::TITLE, 15.0, 600.0),
        ];
        for (style, size, weight) in all {
            assert_eq!(style, TextStyle::new(size, weight));
        }
    }
}
