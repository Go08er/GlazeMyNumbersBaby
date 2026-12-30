//! DGMNB — Don't Glaze My Numbers, Baby. The resource-lean twin of GMNB:
//! the same calculator engines and features, drawn in software with winit,
//! softbuffer and tiny-skia, and nothing running while you're not using it.

mod a11y;
mod app;
mod calc;
mod clipboard;
mod conv;
mod date;
mod edit;
mod gfx;
mod graph;
mod menu;
mod number_field;
mod svgpath;
mod text;
mod theme;
mod touch;
mod ui;

use std::time::Duration;

use appcore::dbus;
use winit::event_loop::EventLoop;

use crate::app::{App, Desktop, UserEvent};

const INTERFACE: &str = "org.gnome.desktop.interface";
const SCALE: &str = "text-scaling-factor";
const APPEARANCE: &str = "org.freedesktop.appearance";

/// Appearance and text size from the XDG Settings portal.
fn read_desktop() -> Desktop {
    let Ok(mut conn) = dbus::Connection::open(dbus::Bus::Session, Duration::from_millis(400))
    else {
        return Desktop::default();
    };
    let scheme = dbus::portal_setting(&mut conn, APPEARANCE, "color-scheme");
    let accent = dbus::portal_setting(&mut conn, APPEARANCE, "accent-color");
    let scale = dbus::portal_setting(&mut conn, INTERFACE, SCALE);
    Desktop {
        text_scale: scale.as_ref().and_then(dbus::text_scale),
        dark: scheme.as_ref().and_then(dbus::prefers_dark),
        accent: accent.as_ref().and_then(dbus::accent_color),
        portal: scheme.is_some() || accent.is_some() || scale.is_some(),
    }
}

fn main() {
    // SAFETY: first thing in main; no other thread exists yet.
    unsafe { appcore::tz::fix_sandbox_timezone() };
    // Wayland only: say so at once, before the portal is asked anything.
    if std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("WAYLAND_SOCKET").is_none()
    {
        eprintln!("dgmnb: needs a Wayland session (WAYLAND_DISPLAY is not set)");
        std::process::exit(1);
    }
    let desktop = read_desktop();
    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(_) => {
            eprintln!("dgmnb: needs a Wayland session, but cannot connect to a Wayland display");
            std::process::exit(1);
        }
    };
    let proxy = event_loop.create_proxy();
    if desktop.portal {
        // Follow light/dark and accent changes live (one sleeping thread). If
        // the bus connection drops, reconnect with a growing pause.
        let proxy = proxy.clone();
        let _ = std::thread::Builder::new()
            .name("portal".into())
            // Decoding the deepest message the bus may send (64 nested
            // containers) and dropping it takes 22 KiB in the lean build,
            // a third of 64 KiB before TLS and the rest of the thread; the
            // pages are only touched when used.
            .stack_size(128 * 1024)
            .spawn(move || {
                let mut state = desktop;
                let mut pause = Duration::from_secs(2);
                loop {
                    let started = std::time::Instant::now();
                    let _ = dbus::watch_portal_settings(|event| {
                        use dbus::PortalEvent::{Owner, Setting};
                        let old = state;
                        match event {
                            Owner(true) => state = read_desktop(),
                            Owner(false) => state = Desktop::default(),
                            Setting(INTERFACE, SCALE, v) => state.text_scale = dbus::text_scale(v),
                            Setting(APPEARANCE, "color-scheme", v) => {
                                state.dark = dbus::prefers_dark(v)
                            }
                            Setting(APPEARANCE, "accent-color", v) => {
                                state.accent = dbus::accent_color(v)
                            }
                            _ => return,
                        }
                        if state != old {
                            let _ = proxy.send_event(UserEvent::Desktop(state));
                        }
                    });
                    if started.elapsed() > Duration::from_secs(60) {
                        pause = Duration::from_secs(2);
                    }
                    std::thread::sleep(pause);
                    pause = (pause * 2).min(Duration::from_secs(120));
                }
            });
    }
    let mut app = App::new(proxy, desktop);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("dgmnb: {e}");
    }
}
