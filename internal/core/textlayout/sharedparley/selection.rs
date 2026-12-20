// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// cSpell: ignore bidi

//! Selection geometry, resolved once per draw into per-line horizontal spans.
//!
//! The same span edges fill the highlight and clip the glyph runs; see [`SelectionSpan`].

use super::*;

/// One contiguous run of selected text on a single line.
///
/// Selection is deliberately *not* expressed as a text style. A style can only ever recolor a
/// whole glyph, but a selection boundary may fall in the middle of one: with an `fi` ligature,
/// selecting just the `i` leaves parley with a single glyph whose style comes from the cluster's
/// first character (`Glyph::style_index` is `char_infos[cluster_id]`), so the whole ligature would
/// be painted unselected while the highlight covers only its right half. Instead the spans below
/// are used twice — to fill the highlight background, and to clip the glyph runs that straddle a
/// boundary so each half is drawn in its own color.
#[derive(Clone, Debug)]
pub(super) struct SelectionSpan {
    /// Index into `Layout::paragraphs`.
    pub(super) paragraph: usize,
    /// Line within that paragraph.
    pub(super) line: usize,
    /// Highlight rectangle in item coordinates, also used for the glyph clip.
    background: PhysicalRect,
}

impl SelectionSpan {
    /// Horizontal extent of the highlight, in the same coordinate space as `GlyphRun::offset()`.
    pub(super) fn x(&self) -> Range<f32> {
        self.background.min_x()..self.background.max_x()
    }
}

/// Sorted by `(paragraph, line, x.start)`: the spans belonging to one line form a contiguous slice,
/// and within that slice they run left to right. Both halves are load-bearing -- see
/// [`Self::for_line`] and the segment walk in `draw_glyph_run_with_selection`.
#[derive(Clone, Debug, Default)]
pub(super) struct SelectionSpans(pub(super) Vec<SelectionSpan>);

impl SelectionSpans {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn backgrounds(&self) -> impl Iterator<Item = PhysicalRect> + '_ {
        self.0.iter().map(|span| span.background)
    }

    /// The spans covering one line. Both the stored spans and the draw loop walk paragraphs and
    /// lines in order, but a binary search keeps this independent of that ordering.
    pub(super) fn for_line(&self, paragraph: usize, line: usize) -> &[SelectionSpan] {
        let key = (paragraph, line);
        let start = self.0.partition_point(|span| (span.paragraph, span.line) < key);
        let len = self.0[start..].partition_point(|span| (span.paragraph, span.line) == key);
        &self.0[start..start + len]
    }
}

/// How selected glyphs are painted, resolved once per draw call.
pub(super) struct SelectionRendering<'a, R: GlyphRenderer> {
    pub(super) spans: &'a SelectionSpans,
    /// Forced fill for selected glyphs. It wins over `Brush::override_fill_color` and
    /// `Brush::link_color`, so a colored span or a link inside the selection still reads as
    /// selected.
    pub(super) foreground: <R as GlyphRenderer>::PlatformBrush,
}

/// How much of one glyph run a selection covers.
pub(super) enum RunCoverage {
    /// No selected pixels: draw once, in the run's own brush.
    Unselected,
    /// Fully selected: draw once, in the selection foreground. No clip needed.
    Full,
    /// A boundary falls inside the run — possibly inside a ligature. The line's spans have to be
    /// drawn separately, each clipped to its own horizontal band.
    Partial,
}

/// Classifies `run_x` against the selection spans of the line it sits on.
pub(super) fn run_coverage(run_x: &Range<f32>, spans: &[SelectionSpan]) -> RunCoverage {
    // Empty runs (and the degenerate zero-advance runs parley emits for ligature tails) can't
    // show a boundary.
    if spans.is_empty() || run_x.end <= run_x.start {
        return RunCoverage::Unselected;
    }
    let mut overlapping = false;
    for span in spans {
        let span_x = span.x();
        if span_x.start <= run_x.start && span_x.end >= run_x.end {
            return RunCoverage::Full;
        }
        overlapping |= span_x.start < run_x.end && span_x.end > run_x.start;
    }
    if overlapping { RunCoverage::Partial } else { RunCoverage::Unselected }
}

