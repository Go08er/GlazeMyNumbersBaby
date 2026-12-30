//! `GraphView` — renders a `graphing::Graph` with GSK paths.
//!
//! Drawn from the style's `graph.canvas` (docs/theming.md, "Graphing"): in
//! the base look DGMNB's canvas (a surface card with a 1 px border, a
//! faint grid, the axes, DGMNB's labels, flat curves, a trace dot with a
//! halo and a value bubble); a theme can give it a gradient, a glow under
//! the curves, a dashed cross-hair, a ring round the dot. Curves can draw
//! themselves in (`motion.graph_draw`) and the view glide to a new zoom
//! (`motion.graph_zoom`). Drag to pan, scroll or pinch to zoom.
//!
//! The view is fitted to the graph until it is set by hand (zoomed, panned,
//! its ranges typed), and again once [`GraphView::toggle_fit`] says so.
//! Tracing lasts while the graph has the focus, the arrows moving its
//! cursor (`appcore::graph::TraceKeys`).

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use graphing::equation::LineStyle;
use graphing::graph::EquationPlot;
use graphing::grid::Grid;
use graphing::trace::TracePoint;
use graphing::{EquationId, Graph, Polyline, Viewport};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk, pango};

use appcore::color::{guessed, over};
use appcore::graph::{
    Areas, KeyLayout, Known, Stripes, TRACE_TICK, TraceKeys, crisp, guess_width, trace_cursor,
    trace_ticks,
};
use appcore::metrics::{graph as mg, shape};
use appcore::plots::{LeftOut, Plan, PlotJobs};
use gmnb_theme::Style;
use gmnb_theme::types::{
    Border, Fill, Font, GradientKind, Paint, Rgba, Shadow, TRANSPARENT, Text, Value, alpha,
};

use super::animations_enabled;
use super::fit::{draw_line, line_layout};

type ViewportFn = Box<dyn Fn(&Viewport)>;

mod imp {
    use super::*;

    pub struct GraphView {
        pub graph: RefCell<Option<Rc<RefCell<Graph>>>>,
        pub vp: Cell<Option<Viewport>>,
        pub anim: Cell<Option<(Viewport, Viewport, Instant)>>,
        /// The geometry shown, and the plot requests and worker job that
        /// replace it.
        pub jobs: RefCell<PlotJobs>,
        /// What `jobs` shows, as paths on the canvas.
        pub paths: KeptPaths,
        /// Heavy plots alone, at the surface's scale, and where in a device
        /// pixel the graph began in it.
        pub picture: RefCell<Option<(f64, [f64; 2], gdk::Texture)>>,
        /// The equations of which not all is certain: what the key explains,
        /// and assistive technology is told.
        pub left_out: RefCell<LeftOut>,
        /// The key as last drawn, and what its rows stand for.
        pub key: RefCell<Option<(KeyLayout, Vec<Known>)>>,
        pub dirty: Cell<bool>,
        pub colors: RefCell<HashMap<EquationId, [f32; 3]>>,
        pub style: RefCell<Option<Rc<Style>>>,
        /// `motion.graph_draw` and `motion.graph_zoom`, in seconds (0:
        /// none).
        pub draw_secs: Cell<f32>,
        pub zoom_secs: Cell<f32>,
        pub line_width: Cell<f64>,
        pub trace_on: Cell<bool>,
        /// The view was set by hand: edits leave it as it is.
        pub manual: Cell<bool>,
        /// Told when `trace_on` or `manual` changes, for their buttons.
        pub on_mode: RefCell<Option<Box<dyn Fn()>>>,
        /// Where the pointer is, for the wheel's zoom.
        pub pointer: Cell<Option<(f64, f64)>>,
        /// The trace cursor, once the pointer or the arrows have moved it.
        pub trace_at: Cell<Option<(f64, f64)>>,
        pub trace_keys: Cell<TraceKeys>,
        /// The held arrows' ticks.
        pub trace_tick: RefCell<Option<glib::SourceId>>,
        pub trace: RefCell<Option<(EquationId, TracePoint)>>,
        pub draw_in: RefCell<HashMap<EquationId, Instant>>,
        pub drag_origin: Cell<Option<Viewport>>,
        /// A wheel step or a slider change has no matching release here.
        pub step_end: RefCell<Option<glib::SourceId>>,
        pub halo_hidden: Cell<bool>,
        pub halo_fade: Cell<Option<Instant>>,
        pub zoom_origin: Cell<Option<(Viewport, f64, f64)>>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
        /// The window asked whether it can be seen.
        pub suspended: RefCell<Option<(glib::WeakRef<gtk::Window>, glib::SignalHandlerId)>>,
        pub scale: RefCell<Option<(gdk::Surface, glib::SignalHandlerId)>>,
        pub on_viewport: RefCell<Vec<ViewportFn>>,
        pub fitted: Cell<bool>,
    }

