// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Paint-only, item-owned response for independently moving shaped clusters.
use super::text_motion_math::{Axis, FlowCue};
use alloc::{collections::BTreeMap, rc::Rc, vec::Vec};
use core::cell::RefCell;
#[cfg(not(feature = "std"))]
use num_traits::Float;
use unicode_segmentation::UnicodeSegmentation;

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
    boundaries: Vec<usize>,
    cells: BTreeMap<usize, Cell>,
    bloom: BloomResponse,
}

#[derive(Debug, Default)]
struct BloomResponse {
    frame: u64,
    value: f32,
}

impl BloomResponse {
    fn sample(&mut self, frame: u64, target: f32, enabled: bool) -> (f32, bool) {
        let elapsed = frame.saturating_sub(self.frame);
        if !enabled {
            self.value = 0.0;
        } else if target >= self.value {
            self.value = target;
        } else if elapsed != 0 {
            self.value =
                target + (self.value - target) * 0.88_f32.powf(elapsed.min(64) as f32 * 0.06);
            if (self.value - target) < 0.01 {
                self.value = target;
            }
        }
        self.frame = frame;
        (self.value, enabled && self.value > target)
    }
}

#[derive(Debug)]
struct Cell {
    frame: u64,
    offset: Axis,
    swell: Axis,
    group: Option<usize>,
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
            if cells.text != text {
                cells.boundaries = text
                    .grapheme_indices(true)
                    .map(|(byte, _)| byte)
                    .chain(core::iter::once(text.len()))
                    .collect();
                cells.text = text;
                cells.cells.clear();
                cells.bloom = BloomResponse::default();
            }
            if cells.generation != generation {
                cells.generation = generation;
                cells.cells.clear();
                cells.bloom = BloomResponse::default();
            }
        }
        state.clone()
    }

    /// Convert source bytes to grapheme positions without splitting a cluster.
    pub fn cue(&self, start: usize, end: usize, fraction: f32) -> FlowCue {
        let state = self.0.borrow();
        // A provider boundary inside a grapheme leaves that cluster with
        // the preceding span instead of starting its rise a second time.
        let first = state.boundaries.partition_point(|byte| *byte < start);
        let last =
            if start == end { first } else { state.boundaries.partition_point(|byte| *byte < end) };
        FlowCue::new(first, last, fraction)
    }

    /// Get the rise and held-note targets at a shaped cluster's source start.
    pub fn targets(&self, cue: FlowCue, byte: usize) -> (f32, f32) {
        let state = self.0.borrow();
        let index = state.boundaries.partition_point(|start| *start <= byte).saturating_sub(1);
        cue.targets(index)
    }

    /// Skip whitespace when measuring the footprint of an elastic word.
    pub fn has_ink(&self, byte: usize) -> bool {
        self.0
            .borrow()
            .text
            .get(byte..)
            .and_then(|text| text.chars().next())
            .is_some_and(|c| !c.is_whitespace() && !c.is_control())
    }

    /// Sample the independent bloom envelope at the current animation tick.
    pub fn bloom(&self, target: f32, enabled: bool) -> f32 {
        let tick = crate::properties::evaluate_no_tracking(crate::animations::current_tick);
        let (value, moving) = self.0.borrow_mut().bloom.sample(tick.as_millis(), target, enabled);
        if moving {
            crate::animations::animation_tick();
        }
        value
    }

    /// Preserve the source word identity while the cluster's swell releases.
    pub fn sample_elastic(
        &self,
        cue: FlowCue,
        byte: usize,
        strength: f32,
        envelope: f32,
        enabled: bool,
    ) -> (f32, f32, Option<usize>) {
        let index =
            self.0.borrow().boundaries.partition_point(|start| *start <= byte).saturating_sub(1);
        let (rise, local_swell) = cue.targets(index);
        if !enabled {
            if let Some(cell) = self.0.borrow_mut().cells.get_mut(&byte) {
                cell.swell = Axis::at(0.0);
                cell.group = None;
            }
        }
        let (waiting, swell) = self.sample(
            byte,
            (1.0 - rise) * strength,
            if enabled { envelope * local_swell * strength } else { 0.0 },
        );
        let mut state = self.0.borrow_mut();
        let group = state.cells.get_mut(&byte).and_then(|cell| {
            if enabled {
                if let Some(group) = cue.group(index) {
                    cell.group = Some(group);
                }
            }
            cell.group
        });
        (waiting, swell, group)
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
            offset: Axis::at(offset),
            swell: Axis::at(swell),
            group: None,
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
            cell.offset.moving(offset) || cell.swell.moving(swell),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_clusters_have_one_logical_position() {
        let slot = RefCell::default();
        let state = TextMotion::prepare(&slot, 1, "e\u{301}한글 right".into());
        let cue = state.cue(0, "e\u{301}한글".len(), 0.5);
        assert_eq!(state.targets(cue, 0), state.targets(cue, 1));
        assert!(state.targets(cue, 0).0 > state.targets(cue, 6).0);
        assert_eq!(state.targets(cue, 10), (0.0, 0.0));
        let new_word = state.cue(10, 15, 0.1);
        assert_eq!(state.targets(new_word, 6), (1.0, 0.0));
    }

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
