// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0
//! Experimental, UI-thread-only shared elements between two Slint windows.

use slint::{Image, Window};
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    export { TravelSurface, Bounds } from "overlay.slint";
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
}

impl<'a> Options<'a> {
    pub fn new(id: &'a str) -> Self {
        Self { id, duration: Duration::from_millis(420), reduced_motion: false, companion: None }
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
