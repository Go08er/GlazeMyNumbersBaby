//! Graphing calculator (upstream GraphingCalculator.xaml + EquationInputArea +
//! KeyGraphFeaturesPanel + GraphingSettings + GraphingNumPad).
//!
//! Laid out as DGMNB's page (`apps/dgmnb/src/graph.rs`): the equations
//! and the keypad on the left at `layout.graph.side_width`, a line between
//! them, the canvas beside; every part at the height and the distance
//! `appcore::metrics::graph` gives it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use adw::prelude::*;
use appcore::KeyPress;
use appcore::graph::{self as session, AngleUnit, SavedEquation};
use appcore::input::{self, GraphAction, Named};
use appcore::keys::{GRAPH_PAD, GRAPH_PAD_PLATES};
use appcore::metrics::{controls as ctl, graph as mg};
use appcore::modes::ViewMode;
use appcore::variable::{bound_shown, parse_bound};
use gmnb_theme::Style;
use gmnb_theme::types::{Rgba, Spacing, Value};
use graphing::{EquationId, Graph};
use gtk::{gdk, gio, glib};

use super::{Ctx, Page};
use crate::menu;
use crate::widgets::fit::{self, Align, FitLabel};
use crate::widgets::graph_view::GraphView;
use crate::widgets::icon::{PathIcon, paths};
use crate::widgets::width_bin::WidthBin;

struct Row {
    id: EquationId,
    root: gtk::Box,
    entry: gtk::Entry,
    swatch: gtk::Button,
    /// The swatch's dot, in the equation's colour.
    dot: gtk::Box,
    /// The dot's colour, reloaded on change (one provider per row).
    swatch_css: gtk::CssProvider,
    /// The colour picker's buttons, one per series colour; repainted with
    /// the swatch so they follow palette and theme changes.
    pickers: RefCell<Vec<(gtk::Button, gtk::CssProvider)>>,
    error: gtk::Label,
    /// Line color and style's button, whose popover its menu's item opens.
    style: gtk::MenuButton,
    /// Analysis's and removal's, which its menu has too.
    analyze: gtk::Button,
    remove: gtk::Button,
    /// What the row slides in and out in.
    revealer: gtk::Revealer,
    color: Cell<usize>,
    /// The field's text, waiting to be told to the graph ([`Deferred`]).
    edit: Deferred,
}

/// Runs an update once a toolkit operation is complete: on the next idle,
/// at high idle priority (after the events at hand, before GTK lays out and
/// draws the frame), however many times it is asked for meanwhile
/// (R17-M-03).
///
/// An equation field's text property can change several times in one
/// operation (GTK's own undo of a typed replacement reversed its deletion
/// and its insertion one after the other, each notified, with the field
/// empty in between; a program's insertion into a GtkText is notified
/// before the entry is). The graph is told once, of the text as it is when
/// the operation is over, so it draws no text that was only on the way.
/// The same holds for any operation made of steps (a paste, a drop, an
/// assistive technology's edit, an input method's commit), whatever it is.
struct Deferred {
    context: glib::MainContext,
    pending: Rc<Cell<bool>>,
}

impl Deferred {
    fn new(context: glib::MainContext) -> Self {
        Deferred {
            context,
            pending: Rc::default(),
        }
    }

    /// Runs `apply` on the next idle, unless a run is pending already:
    /// that one does it, as `apply` reads the state as it is then.
    fn ask(&self, apply: impl FnOnce() + 'static) {
        if self.pending.replace(true) {
            return;
        }
        let pending = self.pending.clone();
        let task = self
            .context
            .spawn_local_with_priority(glib::Priority::HIGH_IDLE, async move {
                if pending.replace(false) {
                    apply();
                }
            });
        // The handle isn't needed: dropped, it leaves the task to run.
        drop(task);
    }

    /// Whether a run was pending; it no longer is (its idle finds nothing
    /// to do), for the caller to do the update now, or not at all.
    fn take(&self) -> bool {
        self.pending.replace(false)
    }
}

/// A style provider for a swatch's colour, attached once and reloaded on
/// change (adding a new one each time would pile them up).
fn colour_provider(widget: &impl IsA<gtk::Widget>) -> gtk::CssProvider {
    let css = gtk::CssProvider::new();
    #[allow(deprecated)]
    widget
        .style_context()
        .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_USER + 5);
    css
}

/// A swatch dot in `c`, and the style's glow in it if it has one
/// (`graph.swatch.glow`). Written from typed values only.
fn load_colour(css: &gtk::CssProvider, c: Rgba, style: Option<&Style>) {
    use gmnb_theme::css;
    let rgb = css::color(c);
    let glow = match style.and_then(|s| s.parts("graph.swatch.glow")) {
        Some(g) => {
            let n = |k: &str| match g.get(k) {
                Some(Value::Number(n)) => *n as f32,
                _ => 0.0,
            };
            format!("0 0 {} {} {rgb}", css::px(n("blur")), css::px(n("spread")))
        }
        None => "none".to_string(),
    };
    css.load_from_string(&format!(
        "box.wc-swatch-dot {{ background-color: {rgb}; box-shadow: {glow}; }}"
    ));
}

/// The style's `layout.graph.margin`.
fn margin(style: &Style) -> Spacing {
    match style.get("layout.graph.margin") {
        Some(Value::Spacing(s)) => *s,
        _ => Spacing::default(),
    }
}

pub struct GraphingPage {
    ctx: Rc<Ctx>,
    graph: Rc<RefCell<Graph>>,
    root: WidthBin,
    split: gtk::Box,
    side: gtk::Box,
    view_stack: gtk::Stack,
    graph_view: GraphView,
    rows: RefCell<Vec<Rc<Row>>>,
    list: gtk::Box,
    vars_box: gtk::Box,
    vars_header: gtk::Label,
    /// The way back from an analysis to its equation.
    back: gtk::Button,
    analysis_title: gtk::Label,
    analysis_body: gtk::Box,
    side_stack: gtk::Stack,
    /// The keypad (upstream's GraphingNumPad).
    pad: gtk::Grid,
    /// The pad's labels (and whether each is a number key's), set in the
    /// style's key fonts.
    pad_labels: RefCell<Vec<(FitLabel, bool)>>,
    /// The icons the style sizes: each with the control it is in.
    icons: RefCell<Vec<(glib::WeakRef<PathIcon>, &'static str)>>,
    focused: RefCell<Option<glib::WeakRef<gtk::Entry>>>,
    mode_toggle: ModeToggle,
    next_color: Cell<usize>,
    wide: Cell<bool>,
    building: Cell<bool>,
    /// Bumped per analysis request; stale background results are dropped.
    analysis_seq: Cell<u64>,
    /// The equation the analysis panel describes.
    analysis_id: Cell<Option<EquationId>>,
    /// Cancels the running analysis when a newer one replaces it.
    analysis_cancel: RefCell<Option<Arc<AtomicBool>>>,
    /// Debounced re-analysis after an edit.
    reanalyze: RefCell<Option<glib::SourceId>>,
}

/// Re-analysis waits this long after the last edit.
const REANALYZE_AFTER: Duration = Duration::from_millis(150);

/// One of the canvas's toolbar buttons, or a row's: an icon button of
/// the style's (`graph.toolbar_button`, `graph.row_button`).
fn small_button(icon: &str, tip: &str, class: &str) -> (gtk::Button, PathIcon) {
    let icon = PathIcon::new(icon, ctl::ICON_BUTTON_ICON as i32);
    let b = gtk::Button::builder()
        .child(&icon)
        .tooltip_text(tip)
        .css_classes([class])
        .build();
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    (b, icon)
}

/// A button as [`small_button`]'s that is on or off, as `click` has it.
fn small_toggle(
    icon: &str,
    tip: &str,
    class: &str,
    click: impl Fn() + 'static,
) -> (gtk::ToggleButton, PathIcon) {
    let icon = PathIcon::new(icon, ctl::ICON_BUTTON_ICON as i32);
    let b = gtk::ToggleButton::builder()
        .child(&icon)
        .tooltip_text(tip)
        .css_classes([class])
        .build();
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b.connect_clicked(move |_| click());
    (b, icon)
}

/// What can be done to an equation, by its buttons and its menu, and to the
/// graph.
const ANALYZE: &str = "Analyze function";
const STYLE: &str = "Line color and style";
const REMOVE: &str = "Remove equation";
const COPY_IMAGE: &str = "Copy graph image";

/// The header's Equations and Graph switch in a narrow window: two round
/// icon buttons of the header, one of them on, as DGMNB's (`rbtn` with its
/// `on`), not a segmented control. To the keys it is one control, as
/// upstream's ToggleSwitch: Tab reaches the one that is on, and Space goes
/// over to the other, the focus with it.
#[derive(Clone)]
struct ModeToggle {
    equations: gtk::ToggleButton,
    graph: gtk::ToggleButton,
}

impl ModeToggle {
    fn new(hub: &crate::theme::Hub) -> Self {
        use crate::widgets::icon::icon_toggle;
        let equations = icon_toggle(paths::FUNCTION, "Equations");
        let graph = icon_toggle(paths::GRAPHING, "Graph");
        graph.set_group(Some(&equations));
        equations.set_active(true);
        for (b, other) in [(&equations, &graph), (&graph, &equations)] {
            crate::window::follow_icon(hub, b, "header.button");
            b.add_css_class(crate::window::SPACE_ONLY);
            b.bind_property("active", b, "focusable")
                .sync_create()
                .build();
            b.connect_clicked(|b| {
                b.grab_focus();
            });
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            // As Space comes up, as WinUI's ToggleSwitch: held, it repeats.
            let pressed = Rc::new(Cell::new(false));
            let down = pressed.clone();
            keys.connect_key_pressed(move |_, key, code, mods| {
                let space = crate::keymap::key_press(key, code, mods)
                    .is_some_and(|kp| input::selects_value(&kp));
                down.set(space);
                match space {
                    true => glib::Propagation::Stop,
                    false => glib::Propagation::Proceed,
                }
            });
            let other = other.downgrade();
            keys.connect_key_released(move |_, key, _, _| {
                if let (gdk::Key::space | gdk::Key::KP_Space, Some(other)) = (key, other.upgrade())
                    && pressed.take()
                {
                    other.set_active(true);
                    other.grab_focus();
                }
            });
            b.add_controller(keys);
        }
        Self { equations, graph }
    }

    fn widgets(&self) -> Vec<gtk::Widget> {
        vec![self.equations.clone().upcast(), self.graph.clone().upcast()]
    }

    fn set_visible(&self, visible: bool) {
        self.equations.set_visible(visible);
        self.graph.set_visible(visible);
    }

