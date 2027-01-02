// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0
use super::{route::Route, *};
use i_slint_core::{
    item_tree::{ItemRc, ItemVisitorResult, ItemWeak, TraversalOrder, visit_items},
    items::Layer,
    window::WindowInner,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::{ClientToScreen, MONITOR_DEFAULTTONULL, MonitorFromWindow},
    UI::WindowsAndMessaging::*,
};

#[cfg(test)]
mod tests;

// A borrowed GL name cannot cross the independent WGL contexts. Reject
// incompatible handles before Skia sees them, even on the first frame.
fn portable(image: &Image) -> bool {
    use i_slint_core::graphics::ImageInner;
    let inner: &ImageInner = image.into();
    let size = image.size();
    matches!(inner, ImageInner::EmbeddedImage { .. })
        && size.width > 0
        && size.height > 0
        && u64::from(size.width) * u64::from(size.height) <= 8_388_608
}

fn hwnd(w: &Window) -> Result<HWND, Error> {
    let handle = w.window_handle();
    match handle.window_handle().map_err(|_| Error::Unsupported)?.as_raw() {
        RawWindowHandle::Win32(h) => Ok(HWND(h.hwnd.get() as *mut _)),
        _ => Err(Error::Unsupported),
    }
}

fn find(w: &Window, id: &str) -> Result<ItemRc, Error> {
    if id.is_empty() || !w.is_visible() {
        return Err(Error::Missing);
    }
    let tree = WindowInner::from_pub(w).try_component().ok_or(Error::Missing)?;
    let mut found = None;
    let mut duplicate = false;
    visit_items(
        &tree,
        TraversalOrder::BackToFront,
        |tree, _, index, _| {
            let item = ItemRc::new(tree.clone(), index);
            if let Some(layer) = item.downcast::<Layer>()
                && layer.as_pin_ref().transition_id().as_str() == id
                && found.replace(item).is_some()
            {
                duplicate = true;
                return ItemVisitorResult::Abort;
            }
            ItemVisitorResult::Continue(())
        },
        (),
    );
    if duplicate {
        return Err(Error::Duplicate);
    }
    found.ok_or(Error::Missing)
}

fn bounds(w: &Window, item: &ItemRc) -> Result<Bounds, Error> {
    let handle = hwnd(w)?;
    let mut origin = POINT::default();
    // SAFETY: the handle belongs to the current Slint window and origin is writable.
    unsafe {
        if !w.is_visible()
            || IsIconic(handle).as_bool()
            || !ClientToScreen(handle, &mut origin).as_bool()
        {
            return Err(Error::Missing);
        }
    }
    let scale = w.scale_factor();
    let (clip, g) = item.absolute_clip_rect_and_geometry();
    let size = w.size();
    let local = item.geometry().size;
    let transform = item.transform_to_item_tree(&WindowInner::from_pub(w).component());
    if transform.m12.abs() > 0.0001
        || transform.m21.abs() > 0.0001
        || transform.m11 <= 0.
        || transform.m22 <= 0.
        || local.width <= 0.
        || local.height <= 0.
    {
        return Err(Error::Geometry);
    }
    let visible = clip.intersection(&g).ok_or(Error::Geometry)?;
    let radius =
        item.downcast::<Layer>().ok_or(Error::Missing)?.as_pin_ref().transition_radius().get();
    Ok(Bounds {
        x: origin.x as f32 + g.min_x() * scale,
        y: origin.y as f32 + g.min_y() * scale,
        w: g.width() * scale,
        h: g.height() * scale,
        radius: radius * scale * transform.m11,
        left: (visible.min_x().max(0.) - g.min_x()) * scale,
        top: (visible.min_y().max(0.) - g.min_y()) * scale,
        right: (g.max_x() * scale - (visible.max_x() * scale).min(size.width as f32)).max(0.),
        bottom: (g.max_y() * scale - (visible.max_y() * scale).min(size.height as f32)).max(0.),
    })
}

