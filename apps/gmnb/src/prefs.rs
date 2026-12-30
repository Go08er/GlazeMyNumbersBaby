//! Settings (upstream Settings.xaml: theme + about), plus the theme, its
//! options, its sounds and the window's opacity (docs/theming.md, "Options";
//! docs/theming-media.md, "When sounds play, and when they don't").

use std::rc::Rc;

use adw::prelude::*;

use std::cell::RefCell;

use gmnb_theme::OptionValue;
use gmnb_theme::layer::PREVIEW_SIZE;
use gmnb_theme::theme::{OptionDef, OptionKind};
use gtk::glib;

use crate::inert::{own_handler, tree, unheard};
use crate::layers::tile::Tile;
use crate::paced::{self, Ask};
use crate::pages::Ctx;
use crate::settings::Persist;
use crate::theme::{parse_hex, rgba, to_hex};
use crate::widgets::number_field::{Beside, NumberField};
use crate::window::{Window, apply_backdrop, apply_theme_setting};

/// Shown beside *Open themes folder*: installing a theme is running
/// someone's code.
const THEMES_ARE_CODE: &str = "Themes are code. Each runs inside GMNB in a sandbox, \
     and can only change how GMNB looks and sounds, but no protection is \
     complete: GMNB is not responsible for the actions of third-party themes. Make sure you trust \
     the theme author before you use it.";

/// The style class of the list's row for a chosen theme that isn't
/// installed.
const NOT_INSTALLED: &str = "wc-not-installed";

pub fn show(win: &Rc<Window>) {
    let ctx = win.ctx().clone();
    let dialog = adw::PreferencesDialog::new();
    dialog.set_title("Settings");
    dialog.add_css_class("wc-prefs");

    let page = adw::PreferencesPage::new();
    page.set_title("Appearance");

    // Mode.
    let group = adw::PreferencesGroup::builder().title("Mode").build();
    let theme = adw::ToggleGroup::new();
    // In DGMNB's order (its Settings page's "Style").
    for (name, label) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
        // Never cut short: a label of its own that doesn't ellipsize (the
        // toggle's would, to "S…", and the row's text took the room).
        let shown = gtk::Label::new(Some(label));
        theme.add(
            adw::Toggle::builder()
                .name(name)
                .label(label)
                .child(&shown)
                .build(),
        );
    }
    theme.set_active_name(Some(crate::window::appearance(
        &ctx.store.data.borrow().theme,
    )));
    // Its parts equal, as DGMNB's.
    theme.set_homogeneous(true);
    theme.set_valign(gtk::Align::Center);
    // In a bottom sheet enlarged switches can use the entire row width
    // before the title gets a single letter.
    ctx.hub.subscribe_style(&theme, |group, style| {
        group.set_orientation(if style.text_scale > 1.0 {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        });
    });
    let row = adw::ActionRow::builder()
        .title("Light or dark")
        .subtitle("Follows the system unless you choose otherwise")
        .build();
    row.add_suffix(&theme);
    // (GMNB_FOCUS=wc-light-dark: where the row is, for the tests.)
    row.add_css_class("wc-light-dark");
    group.add(&row);
    // Settings in the least window: one breakpoint for all of it, added to
    // the dialog once its setters are all in (below). libadwaita applies
    // only the last added of those whose condition holds: the sliders'
    // breakpoint, added after this one with the same condition, undid it
    // (the row's subtitle back, the toggles even, wider than the window
    // with a wide system font; round 6's CI run).
    let narrow = adw::Breakpoint::new(
        adw::BreakpointCondition::parse("max-width: 330sp").expect("a condition"),
    );
    // There the three toggles and the row's text don't fit side by side:
    // the toggles take only the room their labels need, and the row says
    // only its title (the toggles say the rest).
    narrow.add_setter(&theme, "homogeneous", Some(&false.to_value()));
    narrow.add_setter(&row, "subtitle", Some(&"".to_value()));
    {
        let ctx = ctx.clone();
        theme.connect_active_name_notify(move |t| {
            if ctx.layers.covers(t) {
                // Covered, Settings changes nothing (R15-M-02).
                let saved = crate::window::appearance(&ctx.store.data.borrow().theme);
                if t.active_name().as_deref() != Some(saved) {
                    t.set_active_name(Some(saved));
                }
                return;
            }
            let name = t
                .active_name()
                .map(|s| s.to_string())
                .unwrap_or_else(|| "system".into());
            apply_theme_setting(&name);
            ctx.store.data.borrow_mut().theme = name;
            ctx.store.persist();
        });
    }
    let accent = adw::SwitchRow::builder()
        .title("Use the desktop's accent colour")
        .subtitle("The colour your desktop or shell publishes; off, GMNB uses its own blue")
        .active(ctx.store.data.borrow().system_accent)
        .build();
    {
        let ctx = ctx.clone();
        accent.connect_active_notify(move |r| {
            let saved = ctx.store.data.borrow().system_accent;
            if ctx.layers.covers(r) {
                // Covered, Settings changes nothing (R15-M-02).
                if r.is_active() != saved {
                    r.set_active(saved);
                }
                return;
            }
            ctx.hub.set_system_accent(r.is_active());
            ctx.store.data.borrow_mut().system_accent = r.is_active();
            ctx.store.persist();
        });
    }
    group.add(&accent);
    page.add(&group);
    if let Some(scroll) = group
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
    {
        crate::window::show_scrollbar(&scroll);
    }

    // Theme, and the chosen theme's options.
    let themes = ThemeSettings::new(&ctx, &win.widget(), &dialog);
    page.add(&themes.group);
    page.add(&themes.options);
    // What the hub tells while Settings is open is told in Settings: the
    // window's toasts are under it (and hidden by it, narrow).
    {
        let dialog = dialog.downgrade();
        ctx.hub.set_front_tell(Some(Box::new(move |message: &str| {
            if let Some(dialog) = dialog.upgrade() {
                let toast = adw::Toast::new(message);
                // A theme's name is its own words: text, not markup.
                toast.set_use_markup(false);
                toast.set_timeout(4);
                dialog.add_toast(toast);
            }
        })));
    }
    // What became of the themes folder while Settings was closed (nothing
    // watches it then): a chosen theme whose folder went gives way to the
    // base look now, and one that came back is loaded.
    ctx.hub.sync_installed();
    // Opened while a theme compiles, the list is the themes' folders' names
    // and no option row is there: no theme's file is run, and both are
    // built as the compile ends (docs/directions.md §12.15).
    themes.rebuild_list();
    themes.rebuild_options_unless_switching();
    // Themes dragged into the folder show up while Settings is open.
    themes.watch();
    // Sound, under the theme they belong to.
    page.add(&sound_group(&ctx, &dialog));

    {
        // Window.
        let group = adw::PreferencesGroup::builder().title("Window").build();
        let percent = |v: f64| format!("{}%", (v * 100.0).round());
        let saved = f64::from(crate::settings::backdrop_alpha(
            ctx.store.data.borrow().background_opacity,
        ));
        let scale = crate::widgets::slider(crate::settings::MIN_BACKGROUND_OPACITY, 1.0, 0.05);
        scale.set_value(saved);
        scale.set_valign(gtk::Align::Center);
        scale.set_width_request(160);
        // (GMNB_STEPS' `slide:` finds it by this.)
        scale.add_css_class("wc-opacity-slider");
        // The range reports its value as a fraction (0.1); say it as shown.
        scale.update_property(&[
            gtk::accessible::Property::Label("Background opacity"),
            gtk::accessible::Property::ValueText(&percent(saved)),
        ]);
        let (field, entry, place) =
            percent_field(&ctx, &scale, "Background opacity", &percent(saved));
        // (GMNB_STEPS' `focus:` finds each field by a class of its own.)
        entry.add_css_class("wc-opacity-field");
        let opacity = slider_row(
            Some(&dialog),
            "Background opacity",
            "Lower lets your desktop show through, frosted if your compositor blurs translucent windows",
            &scale,
            &place,
        );
        {
            // The window follows the slider once a frame, at the value it
            // has then: the toolkit sends a step for every move it is told
            // of, and each step calls the theme's `style`
            // (docs/theming.md, "When a theme runs").
            let follow = {
                let ctx = ctx.clone();
                let pending = Rc::default();
                paced::OnceAFrame::new(&scale, move |v: f64| {
                    let alpha = crate::settings::backdrop_alpha(v);
                    apply_backdrop(&ctx.backdrop, alpha);
                    // One step of a drag: only the properties that change
                    // with the opacity are rewritten (the live provider).
                    ctx.hub.set_opacity(alpha, true);
                    ctx.store.data.borrow_mut().background_opacity = v;
                    persist_at_rest(&ctx, &pending);
                })
            };
            let ctx = ctx.clone();
            scale.connect_value_changed(move |s| {
                if ctx.layers.covers(s) {
                    // Covered, Settings changes nothing (R15-M-02): what
                    // was moved before it was covered stands.
                    follow.flush();
                    let saved = ctx.store.data.borrow().background_opacity;
                    let saved = f64::from(crate::settings::backdrop_alpha(saved));
                    if s.value() != saved {
                        s.set_value(saved);
                    }
                    return;
                }
                let v = s.value();
                field.show(&percent(v));
                s.update_property(&[gtk::accessible::Property::ValueText(&percent(v))]);
                follow.set(s, v);
            });
        }
        group.add(&opacity);
        let from_env = crate::RENDERER_FROM_ENV.get().copied().unwrap_or(false);
        let vulkan = adw::SwitchRow::builder()
            .title("Vulkan acceleration")
            .subtitle(if from_env {
                "GSK_RENDERER is set where GMNB was started, and decides instead"
            } else if crate::nvidia::draws_with_opengl(&win.widget()) {
                "NVIDIA’s OpenGL driver can turn keys black here. Off turns on software rendering, which has no black keys. Takes effect the next time GMNB starts"
            } else {
                "Off turns on software rendering: far less memory, plainer motion. Takes effect the next time GMNB starts"
            })
            .active(ctx.store.data.borrow().vulkan)
            .build();
        {
            let ctx = ctx.clone();
            vulkan.connect_active_notify(move |r| {
                let saved = ctx.store.data.borrow().vulkan;
                if ctx.layers.covers(r) {
                    // Covered, Settings changes nothing (R15-M-02).
                    if r.is_active() != saved {
                        r.set_active(saved);
                    }
                    return;
                }
                ctx.store.data.borrow_mut().vulkan = r.is_active();
                ctx.store.persist();
            });
        }
        group.add(&vulkan);
        page.add(&group);

        page.add(&graphing_group(&ctx));
    }

    // About.
    let group = adw::PreferencesGroup::builder().title("About").build();
    let about_row = adw::ButtonRow::builder()
        .title(format!("About {}", crate::APP_NAME))
        .end_icon_name("go-next-symbolic")
        .build();
    {
        let (win, ctx) = (win.widget(), ctx.clone());
        about_row.connect_activated(move |_| about(&win, &ctx.hub.credits()));
    }
    group.add(&about_row);
    page.add(&group);

    dialog.add(&page);
    dialog.add_breakpoint(narrow);
    // The theme rows' handlers live as long as the dialog does; once it
    // has closed, nothing more is asked of the theme for it, the watch on
    // the themes folder ends, and the hub tells the window again.
    let weak = Rc::downgrade(win);
    // (The dialog gives the focus back as it closes, before the page is
    // told, and GTK selects all of an equation as it gets it.)
    let selected = win.landing_selection();
    dialog.connect_closed(move |_| {
        themes.stop();
        themes.unwatch();
        themes.ctx.hub.set_front_tell(None);
        // The page has the focus back (MainPage.xaml.cs:412-414). At once,
        // for the dialog has uncovered it, and a key pressed while it is
        // still fading may move the focus on.
        if let Some(win) = weak.upgrade() {
            win.land_with(selected);
        }
    });
    // A dialog's keys never reach the window's controllers.
    crate::window::own_keys(&dialog);
    // On its first choice (SetDefaultFocus, Settings.xaml.cs:63).
    dialog.set_focus(Some(&theme));
    dialog.present(Some(&win.widget()));
    fit_least_window(&dialog);
}

/// The row of a slider and its number. Wide, the slider stands between the
/// words and the number; narrow, on a line of its own under both, as Number
/// precision's: beside them it left the words some 60 px ("Backgro-und
/// opacity", fourteen lines). One row either way, so that what hides it,
/// turns it off or draws its edges has both lines.
///
/// Narrow is what libadwaita's preferences dialog takes for it, by the one
/// breakpoint of its own: 400 px, in a window of 412. (At each breakpoint
/// the dialog's content is off the screen for a frame, which takes the
/// focus from a field: one more would do it at one more width.)
fn slider_row(
    dialog: Option<&adw::PreferencesDialog>,
    title: &str,
    subtitle: &str,
    scale: &gtk::Scale,
    number: &gtk::Widget,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .build();
    let [beside, under] = [(); 2].map(|()| gtk::Box::new(gtk::Orientation::Horizontal, 0));
    beside.append(scale);
    row.add_suffix(&beside);
    row.add_suffix(number);
    under.set_visible(false);
    under.set_margin_start(12);
    under.set_margin_end(12);
    under.set_margin_bottom(10);
    // (libadwaita's styles find the words' line as the child of a `row`.)
    let lines = gtk::Box::builder()
        .css_name("row")
        .orientation(gtk::Orientation::Vertical)
        .build();
    if let Some(words) = row.child() {
        row.set_child(gtk::Widget::NONE);
        lines.append(&words);
    }
    lines.append(&under);
    row.set_child(Some(&lines));
    let bin = dialog.and_then(|d| tree(&d.child()?).find_map(|w| w.downcast().ok()));
    let Some(bin): Option<adw::BreakpointBin> = bin else {
        return row;
    };
    let scale = scale.clone();
    let stand = move |bin: &adw::BreakpointBin| {
        let narrow = bin.current_breakpoint().is_some();
        // (Its own, not `is_visible`: the theme may hide the whole row.)
        if under.get_visible() == narrow {
            return;
        }
        let (from, to) = if narrow {
            (&beside, &under)
        } else {
            (&under, &beside)
        };
        let focus = scale.is_focus();
        from.remove(&scale);
        to.append(&scale);
        beside.set_visible(!narrow);
        under.set_visible(narrow);
        if focus {
            scale.grab_focus();
        }
    };
    stand(&bin);
    // Let go with the row (a theme's are built again, the dialog stays).
    bin.connect_closure(
        "notify::current-breakpoint",
        false,
        glib::closure_local!(
            #[watch]
            lines,
            move |bin: adw::BreakpointBin, _: glib::ParamSpec| {
                let _ = lines;
                stand(&bin);
            }
        ),
    );
    row
}

