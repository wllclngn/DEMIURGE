// An SVG drawn by librsvg, the system's own: The library icon themes are
// made and tested against, asked through its C API for the one thing GNOSIS
// wants of it, a file drawn into a square of a cairo context.

use std::ffi::{CString, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use pango::glib;
use pango::glib::translate::from_glib_full;

#[repr(C)]
struct Rectangle {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "rsvg-2")]
unsafe extern "C" {
    fn rsvg_handle_new_from_file(filename: *const c_char, error: *mut *mut glib::ffi::GError) -> *mut c_void;
    fn rsvg_handle_render_document(
        handle: *mut c_void,
        cr: *mut cairo::ffi::cairo_t,
        viewport: *const Rectangle,
        error: *mut *mut glib::ffi::GError,
    ) -> c_int;
}

/// The SVG at `path` drawn into the square `size` across at the origin of
/// `cr`: As large as fits the square, in its own proportions.
pub fn draw(path: &Path, cr: &cairo::Context, size: f64) -> Result<(), String> {
    let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| format!("{}: a zero byte in its path", path.display()))?;
    let mut error = std::ptr::null_mut();
    // SAFETY: The name is a C string that outlives the call, and the error
    // is left null or set to one that `told` frees.
    let handle = unsafe { rsvg_handle_new_from_file(name.as_ptr(), &mut error) };
    if handle.is_null() {
        return Err(told(path, error));
    }
    let viewport = Rectangle { x: 0.0, y: 0.0, width: size, height: size };
    // SAFETY: The handle is the one just made and is let go right after;
    // the context is alive for the call, and the viewport is read in it.
    let drawn = unsafe {
        let drawn = rsvg_handle_render_document(handle, cr.to_raw_none(), &viewport, &mut error);
        glib::gobject_ffi::g_object_unref(handle.cast());
        drawn
    };
    if drawn == 0 {
        return Err(told(path, error));
    }
    Ok(())
}

// What librsvg said went wrong, its error taken and freed.
fn told(path: &Path, error: *mut glib::ffi::GError) -> String {
    if error.is_null() {
        return format!("{}: not drawn", path.display());
    }
    // SAFETY: The error is librsvg's, given to be freed by who takes it.
    let error: glib::Error = unsafe { from_glib_full(error) };
    format!("{}: {}", path.display(), error.message())
}