fn snapshot(w: &Window, item: &ItemRc, zoom: f32) -> Result<Image, Error> {
    let slot = &WindowInner::from_pub(w).transition_snapshot;
    if slot.borrow().is_some() {
        return Err(Error::Busy);
    }
    slot.replace(Some((item.clone(), zoom)));
    let capture = w.take_snapshot();
    slot.take();
    capture.map(Image::from_rgba8).map_err(|_| Error::Capture)
}

#[derive(Clone)]
struct Endpoint {
    window: std::rc::Weak<dyn i_slint_core::window::WindowAdapter>,
    item: ItemWeak,
    key: String,
    geometry: Bounds,
    scale: f32,
    handle: HWND,
}
impl Endpoint {
    fn new(w: &Window, key: &str) -> Result<Self, Error> {
        let item = find(w, key)?;
        Ok(Self {
            window: Rc::downgrade(&WindowInner::from_pub(w).window_adapter()),
            item: item.downgrade(),
            key: key.into(),
            geometry: bounds(w, &item)?,
            scale: w.scale_factor(),
            handle: hwnd(w)?,
        })
    }
    fn check(&self, rematch: bool) -> Result<(), Error> {
        let item = self.item.upgrade().ok_or(Error::Missing)?;
        let adapter = item.window_adapter().ok_or(Error::Missing)?;
        let w = adapter.window();
        if hwnd(w)? != self.handle
            || w.scale_factor() != self.scale
            || bounds(w, &item)? != self.geometry
        {
            return Err(Error::Geometry);
        }
        if rematch && find(w, &self.key)? != item {
            return Err(Error::Missing);
        }
        Ok(())
    }
    fn suppress(&self, value: bool) {
        if let Some(item) = self.item.upgrade()
            && let Some(layer) = item.downcast::<Layer>()
        {
            layer.as_pin_ref().transition_suppressed.set(value);
            if let Some(adapter) = item.window_adapter() {
                adapter.window().request_redraw()
            }
        }
    }
    fn release(&self) {
        if let Some(adapter) = self.window.upgrade() {
            WindowInner::from_pub(adapter.window()).transition_lease.take();
        }
        self.suppress(false);
    }
}

