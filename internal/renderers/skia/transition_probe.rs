// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0
//! Diagnostics for the standalone WGL fixture. No global GL installation or
//! driver settings change. Only Skia's private GL dispatch table uses these functions.
use i_slint_core::{api::Window, window::WindowInner};
use std::{
    cell::RefCell,
    ffi::{CStr, c_void},
};

#[link(name = "opengl32")]
unsafe extern "system" {
    fn wglGetCurrentContext() -> *mut c_void;
    fn glTexImage2D(
        t: u32,
        l: i32,
        i: i32,
        w: i32,
        h: i32,
        b: i32,
        f: u32,
        k: u32,
        p: *const c_void,
    );
    fn glTexSubImage2D(
        t: u32,
        l: i32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        f: u32,
        k: u32,
        p: *const c_void,
    );
    fn glGetIntegerv(name: u32, value: *mut i32);
    fn glGetError() -> u32;
}

#[derive(Default)]
struct Counts {
    context: usize,
    previous: usize,
    contexts: u64,
    swapped: u64,
    leases: u64,
    images: u64,
    subimages: u64,
    other: u64,
    allocations: u64,
    errors: u64,
    prior_errors: u64,
    prior_code: u32,
    lost: bool,
    replaced: bool,
    recovered_uploads: u64,
    recovered_swaps: u64,
}
#[derive(Default)]
struct Probe {
    endpoints: [usize; 2],
    force: bool,
    role: Option<usize>,
    rows: [Counts; 3],
}
thread_local! { static DATA: RefCell<Option<Probe>>=const {RefCell::new(None)}; }
fn key(window: &Window) -> usize {
    std::ptr::from_ref(WindowInner::from_pub(window)) as usize
}
fn context() -> usize {
    // SAFETY: the WGL query has no preconditions and returns null for EGL.
    unsafe { wglGetCurrentContext() as usize }
}
impl Probe {
    fn role(&self, w: &Window) -> Option<usize> {
        if WindowInner::from_pub(w).transition_overlay.get() {
            Some(2)
        } else {
            self.endpoints.iter().position(|v| *v == key(w))
        }
    }
}

/// Tag exactly the two windows in the demo and their transition layer.
pub fn start(bar: &Window, popup: &Window, force: bool) {
    DATA.with(|d| {
        d.replace(Some(Probe { endpoints: [key(bar), key(popup)], force, ..Default::default() }))
    });
}

pub(crate) fn force_loss(w: &Window) -> bool {
    DATA.with_borrow_mut(|d| {
        let Some(probe) = d else { return false };
        let Some(i) = probe.role(w) else { return false };
        let row = &mut probe.rows[i];
        row.leases += 1;
        if !probe.force || row.lost || row.images + row.subimages < 4 || context() == 0 {
            return false;
        }
        row.previous = context();
        row.lost = true;
        eprintln!(
            "abandon role={i} context={:#x} lease={} previous_uploads={}",
            row.previous,
            row.leases,
            row.images + row.subimages
        );
        true
    })
}
pub(crate) fn replaced(w: &Window) {
    DATA.with_borrow_mut(|d| {
        let Some(probe) = d else { return };
        let Some(i) = probe.role(w) else { return };
        let row = &mut probe.rows[i];
        row.replaced = context() != 0 && context() != row.previous;
        eprintln!("replacement role={i} context={:#x} distinct={}", context(), row.replaced);
    });
}
pub(crate) fn begin_draw(w: &Window) {
    DATA.with_borrow_mut(|d| {
        let Some(probe) = d else { return };
        probe.role = probe.role(w);
        if let Some(i) = probe.role {
            let row = &mut probe.rows[i];
            if row.context != context() {
                row.context = context();
                row.contexts += 1;
            }
        }
    })
}
pub(crate) fn swapped(w: &Window) {
    DATA.with_borrow_mut(|d| {
        let Some(probe) = d else { return };
        if let Some(i) = probe.role(w) {
            let row = &mut probe.rows[i];
            row.swapped += 1;
            if row.replaced {
                row.recovered_swaps += 1;
            }
        }
        probe.role = None;
    });
}

