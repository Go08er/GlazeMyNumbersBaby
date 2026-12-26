//! A popover has a surface of its own, outside the window's picture.
//! Look at the two keypads in Scientific in a child process. Starting
//! GTK in the parent would keep the main context the watch tests need.

use adw::prelude::*;
use gtk::gio;
use std::process::Command;

use super::{Keypad, Window, find};

#[test]
fn the_popover_keeps_its_own_background() {
    let Some(display) = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
        .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"))
    else {
        eprintln!("skipped: run on the test compositor");
        return;
    };
    if std::env::var_os("GMNB_FLYOUT_CHILD").is_some() {
        check_flyout();
        return;
    }
    let dir = std::env::temp_dir().join(format!("gmnb-flyout-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GMNB_") {
            cmd.env_remove(key);
        }
    }
    let status = cmd
        .args([
            "--exact",
            "steps::flyout::the_popover_keeps_its_own_background",
            "--nocapture",
        ])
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
    assert!(
        status.success(),
        "Scientific flyout process failed: {status}"
    );
}

fn check_flyout() {
    adw::init().unwrap();
    let app = adw::Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gio::Cancellable::NONE).unwrap();
    crate::started_up();
    let win = Window::new(&app);
    win.present();
    gtk::test_widget_wait_for_draw(&win.widget());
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
