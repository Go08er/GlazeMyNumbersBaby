//! Whether GMNB is drawn by NVIDIA's own OpenGL driver, which after a pause
//! can paint a key or a panel black (README.md, "Known faults in NVIDIA's
//! driver"). GTK draws with OpenGL where Vulkan isn't working; Settings then
//! says so where software rendering is turned on. GMNB never picks a
//! renderer by the graphics card itself.

use std::ffi::{CStr, c_char, c_int, c_void};

use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use gtk::{gdk, gsk};

/// Whether `win`, on screen, is drawn with OpenGL by NVIDIA's own driver.
/// (Not by nouveau, whose vendor is Mesa.)
pub fn draws_with_opengl(win: &adw::ApplicationWindow) -> bool {
    win.renderer().is_some_and(|r| r.is::<gsk::GLRenderer>())
        && egl_vendor(&WidgetExt::display(win)).as_deref() == Some("NVIDIA")
}

/// Whose OpenGL `display` draws with, as EGL has it.
fn egl_vendor(display: &gdk::Display) -> Option<String> {
    const EGL_VENDOR: c_int = 0x3053;
    type QueryString = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;
    unsafe extern "C" {
        /// GTK's: the display's EGLDisplay, null where GTK has none.
        fn gdk_wayland_display_get_egl_display(display: *mut gdk::ffi::GdkDisplay) -> *mut c_void;
    }
    // SAFETY: GMNB's displays are Wayland's (`set_allowed_backends`). EGL is
    // GTK's own, loaded already (RTLD_NOLOAD) and never unloaded, and what
    // it answers is a string of its own.
    unsafe {
        let egl_display = gdk_wayland_display_get_egl_display(display.to_glib_none().0);
        let egl = libc::dlopen(c"libEGL.so.1".as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD);
        if egl_display.is_null() || egl.is_null() {
            return None;
        }
        let query = libc::dlsym(egl, c"eglQueryString".as_ptr());
        let query: Option<QueryString> = std::mem::transmute(query);
        let vendor = query?(egl_display, EGL_VENDOR);
        (!vendor.is_null()).then(|| CStr::from_ptr(vendor).to_string_lossy().into_owned())
    }
}