/// What libadwaita's bottom sheet, which Settings is shown in when the
/// window is narrow, puts around a dialog: 6 px each side (measured, 1.9).
const SHEET_EDGES: i32 = 12;
/// The width the least window leaves a dialog in a bottom sheet.
const LEAST_DIALOG: i32 = appcore::metrics::window::MIN_SIZE.0 as i32 - SHEET_EDGES;

/// libadwaita's preferences dialog asks for 360 px however narrow its
/// page could be (the width request of the breakpoint bin in its
/// template). In a bottom sheet that is 372 px, more than a new window
/// (360 px) or the least one (300 px) has: the sheet was cut off at the
/// window's edge and its rows squeezed. Settings asks for what the least
/// window leaves instead, and its rows for no more than that; wider, it
/// is laid out as before.
fn fit_least_window(dialog: &adw::PreferencesDialog) {
    // As high as it asked to be (150 px in libadwaita 1.9).
    let mut height = -1;
    let mut todo = vec![dialog.clone().upcast::<gtk::Widget>()];
    while let Some(w) = todo.pop() {
        if w.is::<adw::BreakpointBin>() && w.width_request() > LEAST_DIALOG {
            w.set_width_request(LEAST_DIALOG);
            height = height.max(w.height_request());
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            todo.push(c);
        }
    }
    // A dialog with breakpoints of its own (`show`) needs a least size.
    dialog.set_size_request(LEAST_DIALOG, height.max(150));
}

/// Settings' Theme group and the chosen theme's options under it.
struct ThemeSettings {
    ctx: Rc<Ctx>,
    window: gtk::glib::WeakRef<adw::ApplicationWindow>,
    /// Settings itself: what its own toasts are shown in.
    dialog: gtk::glib::WeakRef<adw::PreferencesDialog>,
    group: adw::PreferencesGroup,
    /// Over the list while it is the folders' names
    /// ([`ThemeSettings::rebuild_list`]).
    compiling: gtk::Label,
    list: gtk::ListBox,
    /// *Restore built-in themes*: shown while a built-in theme has no
    /// folder.
    restore: gtk::Button,
    /// The watch on the themes folder, while Settings is open.
    watch: RefCell<Option<Rc<crate::watch::Watch>>>,
    /// What the theme's author should know: its error and its notes.
    report: gtk::Label,
    /// Holds one group per `group` of the theme's options.
    options: adw::PreferencesGroup,
    options_box: gtk::Box,
    /// Each option row and its option, to show or hide as `visible` says.
    rows: RefCell<Vec<(gtk::Widget, Rc<OptionDef>)>>,
    /// Each slider's number field and its option, and the theme they are
    /// of: one being typed in as the rows are built again gives what is
    /// typed, and the focus, to the one in its place.
    fields: RefCell<Vec<(Rc<OptionDef>, Rc<NumberField>)>>,
    fields_of: RefCell<String>,
    /// Each tile a `preview` draws, with its option (the one its row and
    /// its other tiles hold) and its choice: they are drawn again when
    /// `ctx` changes. (Each tile held a copy of the whole option, all its
    /// choices with it: an option of 2,000 choices was four million
    /// choices' worth as Settings opened.)
    tiles: RefCell<Vec<(Tile, Rc<OptionDef>, gmnb_theme::theme::Choice)>>,
    /// The `ctx` the rows' `visible` and the tiles were last asked for:
    /// each is asked once for each ([`ThemeSettings::want_ctx`]).
    asked_ctx: RefCell<Option<gmnb_theme::Ctx>>,
    /// The calls into the theme still to make (`visible`, `preview`), in
    /// passes that never hold the window.
    turns: Rc<paced::Turns>,
    /// The theme's load the tiles' options are of ([`Hub::epoch`]): after
    /// another, they are the options of a theme that isn't loaded, and
    /// are built again, not drawn.
    tiles_epoch: std::cell::Cell<u64>,
    /// Set while the list or the options are being built: their widgets'
    /// signals then change nothing.
    building: std::cell::Cell<bool>,
    /// Settings has closed.
    closed: std::cell::Cell<bool>,
    /// The options are to be built again ([`ThemeSettings::rebuild_soon`]).
    rebuild_asked: std::cell::Cell<bool>,
    /// The list wasn't built again while the theme chosen waited for its
    /// modules ([`ThemeSettings::rebuild_list_unless_switching`]), or was
    /// built then, of folders' names: a choice that shows at once, giving
    /// that compile up, builds it.
    list_waits: std::cell::Cell<bool>,
    pending: Rc<RefCell<Option<gtk::glib::SourceId>>>,
}

impl ThemeSettings {
    fn new(
        ctx: &Rc<Ctx>,
        window: &adw::ApplicationWindow,
        dialog: &adw::PreferencesDialog,
    ) -> Rc<Self> {
        let group = adw::PreferencesGroup::builder()
            .title("Theme")
            .description(THEMES_ARE_CODE)
            .build();
        let compiling = gtk::Label::builder()
            .label("Compiling…")
            .xalign(0.0)
            .margin_bottom(10)
            .visible(false)
            .css_classes(["caption", "dim-label"])
            .build();
        group.add(&compiling);
        // (GMNB_STEPS' `themes` reads the list by its class.)
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list", "wc-theme-list"])
            .build();
        group.add(&list);
        let report = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .xalign(0.0)
            .selectable(true)
            .margin_top(10)
            .visible(false)
            // (GMNB_STEPS' `report` reads it by its class.)
            .css_classes(["caption", "dim-label", "wc-theme-report"])
            .build();
        group.add(&report);
        // The buttons wrap to a second line rather than widen Settings (three
        // while Restore shows).
        let buttons = adw::WrapBox::builder()
            .child_spacing(8)
            .line_spacing(8)
            .margin_top(12)
            .build();
        // (GMNB_STEPS' `press` finds the buttons by their classes.)
        let reload = gtk::Button::builder()
            .label("Reload theme")
            .tooltip_text("Run the theme's file again, after you have edited it")
            .build();
        // (Each class is added to the classes GTK gives a labelled button,
        // not in their place: given to the builder, it replaced
        // `text-button`, and the button lost its padding; Reload's was 14
        // px narrower than 0.3's, Neon's final 6 found the other two.)
        reload.add_css_class("wc-reload-theme");
        let open = gtk::Button::builder()
            .label("Open themes folder")
            .tooltip_text(format!(
                "Every theme is a folder here: drag new ones in. {}",
                crate::theme::user_dir().display()
            ))
            .build();
        open.add_css_class("wc-open-themes");
        let restore = gtk::Button::builder()
            .label("Restore built-in themes")
            .tooltip_text("Put back the themes GMNB comes with whose folders were deleted")
            .visible(false)
            .build();
        restore.add_css_class("wc-restore-themes");
        for button in [&reload, &open, &restore] {
            if let Some(label) = button.child().and_downcast::<gtk::Label>() {
                crate::window::wrap_large(&label);
            }
        }
        buttons.append(&reload);
        buttons.append(&open);
        buttons.append(&restore);
        group.add(&buttons);

        // (Shown once it has rows: `rebuild_options`.)
        let options = adw::PreferencesGroup::builder().visible(false).build();
        let options_box = gtk::Box::new(gtk::Orientation::Vertical, 24);
        options.add(&options_box);

        let this = Rc::new(ThemeSettings {
            ctx: ctx.clone(),
            window: window.downgrade(),
            dialog: dialog.downgrade(),
            group,
            compiling,
            list,
            restore: restore.clone(),
            watch: RefCell::default(),
            report,
            options,
            options_box,
            rows: RefCell::default(),
            fields: RefCell::default(),
            fields_of: RefCell::default(),
            tiles: RefCell::default(),
            asked_ctx: RefCell::default(),
            turns: paced::Turns::new(),
            tiles_epoch: std::cell::Cell::new(0),
            building: std::cell::Cell::new(false),
            closed: std::cell::Cell::new(false),
            rebuild_asked: std::cell::Cell::new(false),
            list_waits: std::cell::Cell::new(false),
            pending: Rc::default(),
        });
        {
            // `ctx` (the desktop's light or dark, its accent, reduced motion,
            // its font, the opacity, the options): whether each row is
            // shown, then the tiles, follow, whether or not the style changed
            // with it. One subscription for them all (one a grid drew every
            // grid's tiles again, for each grid). (The style isn't followed:
            // with `ctx` as it was, it changes only as a theme is loaded or
            // unloaded, and the rows are built again then.)
            let weak = Rc::downgrade(&this);
            this.ctx.hub.subscribe_ctx(&this.options_box, move |_| {
                if let Some(t) = weak.upgrade() {
                    t.follow_ctx();
                }
            });
        }
        {
            // A theme with modules switches in once they have compiled,
            // a moment after it was chosen: its options are shown then, and
            // the folders of its modules watched. (A theme unloaded tells
            // this after its frame, by when a load may wait for its modules:
            // that one tells again as it switches in.)
            let weak = Rc::downgrade(&this);
            this.ctx.hub.subscribe_switch(&this.options_box, move |_| {
                if let Some(t) = weak.upgrade() {
                    t.rebuild_list_unless_switching();
                    t.rebuild_options_unless_switching();
                    if let Some(watch) = t.watch.borrow().as_ref() {
                        watch.sync();
                    }
                }
            });
        }
        {
            let weak = Rc::downgrade(&this);
            reload.connect_clicked(move |b| {
                let Some(t) = weak.upgrade() else { return };
                if t.ctx.layers.covers(b) {
                    return;
                }
                t.ctx.hub.reload();
                // (A theme whose modules compile again switches in later,
                // and both are built then.)
                t.rebuild_list_unless_switching();
                t.rebuild_options_unless_switching();
                t.sync_watch();
            });
        }
        {
            let weak = Rc::downgrade(&this);
            open.connect_clicked(move |b| {
                let Some(t) = weak.upgrade() else { return };
                if t.ctx.layers.covers(b) {
                    return;
                }
                t.open_folder();
            });
        }
        {
            let weak = Rc::downgrade(&this);
            restore.connect_clicked(move |b| {
                let Some(t) = weak.upgrade() else { return };
                if t.ctx.layers.covers(b) {
                    return;
                }
                let failed = crate::theme::restore_built_ins(&t.ctx.store, &t.ctx.hub);
                if let Some(first) = failed.first() {
                    t.toast(&format!("A built-in theme couldn't be restored: {first}"));
                }
                t.refresh();
            });
        }
        this
    }

    /// A toast in Settings (text, not markup: a path may hold `&`), and
    /// the same on stderr.
    fn toast(&self, text: &str) {
        eprintln!("gmnb: {text}");
        if let Some(dialog) = self.dialog.upgrade() {
            let toast = adw::Toast::new(text);
            toast.set_use_markup(false);
            toast.set_timeout(10);
            dialog.add_toast(toast);
        }
    }

    /// *Open themes folder*: the folder in the app the desktop opens
    /// folders with, so that themes can be dragged into it.
    ///
    /// - Outside a sandbox: the default handler for folders
    ///   (`inode/directory`) that the user's `mimeapps.list` names, asked
    ///   of GIO itself. (GTK's own launcher, as of 4.22, hands the folder to
    ///   the desktop portal whenever the session bus has one, sandboxed or
    ///   not, and the portal looks the handler up in its own environment,
    ///   or asks.)
    /// - In the Flatpak (`/.flatpak-info`, as GTK tells): through GTK's
    ///   launcher, which hands the portal's OpenURI.OpenFile the folder; the
    ///   portal opens a folder with the host's default handler for folders
    ///   without asking. (Its OpenDirectory would show the folder inside the
    ///   one that holds it, through FileManager1, whichever file manager
    ///   owns that.)
    ///
    /// If nothing opens it, a toast says why and where the folder is.
    fn open_folder(self: &Rc<Self>) {
        use gtk::gio;
        let dir = crate::theme::user_dir();
        let failed = {
            let (weak, dir) = (Rc::downgrade(self), dir.display().to_string());
            move |why: &str| {
                if let Some(t) = weak.upgrade() {
                    t.toast(&format!(
                        "Couldn't open the themes folder: {why}. It is {dir}"
                    ));
                }
            }
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            failed(&e.to_string());
            return;
        }
        let file = gio::File::for_path(&dir);
        let window = self.window.upgrade();
        if std::path::Path::new("/.flatpak-info").exists() {
            gtk::FileLauncher::new(Some(&file)).launch(
                window.as_ref(),
                gio::Cancellable::NONE,
                move |opened| match opened {
                    Err(e) if !e.matches(gtk::DialogError::Dismissed) => failed(e.message()),
                    _ => {}
                },
            );
            return;
        }
        let Some(app) = gio::AppInfo::default_for_type("inode/directory", false) else {
            failed("no app is set to open folders");
            return;
        };
        let launch = window
            .map(|w| WidgetExt::display(&w))
            .or_else(gtk::gdk::Display::default)
            .map(|display| display.app_launch_context());
        let name = app.display_name().to_string();
        app.launch_uris_async(
            &[file.uri().as_str()],
            launch.as_ref(),
            gio::Cancellable::NONE,
            move |opened| {
                if let Err(e) = opened {
                    failed(&format!("{name} didn't start ({})", e.message()));
                }
            },
        );
    }