impl Layout {
    pub(super) fn paint_effects(
        &self,
        sweep: &crate::item_rendering::TextSweep,
        size: LogicalSize,
        scale: ScaleFactor,
    ) -> TextPaintEffects {
        let all = PhysicalLength::new(f32::NEG_INFINITY)..PhysicalLength::new(f32::INFINITY);
        let mut spans: Vec<_> = self
            .selection_geometry(0..sweep.range.start, &all, |x| x)
            .0
            .into_iter()
            .map(|s| TextPaintSpan {
                source: 0..sweep.range.start,
                rect: s.background,
                rtl: false,
                progress: 1.0,
                active: false,
            })
            .collect();
        let mut segments = Vec::new();
        for paragraph in &self.paragraphs {
            for line in paragraph.layout.lines() {
                for run in line.runs() {
                    let range = run.text_range();
                    let start = sweep.range.start.max(paragraph.range.start + range.start);
                    let end = sweep.range.end.min(paragraph.range.start + range.end);
                    if start >= end {
                        continue;
                    }
                    for span in self.selection_geometry(start..end, &all, |x| x).0 {
                        segments.push((start, end, run.is_rtl(), span));
                    }
                }
            }
        }
        segments.sort_by_key(|(start, _, _, span)| (*start, span.paragraph, span.line));
        let total = segments.iter().map(|(_, _, _, s)| s.background.width()).sum::<f32>();
        let mut remaining = total * sweep.progress;
        for (start, end, rtl, span) in segments {
            let width = span.background.width();
            spans.push(TextPaintSpan {
                source: start..end,
                rect: span.background,
                rtl,
                progress: (remaining / width.max(f32::EPSILON)).clamp(0.0, 1.0),
                active: true,
            });
            remaining -= width;
        }
        TextPaintEffects {
            spans,
            foreground: sweep.foreground.clone(),
            size,
            softness: sweep.softness * scale.get(),
            lift: sweep.lift * scale.get(),
            direct_motion: sweep.direct_motion,
            cell_transforms: sweep.cell_transforms.clone(),
            physical_scale: scale.get(),
            flow_motion: sweep.flow_motion.clone(),
            glow: sweep.glow * scale.get(),
            moving_bloom: sweep.moving_bloom,
            glow_strength: sweep.glow_strength,
            scale: sweep.scale,
            opacity: sweep.opacity,
        }
    }

    pub(super) fn progressive_geometry(
        &self,
        range: Range<usize>,
        progress: f32,
        visible_band: &Range<PhysicalLength>,
        snap_x: impl Fn(f32) -> f32,
    ) -> SelectionSpans {
        let mut result = self.selection_geometry(0..range.start, visible_band, &snap_x);
        let all = PhysicalLength::new(f32::NEG_INFINITY)..PhysicalLength::new(f32::INFINITY);
        let mut segments = Vec::new();
        for paragraph in &self.paragraphs {
            for line in paragraph.layout.lines() {
                for run in line.runs() {
                    let run_range = run.text_range();
                    let start = range.start.max(paragraph.range.start + run_range.start);
                    let end = range.end.min(paragraph.range.start + run_range.end);
                    if start >= end {
                        continue;
                    }
                    for span in self.selection_geometry(start..end, &all, |x| x).0 {
                        segments.push((start, run.is_rtl(), span));
                    }
                }
            }
        }
        segments.sort_by_key(|(start, _, span)| (*start, span.paragraph, span.line));
        let mut remaining =
            segments.iter().map(|(_, _, span)| span.background.width()).sum::<f32>()
                * if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
        for (_, rtl, mut span) in segments {
            let width = remaining.min(span.background.width()).max(0.0);
            remaining -= width;
            if width <= 0.0 {
                break;
            }
            let x = if rtl { span.background.max_x() - width } else { span.background.min_x() };
            let left = snap_x(x);
            let right = snap_x(x + width);
            span.background.origin.x = left;
            span.background.size.width = (right - left).max(0.0);
            if span.background.height() > 0.0
                && span.background.width() > 0.0
                && PhysicalLength::new(span.background.max_y()) >= visible_band.start
                && PhysicalLength::new(span.background.min_y()) <= visible_band.end
            {
                result.0.push(span);
            }
        }
        result.0.sort_by(|a, b| {
            (a.paragraph, a.line)
                .cmp(&(b.paragraph, b.line))
                .then_with(|| a.x().start.total_cmp(&b.x().start))
        });
        let mut merged: Vec<SelectionSpan> = Vec::new();
        for span in result.0 {
            if let Some(last) = merged.last_mut().filter(|last| {
                (last.paragraph, last.line) == (span.paragraph, span.line)
                    && span.x().start <= last.x().end
            }) {
                last.background.size.width = last.x().end.max(span.x().end) - last.x().start;
            } else {
                merged.push(span);
            }
        }
        SelectionSpans(merged)
    }

