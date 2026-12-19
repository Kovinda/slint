// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Paint-only, item-owned response for independently moving shaped clusters.
use alloc::{collections::BTreeMap, rc::Rc};
use core::cell::RefCell;
#[cfg(not(feature = "std"))]
use num_traits::Float;

/// Motion handle owned by one Text item, never by the shared layout cache.
#[derive(Clone, Debug)]
pub struct TextMotion(Rc<RefCell<Cells>>);

impl PartialEq for TextMotion {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Debug, Default)]
struct Cells {
    generation: i32,
    text: crate::SharedString,
    cells: BTreeMap<usize, Cell>,
}

#[derive(Debug)]
struct Cell {
    frame: u64,
    offset: Axis,
    swell: Axis,
}

#[derive(Debug, Default)]
struct Axis {
    value: f32,
    velocity: f32,
}

impl Axis {
    fn close(&self, target: f32) -> bool {
        (self.value - target).abs() < 0.0005 && self.velocity.abs() < 0.005
    }

    fn step(&mut self, target: f32, dt: f32, response: f32) {
        if self.close(target) {
            self.value = target;
            self.velocity = 0.0;
            return;
        }
        let omega = response.recip();
        let y = self.value - target;
        let e = (-omega * dt).exp();
        let tmp = (self.velocity + omega * y) * dt;
        self.value = target + (y + tmp) * e;
        self.velocity = (self.velocity - omega * tmp) * e;
    }
}

impl TextMotion {
    /// Get or initialize this item's state and discard previous track/seek state.
    pub fn prepare(
        slot: &RefCell<Option<Self>>,
        generation: i32,
        text: crate::SharedString,
    ) -> Self {
        let mut slot = slot.borrow_mut();
        let state = slot.get_or_insert_with(|| Self(Rc::default()));
        {
            let mut cells = state.0.borrow_mut();
            if cells.generation != generation || cells.text != text {
                *cells = Cells { generation, text, cells: BTreeMap::new() };
            }
        }
        state.clone()
    }

    /// Return the current logical vertical displacement and scale delta.
    /// The same cluster can be submitted multiple times at a single animation tick.
    pub fn sample(&self, cluster: usize, offset: f32, swell: f32) -> (f32, f32) {
        let tick = crate::properties::evaluate_no_tracking(crate::animations::current_tick);
        let (y, scale, moving) = self.sample_at(cluster, tick.as_millis(), offset, swell);
        if moving {
            crate::animations::animation_tick();
        }
        (y, scale)
    }

    fn sample_at(&self, cluster: usize, frame: u64, offset: f32, swell: f32) -> (f32, f32, bool) {
        let mut state = self.0.borrow_mut();
        let cell = state.cells.entry(cluster).or_insert_with(|| Cell {
            frame,
            offset: Axis { value: offset, velocity: 0.0 },
            swell: Axis { value: swell, velocity: 0.0 },
        });
        if frame != cell.frame {
            let elapsed = frame.saturating_sub(cell.frame);
            let dt = if elapsed > 250 { 0.016 } else { elapsed.min(64) as f32 / 1000.0 };
            cell.offset.step(offset, dt, 0.080);
            cell.swell.step(swell, dt, 0.200);
            cell.frame = frame;
        }
        (
            cell.offset.value,
            cell.swell.value,
            !cell.offset.close(offset) || !cell.swell.close(swell),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_is_per_cell_and_once_per_tick_and_reseeds_on_jump() {
        let slot = RefCell::default();
        let state = TextMotion::prepare(&slot, 1, "AB".into());
        assert_eq!(state.sample_at(0, 0, 3.0, 0.0), (3.0, 0.0, false));
        assert_eq!(state.sample_at(1, 0, 0.0, 0.0), (0.0, 0.0, false));
        let first = state.sample_at(0, 16, 0.0, 0.075);
        assert!(first.0 < 3.0 && first.2);
        assert_eq!(state.sample_at(0, 16, 0.0, 0.075), first);
        assert!(state.sample_at(0, 32, 0.0, 0.075).0 < first.0);
        let jumped = TextMotion::prepare(&slot, 2, "AB".into());
        assert_eq!(jumped.sample_at(0, 32, 3.0, 0.0), (3.0, 0.0, false));
        for frame in (48..2000).step_by(16) {
            jumped.sample_at(0, frame, 0.0, 0.0);
        }
        assert_eq!(jumped.sample_at(0, 2000, 0.0, 0.0), (0.0, 0.0, false));
    }
}
