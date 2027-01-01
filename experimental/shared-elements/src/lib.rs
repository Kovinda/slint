// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0
//! Experimental, UI-thread-only shared elements between two Slint windows.

use slint::{Image, Window};
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    export { TravelSurface, Bounds, CoverMask } from "overlay.slint";
}

impl CoverMask {
    /// Centered aspect fill with no shading or fading.
    pub fn opaque() -> Self {
        Self { focus_x: 0.5, focus_y: 0.5, opacity: 1., ..Default::default() }
    }

    fn valid(&self) -> bool {
        [self.focus_x, self.focus_y, self.opacity, self.fade_top, self.fade_bottom, self.shade]
            .into_iter()
            .all(|v| (0.0..=1.0).contains(&v))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Disabled,
    Unsupported,
    Missing,
    Duplicate,
    Busy,
    Geometry,
    Capture,
    Surface,
    Timeout,
    Interrupted,
    ContentChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Source,
    Destination,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub side: Side,
    pub error: Option<Error>,
}

pub struct Frame {
    pub generation: u64,
    pub sequence: u64,
    pub image: Image,
}

pub struct Options<'a> {
    pub id: &'a str,
    pub duration: Duration,
    pub reduced_motion: bool,
    /// A separate snapshot below the moving visual, anchored to the named side.
    pub companion: Option<(&'a str, Side)>,
    /// A separate transparent controls snapshot above the moving visual.
    pub foreground: Option<(&'a str, Side)>,
    /// Source and destination appearance, in that order even on reversal.
    pub masks: Option<(CoverMask, CoverMask)>,
}

impl<'a> Options<'a> {
    pub fn new(id: &'a str) -> Self {
        Self {
            id,
            duration: Duration::from_millis(420),
            reduced_motion: false,
            companion: None,
            foreground: None,
            masks: None,
        }
    }
}

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::Transition;

#[cfg(not(windows))]
pub struct Transition;
#[cfg(not(windows))]
impl Transition {
    pub fn begin(
        _: &Window,
        _: &Window,
        _: Options<'_>,
        _: Option<Frame>,
        _: impl FnOnce(Outcome) + 'static,
    ) -> Result<Self, Error> {
        Err(Error::Unsupported)
    }
    pub fn begin_driven(
        _: &Window,
        _: &Window,
        _: Options<'_>,
        _: Option<Frame>,
        _: impl FnOnce() + 'static,
        _: impl FnOnce(Outcome) + 'static,
    ) -> Result<Self, Error> {
        Err(Error::Unsupported)
    }
    pub fn drive(&self, _: f32) -> bool {
        false
    }
    pub fn retarget(&self, _: Side, _: Duration) -> Option<Duration> {
        None
    }
    pub fn prewarm(_: &Window, _: &Window, _: &str) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    pub fn release_idle() {}
    pub fn reverse(&self) {}
    pub fn cancel(&self) {}
    pub fn update(&self, _: Frame) -> bool {
        false
    }
    pub fn active(&self) -> bool {
        false
    }
}

#[cfg(any(test, windows))]
mod route;