    /// Watches the themes folder while Settings is open: what is dragged
    /// in, deleted or changed there shows in the list.
    fn watch(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let hub = Rc::downgrade(&self.ctx.hub);
        let watch = crate::watch::Watch::start(
            &crate::theme::user_dir(),
            move || {
                hub.upgrade()
                    .map(|h| (h.active(), h.load_number()))
                    .unwrap_or_default()
            },
            {
                let hub = Rc::downgrade(&self.ctx.hub);
                move || hub.upgrade().map(|h| h.module_files()).unwrap_or_default()
            },
            {
                let hub = Rc::downgrade(&self.ctx.hub);
                move || hub.upgrade().is_some_and(|h| h.modules_changed())
            },
            move || weak.upgrade().is_some_and(|t| t.refresh()),
            {
                // One of the chosen theme's modules changed: the theme is
                // loaded again, as Reload loads it.
                let weak = Rc::downgrade(self);
                move || {
                    if let Some(t) = weak.upgrade() {
                        eprintln!(
                            "gmnb: theme “{}” loaded again: one of its modules changed",
                            t.ctx.hub.active()
                        );
                        t.ctx.hub.reload_watched();
                        // (A module changed is one to compile: the theme
                        // switches in later, and both are built then.)
                        t.rebuild_list_unless_switching();
                        t.rebuild_options_unless_switching();
                        t.sync_watch();
                    }
                }
            },
        );
        self.watch.replace(Some(watch));
        // A load that waits for its modules has them watched at once, a
        // choice of the run's own (`GMNB_STEPS`' `theme:`, the bench) too
        // (16-AD4: synced only once it switched in, or after the choice
        // was saved and the rows built again).
        let weak = Rc::downgrade(self);
        self.ctx.hub.subscribe_load(&self.list, move |_| {
            if let Some(t) = weak.upgrade() {
                t.sync_watch();
            }
        });
    }

    /// The watch on the themes folder after a load of the chosen theme: the
    /// modules it names now watched, from now, not at the folder's next
    /// change (Astra's seventh review, item 2: Reload and a module's change
    /// loaded a theme that named a module in a folder not made yet, and its
    /// coming wasn't noticed). A theme waiting for its modules is synced
    /// for again when it switches in.
    fn sync_watch(&self) {
        if let Some(watch) = self.watch.borrow().as_ref() {
            watch.sync();
        }
    }

    /// Settings closed: nothing watches the themes folder any more.
    fn unwatch(&self) {
        if let Some(watch) = self.watch.take() {
            watch.stop();
        }
    }

    /// The themes folder changed: the list as it is now; and a chosen
    /// theme whose folder went gives way to the base look (with a toast),
    /// one that came back is loaded, and the options follow.
    /// Whether it loaded the chosen theme (it went, or came back).
    fn refresh(self: &Rc<Self>) -> bool {
        let changed = self.ctx.hub.sync_installed();
        // (A theme come back that compiles its modules switches in later,
        // and both are built then; so is the list for a change of the folder
        // while the theme chosen compiles.)
        self.rebuild_list_unless_switching();
        if changed {
            self.rebuild_options_unless_switching();
            self.sync_watch();
        }
        changed
    }

    /// [`Self::rebuild_list`], but not while the theme chosen waits for its
    /// modules ([`Hub::switching`]). The list runs every other installed
    /// theme's file, and the crash marker names each while it runs
    /// (docs/directions.md §12.10), not the theme compiling: a crash of that
    /// compile meanwhile left the marker naming another theme (Gemini Neon's
    /// confirming review of 0.4, item 1). It is built as the theme switches
    /// in (`subscribe_switch`), or as a choice that shows at once gives the
    /// compile up ([`Self::list_waits`]).
    fn rebuild_list_unless_switching(self: &Rc<Self>) {
        if self.ctx.hub.switching() {
            self.list_waits.set(true);
        } else {
            self.rebuild_list();
        }
    }

    /// [`Self::rebuild_options`], but not while the theme chosen waits for
    /// its modules ([`Hub::switching`]), as a choice leaves them (f76c670).
    /// Nothing of the theme showing runs meanwhile: its rows built again
    /// stood with every tile blank and the rows its `visible` hid shown, till
    /// the theme switched in, which builds them (`subscribe_switch`). A load
    /// that shows at once and gives the compile up builds them itself.
    fn rebuild_options_unless_switching(self: &Rc<Self>) {
        if !self.ctx.hub.switching() {
            self.rebuild_options();
        }
    }

    /// The installed themes, the base look first: one row each, the
    /// chosen one marked, and those GMNB comes with marked so; and
    /// *Restore built-in themes* while one of those has no folder. Built
    /// while a theme compiles (Settings opens then: [`show`]), the themes
    /// are listed by their folders' names ([`Hub::list`]), under a line that
    /// says so, until the list is built again as the compile ends.
    fn rebuild_list(self: &Rc<Self>) {
        // Closed, nothing is built again (a switch-in it was told of while
        // its dialog wasn't gone yet: Gemini's ninth review).
        if self.closed.get() {
            return;
        }
        let compiling = self.ctx.hub.switching();
        self.list_waits.set(compiling);
        self.compiling.set_visible(compiling);
        // The row the keyboard's focus is in, if it is in the list: the rows
        // are made again, and the focus, with the row it was on removed,
        // went to the first (a theme with modules switches in a moment
        // after it is chosen, and rebuilds the list then: Space on Aurora
        // left the focus on the base look's row).
        let focused = self
            .list
            .focus_child()
            .map(|row| row.widget_name().to_string());
        self.building.set(true);
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
        let active = self.ctx.hub.active();
        let mut first: Option<gtk::CheckButton> = None;
        let mut listed = self.ctx.hub.list();
        // A chosen theme that isn't installed stays the choice: show it.
        let missing = !listed.iter().any(|l| l.id == active);
        if missing {
            listed.push(crate::theme::Listed {
                id: active.clone(),
                name: active.clone(),
                description: String::new(),
                comes_with: false,
                error: Some("Not installed".into()),
            });
        }
        for l in listed {
            let check = gtk::CheckButton::builder()
                .valign(gtk::Align::Center)
                .active(l.id == active)
                .build();
            match &first {
                Some(first) => check.set_group(Some(first)),
                None => first = Some(check.clone()),
            }
            let subtitle = row_subtitle(&l.description, l.error.as_deref());
            let row = adw::ActionRow::builder()
                .title(gtk::glib::markup_escape_text(&l.name))
                .subtitle(gtk::glib::markup_escape_text(&subtitle))
                .subtitle_lines(3)
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            // (GMNB_STEPS' `themes` reads each row's theme by its name.)
            row.set_widget_name(if l.id.is_empty() { "base" } else { &l.id });
            if missing && l.id == active {
                row.add_css_class(NOT_INSTALLED);
            }
            if l.comes_with {
                // On two lines: narrow, it would take the description's
                // room. (GMNB_STEPS' `themes` finds it by its class.)
                let mark = gtk::Label::new(Some("Comes with\nGMNB"));
                mark.add_css_class("caption");
                mark.add_css_class("dim-label");
                mark.add_css_class("wc-comes-with");
                crate::window::wrap_large(&mark);
                mark.set_justify(gtk::Justification::Right);
                mark.set_xalign(1.0);
                mark.set_tooltip_text(Some(
                    "GMNB put this theme's folder in the themes folder. Delete the folder to \
                     remove it; Restore built-in themes brings it back",
                ));
                row.add_suffix(&mark);
            }
            check.update_property(&[gtk::accessible::Property::Label(&l.name)]);
            let weak = Rc::downgrade(self);
            let id = l.id.clone();
            check.connect_toggled(move |c| {
                let Some(t) = weak.upgrade() else { return };
                if t.building.get() || !c.is_active() {
                    return;
                }
                if t.ctx.layers.covers(c) {
                    // Covered, Settings changes nothing (R15-M-02).
                    t.rebuild_list_unless_switching();
                    return;
                }
                if t.ctx.hub.active() != id {
                    // Saved before the theme runs, so that a crash in its
                    // load or its first `style` leaves the crash marker
                    // naming the saved choice: the next start shows the
                    // base look and says why. (Saved after, the start
                    // after such a crash loaded the theme chosen before,
                    // and said nothing.)
                    t.ctx.store.data.borrow_mut().active_theme = id.clone();
                    t.ctx.store.persist();
                    t.ctx.hub.set_theme(&id);
                    t.refresh_chosen_row();
                    // (Watched before the rows are built.)
                    t.sync_watch();
                    // One that waits for its modules switches in later, and
                    // its rows are built then (`subscribe_switch`); till
                    // then the rows of the theme showing stay as they are,
                    // each tile and whether each row is shown with them,
                    // for nothing of that theme runs meanwhile
                    // (`Hub::switching`): built again now, the tiles were
                    // places and the rows its `visible` hid came back.
                    if !t.ctx.hub.switching() {
                        // One that shows at once gives up a compile the
                        // list waited for (Reload's, a module's change's):
                        // it is built now.
                        if t.list_waits.get() {
                            t.rebuild_list();
                        }
                        t.rebuild_options();
                    }
                    // The chosen theme's folder is watched wherever it
                    // falls, from now, not at the folder's next change.
                    if let Some(watch) = t.watch.borrow().as_ref() {
                        watch.sync();
                    }
                    t.drop_uninstalled_rows();
                }
            });
            self.list.append(&row);
        }
        self.restore.set_visible(self.ctx.hub.built_ins_missing());
        self.building.set(false);
        if let Some(name) = focused {
            let mut row = self.list.first_child();
            while let Some(r) = row {
                if r.widget_name() == name {
                    r.grab_focus();
                    break;
                }
                row = r.next_sibling();
            }
        }
        self.sync_report();
    }

    /// The row of the theme just chosen says what its load found, as the
    /// list built again after Reload says: its name and description, or
    /// why it doesn't load. One the crash marker kept off was listed by its
    /// folder's name with the marker's note, which stayed once it loaded
    /// (its file isn't run again for this). The other rows stay as they
    /// are; a theme waiting for its modules is listed again as it switches
    /// in.
    fn refresh_chosen_row(&self) {
        let Some(found) = self.ctx.hub.chosen_meta() else {
            return;
        };
        let id = self.ctx.hub.active();
        let (name, subtitle) = match found {
            Ok(meta) => (
                meta.name,
                row_subtitle(meta.description.as_deref().unwrap_or_default(), None),
            ),
            Err(e) => (id.clone(), row_subtitle("", Some(&e))),
        };
        let mut row = self.list.first_child();
        while let Some(r) = row {
            row = r.next_sibling();
            if r.widget_name().as_str() != id {
                continue;
            }
            if let Ok(r) = r.downcast::<adw::ActionRow>() {
                r.set_title(&gtk::glib::markup_escape_text(&name));
                r.set_subtitle(&gtk::glib::markup_escape_text(&subtitle));
                if let Some(check) = r.activatable_widget() {
                    check.update_property(&[gtk::accessible::Property::Label(&name)]);
                }
            }
            break;
        }
    }

    /// A theme that was chosen but isn't installed is listed so that it
    /// can be seen to be the choice ([`Self::rebuild_list`], which marks
    /// its row [`NOT_INSTALLED`]); once another is chosen its row goes
    /// (R5-C-1: it stayed, "Doesn't load: Not installed", until the folder
    /// next changed). The others' rows stay as they are, so that the
    /// keyboard's focus stays where it is, and the themes aren't listed
    /// (run) again.
    fn drop_uninstalled_rows(&self) {
        let active = self.ctx.hub.active();
        let active = if active.is_empty() { "base" } else { &active };
        let mut gone = Vec::new();
        let mut row = self.list.first_child();
        while let Some(r) = row {
            row = r.next_sibling();
            if r.has_css_class(NOT_INSTALLED) && r.widget_name().as_str() != active {
                gone.push(r);
            }
        }
        for r in gone {
            self.list.remove(&r);
        }
    }

    /// The theme's error and its notes, under the list.
    fn sync_report(&self) {
        let hub = &self.ctx.hub;
        let mut lines = Vec::new();
        if let Some(e) = hub.error() {
            lines.push(format!("The base look is showing: {e}"));
        }
        lines.extend(hub.notes().iter().map(|n| n.to_string()));
        self.report.set_text(&lines.join("\n"));
        self.report.set_visible(!lines.is_empty());
    }

    /// One option changed: tell the theme, save it, and show or hide the
    /// options as their `visible` now says. `built`: the load of the theme
    /// the control's rows were built for ([`Hub::epoch`]); a control of
    /// rows built for another than the one showing (it was loaded since,
    /// and they weren't built again) writes nothing, and the rows are built
    /// again, of the theme now (Astra's eleventh review, item 1: a toggle of
    /// theme A's rows wrote its `flag` to theme B's settings, and saved it).
    fn changed(self: &Rc<Self>, built: u64, id: &str, value: OptionValue, drag: bool) {
        if built != self.ctx.hub.epoch() {
            self.rebuild_soon();
            return;
        }
        // The theme showing, whose options these are: not the one chosen
        // last, while its modules compile (the rows are still the showing
        // theme's, and `set_option` changes its).
        let theme = self.ctx.hub.shown();
        if theme.is_empty() {
            // (The theme went since the rows were made: nothing to change.)
            return;
        }
        // Whether each row is shown is asked again, before the option is
        // set: a style that changes with it asks for the tiles, and the
        // rows go first in that same pass, not in one of their own.
        self.want_visible();
        // Saved first: what is saved is the store's, which the theme is
        // told (17-D3).
        self.ctx
            .store
            .data
            .borrow_mut()
            .set_option(&theme, id, &value);
        self.ctx.hub.set_option(id, value.clone(), drag);
        if drag {
            persist_at_rest(&self.ctx, &self.pending);
        } else {
            self.ctx.store.persist();
        }
        self.want_ctx();
        self.ask();
        self.sync_report();
    }