    /// Resolves `selection_range` into per-line horizontal spans, for the lines whose boxes may
    /// intersect `visible_band` (a physical y range in item coordinates; spans feed drawing only,
    /// so off-screen lines need none). Pass an unbounded band to resolve everything.
    ///
    /// Parley already splits a ligature into one cluster per character and apportions the
    /// advance between them, so the geometry it reports is accurate to sub-glyph precision --
    /// selecting the `i` of an `fi` ligature yields exactly the ligature's right half. That
    /// precision is what makes clip-based selection drawing possible; see [`SelectionSpan`].
    pub(super) fn selection_geometry(
        &self,
        selection_range: Range<usize>,
        visible_band: &Range<PhysicalLength>,
        snap_x: impl Fn(f32) -> f32,
    ) -> SelectionSpans {
        let mut spans = Vec::new();
        // Lines past the cut (`max-lines`, or the height with `overflow: elide`) aren't drawn,
        // so they get no highlight either.
        let last_kept = self.visible_extent().map(|cut| (cut.last_paragraph, cut.last_line));

        for (paragraph_index, paragraph) in self.visible_paragraphs().iter().enumerate() {
            // Like the draw cull, padded by an (average) line height for ink that overhangs its
            // line box: such a line still draws, so it still needs its spans.
            let paragraph_top = self.y_offset + paragraph.y;
            let paragraph_height = PhysicalLength::new(paragraph.layout.height());
            let line_pad = paragraph_height / paragraph.layout.lines().len().max(1) as f32;
            if paragraph_top + paragraph_height + line_pad < visible_band.start
                || paragraph_top - line_pad > visible_band.end
            {
                continue;
            }

            let selection_start = selection_range.start.max(paragraph.range.start);
            let selection_end = selection_range.end.min(paragraph.range.end);

            if selection_start >= selection_end {
                continue;
            }

            let local_start = selection_start - paragraph.range.start;
            let local_end = selection_end - paragraph.range.start;

            let selection = parley::editing::Selection::new(
                parley::editing::Cursor::from_byte_index(
                    &paragraph.layout,
                    local_start,
                    Default::default(),
                ),
                parley::editing::Cursor::from_byte_index(
                    &paragraph.layout,
                    local_end,
                    Default::default(),
                ),
            );

            selection.geometry_with(&paragraph.layout, |rect, line| {
                if last_kept.is_some_and(|last_kept| (paragraph_index, line) > last_kept) {
                    return;
                }
                let x = snap_x(rect.x0 as f32)..snap_x(rect.x1 as f32);
                if x.end <= x.start {
                    return;
                }
                // A giant wrapped paragraph passes the paragraph test above with all its lines;
                // keep only the ones that can reach the band.
                let top = PhysicalLength::new(rect.y0 as _) + paragraph_top;
                let bottom = PhysicalLength::new(rect.y1 as _) + paragraph_top;
                if bottom + line_pad < visible_band.start || top - line_pad > visible_band.end {
                    return;
                }
                let background = PhysicalRect::new(
                    PhysicalPoint::from_lengths(
                        PhysicalLength::new(x.start),
                        PhysicalLength::new(rect.y0 as _) + paragraph_top,
                    ),
                    PhysicalSize::new(x.end - x.start, rect.height() as _),
                );
                spans.push(SelectionSpan { paragraph: paragraph_index, line, background });
            });
        }

        // Already in this order: paragraphs are visited in order, `geometry_with` walks a
        // paragraph's lines in order, and within a line it accumulates x left to right over
        // visually reordered items -- so even a bidi line yields ascending spans. Sort defensively
        // anyway, since both consumers depend on it and neither would fail loudly: `for_line`
        // needs the `(paragraph, line)` grouping, and the segment walk in
        // `draw_glyph_run_with_selection` needs ascending x within a line.
        spans.sort_by(|a, b| {
            (a.paragraph, a.line)
                .cmp(&(b.paragraph, b.line))
                .then_with(|| a.x().start.total_cmp(&b.x().start))
        });

        SelectionSpans(spans)
    }
}