    /// "equations" or "graph".
    fn active_name(&self) -> &'static str {
        if self.graph.is_active() {
            "graph"
        } else {
            "equations"
        }
    }

    fn set_active_name(&self, name: Option<&str>) {
        match name {
            Some("graph") => self.graph.set_active(true),
            _ => self.equations.set_active(true),
        }
    }

    /// `f` is told the name of the one that is turned on.
    fn connect_active(&self, f: impl Fn(&'static str) + Clone + 'static) {
        for (button, name) in [(&self.equations, "equations"), (&self.graph, "graph")] {
            let f = f.clone();
            button.connect_toggled(move |b| {
                if b.is_active() {
                    f(name);
                }
            });
        }
    }
}

/// Shows a row that slides open whole. Opened anew without a duration, it is
/// there at once; but the slide begun goes on with the next frame, from
/// nothing, so it is begun again from where the row is now: open.
fn end_slide(row: &gtk::Revealer) {
    for ms in [0, row.transition_duration()] {
        row.set_transition_duration(ms);
        row.set_reveal_child(false);
        row.set_reveal_child(true);
    }
}

impl GraphingPage {
    pub fn new(ctx: Rc<Ctx>) -> Rc<Self> {
        let graph = Rc::new(RefCell::new(Graph::new()));
        let verified = ctx.store.data.borrow().verify_graph;
        graph.borrow_mut().set_quick_plot(!verified);
        let graph_view = GraphView::default();
        graph_view.set_graph(graph.clone());
        graph_view.set_hexpand(true);
        graph_view.set_vexpand(true);

        // Graph toolbar overlay: DGMNB's seven 34 px buttons, 2 apart.
        let tool = "wc-tool-button";
        let mut icons: Vec<(PathIcon, &'static str)> = Vec::new();
        let (zoom_in, i) = small_button(paths::ZOOM_IN, "Zoom in (Ctrl+Plus)", tool);
        icons.push((i, "graph.toolbar_button"));
        let (zoom_out, i) = small_button(paths::ZOOM_OUT, "Zoom out (Ctrl+Minus)", tool);
        icons.push((i, "graph.toolbar_button"));
        let gv = graph_view.clone();
        let (manual, i) = small_toggle(paths::ZOOM_FIT, "Manual view (Ctrl+0)", tool, move || {
            gv.toggle_fit()
        });
        icons.push((i, "graph.toolbar_button"));
        let gv = graph_view.clone();
        let (trace_btn, i) = small_toggle(paths::TRACE, "Trace", tool, move || {
            gv.set_trace(!gv.is_tracing())
        });
        // A click leaves the focus on the graph: taken from it, the focus
        // would end the trace first, and the click start it again.
        trace_btn.set_focus_on_click(false);
        icons.push((i, "graph.toolbar_button"));
        let gv = graph_view.clone();
        let (verify, i) = small_toggle(paths::VERIFY, paths::CHECK_GRAPHS, tool, move || {
            gv.toggle_verification()
        });
        let describe = |button: &gtk::ToggleButton| {
            button.set_tooltip_text(Some(paths::verification_tip(button.is_active())));
            button.update_property(&[
                gtk::accessible::Property::Label(paths::CHECK_GRAPHS),
                gtk::accessible::Property::Description(paths::VERIFICATION_HELP),
            ]);
        };
        verify.set_active(verified);
        describe(&verify);
        verify.connect_toggled(describe);
        verify.add_css_class("wc-graph-verify");
        icons.push((i, "graph.toolbar_button"));
        let (copy, i) = small_button(paths::COPY, COPY_IMAGE, tool);
        icons.push((i, "graph.toolbar_button"));
        let settings_icon = PathIcon::new(paths::SLIDERS, ctl::ICON_BUTTON_ICON as i32);
        let settings = gtk::MenuButton::builder()
            .child(&settings_icon)
            .tooltip_text("Graph options")
            .css_classes([tool])
            .build();
        icons.push((settings_icon, "graph.toolbar_button"));
        crate::a11y::name_menu_button(&settings, "Graph options");
        let tools = gtk::Box::new(
            gtk::Orientation::Vertical,
            (mg::TOOLBAR_STEP - mg::TOOLBAR_BUTTON) as i32,
        );
        tools.add_css_class("wc-graph-tools");
        for w in [
            zoom_in.upcast_ref::<gtk::Widget>(),
            zoom_out.upcast_ref(),
            manual.upcast_ref(),
            trace_btn.upcast_ref(),
            verify.upcast_ref(),
            copy.upcast_ref(),
            settings.upcast_ref(),
        ] {
            tools.append(w);
        }
        tools.set_halign(gtk::Align::End);
        tools.set_valign(gtk::Align::Start);
        tools.set_margin_top(mg::TOOLBAR_TOP as i32);
        tools.set_margin_end((mg::TOOLBAR_RIGHT - mg::TOOLBAR_W) as i32);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&graph_view));
        overlay.add_overlay(&tools);

        // Equations list: DGMNB's 40 px rows, 2 apart.
        let list = gtk::Box::new(
            gtk::Orientation::Vertical,
            (mg::ROW_STEP - mg::ROW_H) as i32,
        );
        // "+  Enter an expression", set as DGMNB sets it, read without
        // its "+".
        let add_text = FitLabel::drawn();
        add_text.set_text("+  Enter an expression");
        add_text.set_align(Align::Center);
        fit::follow(
            &add_text,
            "graph.add",
            appcore::metrics::text::BUTTON_MIN_SIZE,
            Some("window.text_halo"),
        );
        let add = gtk::Button::builder()
            .child(&add_text)
            .css_classes(["wc-add-eq"])
            .build();
        crate::a11y::name_button(&add, "Enter an expression");
        add.set_size_request(-1, mg::ADD_H as i32);
        add.set_margin_top((mg::ROW_STEP - mg::ROW_H + mg::ADD_Y) as i32);
        add.set_margin_bottom((mg::ADD_STEP - mg::ADD_Y - mg::ADD_H) as i32);
        let vars_header = gtk::Label::new(Some("Variables"));
        vars_header.add_css_class("wc-var-header");
        vars_header.set_xalign(0.0);
        vars_header.set_visible(false);
        vars_header.set_size_request(-1, mg::VARIABLES_H as i32);
        vars_header.set_margin_start(mg::VARIABLES_X as i32);
        vars_header.set_margin_bottom((mg::VARIABLES_STEP - mg::VARIABLES_H) as i32);
        let vars_box = gtk::Box::new(
            gtk::Orientation::Vertical,
            (mg::VARIABLE_STEP - mg::VARIABLE_ROW_H) as i32,
        );
        let eq_col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        eq_col.add_css_class("wc-plain");
        eq_col.set_valign(gtk::Align::Start);
        eq_col.append(&list);
        eq_col.append(&add);
        eq_col.append(&vars_header);
        eq_col.append(&vars_box);
        let eq_scroll = crate::window::scroller(&ctx.hub, &eq_col);

        // Function analysis view.
        let back = gtk::Button::builder()
            .css_classes(["flat", "wc-back"])
            .halign(gtk::Align::Start)
            .build();
        let bb = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        // It points to where the equations were: back, as it is read.
        let chevron = match bb.direction() {
            gtk::TextDirection::Rtl => paths::CHEVRON_RIGHT,
            _ => paths::CHEVRON_LEFT,
        };
        bb.append(&PathIcon::new(chevron, 16));
        bb.append(&gtk::Label::new(Some("Function analysis")));
        back.set_child(Some(&bb));
        let analysis_title = gtk::Label::new(None);
        analysis_title.add_css_class("wc-analysis-title");
        wrap_left_to_right(&analysis_title);
        // Clear of the scroll bar, which is at the window's end: the label's
        // own is on the right in every language.
        let title_beside_bar = adw::Bin::builder()
            .child(&analysis_title)
            .margin_end(8)
            .build();
        let analysis_body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let an_col = gtk::Box::new(gtk::Orientation::Vertical, 8);
        // Its text lies straight on the page, as the equations' does.
        an_col.add_css_class("wc-plain");
        an_col.set_valign(gtk::Align::Start);
        an_col.append(&back);
        an_col.append(&title_beside_bar);
        an_col.append(&analysis_body);
        let an_scroll = crate::window::scroller(&ctx.hub, &an_col);

        let side_stack = gtk::Stack::new();
        side_stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
        side_stack.set_transition_duration(240);
        side_stack.add_named(&eq_scroll, Some("equations"));
        side_stack.add_named(&an_scroll, Some("analysis"));

        // Keypad, under a line (`graph.divider`).
        let pad = gtk::Grid::builder()
            .column_homogeneous(true)
            .row_homogeneous(true)
            .build();
        pad.add_css_class("wc-graph-pad");
        // As the calculator's keypads: 7 8 9 in every language.
        pad.set_direction(gtk::TextDirection::Ltr);
        pad.set_size_request(-1, (mg::PAD_H - mg::PAD_TRIM) as i32);
        pad.set_margin_top((mg::PAD_TRIM - mg::DIVIDER) as i32);
        let divider = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        divider.add_css_class("wc-graph-divider");
        divider.set_size_request(-1, mg::DIVIDER as i32);

        let side = gtk::Box::new(gtk::Orientation::Vertical, 0);
        side.add_css_class("wc-graph-side");
        side.set_margin_top(mg::SIDE_PAD_Y as i32);
        side.set_margin_bottom(mg::SIDE_PAD_Y as i32);
        side_stack.set_vexpand(true);
        side.append(&side_stack);
        side.append(&divider);
        side.append(&pad);

        let view_stack = gtk::Stack::new();
        view_stack.set_transition_type(gtk::StackTransitionType::Crossfade);
        view_stack.set_vexpand(true);
        view_stack.set_hexpand(true);

        let split = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        split.append(&view_stack);

        let mode_toggle = ModeToggle::new(&ctx.hub);

        let root = WidthBin::new(&split);
        let page = Rc::new(GraphingPage {
            ctx: ctx.clone(),
            graph: graph.clone(),
            root: root.clone(),
            split: split.clone(),
            side: side.clone(),
            view_stack: view_stack.clone(),
            graph_view: graph_view.clone(),
            rows: RefCell::default(),
            list,
            vars_box,
            vars_header,
            back: back.clone(),
            analysis_title,
            analysis_body,
            side_stack: side_stack.clone(),
            pad: pad.clone(),
            pad_labels: RefCell::default(),
            icons: RefCell::new(icons.iter().map(|(i, p)| (i.downgrade(), *p)).collect()),
            focused: RefCell::new(None),
            mode_toggle: mode_toggle.clone(),
            next_color: Cell::new(0),
            wide: Cell::new(false),
            building: Cell::new(false),
            analysis_seq: Cell::new(0),
            analysis_id: Cell::new(None),
            analysis_cancel: RefCell::new(None),
            reanalyze: RefCell::new(None),
        });
        view_stack.add_named(&side, Some("equations"));
        view_stack.add_named(&overlay, Some("graph"));
        page.build_pad(&pad);
        settings.set_popover(Some(&page.settings_popover(&settings)));