    /// The options built again, of the theme now, once the main loop has
    /// its turn (a control of rows built for a load before it was used:
    /// [`ThemeSettings::changed`]); once, however many such come first.
    fn rebuild_soon(self: &Rc<Self>) {
        if self.rebuild_asked.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        gtk::glib::idle_add_local_once(move || {
            if let Some(t) = weak.upgrade() {
                t.rebuild_asked.set(false);
                if !t.closed.get() {
                    t.rebuild_options_unless_switching();
                }
            }
        });
    }

    /// Asks the theme again whether each row is shown, then has it draw
    /// every tile again (still pictures), for the `ctx` there is now, once
    /// for each `ctx` ([`Hub::subscribe_ctx`]); not while the options are
    /// being built or changed in a batch (they are asked after).
    fn follow_ctx(self: &Rc<Self>) {
        if self.building.get() {
            return;
        }
        self.want_ctx();
        self.ask();
    }

    /// Every row with a `visible`, to be asked again, then every tile, to
    /// be drawn, for the `ctx` there is now, if they haven't been asked for
    /// that one ([`asks_for_ctx`]). Each row and tile keeps what it shows
    /// until then. (Only the tiles were: an option a `visible` of
    /// `ctx.dark` hid stayed hidden as the desktop turned dark with
    /// Settings open, till an option changed or Settings opened again.)
    fn want_ctx(&self) {
        if self.building.get() || self.tiles_epoch.get() != self.ctx.hub.epoch() {
            return;
        }
        let ctx = self.ctx.hub.frame_ctx();
        let asks = asks_for_ctx(
            self.asked_ctx.borrow().as_ref(),
            &ctx,
            self.rows.borrow().iter().map(|(_, o)| o.visible.is_some()),
            self.tiles.borrow().len(),
        );
        for ask in asks {
            self.turns.ask(ask);
        }
        self.asked_ctx.replace(Some(ctx));
    }

    /// Every row with a `visible`, to be asked again.
    fn want_visible(&self) {
        for (n, (_, option)) in self.rows.borrow().iter().enumerate() {
            if option.visible.is_some() {
                self.turns.ask(Ask::Visible(n));
            }
        }
    }

    /// Asks the theme what is waiting: one call now, the rest in passes to
    /// come while Settings is open.
    fn ask(self: &Rc<Self>) {
        self.go(true);
    }

    /// [`ThemeSettings::ask`], every pass after this turn of the main loop
    /// (`now` false: [`paced::Turns::go`]).
    fn go(self: &Rc<Self>, now: bool) {
        // Closed, Settings asks nothing (a change of style after it closed
        // still reaches its subscriber until the dialog has gone).
        if self.closed.get() {
            return;
        }
        let weak = Rc::downgrade(self);
        let done = Rc::downgrade(self);
        self.turns.go(
            now,
            Rc::new(move |ask| {
                if let Some(t) = weak.upgrade() {
                    t.answer(ask);
                }
            }),
            // What the theme noted in the passes after the first: shown.
            Rc::new(move || {
                if let Some(t) = done.upgrade() {
                    t.sync_report();
                }
            }),
        );
    }

    /// One call into the theme, and its answer shown.
    fn answer(&self, ask: Ask) {
        // Asked of a theme that has been replaced since: its rows are gone.
        // Or of one that gives way to a theme compiling, which runs nothing
        // more (`Hub::switching`): each row and tile keeps what it shows,
        // till the rows are built again as the other switches in.
        if self.tiles_epoch.get() != self.ctx.hub.epoch() || self.ctx.hub.switching() {
            return;
        }
        match ask {
            Ask::Visible(n) => {
                let row = self.rows.borrow().get(n).cloned();
                if let Some((row, option)) = row {
                    row.set_visible(self.ctx.hub.option_visible(&option));
                }
            }
            Ask::Tile(n) => {
                let tile = self.tiles.borrow().get(n).cloned();
                if let Some((tile, option, choice)) = tile {
                    tile.set_list(self.ctx.hub.preview(&option, &choice));
                }
            }
        }
    }

    /// Settings has closed: nothing more is asked.
    fn stop(&self) {
        self.closed.set(true);
        self.turns.stop();
    }

    /// The chosen theme's options, rendered from its option list: one
    /// group per `group`, in the order given.
    fn rebuild_options(self: &Rc<Self>) {
        // Closed, nothing is built again (an action's, or a switch-in, after
        // it closed: Gemini's ninth review, it built its rows again under a
        // Settings opened since).
        if self.closed.get() {
            return;
        }
        // The field being typed in, before its row goes.
        let theme = self.ctx.hub.shown();
        let fields = self.fields.take();
        let same = self.fields_of.replace(theme.clone()) == theme;
        let typing = fields
            .iter()
            .filter(|_| same)
            .find_map(|(def, field)| Some((def.clone(), field.typing()?)));
        self.building.set(true);
        // Out of that field first. The window keeps it alive until the next
        // one has the focus; gone only then, the dialog, which goes by its
        // own note of the focus, took the focus from the next one.
        if typing.is_some()
            && let Some(root) = self.options_box.root()
        {
            root.set_focus(gtk::Widget::NONE);
        }
        while let Some(child) = self.options_box.first_child() {
            self.options_box.remove(&child);
        }
        self.rows.borrow_mut().clear();
        // The tiles of these rows hold nothing yet: what they may hold
        // together is counted for each theme's rows (a choice, a reload, an
        // action's), while Settings is open (Gemini's eighth review: counted
        // until Settings closed, a theme's tiles after another's that had
        // filled it were none drawn, and the base look said so).
        self.tiles.borrow_mut().clear();
        // What was asked of the rows that were is forgotten.
        self.turns.stop();
        self.asked_ctx.replace(None);
        self.tiles_epoch.set(self.ctx.hub.epoch());
        let defs = self.ctx.hub.option_defs();
        let values = self.ctx.hub.option_values();
        self.options.set_visible(!defs.is_empty());
        let mut groups: Vec<(Option<String>, adw::PreferencesGroup)> = Vec::new();
        for def in defs {
            let at = groups.iter().position(|(name, _)| *name == def.group);
            let group = match at {
                Some(at) => groups[at].1.clone(),
                None => {
                    let title = def.group.clone().unwrap_or_else(|| "Theme options".into());
                    // A group's title is markup; the theme's is text.
                    let title = gtk::glib::markup_escape_text(&title);
                    let group = adw::PreferencesGroup::builder().title(title).build();
                    self.options_box.append(&group);
                    groups.push((def.group.clone(), group.clone()));
                    group
                }
            };
            let def = Rc::new(def);
            let row = self.option_row(&def, values.get(&def.id));
            group.add(&row);
            self.rows.borrow_mut().push((row, def));
        }
        self.building.set(false);
        // Whether each row is shown, then each tile's picture: the first
        // pass now, so a theme whose hooks are quick shows them all at
        // once; until its picture comes, a tile shows its place.
        self.want_ctx();
        self.ask();
        self.sync_report();
        if let Some((was, typed)) = typing {
            let fields = self.fields.borrow().clone();
            if let Some((def, field)) = fields.iter().find(|(def, _)| def.id == was.id) {
                // What is typed counts only for the slider it was typed for:
                // `43` for one in percent is another number in the next one.
                field.take_over(same_slider(&def.kind, &was.kind).then_some(typed));
            }
            // Its row is gone, or not shown: the first place there is.
            if self.options_box.root().is_some_and(|r| r.focus().is_none()) {
                let forward = gtk::DirectionType::TabForward;
                let _ = self.options.child_focus(forward) || self.group.child_focus(forward);
            }
        }
    }