// Keep at most one empty surface warm for an immediate return trip.
// Only the timer that parked this instance can evict it.
thread_local! {
    static PARKED:RefCell<Option<(TravelSurface,Timer)>>=const {RefCell::new(None)};
}
fn evict() {
    let old = PARKED.with(|slot| slot.take());
    if let Some((window, _)) = old {
        let _ = window.hide();
    }
}
fn park(layer: TravelSurface) {
    evict();
    // A parked surface must never stay above other applications.
    let Ok(handle) = hwnd(layer.window()) else {
        let _ = layer.hide();
        return;
    };
    // SAFETY: The layer owns this HWND on the current UI thread.
    let reset = unsafe {
        SetWindowPos(
            handle,
            Some(HWND_NOTOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    };
    if reset.is_err() {
        let _ = layer.hide();
        return;
    }
    layer.set_ready(false);
    layer.set_pixels(Image::default());
    layer.set_companion(Image::default());
    layer.set_with_shell(false);
    layer.set_foreground(Image::default());
    layer.set_with_foreground(false);
    layer.set_masked(false);
    layer.window().request_redraw();
    let timer = Timer::default();
    timer.start(TimerMode::SingleShot, Duration::from_secs(3), evict);
    PARKED.with(|slot| slot.replace(Some((layer, timer))));
}
fn acquire() -> Result<TravelSurface, Error> {
    if let Some((layer, _)) = PARKED.with(|slot| slot.take()) {
        return Ok(layer);
    }
    TravelSurface::new().map_err(|_| Error::Surface)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Mounting,
    Preparing,
    Suppressing,
    Flying,
    Landing,
    Done,
}

// The UI thread may receive another frame or reverse before the queued
// callback runs. Only the draw that acquired this lease can acknowledge it.
#[derive(Clone, Copy)]
struct Receipt {
    epoch: u64,
    stream: Option<(u64, u64)>,
    progress: f32,
}

impl Receipt {
    fn current(&self, epoch: u64, phase: Phase) -> bool {
        self.epoch == epoch && phase != Phase::Done
    }

    fn matches(&self, stream: Option<(u64, u64)>) -> bool {
        self.stream == stream
    }
}
type Completion = Box<dyn FnOnce(Outcome)>;
struct State {
    from: Endpoint,
    to: Endpoint,
    layers: [Option<(Endpoint, Side)>; 2],
    layer: RefCell<Option<TravelSurface>>,
    foreground: HWND,
    route: Route,
    trace: bool,
    started: std::time::Instant,
    phase: Cell<Phase>,
    goal: Cell<Side>,
    // Keep only the newest sample while the overlay or endpoints prepare.
    host_phase: Option<Cell<f32>>,
    ready: Cell<Option<Box<dyn FnOnce()>>>,
    epoch: Cell<u64>,
    stream: Cell<Option<(u64, u64)>>,
    deadline: Timer,
    timeout: Duration,
    done: RefCell<Option<Completion>>,
}

impl State {
    fn endpoint(&self, side: Side) -> &Endpoint {
        if side == Side::Source { &self.from } else { &self.to }
    }
    fn validate(&self, rematch: bool) -> Result<(), Error> {
        // SAFETY: GetForegroundWindow reads desktop state without dereferencing the handle.
        if unsafe { GetForegroundWindow() } != self.foreground {
            return Err(Error::Interrupted);
        }
        self.from.check(rematch)?;
        self.to.check(rematch)?;
        for (item, _) in self.layers.iter().flatten() {
            item.check(rematch)?
        }
        Ok(())
    }
    fn paint(&self, owner: Option<Side>) {
        self.from.suppress(owner != Some(Side::Source));
        self.to.suppress(owner != Some(Side::Destination));
        for (item, side) in self.layers.iter().flatten() {
            item.suppress(owner != Some(*side))
        }
    }
    fn finish(&self, error: Option<Error>) {
        if self.phase.replace(Phase::Done) == Phase::Done {
            return;
        }
        if self.trace {
            eprintln!("finish {}", self.started.elapsed().as_micros())
        }
        self.deadline.stop();
        self.ready.take();
        self.epoch.set(self.epoch.get() + 1);
        self.from.release();
        self.to.release();
        for (item, _) in self.layers.iter().flatten() {
            item.suppress(false)
        }
        if let Some(layer) = self.layer.take() {
            WindowInner::from_pub(layer.window()).transition_lease.take();
            if error.is_none()
                && (layer.get_progress() == 0. || layer.get_progress() == 1.)
                && layer.window().is_visible()
            {
                park(layer);
            } else {
                let _ = layer.hide();
            }
            if self.trace {
                eprintln!("release {}", self.started.elapsed().as_micros())
            }
        }
        let mut side = self.goal.get();
        if error.is_some()
            && self.endpoint(side).check(false).is_err()
            && self.endpoint(opposite(side)).check(false).is_ok()
        {
            side = opposite(side);
        }
        if let Some(done) = self.done.take() {
            done(Outcome { side, error })
        }
    }
    fn watchdog(self: &Rc<Self>, timeout: Duration) {
        let weak = Rc::downgrade(self);
        self.deadline.start(TimerMode::SingleShot, timeout, move || {
            if let Some(s) = weak.upgrade() {
                s.finish(Some(Error::Timeout))
            }
        });
    }
    // A new lease tags the next draw. Callbacks captured before reversal retain
    // the old epoch. Never tear down an HWND on the renderer's call stack.
    fn arm(self: &Rc<Self>, w: &Window) {
        let epoch = self.epoch.get() + 1;
        self.epoch.set(epoch);
        let stream = self.stream.get();
        let weak = Rc::downgrade(self);
        let pending = Cell::new(false);
        WindowInner::from_pub(w).transition_lease.replace(Some(Rc::new(move || {
            if pending.replace(true) {
                return;
            }
            let Some(s) = weak.upgrade() else { return };
            if epoch != s.epoch.get() {
                return;
            }
            let layer = s.layer.borrow();
            let Some(layer) = layer.as_ref() else { return };
            let receipt = Receipt { epoch, stream, progress: layer.get_progress() };
            if s.trace {
                eprintln!(
                    "swap {epoch} {:?} {} frame={:?} progress={}",
                    s.phase.get(),
                    s.started.elapsed().as_micros(),
                    receipt.stream,
                    receipt.progress
                );
            }
            #[cfg(test)]
            if tests::hold(s.phase.get(), receipt) {
                return;
            }
            let weak = weak.clone();
            Timer::single_shot(Duration::ZERO, move || {
                if let Some(s) = weak.upgrade() {
                    s.swapped(receipt);
                }
            });
        })));
        // Active animations can belong to a different window. Host-driven
        // samples must explicitly wake the overlay, including the final pose.
        if self.host_phase.is_some()
            || self.phase.get() != Phase::Flying
            || !w.has_active_animations()
        {
            w.request_redraw();
        }
    }
    // Keep the overlay at the outgoing bounds until that window has drawn
    // without the original. Otherwise a slow source can leave a second copy.
    fn suppress_before_motion(self: &Rc<Self>, side: Side) {
        let Some(adapter) = self.endpoint(side).window.upgrade() else {
            return self.finish(Some(Error::Missing));
        };
        self.phase.set(Phase::Suppressing);
        self.paint(None);
        self.arm(adapter.window());
    }
    fn start_motion(self: &Rc<Self>, layer: &TravelSurface) {
        self.phase.set(Phase::Flying);
        if let Some(sample) = &self.host_phase {
            layer.set_host_phase(sample.get());
        } else {
            layer.set_forward((self.goal.get() == Side::Destination) != layer.get_inverted());
        }
        self.watchdog(self.timeout);
        self.arm(layer.window());
        if let Some(ready) = self.ready.take() {
            ready();
        }
    }
    fn swapped(self: &Rc<Self>, receipt: Receipt) {
        if !receipt.current(self.epoch.get(), self.phase.get()) {
            return;
        }
        let Some(layer) = self.layer.borrow().as_ref().map(ComponentHandle::clone_strong) else {
            return;
        };
        let phase = self.phase.get();
        if let Err(error) = self.validate(phase != Phase::Flying) {
            return self.finish(Some(error));
        }
        match phase {
            Phase::Mounting => {
                let w = layer.window();
                let Ok(h) = hwnd(w) else { return self.finish(Some(Error::Unsupported)) };
                let r = self.route;
                // SAFETY: the first transparent swap established our own HWND.
                // Place it once, without activation or a persistent topmost flag.
                let placed = unsafe {
                    // Follow a topmost pair without promoting ordinary transitions.
                    let topmost = [self.from.handle, self.to.handle].iter().all(|&endpoint| {
                        GetWindowLongPtrW(endpoint, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0
                    });
                    let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
                    let flags =
                        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
                    SetWindowLongPtrW(
                        h,
                        GWL_EXSTYLE,
                        (style & !(WS_EX_APPWINDOW.0 as isize)) | flags.0 as isize,
                    );
                    SetLayeredWindowAttributes(h, Default::default(), 255, LWA_ALPHA).and_then(
                        |_| {
                            SetWindowPos(
                                h,
                                Some(if topmost { HWND_TOPMOST } else { HWND_TOP }),
                                r.x,
                                r.y,
                                r.w as i32,
                                r.h as i32,
                                SWP_NOACTIVATE,
                            )
                        },
                    )
                };
                if placed.is_err() || w.scale_factor() != self.from.scale {
                    return self.finish(Some(Error::Surface));
                }
                self.phase.set(Phase::Preparing);
                layer.set_ready(true);
                self.arm(w);
            }
            Phase::Preparing => {
                if !receipt.matches(self.stream.get()) {
                    self.arm(layer.window());
                    return;
                }
                self.suppress_before_motion(Side::Source);
            }
            Phase::Suppressing => self.start_motion(&layer),
            Phase::Flying => {
                let destination = self.goal.get();
                let target = if (destination == Side::Destination) != layer.get_inverted() {
                    1.
                } else {
                    0.
                };
                if self.host_phase.is_some() && receipt.progress != target {
                    // The host will submit the next sample. Don't redraw a held pose.
                    return;
                }
                if receipt.progress != target
                    || (self.host_phase.is_none() && layer.window().has_active_animations())
                    || !receipt.matches(self.stream.get())
                {
                    self.arm(layer.window());
                    return;
                }
                self.phase.set(Phase::Landing);
                self.paint(Some(destination));
                self.watchdog(Duration::from_millis(450));
                let Some(adapter) =
                    self.endpoint(destination).item.upgrade().and_then(|i| i.window_adapter())
                else {
                    return self.finish(Some(Error::Missing));
                };
                self.arm(adapter.window());
            }
            Phase::Landing => {
                if receipt.matches(self.stream.get()) {
                    self.finish(None);
                } else if let Some(adapter) = self.endpoint(self.goal.get()).window.upgrade() {
                    self.arm(adapter.window());
                } else {
                    self.finish(Some(Error::Missing));
                }
            }
            Phase::Done => {}
        }
    }
}
fn opposite(side: Side) -> Side {
    match side {
        Side::Source => Side::Destination,
        Side::Destination => Side::Source,
    }
}

/// Keep this handle until completion. Dropping it interrupts the flight.
pub struct Transition(Rc<State>);

impl Transition {
    /// Prepare one transparent surface after endpoint layout, before an expected
    /// interaction. The same idle deadline applies if no request arrives.
    pub fn prewarm(from: &Window, to: &Window, id: &str) -> Result<(), Error> {
        if PARKED.with(|slot| slot.borrow().is_some()) {
            return Ok(());
        }
        let a = Endpoint::new(from, id)?;
        let b = Endpoint::new(to, id)?;
        if a.scale != b.scale || a.handle == b.handle {
            return Err(Error::Geometry);
        }
        for w in [from, to] {
            let inner = WindowInner::from_pub(w);
            if !inner.transition_capable.get() {
                return Err(Error::Unsupported);
            }
            if inner.transition_lease.borrow().is_some() {
                return Err(Error::Busy);
            }
        }
        let r = Route::fit(&a.geometry, &b.geometry, None, a.scale)?;
        let layer = acquire()?;
        let w = layer.window();
        WindowInner::from_pub(w).transition_overlay.set(true);
        w.set_position(PhysicalPosition::new(r.x, r.y));
        w.set_size(PhysicalSize::new(r.w, r.h));
        layer.show().map_err(|_| Error::Surface)?;
        park(layer);
        Ok(())
    }
    /// Close the empty return surface immediately, for example before shutdown.
    pub fn release_idle() {
        evict()
    }
    pub fn begin(
        from: &Window,
        to: &Window,
        options: Options<'_>,
        frame: Option<Frame>,
        done: impl FnOnce(Outcome) + 'static,
    ) -> Result<Self, Error> {
        Self::begin_inner(from, to, options, frame, done, None)
    }
    /// Use host samples instead of the overlay spring. Zero is the original
    /// source and one is the original destination, even after a reversal.
    /// Start the host clock in `ready` after the source suppression swap.
    pub fn begin_driven(
        from: &Window,
        to: &Window,
        options: Options<'_>,
        frame: Option<Frame>,
        ready: impl FnOnce() + 'static,
        done: impl FnOnce(Outcome) + 'static,
    ) -> Result<Self, Error> {
        Self::begin_inner(from, to, options, frame, done, Some(Box::new(ready)))
    }
    fn begin_inner(
        from: &Window,
        to: &Window,
        options: Options<'_>,
        frame: Option<Frame>,
        done: impl FnOnce(Outcome) + 'static,
        ready: Option<Box<dyn FnOnce()>>,
    ) -> Result<Self, Error> {
        let driven = ready.is_some();
        let started = std::time::Instant::now();
        if options.reduced_motion || options.duration.is_zero() {
            return Err(Error::Disabled);
        }
        if options.duration > Duration::from_secs(5) {
            return Err(Error::Geometry);
        }
        for w in [from, to] {
            if !WindowInner::from_pub(w).transition_capable.get() {
                return Err(Error::Unsupported);
            }
            if WindowInner::from_pub(w).transition_lease.borrow().is_some() {
                return Err(Error::Busy);
            }
        }
        let a = Endpoint::new(from, options.id)?;
        let b = Endpoint::new(to, options.id)?;
        if a.handle == b.handle {
            return Err(Error::Duplicate);
        }
        // SAFETY: both handles belong to the two live endpoint windows.
        let monitors =
            unsafe { [a.handle, b.handle].map(|h| MonitorFromWindow(h, MONITOR_DEFAULTTONULL)) };
        if monitors[0].0.is_null() || monitors[0] != monitors[1] || a.scale != b.scale {
            return Err(Error::Geometry);
        }
        if options.masks.as_ref().is_some_and(|(a, b)| !a.valid() || !b.valid()) {
            return Err(Error::Geometry);
        }
        if options.foreground.is_some() && options.foreground == options.companion {
            return Err(Error::Duplicate);
        }
        let resolve = |(id, side): (&str, Side)| {
            if id == options.id {
                return Err(Error::Duplicate);
            }
            let w = if side == Side::Source { from } else { to };
            let endpoint = Endpoint::new(w, id)?;
            let g = &endpoint.geometry;
            if g.left + g.top + g.right + g.bottom > 0.01 {
                return Err(Error::Geometry);
            }
            Ok((endpoint, side))
        };
        let layers = [
            options.companion.map(resolve).transpose()?,
            options.foreground.map(resolve).transpose()?,
        ];
        let scale = a.scale;
        let route = Route::fit(
            &a.geometry,
            &b.geometry,
            layers.iter().flatten().map(|(endpoint, _)| &endpoint.geometry),
            scale,
        )?;
        let stream = frame.as_ref().map(|f| (f.generation, f.sequence));
        let pixels = match frame {
            Some(f) if portable(&f.image) => f.image,
            Some(_) => return Err(Error::Capture),
            None => {
                let item = a.item.upgrade().ok_or(Error::Missing)?;
                let size = item.geometry().size;
                let zoom = (b.geometry.w / (size.width * scale))
                    .max(b.geometry.h / (size.height * scale))
                    .max(1.);
                snapshot(from, &item, zoom)?
            }
        };
        let capture = |(s, side): &(Endpoint, Side)| {
            let w = if *side == Side::Source { from } else { to };
            snapshot(w, &s.item.upgrade().ok_or(Error::Missing)?, 1.)
        };
        let companion = layers[0].as_ref().map(capture).transpose()?;
        let foreground = layers[1].as_ref().map(capture).transpose()?;
        let layer = acquire()?;
        // A pooled surface may still hold the other mode's last sample.
        layer.set_driven(driven);
        layer.set_host_phase(0.);
        layer.set_inverted(!driven && layer.get_progress() == 1.);
        layer.set_closing(false);
        let window = layer.window();
        WindowInner::from_pub(window).transition_overlay.set(true);
        layer.set_start(route.local(a.geometry.clone(), scale));
        layer.set_end(route.local(b.geometry.clone(), scale));
        layer.set_pixels(pixels);
        layer.set_timing(options.duration.as_millis().max(1) as i64);
        if let Some((start, end)) = options.masks {
            layer.set_mask_start(start);
            layer.set_mask_end(end);
            layer.set_masked(true);
        }
        if let (Some((s, side)), Some(image)) = (&layers[1], foreground) {
            layer.set_front(route.local(s.geometry.clone(), scale));
            layer.set_foreground(image);
            layer.set_foreground_at_source(*side == Side::Source);
            layer.set_with_foreground(true);
        }
        if let (Some((s, side)), Some(image)) = (&layers[0], companion) {
            layer.set_shell(route.local(s.geometry.clone(), scale));
            layer.set_companion(image);
            layer.set_closing(*side == Side::Source);
            layer.set_with_shell(true);
        }
        // SAFETY: GetForegroundWindow returns an opaque identity used only for comparison.
        let foreground = unsafe { GetForegroundWindow() };
        window.set_position(PhysicalPosition::new(route.x, route.y));
        window.set_size(PhysicalSize::new(route.w, route.h));
        if !window.is_visible() {
            layer.show().map_err(|_| Error::Surface)?;
        }
        let s = Rc::new(State {
            from: a,
            to: b,
            layers,
            layer: RefCell::new(Some(layer.clone_strong())),
            foreground,
            route,
            trace: std::env::var_os("SLINT_TRACE_FLIGHTS").is_some(),
            started,
            phase: Cell::new(Phase::Mounting),
            goal: Cell::new(Side::Destination),
            host_phase: driven.then(|| Cell::new(0.)),
            ready: Cell::new(ready),
            epoch: Cell::new(0),
            stream: Cell::new(stream),
            deadline: Timer::default(),
            timeout: options.duration * 4 + Duration::from_millis(400),
            done: RefCell::new(Some(Box::new(done))),
        });
        for w in [from, to] {
            WindowInner::from_pub(w).transition_lease.replace(Some(Rc::new(|| {})));
        }
        s.paint(Some(Side::Source));
        s.watchdog(Duration::from_millis(1000));
        s.arm(window);
        Ok(Self(s))
    }
    /// Submit an absolute host sample. Repeated samples don't schedule draws.
    pub fn drive(&self, progress: f32) -> bool {
        let s = &self.0;
        let Some(sample) = &s.host_phase else { return false };
        if !progress.is_finite() || matches!(s.phase.get(), Phase::Landing | Phase::Done) {
            return false;
        }
        let progress = progress.clamp(0., 1.);
        if sample.replace(progress) == progress {
            return true;
        }
        if s.phase.get() == Phase::Flying
            && let Some(layer) = s.layer.borrow().as_ref()
        {
            layer.set_host_phase(progress);
            s.arm(layer.window());
        }
        true
    }
    /// Retarget the host clock without changing the pose. Pass the full
    /// duration for this direction and animate over the returned remainder.
    pub fn retarget(&self, goal: Side, duration: Duration) -> Option<Duration> {
        let sample = self.0.host_phase.as_ref()?.get();
        if !self.active() {
            return None;
        }
        if goal != self.0.goal.get() {
            self.reverse();
        }
        let distance = if goal == Side::Source { sample } else { 1. - sample };
        Some(if self.active() { duration.mul_f64(distance.into()) } else { Duration::ZERO })
    }
    pub fn reverse(&self) {
        let s = &self.0;
        if !self.active() {
            return;
        }
        let previous = s.goal.get();
        s.goal.set(opposite(previous));
        match s.phase.get() {
            Phase::Mounting | Phase::Preparing => s.finish(None),
            // Keep waiting for the outstanding suppression swap. The next
            // motion reads the latest goal, including repeated reversals.
            Phase::Suppressing | Phase::Done => {}
            Phase::Landing => s.suppress_before_motion(previous),
            Phase::Flying => {
                if let Some(layer) = s.layer.borrow().as_ref() {
                    s.start_motion(layer)
                }
            }
        }
    }
    pub fn cancel(&self) {
        self.0.finish(Some(Error::Interrupted))
    }
    pub fn active(&self) -> bool {
        self.0.phase.get() != Phase::Done
    }
    /// Offer the newest CPU-backed frame on the UI thread. Ignore repeated or stale frames.
    pub fn update(&self, frame: Frame) -> bool {
        if !self.active() {
            return false;
        }
        let Some((generation, sequence)) = self.0.stream.get() else { return false };
        if frame.generation < generation {
            return false;
        }
        if frame.generation != generation {
            self.0.finish(Some(Error::ContentChanged));
            return false;
        }
        if frame.sequence <= sequence || !portable(&frame.image) {
            return false;
        }
        self.0.stream.set(Some((generation, frame.sequence)));
        if let Some(layer) = self.0.layer.borrow().as_ref() {
            layer.set_pixels(frame.image);
            // Skia captures the lease before drawing. Replace it with the
            // frame so an in-progress swap cannot acknowledge newer pixels.
            match self.0.phase.get() {
                Phase::Preparing | Phase::Flying => self.0.arm(layer.window()),
                Phase::Landing => {
                    if let Some(adapter) = self.0.endpoint(self.0.goal.get()).window.upgrade() {
                        self.0.arm(adapter.window());
                    }
                }
                // These barriers acknowledge a transparent draw, not content.
                Phase::Mounting | Phase::Suppressing | Phase::Done => {}
            }
        }
        true
    }
}
impl Drop for Transition {
    fn drop(&mut self) {
        self.cancel()
    }
}