        {
            let weak = Rc::downgrade(&page);
            let (split, side_stack, view_stack, pad) = (
                split.clone(),
                side_stack.clone(),
                view_stack.clone(),
                pad.clone(),
            );
            ctx.hub.subscribe_style(&page.graph_view, move |gv, style| {
                let Some(p) = weak.upgrade() else { return };
                gv.set_style(style);
                // The keypad's room, less the line above it.
                let room = style.number("layout.graph.pad_height") - mg::PAD_TRIM;
                pad.set_size_request(-1, room.round().max(0.0) as i32);
                for r in p.rows.borrow().iter() {
                    p.paint_swatch(r);
                    gv.set_color(r.id, series(style, r.color.get()));
                }
                let m = margin(style);
                split.set_margin_top(m.top.round() as i32);
                split.set_margin_end(m.right.round() as i32);
                split.set_margin_bottom(m.bottom.round() as i32);
                split.set_margin_start(m.left.round() as i32);
                split.set_spacing(style.number("layout.graph.gap").round() as i32);
                if p.wide.get() {
                    p.side
                        .set_width_request(style.number("layout.graph.side_width").round() as i32);
                }
                let gap = match style.part("keys.pad", "gap") {
                    Some(Value::Number(n)) => *n as u32,
                    _ => 0,
                };
                // The pad's keys in their classes' fonts unless the theme
                // gives one (anything but the base's).
                let pad_font = match (style.part("keys.pad", "font"), style.control("keys.func")) {
                    (Some(Value::Font(f)), Some(func)) if *f != func.font => Some(f),
                    _ => None,
                };
                p.pad.set_row_spacing(gap);
                p.pad.set_column_spacing(gap);
                let font = |number: bool| {
                    let own = style
                        .control(if number { "keys.number" } else { "keys.func" })
                        .map(|c| c.font.clone());
                    pad_font.cloned().or(own)
                };
                for (label, number) in p.pad_labels.borrow().iter() {
                    if let Some(f) = font(*number) {
                        label.set_font(&f, 1.0);
                    }
                }
                side_stack
                    .set_transition_duration(style.number("motion.graph_side").round() as u32);
                view_stack
                    .set_transition_duration(style.number("motion.graph_view").round() as u32);
                p.icons
                    .borrow_mut()
                    .retain(|(icon, _)| icon.upgrade().is_some());
                for (icon, path) in p.icons.borrow().iter() {
                    if let (Some(icon), Some(i)) =
                        (icon.upgrade(), style.control(path).map(|c| c.icon))
                    {
                        icon.set_style(i.size, i.stroke.unwrap_or(style.icon_stroke(i.size)));
                    }
                }
            });
        }
        {
            let gv = graph_view.clone();
            zoom_in.connect_clicked(move |_| gv.zoom_in());
            let gv = graph_view.clone();
            zoom_out.connect_clicked(move |_| gv.zoom_out());
            let (gv, m, t) = (
                graph_view.downgrade(),
                manual.downgrade(),
                trace_btn.downgrade(),
            );
            let show_mode = move || {
                if let (Some(gv), Some(m), Some(t)) = (gv.upgrade(), m.upgrade(), t.upgrade()) {
                    m.set_active(gv.is_manual());
                    t.set_active(gv.is_tracing());
                }
            };
            show_mode();
            graph_view.connect_mode(show_mode);
            let weak = Rc::downgrade(&page);
            let copy_image = move || {
                if let Some(p) = weak.upgrade() {
                    p.copy_image();
                }
            };
            let item: Rc<dyn Fn()> = Rc::new(copy_image.clone());
            copy.connect_clicked(move |_| copy_image());
            menu::attach(&graph_view, move |_| vec![(COPY_IMAGE, Some(item.clone()))]);
        }
        {
            // Escape ends the trace on its button (ActiveTracing_KeyUp,
            // GraphingCalculator.xaml.cs:631-638).
            let keys = gtk::EventControllerKey::new();
            let (weak, trace_btn) = (Rc::downgrade(&page), trace_btn.downgrade());
            keys.connect_key_pressed(move |_, key, code, mods| {
                let escape = crate::keymap::key_press(key, code, mods)
                    .is_some_and(|kp| kp.is(Named::Escape));
                match (weak.upgrade(), trace_btn.upgrade()) {
                    (Some(p), Some(button)) if escape && p.graph_view.is_tracing() => {
                        button.grab_focus();
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            });
            graph_view.add_controller(keys);
        }
        {
            // A new equation that slides open has the focus before it is
            // shown, and GTK drops a key on the way to what isn't shown: one
            // typed straight after Enter shows it at once.
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            keys.connect_key_pressed(|keys, _, _, _| {
                let focus = keys.widget().and_then(|list| list.root()?.focus());
                let row = focus
                    .filter(|field| !field.is_mapped())
                    .and_then(|field| field.ancestor(gtk::Revealer::static_type()));
                if let Some(row) = row.and_downcast::<gtk::Revealer>() {
                    end_slide(&row);
                }
                glib::Propagation::Proceed
            });
            page.list.add_controller(keys);
        }
        {
            let weak = Rc::downgrade(&page);
            add.connect_clicked(move |_| {
                if let Some(p) = weak.upgrade()
                    && let Some(row) = p.add_equation("")
                {
                    row.entry.grab_focus();
                }
            });
            // Weak: the button lives inside the page it switches.
            let weak = Rc::downgrade(&page);
            back.connect_clicked(move |_| {
                if let Some(p) = weak.upgrade() {
                    p.close_analysis();
                }
            });
        }
        {
            let vs = view_stack.clone();
            mode_toggle.connect_active(move |name| vs.set_visible_child_name(name));
        }
        {
            let weak = Rc::downgrade(&page);
            root.connect_width(move |w| {
                if let Some(p) = weak.upgrade() {
                    p.set_wide(w as f32 >= mg::WIDE);
                }
            });
        }

        {
            let weak = Rc::downgrade(&page);
            ctx.precision.follow(move |p| {
                if let Some(page) = weak.upgrade() {
                    page.set_number_precision(p);
                }
            });
        }
        page.set_number_precision(ctx.precision.get());
        page.restore();
        page
    }

    fn copy_image(&self) {
        if let (Some(tex), Some(display)) = (self.graph_view.to_texture(), gdk::Display::default())
        {
            display.clipboard().set_texture(&tex);
            self.ctx.toast("Graph copied to clipboard");
        }
    }

    /// Rounds each number typed in an equation to `p` (Settings' "Number
    /// precision"), then shows the equations as read afresh.
    fn set_number_precision(self: &Rc<Self>, p: appcore::graph::NumberPrecision) {
        self.graph.borrow_mut().set_literal_digits(p.digits());
        self.equations_reread();
    }

    /// The graph read every equation afresh (Number precision, the trig
    /// unit): each row's error, the variables, the plot and the analysis
    /// follow, as after an edit (R14-M-01). A row's error can come or go
    /// with no edit (14 digits make `1.0000000000000001-1` zero), and with
    /// it the variables the graph lists (`Graph::refresh` keeps a slider
    /// for an equation not drawn for now and lists it again as it was).
    fn equations_reread(self: &Rc<Self>) {
        let ids: Vec<EquationId> = self.rows.borrow().iter().map(|r| r.id).collect();
        for id in ids {
            self.show_error(id);
        }
        self.graph_view.invalidate();
        self.sync_variables();
        self.analysis_inputs_changed();
    }

    fn set_wide(&self, wide: bool) {
        if self.wide.replace(wide) == wide && self.side.parent().is_some() {
            return;
        }
        // Wide: equations panel and graph side by side. Narrow: a toggle.
        if let Some(parent) = self.side.parent() {
            if parent == *self.view_stack.upcast_ref::<gtk::Widget>() {
                self.view_stack.remove(&self.side);
            } else if let Some(b) = parent.downcast_ref::<gtk::Box>() {
                b.remove(&self.side);
            }
        }
        if wide {
            let width = self.ctx.hub.style().number("layout.graph.side_width");
            self.side.set_width_request(width.round() as i32);
            self.side.set_hexpand(false);
            self.split.prepend(&self.side);
            self.view_stack.set_visible_child_name("graph");
            self.mode_toggle.set_visible(false);
        } else {
            self.side.set_width_request(-1);
            self.view_stack.add_named(&self.side, Some("equations"));
            self.view_stack
                .set_visible_child_name(self.mode_toggle.active_name());
            self.mode_toggle.set_visible(true);
        }
    }

    fn build_pad(self: &Rc<Self>, pad: &gtk::Grid) {
        let plates = GRAPH_PAD_PLATES.map(|p| {
            let plate = crate::widgets::plate::widget(&p, true);
            pad.attach(&plate, p.col, p.row, p.cols, p.rows);
            (p, plate)
        });
        for (r, row) in GRAPH_PAD.iter().enumerate() {
            for (c, (label, insert)) in row.iter().enumerate() {
                // DGMNB's key: its label set with the capitals centred,
                // shrunk to the key's width less 8 (a FitLabel), or its
                // icon.
                let b = crate::widgets::plate::button(&plates, r as i32, c as i32);
                // A digit or the point is a number key, the rest function
                // keys: to the stylesheet, and to a theme told of a press.
                let number = label.chars().all(|ch| ch.is_ascii_digit() || ch == '.');
                let kind = if number {
                    crate::layers::KeyKind::Number
                } else {
                    crate::layers::KeyKind::Func
                };
                if *label == "⌫" {
                    let icon = PathIcon::new(paths::BACKSPACE, ctl::KEY_ICON as i32);
                    icon.set_loose(true);
                    b.set_child(Some(&icon));
                    self.icons
                        .borrow_mut()
                        .push((icon.downgrade(), "keys.func"));
                } else {
                    let text = FitLabel::drawn();
                    text.set_text(label);
                    // As the calculator's keys: "(" isn't mirrored.
                    text.set_direction(gtk::TextDirection::Ltr);
                    text.set_align(Align::Center);
                    // As the calculator's keys: a key may be smaller than
                    // its label (the least window is 300 × 400).
                    text.set_loose(true);
                    let inset = (ctl::KEY_LABEL_MARGIN / 2.0) as i32;
                    text.set_margin_start(inset);
                    text.set_margin_end(inset);
                    b.set_child(Some(&text));
                    // About DGMNB's cell middle, not the toolkit's
                    // rounded allocation's.
                    text.set_cell(pad, &b, (GRAPH_PAD.len(), row.len()), (r, c));
                    self.pad_labels.borrow_mut().push((text, number));
                }
                crate::a11y::name_button(&b, appcore::keys::graph_pad_name(label));
                b.add_css_class("wc-key");
                b.add_css_class(if number { "wc-num" } else { "wc-fn" });
                b.add_css_class("wc-pad-key");
                // Not focused by a click, unlike the calculator's keys: it
                // types into the equation, which keeps the focus
                // (upstream's GraphingNumPad keys can't take it at all).
                b.set_focus_on_click(false);
                let weak = Rc::downgrade(self);
                let insert = insert.to_string();
                // Its backspace does what the calculator's does.
                let action = (*label == "⌫").then_some(crate::layers::Action::Backspace);
                b.connect_clicked(move |b| {
                    if let Some(p) = weak.upgrade() {
                        p.insert_text(&insert);
                        p.ctx.hub.layers().unnumbered_key_pressed(b, kind, action);
                    }
                });
                pad.attach(&b, c as i32, r as i32, 1, 1);
            }
        }
    }

    /// Type into the focused equation (or a new one), replacing its selection.
    fn insert_text(self: &Rc<Self>, text: &str) {
        let focused = self.focused.borrow().as_ref().and_then(|w| w.upgrade());
        // Only a live row's entry: a removed one stays mapped while it
        // animates away.
        let live = |e: &gtk::Entry| self.rows.borrow().iter().any(|r| &r.entry == e);
        let entry = match focused {
            Some(e) if e.is_mapped() && live(&e) => e,
            _ => {
                // End the rows borrow before add_equation needs it mutably.
                let last = self.rows.borrow().last().map(|r| r.entry.clone());
                let e = match last {
                    Some(e) => e,
                    None => match self.add_equation("") {
                        Some(r) => r.entry.clone(),
                        None => return,
                    },
                };
                // Never focused: type at the end, not before existing text.
                e.set_position(-1);
                e
            }
        };
        let Some(field) = entry.delegate().and_downcast::<gtk::Text>() else {
            return;
        };
        {
            // The keypad edits like the field's own keys: replace the
            // selection, retain undo, and notify only the final text (as
            // bounded field paste does, R16-M-02 / R17-M-03).
            let _one_edit = field.freeze_notify();
            if text == "\u{8}" {
                field.emit_backspace();
            } else {
                crate::paste::replace_selection(&field, text);
            }
        }
        entry.grab_focus_without_selecting();
    }

    /// Paint a row's swatch and its colour picker in the style's graph
    /// colours.
    fn paint_swatch(&self, row: &Row) {
        let style = self.ctx.hub.style();
        let c = &style.tokens.colors.series;
        let size = style.number("graph.swatch.size").round() as i32;
        row.dot.set_size_request(size, size);
        load_colour(&row.swatch_css, c[row.color.get() % c.len()], Some(&style));
        for (i, (button, css)) in row.pickers.borrow().iter().enumerate() {
            load_colour(css, c[i % c.len()], None);
            let checked = if i == row.color.get() {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            };
            button.update_state(&[gtk::accessible::State::Checked(checked)]);
        }
    }

    /// Draws or hides an equation: the show/hide toggle.
    fn set_drawn(self: &Rc<Self>, id: EquationId, on: bool) {
        self.graph.borrow_mut().set_line_enabled(id, on);
        if let Some(row) = self.rows.borrow().iter().find(|r| r.id == id) {
            self.show_drawn(row);
        }
        // A hidden equation's variables aren't listed (kept, as they were,
        // for when it is shown).
        self.sync_variables();
        self.graph_view.invalidate();
        if on {
            self.graph_view.animate_draw(id);
        }
    }

    /// Shows whether a row's equation is drawn, as the graph has it (a
    /// toggle, an edit, a restored session): its swatch full or faded,
    /// and, to assistive technology, a toggle button pressed while the
    /// equation is drawn, as in DGMNB (R15-L-03).
    fn show_drawn(&self, row: &Row) {
        let on = self.graph.borrow().is_line_enabled(row.id);
        let hidden = f64::from(self.ctx.hub.style().number("graph.swatch.hidden_opacity"));
        row.dot.set_opacity(if on { 1.0 } else { hidden });
        let pressed = if on {
            gtk::AccessibleTristate::True
        } else {
            gtk::AccessibleTristate::False
        };
        row.swatch
            .update_state(&[gtk::accessible::State::Pressed(pressed)]);
    }

    fn add_equation(self: &Rc<Self>, text: &str) -> Option<Rc<Row>> {
        if self.graph.borrow().len() >= session::MAX_EQUATIONS {
            self.ctx.toast("You can graph up to 14 equations");
            return None;
        }
        let text = session::clamp_text(text);
        let id = self.graph.borrow_mut().add_equation(text);
        let color = self.next_color.get();
        self.next_color.set(color + 1);

        // A toggle for assistive technology: pressed while the equation
        // is drawn (show_drawn).
        // DGMNB's swatch: a dot in the equation's colour in a 28 px round
        // button, 2 in from the row's start and 6 down.
        let dot = gtk::Box::builder()
            .css_classes(["wc-swatch-dot"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let swatch = gtk::Button::builder()
            .child(&dot)
            .css_classes(["wc-swatch"])
            .tooltip_text("Show or hide")
            .accessible_role(gtk::AccessibleRole::ToggleButton)
            .valign(gtk::Align::Start)
            .build();
        let box_side = mg::SWATCH_BOX as i32;
        swatch.set_size_request(box_side, box_side);
        swatch.set_margin_start(mg::SWATCH_X as i32);
        swatch.set_margin_top((mg::SWATCH_Y - mg::ROW_FIELD_Y) as i32);
        swatch.update_property(&[gtk::accessible::Property::Label("Show or hide")]);
        let entry = gtk::Entry::builder()
            // Plenty for any real equation; also bounds parse/compile work.
            .max_length(session::MAX_EQUATION_CHARS as i32)
            .text(text)
            .placeholder_text("Enter an expression")
            .hexpand(true)
            .css_classes(["wc-eq-entry"])
            .build();
        entry.update_property(&[gtk::accessible::Property::Label("Equation")]);
        // The field: 34 in from the row's start, 4 short of the buttons.
        entry.set_width_chars(1);
        entry.set_margin_start((mg::ROW_FIELD_X - mg::SWATCH_X - mg::SWATCH_BOX) as i32);
        entry.set_margin_end(mg::ROW_FIELD_TRIM as i32);
        entry.set_size_request(-1, mg::ROW_FIELD_H as i32);
        entry.set_valign(gtk::Align::Start);
        let row_button = "wc-row-button";
        let (analyze, analyze_icon) = small_button(paths::FUNCTION, ANALYZE, row_button);
        let (remove, remove_icon) = small_button(paths::CLOSE, REMOVE, row_button);
        let style_icon = PathIcon::new(paths::CHEVRON_DOWN, ctl::ICON_BUTTON_ICON as i32);
        let style = gtk::MenuButton::builder()
            .child(&style_icon)
            .tooltip_text(STYLE)
            .css_classes([row_button])
            .build();
        crate::a11y::name_menu_button(&style, STYLE);
        // Tab goes from field to field: the buttons are the keyboard's in
        // the field's menu, as upstream's (IsTabStop="False",
        // EquationInputArea.xaml). (The menu button's focus is its inner
        // toggle's.)
        analyze.set_focusable(false);
        remove.set_focusable(false);
        if let Some(toggle) = style.first_child() {
            toggle.set_focusable(false);
        }
        let act = self.on_equation(id, Self::analyze);
        analyze.connect_clicked(move |_| act());
        let act = self.on_equation(id, Self::remove_equation);
        remove.connect_clicked(move |_| act());
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        buttons.set_valign(gtk::Align::Start);
        buttons.set_margin_top(mg::ROW_BUTTON_Y as i32);
        let side = mg::ROW_BUTTON as i32;
        for w in [
            style.upcast_ref::<gtk::Widget>(),
            analyze.upcast_ref(),
            remove.upcast_ref(),
        ] {
            w.set_size_request(side, side);
            buttons.append(w);
        }
        {
            let style_now = self.ctx.hub.style();
            let mut icons = self.icons.borrow_mut();
            for i in [style_icon, analyze_icon, remove_icon] {
                if let Some(c) = style_now.control("graph.row_button").map(|c| c.icon) {
                    i.set_style(c.size, c.stroke.unwrap_or(style_now.icon_stroke(c.size)));
                }
                icons.push((i.downgrade(), "graph.row_button"));
            }
        }
        // At rest its text is set as DGMNB's field sets it (fit.rs
        // `rest_line`); the entry's own shows while it has the focus.
        let rest = entry.delegate().and_downcast::<gtk::Text>().map(|text| {
            // At the left, where the line is, and so the toolkit's own hint
            // (a label in the text), which shows with the focus.
            fit::read_left_to_right(&text);
            let hint = text.first_child();
            if let Some(hint) = hint.filter(|c| c.css_name() == "placeholder") {
                fit::read_left_to_right(&hint);
            }
            let rest = fit::rest_line(
                &entry,
                &entry,
                &text,
                "Enter an expression",
                || appcore::metrics::controls::FIELD_PAD_X,
                "wc-eq-rest",
            );
            fit::follow(&rest.line, "graph.entry", 1.0, None);
            rest.overlay
        });
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        line.set_size_request(-1, mg::ROW_FIELD_H as i32);
        line.append(&swatch);
        match &rest {
            Some(rest) => line.append(rest),
            None => line.append(&entry),
        }
        line.append(&buttons);
        let error = gtk::Label::new(None);
        error.add_css_class("wc-eq-error");
        error.set_xalign(0.0);
        error.set_ellipsize(gtk::pango::EllipsizeMode::End);
        error.set_visible(false);
        error.set_size_request(-1, mg::ERROR_H as i32);
        error.set_margin_start(mg::ERROR_X as i32);
        error.set_margin_end((mg::ERROR_TRIM - mg::ERROR_X) as i32);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("wc-eq-row");
        root.append(&line);
        // The error line under the row (DGMNB's: no padding between).
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        outer.append(&root);
        outer.append(&error);
        let style_now = self.ctx.hub.style();
        let revealer = gtk::Revealer::builder()
            .child(&outer)
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(style_now.number("motion.equation_row").round() as u32)
            .build();
        let swatch_css = colour_provider(&dot);
        let row = Rc::new(Row {
            id,
            root: root.clone(),
            entry: entry.clone(),
            swatch: swatch.clone(),
            dot,
            swatch_css,
            pickers: RefCell::default(),
            error,
            style: style.clone(),
            analyze,
            remove,
            revealer: revealer.clone(),
            color: Cell::new(color),
            edit: Deferred::new(glib::MainContext::default()),
        });
        // Undo from appcore's history, not GtkText's (R20-M-04, R20-M-05).
        let undo = crate::undo::attach(&entry);
        let weak = Rc::downgrade(self);
        menu::attach(&entry, move |entry| {
            let mut items = menu::editing(entry, undo.can_undo());
            if let Some(p) = weak.upgrade() {
                let can = p.can(id);
                items.extend([
                    (
                        ANALYZE,
                        can.analyze.then(|| p.on_equation(id, Self::analyze)),
                    ),
                    (
                        STYLE,
                        can.style.then(|| p.on_equation(id, Self::choose_style)),
                    ),
                    (
                        REMOVE,
                        can.remove.then(|| p.on_equation(id, Self::remove_equation)),
                    ),
                ]);
            }
            items
        });
        style.set_popover(Some(&self.style_popover(&row)));
        self.paint_swatch(&row);
        self.show_drawn(&row);
        self.graph_view.set_color(id, series(&style_now, color));
        self.list.append(&revealer);
        revealer.set_reveal_child(true);
        self.rows.borrow_mut().push(row.clone());
        self.sync_actions();

        // The text once each operation is over, not each step of it
        // (Deferred): the graph never draws a text that was only on the way
        // (the empty field in the middle of an assistive technology's
        // SetTextContents). A slider the text stops using for a while, as
        // typing over it does, is remembered (Graph::refresh).
        let weak = Rc::downgrade(self);
        entry.connect_text_notify(move |_| {
            if let Some(p) = weak.upgrade()
                && !p.building.get()
            {
                p.text_changed(id);
            }
        });
        let weak = Rc::downgrade(self);
        let focus = gtk::EventControllerFocus::new();
        // Use the controller's own widget: capturing `entry` here would make
        // the entry own a closure that owns the entry (a reference cycle).
        focus.connect_enter(move |c| {
            if let (Some(p), Some(e)) = (weak.upgrade(), c.widget().and_downcast::<gtk::Entry>()) {
                p.focused.replace(Some(e.downgrade()));
            }
        });
        entry.add_controller(focus);
        let weak = Rc::downgrade(self);
        entry.connect_activate(move |_| {
            if let Some(p) = weak.upgrade() {
                p.entered(id);
            }
        });
        let weak = Rc::downgrade(self);
        swatch.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                // Hiding (or showing) what was typed, not what was before:
                // an edit draws an equation again.
                p.tell_edits();
                let on = !p.graph.borrow().is_line_enabled(id);
                p.set_drawn(id, on);
            }
        });
        if !text.is_empty() {
            self.equation_changed(id, text);
        }
        Some(row)
    }