fn before() {
    // SAFETY: the renderer calls this only from its current WGL dispatch.
    // Separate pending errors from errors caused by the transfer itself.
    let code = unsafe { glGetError() };
    if code != 0 {
        DATA.with_borrow_mut(|d| {
            if let Some(probe) = d
                && let Some(i) = probe.role
            {
                let row = &mut probe.rows[i];
                row.prior_errors += 1;
                row.prior_code = code;
            }
        })
    }
}

fn count(sub: bool, w: i32, h: i32, p: *const c_void) {
    DATA.with_borrow_mut(|d| {
        let Some(probe) = d else { return };
        let Some(i) = probe.role else { return };
        let row = &mut probe.rows[i];
        let mut pbo = 0;
        // SAFETY: Called synchronously after the real GL entry point with the
        // Skia context current. A null offset may refer to a pixel unpack buffer.
        unsafe {
            if p.is_null() {
                glGetIntegerv(0x88EF, &mut pbo);
            }
            let code = glGetError();
            if code != 0 {
                eprintln!("upload failure role={i} dimensions={w}x{h} error={code:#x}");
                row.errors += 1;
                return;
            }
        }
        if p.is_null() && pbo == 0 {
            row.allocations += 1;
            return;
        }
        if (w, h) != (512, 288) {
            row.other += 1;
            return;
        }
        if sub {
            row.subimages += 1
        } else {
            row.images += 1
        }
        if row.replaced {
            row.recovered_uploads += 1;
        }
    })
}

unsafe extern "system" fn image(
    t: u32,
    l: i32,
    i: i32,
    w: i32,
    h: i32,
    b: i32,
    f: u32,
    k: u32,
    p: *const c_void,
) {
    before();
    // SAFETY: arguments are unchanged from the Skia callback.
    unsafe { glTexImage2D(t, l, i, w, h, b, f, k, p) }
    count(false, w, h, p);
}
unsafe extern "system" fn subimage(
    t: u32,
    l: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    f: u32,
    k: u32,
    p: *const c_void,
) {
    before();
    // SAFETY: arguments are unchanged from the Skia callback.
    unsafe { glTexSubImage2D(t, l, x, y, w, h, f, k, p) }
    count(true, w, h, p);
}
pub(crate) fn proc_address(name: &CStr) -> Option<*const c_void> {
    if context() == 0 {
        return None;
    }
    match name.to_bytes() {
        b"glTexImage2D" => Some(image as *const c_void),
        b"glTexSubImage2D" => Some(subimage as *const c_void),
        _ => None,
    }
}

/// Print separate render, upload, and recovery counts. Fail closed if
/// the requested path was not actually exercised.
pub fn finish(video: bool) -> bool {
    let Some(probe) = DATA.with(|d| d.take()) else { return false };
    let mut valid = true;
    for (name, r) in ["bar", "popup", "overlay"].into_iter().zip(probe.rows) {
        let uploads = r.images + r.subimages;
        eprintln!(
            "{name} contexts={} swaps={} image={} subimage={} video={} other={} storage={} errors={} post_swap={} post_upload={}",
            r.contexts,
            r.swapped,
            r.images,
            r.subimages,
            uploads,
            r.other,
            r.allocations,
            r.errors,
            r.recovered_swaps,
            r.recovered_uploads
        );
        if r.prior_errors > 0 {
            eprintln!("{name} preexisting={} last={:#x}", r.prior_errors, r.prior_code);
        }
        valid &= r.swapped > 0 && r.contexts > 0 && r.errors == 0 && (uploads > 0) == video;
        if probe.force {
            valid &= r.lost
                && r.replaced
                && r.recovered_swaps > 0
                && (!video || r.recovered_uploads > 0);
        }
    }
    valid
}
