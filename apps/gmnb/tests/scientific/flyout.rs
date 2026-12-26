//! A popover has a surface of its own, outside the window's picture.
//! Look at the two keypads in Scientific in a child process. Starting
//! GTK in the parent would keep the main context the watch tests need.

use adw::prelude::*;
use gtk::gio;
use std::process::Command;

use super::{Keypad, Window, find};

#[test]
fn the_popover_keeps_its_own_background() {
    scientific(check_flyout);
}

#[test]
fn a_shrinking_key_takes_its_half_of_the_gap() {
    scientific(check_gap);
}

fn scientific(check: fn(&Window)) {
    let Some(display) = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
        .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"))
    else {
        eprintln!("skipped: run on the test compositor");
        return;
    };
    if std::env::var_os("GMNB_FLYOUT_CHILD").is_some() {
        check(&window());
        return;
    }
    let thread = std::thread::current();
    let name = thread.name().unwrap();
    let case = name.strip_prefix("steps::flyout::").unwrap();
    let dir = std::env::temp_dir().join(format!("gmnb-flyout-{}-{case}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GMNB_") {
            cmd.env_remove(key);
        }
    }
    let status = cmd
        .args(["--exact", name, "--nocapture"])
        .env("GMNB_FLYOUT_CHILD", "1")
        .env("GMNB_TEST_WAYLAND_DISPLAY", &display)
        .env("WAYLAND_DISPLAY", display)
        .env_remove("WAYLAND_SOCKET")
        .env("GDK_BACKEND", "wayland")
        .env("GSK_RENDERER", "cairo")
        .env("GTK_A11Y", "test")
        .env("GSETTINGS_BACKEND", "memory")
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/nobus", dir.display()),
        )
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("GMNB_SOUND", "null")
        .env("GMNB_SCREENSHOT", dir.join("shot.png"))
        .env("GMNB_MODE", "scientific")
        .env("GMNB_OPACITY", "0.1")
        .status()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(status.success(), "Scientific process failed: {status}");
}

fn window() -> std::rc::Rc<Window> {
    adw::init().unwrap();
    let app = adw::Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gio::Cancellable::NONE).unwrap();
    crate::started_up();
    let win = Window::new(&app);
    win.present();
    gtk::test_widget_wait_for_draw(&win.widget());
    win
}

fn check_flyout(win: &Window) {
    let root = win.widget().upcast();
    let pad = find(&root, |w| w.is::<Keypad>() && w.is_drawable()).unwrap();
    let trig = find(&root, |w| {
        w.has_css_class("wc-flyout-button") && w.is_drawable()
    })
    .and_downcast::<gtk::MenuButton>()
    .unwrap();
    trig.popup();
    let flyout = trig
        .popover()
        .unwrap()
        .child()
        .and_downcast::<Keypad>()
        .unwrap();
    assert!(flyout.is_drawable());
    // At low opacity the main keypad has a scrim. In the flyout
    // the popover already provides the background.
    assert!(painted(&pad));
    assert!(!painted(flyout.upcast_ref()));
}

#[allow(deprecated)] // Ask GTK for just the CSS background.
fn painted(pad: &gtk::Widget) -> bool {
    let snapshot = gtk::Snapshot::new();
    snapshot.render_background(&pad.style_context(), 0.0, 0.0, 64.0, 64.0);
    snapshot.to_node().is_some()
}

/// GTK picks the key on press and checks it still contains the point
/// on release. Night shrinks it between those two decisions.
fn check_gap(win: &Window) {
    use crate::layers::PointerPress;
    use calcvm::Button;
    use gmnb_theme::events::{EventKind, Via};
    use gtk::subclass::prelude::ObjectSubclassIsExt;
    use std::cell::Cell;
    use std::rc::Rc;

    let root = win.widget().upcast();
    let pad = find(&root, |w| w.is::<Keypad>() && w.is_drawable())
        .and_downcast::<Keypad>()
        .unwrap();
    let seven = pad.button(Button::Seven.id()).unwrap();
    let eight = pad.button(Button::Eight.id()).unwrap();
    let a = seven.compute_bounds(&pad).unwrap();
    let b = eight.compute_bounds(&pad).unwrap();
    let left = a.x() + a.width();
    let quarter = (b.x() - left) / 4.0;
    assert!(quarter > 0.0);
    let (x, y) = (b.x() - 2.0 * quarter, b.center().y());
    let picked = |x: f32| pad.pick(x.into(), y.into(), gtk::PickFlags::DEFAULT);
    assert_eq!(picked(left + quarter).as_ref(), Some(seven.upcast_ref()));
    assert_eq!(picked(x - 1.0 / 256.0).as_ref(), Some(seven.upcast_ref()));
    assert_eq!(picked(x).as_ref(), Some(eight.upcast_ref()));

    let css = gtk::CssProvider::new();
    css.load_from_string("button.wc-num:active { transform: scale(0.95); transition: none; }");
    gtk::style_context_add_provider_for_display(
        &pad.display(),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_USER + 10,
    );
    pad.imp().last_press.set(Some((x, y, PointerPress::Down)));
    eight.set_state_flags(gtk::StateFlags::ACTIVE, false);
    gtk::test_widget_wait_for_draw(&eight);
    assert!(eight.compute_bounds(&pad).unwrap().width() < b.width());
    assert_eq!(picked(x - 1.0 / 256.0).as_ref(), Some(seven.upcast_ref()));
    assert_eq!(picked(x).as_ref(), Some(eight.upcast_ref()));

    // A theme sees the press at the near edge of the key, inside
    // its own rectangle even though the pointer was outside.
    let layers = win.ctx().hub.layers().clone();
    let press = Rc::new(Cell::new(None));
    let seen = press.clone();
    layers.listen(move |e, _| {
        if e.kind == EventKind::Press {
            seen.set(Some((e.via, e.x, e.rect[0])));
        }
    });
    layers.set_heard(true);
    eight.emit_clicked();
    let (via, x, edge) = press.get().unwrap();
    assert_eq!(via, Some(Via::Pointer));
    assert_eq!(x, edge);
}