    /// Enter in an equation: it is plotted, shown if it was hidden, and the
    /// focus moves on to the next one, a new one after the last
    /// (EquationTextBox_Submitted, EquationInputArea.xaml.cs:252-286).
    fn entered(self: &Rc<Self>, id: EquationId) {
        self.tell_edits();
        if self.graph.borrow().is_line_enabled(id) {
            self.graph_view.animate_draw(id);
        } else {
            self.set_drawn(id, true);
        }
        let next = {
            let rows = self.rows.borrow();
            let mut after = rows.iter().skip_while(|r| r.id != id).skip(1);
            after.next().cloned()
        };
        if let Some(row) = next.or_else(|| self.add_equation("")) {
            row.entry.grab_focus_without_selecting();
        }
    }

    /// The analysis of an equation, asked for: the focus goes to the way
    /// back from it (KeyGraphFeaturesPanel.xaml.cs:49).
    fn analyze(self: &Rc<Self>, id: EquationId) {
        self.tell_edits();
        self.show_analysis(id);
        self.back.grab_focus();
    }

    fn choose_style(self: &Rc<Self>, id: EquationId) {
        if let Some(row) = self.row(id) {
            row.style.popup();
        }
    }

    /// Removes an equation. The one now in its place has the focus
    /// (EquationInputArea.xaml.cs:403), or the last, or an empty one.
    fn remove_equation(self: &Rc<Self>, id: EquationId) {
        let Some(at) = self.rows.borrow().iter().position(|r| r.id == id) else {
            return;
        };
        // A value still being typed is its variable's, as when its field
        // loses the focus: the click left it there, and the variables' rows
        // are made anew below.
        let focus = self.vars_box.root().and_then(|root| root.focus());
        let field = focus
            .filter(|w| w.is_ancestor(&self.vars_box))
            .and_then(|w| w.ancestor(gtk::SpinButton::static_type()));
        if let Some(value) = field.and_downcast::<gtk::SpinButton>() {
            value.update();
        }
        let row = self.rows.borrow_mut().remove(at);
        // Its text, whatever it was last, goes with it.
        row.edit.take();
        self.graph.borrow_mut().remove_equation(id);
        self.graph_view.forget_color(id);
        row.revealer.set_reveal_child(false);
        let (list, leaving) = (self.list.clone(), row.revealer.clone());
        let leave = leaving.transition_duration();
        glib::timeout_add_local_once(Duration::from_millis(u64::from(leave) + 20), move || {
            list.remove(&leaving)
        });
        if self.rows.borrow().is_empty() {
            self.add_equation("");
        }
        self.sync_actions();
        self.graph_view.invalidate();
        self.sync_variables();
        self.analysis_inputs_changed();
        self.fit_after_edit(id);
        let next = {
            let rows = self.rows.borrow();
            rows.get(at).or(rows.last()).cloned()
        };
        if let Some(next) = next {
            menu::focus_back(&next.entry);
        }
    }