    /// The row for one option, by its type.
    fn option_row(
        self: &Rc<Self>,
        def: &Rc<OptionDef>,
        value: Option<&OptionValue>,
    ) -> gtk::Widget {
        let title = gtk::glib::markup_escape_text(&def.label);
        let subtitle = gtk::glib::markup_escape_text(def.description.as_deref().unwrap_or(""));
        let weak = Rc::downgrade(self);
        let id = def.id.clone();
        // The load of the theme these rows are built for: a control of them
        // used once it has been loaded again writes nothing
        // ([`ThemeSettings::changed`]).
        let built = self.ctx.hub.epoch();
        // Whether a control's change is the user's to apply: not while the
        // rows are being built, and not while Settings is covered
        // (R15-M-02: the caller then puts the control back).
        let row: gtk::Widget = match &def.kind {
            OptionKind::Note => {
                let label = gtk::Label::builder()
                    .label(&def.label)
                    .wrap(true)
                    .wrap_mode(gtk::pango::WrapMode::WordChar)
                    .xalign(0.0)
                    .margin_top(8)
                    .css_classes(["caption", "dim-label"])
                    .build();
                // (Not a row: no `wc-option-row`.)
                return self.with_actions(label.upcast(), def, built);
            }
            OptionKind::Toggle => {
                let on = matches!(value, Some(OptionValue::Bool(true)));
                let row = adw::SwitchRow::builder()
                    .title(title)
                    .subtitle(subtitle)
                    .active(on)
                    .css_classes(["wc-option-toggle"])
                    .build();
                row.connect_active_notify(move |r| {
                    let Some(t) = weak.upgrade() else { return };
                    if t.building.get() {
                        return;
                    }
                    let saved = matches!(
                        t.ctx.hub.option_value(&id).as_ref(),
                        Some(OptionValue::Bool(true))
                    );
                    if t.ctx.layers.covers(r) {
                        if r.is_active() != saved {
                            r.set_active(saved);
                        }
                        return;
                    }
                    if r.is_active() != saved {
                        t.changed(built, &id, OptionValue::Bool(r.is_active()), false);
                    }
                });
                row.upcast()
            }
            // With a preview a choice is a grid of tiles the theme draws,
            // each captioned and named by its label, one selected.
            OptionKind::Choice {
                choices,
                preview: Some(_),
            } => {
                let ids: Vec<String> = choices.iter().map(|c| c.id.clone()).collect();
                let flow = gtk::FlowBox::builder()
                    .selection_mode(gtk::SelectionMode::Single)
                    .max_children_per_line(5)
                    // Two in the least window, where three don't fit;
                    // three or more wherever they do.
                    .min_children_per_line(2)
                    .homogeneous(true)
                    .row_spacing(10)
                    .column_spacing(10)
                    .css_classes(["wc-palettes"])
                    .build();
                flow.update_property(&[gtk::accessible::Property::Label(&def.label)]);
                let (w, h) = PREVIEW_SIZE;
                for choice in choices {
                    // Drawn in the passes that follow (`want_ctx`).
                    let tile = Tile::new(w, h);
                    tile.set_halign(gtk::Align::Center);
                    self.tiles
                        .borrow_mut()
                        .push((tile.clone(), Rc::clone(def), choice.clone()));
                    let label = gtk::Label::new(Some(&choice.label));
                    label.add_css_class("caption");
                    // A theme's word of 80 letters is wider than Settings:
                    // broken across lines.
                    label.set_wrap(true);
                    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
                    label.set_max_width_chars(12);
                    label.set_justify(gtk::Justification::Center);
                    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
                    b.append(&tile);
                    b.append(&label);
                    // (GMNB_FOCUS=wc-tile: Settings scrolled to the tiles.)
                    let child = gtk::FlowBoxChild::builder()
                        .child(&b)
                        .css_classes(["wc-tile"])
                        .build();
                    child.update_property(&[gtk::accessible::Property::Label(&choice.label)]);
                    flow.append(&child);
                    if matches!(value, Some(OptionValue::Text(v)) if *v == choice.id) {
                        flow.select_child(&child);
                    }
                }
                let (own, own_id) = own_handler();
                own.set(flow.connect_selected_children_changed(move |f| {
                    let Some(t) = weak.upgrade() else { return };
                    if t.building.get() {
                        return;
                    }
                    // GTK carries out an assistive technology's Selection
                    // request whether or not the grid is covered
                    // (crate::inert), and a single-selection grid can be
                    // left with none. Covered, or left empty, it shows the
                    // saved choice again and nothing is applied (R15-M-02).
                    let saved = match t.ctx.hub.option_value(&id).as_ref() {
                        Some(OptionValue::Text(v)) => ids.iter().position(|c| c == v),
                        _ => None,
                    };
                    let chosen = f
                        .selected_children()
                        .first()
                        .map(|c| c.index() as usize)
                        .filter(|at| *at < ids.len());
                    let allowed = chosen.filter(|at| Some(*at) == saved || !t.ctx.layers.covers(f));
                    let Some(at) = allowed else {
                        if let Some(child) = saved.and_then(|i| f.child_at_index(i as i32)) {
                            unheard(f, &own_id, || f.select_child(&child));
                        }
                        return;
                    };
                    if saved != Some(at) {
                        t.changed(built, &id, OptionValue::Text(ids[at].clone()), false);
                    }
                }))
                .unwrap();
                // (The tiles follow `ctx`: `ThemeSettings::new`.)
                let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
                if let Some(description) = def.description.as_deref().filter(|d| !d.is_empty()) {
                    column.append(
                        &gtk::Label::builder()
                            .label(description)
                            .wrap(true)
                            .wrap_mode(gtk::pango::WrapMode::WordChar)
                            .xalign(0.0)
                            .css_classes(["caption", "dim-label"])
                            .build(),
                    );
                }
                column.append(&flow);
                column.upcast()
            }
            OptionKind::Choice { choices, .. } => {
                let labels: Vec<&str> = choices.iter().map(|c| c.label.as_str()).collect();
                let ids: Vec<String> = choices.iter().map(|c| c.id.clone()).collect();
                let selected = match value {
                    Some(OptionValue::Text(v)) => ids.iter().position(|c| c == v).unwrap_or(0),
                    _ => 0,
                };
                // (Its texts are markup, as the other rows' are: a ComboRow
                // alone starts with that off, and showed `don&apos;t`.)
                let row = adw::ComboRow::builder()
                    .use_markup(true)
                    .title(title)
                    .subtitle(subtitle)
                    .model(&gtk::StringList::new(&labels))
                    .selected(selected as u32)
                    .build();
                row.connect_selected_notify(move |r| {
                    let Some(t) = weak.upgrade() else { return };
                    if t.building.get() {
                        return;
                    }
                    let saved = match t.ctx.hub.option_value(&id).as_ref() {
                        Some(OptionValue::Text(v)) => ids.iter().position(|c| c == v),
                        _ => None,
                    };
                    let chosen = r.selected() as usize;
                    if t.ctx.layers.covers(r) {
                        if let Some(saved) = saved.filter(|s| *s != chosen) {
                            r.set_selected(saved as u32);
                        }
                        return;
                    }
                    if let Some(choice) = ids.get(chosen).filter(|_| saved != Some(chosen)) {
                        t.changed(built, &id, OptionValue::Text(choice.clone()), false);
                    }
                });
                row.upcast()
            }
            OptionKind::Color => {
                let colour = match value {
                    Some(OptionValue::Text(v)) => parse_hex(v),
                    _ => None,
                }
                .unwrap_or([0.0; 3]);
                let dialog = gtk::ColorDialog::builder()
                    .with_alpha(false)
                    .title("Pick a colour")
                    .build();
                let button = gtk::ColorDialogButton::new(Some(dialog));
                button.set_rgba(&rgba(colour, 1.0));
                button.set_valign(gtk::Align::Center);
                // GTK names neither the colour button nor the button inside
                // it (that takes focus): only the colour it shows is read.
                let label = [gtk::accessible::Property::Label(&def.label)];
                button.update_property(&label);
                let mut child = button.first_child();
                while let Some(c) = child {
                    if c.is::<gtk::Button>() {
                        c.update_property(&label);
                    }
                    child = c.next_sibling();
                }
                // No cover check here, unlike the other controls: a picked
                // colour comes from the chooser, which covers Settings
                // until it has closed. Covered, the button itself refuses.
                button.connect_rgba_notify(move |b| {
                    let Some(t) = weak.upgrade() else { return };
                    // Nor once it is out of the window (its rows made again
                    // for the next theme): GTK closes its chooser then, and a
                    // colour it was given after would go to that theme (the
                    // Gemini review, item 1).
                    if t.building.get() || b.root().is_none() {
                        return;
                    }
                    let c = b.rgba();
                    let hex = to_hex([c.red(), c.green(), c.blue()]);
                    // A colour being dragged in the chooser: a step of many.
                    t.changed(built, &id, OptionValue::Text(hex), true);
                });
                let row = adw::ActionRow::builder()
                    .title(title)
                    .subtitle(subtitle)
                    .build();
                row.add_suffix(&button);
                row.upcast()
            }
            OptionKind::Slider {
                min,
                max,
                step,
                fine,
                percent,
            } => {
                let (min, max, percent) = (*min, *max, *percent);
                let any = *step <= 0.0;
                // A hundredth of the range without one, or the whole range
                // where a hundredth of it is 0 (a range of a few of the
                // smallest numbers there are): GTK refuses a step of 0, and
                // GMNB stopped (Astra's fifth review, item 1; as in 0.3).
                let step = match (*step, (max - min) / 100.0) {
                    (step, _) if step > 0.0 => step,
                    (_, hundredth) if hundredth > 0.0 => hundredth,
                    _ => max - min,
                };
                let now = match value {
                    Some(OptionValue::Number(n)) => *n,
                    _ => min,
                };
                // The decimals a typed number may have count as well.
                let smallest = if *fine > 0.0 { *fine } else { step };
                let digits = slider_digits(min, max, step, percent)
                    .max(slider_digits(min, max, smallest, percent));
                let separator = self.ctx.language_separator;
                let show = move |v: f64| slider_text(v, digits, percent, separator);
                let scale = crate::widgets::slider(min, max, step);
                // (GMNB_STEPS' `slide:` finds it by this.)
                scale.add_css_class("wc-option-slider");
                scale.set_value(now);
                scale.set_valign(gtk::Align::Center);
                scale.set_width_request(160);
                scale.update_property(&[
                    gtk::accessible::Property::Label(&def.label),
                    gtk::accessible::Property::ValueText(&show(now)),
                ]);
                // The new value `v`: shown, read out, and, if it is not the
                // one saved already, saved and told the theme.
                let shows: Rc<std::cell::OnceCell<std::rc::Weak<NumberField>>> = Rc::default();
                let apply = {
                    let (weak, id, shows) = (weak.clone(), id.clone(), shows.clone());
                    move |s: &gtk::Scale, v: f64, changes: bool| {
                        let Some(t) = weak.upgrade() else { return };
                        let text = show(v);
                        if let Some(field) = shows.get().and_then(|f| f.upgrade()) {
                            field.show(&text);
                        }
                        s.update_property(&[gtk::accessible::Property::ValueText(&text)]);
                        if changes {
                            t.changed(built, &id, OptionValue::Number(v), true);
                        }
                    }
                };
                let saved = {
                    let (weak, id) = (weak.clone(), id.clone());
                    move || match weak.upgrade()?.ctx.hub.option_value(&id) {
                        Some(OptionValue::Number(n)) => Some(n),
                        _ => Some(min),
                    }
                };
                let (own, own_id) = own_handler();
                {
                    let (def, apply, saved) = (Rc::clone(def), apply.clone(), saved.clone());
                    own.set(scale.connect_value_changed(move |s| {
                        let Some(t) = weak.upgrade() else { return };
                        if t.building.get() {
                            return;
                        }
                        let Some(saved) = saved() else { return };
                        if t.ctx.layers.covers(s) {
                            if s.value() != saved {
                                s.set_value(saved);
                            }
                            return;
                        }
                        // Moved, it goes by its steps; what the theme would
                        // be told is worked out once.
                        let (v, changes) = slider_moved(&def, s.value(), saved);
                        apply(s, v, changes);
                    }))
                    .unwrap();
                }
                // Room for either end, and for a few digits to be typed.
                let ends = [min, max].map(show);
                let building = Rc::downgrade(self);
                let (field, entry, place) = NumberField::new(
                    &scale,
                    Beside {
                        name: &def.label,
                        shown: &show(now),
                        widest: &[&ends[0], &ends[1], "0000"],
                        layers: self.ctx.layers.clone(),
                    },
                    Box::new(move |text| {
                        let read = |text: &str| {
                            appcore::variable::parse_beside_slider(text, percent, separator)
                        };
                        let v = read(text)?;
                        // Without a step it is the number as it is shown,
                        // so that the field says what the theme is told.
                        if any && v.is_finite() {
                            read(&show(v))
                        } else {
                            Some(v)
                        }
                    }),
                    {
                        let def = Rc::clone(def);
                        Box::new(move |s, v| {
                            // Its rows are being built again: this one goes.
                            if building.upgrade().is_none_or(|t| t.building.get()) {
                                return;
                            }
                            // An arrow can add a step after the field was read.
                            let v = if any {
                                appcore::variable::parse_beside_slider(&show(v), percent, separator)
                                    .unwrap_or(v)
                            } else {
                                v
                            };
                            let (Some(saved), Some(OptionValue::Number(v))) =
                                (saved(), def.accept(&OptionValue::Number(v)))
                            else {
                                return;
                            };
                            // The slider's own handler would bring it onto a
                            // step.
                            unheard(s, &own_id, || s.set_value(v));
                            apply(s, v, v != saved);
                        })
                    },
                );
                entry.add_css_class("wc-option-field");
                let _ = shows.set(Rc::downgrade(&field));
                self.fields.borrow_mut().push((def.clone(), field));
                let dialog = self.dialog.upgrade();
                slider_row(dialog.as_ref(), &title, &subtitle, &scale, &place).upcast()
            }
        };
        let row = self.with_actions(row, def, built);
        // (`GMNB_STEPS`' `options` lists the rows by it.)
        row.add_css_class("wc-option-row");
        row
    }

    /// One option's `widget` with a button for each of its `actions`
    /// ([`ThemeSettings::action_button`]): small ones at the end of a row,
    /// among its own controls; under what isn't a row (a choice's grid of
    /// tiles, a note), a line of them of its own, at the end. (Only a row
    /// had them: a choice given a `preview` lost its actions.)
    fn with_actions(
        self: &Rc<Self>,
        widget: gtk::Widget,
        def: &OptionDef,
        built: u64,
    ) -> gtk::Widget {
        if def.actions.is_empty() {
            return widget;
        }
        if let Some(row) = widget.downcast_ref::<adw::ActionRow>() {
            for action in &def.actions {
                row.add_suffix(&self.action_button(action, built, true));
            }
            return widget;
        }
        // Wrapped to a second line rather than wider than Settings, each
        // line at the end, as under the grid's last tile.
        let line = adw::WrapBox::builder()
            .child_spacing(8)
            .line_spacing(8)
            .align(1.0)
            .halign(gtk::Align::End)
            .build();
        for action in &def.actions {
            line.append(&self.action_button(action, built, false));
        }
        // (Shown or hidden with it, as its `visible` says.)
        let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
        column.append(&widget);
        column.append(&line);
        column.upcast()
    }

    /// The button of one of an option's `actions`: it runs a function of
    /// the theme's that returns the options to change. `flat` in a row, as
    /// a row's own controls are; out of one, as Settings' other buttons.
    fn action_button(
        self: &Rc<Self>,
        action: &gmnb_theme::theme::Action,
        built: u64,
        flat: bool,
    ) -> gtk::Button {
        let button = if flat {
            gtk::Button::builder()
                .label(&action.label)
                .valign(gtk::Align::Center)
                .css_classes(["flat", "wc-option-action"])
                .build()
        } else {
            let button = gtk::Button::with_label(&action.label);
            // Added to the classes GTK gives a labelled button, not in
            // their place (`text-button` gives it its padding).
            button.add_css_class("wc-option-action");
            button
        };
        // The button's own label, cut short rather than wider than
        // Settings (the tooltip and the name keep the whole).
        if let Some(text) = button.child().and_downcast::<gtk::Label>() {
            text.set_ellipsize(gtk::pango::EllipsizeMode::End);
            text.set_max_width_chars(14);
        }
        button.update_property(&[gtk::accessible::Property::Label(&action.label)]);
        if let Some(tip) = &action.tooltip {
            button.set_tooltip_text(Some(tip));
        }
        let (weak, action) = (Rc::downgrade(self), action.clone());
        button.connect_clicked(move |b| {
            let Some(t) = weak.upgrade() else { return };
            if t.ctx.layers.covers(b) {
                return;
            }
            // While the theme chosen compiles, the theme showing runs
            // nothing (`Hub::switching`), its action neither: the rows
            // stay as they are, each tile and whether each row is
            // shown with them, till the theme chosen switches in and
            // its rows are built (`subscribe_switch`). (Built again
            // now, the tiles stood blank and the rows `visible` hid
            // came back, till then.)
            if t.ctx.hub.switching() {
                return;
            }
            // Of a theme loaded again since the rows were built: not
            // handed to the theme now, whose functions it isn't one
            // of (a theme's hooks run only in it). The rows are
            // built again, of the theme now.
            if built != t.ctx.hub.epoch() {
                t.rebuild_soon();
                return;
            }
            // (The showing theme's: the action is one of its.)
            let theme = t.ctx.hub.shown();
            // A batch: the tiles are drawn once, as the options
            // are built again below, not for each option set.
            t.building.set(true);
            // One style pass for all that it changes (R3-E-3: an action
            // that changed 24 options ran the theme's 50 ms `style` 24 times).
            let changes: Vec<_> = t.ctx.hub.run_action(&action).into_iter().collect();
            t.ctx.store.data.borrow_mut().set_options(&theme, &changes);
            t.ctx.hub.set_options(changes, false);
            t.sync_report();
            t.building.set(false);
            t.ctx.store.persist();
            // The rows show the new values.
            t.rebuild_soon();
        });
        button
    }
}

/// What a theme's row in Settings' list says under its name: its
/// description, or why it doesn't load.
fn row_subtitle(description: &str, error: Option<&str>) -> String {
    match error {
        // (Shown as a note is: the row's label wraps too.)
        Some(e) => format!("Doesn't load: {e}"),
        None => description.to_string(),
    }
}

