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
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use graphing::equation::LineStyle;
use graphing::graph::{EquationPlot, INLINE_WORK, is_quick};
use graphing::grid::Grid;
use graphing::trace::TracePoint;
use graphing::{EquationId, Graph, Polyline, Viewport};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk, pango};

use std::collections::BTreeMap;

use appcore::graph::{
    NOT_ALL_DRAWN, Stripes, TRACE_TICK, TraceKeys, leaves_out, not_all_drawn, trace_cursor,
    trace_ticks,
};
use appcore::metrics::graph as mg;
use gmnb_theme::Style;
use gmnb_theme::types::{
    Border, Fill, Font, GradientKind, Paint, Rgba, Shadow, TRANSPARENT, Text, Value, alpha,
};

use super::animations_enabled;
use super::fit::{draw_line, pango_font};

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
        /// What `jobs` shows, as paths on the canvas ([`GraphView::paths`]).
        pub paths: RefCell<Option<Rc<Paths>>>,
        /// The equations not drawn in full.
        pub left_out: RefCell<Vec<EquationId>>,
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
        pub zoom_origin: Cell<Option<(Viewport, f64, f64)>>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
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
                paths: RefCell::default(),
                left_out: RefCell::default(),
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
                zoom_origin: Cell::new(None),
                tick: RefCell::new(None),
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
            self.vp.set(Some(vp));
            self.dirty.set(true);
        }

        /// Off screen, it plots nothing and keeps no paths: both are made
        /// again when it is next drawn.
        fn unmap(&self) {
            self.parent_unmap();
            self.paths.replace(None);
            if self.jobs.borrow_mut().cancel() {
                self.dirty.set(true);
            }
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            self.obj().draw(s);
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
        let imp = self.imp();
        imp.draw_secs
            .set(style.number("motion.graph_draw") / 1000.0);
        imp.zoom_secs
            .set(style.number("motion.graph_zoom") / 1000.0);
        imp.style.replace(Some(style.clone()));
        self.queue_draw();
    }

    pub fn set_color(&self, id: EquationId, color: [f32; 3]) {
        self.imp().colors.borrow_mut().insert(id, color);
        self.queue_draw();
    }

    /// Drop a removed equation's colour.
    pub fn forget_color(&self, id: EquationId) {
        self.imp().colors.borrow_mut().remove(&id);
    }

    pub fn set_line_width(&self, w: f64) {
        self.imp().line_width.set(w);
        self.queue_draw();
    }

    pub fn line_width(&self) -> f64 {
        self.imp().line_width.get()
    }

    /// Re-sample everything (equations, variables or units changed).
    pub fn invalidate(&self) {
        self.imp().jobs.borrow_mut().graph_changed();
        self.imp().dirty.set(true);
        self.queue_draw();
    }

    /// Have `id`'s curve trace itself in.
    pub fn animate_draw(&self, id: EquationId) {
        if animations_enabled() && self.imp().draw_secs.get() > 0.0 {
            self.imp().draw_in.borrow_mut().insert(id, Instant::now());
            self.ensure_ticking();
        }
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
            self.announce(
                &t.spoken_text(),
                gtk::AccessibleAnnouncementPriority::Medium,
            );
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
            if imp.anim.get().is_none() && imp.draw_in.borrow().is_empty() {
                imp.tick.replace(None);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        self.imp().tick.replace(Some(id));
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
        self.add_controller(drag);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let weak = self.downgrade();
        scroll.connect_scroll(move |_, _dx, dy| {
            let Some(g) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let Some(mut vp) = g.imp().vp.get() else {
                return glib::Propagation::Proceed;
            };
            let (px, py) = g
                .imp()
                .pointer
                .get()
                .unwrap_or((vp.width / 2.0, vp.height / 2.0));
            g.imp().anim.set(None);
            vp.wheel_zoom(px, py, -dy * Viewport::WHEEL_DELTA_LINE);
            g.set_manual(true);
            g.set_vp(vp);
            glib::Propagation::Stop
        });
        self.add_controller(scroll);

        let zoom = gtk::GestureZoom::new();
        let weak = self.downgrade();
        zoom.connect_begin(move |z, _| {
            if let Some(g) = weak.upgrade()
                && let (Some(vp), Some((cx, cy))) = (g.imp().vp.get(), z.bounding_box_center())
            {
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
            Plan::Worker(job, cancel) => {
                // Heavy graph: plot on a worker and keep drawing the last
                // result (curves are in graph coordinates, so they still
                // line up while panning).
                let graph = graph.borrow().clone();
                let weak = self.downgrade();
                glib::spawn_future_local(async move {
                    let plots =
                        gio::spawn_blocking(move || graph.plot_parallel_cancellable(&vp, &cancel))
                            .await;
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

    /// Other plots are shown: their paths are to be made, and assistive
    /// technology is told which equations aren't drawn in full.
    fn plots_changed(&self) {
        let imp = self.imp();
        imp.paths.replace(None);
        let (Some(vp), Some(graph)) = (imp.vp.get(), imp.graph.borrow().clone()) else {
            return;
        };
        let jobs = imp.jobs.borrow();
        let left_out: Vec<EquationId> = jobs
            .plots
            .iter()
            .filter(|p| leaves_out(&p.plot, &vp))
            .map(|p| p.id)
            .collect();
        let before = imp.left_out.replace(left_out.clone());
        if before == left_out {
            return;
        }
        let graph = graph.borrow();
        let texts: Vec<&str> = left_out.iter().filter_map(|id| graph.text(*id)).collect();
        let note = if texts.is_empty() {
            String::new()
        } else {
            not_all_drawn(&texts)
        };
        self.update_property(&[gtk::accessible::Property::Description(&note)]);
        if left_out.iter().any(|id| !before.contains(id)) {
            self.announce(&note, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    /// The plots shown as paths on the canvas of `vp`. The same ones from
    /// frame to frame until the plots or the view change: GTK knows a path
    /// by its identity, and draws one again only where something else
    /// changed (a trace moves over it), where it would draw all of a new
    /// one, on the processor.
    fn paths(&self, vp: &Viewport) -> Rc<Paths> {
        let imp = self.imp();
        let line_width = imp.line_width.get();
        let mut kept = imp.paths.borrow_mut();
        match kept.as_ref() {
            Some(p) if p.vp == *vp && p.line_width == line_width => p.clone(),
            _ => {
                let new = Rc::new(Paths::new(&imp.jobs.borrow().plots, vp, line_width));
                *kept = Some(new.clone());
                new
            }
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
        self.draw(&snapshot);
        let node = snapshot.to_node()?;
        let renderer = self.native()?.renderer()?;
        Some(renderer.render_texture(&node, Some(&graphene::Rect::new(0.0, 0.0, w, h))))
    }

    /// A label's line in the style's `graph.canvas.label` font.
    fn label_layout(&self, text: &str, font: &Font) -> pango::Layout {
        let layout = self.create_pango_layout(Some(text));
        let (fd, attrs) = pango_font(font, font.size);
        layout.set_font_description(Some(&fd));
        layout.set_attributes(Some(&attrs));
        layout
    }

    /// The height of `font`'s capitals (what DGMNB centres a line on).
    fn cap(&self, font: &Font) -> f32 {
        let (ink, _) = self.label_layout("H", font).extents();
        ink.height() as f32 / pango::SCALE as f32
    }

    fn draw(&self, s: &gtk::Snapshot) {
        let imp = self.imp();
        let Some(style) = imp.style.borrow().clone() else {
            return;
        };
        let look = Look::of(&style);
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
        let axis = rgba(look.axis.0);
        let (ax, ay) = (to_sx(0.0), to_sy(0.0));
        if (0.0..=w).contains(&ax) {
            down(ax, &axis, look.axis.1);
        }
        if (0.0..=h).contains(&ay) {
            across(ay, &axis, look.axis.1);
        }
        // Labels hug the axes, or the edges when an axis is off-screen
        // (DGMNB's offsets).
        let label_color = rgba(look.label.color);
        let font = &look.label.font;
        let cap = self.cap(font);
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
            draw_line(s, &layout, sx, (ly + 4.0 + cap).round(), &label_color);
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
            draw_line(s, &layout, x, (y + cap / 2.0).round(), &label_color);
        }

        self.draw_plots(s, &style, &look, &vp);
        self.draw_note(s, &style, &look, h);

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
            let layout = self.label_layout(&text, &bubble.font);
            let tw = layout_width(&layout);
            let (bw, bh) = (tw + mg::BUBBLE_PAD, mg::BUBBLE_H);
            let mut bx = sx + mg::BUBBLE_OFFSET;
            let mut by = sy - bh - mg::BUBBLE_OFFSET;
            if bx + bw > w - mg::BUBBLE_EDGE {
                bx = sx - bw - mg::BUBBLE_OFFSET;
            }
            if by < mg::BUBBLE_EDGE {
                by = sy + mg::BUBBLE_OFFSET;
            }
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

    /// The plots: each one's filled region, what isn't known of it, and its
    /// curve on top.
    fn draw_plots(&self, s: &gtk::Snapshot, style: &Style, look: &Look, vp: &Viewport) {
        let series = &style.tokens.colors.series;
        for (i, p) in self.paths(vp).of.iter().enumerate() {
            let color = self
                .color(p.id)
                .unwrap_or_else(|| rgb3(series[i % series.len()]));
            let drawn = self.drawn_in(p.id);
            if let Some(fill) = &p.fill {
                let color = rgba3(color, look.fill_opacity * drawn);
                s.append_fill(fill, gsk::FillRule::Winding, &color);
            }
            if let Some(unknown) = &p.unknown {
                append_striped(s, unknown, &Stripes::of(i, vp), color, drawn);
            }
            self.draw_curve(s, look, p, color, drawn);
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
    ) {
        let imp = self.imp();
        let width = imp.line_width.get() as f32;
        // The curve is cut away inside its holes ((x²−1)/(x−1) at 1).
        if let Some(holes) = &p.holes {
            s.push_mask(gsk::MaskMode::InvertedAlpha);
            s.append_fill(holes, gsk::FillRule::Winding, &gdk::RGBA::WHITE);
            s.pop();
        }
        if !p.curve.is_empty() {
            let line_style = match imp.graph.borrow().as_ref() {
                Some(g) => g.borrow().line_style(p.id),
                None => LineStyle::default(),
            };
            let growing;
            let dash: &[f32] = if drawn < 1.0 {
                let length = p.length();
                growing = [length * drawn, length + 1.0];
                &growing
            } else {
                dashes(p.dashed, line_style)
            };
            // A theme's glow: a blurred, wider copy under the line.
            if let Some((blur, times, opacity)) = look.glow {
                s.push_blur(f64::from(blur));
                p.stroke(s, width * times, dash, color, opacity);
                s.pop();
            }
            p.stroke(s, width, dash, color, 1.0);
        }
        if let Some(points) = &p.points {
            s.append_fill(points, gsk::FillRule::Winding, &rgba3(color, drawn));
        }
        if let Some(holes) = &p.holes {
            s.pop();
            let ring = gsk::Stroke::new((width * 0.75).max(1.25));
            s.append_stroke(holes, &ring, &rgba3(color, drawn));
        }
    }

    /// In the corner of the canvas, `h` high, that not everything is drawn:
    /// a dot in the colour of each equation it is about, then the words.
    fn draw_note(&self, s: &gtk::Snapshot, style: &Style, look: &Look, h: f32) {
        let left_out = self.imp().left_out.borrow();
        if left_out.is_empty() {
            return;
        }
        let bubble = &look.bubble;
        let words = self.label_layout(NOT_ALL_DRAWN, &bubble.font);
        let dots = left_out.len() as f32 * mg::NOTE_DOT_STEP;
        let (x, y) = (mg::BUBBLE_EDGE, h - mg::BUBBLE_EDGE - mg::BUBBLE_H);
        let width = layout_width(&words) + dots + mg::BUBBLE_PAD;
        bubble.draw(s, &graphene::Rect::new(x, y, width, mg::BUBBLE_H));

        let (x, middle) = (x + mg::BUBBLE_PAD / 2.0, y + mg::BUBBLE_H / 2.0);
        for (k, id) in left_out.iter().enumerate() {
            let color = self
                .color(*id)
                .unwrap_or_else(|| rgb3(style.tokens.colors.fg));
            let r = mg::NOTE_DOT_RADIUS;
            let left = x + k as f32 * mg::NOTE_DOT_STEP;
            let dot = graphene::Rect::new(left, middle - r, 2.0 * r, 2.0 * r);
            s.push_rounded_clip(&gsk::RoundedRect::from_rect(dot, r));
            s.append_color(&rgba3(color, 1.0), &dot);
            s.pop();
        }
        let base = (middle + self.cap(&bubble.font) / 2.0).round();
        draw_line(s, &words, x + dots, base, &rgba(bubble.color));
    }
}

/// Plots as paths on a canvas: of what view, and for lines how wide.
pub struct Paths {
    vp: Viewport,
    line_width: f64,
    of: Vec<PlotPaths>,
}

/// An equation's plot, each part `None` where it has none.
struct PlotPaths {
    id: EquationId,
    fill: Option<gsk::Path>,
    unknown: Option<gsk::Path>,
    /// The curve's lines in [`groups`], and how far along its line each
    /// starts: 0 but for the later parts of a line that was divided.
    curve: Vec<(gsk::Path, f32)>,
    /// The curve's length, once asked for.
    length: OnceCell<f32>,
    /// The relation's points alone, filled, and the curve's holes.
    points: Option<gsk::Path>,
    holes: Option<gsk::Path>,
    /// The boundary isn't part of the region.
    dashed: bool,
}

impl Paths {
    fn new(plots: &[EquationPlot], vp: &Viewport, line_width: f64) -> Paths {
        let dot = graphing::graph::trace_point_radius(line_width) as f32;
        let of = plots.iter().map(|EquationPlot { id, plot, .. }| PlotPaths {
            id: *id,
            fill: path(vp, &plot.fill, true),
            unknown: path(vp, &plot.unknown, true),
            curve: curve(vp, &plot.curves),
            length: OnceCell::new(),
            // A line of one point is a point alone (x² + y² = 0).
            points: circles(
                vp,
                plot.curves.iter().filter(|l| l.len() == 1).map(|l| l[0]),
                dot,
            ),
            holes: circles(vp, plot.holes.iter().copied(), dot + 1.0),
            dashed: plot.boundary_dashed,
        });
        Paths {
            vp: *vp,
            line_width,
            of: of.collect(),
        }
    }
}

impl PlotPaths {
    fn length(&self) -> f32 {
        *self
            .length
            .get_or_init(|| self.curve.iter().map(|(path, _)| length(path)).sum())
    }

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

/// A curve's `lines` on the canvas of `vp`, as [`PlotPaths::curve`] has them.
fn curve(vp: &Viewport, lines: &[Polyline]) -> Vec<(gsk::Path, f32)> {
    let mut curve: Vec<(gsk::Path, f32)> = Vec::new();
    for Group { lines, goes_on } in groups(lines) {
        let start = match curve.last() {
            Some((before, start)) if goes_on => start + length(before),
            _ => 0.0,
        };
        curve.extend(path(vp, &lines, false).map(|path| (path, start)));
    }
    curve
}

/// The points a group of a curve's lines has at most.
const GROUP_POINTS: usize = 1000;

/// Lines of a curve that are stroked as one path.
#[derive(Debug, PartialEq)]
struct Group<'a> {
    lines: Vec<&'a [graphing::Point]>,
    /// It is a line's next part, from the point where the group before ends.
    goes_on: bool,
}

/// A curve's lines in groups: cairo takes far longer over one path of them
/// all (`y = sin(50x)`, `sin(x² + y²) = cos(xy)`). A line that is too long
/// for one is divided, and its parts are groups of their own: dashes begin
/// anew at each line, and go on only from part to part.
fn groups(lines: &[Polyline]) -> Vec<Group<'_>> {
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
        while rest.len() > GROUP_POINTS {
            let lines = vec![&rest[..GROUP_POINTS]];
            groups.push(Group { lines, goes_on });
            (rest, goes_on) = (&rest[GROUP_POINTS - 1..], true);
        }
        room = if goes_on {
            0
        } else {
            GROUP_POINTS - rest.len()
        };
        let lines = vec![rest];
        groups.push(Group { lines, goes_on });
    }
    groups
}

/// `lines` on the canvas of `vp`, as one path.
fn path(vp: &Viewport, lines: &[impl AsRef<[graphing::Point]>], closed: bool) -> Option<gsk::Path> {
    let b = gsk::PathBuilder::new();
    for line in lines.iter().map(AsRef::as_ref).filter(|l| l.len() > 1) {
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
    fill_opacity: f32,
    /// Blur, width (times the line's), opacity.
    glow: Option<(f32, f32, f32)>,
    hair_opacity: f32,
    hair_dash: Option<(f32, f32)>,
    /// Grow, colour (`None`: the curve's), opacity.
    halo: Option<(f32, Option<Rgba>, f32)>,
    ring: Option<Border>,
    bubble: Bubble,
}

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

/// The parts of the record at `path`.
fn parts<'a>(style: &'a Style, path: &str) -> Option<&'a BTreeMap<&'static str, Value>> {
    match style.get(path) {
        Some(Value::Record(r)) => Some(r),
        _ => None,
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

impl Look {
    fn of(style: &Style) -> Look {
        let c = &style.tokens.colors;
        let axis = parts(style, "graph.canvas.axis");
        let glow = parts(style, "graph.canvas.glow").map(|g| {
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
        let halo = parts(style, "graph.canvas.trace.halo").map(|h| {
            let color = match h.get("color") {
                Some(Value::Color(c)) => Some(*c),
                // "series": the curve's own.
                _ => None,
            };
            (number(h.get("grow")), color, number(h.get("opacity")))
        });
        let b = parts(style, "graph.canvas.trace.bubble");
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
        Look {
            background: match style.get("graph.canvas.background") {
                Some(Value::Paint(p)) => p.clone(),
                _ => Paint::Color(c.surface),
            },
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
            fill_opacity: style.number("graph.canvas.fill_opacity"),
            glow,
            hair_opacity: style.number("graph.canvas.trace.hair_opacity"),
            hair_dash,
            halo,
            ring: border(style.get("graph.canvas.trace.ring")),
            bubble,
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

/// The geometry a [`GraphView`] shows, and the plot requests that replace
/// it: inline when that takes little work ([`INLINE_WORK`]), so a light
/// graph keeps in step with panning, else on a worker, one job at a time.
/// A request made while a job runs waits for it to report back. If only the
/// view has moved since, the job's plots are shown (they are in the graph's
/// coordinates, so they lie where they should), and a long pan shows some
/// on the way. A graph that changed cancels the job, and a cancelled job's
/// plots are never shown (R12-M-06: an old worker finishing after a quick
/// inline plot put its old graph's curves back).
#[derive(Default)]
pub struct PlotJobs {
    /// The geometry shown.
    pub plots: Vec<EquationPlot>,
    /// The latest job (jobs are numbered from 1).
    latest: u64,
    /// The worker job running, if any.
    running: Option<Job>,
    /// A request is waiting for the running job to report back.
    again: bool,
    /// The graph took too much work to plot inline when last plotted or
    /// tried, and hasn't changed since: it goes straight to a worker.
    too_long: bool,
}

struct Job {
    number: u64,
    cancel: Arc<AtomicBool>,
}

/// How a plot request is answered.
pub enum Plan {
    /// Plotted inline: [`PlotJobs::plots`] are the new ones.
    Shown,
    /// Plot on a worker, polling the flag, then [`PlotJobs::finish`] with
    /// this job's number.
    Worker(u64, Arc<AtomicBool>),
    /// Nothing yet: a job is running; [`PlotJobs::finish`] asks for this
    /// request to be made again.
    Wait,
}

impl PlotJobs {
    /// The equations, a slider or a setting changed: what the graph took
    /// to plot says nothing of what it takes now, and what is being plotted
    /// is an older graph.
    pub fn graph_changed(&mut self) {
        self.too_long = false;
        self.cancel();
    }

    /// Cancels the running job, whose plots then won't be shown. True if
    /// there was one.
    pub fn cancel(&mut self) -> bool {
        if let Some(job) = &self.running {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.running.is_some()
    }

    /// A new request: `graph` as `vp` shows it.
    pub fn request(&mut self, graph: &Graph, vp: &Viewport) -> Plan {
        if !self.too_long {
            if let Some(plots) = graph.plot_parallel_within(vp, INLINE_WORK) {
                self.again = false;
                self.plots = plots;
                return Plan::Shown;
            }
            self.too_long = true;
        }
        if self.running.is_some() {
            self.again = true;
            return Plan::Wait;
        }
        self.latest += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.running = Some(Job {
            number: self.latest,
            cancel: cancel.clone(),
        });
        Plan::Worker(self.latest, cancel)
    }

    /// The worker job `number` reported back with its plots (`None`:
    /// cancelled or failed). They are shown unless it was cancelled, even
    /// if it finished before it saw that. True if a request is waiting:
    /// make it again.
    pub fn finish(&mut self, number: u64, plots: Option<Vec<EquationPlot>>) -> bool {
        let Some(job) = self.running.take_if(|j| j.number == number) else {
            return false;
        };
        if !job.cancel.load(Ordering::Relaxed)
            && let Some(plots) = plots
        {
            self.too_long = !is_quick(&plots);
            self.plots = plots;
        }
        std::mem::take(&mut self.again)
    }
}

/// Wheel units per scroll "line" (GTK reports discrete steps as ±1).
trait WheelLine {
    const WHEEL_DELTA_LINE: f64;
}
impl WheelLine for Viewport {
    const WHEEL_DELTA_LINE: f64 = graphing::viewport::WHEEL_DELTA;
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphing::plot::Plot;

    /// A row that takes too much work to plot inline.
    fn heavy() -> String {
        let terms: Vec<String> = (1..=30).map(|k| format!("sin({k}x)")).collect();
        format!("y={}", terms.join("+"))
    }

    /// Every line is in the groups, in order and with no point missing; one
    /// too long for a group goes on from the point where a part of it ends.
    #[test]
    fn a_curve_in_groups_is_all_its_lines() {
        let most = GROUP_POINTS;
        let of = |lengths: &[usize]| -> Vec<(Vec<usize>, bool)> {
            let point = |k| graphing::Point {
                x: k as f64,
                y: 0.0,
            };
            let lines: Vec<Polyline> = lengths
                .iter()
                .map(|n| (0..*n).map(point).collect())
                .collect();
            let groups = groups(&lines);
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
        assert!(groups(&[vec![], vec![graphing::Point { x: 0.0, y: 0.0 }]]).is_empty());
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

    fn geometry(plots: &[EquationPlot]) -> Vec<(EquationId, &Plot)> {
        plots.iter().map(|p| (p.id, &p.plot)).collect()
    }

    /// R12-M-06: a heavy plot goes to a worker; a quick edit while it runs
    /// is plotted inline and cancels it; the worker's report, arriving
    /// after (it finished before it saw the flag), is dropped: it plotted
    /// the old row.
    #[test]
    fn a_stale_worker_never_replaces_a_newer_inline_plot() {
        let vp = Viewport::default_for_size(760.0, 700.0);
        let mut graph = Graph::new();
        let id = graph.add_equation(&heavy());
        let mut jobs = PlotJobs::default();
        let Plan::Worker(job, cancel) = jobs.request(&graph, &vp) else {
            panic!("a heavy first plot is a worker's");
        };
        let old = graph.clone();

        graph.set_equation_text(id, "y=x");
        jobs.graph_changed();
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
        let new = graph.plot_parallel(&vp);
        assert_eq!(geometry(&jobs.plots), geometry(&new));
        assert!(cancel.load(Ordering::Relaxed), "the old job is cancelled");

        let stale = old
            .plot_parallel_cancellable(&vp, &AtomicBool::new(false))
            .expect("not cancelled");
        assert_ne!(geometry(&stale), geometry(&new));
        assert!(!jobs.finish(job, Some(stale)), "nothing waits");
        assert_eq!(geometry(&jobs.plots), geometry(&new));
        // The graph is still a quick one.
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
    }

    /// A view moved while a job runs waits for it: its plots are shown, and
    /// the request is made again, which then runs. A graph that changed
    /// cancels the job, and its report (stale) is dropped. A report from no
    /// running job changes nothing.
    #[test]
    fn a_request_during_a_job_is_made_again_after_it() {
        let mut vp = Viewport::default_for_size(760.0, 700.0);
        let mut graph = Graph::new();
        graph.add_equation(&heavy());
        let mut jobs = PlotJobs::default();
        let Plan::Worker(first, cancel) = jobs.request(&graph, &vp) else {
            panic!("a heavy first plot is a worker's");
        };
        let plots = graph.plot_parallel(&vp);
        vp.pan_pixels(3.0, 1.0);
        assert!(matches!(jobs.request(&graph, &vp), Plan::Wait));
        assert!(!cancel.load(Ordering::Relaxed), "only the view moved");
        assert!(jobs.finish(first, Some(plots.clone())));
        assert_eq!(geometry(&jobs.plots), geometry(&plots));

        let Plan::Worker(second, cancel) = jobs.request(&graph, &vp) else {
            panic!("the waiting request runs");
        };
        assert!(second > first && !cancel.load(Ordering::Relaxed));
        let old = graph.plot_parallel(&vp);
        graph.add_equation("y=x");
        jobs.graph_changed();
        assert!(cancel.load(Ordering::Relaxed), "the graph changed");
        assert!(matches!(jobs.request(&graph, &vp), Plan::Wait));
        assert!(jobs.finish(second, Some(old)));
        assert_eq!(geometry(&jobs.plots), geometry(&plots), "stale");

        let Plan::Worker(third, _) = jobs.request(&graph, &vp) else {
            panic!("the waiting request runs");
        };
        let new = graph.plot_parallel(&vp);
        assert!(!jobs.finish(third, Some(new.clone())));
        assert_eq!(geometry(&jobs.plots), geometry(&new));
        assert!(!jobs.finish(third, Some(Vec::new())));
        assert!(!jobs.finish(first, Some(Vec::new())));
        assert_eq!(geometry(&jobs.plots), geometry(&new));
    }
}