    /// `act` on the equation `id`, for its buttons and its menu.
    fn on_equation(
        self: &Rc<Self>,
        id: EquationId,
        act: fn(&Rc<Self>, EquationId),
    ) -> Rc<dyn Fn()> {
        let weak = Rc::downgrade(self);
        Rc::new(move || {
            if let Some(p) = weak.upgrade() {
                act(&p, id);
            }
        })
    }

    /// What can be done to the equation `id` now.
    fn can(&self, id: EquationId) -> session::EquationActions {
        let graph = self.graph.borrow();
        session::equation_actions(
            graph.text(id).unwrap_or_default(),
            graph.error(id).is_some(),
            self.rows.borrow().last().is_some_and(|r| r.id == id),
        )
    }

    /// Each equation's buttons are on as what they do can be done.
    fn sync_actions(&self) {
        for row in self.rows.borrow().iter() {
            let can = self.can(row.id);
            row.analyze.set_sensitive(can.analyze);
            row.style.set_sensitive(can.style);
            row.remove.set_sensitive(can.remove);
        }
    }

    /// The equation `id` was edited or removed: the automatic view is
    /// fitted again, unless `id` can't be drawn (half typed). With nothing
    /// left to draw the view is automatic again, as upstream's.
    fn fit_after_edit(&self, id: EquationId) {
        let nothing = match &self.rows.borrow()[..] {
            [only] => only.entry.text().trim().is_empty(),
            _ => false,
        };
        let drawn = self.graph.borrow().error(id).is_none();
        if nothing || (drawn && !self.graph_view.is_manual()) {
            self.graph_view.reset_view();
        }
    }

    /// Upstream EquationStylePanelControl: colour + line style.
    fn style_popover(self: &Rc<Self>, row: &Rc<Row>) -> gtk::Popover {
        let colors = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let n = self.ctx.hub.style().tokens.colors.series.len();
        for i in 0..n {
            let name = format!("Color {}", i + 1);
            // A radio choice for assistive technology: named (a tooltip is
            // only the description) and checked when it's the row's colour.
            let dot = gtk::Box::builder()
                .css_classes(["wc-swatch-dot"])
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .build();
            let b = gtk::Button::builder()
                .child(&dot)
                .css_classes(["wc-swatch", "wc-swatch-pick"])
                .tooltip_text(&name)
                .accessible_role(gtk::AccessibleRole::Radio)
                .build();
            b.update_property(&[gtk::accessible::Property::Label(&name)]);
            row.pickers
                .borrow_mut()
                .push((b.clone(), colour_provider(&dot)));
            // Weak row: the row's widgets own this popover and its buttons.
            let (weak, r) = (Rc::downgrade(self), Rc::downgrade(row));
            b.connect_clicked(move |_| {
                if let (Some(p), Some(r)) = (weak.upgrade(), r.upgrade()) {
                    r.color.set(i);
                    p.paint_swatch(&r);
                    p.graph_view.set_color(r.id, series(&p.ctx.hub.style(), i));
                }
            });
            colors.append(&b);
        }
        let styles = adw::ToggleGroup::new();
        for (_, name, label) in session::STYLES {
            styles.add(adw::Toggle::builder().name(name).label(label).build());
        }
        let (weak, id) = (Rc::downgrade(self), row.id);
        styles.connect_active_name_notify(move |t| {
            if let Some(p) = weak.upgrade() {
                let style = t
                    .active_name()
                    .and_then(|n| session::style_from_key(&n))
                    .unwrap_or_default();
                // The picker was only opened: nothing to plot again.
                if p.graph.borrow().line_style(id) == style {
                    return;
                }
                p.graph.borrow_mut().set_line_style(id, style);
                p.graph_view.invalidate();
            }
        });
        let col = gtk::Box::new(gtk::Orientation::Vertical, 10);
        col.set_margin_top(8);
        col.set_margin_bottom(8);
        col.set_margin_start(8);
        col.set_margin_end(8);
        let h = |t: &str| {
            let l = gtk::Label::new(Some(t));
            l.add_css_class("wc-section");
            l.set_xalign(0.0);
            l
        };
        col.append(&h("Color"));
        col.append(&colors);
        col.append(&h("Line style"));
        col.append(&styles);
        let pop = gtk::Popover::builder()
            .child(&col)
            .css_classes(["wc-flyout"])
            .build();
        crate::window::own_keys(&pop);
        self.ctx.switch_keys(&pop);
        // As it opens: a saved equation is given its line after its row.
        let weak = Rc::downgrade(self);
        pop.connect_show(move |_| {
            if let Some(p) = weak.upgrade() {
                let style = p.graph.borrow().line_style(id);
                styles.set_active_name(Some(session::style_key(style)));
            }
        });
        // Closed, it leaves the focus with its equation.
        let entry = row.entry.downgrade();
        pop.connect_closed(move |_| {
            if let Some(entry) = entry.upgrade().filter(|e| e.is_mapped()) {
                menu::focus_back(&entry);
            }
        });
        pop
    }