/// Sound: the theme's sounds on or off, and how loud (docs/theming-media.md,
/// "When sounds play, and when they don't"). What the switch says under it follows the theme, the
/// desktop's own setting and the sound system.
fn sound_group(ctx: &Rc<Ctx>, dialog: &adw::PreferencesDialog) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title("Sound").build();
    let on = ctx.store.data.borrow().sound;
    let switch = adw::SwitchRow::builder()
        .title("Theme sounds")
        .active(on)
        .build();
    ctx.hub.subscribe_sound(&switch, |row, text| {
        row.set_subtitle(&gtk::glib::markup_escape_text(text))
    });
    // (tests/settings.rs finds the switch and the slider by these.)
    switch.add_css_class("wc-sound-switch");
    group.add(&switch);

    let percent = |v: f64| format!("{}%", (v * 100.0).round());
    let saved = f64::from(crate::settings::sound_volume(
        ctx.store.data.borrow().sound_volume,
    ));
    let scale = crate::widgets::slider(0.0, 1.0, 0.05);
    scale.set_value(saved);
    scale.set_valign(gtk::Align::Center);
    scale.set_width_request(160);
    scale.add_css_class("wc-sound-volume-slider");
    scale.update_property(&[
        gtk::accessible::Property::Label("Volume"),
        gtk::accessible::Property::ValueText(&percent(saved)),
    ]);
    let (field, entry, place) = percent_field(ctx, &scale, "Volume", &percent(saved));
    entry.add_css_class("wc-sound-volume-field");
    {
        // Typed, it plays the key sound once, as letting go of the slider.
        let ctx = ctx.clone();
        field.connect_changed(move || ctx.hub.preview_sound());
    }
    let volume = slider_row(
        Some(dialog),
        "Volume",
        "Let go, it plays the theme's key sound",
        &scale,
        &place,
    );
    volume.set_sensitive(on);
    // (GMNB_FOCUS=wc-sound-volume: Settings scrolled to these rows.)
    volume.add_css_class("wc-sound-volume");
    group.add(&volume);
    {
        let (ctx, volume) = (ctx.clone(), volume.clone());
        switch.connect_active_notify(move |r| {
            let saved = ctx.store.data.borrow().sound;
            if ctx.layers.covers(r) {
                // Covered, Settings changes nothing (R15-M-02).
                if r.is_active() != saved {
                    r.set_active(saved);
                }
                return;
            }
            let on = r.is_active();
            volume.set_sensitive(on);
            if on != saved {
                ctx.hub.set_sound(on);
                ctx.store.data.borrow_mut().sound = on;
                ctx.store.persist();
            }
        });
    }
    {
        let ctx = ctx.clone();
        let pending = Rc::default();
        scale.connect_value_changed(move |s| {
            if ctx.layers.covers(s) {
                // Covered, Settings changes nothing (R15-M-02).
                let saved = ctx.store.data.borrow().sound_volume;
                let saved = f64::from(crate::settings::sound_volume(saved));
                if s.value() != saved {
                    s.set_value(saved);
                }
                return;
            }
            let v = s.value();
            field.show(&percent(v));
            s.update_property(&[gtk::accessible::Property::ValueText(&percent(v))]);
            ctx.hub.set_sound_volume(v as f32);
            ctx.store.data.borrow_mut().sound_volume = v;
            persist_at_rest(&ctx, &pending);
        });
    }
    {
        // Let go (the pointer, or a key that moves it): the theme's key
        // sound, at the volume now. The range takes the pointer's presses
        // for itself, so its events are watched before it has them.
        let ctx = ctx.clone();
        let watch = gtk::EventControllerLegacy::new();
        watch.set_propagation_phase(gtk::PropagationPhase::Capture);
        watch.connect_event(move |c, event| {
            use gtk::gdk::{EventType, Key};
            let let_go = match event.event_type() {
                EventType::ButtonRelease | EventType::TouchEnd => true,
                EventType::KeyRelease => {
                    event.downcast_ref::<gtk::gdk::KeyEvent>().is_some_and(|k| {
                        matches!(
                            k.keyval(),
                            Key::Left
                                | Key::Right
                                | Key::Up
                                | Key::Down
                                | Key::KP_Left
                                | Key::KP_Right
                                | Key::KP_Up
                                | Key::KP_Down
                                | Key::Page_Up
                                | Key::Page_Down
                                | Key::Home
                                | Key::End
                                | Key::minus
                                | Key::plus
                                | Key::KP_Subtract
                                | Key::KP_Add
                        )
                    })
                }
                _ => false,
            };
            if let_go
                && let Some(w) = c.widget()
                && w.is_sensitive()
                && !ctx.layers.covers(&w)
            {
                ctx.hub.preview_sound();
            }
            gtk::glib::Propagation::Proceed
        });
        scale.add_controller(watch);
    }
    group
}

/// The number field beside a slider of GMNB's own that shows a percentage:
/// whole ones are typed.
fn percent_field(
    ctx: &Rc<Ctx>,
    scale: &gtk::Scale,
    name: &str,
    shown: &str,
) -> (Rc<NumberField>, gtk::Entry, gtk::Widget) {
    let separator = ctx.language_separator;
    let beside = Beside {
        name,
        shown,
        widest: &["100%"],
        layers: ctx.layers.clone(),
    };
    NumberField::new(
        scale,
        beside,
        Box::new(move |text| {
            let v = appcore::variable::parse_beside_slider(text, true, separator)?;
            Some((v * 100.0).round() / 100.0)
        }),
        // The field's arrows add their step after reading (65% + 5%).
        Box::new(|scale, v| scale.set_value((v * 100.0).round() / 100.0)),
    )
}

/// Saves `ctx`'s settings once a slider has rested for a moment, not on
/// every step of a drag; and folds what the drag changed of the style
/// back into the main provider (`Hub::settle`).
fn persist_at_rest(ctx: &Rc<Ctx>, pending: &Rc<RefCell<Option<gtk::glib::SourceId>>>) {
    if let Some(id) = pending.borrow_mut().take() {
        id.remove();
    }
    let (ctx, pending2) = (ctx.clone(), pending.clone());
    let id = gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
        pending2.borrow_mut().take();
        ctx.hub.settle();
        ctx.store.persist();
    });
    *pending.borrow_mut() = Some(id);
}

/// Graphing: "Number precision", a slider from 5 to 20 significant digits
/// and then Off, with the calculators that round so labelled. Moving it
/// re-plots and re-analyses at once (the graphing page follows
/// `Ctx::precision`).
fn graphing_group(ctx: &Rc<Ctx>) -> adw::PreferencesGroup {
    use appcore::graph::{NUMBER_PRECISION_HELP, NumberPrecision as P};
    let group = adw::PreferencesGroup::builder().title("Graphing").build();
    let now = ctx.precision.get();
    let title = adw::ActionRow::builder()
        .title("Number precision")
        .subtitle(NUMBER_PRECISION_HELP)
        .activatable(false)
        .build();
    let (first, last) = (*P::POSITIONS.start(), *P::POSITIONS.end());
    let scale = crate::widgets::slider(f64::from(first), f64::from(last), 1.0);
    scale.set_round_digits(0);
    scale.set_value(f64::from(now.position()));
    // Page Up and Page Down move by five, as DGMNB's slider. (GTK's own
    // page, ten steps, stops at a mark on the way on a scale that has
    // marks: from 10, Page Up went to 12 and Page Down to 5.)
    scale.connect_move_slider(|s, scroll| {
        use gtk::ScrollType as S;
        let by = match scroll {
            S::PageUp | S::PageRight | S::PageForward => 5.0,
            S::PageDown | S::PageLeft | S::PageBackward => -5.0,
            _ => return,
        };
        s.stop_signal_emission_by_name("move-slider");
        s.set_value(s.value() + by);
    });
    // Labels alternate above and below: 14 and 15, 20 and Off, are
    // neighbours.
    let mut marks: Vec<(u8, &str, gtk::PositionType)> = P::NOTCHES
        .iter()
        .zip([
            gtk::PositionType::Bottom,
            gtk::PositionType::Top,
            gtk::PositionType::Bottom,
            gtk::PositionType::Top,
        ])
        .map(|(&(digits, short, _), side)| (digits, short, side))
        .collect();
    marks.push((first, "5", gtk::PositionType::Bottom));
    marks.push((P::MAX, "20", gtk::PositionType::Top));
    marks.push((last, "Off", gtk::PositionType::Bottom));
    for (position, label, side) in marks {
        let label = gtk::glib::markup_escape_text(label);
        scale.add_mark(f64::from(position), side, Some(&label));
    }
    let separator = ctx.language_separator;
    let (field, entry, place) = NumberField::new(
        &scale,
        Beside {
            name: "Number precision",
            shown: &now.shown(),
            widest: &["20", "Off"],
            layers: ctx.layers.clone(),
        },
        Box::new(move |text| Some(f64::from(P::typed(text, separator)?.position()))),
        Box::new(|scale, position| scale.set_value(position)),
    );
    // (The words under the slider: "14 digits (TI-84 Plus CE)".)
    entry.update_property(&[gtk::accessible::Property::Description(&now.describe())]);
    entry.add_css_class("wc-precision-field");
    title.add_suffix(&place);
    let shown = gtk::Label::new(Some(&now.describe()));
    shown.add_css_class("caption");
    shown.add_css_class("numeric");
    crate::window::wrap_large(&shown);
    scale.update_property(&[
        gtk::accessible::Property::Label("Number precision"),
        gtk::accessible::Property::ValueText(&now.describe()),
        gtk::accessible::Property::Description(NUMBER_PRECISION_HELP),
    ]);
    {
        let (ctx, shown) = (ctx.clone(), shown.clone());
        let pending = Rc::default();
        scale.connect_value_changed(move |s| {
            if ctx.layers.covers(s) {
                // Covered, Settings changes nothing (R15-M-02).
                let saved = f64::from(ctx.precision.get().position());
                if s.value() != saved {
                    s.set_value(saved);
                }
                return;
            }
            let p = P::at_position(s.value());
            // GTK rounds only what the pointer and the keys set: a value
            // between positions (an AT client's 20.4) moves to the
            // setting's own, so the value read back is the setting's, as
            // in DGMNB (R14-L-02). That comes back here, on a position.
            let position = f64::from(p.position());
            if s.value() != position {
                s.set_value(position);
                return;
            }
            shown.set_text(&p.describe());
            field.show(&p.shown());
            entry.update_property(&[gtk::accessible::Property::Description(&p.describe())]);
            s.update_property(&[gtk::accessible::Property::ValueText(&p.describe())]);
            ctx.precision.set(p);
            ctx.store.data.borrow_mut().literal_digits = p;
            persist_at_rest(&ctx, &pending);
        });
    }
    let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
    column.set_margin_top(6);
    column.set_margin_bottom(10);
    // Leave room for the marks under the slider in the narrowest sheet.
    ctx.hub.subscribe_style(&column, |column, style| {
        let margin = if style.text_scale > 1.0 { 4 } else { 12 };
        column.set_margin_start(margin);
        column.set_margin_end(margin);
    });
    column.append(&scale);
    column.append(&shown);
    let slider = gtk::ListBoxRow::builder()
        .child(&column)
        .activatable(false)
        .selectable(false)
        .build();
    slider.update_property(&[gtk::accessible::Property::Label("Number precision slider")]);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.append(&title);
    list.append(&slider);
    group.add(&list);
    group
}

/// About. `credits`: what the installed themes credit (a title and a
/// text each), shown under Legal.
pub fn about(parent: &adw::ApplicationWindow, credits: &[(String, String)]) {
    let about = adw::AboutDialog::builder()
        .application_name(crate::APP_NAME)
        // (Run without being installed, GMNB has no icon: none is shown then,
        // not GTK's sign for a missing one.)
        .application_icon(if crate::icon_installed() {
            crate::APP_ID
        } else {
            ""
        })
        .developer_name("GMNB contributors")
        .version(env!("CARGO_PKG_VERSION"))
        .license_type(gtk::License::MitX11)
        .comments(
            "GlazeMyNumbers,Baby — a Rust port of the open-source Windows Calculator: the \
             original arbitrary-precision engine and every mode, with considerably more shimmer \
             than strictly necessary.\n\n\
             Not affiliated with or endorsed by Microsoft.",
        )
        .website("https://github.com/Go08er/GlazeMyNumbersBaby")
        .issue_url("https://github.com/Go08er/GlazeMyNumbersBaby/issues")
        .copyright(
            "© Microsoft Corporation (original Calculator)\n© 2026 GMNB contributors (Rust port)",
        )
        .build();
    about.add_credit_section(
        Some("Based on"),
        &["Windows Calculator by Microsoft https://github.com/microsoft/calculator"],
    );
    about.add_legal_section(
        "Windows Calculator",
        Some("Copyright (c) Microsoft Corporation. All rights reserved."),
        gtk::License::MitX11,
        None,
    );
    // Custom licence text is Pango markup: escape the plain-text notices.
    for (title, copyright, text) in TYPEFACES {
        about.add_legal_section(
            title,
            copyright,
            gtk::License::Custom,
            Some(&gtk::glib::markup_escape_text(text)),
        );
    }
    for (title, text) in credits {
        about.add_legal_section(
            title,
            None,
            gtk::License::Custom,
            Some(&gtk::glib::markup_escape_text(text)),
        );
    }
    about.add_legal_section(
        "CORE-MATH",
        Some("Correctly rounded maths functions, used by Graphing"),
        gtk::License::Custom,
        Some(&gtk::glib::markup_escape_text(CORE_MATH)),
    );
    about.add_legal_section("Rust crates", None, gtk::License::Custom, Some(CRATES));
    // The same, as a row: assistive technology can't follow a link in a
    // label (GTK offers it no action), but can activate a row.
    about.add_link("Third-party licences", THIRD_PARTY);
    about.add_legal_section(
        "Exchange rates",
        None,
        gtk::License::Custom,
        Some("Currency reference rates from central banks (European Central Bank and others), served by the Frankfurter API. Rates are informational and may lag the market."),
    );
    about.connect_activate_link(|about, uri| {
        let ours = uri == THIRD_PARTY;
        if ours {
            third_party_licences(about);
        }
        ours
    });
    // libadwaita's asks for 360 px, as Settings does ([`fit_least_window`]).
    about.set_width_request(LEAST_DIALOG);
    crate::window::own_keys(&about);
    about.present(Some(parent));
}