    impl Default for GraphView {
        fn default() -> Self {
            Self {
                graph: RefCell::new(None),
                vp: Cell::new(None),
                anim: Cell::new(None),
                jobs: RefCell::default(),
                paths: KeptPaths::default(),
                picture: RefCell::default(),
                left_out: RefCell::default(),
                key: RefCell::default(),
                dirty: Cell::new(true),
                colors: RefCell::default(),
                style: RefCell::default(),
                draw_secs: Cell::new(0.0),
                zoom_secs: Cell::new(0.0),
                line_width: Cell::new(graphing::graph::DEFAULT_LINE_WIDTH),
                trace_on: Cell::new(false),
                manual: Cell::new(false),
                on_mode: RefCell::default(),
                pointer: Cell::new(None),
                trace_at: Cell::new(None),
                trace_keys: Cell::default(),
                trace_tick: RefCell::default(),
                trace: RefCell::new(None),
                draw_in: RefCell::default(),
                drag_origin: Cell::new(None),
                step_end: RefCell::default(),
                halo_hidden: Cell::new(false),
                halo_fade: Cell::new(None),
                zoom_origin: Cell::new(None),
                tick: RefCell::new(None),
                suspended: RefCell::default(),
                scale: RefCell::default(),
                on_viewport: RefCell::default(),
                fitted: Cell::new(false),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GraphView {
        const NAME: &'static str = "GmnbGraphView";
        type Type = super::GraphView;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("graphview");
            klass.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for GraphView {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup_input();
            self.obj().set_focusable(true);
            self.obj().set_has_tooltip(true);
            // Screenshot/dev hook: trace at a fixed position "x,y".
            if let Some((x, y)) = std::env::var("GMNB_GRAPH_POINTER").ok().and_then(|v| {
                let (a, b) = v.split_once(',')?;
                Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
            }) {
                self.trace_at.set(Some((x, y)));
                self.trace_on.set(true);
            }
            self.obj()
                .update_property(&[gtk::accessible::Property::Label("Graph")]);
        }
        fn dispose(&self) {
            if let Some(id) = self.tick.take() {
                id.remove();
            }
            self.obj().end_ticks();
            self.obj().cancel_step_end();
            // Its menu, if it is open (the page's).
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for GraphView {
        fn measure(&self, _o: gtk::Orientation, _f: i32) -> (i32, i32, i32, i32) {
            (160, 400, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            let obj = self.obj();
            let (w, h) = (width as f64, height as f64);
            let vp = match self.vp.get() {
                Some(vp) if self.fitted.get() => vp.with_size(w, h),
                _ => {
                    self.fitted.set(true);
                    obj.fitted_viewport(w, h)
                }
            };
            if self.vp.get() != Some(vp) {
                self.drag_origin.set(None);
                // The point traced is found again as it is drawn: the cursor
                // is on another place of the graph now.
                self.trace.take();
            }
            self.vp.set(Some(vp));
            self.dirty.set(true);
        }

        /// GTK can reuse the last snapshot when only the fractional scale
        /// changes. The texture in it would still have the old resolution.
        fn map(&self) {
            self.parent_map();
            if let Some(surface) = self.obj().native().and_then(|n| n.surface()) {
                let graph = self.obj().downgrade();
                let id = surface.connect_scale_notify(move |_| {
                    if let Some(graph) = graph.upgrade() {
                        graph.queue_draw();
                    }
                });
                self.scale.replace(Some((surface, id)));
            }
        }

        /// Off screen, it plots nothing and keeps no paths: both are made
        /// again when it is next drawn.
        fn unmap(&self) {
            if let Some((surface, id)) = self.scale.take() {
                surface.disconnect(id);
            }
            self.parent_unmap();
            self.paths.forget();
            self.obj().stop_plotting();
        }

        /// Nor does it while its window can't be seen.
        fn root(&self) {
            self.parent_root();
            let window = self.obj().root().and_downcast::<gtk::Window>();
            let graph = self.obj().downgrade();
            let id = window.map(|window| {
                let id = window.connect_suspended_notify(move |window| {
                    let Some(graph) = graph.upgrade() else { return };
                    if window.is_suspended() {
                        graph.stop_plotting();
                    } else {
                        graph.queue_draw();
                    }
                });
                (window.downgrade(), id)
            });
            self.suspended.replace(id);
        }

        fn unroot(&self) {
            if let Some((window, id)) = self.suspended.take()
                && let Some(window) = window.upgrade()
            {
                window.disconnect(id);
            }
            self.parent_unroot();
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            self.obj().draw(s, true);
        }

        /// What a row of the key says beside its words. (For the whole key, so
        /// that GTK doesn't show it over the row it is about.)
        fn query_tooltip(&self, x: i32, y: i32, _keyboard: bool, tooltip: &gtk::Tooltip) -> bool {
            let key = self.key.borrow();
            let tip = key.as_ref().and_then(|(at, rows)| {
                let [x0, y0, w, h] = at.bubble.map(|v| v as i32);
                tooltip.set_tip_area(&gdk::Rectangle::new(x0, y0, w, h));
                rows.get(at.row_at(x as f32, y as f32)?)?.tip()
            });
            tooltip.set_text(tip);
            tip.is_some()
        }
    }
}

glib::wrapper! {
    pub struct GraphView(ObjectSubclass<imp::GraphView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for GraphView {
    fn default() -> Self {
        glib::Object::new()
    }
}

fn lerp_vp(a: &Viewport, b: &Viewport, t: f64) -> Viewport {
    let l = |x: f64, y: f64| x + (y - x) * t;
    Viewport::new(
        l(a.x_min, b.x_min),
        l(a.x_max, b.x_max),
        l(a.y_min, b.y_min),
        l(a.y_max, b.y_max),
        b.width,
        b.height,
    )
}

impl GraphView {
    pub fn set_graph(&self, graph: Rc<RefCell<Graph>>) {
        self.imp().graph.replace(Some(graph));
        self.invalidate();
    }

    pub fn set_style(&self, style: &Rc<Style>) {
        self.imp().picture.take();
        let imp = self.imp();
        imp.draw_secs
            .set(style.number("motion.graph_draw") / 1000.0);
        imp.zoom_secs
            .set(style.number("motion.graph_zoom") / 1000.0);
        if outline(style).is_none() {
            self.cancel_step_end();
        }
        imp.style.replace(Some(style.clone()));
        self.queue_draw();
    }

    pub fn set_color(&self, id: EquationId, color: [f32; 3]) {
        self.imp().picture.take();
        self.imp().colors.borrow_mut().insert(id, color);
        self.queue_draw();
    }

    /// Drop a removed equation's colour.
    pub fn forget_color(&self, id: EquationId) {
        self.imp().picture.take();
        self.imp().colors.borrow_mut().remove(&id);
    }

    pub fn set_line_width(&self, w: f64) {
        self.imp().picture.take();
        self.imp().line_width.set(w);
        self.queue_draw();
    }

    pub fn line_width(&self) -> f64 {
        self.imp().line_width.get()
    }

    fn quick_plot(&self) -> bool {
        self.imp()
            .graph
            .borrow()
            .as_ref()
            .is_some_and(|g| g.borrow().quick_plot())
    }

    pub fn toggle_verification(&self) {
        let imp = self.imp();
        let graph = imp.graph.borrow();
        let Some(g) = graph.as_ref() else { return };
        let verify = g.borrow().quick_plot();
        // Change the notice on the click, even while a worker finishes
        // cancelling. Only the new picture can supply a verified key.
        let left = match imp.vp.get() {
            Some(vp) if !verify => imp.jobs.borrow().left_out(&vp),
            _ => LeftOut::default(),
        };
        imp.jobs
            .borrow_mut()
            .set_verification(&mut g.borrow_mut(), verify);
        imp.left_out.take();
        imp.key.take();
        self.set_key(left);
        self.discard_drawing();
    }

    /// A variable changed through its slider or number field.
    pub fn variable_changed(&self) {
        self.step();
        self.invalidate();
    }

    /// Re-sample everything (equations, variables or units changed).
    pub fn invalidate(&self) {
        self.imp().jobs.borrow_mut().graph_changed();
        self.discard_drawing();
    }

    fn discard_drawing(&self) {
        self.imp().picture.take();
        self.imp().paths.forget();
        self.imp().trace.take();
        self.imp().dirty.set(true);
        self.queue_draw();
    }

    /// Have `id`'s curve trace itself in.
    pub fn animate_draw(&self, id: EquationId) {
        self.imp().picture.take();
        if animations_enabled() && self.imp().draw_secs.get() > 0.0 {
            self.imp().draw_in.borrow_mut().insert(id, Instant::now());
            self.ensure_ticking();
        }
    }

    /// Whether some of the plots shown is a guess, a second picture is to
    /// come, and what the key says.
    pub fn certainty(&self) -> (bool, bool, String) {
        let imp = self.imp();
        let jobs = imp.jobs.borrow();
        let guess = imp
            .vp
            .get()
            .is_some_and(|vp| !jobs.left_out(&vp).is_empty());
        (
            guess,
            !jobs.is_settled(),
            self.plot_description(&imp.left_out.borrow()),
        )
    }

    /// Calls `f` when tracing starts or ends and when the view becomes
    /// manual or automatic, for the buttons that show them.
    pub fn connect_mode(&self, f: impl Fn() + 'static) {
        self.imp().on_mode.replace(Some(Box::new(f)));
    }

    fn tell_mode(&self) {
        if let Some(f) = self.imp().on_mode.borrow().as_ref() {
            f();
        }
    }

    pub fn is_tracing(&self) -> bool {
        self.imp().trace_on.get()
    }

    /// The point traced, as its bubble has it.
    pub fn traced(&self) -> Option<String> {
        self.imp().trace.borrow().as_ref().map(|(_, t)| t.text())
    }

    /// Starts tracing, the focus on the graph, or ends it (as the focus
    /// leaving the graph does), the arrows let go of; the cursor stays
    /// where it was for the next time.
    pub fn set_trace(&self, on: bool) {
        let imp = self.imp();
        let was = imp.trace_on.replace(on);
        if on {
            self.grab_focus();
            self.update_trace();
        } else {
            imp.trace.replace(None);
            imp.trace_keys.set(TraceKeys::default());
            self.end_ticks();
        }
        self.queue_draw();
        if was != on {
            self.tell_mode();
        }
    }

    fn size(&self) -> (f64, f64) {
        (f64::from(self.width()), f64::from(self.height()))
    }

    /// An arrow went down or came up: held, they move the trace cursor on
    /// every tick; let go of, the point traced is told.
    fn arrows_held(&self) {
        let imp = self.imp();
        if imp.trace_keys.get().held() {
            if imp.trace_tick.borrow().is_none() {
                let weak = self.downgrade();
                let mut due = Instant::now() + TRACE_TICK;
                let ticks = move || {
                    if let Some(g) = weak.upgrade() {
                        let (ticks, next) = trace_ticks(due, Instant::now());
                        due = next;
                        for _ in 0..ticks {
                            g.trace_step();
                        }
                    }
                    glib::ControlFlow::Continue
                };
                // After a frame waiting to be drawn: steps slower than a
                // tick would otherwise keep every one from it.
                let after = glib::Priority::DEFAULT_IDLE;
                let id = glib::timeout_add_local_full(TRACE_TICK, after, ticks);
                imp.trace_tick.replace(Some(id));
            }
        } else if self.end_ticks()
            && let Some((_, t)) = imp.trace.borrow().as_ref()
        {
            crate::a11y::announce(self, &t.spoken_text());
        }
    }

    /// Whether the arrows were moving the cursor; they no longer are.
    fn end_ticks(&self) -> bool {
        let id = self.imp().trace_tick.take();
        id.map(glib::SourceId::remove).is_some()
    }

    /// A tick with arrows held: they move the trace cursor, traced or not,
    /// and the traced point follows.
    fn trace_step(&self) {
        let imp = self.imp();
        let (size, keys) = (self.size(), imp.trace_keys.get());
        let at = keys.step(trace_cursor(imp.trace_at.get(), size), size);
        imp.trace_at.set(Some(at));
        if !self.is_tracing() {
            return;
        }
        self.update_trace();
        if let Some((_, t)) = imp.trace.borrow().as_ref() {
            let on_curve = keys.follow(at, (t.screen_x, t.screen_y), size);
            imp.trace_at.set(Some(on_curve));
        }
        self.queue_draw();
    }

    pub fn viewport(&self) -> Option<Viewport> {
        self.imp().vp.get()
    }

    pub fn connect_viewport_changed(&self, f: impl Fn(&Viewport) + 'static) {
        self.imp().on_viewport.borrow_mut().push(Box::new(f));
    }

    fn notify_viewport(&self) {
        if let Some(vp) = self.imp().vp.get() {
            for f in self.imp().on_viewport.borrow().iter() {
                f(&vp);
            }
        }
    }

    fn fitted_viewport(&self, w: f64, h: f64) -> Viewport {
        match self.imp().graph.borrow().as_ref() {
            Some(g) => g.borrow().fit_viewport(w, h),
            None => Viewport::default_for_size(w, h),
        }
    }

    fn set_vp(&self, vp: Viewport) {
        self.imp().vp.set(Some(vp));
        self.imp().dirty.set(true);
        self.update_trace();
        self.queue_draw();
        self.notify_viewport();
    }

    /// Animate to `target` (or jump when animations are off).
    fn animate_to(&self, target: Viewport) {
        let Some(cur) = self.imp().vp.get() else {
            return;
        };
        self.imp().anim.set(None);
        if cur == target {
            return;
        }
        if animations_enabled() && self.imp().zoom_secs.get() > 0.0 {
            self.imp().anim.set(Some((cur, target, Instant::now())));
            self.ensure_ticking();
        } else {
            self.set_vp(target);
        }
    }

    pub fn zoom_in(&self) {
        if let Some(mut vp) = self.imp().vp.get() {
            for _ in 0..4 {
                vp.zoom_in();
            }
            self.set_manual(true);
            self.animate_to(vp);
        }
    }

    pub fn zoom_out(&self) {
        if let Some(mut vp) = self.imp().vp.get() {
            for _ in 0..4 {
                vp.zoom_out();
            }
            self.set_manual(true);
            self.animate_to(vp);
        }
    }

    /// The view is set by hand from now on, or fitted to the graph.
    fn set_manual(&self, manual: bool) {
        if self.imp().manual.replace(manual) != manual {
            self.tell_mode();
        }
    }

    pub fn is_manual(&self) -> bool {
        self.imp().manual.get()
    }

    /// The automatic best fit ("Reset view").
    pub fn reset_view(&self) {
        self.set_manual(false);
        let (w, h) = self.size();
        if w > 0.0 {
            self.animate_to(self.fitted_viewport(w, h));
        }
    }

    /// Ctrl+0 and its button: from the view set by hand to the automatic
    /// one, which is fitted again; from that to the view it shows, kept as
    /// if set by hand (upstream's GraphViewButton_Click resets the grid on
    /// entering the automatic one alone, GraphingCalculator.xaml.cs:845-
    /// 865).
    pub fn toggle_fit(&self) {
        if self.is_manual() {
            self.reset_view();
        } else {
            self.set_manual(true);
        }
    }

    pub fn set_ranges(&self, x_min: f64, x_max: f64, y_min: f64, y_max: f64) -> bool {
        let Some(mut vp) = self.imp().vp.get() else {
            return false;
        };
        if vp.set_display_ranges(x_min, x_max, y_min, y_max).is_ok() {
            self.set_manual(true);
            self.animate_to(vp);
            true
        } else {
            false
        }
    }

    fn ensure_ticking(&self) {
        if self.imp().tick.borrow().is_some() {
            return;
        }
        let id = self.add_tick_callback(|g, _| {
            let imp = g.imp();
            if let Some((from, to, start)) = imp.anim.get() {
                let secs = imp.zoom_secs.get().max(1e-3);
                let p = (start.elapsed().as_secs_f32() / secs).min(1.0);
                let e = 1.0 - (1.0 - p as f64).powi(3);
                g.set_vp(lerp_vp(&from, &to, e));
                if p >= 1.0 {
                    imp.anim.set(None);
                }
            }
            let draw = imp.draw_secs.get();
            imp.draw_in
                .borrow_mut()
                .retain(|_, t| t.elapsed().as_secs_f32() < draw);
            g.queue_draw();
            let fading = imp.halo_fade.get().is_some_and(|t| t.elapsed() < HALO_FADE);
            if !fading && imp.anim.get().is_none() && imp.draw_in.borrow().is_empty() {
                imp.halo_fade.set(None);
                imp.tick.replace(None);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        self.imp().tick.replace(Some(id));
    }

    fn cancel_step_end(&self) {
        if let Some(id) = self.imp().step_end.take() {
            id.remove();
        }
    }

    // Wheel and slider steps can be several frames apart. Keep the same
    // outline until the last step, even when a plot finishes in between.
    fn step(&self) {
        self.cancel_step_end();
        let style = self.imp().style.borrow();
        if !self.is_mapped() || style.as_deref().and_then(outline).is_none() {
            return;
        }
        let weak = self.downgrade();
        let id = glib::timeout_add_local_once(Duration::from_millis(150), move || {
            if let Some(g) = weak.upgrade() {
                g.imp().step_end.take();
                g.end_move();
            }
        });
        self.imp().step_end.replace(Some(id));
    }

    fn end_move(&self) {
        if self.imp().halo_hidden.get() {
            self.queue_draw();
        }
    }

    fn setup_input(&self) {
        let drag = gtk::GestureDrag::new();
        let weak = self.downgrade();
        drag.connect_drag_begin(move |_, _, _| {
            if let Some(g) = weak.upgrade() {
                g.imp().anim.set(None);
                g.imp().drag_origin.set(g.imp().vp.get());
                g.grab_focus();
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_update(move |_, dx, dy| {
            if let Some(g) = weak.upgrade()
                && let Some(mut vp) = g.imp().drag_origin.get()
            {
                vp.pan_pixels(dx, dy);
                g.set_manual(true);
                g.set_vp(vp);
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(g) = weak.upgrade() {
                g.imp().drag_origin.take();
                g.end_move();
            }
        });
        self.add_controller(drag);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let weak = self.downgrade();
        scroll.connect_scroll(move |scroll, _dx, dy| {
            let Some(g) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let Some(mut vp) = g.imp().vp.get() else {
                return glib::Propagation::Proceed;
            };
            let center = (vp.width / 2.0, vp.height / 2.0);
            let (px, py) = g.imp().pointer.get().unwrap_or(center);
            vp.wheel_zoom(px, py, wheel_delta(scroll.unit(), dy));
            if Some(vp) != g.imp().vp.get() {
                g.imp().anim.set(None);
                g.step();
                g.set_manual(true);
                g.set_vp(vp);
            }
            glib::Propagation::Stop
        });
        self.add_controller(scroll);

        let zoom = gtk::GestureZoom::new();
        let weak = self.downgrade();
        zoom.connect_begin(move |z, _| {
            if let Some(g) = weak.upgrade()
                && let (Some(vp), Some((cx, cy))) = (g.imp().vp.get(), z.bounding_box_center())
            {
                g.imp().anim.set(None);
                g.imp().zoom_origin.set(Some((vp, cx, cy)));
            }
        });
        let weak = self.downgrade();
        zoom.connect_scale_changed(move |_, scale| {
            if let Some(g) = weak.upgrade()
                && let Some((mut vp, cx, cy)) = g.imp().zoom_origin.get()
            {
                vp.zoom_about_pixel(cx, cy, 1.0 / scale.max(0.05));
                g.set_manual(true);
                g.set_vp(vp);
            }
        });
        let weak = self.downgrade();
        zoom.connect_end(move |_, _| {
            if let Some(g) = weak.upgrade() {
                g.imp().zoom_origin.take();
                g.end_move();
            }
        });
        self.add_controller(zoom);

        // The arrows, held, move the trace cursor, Shift or not as it is
        // at each tick.
        let keys = gtk::EventControllerKey::new();
        let weak = self.downgrade();
        let key = move |key: gdk::Key, code, mods, down| {
            let Some(g) = weak.upgrade() else {
                return false;
            };
            let mut held = g.imp().trace_keys.get();
            let arrow = match key {
                gdk::Key::Shift_L | gdk::Key::Shift_R => {
                    held.shift = down;
                    false
                }
                _ => {
                    crate::keymap::key_press(key, code, mods).is_some_and(|kp| held.key(&kp, down))
                }
            };
            g.imp().trace_keys.set(held);
            if arrow {
                g.arrows_held();
            }
            arrow
        };
        let released = key.clone();
        keys.connect_key_pressed(move |_, k, code, mods| key(k, code, mods, true).into());
        keys.connect_key_released(move |_, k, code, mods| {
            released(k, code, mods, false);
        });
        self.add_controller(keys);

        // Tracing ends as the graph loses the focus, to another widget, to
        // its own menu (a widget in it) or with the window's, which GTK
        // tells it of too (GraphingControl_LostFocus,
        // GraphingCalculator.xaml.cs:498-513).
        let focus = gtk::EventControllerFocus::new();
        let weak = self.downgrade();
        focus.connect_is_focus_notify(move |focus| {
            if let Some(g) = weak.upgrade()
                && !focus.is_focus()
            {
                g.set_trace(false);
            }
        });
        self.add_controller(focus);

        let motion = gtk::EventControllerMotion::new();
        let weak = self.downgrade();
        motion.connect_enter(move |_, x, y| {
            if let Some(g) = weak.upgrade() {
                g.imp().pointer.set(Some((x, y)));
            }
        });
        let weak = self.downgrade();
        motion.connect_motion(move |_, x, y| {
            if let Some(g) = weak.upgrade() {
                g.imp().pointer.set(Some((x, y)));
                if g.is_tracing() {
                    g.imp().trace_at.set(Some((x, y)));
                    g.update_trace();
                    g.queue_draw();
                }
            }
        });
        let weak = self.downgrade();
        motion.connect_leave(move |_| {
            if let Some(g) = weak.upgrade() {
                g.imp().pointer.set(None);
            }
        });
        self.add_controller(motion);
    }

    fn replot_if_dirty(&self) {
        let imp = self.imp();
        if !imp.dirty.replace(false) {
            return;
        }
        let (Some(vp), Some(graph)) = (imp.vp.get(), imp.graph.borrow().clone()) else {
            return;
        };
        let plan = imp.jobs.borrow_mut().request(&graph.borrow(), &vp);
        match plan {
            Plan::Shown => self.plots_changed(),
            Plan::Wait => {}
            Plan::Worker(job, cancel, pass) => {
                // Heavy graph: plot on a worker and keep drawing the last
                // result (curves are in graph coordinates, so they still
                // line up while panning).
                let graph = graph.borrow().clone();
                let weak = self.downgrade();
                glib::spawn_future_local(async move {
                    let plots = gio::spawn_blocking(move || pass.plot(&graph, &vp, &cancel)).await;
                    let Some(this) = weak.upgrade() else { return };
                    let imp = this.imp();
                    if imp.jobs.borrow_mut().finish(job, plots.ok().flatten()) {
                        imp.dirty.set(true);
                    }
                    this.plots_changed();
                    this.update_trace();
                    this.queue_draw();
                });
            }
        }
    }

    /// Nobody sees it: the plot under way is made again when it is next drawn.
    fn stop_plotting(&self) {
        self.cancel_step_end();
        self.imp().halo_hidden.set(false);
        self.imp().halo_fade.set(None);
        self.imp().picture.take();
        if self.imp().jobs.borrow_mut().cancel() {
            self.imp().dirty.set(true);
        }
    }

    fn plot_description(&self, left: &LeftOut) -> String {
        if self.quick_plot() {
            left.quick_note().into()
        } else {
            left.spoken()
        }
    }

    /// When the plots change, refresh their paths, key and description.
    fn plots_changed(&self) {
        let imp = self.imp();
        imp.picture.take();
        imp.paths.forget();
        let Some(vp) = imp.vp.get() else { return };
        let Some(left_out) = imp
            .jobs
            .borrow_mut()
            .key_update(&vp, &imp.left_out.borrow())
        else {
            return;
        };
        self.set_key(left_out);
    }

    fn set_key(&self, left_out: LeftOut) {
        let before = self.imp().left_out.replace(left_out.clone());
        let note = self.plot_description(&left_out);
        self.update_property(&[gtk::accessible::Property::Description(&note)]);
        let news = if self.quick_plot() {
            before.is_empty() && !left_out.is_empty()
        } else {
            left_out.is_news(&before)
        };
        if news && let Some(window) = self.root() {
            // From the window: GTK drops what a widget says before a screen
            // reader has asked for it, and nobody may have been to the graph.
            crate::a11y::announce(window.upcast_ref::<gtk::Widget>(), &note);
        }
    }

    /// The points a group of a curve's lines has at most ([`groups`]), for
    /// the renderer the window has now. GTK's cairo renderer takes far
    /// longer over one path of them all (`y = sin(50x)`, `sin(x² + y²) =
    /// cos(xy)`). The others keep a picture of each path they draw, and
    /// many groups are many pictures: they get one path.
    fn group_points(&self) -> usize {
        let renderer = self.native().and_then(|n| n.renderer());
        if renderer.is_some_and(|r| r.is::<gsk::CairoRenderer>()) {
            1000
        } else {
            usize::MAX
        }
    }

    fn update_trace(&self) {
        let imp = self.imp();
        if !imp.trace_on.get() {
            return;
        }
        self.replot_if_dirty();
        let (Some(vp), Some(graph)) = (imp.vp.get(), imp.graph.borrow().clone()) else {
            return;
        };
        let (px, py) = trace_cursor(imp.trace_at.get(), self.size());
        let t = graph.borrow().trace(
            &vp,
            &imp.jobs.borrow().plots,
            px,
            py,
            graphing::trace::DEFAULT_TRACE_RADIUS_PX,
        );
        imp.trace.replace(t);
    }

    /// Render the current graph into a texture (for "copy graph").
    pub fn to_texture(&self) -> Option<gtk::gdk::Texture> {
        let (w, h) = (self.width() as f32, self.height() as f32);
        let snapshot = gtk::Snapshot::new();
        self.draw(&snapshot, false);
        let node = snapshot.to_node()?;
        let renderer = self.native()?.renderer()?;
        Some(renderer.render_texture(&node, Some(&graphene::Rect::new(0.0, 0.0, w, h))))
    }

    /// A label's line in the style's `graph.canvas.label` font.
    fn label_layout(&self, text: &str, font: &Font) -> pango::Layout {
        line_layout(&self.pango_context(), text, font, font.size, false)
    }

    /// The height of `font`'s capitals (what DGMNB centres a line on).
    fn cap(&self, font: &Font) -> f32 {
        let (ink, _) = self.label_layout("H", font).extents();
        ink.height() as f32 / pango::SCALE as f32
    }

    fn draw(&self, s: &gtk::Snapshot, on_screen: bool) {
        let imp = self.imp();
        let Some(style) = imp.style.borrow().clone() else {
            return;
        };
        let mut look = Look::of(&style);
        if !on_screen {
            // A copied picture has no window behind it to show through.
            look.background = on_ground(look.background, style.tokens.colors.bg);
        }
        let (w, h) = (self.width() as f32, self.height() as f32);
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        self.replot_if_dirty();
        if imp.trace.borrow().is_none() {
            self.update_trace();
        }
        let Some(vp) = imp.vp.get() else { return };
        let bounds = graphene::Rect::new(0.0, 0.0, w, h);
        let rr = gsk::RoundedRect::from_rect(bounds, look.radius);

        // The canvas.
        s.push_rounded_clip(&rr);
        paint_rect(s, &look.background, &bounds);

        // Grid, each line as a rectangle: GTK draws one itself, and strokes a
        // path on the processor.
        let grid = Grid::for_viewport(&vp);
        let to_sx = |x: f64| vp.to_screen(x, 0.0).0 as f32;
        let to_sy = |y: f64| vp.to_screen(0.0, y).1 as f32;
        let down = |x: f32, color: &gdk::RGBA, width: f32| {
            s.append_color(color, &graphene::Rect::new(x - width / 2.0, 0.0, width, h));
        };
        let across = |y: f32, color: &gdk::RGBA, width: f32| {
            s.append_color(color, &graphene::Rect::new(0.0, y - width / 2.0, w, width));
        };
        let (minor, major) = (rgba(look.grid_minor), rgba(look.grid_major));
        for x in &grid.x.minor {
            down(to_sx(*x), &minor, mg::GRID_WIDTH);
        }
        for y in &grid.y.minor {
            across(to_sy(*y), &minor, mg::GRID_WIDTH);
        }
        for t in &grid.x.major {
            down(to_sx(t.value), &major, mg::GRID_WIDTH);
        }
        for t in &grid.y.major {
            across(to_sy(t.value), &major, mg::GRID_WIDTH);
        }
        let (ax, ay) = (to_sx(0.0), to_sy(0.0));
        let axes = |color, width| {
            if (0.0..=w).contains(&ax) {
                down(ax, &color, width);
            }
            if (0.0..=h).contains(&ay) {
                across(ay, &color, width);
            }
        };
        if let Some(edge) = look.outline {
            // Keep the axes quieter than the curves.
            let faint = alpha(edge.color, edge.color[3].powi(2));
            axes(rgba(faint), look.axis.1 + 1.5 * edge.width);
        }
        axes(rgba(look.axis.0), look.axis.1);
        // Labels hug the axes, or the edges when an axis is off-screen
        // (DGMNB's offsets).
        let label_color = rgba(look.label.color);
        let font = &look.label.font;
        let cap = self.cap(font);
        let label = |layout: &pango::Layout, x: f32, baseline: f32| {
            if let Some(edge) = look.outline {
                let (ink, _) = layout.pixel_extents();
                let top = baseline - layout.baseline() as f32 / pango::SCALE as f32;
                let pad = edge.width;
                let rect = graphene::Rect::new(
                    x + ink.x() as f32 - pad,
                    top + ink.y() as f32 - pad,
                    ink.width() as f32 + 2.0 * pad,
                    ink.height() as f32 + 2.0 * pad,
                );
                s.push_rounded_clip(&gsk::RoundedRect::from_rect(rect, 2.5 * pad));
                s.append_color(&rgba(edge.color), &rect);
                s.pop();
            }
            draw_line(s, layout, x, baseline, &label_color);
        };
        let ly = ay.clamp(4.0, h - 18.0);
        for t in &grid.x.major {
            if t.value.abs() < 1e-12 {
                continue;
            }
            let layout = self.label_layout(&t.label, font);
            let lw = layout_width(&layout);
            let sx = to_sx(t.value) - lw / 2.0;
            if sx < 4.0 || sx + lw > w - 4.0 {
                continue;
            }
            label(&layout, sx, (ly + 4.0 + cap).round());
        }
        let lx = ax.clamp(4.0, w - 40.0);
        for t in &grid.y.major {
            if t.value.abs() < 1e-12 {
                continue;
            }
            let layout = self.label_layout(&t.label, font);
            let lw = layout_width(&layout);
            let x = if lx + 6.0 + lw > w {
                lx - 6.0 - lw
            } else {
                lx + 6.0
            };
            let y = to_sy(t.value);
            if y < 10.0 || y > h - 10.0 {
                continue;
            }
            label(&layout, x, (y + cap / 2.0).round());
        }

        // Copies and a heavy plot's texture keep the full halo.
        let was_hidden = on_screen && imp.halo_hidden.take();
        let paths = if on_screen && let Some(paths) = self.draw_picture(s, &style, &look, &vp) {
            paths
        } else {
            let mut halo = look.outline;
            if on_screen && let Some(edge) = &mut halo {
                if imp.step_end.borrow().is_some()
                    || imp.drag_origin.get().is_some()
                    || imp.zoom_origin.get().is_some()
                    || imp.anim.get().is_some()
                {
                    imp.halo_hidden.set(true);
                    imp.halo_fade.set(None);
                    halo = None;
                } else if was_hidden && animations_enabled() {
                    imp.halo_fade.set(Some(Instant::now()));
                    self.ensure_ticking();
                    halo = None;
                } else if let Some(t) = imp.halo_fade.get() {
                    edge.color[3] *= t.elapsed().div_duration_f32(HALO_FADE).min(1.0);
                }
            }
            let paths = self.paths(&vp);
            self.draw_plots(s, &style, &look, &vp, &paths, halo);
            paths
        };
        // The screen's key can wait for the second picture. A copy has the key
        // to the plots it shows: nothing puts it right later.
        let left_out = if on_screen {
            imp.left_out.borrow().clone()
        } else {
            imp.jobs.borrow().left_out(&vp)
        };
        // The sibling above the graph is the toolbar. A copy omits it.
        let tools = self.next_sibling().filter(|_| on_screen).and_then(|tools| {
            let b = tools.compute_bounds(self)?;
            let left = self.direction() == gtk::TextDirection::Rtl;
            let edge = if left { b.x() + b.width() } else { b.x() };
            Some((edge, b.y() + b.height(), left))
        });
        let key = self.draw_key(s, &style, &look, &paths, &left_out, tools);
        let key_at = key.as_ref().map(|(key, _)| key.bubble);
        if on_screen {
            imp.key.replace(key);
        }

        // Trace.
        if let Some((id, tp)) = imp.trace.borrow().as_ref() {
            let color = self
                .color(*id)
                .unwrap_or_else(|| rgb3(style.tokens.colors.accent));
            let (sx, sy) = (tp.screen_x as f32, tp.screen_y as f32);
            let hair = rgba3(color, look.hair_opacity);
            let st = gsk::Stroke::new(mg::HAIR_WIDTH);
            st.set_line_cap(gsk::LineCap::Round);
            // (GSK refuses a dash that never draws or never moves on: a
            // theme's `{0, 0}` is a solid line, as `draw:stroke` takes it.)
            if let Some((dash, gap)) = look.hair_dash.filter(|(d, g)| d + g > 0.0) {
                st.set_dash(&[dash, gap]);
            }
            for (x0, y0, x1, y1) in [(sx, 0.0, sx, h), (0.0, sy, w, sy)] {
                let b = gsk::PathBuilder::new();
                b.move_to(x0, y0);
                b.line_to(x1, y1);
                s.append_stroke(&b.to_path(), &st, &hair);
            }
            let r = graphing::graph::trace_point_radius(imp.line_width.get()) as f32
                + mg::TRACE_DOT_ADD;
            let disc = |radius: f32, c: gtk::gdk::RGBA| {
                let b = gsk::PathBuilder::new();
                b.add_circle(&graphene::Point::new(sx, sy), radius);
                s.append_fill(&b.to_path(), gsk::FillRule::Winding, &c);
            };
            if let Some((grow, halo, opacity)) = look.halo {
                let c = match halo {
                    Some(c) => rgba(alpha(c, opacity)),
                    None => rgba3(color, opacity),
                };
                disc(r + grow, c);
            }
            disc(r, rgba3(color, 1.0));
            if let Some(ring) = look.ring {
                let b = gsk::PathBuilder::new();
                b.add_circle(&graphene::Point::new(sx, sy), r);
                s.append_stroke(
                    &b.to_path(),
                    &gsk::Stroke::new(ring.width),
                    &rgba(ring.color),
                );
            }

            let bubble = &look.bubble;
            let text = tp.text();
            let ((layout, tw), [bx, by, bw, bh]) =
                appcore::graph::trace_bubble((sx, sy), (w, h), tools, key_at, |room| {
                    let layout = self.label_layout(&text, &bubble.font);
                    super::fit::cut_line(&layout, room, appcore::cut::Keep::Point);
                    let tw = layout_width(&layout);
                    ((layout, tw), tw)
                });
            bubble.draw(s, &graphene::Rect::new(bx, by, bw, bh));
            let cap = self.cap(&bubble.font);
            let tx = bx + (bw - tw) / 2.0;
            draw_line(
                s,
                &layout,
                tx,
                (by + bh / 2.0 + cap / 2.0).round(),
                &rgba(bubble.color),
            );
        }
        s.pop();

        // The border, inside the edge.
        if let Some(b) = look.border {
            s.append_border(&rr, &[b.width; 4], &[rgba(b.color); 4]);
        }
    }

    fn color(&self, id: EquationId) -> Option<[f32; 3]> {
        self.imp().colors.borrow().get(&id).copied()
    }

    /// How much of `id`'s curve has drawn itself in, 1 once it all has.
    fn drawn_in(&self, id: EquationId) -> f32 {
        let imp = self.imp();
        let secs = imp.draw_secs.get();
        match imp.draw_in.borrow().get(&id) {
            Some(start) if secs > 0.0 => {
                let p = (start.elapsed().as_secs_f32() / secs).min(1.0);
                1.0 - (1.0 - p).powi(3)
            }
            _ => 1.0,
        }
    }

    /// The colour of the `i`th plot.
    fn plot_color(&self, style: &Style, i: usize, p: &PlotPaths) -> [f32; 3] {
        let series = &style.tokens.colors.series;
        self.color(p.id)
            .unwrap_or_else(|| rgb3(series[i % series.len()]))
    }

    fn line_style(&self, id: EquationId) -> LineStyle {
        match self.imp().graph.borrow().as_ref() {
            Some(g) => g.borrow().line_style(id),
            None => LineStyle::default(),
        }
    }

    fn paths(&self, vp: &Viewport) -> Rc<Paths> {
        let imp = self.imp();
        imp.paths.get(
            self.quick_plot(),
            &imp.jobs.borrow().plots,
            vp,
            imp.line_width.get(),
            self.group_points(),
        )
    }

    /// Keep the paths in the plot's original view. Rendering their normal
    /// snapshot on the window's renderer includes the theme's glow and masks.
    fn draw_picture(
        &self,
        s: &gtk::Snapshot,
        style: &Style,
        look: &Look,
        vp: &Viewport,
    ) -> Option<Rc<Paths>> {
        let imp = self.imp();
        if !imp.draw_in.borrow().is_empty() {
            return None;
        }
        let native = self.native()?;
        let scale = native.surface()?.scale();
        let (from, dx, dy) = imp.jobs.borrow().picture_from(vp, scale)?;
        let paths = self.paths(&from);
        // The picture goes on whole device pixels; the graph can begin
        // within one (at a scale of 1.25), and so does what is in it.
        let at = self.compute_point(&native, &graphene::Point::zero())?;
        let (left, top) = native.surface_transform();
        let within = |at: f64| (at * scale).rem_euclid(1.0);
        let begins = [
            within(left + f64::from(at.x())),
            within(top + f64::from(at.y())),
        ];
        let mut picture = imp.picture.borrow_mut();
        if picture
            .as_ref()
            .is_none_or(|p| (p.0, p.1) != (scale, begins))
        {
            let layer = gtk::Snapshot::new();
            layer.translate(&graphene::Point::new(begins[0] as f32, begins[1] as f32));
            layer.scale(scale as f32, scale as f32);
            self.draw_plots(&layer, style, look, &from, &paths, look.outline);
            let size = |from: f64, length: f64| (from + length * scale).ceil() as f32;
            let (w, h) = (size(begins[0], vp.width), size(begins[1], vp.height));
            let bounds = graphene::Rect::new(0.0, 0.0, w, h);
            let texture = native
                .renderer()?
                .render_texture(&layer.to_node()?, Some(&bounds));
            *picture = Some((scale, begins, texture));
        }
        let (.., texture) = picture.as_ref()?;
        let logical = |px: f64| (px / scale) as f32;
        let bounds = graphene::Rect::new(
            logical(dx - begins[0]),
            logical(dy - begins[1]),
            logical(f64::from(texture.width())),
            logical(f64::from(texture.height())),
        );
        // Already at device resolution. A scaling filter here resamples
        // through logical pixels and makes the curves shimmer at 1.5×.
        s.append_texture(texture, &bounds);
        Some(paths)
    }

    /// The plots: each one's filled region, what isn't known of it, and its
    /// curve on top.
    fn draw_plots(
        &self,
        s: &gtk::Snapshot,
        style: &Style,
        look: &Look,
        vp: &Viewport,
        paths: &Paths,
        halo: Option<Border>,
    ) {
        let mut curves = Vec::new();
        for (i, p) in paths.of.iter().enumerate() {
            let color = self.plot_color(style, i, p);
            let drawn = self.drawn_in(p.id);
            let guess = if self.quick_plot() {
                (&p.guess, color, look.fill_opacity)
            } else {
                (
                    &p.guess,
                    look.guessed(color),
                    look.fill_opacity * mg::GUESS_FILL,
                )
            };
            for (part, color, opacity) in [(&p.certain, color, look.fill_opacity), guess] {
                if let Some(fill) = &part.fill {
                    let color = rgba3(color, opacity * drawn);
                    s.append_fill(fill, gsk::FillRule::Winding, &color);
                }
            }
            match &p.dense {
                Some(area) if !self.quick_plot() => {
                    if let Some(edge) = look.outline {
                        s.append_fill(
                            area,
                            gsk::FillRule::Winding,
                            &rgba(alpha(edge.color, 0.5 * drawn)),
                        );
                    }
                    append_striped(s, area, &Stripes::of(i, vp), color, drawn);
                }
                Some(area) if look.outline.is_none() => {
                    s.append_fill(area, gsk::FillRule::Winding, &rgba3(color, drawn));
                }
                _ => {}
            }
            if look.outline.is_some() {
                curves.push((p, color, drawn));
            } else {
                self.draw_curve(s, look, p, color, drawn, None);
            }
        }
        // A later curve's outline mustn't cut an earlier curve in two.
        // Keep both passes at the same instant as the lines grow.
        if let Some(edge) = halo {
            let mut shared = Vec::new();
            for &(p, color, drawn) in &curves {
                self.draw_curve(s, look, p, color, drawn, Some((edge, &mut shared)));
            }
            if let Some(path) = paths.outline(shared) {
                for &(grow, opacity) in HALO_STROKES {
                    let width = self.line_width() as f32 + grow * edge.width;
                    let ink = rgba(alpha(edge.color, opacity));
                    s.append_stroke(&path, &stroke(width, &[]), &ink);
                }
            }
        }
        for (p, color, drawn) in curves {
            // Solid, so that no outline shows inside it.
            if self.quick_plot()
                && let Some(area) = &p.dense
            {
                s.append_fill(area, gsk::FillRule::Winding, &rgba3(color, drawn));
            }
            self.draw_curve(s, look, p, color, drawn, None);
        }
    }

    /// A plot's curve and its points alone, open circles where it has holes.
    fn draw_curve(
        &self,
        s: &gtk::Snapshot,
        look: &Look,
        p: &PlotPaths,
        color: [f32; 3],
        drawn: f32,
        mut outline: Option<(Border, &mut Vec<gsk::Path>)>,
    ) {
        let width = self.imp().line_width.get() as f32;
        // The curve is cut away inside its holes ((x²−1)/(x−1) at 1).
        if let Some(holes) = &p.holes {
            s.push_mask(gsk::MaskMode::InvertedAlpha);
            s.append_fill(holes, gsk::FillRule::Winding, &gdk::RGBA::WHITE);
            s.pop();
        }
        let growing;
        let dash: &[f32] = if drawn < 1.0 {
            let length = p.length();
            growing = [length * drawn, length + 1.0];
            &growing
        } else {
            dashes(p.dashed, self.line_style(p.id))
        };
        let guess = if self.quick_plot() {
            (&p.guess, color, width)
        } else {
            (&p.guess, look.guessed(color), guess_width(width))
        };
        for (part, color, width) in [guess, (&p.certain, color, width)] {
            if part.curve.is_empty() {
                continue;
            }
            if let Some((edge, shared)) = &mut outline {
                // Keep Cairo's opacity across the groups of a long line.
                if dash.is_empty()
                    && p.holes.is_none()
                    && width == self.line_width() as f32
                    && let [(path, _)] = part.curve.as_slice()
                {
                    shared.push(path.clone());
                    continue;
                }
                for &(grow, opacity) in HALO_STROKES {
                    let width = width + grow * edge.width;
                    part.stroke(s, width, dash, rgb3(edge.color), edge.color[3] * opacity);
                }
                continue;
            }
            // A theme's glow: a blurred, wider copy under the line.
            if let Some((blur, times, opacity)) = look.glow {
                s.push_blur(f64::from(blur));
                part.stroke(s, width * times, dash, color, opacity);
                s.pop();
            }
            part.stroke(s, width, dash, color, 1.0);
        }
        let (extra, ink) = match &outline {
            Some((edge, _)) => (2.0 * edge.width, rgba(alpha(edge.color, drawn))),
            None => (0.0, rgba3(color, drawn)),
        };
        if let Some(points) = &p.points {
            if outline.is_some() {
                s.append_stroke(points, &gsk::Stroke::new(extra), &ink);
            } else {
                s.append_fill(points, gsk::FillRule::Winding, &ink);
            }
        }
        if let Some(holes) = &p.holes {
            s.pop();
            let ring = gsk::Stroke::new((width * 0.75).max(1.25) + extra);
            s.append_stroke(holes, &ring, &ink);
        }
    }

    /// The key to `left_out` in the corner of the canvas, while not all it
    /// shows is certain: where it is, and what its rows are about. (With
    /// verification off it is a note, which has none.)
    fn draw_key(
        &self,
        s: &gtk::Snapshot,
        style: &Style,
        look: &Look,
        paths: &Paths,
        left_out: &LeftOut,
        tools: Option<(f32, f32, bool)>,
    ) -> Option<(KeyLayout, Vec<Known>)> {
        let bubble = &look.key;
        let point = self
            .imp()
            .trace
            .borrow()
            .as_ref()
            .map(|(_, t)| (t.screen_x as f32, t.screen_y as f32));
        if self.quick_plot() {
            let note = left_out.quick_note();
            if note.is_empty() {
                return None;
            }
            let text = self.label_layout(note, &bubble.font);
            let canvas = (self.width() as f32, self.height() as f32);
            let key = KeyLayout::new(1, 0, layout_width(&text), canvas, tools, point)?;
            let [x, y, w, h] = key.bubble;
            bubble.draw(s, &graphene::Rect::new(x, y, w, h));
            let base = (key.middle(0) + self.cap(&bubble.font) / 2.0).round();
            draw_line(s, &text, key.words, base, &rgba(bubble.color));
            return Some((key, Vec::new()));
        }
        if paths.of.is_empty() {
            return None;
        }
        let rows = left_out.key().into_iter();
        let rows: Vec<_> = rows
            .map(|(known, of)| (known, of, self.label_layout(known.words(), &bubble.font)))
            .collect();
        let equations = rows.first()?.1.len();
        let words = rows.iter().map(|r| layout_width(&r.2)).fold(0.0, f32::max);
        let canvas = (self.width() as f32, self.height() as f32);
        let key = KeyLayout::new(rows.len(), equations, words, canvas, tools, point)?;
        let [x, y, w, h] = key.bubble;
        bubble.draw(s, &graphene::Rect::new(x, y, w, h));
        let cap = self.cap(&bubble.font);
        for (n, (known, of, words)) in rows.iter().enumerate() {
            let middle = key.middle(n);
            for (k, id) in of.iter().enumerate() {
                if let Some((i, p)) = paths.of.iter().enumerate().find(|(_, p)| Some(p.id) == *id) {
                    let color = self.plot_color(style, i, p);
                    self.draw_sample(s, look, *known, (i, p), color, key.sample(k), middle);
                }
            }
            let base = (middle + cap / 2.0).round();
            draw_line(s, words, key.words, base, &rgba(bubble.color));
        }
        let known = rows.iter().map(|row| row.0).collect();
        Some((key, known))
    }

    /// A piece of the `i`th plot as the canvas has it where it is so
    /// `known`: on a row of the key, from `x0` to `x1`.
    #[allow(clippy::too_many_arguments)]
    fn draw_sample(
        &self,
        s: &gtk::Snapshot,
        look: &Look,
        known: Known,
        (i, p): (usize, &PlotPaths),
        color: [f32; 3],
        (x0, x1): (f32, f32),
        middle: f32,
    ) {
        let top = middle - mg::KEY_SAMPLE_H / 2.0;
        let area = graphene::Rect::new(x0, top, x1 - x0, mg::KEY_SAMPLE_H);
        let width = self.imp().line_width.get() as f32;
        let dash = dashes(p.dashed, self.line_style(p.id));
        let (color, opacity, width) = match known {
            Known::Certain => (color, look.fill_opacity, width),
            Known::Guess => (
                look.guessed(color),
                look.fill_opacity * mg::GUESS_FILL,
                guess_width(width),
            ),
            Known::TooFine => {
                let b = gsk::PathBuilder::new();
                b.add_rect(&area);
                let stripes = Stripes::at(i, (f64::from(x0), f64::from(top)));
                append_striped(s, &b.to_path(), &stripes, color, 1.0);
                return;
            }
        };
        if p.is_region() {
            s.append_color(&rgba3(color, opacity), &area);
        }
        let middle = crisp(middle, width);
        let b = gsk::PathBuilder::new();
        // (Its ends are round.)
        b.move_to(x0 + width / 2.0, middle);
        b.line_to((x1 - width / 2.0).max(x0 + width / 2.0 + 0.1), middle);
        s.append_stroke(&b.to_path(), &stroke(width, dash), &rgba3(color, 1.0));
    }
}

/// The plots shown as paths on the canvas: the same ones from frame to frame
/// until the plots or something else they are made from changes. GTK knows a
/// path by its identity, and draws one again only where something else
/// changed (a trace moves over it), where it would draw all of a new one, on
/// the processor.
#[derive(Default)]
pub struct KeptPaths(RefCell<Option<Rc<Paths>>>);

impl KeptPaths {
    /// Other plots are shown, or none.
    fn forget(&self) {
        self.0.replace(None);
    }

    /// `plots` on the canvas of `vp`, for lines `line_width` wide, in groups
    /// of `most` points.
    fn get(
        &self,
        quick: bool,
        plots: &[EquationPlot],
        vp: &Viewport,
        line_width: f64,
        most: usize,
    ) -> Rc<Paths> {
        let made_from = (*vp, line_width, most);
        let mut kept = self.0.borrow_mut();
        if kept.as_ref().is_none_or(|p| p.made_from != made_from) {
            *kept = Some(Rc::new(Paths::new(quick, plots, made_from)));
        }
        kept.clone().unwrap()
    }
}

/// Plots as paths on a canvas.
struct Paths {
    /// Of what view, for lines how wide, and in groups of how many points.
    made_from: (Viewport, f64, usize),
    of: Vec<PlotPaths>,
    /// Which paths share an outline, and the path GTK knows them by.
    outline: RefCell<Option<(Vec<gsk::Path>, gsk::Path)>>,
}

/// An equation's plot, each part `None` where it has none.
struct PlotPaths {
    id: EquationId,
    certain: Part,
    guess: Part,
    dense: Option<gsk::Path>,
    /// The curve's length, once asked for.
    length: OnceCell<f32>,
    /// The relation's points alone, filled, and the curve's holes.
    points: Option<gsk::Path>,
    holes: Option<gsk::Path>,
    /// The boundary isn't part of the region.
    dashed: bool,
}

/// What is certain of a plot, or a guess.
struct Part {
    fill: Option<gsk::Path>,
    /// The curve's lines in [`groups`], and how far along its line each
    /// starts: 0 but for the later parts of a line that was divided.
    curve: Vec<(gsk::Path, f32)>,
}

impl Paths {
    fn new(quick: bool, plots: &[EquationPlot], made_from: (Viewport, f64, usize)) -> Paths {
        let (vp, line_width, most) = &made_from;
        let dot = graphing::graph::trace_point_radius(*line_width) as f32;
        let of = plots.iter().map(|p| {
            let plot = &p.plot;
            let areas = Areas::of(quick, p);
            PlotPaths {
                id: p.id,
                certain: Part {
                    fill: path(vp, areas.fill.into_iter().flatten(), true),
                    curve: curve(vp, &plot.curves, *most),
                },
                guess: Part {
                    fill: path(vp, areas.guess, true),
                    curve: curve(vp, &plot.guess.curves, *most),
                },
                dense: path(vp, areas.dense.into_iter().flatten(), true),
                length: OnceCell::new(),
                // A line of one point is a point alone (x² + y² = 0).
                points: circles(
                    vp,
                    plot.curves.iter().filter(|l| l.len() == 1).map(|l| l[0]),
                    dot,
                ),
                holes: circles(vp, plot.holes.iter().copied(), dot + 1.0),
                dashed: plot.boundary_dashed,
            }
        });
        let of = of.collect();
        Paths {
            made_from,
            of,
            outline: RefCell::default(),
        }
    }

    fn outline(&self, mut parts: Vec<gsk::Path>) -> Option<gsk::Path> {
        if parts.len() <= 1 {
            return parts.pop();
        }
        // A curve can join the others when it finishes drawing itself in.
        // As long as the members are the same, tracing reuses the path.
        let mut kept = self.outline.borrow_mut();
        if let Some((before, path)) = &*kept
            && before
                .iter()
                .map(gsk::Path::as_ptr)
                .eq(parts.iter().map(gsk::Path::as_ptr))
        {
            return Some(path.clone());
        }
        let shared = gsk::PathBuilder::new();
        for part in &parts {
            shared.add_path(part);
        }
        let path = shared.to_path();
        *kept = Some((parts, path.clone()));
        Some(path)
    }
}

impl PlotPaths {
    fn length(&self) -> f32 {
        let lines = || self.certain.curve.iter().chain(&self.guess.curve);
        *self
            .length
            .get_or_init(|| lines().map(|(path, _)| length(path)).sum())
    }

    fn is_region(&self) -> bool {
        self.certain.fill.is_some() || self.guess.fill.is_some()
    }
}

impl Part {
    /// Strokes the curve, as see-through where its groups meet as elsewhere.
    fn stroke(&self, s: &gtk::Snapshot, width: f32, dash: &[f32], color: [f32; 3], opacity: f32) {
        let as_one = opacity < 1.0 && self.curve.len() > 1;
        if as_one {
            s.push_opacity(f64::from(opacity));
        }
        let color = rgba3(color, if as_one { 1.0 } else { opacity });
        for (path, start) in &self.curve {
            let stroke = stroke(width, dash);
            stroke.set_dash_offset(*start);
            s.append_stroke(path, &stroke, &color);
        }
        if as_one {
            s.pop();
        }
    }
}

fn length(path: &gsk::Path) -> f32 {
    gsk::PathMeasure::new(path).length()
}

/// A curve's `lines` on the canvas of `vp`, as [`Part::curve`] has them,
/// in groups of `most` points.
fn curve(vp: &Viewport, lines: &[Polyline], most: usize) -> Vec<(gsk::Path, f32)> {
    let mut curve: Vec<(gsk::Path, f32)> = Vec::new();
    for Group { lines, goes_on } in groups(lines, most) {
        let start = match curve.last() {
            Some((before, start)) if goes_on => start + length(before),
            _ => 0.0,
        };
        curve.extend(path(vp, &lines, false).map(|path| (path, start)));
    }
    curve
}

/// Lines of a curve that are stroked as one path.
#[derive(Debug, PartialEq)]
struct Group<'a> {
    lines: Vec<&'a [graphing::Point]>,
    /// It is a line's next part, from the point where the group before ends.
    goes_on: bool,
}

/// A curve's lines in groups of at most `most` points. A line that is too
/// long for one is divided, and its parts are groups of their own: dashes
/// begin anew at each line, and go on only from part to part.
fn groups(lines: &[Polyline], most: usize) -> Vec<Group<'_>> {
    let mut groups: Vec<Group> = Vec::new();
    // What the last group has room for.
    let mut room = 0;
    // (One of a single point is drawn as a dot.)
    for line in lines.iter().filter(|l| l.len() > 1) {
        if line.len() <= room {
            room -= line.len();
            groups.last_mut().unwrap().lines.push(line);
            continue;
        }
        let (mut rest, mut goes_on) = (&line[..], false);
        while rest.len() > most {
            let lines = vec![&rest[..most]];
            groups.push(Group { lines, goes_on });
            (rest, goes_on) = (&rest[most - 1..], true);
        }
        room = if goes_on { 0 } else { most - rest.len() };
        let lines = vec![rest];
        groups.push(Group { lines, goes_on });
    }
    groups
}

/// `lines` on the canvas of `vp`, as one path.
fn path(
    vp: &Viewport,
    lines: impl IntoIterator<Item = impl AsRef<[graphing::Point]>>,
    closed: bool,
) -> Option<gsk::Path> {
    let b = gsk::PathBuilder::new();
    for line in lines {
        let line = line.as_ref();
        if line.len() < 2 {
            continue;
        }
        for (k, p) in line.iter().enumerate() {
            let (x, y) = vp.to_screen(p.x, p.y);
            if k == 0 {
                b.move_to(x as f32, y as f32);
            } else {
                b.line_to(x as f32, y as f32);
            }
        }
        if closed {
            b.close();
        }
    }
    Some(b.to_path()).filter(|p| !p.is_empty())
}

/// A circle of radius `r` round each of `points`, as one path.
fn circles(
    vp: &Viewport,
    points: impl Iterator<Item = graphing::Point>,
    r: f32,
) -> Option<gsk::Path> {
    let b = gsk::PathBuilder::new();
    for p in points {
        let (x, y) = vp.to_screen(p.x, p.y);
        b.add_circle(&graphene::Point::new(x as f32, y as f32), r);
    }
    Some(b.to_path()).filter(|p| !p.is_empty())
}

/// A curve's line: round ends and joins, `dash` as GSK takes it (empty: a
/// whole line).
fn stroke(width: f32, dash: &[f32]) -> gsk::Stroke {
    let st = gsk::Stroke::new(width);
    st.set_line_cap(gsk::LineCap::Round);
    st.set_line_join(gsk::LineJoin::Round);
    if !dash.is_empty() {
        st.set_dash(dash);
    }
    st
}

/// The dashes of an equation's line; the boundary of a strict inequality
/// is dashed whatever its style.
fn dashes(boundary: bool, style: LineStyle) -> &'static [f32] {
    match (boundary, style) {
        (true, _) | (_, LineStyle::Dash) => &[8.0, 6.0],
        (_, LineStyle::Dot) => &[0.1, 5.0],
        (_, LineStyle::DashDot) => &[8.0, 5.0, 0.1, 5.0],
        (_, LineStyle::DashDotDot) => &[8.0, 5.0, 0.1, 5.0, 0.1, 5.0],
        _ => &[],
    }
}

/// `area` filled with `stripes` in `color`, at `opacity`.
fn append_striped(
    s: &gtk::Snapshot,
    area: &gsk::Path,
    stripes: &Stripes,
    color: [f32; 3],
    opacity: f32,
) {
    let Some(bounds) = area.bounds() else { return };
    let point = |(x, y)| graphene::Point::new(x, y);
    let stops = stripes
        .stops
        .map(|(at, stripe)| gsk::ColorStop::new(at, rgba3(color, stripe * opacity)));
    s.push_fill(area, gsk::FillRule::Winding);
    s.append_repeating_linear_gradient(&bounds, &point(stripes.from), &point(stripes.to), &stops);
    s.pop();
}

const HALO_FADE: Duration = Duration::from_millis(150);
// Extra widths of the outline and the fraction of its colour at each.
const HALO_STROKES: &[(f32, f32)] = &[(5.0, 0.16), (3.2, 0.42), (2.0, 0.75)];

/// What the canvas is drawn with, from the style (`graph.canvas`).
struct Look {
    background: Paint,
    radius: f32,
    border: Option<Border>,
    grid_minor: Rgba,
    grid_major: Rgba,
    /// Colour and width.
    axis: (Rgba, f32),
    label: Text,
    outline: Option<Border>,
    fill_opacity: f32,
    /// Blur, width (times the line's), opacity.
    glow: Option<(f32, f32, f32)>,
    hair_opacity: f32,
    hair_dash: Option<(f32, f32)>,
    /// Grow, colour (`None`: the curve's), opacity.
    halo: Option<(f32, Option<Rgba>, f32)>,
    ring: Option<Border>,
    bubble: Bubble,
    /// The key's: the canvas's colour, which the plots' colours stand out
    /// from, and a thin border.
    key: Bubble,
}

#[derive(Clone)]
struct Bubble {
    background: Rgba,
    color: Rgba,
    radius: f32,
    font: Font,
    border: Option<Border>,
    shadow: Vec<Shadow>,
}

impl Bubble {
    fn draw(&self, s: &gtk::Snapshot, rect: &graphene::Rect) {
        surface(
            s,
            rect,
            self.radius,
            &Fill::color(self.background),
            self.border,
            &self.shadow,
        );
    }
}

fn number(v: Option<&Value>) -> f32 {
    match v {
        Some(Value::Number(n)) => *n as f32,
        _ => 0.0,
    }
}

fn color(v: Option<&Value>) -> Rgba {
    match v {
        Some(Value::Color(c)) => *c,
        _ => TRANSPARENT,
    }
}

fn border(v: Option<&Value>) -> Option<Border> {
    match v {
        Some(Value::Border(b)) => Some(*b),
        _ => None,
    }
}

fn outline(style: &Style) -> Option<Border> {
    border(style.get("graph.canvas.outline")).filter(|edge| edge.width > 0.0 && edge.color[3] > 0.0)
}

impl Look {
    /// The colour of what is a guess of a plot whose own is `color`.
    fn guessed(&self, color: [f32; 3]) -> [f32; 3] {
        guessed(color, rgb3(self.key.background))
    }

    fn of(style: &Style) -> Look {
        let c = &style.tokens.colors;
        let axis = style.parts("graph.canvas.axis");
        let glow = style.parts("graph.canvas.glow").map(|g| {
            (
                number(g.get("blur")),
                number(g.get("width")),
                number(g.get("opacity")),
            )
        });
        let hair_dash = match style.get("graph.canvas.trace.hair_dash") {
            Some(Value::Numbers(n)) if n.len() == 2 => Some((n[0] as f32, n[1] as f32)),
            _ => None,
        };
        let halo = style.parts("graph.canvas.trace.halo").map(|h| {
            let color = match h.get("color") {
                Some(Value::Color(c)) => Some(*c),
                // "series": the curve's own.
                _ => None,
            };
            (number(h.get("grow")), color, number(h.get("opacity")))
        });
        let b = style.parts("graph.canvas.trace.bubble");
        let bubble = Bubble {
            background: b.map_or(c.surface, |b| color(b.get("background"))),
            color: b.map_or(c.fg, |b| color(b.get("color"))),
            radius: b.map_or(0.0, |b| number(b.get("radius"))),
            font: match b.and_then(|b| b.get("font")) {
                Some(Value::Font(f)) => f.clone(),
                _ => style.tokens.text.small.clone(),
            },
            border: b.and_then(|b| border(b.get("border"))),
            shadow: match b.and_then(|b| b.get("shadow")) {
                Some(Value::Shadows(s)) => s.clone(),
                _ => Vec::new(),
            },
        };
        let background = match style.get("graph.canvas.background") {
            Some(Value::Paint(p)) => p.clone(),
            _ => Paint::Color(c.surface),
        };
        let key = Bubble {
            background: (background.samples().last()).map_or(c.surface, |g| over(*g, c.bg)),
            color: c.fg,
            border: Some(Border {
                width: shape::BORDER,
                color: c.border,
            }),
            ..bubble.clone()
        };
        Look {
            background,
            radius: style.number("graph.canvas.radius"),
            border: border(style.get("graph.canvas.border")),
            grid_minor: style.color("graph.canvas.grid_minor"),
            grid_major: style.color("graph.canvas.grid_major"),
            axis: (
                axis.map_or(c.fg, |a| color(a.get("color"))),
                axis.map_or(1.0, |a| number(a.get("width"))),
            ),
            label: match style.get("graph.canvas.label") {
                Some(Value::Text(t)) => t.clone(),
                _ => Text {
                    color: c.fg_dim,
                    font: style.tokens.text.small.clone(),
                    shadow: Vec::new(),
                    margin: Default::default(),
                },
            },
            outline: outline(style),
            fill_opacity: style.number("graph.canvas.fill_opacity"),
            glow,
            hair_opacity: style.number("graph.canvas.trace.hair_opacity"),
            hair_dash,
            halo,
            ring: border(style.get("graph.canvas.trace.ring")),
            bubble,
            key,
        }
    }
}

fn rgba(c: Rgba) -> gtk::gdk::RGBA {
    gtk::gdk::RGBA::new(c[0], c[1], c[2], c[3])
}

fn rgba3(c: [f32; 3], a: f32) -> gtk::gdk::RGBA {
    gtk::gdk::RGBA::new(c[0], c[1], c[2], a)
}

fn rgb3(c: Rgba) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

fn layout_width(layout: &pango::Layout) -> f32 {
    let (_, logical) = layout.extents();
    logical.width() as f32 / pango::SCALE as f32
}

/// `paint` as it looks on `ground`, which is taken as opaque. Mixed into the
/// paint, not laid under it: two layers would thicken the edge of a round
/// corner, also where the paint is solid.
fn on_ground(mut paint: Paint, [r, g, b, _]: Rgba) -> Paint {
    let ground = [r, g, b, 1.0];
    match &mut paint {
        Paint::Color(c) => *c = over(*c, ground),
        Paint::Gradient(g) => g.colors.iter_mut().for_each(|c| *c = over(*c, ground)),
    }
    paint
}

/// A paint over `rect`: a colour, or a gradient along the rect.
fn paint_rect(s: &gtk::Snapshot, paint: &Paint, rect: &graphene::Rect) {
    match paint {
        Paint::Color(c) => s.append_color(&rgba(*c), rect),
        Paint::Gradient(g) => {
            let stops: Vec<gsk::ColorStop> = g
                .colors
                .iter()
                .zip(&g.stops)
                .map(|(c, t)| gsk::ColorStop::new(*t, rgba(*c)))
                .collect();
            match g.kind {
                GradientKind::Linear => {
                    // CSS angles: 0deg points up, 90deg right.
                    let a = g.angle.to_radians();
                    let (dx, dy) = (a.sin(), -a.cos());
                    let (w, h) = (rect.width(), rect.height());
                    let half = (w * dx.abs() + h * dy.abs()) / 2.0;
                    let (cx, cy) = (rect.x() + w / 2.0, rect.y() + h / 2.0);
                    s.append_linear_gradient(
                        rect,
                        &graphene::Point::new(cx - dx * half, cy - dy * half),
                        &graphene::Point::new(cx + dx * half, cy + dy * half),
                        &stops,
                    );
                }
                _ => {
                    let center = graphene::Point::new(
                        rect.x() + rect.width() * g.at[0],
                        rect.y() + rect.height() * g.at[1],
                    );
                    let r = rect.width().max(rect.height());
                    s.append_radial_gradient(rect, &center, r, r, 0.0, 1.0, &stops);
                }
            }
        }
    }
}

/// A raised surface: its shadows, its fill and its border inside the
/// edge, as DGMNB's `surface` (three rings for a shadow).
fn surface(
    s: &gtk::Snapshot,
    rect: &graphene::Rect,
    radius: f32,
    fill: &Fill,
    border: Option<Border>,
    shadows: &[Shadow],
) {
    let rr = gsk::RoundedRect::from_rect(*rect, radius);
    for sh in shadows.iter().filter(|sh| !sh.inset) {
        s.append_outset_shadow(&rr, &rgba(sh.color), sh.x, sh.y, sh.spread, sh.blur);
    }
    s.push_rounded_clip(&rr);
    for paint in fill.0.iter().rev() {
        paint_rect(s, paint, rect);
    }
    s.pop();
    if let Some(b) = border {
        s.append_border(&rr, &[b.width; 4], &[rgba(b.color); 4]);
    }
}

/// GTK gives a wheel turn in notches (including fractions), a finger
/// scroll in logical pixels. Use DGMNB's distance per notch for the latter.
fn wheel_delta(unit: gdk::ScrollUnit, dy: f64) -> f64 {
    let lines = match unit {
        gdk::ScrollUnit::Surface => dy / f64::from(appcore::metrics::window::WHEEL_LINE),
        _ => dy,
    };
    -lines * graphing::viewport::WHEEL_DELTA
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_finger_scroll_zooms_a_little_about_the_pointer() {
        use gdk::ScrollUnit::{Surface, Wheel};
        assert_eq!(wheel_delta(Wheel, 1.0), -120.0);
        assert_eq!(wheel_delta(Wheel, -0.25), 30.0);
        let mut vp = Viewport::default_for_size(600.0, 600.0);
        let point = vp.to_world(150.0, 200.0);
        for _ in 0..5 {
            vp.wheel_zoom(150.0, 200.0, wheel_delta(Surface, 3.0));
        }
        let (x, y) = vp.to_world(150.0, 200.0);
        assert!((x - point.0).abs() < 1e-12 && (y - point.1).abs() < 1e-12);
        assert!((20.9..21.0).contains(&vp.x_span()));
    }

    /// Dapple's canvas is a tint of 10 %: copied alone, it left light lines on
    /// nothing. A solid canvas is copied in its own colour.
    #[test]
    fn a_copied_canvas_is_solid() {
        let half_blue = [0.0, 0.0, 1.0, 0.5];
        let solid = [0.2, 0.4, 0.6, 1.0];
        for (canvas, copied) in [
            ([1.0, 1.0, 1.0, 0.25], [0.25, 0.25, 1.0, 1.0]),
            (TRANSPARENT, [0.0, 0.0, 1.0, 1.0]),
            (solid, solid),
        ] {
            let paint = on_ground(Paint::Color(canvas), half_blue);
            assert_eq!(paint, Paint::Color(copied));
        }
    }

    /// Every line is in the groups, in order and with no point missing; one
    /// too long for a group goes on from the point where a part of it ends.
    #[test]
    fn a_curve_in_groups_is_all_its_lines() {
        let most = 1000;
        let of = |lengths: &[usize]| -> Vec<(Vec<usize>, bool)> {
            let point = |k| graphing::Point {
                x: k as f64,
                y: 0.0,
            };
            let lines: Vec<Polyline> = lengths
                .iter()
                .map(|n| (0..*n).map(point).collect())
                .collect();
            let groups = groups(&lines, most);
            let mut again: Vec<Polyline> = Vec::new();
            for g in &groups {
                let mut parts = g.lines.iter();
                if g.goes_on {
                    let (line, part) = (again.last_mut().unwrap(), parts.next().unwrap());
                    assert_eq!(line.last(), part.first());
                    line.extend(&part[1..]);
                }
                again.extend(parts.map(|l| l.to_vec()));
            }
            assert_eq!(again, lines);
            let lengths = |g: &Group| g.lines.iter().map(|l| l.len()).collect();
            groups.iter().map(|g| (lengths(g), g.goes_on)).collect()
        };
        assert!(of(&[]).is_empty());
        assert_eq!(of(&[5, 2, most - 7]), [(vec![5, 2, most - 7], false)]);
        assert!(groups(&[vec![], vec![graphing::Point { x: 0.0, y: 0.0 }]], most).is_empty());
        assert_eq!(
            of(&[5, most - 4, 3, 2 * most, 7, 8]),
            [
                (vec![5], false),
                (vec![most - 4, 3], false),
                (vec![most], false),
                (vec![most], true),
                (vec![2], true),
                (vec![7, 8], false),
            ]
        );
    }

    /// A line of `n` points a unit apart, 10 pixels each on [`canvas`].
    fn line(y: f64, n: usize) -> Polyline {
        let point = |k| graphing::Point {
            x: k as f64 - 100.0,
            y,
        };
        (0..n).map(point).collect()
    }

    fn canvas() -> Viewport {
        Viewport::new(-10.0, 10.0, -10.0, 10.0, 200.0, 200.0)
    }

    /// A line's dashes go on from group to group, as they would along all
    /// of it, and begin anew at the next line; in one path they do so by
    /// themselves.
    #[test]
    fn dashes_go_on_from_part_to_part_of_a_line() {
        let lines = [line(0.0, 5), line(1.0, 25), line(2.0, 3)];
        let starts = |most| -> Vec<f32> {
            let curve = curve(&canvas(), &lines, most);
            curve.iter().map(|(_, start)| start.round()).collect()
        };
        // (Parts of 10 points are 9 units long.)
        assert_eq!(starts(10), [0.0, 0.0, 90.0, 180.0, 0.0]);
        assert_eq!(starts(usize::MAX), [0.0]);
        let long = |most| -> f32 {
            let curve = curve(&canvas(), &lines, most);
            curve.iter().map(|(path, _)| length(path)).sum()
        };
        assert!((long(10) - 300.0).abs() < 0.1 && (long(usize::MAX) - 300.0).abs() < 0.1);
    }

    /// The paths are kept from frame to frame, and made again for another
    /// view, another size of the canvas, lines of another width, groups of
    /// another size (another renderer) and other plots. Of a colour they
    /// know nothing.
    #[test]
    fn the_paths_are_kept_until_what_they_show_changes() {
        let mut graph = Graph::new();
        graph.add_equation("y=x");
        let (view, kept) = (canvas(), KeptPaths::default());
        let plots = graph.plot(&view);
        let get =
            |vp: &Viewport, width, most| kept.get(graph.quick_plot(), &plots, vp, width, most);
        let first = get(&view, 2.0, 1000);
        assert!(Rc::ptr_eq(&first, &get(&view, 2.0, 1000)));
        let mut moved = view;
        moved.pan_pixels(1.0, 0.0);
        for (vp, width, most) in [
            (moved, 2.0, 1000),
            (view.with_size(201.0, 200.0), 2.0, 1000),
            (view, 3.0, 1000),
            (view, 2.0, usize::MAX),
        ] {
            let before = get(&view, 2.0, 1000);
            let other = get(&vp, width, most);
            assert!(!Rc::ptr_eq(&before, &other));
            assert!(Rc::ptr_eq(&other, &get(&vp, width, most)));
        }
        let before = get(&view, 2.0, 1000);
        kept.forget();
        assert!(!Rc::ptr_eq(&before, &get(&view, 2.0, 1000)));
    }
}