    fn row(&self, id: EquationId) -> Option<Rc<Row>> {
        self.rows.borrow().iter().find(|r| r.id == id).cloned()
    }

    /// An equation field's text property changed: the graph is told of the
    /// text once the operation that changed it is over ([`Deferred`]).
    fn text_changed(self: &Rc<Self>, id: EquationId) {
        let Some(row) = self.row(id) else { return };
        let weak = Rc::downgrade(self);
        row.edit.ask(move || {
            if let Some(p) = weak.upgrade() {
                p.tell_graph(id);
            }
        });
    }

    /// Tells the graph the equation's text as its field has it now, if the
    /// graph has another (nothing for an equation removed meanwhile).
    fn tell_graph(self: &Rc<Self>, id: EquationId) {
        let Some(text) = self.row(id).map(|r| r.entry.text()) else {
            return;
        };
        if self.graph.borrow().text(id) != Some(text.as_str()) {
            self.equation_changed(id, &text);
        }
    }

    /// Tells the graph now of the texts still waiting for their idle, for
    /// what reads the equations from the graph straight after a key or a
    /// click (Enter, show/hide, analysis, saving).
    fn tell_edits(self: &Rc<Self>) {
        let waiting: Vec<EquationId> = self
            .rows
            .borrow()
            .iter()
            .filter(|r| r.edit.take())
            .map(|r| r.id)
            .collect();
        for id in waiting {
            self.tell_graph(id);
        }
    }

    fn equation_changed(self: &Rc<Self>, id: EquationId, text: &str) {
        let was_empty = self
            .graph
            .borrow()
            .text(id)
            .is_none_or(|t| t.trim().is_empty());
        // An edit draws a hidden equation again (as upstream's does).
        self.graph.borrow_mut().set_equation_text(id, text);
        if let Some(row) = self.rows.borrow().iter().find(|r| r.id == id) {
            self.show_drawn(row);
        }
        let err = self.show_error(id);
        self.graph_view.invalidate();
        if was_empty && err.is_none() {
            self.graph_view.animate_draw(id);
        }
        self.sync_variables();
        if self.analysis_id.get() == Some(id) {
            self.analysis_inputs_changed();
        }
        self.fit_after_edit(id);
    }

    /// Shows the equation's error under its row, or none; returns it.
    fn show_error(&self, id: EquationId) -> Option<graphing::EquationError> {
        let err = self.graph.borrow().error(id).cloned();
        self.sync_actions();
        if let Some(row) = self.rows.borrow().iter().find(|r| r.id == id) {
            let show = err.is_some() && !row.entry.text().trim().is_empty();
            row.error.set_visible(show);
            if let Some(e) = &err {
                row.error.set_text(e.message());
            }
            if show {
                row.root.add_css_class("wc-has-error");
                row.entry.add_css_class("error");
                if let Some(rest) = row.entry.parent() {
                    rest.add_css_class("wc-error");
                }
            } else {
                row.root.remove_css_class("wc-has-error");
                row.entry.remove_css_class("error");
                if let Some(rest) = row.entry.parent() {
                    rest.remove_css_class("wc-error");
                }
            }
        }
        err
    }

    fn sync_variables(self: &Rc<Self>) {
        while let Some(c) = self.vars_box.first_child() {
            self.vars_box.remove(&c);
        }
        let vars: Vec<(String, graphing::variable::Variable)> = self
            .graph
            .borrow()
            .variables()
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        self.vars_header.set_visible(!vars.is_empty());
        for (name, var) in vars {
            let label = gtk::Label::new(Some(&name));
            label.add_css_class("wc-var-name");
            label.set_xalign(0.0);
            label.set_size_request(
                (mg::VARIABLE_NAME_W - 2.0 * mg::VARIABLE_NAME_INSET) as i32,
                -1,
            );
            label.set_margin_start(mg::VARIABLE_NAME_INSET as i32);
            label.set_margin_end(mg::VARIABLE_NAME_INSET as i32);
            let scale = gtk::Scale::with_range(
                gtk::Orientation::Horizontal,
                var.min(),
                var.max(),
                var.step().max(1e-9),
            );
            scale.set_value(var.value());
            scale.set_hexpand(true);
            scale.set_draw_value(false);
            scale.update_property(&[gtk::accessible::Property::Label(&format!(
                "Variable {name}"
            ))]);
            let value = gtk::SpinButton::with_range(
                -appcore::variable::LIMIT,
                appcore::variable::LIMIT,
                var.step().max(1e-9),
            );
            // Named as DGMNB's field.
            value.update_property(&[gtk::accessible::Property::Label(&format!(
                "Value of {name}"
            ))]);
            value.set_digits(3);
            value.set_value(var.value());
            // What's typed or pasted is read in the language, `.` too, and
            // text it can't read keeps the value (Windows' variable box,
            // EquationInputArea.xaml.cs:470-478).
            super::variable::read_in_language(&value, self.ctx.language_separator);
            value.set_width_chars(1);
            // DGMNB's value box: a field 84 wide, 2 in, with no steps.
            value.add_css_class("wc-var-value");
            let inset = mg::VARIABLE_FIELD_INSET as i32;
            value.set_size_request(
                (mg::VARIABLE_VALUE_W - 2.0 * mg::VARIABLE_FIELD_INSET) as i32,
                (mg::VARIABLE_ROW_H - 2.0 * mg::VARIABLE_FIELD_INSET) as i32,
            );
            for m in [
                gtk::Widget::set_margin_top,
                gtk::Widget::set_margin_bottom,
                gtk::Widget::set_margin_start,
                gtk::Widget::set_margin_end,
            ] {
                m(value.upcast_ref(), inset);
            }
            let mut child = value.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                if c.is::<gtk::Button>() {
                    c.set_visible(false);
                }
            }
            // Undo from appcore's history, as the equations' (crate::undo).
            let undo = crate::undo::attach(&value);
            // Its value written in the language (`1,5`), after undo's.
            super::variable::write_in_language(&value, self.ctx.language_separator);
            super::variable::escape_puts_back(&value, &undo, self.ctx.language_separator);
            // Its text is selected as it gets the focus (upstream's
            // TextBoxGotFocus, EquationInputArea.xaml.cs:480-483): once the
            // click that gave it is over, which puts the cursor somewhere.
            let focus = gtk::EventControllerFocus::new();
            focus.connect_enter(|c| {
                let field = c.widget().and_downcast::<gtk::SpinButton>();
                let field = field.map(|f| f.downgrade());
                glib::idle_add_local_full(glib::Priority::HIGH, move || {
                    if let Some(field) = field.as_ref().and_then(|f| f.upgrade()) {
                        field.select_region(0, -1);
                    }
                    glib::ControlFlow::Break
                });
            });
            value.add_controller(focus);
            scale.add_css_class("wc-var-slider");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            row.add_css_class("wc-var-row");
            row.set_size_request(-1, mg::VARIABLE_ROW_H as i32);
            row.append(&label);
            row.append(&scale);
            row.append(&fit::value_field(&value));
            self.vars_box.append(&row);

            // Moved by the pointer or its keys it stays on the variable's
            // step, as DGMNB's: GTK's would go wherever the pointer is.
            let (weak, n) = (Rc::downgrade(self), name.clone());
            scale.connect_change_value(move |s, _, x| {
                let var = |p: Rc<Self>| p.graph.borrow().variable(&n).copied();
                if let Some(var) = weak.upgrade().and_then(var) {
                    s.set_value(session::on_step(&var, x));
                }
                glib::Propagation::Stop
            });
            let weak = Rc::downgrade(self);
            // The scale and spin button update each other; weak captures so
            // the pair can be freed when the variable list is rebuilt.
            let (n, v2) = (name.clone(), value.downgrade());
            scale.connect_value_changed(move |s| {
                if let (Some(p), Some(v2)) = (weak.upgrade(), v2.upgrade()) {
                    let old = p.graph.borrow().variable(&n).map(|v| v.value());
                    if old == Some(s.value()) {
                        return;
                    }
                    p.graph.borrow_mut().set_variable(&n, s.value());
                    if (v2.value() - s.value()).abs() > 1e-12 {
                        v2.set_value(s.value());
                    }
                    p.graph_view.variable_changed();
                    p.analysis_inputs_changed();
                }
            });
            let (s2, weak) = (scale.downgrade(), Rc::downgrade(self));
            let n = name.clone();
            value.connect_value_changed(move |v| {
                if let (Some(p), Some(s2)) = (weak.upgrade(), s2.upgrade()) {
                    let x = v.value();
                    // Widen the slider if the typed value is outside it.
                    p.graph.borrow_mut().update_variable(&n, |var| {
                        if x < var.min() {
                            var.set_min(x);
                        }
                        if x > var.max() {
                            var.set_max(x);
                        }
                    });
                    let adj = s2.adjustment();
                    adj.set_lower(adj.lower().min(x));
                    adj.set_upper(adj.upper().max(x));
                    if (s2.value() - x).abs() > 1e-12 {
                        s2.set_value(x);
                    }
                }
            });
        }
    }