const INTER: &str = include_str!("../../dgmnb/assets/fonts/OFL-Inter.txt");
const NOTO: &str = include_str!("../../dgmnb/assets/fonts/OFL-Noto.txt");
/// The typefaces GMNB bundles itself (`crate::INTER`, and the subsets it
/// falls back to, `crate::FALLBACKS`): each one's title, copyright and
/// licence in About → Legal. (A theme's are its own credits.)
const TYPEFACES: [(&str, Option<&str>, &str); 2] = [
    (
        "Inter typeface",
        Some("Copyright (c) 2016 The Inter Project Authors"),
        INTER,
    ),
    (
        "Noto Sans typefaces (Math, Arabic, Armenian, Bengali and Khmer subsets)",
        None,
        NOTO,
    ),
];
const CORE_MATH: &str = concat!(
    include_str!("../../../crates/crmath/vendor/COPYRIGHT"),
    "\n",
    include_str!("../../../crates/crmath/vendor/LICENSE"),
);
/// The About dialog's link to [`third_party_licences`].
const THIRD_PARTY: &str = "gmnb:third-party-licences";
const CRATES: &str = "GMNB is built from many Rust crates, each under its own licence (MIT, \
     Apache 2.0, BSD and others). <a href=\"gmnb:third-party-licences\">Show their \
     licences</a>; they are also installed with GMNB, as THIRD-PARTY-LICENSES.txt.";

/// THIRD-PARTY-LICENSES.txt (CORE-MATH, smithay-clipboard and every Rust
/// crate) in a text view, which lays out only what's on screen: as a
/// legal section's label, its 160 KB took over half a second per layout.
fn third_party_licences(parent: &impl IsA<gtk::Widget>) {
    let buffer = gtk::TextBuffer::new(None);
    buffer.set_text(include_str!("../../../THIRD-PARTY-LICENSES.txt"));
    let view = gtk::TextView::builder()
        .buffer(&buffer)
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(12)
        .right_margin(12)
        .build();
    let scroll = gtk::ScrolledWindow::builder()
        .child(&view)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    crate::window::show_scrollbar(&scroll);
    toolbar.set_content(Some(&scroll));
    let dialog = adw::Dialog::builder()
        .title("Third-party licences")
        .content_width(640)
        .content_height(600)
        .child(&toolbar)
        .build();
    crate::window::own_keys(&dialog);
    dialog.present(Some(parent));
}

/// The decimals a theme's slider shows its values with (`step`: the
/// scale's, a hundredth of the range where the theme gives none): those
/// its step and its ends are written with, so that each step reads apart
/// from the next and no more digits are shown than they need, and at
/// least down to the digit a step moves (for a step no decimals write, a
/// third). A percentage's are of the percentage.
fn slider_digits(min: f64, max: f64, step: f64, percent: bool) -> usize {
    let shift = if percent { 2 } else { 0 };
    let scale = if percent { 100.0 } else { 1.0 };
    // The digit a step moves: 10^-d at most a step.
    let moved = (0..=400)
        .find(|d| step * scale * 10f64.powi(*d) >= 1.0 - 1e-9)
        .unwrap_or(0) as usize;
    [step, min, max]
        .into_iter()
        .filter_map(written_decimals)
        .map(|d| d.saturating_sub(shift))
        .fold(moved, usize::max)
}

/// The decimals `x` is written with, the fewest that read back as it:
/// `None` past 15 significant digits, where no decimals write it (a third,
/// or a sum's rounding).
fn written_decimals(x: f64) -> Option<usize> {
    let text = format!("{}", x.abs());
    let Some((whole, fraction)) = text.split_once('.') else {
        return Some(0);
    };
    let significant = format!("{whole}{fraction}");
    (significant.trim_start_matches('0').len() <= 15).then_some(fraction.len())
}

/// What Settings asks the theme again for `now`, the `ctx` there is,
/// `asked` being the one its rows and tiles were last asked for (none
/// since they were built): nothing, for that same `ctx` (a change of
/// style that leaves it as it was); for another, each row that has a
/// `visible` (`visible`, row by row: whether it has one), then each of the
/// `tiles`.
fn asks_for_ctx(
    asked: Option<&gmnb_theme::Ctx>,
    now: &gmnb_theme::Ctx,
    visible: impl IntoIterator<Item = bool>,
    tiles: usize,
) -> Vec<Ask> {
    if asked == Some(now) {
        return Vec::new();
    }
    let rows = visible.into_iter().enumerate().filter(|(_, v)| *v);
    rows.map(|(n, _)| Ask::Visible(n))
        .chain((0..tiles).map(Ask::Tile))
        .collect()
}

/// Whether `a` and `b` are sliders of the same numbers: what is typed for
/// the one means the same for the other.
fn same_slider(a: &OptionKind, b: &OptionKind) -> bool {
    let of = |kind: &OptionKind| match *kind {
        OptionKind::Slider {
            min,
            max,
            step,
            fine,
            percent,
        } => Some(([min, max, step, fine], percent)),
        _ => None,
    };
    of(a) == of(b)
}

/// What a theme's slider moved to `raw` does, `saved` being the value the
/// theme has: the value it would be told of it (brought into range and
/// onto a step, [`OptionDef::stepped`]), which the row shows, and whether
/// that is a change, to save and tell the theme. A drag within one step
/// is no change: it was saved as it lay and told the theme again at every
/// move (an `option` event, on which Swirls stirs its background).
fn slider_moved(def: &OptionDef, raw: f64, saved: f64) -> (f64, bool) {
    let stepped = def.stepped(raw);
    (stepped, stepped != saved)
}

