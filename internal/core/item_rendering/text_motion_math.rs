// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

#[cfg(not(feature = "std"))]
use num_traits::Float;

fn smooth(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One cue in logical grapheme indices, independent of wrap, bidi and pixel advances.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlowCue {
    start: usize,
    end: usize,
    head: f32,
}

impl FlowCue {
    /// Number of grapheme positions covered by this cue.
    pub fn len(self) -> usize {
        self.end - self.start
    }

    /// Whether this cue spans any grapheme positions.
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
    /// Identify the source word that owns a logical cell.
    pub fn group(self, cell: usize) -> Option<usize> {
        (self.start..self.end).contains(&cell).then_some(self.start)
    }
    /// Resolve the fractional media head through one logical span.
    pub fn new(start: usize, end: usize, fraction: f32) -> Self {
        let end = end.max(start);
        Self { start, end, head: start as f32 + (end - start) as f32 * fraction.clamp(0.0, 1.0) }
    }

    /// Return the rise fraction and the local held-note response for a cluster.
    pub fn targets(self, cell: usize) -> (f32, f32) {
        if cell < self.start {
            return (1.0, 0.0);
        }
        if cell >= self.end {
            return (0.0, 0.0);
        }
        let local = self.head - cell as f32;
        let through = (self.head - self.start as f32) / (self.end - self.start).max(1) as f32;
        let word = smooth(through / 0.85);
        let letter = if self.head >= self.end as f32 { 1.0 } else { smooth((local + 0.5) / 2.5) };
        (0.45 * word + 0.55 * letter, smooth((local + 0.35) / 1.4))
    }
}

/// One shaped cluster on a visual line. Bounds and shift use the same units.
#[derive(Clone, Copy, Debug)]
pub struct ElasticCell {
    /// Source word identity, including during release.
    pub group: Option<usize>,
    /// Visual advance start.
    pub left: f32,
    /// Visual advance end.
    pub right: f32,
    /// Settled zoom delta, not the target envelope.
    pub swell: f32,
    /// Computed horizontal displacement.
    pub dx: f32,
    /// Computed zoom delta after constraining neighboring ink.
    pub zoom: f32,
}

impl ElasticCell {
    fn center(&self) -> f32 {
        (self.left + self.right) * 0.5
    }
}

/// Spread each contiguous word fragment around its own advance midpoint.
/// Limit extra ink at collisions and viewport edges without changing advances.
pub fn spread_cells(cells: &mut [ElasticCell], width: f32) {
    let mut first = 0;
    while first < cells.len() {
        let group = cells[first].group;
        let mut end = first + 1;
        while group.is_some() && end < cells.len() && cells[end].group == group {
            end += 1;
        }
        if group.is_some() {
            let fragment = &cells[first..end];
            let left = fragment[0].left;
            let right = fragment.iter().map(|cell| cell.right).fold(left, f32::max);
            let pivot = (left + right) * 0.5;
            let mean = fragment.iter().map(|cell| cell.swell).sum::<f32>() / fragment.len() as f32;
            let low = if first == 0 { 0.0 } else { (cells[first - 1].right + left) * 0.5 };
            let high = if end == cells.len() { width } else { (right + cells[end].left) * 0.5 };
            for cell in &mut cells[first..end] {
                let dx = (cell.center() - pivot) * mean;
                cell.dx = dx.clamp(-(cell.left - low).max(0.0), (high - cell.right).max(0.0));
                cell.zoom = cell.swell;
            }
        }
        first = end;
    }
    for i in 0..cells.len() {
        let cell = cells[i];
        let left = cell.left + cell.dx;
        let right = cell.right + cell.dx;
        let half_advance = (cell.right - cell.left) * 0.5;
        if cell.zoom <= 0.0 || half_advance <= 0.0 {
            continue;
        }
        let before =
            if i == 0 { left } else { (left - cells[i - 1].right - cells[i - 1].dx) * 0.5 };
        let after = if i + 1 == cells.len() {
            width - right
        } else {
            (cells[i + 1].left + cells[i + 1].dx - right) * 0.5
        };
        cells[i].zoom = cell.zoom.min(before.min(after).max(0.0) / half_advance);
    }
}

#[derive(Debug)]
pub(crate) struct Axis {
    pub value: f32,
    velocity: f32,
}

impl Axis {
    pub fn at(value: f32) -> Self {
        Self { value, velocity: 0.0 }
    }

    pub fn moving(&self, target: f32) -> bool {
        self.value != target || self.velocity != 0.0
    }

    pub fn step(&mut self, target: f32, dt: f32, response: f32) {
        if self.moving(target) {
            let omega = response.recip();
            let y = self.value - target;
            let e = (-omega * dt).exp();
            let tmp = (self.velocity + omega * y) * dt;
            self.value = target + (y + tmp) * e;
            self.velocity = (self.velocity - omega * tmp) * e;
            if (self.value - target).abs() < 0.0005 && self.velocity.abs() < 0.005 {
                *self = Self::at(target);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_fragments_spread_independently_and_respect_tight_neighbors() {
        let cell = |group, left, right| ElasticCell {
            group,
            left,
            right,
            swell: 0.075,
            dx: 0.0,
            zoom: 0.0,
        };
        let mut line =
            [cell(Some(1), 12.0, 20.0), cell(Some(1), 20.0, 28.0), cell(None, 28.0, 36.0)];
        spread_cells(&mut line, 36.0);
        assert!(line[0].dx < 0.0 && line[0].zoom > 0.0);
        assert_eq!(line[1].dx, 0.0);
        assert_eq!(line[1].zoom, 0.0);
        assert_eq!(line[2].zoom, 0.0);
        let mut wrapped = [cell(Some(1), 0.0, 12.0)];
        spread_cells(&mut wrapped, 12.0);
        assert_eq!((wrapped[0].dx, wrapped[0].zoom), (0.0, 0.0));
    }

    #[test]
    fn rise_travels_logically_and_completed_word_never_restarts() {
        let mut last = [0.0; 2];
        for progress in [0.10, 0.50, 0.90, 1.0] {
            let cue = FlowCue::new(0, 6, progress);
            let current = [cue.targets(0).0, cue.targets(5).0];
            assert!(current[0] >= last[0] && current[1] >= last[1]);
            assert!(current[0] > current[1] || progress == 1.0);
            assert_eq!(cue.targets(6), (0.0, 0.0));
            std::eprintln!("{:.0}% {current:?}", progress * 100.0);
            last = current;
        }
        assert_eq!(last, [1.0, 1.0]);
        for elapsed_ms in [0, 90, 180] {
            let cue = FlowCue::new(6, 10, elapsed_ms as f32 / 400.0);
            assert_eq!(cue.targets(5), (1.0, 0.0));
        }
    }

    #[test]
    fn trajectories_match_across_frame_rates_and_a_dropped_frame() {
        let simulate = |hz: u32, dropped: bool, response| {
            let step = 1.0 / hz as f32;
            let mut axis = Axis::at(0.0);
            let mut result = [0.0; 3];
            let mut elapsed = 0.0;
            for tick in 1..=hz {
                if dropped && tick == 4 {
                    continue;
                }
                let now = tick as f32 * step;
                axis.step(1.0, (now - elapsed).min(0.064), response);
                elapsed = now;
                if tick == hz / 5 {
                    result[0] = axis.value;
                } else if tick == hz / 2 {
                    result[1] = axis.value;
                } else if tick == hz {
                    result[2] = axis.value;
                }
            }
            result
        };
        for response in [0.080, 0.200] {
            let reference = simulate(60, false, response);
            for (hz, dropped) in [(30, false), (120, false), (60, true)] {
                for (actual, expected) in simulate(hz, dropped, response).into_iter().zip(reference)
                {
                    assert!((actual - expected).abs() < 0.0001, "{hz} Hz: {actual} != {expected}");
                }
            }
        }
        let mut axis = Axis::at(0.0);
        for _ in 0..300 {
            axis.step(1.0, 0.016, 0.080);
        }
        assert_eq!(axis.value, 1.0);
        assert!(!axis.moving(1.0));
    }
}