    /// Function analysis runs on a worker thread (it can take a while for
    /// complicated expressions); the panel shows a spinner meanwhile.
    fn show_analysis(self: &Rc<Self>, id: EquationId) {
        self.show_pending(id);
        self.side_stack.set_visible_child_name("analysis");
        // Its keys type into an equation, and none is shown.
        self.pad.set_sensitive(false);
        if !self.wide.get() {
            self.mode_toggle.set_active_name(Some("equations"));
        }
        let seq = self.analysis_seq.get();
        let cancel = Arc::new(AtomicBool::new(false));
        self.analysis_cancel.replace(Some(cancel.clone()));
        let graph = self.graph.borrow().clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let features =
                gio::spawn_blocking(move || graph.analyze_cancellable(id, &cancel)).await;
            let Some(p) = weak.upgrade() else { return };
            if p.analysis_seq.get() != seq {
                return;
            }
            match features {
                Ok(None) => {} // cancelled for a newer request
                Ok(Some(f)) => {
                    p.clear_analysis_body();
                    p.fill_analysis(&f);
                }
                Err(_) => {
                    p.clear_analysis_body();
                    p.analysis_message("Analysis failed for this function.");
                }
            }
        });
    }

    fn clear_analysis_body(&self) {
        while let Some(c) = self.analysis_body.first_child() {
            self.analysis_body.remove(&c);
        }
    }

    /// Show `id`'s current text with a spinner, and make any result still in
    /// flight stale.
    fn show_pending(&self, id: EquationId) {
        self.cancel_analysis();
        self.analysis_id.set(Some(id));
        self.analysis_seq.set(self.analysis_seq.get() + 1);
        self.clear_analysis_body();
        let text = self.graph.borrow().text(id).unwrap_or_default().to_string();
        self.analysis_title.set_text(&text);
        let busy = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        busy.append(&adw::Spinner::new());
        let label = gtk::Label::new(Some("Analyzing…"));
        label.add_css_class("wc-empty");
        busy.append(&label);
        self.analysis_body.append(&busy);
    }

    fn cancel_analysis(&self) {
        if let Some(c) = self.analysis_cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        if let Some(src) = self.reanalyze.take() {
            src.remove();
        }
    }

    /// Back to the equations, the focus on the one analysed.
    fn close_analysis(&self) {
        self.cancel_analysis();
        let row = self.analysis_id.take().and_then(|id| self.row(id));
        self.analysis_seq.set(self.analysis_seq.get() + 1);
        self.pad.set_sensitive(true);
        // Before the stack, which gives the focus back itself, the whole
        // text selected.
        if let Some(row) = row {
            menu::focus_back(&row.entry);
        }
        self.side_stack.set_visible_child_name("equations");
    }

    /// Something the open analysis depends on changed (its equation, a
    /// variable, the trig unit): drop the shown result now and re-analyse
    /// shortly, or go back to the list if the equation is gone.
    fn analysis_inputs_changed(self: &Rc<Self>) {
        let Some(id) = self.analysis_id.get() else {
            return;
        };
        if self.graph.borrow().text(id).is_none() {
            self.close_analysis();
            return;
        }
        self.show_pending(id);
        let weak = Rc::downgrade(self);
        let src = glib::timeout_add_local_once(REANALYZE_AFTER, move || {
            if let Some(p) = weak.upgrade() {
                // This source is finishing: forget it before re-analysing.
                p.reanalyze.take();
                p.show_analysis(id);
            }
        });
        self.reanalyze.replace(Some(src));
    }

    fn analysis_message(&self, msg: &str) {
        let l = gtk::Label::new(Some(msg));
        l.set_wrap(true);
        l.set_xalign(0.0);
        l.add_css_class("wc-empty");
        self.analysis_body.append(&l);
    }

    fn fill_analysis(&self, features: &graphing::analysis::KeyGraphFeatures) {
        if let Some(msg) = features.analysis_error_string() {
            self.analysis_message(msg);
            return;
        }
        for item in features.items() {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 2);
            card.add_css_class("wc-kgf");
            if !item.title.is_empty() {
                let t = gtk::Label::new(Some(&item.title));
                t.add_css_class("wc-kgf-title");
                t.set_xalign(0.0);
                card.append(&t);
            }
            for v in &item.display_items {
                let l = gtk::Label::new(Some(v));
                if item.is_text {
                    l.add_css_class("wc-kgf-text");
                    l.set_xalign(0.0);
                    l.set_wrap(true);
                } else {
                    l.add_css_class("wc-kgf-value");
                    wrap_left_to_right(&l);
                }
                l.set_selectable(true);
                spoken(&l, v);
                card.append(&l);
            }
            for g in &item.grid_items {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                let a = gtk::Label::new(Some(&g.expression));
                a.add_css_class("wc-kgf-value");
                wrap_left_to_right(&a);
                spoken(&a, &g.expression);
                let b = gtk::Label::new(Some(&g.direction));
                b.add_css_class("wc-kgf-text");
                row.append(&a);
                row.append(&b);
                card.append(&row);
            }
            // A list proven correct but maybe not complete says so.
            if !item.note.is_empty() {
                let n = gtk::Label::new(Some(&item.note));
                n.add_css_class("wc-kgf-note");
                n.set_xalign(0.0);
                n.set_wrap(true);
                card.append(&n);
                card.update_property(&[gtk::accessible::Property::Description(&item.note)]);
            }
            self.analysis_body.append(&card);
        }
    }

    /// What `button`, the graph's options, opens.
    fn settings_popover(self: &Rc<Self>, button: &gtk::MenuButton) -> gtk::Popover {
        let grid = gtk::Grid::builder()
            .row_spacing(6)
            .column_spacing(8)
            .build();
        let mk = |label: &str| {
            let e = gtk::Entry::builder()
                .width_chars(7)
                .css_classes(["wc-range-entry"])
                .build();
            if let Some(text) = e.delegate() {
                EntryExt::set_alignment(&e, fit::read_left_to_right(&text));
            }
            e.update_property(&[gtk::accessible::Property::Label(label)]);
            e
        };
        let (xmin, xmax, ymin, ymax) = (mk("X-Min"), mk("X-Max"), mk("Y-Min"), mk("Y-Max"));
        let undo = [&xmin, &xmax, &ymin, &ymax].map(crate::undo::attach);
        for (i, (l, e)) in [
            ("X-Min", &xmin),
            ("X-Max", &xmax),
            ("Y-Min", &ymin),
            ("Y-Max", &ymax),
        ]
        .iter()
        .enumerate()
        {
            let lab = gtk::Label::new(Some(l));
            lab.set_xalign(0.0);
            grid.attach(&lab, (i % 2 * 2) as i32, (i / 2) as i32, 1, 1);
            grid.attach(
                &fit::value_field(*e),
                (i % 2 * 2 + 1) as i32,
                (i / 2) as i32,
                1,
                1,
            );
        }
        let units = adw::ToggleGroup::new();
        for unit in AngleUnit::ALL {
            let label = unit.label();
            units.add(adw::Toggle::builder().name(label).label(label).build());
        }
        let saved = self.ctx.store.data.borrow().angle_unit;
        units.set_active_name(Some(saved.label()));
        let thick = adw::ToggleGroup::new();
        for (i, w) in graphing::graph::LINE_WIDTHS.iter().enumerate() {
            thick.add(
                adw::Toggle::builder()
                    .name(i.to_string())
                    .label(format!("{w}"))
                    .build(),
            );
        }
        thick.set_active_name(Some("1"));
        let reset = gtk::Button::with_label("Reset view");
        reset.add_css_class("flat");

        let col = gtk::Box::new(gtk::Orientation::Vertical, 10);
        col.set_margin_top(8);
        col.set_margin_bottom(8);
        col.set_margin_start(8);
        col.set_margin_end(8);
        let h = |t: &str| {
            let l = gtk::Label::new(Some(t));
            l.add_css_class("wc-section");
            l.set_xalign(0.0);
            l
        };
        col.append(&h("Window"));
        col.append(&grid);
        col.append(&h("Units"));
        col.append(&units);
        col.append(&h("Line thickness"));
        col.append(&thick);
        col.append(&reset);
        let pop = gtk::Popover::builder()
            .child(&col)
            .css_classes(["wc-flyout"])
            .build();
        crate::window::own_keys(&pop);
        self.ctx.switch_keys(&pop);

        let separator = self.ctx.language_separator;
        // Weak both ways: the GraphView keeps this callback, and the entries'
        // handlers reach the GraphView.
        let fill = {
            let entries = [&xmin, &xmax, &ymin, &ymax].map(|e| e.downgrade());
            move |vp: &graphing::Viewport| {
                // What was typed reads back exactly; no "inf" near the
                // largest doubles.
                let (xs, ys) = (vp.x_span(), vp.y_span());
                let texts = [
                    graphing::viewport::range_text(vp.x_min, xs),
                    graphing::viewport::range_text(vp.x_max, xs),
                    graphing::viewport::range_text(vp.y_min, ys),
                    graphing::viewport::range_text(vp.y_max, ys),
                ];
                // The program's text, not the user's edit: it ends the
                // field's history (crate::undo).
                for ((e, undo), t) in entries.iter().zip(&undo).zip(texts) {
                    // The one being edited (its GtkText has the focus) keeps
                    // what is typed.
                    let Some(e) = e.upgrade() else { continue };
                    let text = e.delegate();
                    if text.is_some_and(|text| !text.is_focus() || !undo.can_undo()) {
                        undo.write(&bound_shown(&t, separator));
                        // The range that was refused is gone.
                        e.remove_css_class("error");
                    }
                }
            }
        };
        let fill = Rc::new(fill);
        {
            let on_change = fill.clone();
            self.graph_view
                .connect_viewport_changed(move |vp| on_change(vp));
            let (gv, fill) = (self.graph_view.downgrade(), fill.clone());
            // Before it opens, which gives the first field the focus.
            button.set_create_popup_func(move |_| {
                if let Some(vp) = gv.upgrade().and_then(|gv| gv.viewport()) {
                    fill(&vp);
                }
            });
        }
        for e in [&xmin, &xmax, &ymin, &ymax] {
            let (gv, a, b, c, d) = (
                self.graph_view.downgrade(),
                xmin.downgrade(),
                xmax.downgrade(),
                ymin.downgrade(),
                ymax.downgrade(),
            );
            e.connect_activate(move |e| {
                // On to the next (GraphingSettings.xaml.cs:94-100).
                e.emit_move_focus(gtk::DirectionType::TabForward);
                let (Some(gv), Some(a), Some(b), Some(c), Some(d)) = (
                    gv.upgrade(),
                    a.upgrade(),
                    b.upgrade(),
                    c.upgrade(),
                    d.upgrade(),
                ) else {
                    return;
                };
                let p = |e: &gtk::Entry| parse_bound(&e.text(), separator);
                let ok = match (p(&a), p(&b), p(&c), p(&d)) {
                    (Some(x0), Some(x1), Some(y0), Some(y1)) => gv.set_ranges(x0, x1, y0, y1),
                    _ => false,
                };
                // Rejected ranges (unparsable, min ≥ max, or a span the graph
                // can't map) are flagged instead of silently ignored.
                for e in [&a, &b, &c, &d] {
                    if ok {
                        e.remove_css_class("error");
                    } else {
                        e.add_css_class("error");
                    }
                }
            });
        }
        let weak = Rc::downgrade(self);
        units.connect_active_name_notify(move |t| {
            if let Some(p) = weak.upgrade() {
                let name = t.active_name();
                let chosen = |unit: &AngleUnit| Some(unit.label()) == name.as_deref();
                let unit = AngleUnit::ALL.into_iter().find(chosen).unwrap_or_default();
                p.graph.borrow_mut().set_trig_unit(unit.into());
                p.equations_reread();
            }
        });
        let gv = self.graph_view.clone();
        thick.connect_active_name_notify(move |t| {
            let i: usize = t.active_name().and_then(|n| n.parse().ok()).unwrap_or(1);
            gv.set_line_width(graphing::graph::LINE_WIDTHS[i.min(3)]);
        });
        let gv = self.graph_view.clone();
        reset.connect_clicked(move |_| {
            gv.reset_view();
            // Written even if the view was this one: a range that was
            // refused stays typed otherwise.
            if let Some(vp) = gv.viewport() {
                fill(&vp);
            }
        });
        pop
    }

    fn restore(self: &Rc<Self>) {
        let unit = self.ctx.store.data.borrow().angle_unit;
        self.graph.borrow_mut().set_trig_unit(unit.into());
        let saved: Vec<SavedEquation> = match std::env::var("GMNB_EQUATIONS") {
            Ok(list) => session::from_list(&list),
            Err(_) => session::restore(self.ctx.store.page_state(appcore::settings::GRAPHING_PAGE)),
        };
        self.building.set(true);
        let mut first = None;
        let mut hidden = Vec::new();
        for eq in &saved {
            if let Some(row) = self.add_equation(&eq.text) {
                first.get_or_insert(row.id);
                row.color.set(eq.color);
                self.paint_swatch(&row);
                self.graph_view
                    .set_color(row.id, series(&self.ctx.hub.style(), eq.color));
                if let Some(style) = session::style_from_key(&eq.style) {
                    self.graph.borrow_mut().set_line_style(row.id, style);
                }
                if eq.hidden {
                    hidden.push(row.id);
                }
            }
        }
        self.next_color.set(session::next_color(&saved));
        self.building.set(false);
        // Dev/screenshot helper: open the first equation's analysis.
        if std::env::var_os("GMNB_ANALYSIS").is_some()
            && let Some(id) = first
        {
            self.show_analysis(id);
        }
        let rows: Vec<(EquationId, String)> = self
            .rows
            .borrow()
            .iter()
            .map(|r| (r.id, r.entry.text().to_string()))
            .collect();
        for (id, text) in rows {
            self.equation_changed(id, &text);
        }
        // Hidden only now, as an edit draws an equation again (DGMNB
        // restores a hidden equation hidden too).
        for id in hidden {
            self.set_drawn(id, false);
        }
        if self.rows.borrow().is_empty() {
            self.add_equation("");
        }
    }
}