/// A slider's value as Settings shows it and a screen reader reads it,
/// with `digits` decimals ([`slider_digits`]), `separator` being the
/// language's point.
fn slider_text(v: f64, digits: usize, percent: bool, separator: char) -> String {
    let text = match (percent, digits) {
        (true, 0) => format!("{}%", (v * 100.0).round()),
        (true, _) => format!("{:.digits$}%", v * 100.0),
        (false, _) => format!("{v:.digits$}"),
    };
    text.replace('.', separator.encode_utf8(&mut [0; 4]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each step of a theme's slider reads apart from the next, with no
    /// more decimals than its step and its ends are written with. A slider
    /// of 0 to 0.004 by 0.001 read 0.00 at all five places; whole numbers,
    /// and Swirls' Flow (0 to 4 by a quarter), read as they did.
    #[test]
    fn a_sliders_steps_read_apart_with_the_digits_they_need() {
        let places = |min: f64, max: f64, step: f64, percent: bool| -> Vec<String> {
            let digits = slider_digits(min, max, step, percent);
            let steps = ((max - min) / step).round() as u32;
            (0..=steps)
                .map(|k| slider_text((min + f64::from(k) * step).min(max), digits, percent, '.'))
                .collect()
        };
        assert_eq!(
            places(0.0, 0.004, 0.001, false),
            ["0.000", "0.001", "0.002", "0.003", "0.004"]
        );
        // As at d51ce30: whole numbers, and two decimals for a quarter.
        assert_eq!(places(0.0, 4.0, 1.0, false), ["0", "1", "2", "3", "4"]);
        assert_eq!(
            places(-10.0, 30.0, 10.0, false),
            ["-10", "0", "10", "20", "30"]
        );
        let flow = places(0.0, 4.0, 0.25, false);
        assert_eq!(flow.len(), 17);
        for (k, text) in flow.iter().enumerate() {
            assert_eq!(*text, format!("{:.2}", k as f64 * 0.25));
        }
        // No more than the step needs; an end written finer, as written.
        assert_eq!(places(0.0, 1.0, 0.5, false), ["0.0", "0.5", "1.0"]);
        assert_eq!(places(0.05, 0.25, 0.1, false), ["0.05", "0.15", "0.25"]);
        assert_eq!(slider_digits(0.0, 1.0, 0.125, false), 3);
        // A step no decimals write: down to the digit it moves.
        assert_eq!(
            places(0.0, 1.0, 1.0 / 3.0, false),
            ["0.0", "0.3", "0.7", "1.0"]
        );
        // Percentages: whole ones as before, finer where the step is.
        assert_eq!(places(0.0, 0.03, 0.01, true), ["0%", "1%", "2%", "3%"]);
        assert_eq!(
            places(0.0, 1.0, 0.25, true),
            ["0%", "25%", "50%", "75%", "100%"]
        );
        assert_eq!(
            places(0.0, 0.02, 0.005, true),
            ["0.0%", "0.5%", "1.0%", "1.5%", "2.0%"]
        );
        for (min, max, step, percent) in [
            (0.0, 0.004, 0.001, false),
            (0.0, 1e-6, 1e-7, false),
            (0.1, 0.3, (0.3 - 0.1) / 100.0, false),
            (0.0, 1.0, 1.0 / 3.0, false),
            (1e6, 1e6 + 1.0, 0.01, false),
            (0.0, 0.002, 0.0001, true),
        ] {
            let all = places(min, max, step, percent);
            let mut apart = all.clone();
            apart.dedup();
            assert_eq!(apart, all, "{min} to {max} by {step}");
        }
    }

    /// The desktop turning dark with Settings open asks the theme again
    /// whether each row that has a `visible` is shown, before the tiles
    /// (only the tiles were asked: an option shown only in the dark stayed
    /// hidden till an option changed), and so does its turning light
    /// again; a change of style that leaves `ctx` as it was asks nothing.
    #[test]
    fn a_change_of_ctx_asks_each_visible_again_before_the_tiles() {
        use gmnb_theme::Ctx;
        let light = Ctx::default();
        let dark = Ctx {
            dark: true,
            ..Ctx::default()
        };
        // Rows 0 and 2 have a `visible`, row 1 hasn't; two tiles.
        let rows = [true, false, true];
        let all = vec![Ask::Visible(0), Ask::Visible(2), Ask::Tile(0), Ask::Tile(1)];
        assert_eq!(asks_for_ctx(Some(&light), &dark, rows, 2), all);
        assert_eq!(asks_for_ctx(Some(&dark), &light, rows, 2), all);
        let accent = Ctx {
            accent: Some([0.2, 0.4, 0.8]),
            ..dark.clone()
        };
        assert_eq!(asks_for_ctx(Some(&dark), &accent, rows, 2), all);
        // Once for each `ctx`.
        assert_eq!(asks_for_ctx(Some(&dark), &dark, rows, 2), []);
        // Rows just built: every one with a `visible`, with no tiles too.
        assert_eq!(
            asks_for_ctx(None, &light, rows, 0),
            [Ask::Visible(0), Ask::Visible(2)]
        );
        assert_eq!(asks_for_ctx(None, &light, [false], 0), []);
    }

    /// A slider dragged within one step changes nothing: the value the
    /// theme would be told is the one it has. Out of that step it is the
    /// step's value, as the theme is told it, that is saved and told.
    #[test]
    fn a_slider_moved_within_its_step_changes_nothing() {
        // Swirls' Flow: 0 to 4 by a quarter.
        let flow = OptionDef {
            id: "flow".into(),
            kind: OptionKind::Slider {
                min: 0.0,
                max: 4.0,
                step: 0.25,
                fine: 0.0,
                percent: false,
            },
            label: "Flow".into(),
            description: None,
            group: None,
            default: Some(OptionValue::Number(1.0)),
            visible: None,
            actions: Vec::new(),
        };
        for raw in [1.0, 1.03, 1.06, 1.12, 0.88] {
            assert_eq!(slider_moved(&flow, raw, 1.0), (1.0, false), "{raw}");
        }
        assert_eq!(slider_moved(&flow, 1.13, 1.0), (1.25, true));
        assert_eq!(slider_moved(&flow, 0.87, 1.0), (0.75, true));
        // Back within the step it came from: a change again, to it.
        assert_eq!(slider_moved(&flow, 1.03, 1.25), (1.0, true));
        // The ends.
        assert_eq!(slider_moved(&flow, 4.0, 3.75), (4.0, true));
        assert_eq!(slider_moved(&flow, 0.1, 0.0), (0.0, false));
    }

    /// A slider moves by its steps whatever its `fine` lets a typed number
    /// be: from 43 %, typed, it goes to a step.
    #[test]
    fn a_slider_moves_by_its_steps_from_a_typed_value() {
        let shade = OptionDef {
            id: "shade".into(),
            kind: OptionKind::Slider {
                min: 0.0,
                max: 1.0,
                step: 0.25,
                fine: 0.01,
                percent: true,
            },
            label: "Shade".into(),
            description: None,
            group: None,
            default: Some(OptionValue::Number(0.5)),
            visible: None,
            actions: Vec::new(),
        };
        assert_eq!(slider_moved(&shade, 0.44, 0.43), (0.5, true));
        assert_eq!(slider_moved(&shade, 0.3, 0.43), (0.25, true));
        assert_eq!(slider_moved(&shade, 0.44, 0.5), (0.5, false));
        let typed = OptionValue::Number(0.7);
        assert_eq!(shade.accept(&typed), Some(typed));
    }

    /// Legal sections' text is Pango markup, and text that doesn't parse
    /// shows as nothing (as a font licence's "PERMISSION & CONDITIONS"
    /// once did).
    #[test]
    fn legal_text_is_markup() {
        assert!(pango::parse_markup(INTER, '\0').is_err());
        for text in [INTER, CORE_MATH] {
            let escaped = gtk::glib::markup_escape_text(text);
            let (_, plain, _) = pango::parse_markup(&escaped, '\0').unwrap();
            assert_eq!(plain, text);
        }
        // GtkLabel takes the links out before Pango sees the rest.
        let link = format!("<a href=\"{THIRD_PARTY}\">");
        assert!(CRATES.contains(&link));
        let rest = CRATES.replace(&link, "").replace("</a>", "");
        let (_, plain, _) = pango::parse_markup(&rest, '\0').unwrap();
        assert!(plain.contains("Show their licences"));
        assert!(CORE_MATH.contains("Alexei Sibidanov") && CORE_MATH.contains("Permission is"));
    }

    /// Every credit a built-in theme carries (About → Legal shows it) is
    /// in every package: its file among GMNB's licences (Flatpak, Arch,
    /// Fedora, Nix), a stanza of debian/copyright for its folder, and the
    /// licence it names in each package's licence list (and the metainfo's).
    /// Swirls' (ly's ColorMix, under the WTFPL) was in none; later still
    /// missing from the Nix package and the metainfo. And it is in the list
    /// About shows while a theme compiles, in the same order.
    #[test]
    fn every_built_in_credit_is_in_every_package() {
        use gmnb_theme::theme::{BUILT_IN, Source, Theme};
        let flatpak =
            include_str!("../../../packaging/flatpak/io.github.Go08er.GlazeMyNumbersBaby.json");
        let arch = include_str!("../../../packaging/arch/PKGBUILD");
        let fedora = include_str!("../../../packaging/fedora/gmnb.spec");
        let debian = include_str!("../../../packaging/debian/copyright");
        let nix = include_str!("../../../nix/package.nix");
        let metainfo =
            include_str!("../../../packaging/io.github.Go08er.GlazeMyNumbersBaby.metainfo.xml");
        let metainfo_license = metainfo
            .split("<project_license>")
            .nth(1)
            .and_then(|s| s.split("</project_license>").next())
            .unwrap();
        // GMNB's own parts: Arch's package_gmnb, Fedora's main package.
        let arch_gmnb = arch.split("package_gmnb()").nth(1).unwrap();
        let arch_gmnb = arch_gmnb.split("package_dgmnb()").next().unwrap();
        let fedora_license = fedora.lines().find(|l| l.starts_with("License:")).unwrap();
        let fedora_files = fedora.split("%files\n").nth(1).unwrap();
        let fedora_files = fedora_files.split("%files -n").next().unwrap();
        // The licences a credit can name, by the words that name them.
        const LICENCES: [(&str, &str, &str); 2] = [
            ("SIL Open Font License", "OFL-1.1", "ofl"),
            ("WTFPL", "WTFPL", "wtfpl"),
        ];
        let mut missing = Vec::new();
        let mut carried = Vec::new();
        for b in &BUILT_IN {
            let theme = Theme::load(Source::built_in(b.id).unwrap()).unwrap();
            carried.extend(theme.credits());
            for (credit, (title, text)) in theme.def.credits.iter().zip(theme.credits()) {
                let path = format!("apps/gmnb/themes/{}/{}", b.id, credit.file);
                for (package, list) in [
                    ("Flatpak", flatpak),
                    ("Arch", arch_gmnb),
                    ("Fedora", fedora_files),
                    ("Nix", nix),
                ] {
                    if !list.contains(&path) {
                        missing.push(format!("{package} doesn't install {path} ({title})"));
                    }
                }
                let stanza = debian.split("\n\n").find(|stanza| {
                    stanza.lines().next().is_some_and(|first| {
                        first
                            .strip_prefix("Files: ")
                            .and_then(|glob| glob.strip_suffix('*'))
                            .is_some_and(|folder| !folder.is_empty() && path.starts_with(folder))
                    })
                });
                for (words, spdx, nix_name) in LICENCES.iter().filter(|(w, ..)| text.contains(w)) {
                    if !metainfo_license.split_whitespace().any(|w| w == *spdx) {
                        missing.push(format!("the metainfo's licence has no {spdx} ({title})"));
                    }
                    if !nix.contains(&format!("\n      {nix_name}\n")) {
                        missing.push(format!("Nix's meta.license has no {nix_name} ({title})"));
                    }
                    // (DEP-5: "License: MIT and WTFPL", and the text of
                    // each in a paragraph of its own.)
                    let names = |s: &str| {
                        s.lines()
                            .find_map(|l| l.strip_prefix("License: "))
                            .is_some_and(|l| l.split_whitespace().any(|w| w == *spdx))
                    };
                    if !stanza.is_some_and(names)
                        || !debian.contains(&format!("\nLicense: {spdx}\n "))
                    {
                        missing.push(format!("debian/copyright: {path} under {spdx} ({words})"));
                    }
                    if !fedora_license.contains(spdx) {
                        missing.push(format!("Fedora's License has no {spdx} ({title})"));
                    }
                    if !arch_gmnb.contains(&format!("'{spdx}'")) {
                        missing.push(format!("Arch's gmnb has no {spdx} ({title})"));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{}", missing.join("\n"));
        assert_eq!(crate::theme::built_in_credits(), carried);
    }

    /// About opened while a theme compiles has the built-in themes' credits,
    /// with no theme run, and says where the others' are; each shows as it
    /// is written, escaped as `about` escapes it.
    #[test]
    fn about_while_a_theme_compiles_has_the_built_in_credits() {
        let credits = crate::theme::credits_while_compiling();
        let built_in = [
            (
                "Outfit typeface",
                include_str!("../themes/aurora/fonts/OFL-Outfit.txt"),
            ),
            (
                "Ysabeau Office typeface",
                include_str!("../themes/dapple/fonts/OFL-YsabeauOffice.txt"),
            ),
            (
                "Zen Maru Gothic typeface",
                include_str!("../themes/glaze/fonts/OFL-ZenMaruGothic.txt"),
            ),
            (
                "Jersey 10 typeface",
                include_str!("../themes/sprinkles/fonts/OFL-Jersey10.txt"),
            ),
            (
                "The swirl (ColorMix, from ly)",
                include_str!("../themes/swirls/credits/ColorMix.txt"),
            ),
        ];
        assert_eq!(credits.len(), built_in.len() + 1);
        for ((title, text), credit) in built_in.iter().zip(&credits) {
            assert_eq!((credit.0.as_str(), credit.1.as_str()), (*title, *text));
        }
        let (_, line) = credits.last().unwrap();
        assert!(
            line.contains("Reopen About") && !line.contains('\n'),
            "{line}"
        );
        for (_, text) in &credits {
            let escaped = gtk::glib::markup_escape_text(text);
            let (_, plain, _) = pango::parse_markup(&escaped, '\0').unwrap();
            assert_eq!(plain, *text);
        }
    }

    /// Every credit and font file of a built-in theme folder in the source
    /// is in a stanza of debian/copyright of its own, not only the
    /// catch-all's: the source package ships them all (Gemini's eleventh
    /// review: Swirls' 0.3 copy, ly's ColorMix credit under the WTFPL, was
    /// in none, as Luau Aurora's fonts once were).
    #[test]
    fn every_theme_folders_credits_and_fonts_are_in_debian_copyright() {
        let debian = include_str!("../../../packaging/debian/copyright");
        // Each stanza's globs (its Files line and the lines that go on
        // with it), the catch-all's left out.
        let globs: Vec<&str> = debian
            .split("\n\n")
            .filter_map(|stanza| stanza.strip_prefix("Files: "))
            .flat_map(|files| {
                let mut lines = files.lines();
                let first = lines.next().into_iter();
                first.chain(lines.take_while(|l| l.starts_with(' ')).map(str::trim))
            })
            .filter(|glob| *glob != "*")
            .collect();
        let covered = |path: &str| {
            globs.iter().any(|glob| match glob.strip_suffix('*') {
                Some(folder) => path.starts_with(folder),
                None => path == *glob,
            })
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut missing = Vec::new();
        let mut seen = 0;
        for theme in std::fs::read_dir(root.join("apps/gmnb/themes")).unwrap() {
            let theme = theme.unwrap().path();
            for part in ["credits", "fonts"] {
                let Ok(files) = std::fs::read_dir(theme.join(part)) else {
                    continue;
                };
                for file in files {
                    let path = file.unwrap().path();
                    let path = path
                        .strip_prefix(&root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned();
                    seen += 1;
                    if !covered(&path) {
                        missing.push(path);
                    }
                }
            }
        }
        assert!(seen >= 5, "{seen} credit and font files?");
        assert!(missing.is_empty(), "not in debian/copyright: {missing:#?}");
    }

    /// THIRD-PARTY-LICENSES.txt names the crates at the versions Cargo.lock
    /// has: it is generated from the lock (`packaging/licences/generate.sh`),
    /// and a dependency update that doesn't regenerate it leaves it naming
    /// versions that no longer ship (0.3's did: rustls 0.23.45, ureq 3.4.2).
    #[test]
    fn third_party_licences_name_the_locked_versions() {
        let lock = include_str!("../../../Cargo.lock");
        let licences = include_str!("../../../THIRD-PARTY-LICENSES.txt");
        let mut locked = std::collections::HashSet::new();
        let mut name = "";
        let mut version = "";
        for line in lock.lines() {
            if let Some(n) = line.strip_prefix("name = \"") {
                name = n.trim_end_matches('"');
            } else if let Some(v) = line.strip_prefix("version = \"") {
                version = v.trim_end_matches('"');
            } else if line.starts_with("source = ") {
                locked.insert(format!("{name} {version}"));
            }
        }
        assert!(locked.len() > 300, "{} locked crates?", locked.len());
        let mut stale = Vec::new();
        let mut listed = 0;
        for paragraph in licences.split("\n\n") {
            // (After the licence's title; a long list wraps onto lines
            // indented by two spaces.)
            let Some((_, used)) = paragraph.split_once("\nUsed by: ") else {
                continue;
            };
            for entry in used.split(',') {
                let entry = entry.split_whitespace().collect::<Vec<_>>().join(" ");
                listed += 1;
                if !locked.contains(&entry) {
                    stale.push(entry);
                }
            }
        }
        assert!(listed > 200, "{listed} crates listed?");
        assert!(stale.is_empty(), "not in Cargo.lock: {stale:?}");
    }

    /// THIRD-PARTY-LICENSES.txt has the notices crates keep inside them, not
    /// only the licences at their tops: fiat-crypto's, for AWS-LC's elliptic
    /// curve arithmetic, and the Unicode licence of regex-syntax's tables.
    /// (0.4's first generator took only a crate's top-level files and left
    /// both out; render.py now stops on any such file it hasn't been told
    /// about.)
    #[test]
    fn third_party_licences_have_the_notices_inside_crates() {
        let licences = include_str!("../../../THIRD-PARTY-LICENSES.txt");
        for (notice, line) in [
            (
                "aws-lc-sys's aws-lc/third_party/fiat/LICENSE",
                "Copyright (c) 2015-2020 the fiat-crypto authors (see",
            ),
            (
                "regex-syntax's src/unicode_tables/LICENSE-UNICODE",
                "Copyright © 1991-2018 Unicode, Inc. All rights reserved.",
            ),
            // And the copyright lines of crates' sources, and the protocols'
            // notices (Astra's seventeenth review, packaging, 17-E3).
            (
                "aws-lc-sys's aws-lc/crypto/fipsmodule/ec/ec.c",
                "Copyright 2002 Sun Microsystems, Inc. ALL RIGHTS RESERVED.",
            ),
            ("aws-lc-rs's src/debug.rs", "Copyright 2018 Trent Clarke."),
            // An x86-64 file under s2n-bignum's x86_att/, built on x86-64
            // Linux (0.4.1: render.py's `x86` took x86_att and x86_64 for
            // 32-bit x86 and left them out).
            (
                "aws-lc-sys's s2n-bignum x86_att/sha3/sha3_keccak_f1600.S",
                "Copyright (c) 2017-2024 The OpenSSL Project Authors",
            ),
            // Whole notice blocks, wherever they are in a file (Astra's
            // eighteenth review, 18-E1: the first 80 lines were read).
            (
                "winit's src/keyboard.rs, its W3C licence",
                "COPYRIGHT HOLDERS WILL NOT BE LIABLE FOR ANY DIRECT, INDIRECT, SPECIAL OR \
                 CONSEQUENTIAL DAMAGES",
            ),
            (
                "winit's src/keyboard.rs, its W3C short notice",
                "Copyright © 2021 World Wide Web Consortium, (Massachusetts Institute of \
                 Technology, European",
            ),
            (
                "cursor-icon's src/lib.rs, its W3C short notice",
                "Copyright © 2023 World Wide Web Consortium, (Massachusetts Institute of\n\
                 Technology, European Research Consortium",
            ),
            (
                "wayland-protocols' fractional-scale-v1.xml",
                "Copyright © 2022 Kenny Levinsen",
            ),
        ] {
            assert!(licences.contains(line), "{notice} isn't reproduced");
        }
    }

    /// Every typeface GMNB bundles has its licence in About → Legal:
    /// Inter, and the Noto Sans subsets it falls back to (0.3 bundles
    /// them, as DGMNB does, whose About lists both).
    #[test]
    fn every_bundled_typeface_is_credited() {
        let credited = |licence: &str| TYPEFACES.iter().any(|(_, _, text)| *text == licence);
        assert!(credited(INTER), "Inter isn't credited in About → Legal");
        for (name, _) in crate::FALLBACKS {
            assert!(name.starts_with("NotoSans"), "{name}: which licence?");
            assert!(credited(NOTO), "{name} isn't credited in About → Legal");
        }
        for (_, _, text) in TYPEFACES {
            let escaped = gtk::glib::markup_escape_text(text);
            let (_, plain, _) = pango::parse_markup(&escaped, '\0').unwrap();
            assert_eq!(plain, text);
        }
    }
}