pub struct GraphingHandle(pub Rc<GraphingPage>);

impl Page for GraphingHandle {
    fn widget(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }

    fn activate(&self, _mode: ViewMode) {}

    /// Narrow, the header's button of what shows; wide, the first equation
    /// (GraphingCalculator.xaml.cs:244-254), or an analysis's way back,
    /// which covers the equations.
    fn landing(&self) -> gtk::Widget {
        let p = &self.0;
        let first = p.rows.borrow().first().map(|r| r.entry.clone());
        match first {
            _ if p.wide.get() && p.analysis_id.get().is_some() => p.back.clone().upcast(),
            Some(entry) if p.wide.get() => entry.upcast(),
            _ if p.mode_toggle.graph.is_active() => p.mode_toggle.graph.clone().upcast(),
            _ => p.mode_toggle.equations.clone().upcast(),
        }
    }

    fn header_end(&self) -> Vec<gtk::Widget> {
        self.0.mode_toggle.widgets()
    }

    fn key_pressed(&self, kp: &KeyPress) -> bool {
        let p = &self.0;
        match input::graph_shortcut(kp) {
            Some(GraphAction::ZoomIn) => p.graph_view.zoom_in(),
            Some(GraphAction::ZoomOut) => p.graph_view.zoom_out(),
            Some(GraphAction::ToggleFit) => p.graph_view.toggle_fit(),
            None => return false,
        }
        true
    }

    /// The keypad's keys: upstream's GraphingNumPad `CalculatorButton`s,
    /// which ignore Enter (graphing mode has no Enter of its own there).
    fn is_calculator_key(&self, widget: &gtk::Widget) -> bool {
        widget.is_ancestor(&self.0.pad)
    }

    fn variable(&self, name: &str) -> Option<f64> {
        self.0.graph.borrow().variable(name).map(|v| v.value())
    }

    fn save(&self) {
        let p = &self.0;
        p.tell_edits();
        let graph = p.graph.borrow();
        {
            let mut settings = p.ctx.store.data.borrow_mut();
            settings.angle_unit = graph.trig_unit().into();
            settings.verify_graph = !graph.quick_plot();
        }
        let saved: Vec<SavedEquation> = p
            .rows
            .borrow()
            .iter()
            .filter(|r| !r.entry.text().trim().is_empty())
            .map(|r| SavedEquation {
                text: r.entry.text().to_string(),
                color: r.color.get(),
                style: session::style_key(graph.line_style(r.id)).into(),
                hidden: !graph.is_line_enabled(r.id),
            })
            .collect();
        if let Ok(v) = serde_json::to_value(saved) {
            p.ctx
                .store
                .set_page_state(appcore::settings::GRAPHING_PAGE, v);
        }
    }
}

impl GraphingPage {
    pub fn handle(ctx: Rc<Ctx>) -> Rc<dyn Page> {
        Rc::new(GraphingHandle(Self::new(ctx)))
    }
}

/// The `i`th graph colour of the style.
fn series(style: &Style, i: usize) -> [f32; 3] {
    let c = &style.tokens.colors.series;
    let c = c[i % c.len()];
    [c[0], c[1], c[2]]
}

/// Has `label`, an equation over as many lines as it needs, read from left
/// to right ([`fit::read_left_to_right`]), each line at the window's
/// side. An equation has no spaces to break at: unbroken, a long one would
/// widen the window.
fn wrap_left_to_right(label: &gtk::Label) {
    let side = fit::read_left_to_right(label);
    label.set_xalign(side);
    if side > 0.0 {
        label.set_justify(gtk::Justification::Right);
    }
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    // Beside a direction, a line with room for a whole word keeps it whole.
    label.set_natural_wrap_mode(gtk::NaturalWrapMode::Word);
}

/// A value's accessible label: "≈" (a value known to its digits only)
/// read as "approximately".
fn spoken(l: &gtk::Label, text: &str) {
    if text.contains('≈') {
        l.update_property(&[gtk::accessible::Property::Label(&graphing::trace::spoken(
            text,
        ))]);
    }
}

#[cfg(test)]
mod tests {
    use graphing::{EquationId, Graph};

    fn tell(g: &mut Graph, id: EquationId, texts: &[&str]) {
        for t in texts {
            g.set_equation_text(id, t);
        }
    }

    /// What the graph is told of a whole replacement (round 15, Question
    /// 2). GTK's set_text (an AT client's SetTextContents) emits `changed`
    /// for the deletion and for the insertion, the text property once
    /// (checked natively over AT-SPI): the graph is told the text, as the
    /// equation field is now. Told each change, or the text cleared and
    /// typed again, or a typed replacement a character at a time (R20-M-04),
    /// the slider is as it was, value, range and step: one no equation uses
    /// for a while is remembered (Graph::refresh).
    #[test]
    fn a_whole_replacement_keeps_its_sliders() {
        let setup = || {
            let mut g = Graph::new();
            let id = g.add_equation("y = a*x+1");
            g.set_variable("a", 0.3);
            g.update_variable("a", |v| {
                v.set_min(-2.0);
                v.set_max(3.0);
                v.set_step(0.05);
            });
            (g, id)
        };
        let (mut g, id) = setup();
        let kept = *g.variable("a").unwrap();
        tell(&mut g, id, &["", "y = a*x+2"]);
        assert_eq!(g.variable("a"), Some(&kept));
        tell(&mut g, id, &["y = a*x+2"]);
        assert_eq!(g.variable("a"), Some(&kept));
        tell(&mut g, id, &[""]);
        assert!(g.variables().is_empty());
        tell(&mut g, id, &["y = a*x+2"]);
        assert_eq!(g.variable("a"), Some(&kept));
        // Typed over a key at a time, then undone and redone.
        let (mut g, id) = setup();
        for text in ["x", "x+", "x+a", "x+a*x+2", "y = a*x+1", "x+a*x+2"] {
            tell(&mut g, id, &[text]);
            if text.contains('a') {
                assert_eq!(g.variable("a"), Some(&kept), "{text}");
            }
        }
        // A value changed meanwhile is the value from then on.
        g.set_variable("a", 0.7);
        tell(&mut g, id, &["x", "y = a*x+1"]);
        assert_eq!(g.variable("a").unwrap().value(), 0.7);
    }

    /// R17-M-03: what an equation field's text notifications tell the
    /// graph, through the field's own `Deferred` on a main loop of its own.
    /// One operation made of steps (a typed replacement undone: the typed
    /// text deleted, the old one inserted, each notified, the field empty
    /// in between) is told once, on the next idle, as the field has it
    /// then. A text taken for telling at once (Enter, a click) isn't told
    /// again. A real clear, an operation of its own, is told: the slider
    /// is no longer listed, and comes back as it was (Graph::refresh).
    #[test]
    fn one_operation_is_told_once() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        use gtk::glib;

        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let mut g = Graph::new();
                let id = g.add_equation("y = a*x+1");
                g.set_variable("a", 0.3);
                let graph = Rc::new(RefCell::new(g));
                let field = Rc::new(RefCell::new(String::from("y = a*x+1")));
                let told = Rc::new(Cell::new(0));
                let edit = super::Deferred::new(context.clone());
                // The field's text property changing to `text`.
                let notify = |text: &str| {
                    *field.borrow_mut() = text.to_string();
                    let (graph, field, told) = (graph.clone(), field.clone(), told.clone());
                    edit.ask(move || {
                        told.set(told.get() + 1);
                        graph.borrow_mut().set_equation_text(id, &field.borrow());
                    });
                };
                let idle = || while context.iteration(false) {};
                let a = || graph.borrow().variable("a").map(|v| v.value());

                // Ctrl+A, then a typed: one change (GtkText's begin_change).
                notify("a");
                idle();
                assert_eq!((told.get(), a()), (1, Some(0.3)));

                // One Ctrl+Z.
                notify("");
                notify("y = a*x+1");
                assert_eq!(told.get(), 1, "told before the operation was over");
                idle();
                assert_eq!(told.get(), 2);
                assert_eq!(graph.borrow().text(id), Some("y = a*x+1"));
                assert_eq!(a(), Some(0.3));

                // Redo, then taken at once: not told again on the idle.
                notify("");
                notify("a");
                assert!(edit.take());
                graph.borrow_mut().set_equation_text(id, &field.borrow());
                idle();
                assert_eq!(told.get(), 2);
                assert!(!edit.take());
                assert_eq!(a(), Some(0.3));

                // A real clear unlists a; typed again, it is as it was.
                notify("");
                idle();
                assert_eq!(told.get(), 3);
                assert!(graph.borrow().variables().is_empty());
                notify("y = a*x+1");
                idle();
                assert_eq!(a(), Some(0.3));
            })
            .unwrap();
    }
}
