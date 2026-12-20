// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// cSpell: ignore bidi

use super::shaping::{TextParagraph, paragraph_ranges};
use super::*;

fn paragraphs(text: &str) -> Vec<&str> {
    paragraph_ranges(text).map(|r| &text[r]).collect()
}

fn layout_text_with_options(text: &str, options: LayoutOptions) -> Layout {
    layout_text_with_builder(text, super::shaping::plain_builder_for_tests(), options)
}

// Don't load system fonts: that goes through fontconfig FFI, which Miri
// can't execute. Use the bundled Inter font instead.
pub(super) fn test_font_context() -> FontContext {
    let mut font_ctx = parley::FontContext {
        collection: fontique::Collection::new(fontique::CollectionOptions {
            system_fonts: false,
            ..Default::default()
        }),
        source_cache: Default::default(),
    };
    let data = include_bytes!("../../../common/sharedfontique/Inter-VariableFont.ttf");
    let families = font_ctx.collection.register_fonts(fontique::Blob::new(Arc::new(data)), None);
    font_ctx.collection.set_generic_families(
        fontique::GenericFamily::SansSerif,
        families.iter().map(|(id, _)| *id),
    );
    FontContext::new(font_ctx)
}

fn layout_text_with_builder(
    text: &str,
    builder: super::shaping::LayoutWithoutLineBreaksBuilder,
    options: LayoutOptions,
) -> Layout {
    layout_text_in_context(&mut test_font_context(), text, &builder, options)
}

fn layout_text_in_context(
    font_ctx: &mut FontContext,
    text: &str,
    builder: &super::shaping::LayoutWithoutLineBreaksBuilder,
    options: LayoutOptions,
) -> Layout {
    let paragraphs = create_text_paragraphs(
        builder,
        font_ctx,
        PlainOrStyledText::Plain(text.into()),
        Color::default(),
    );
    layout(builder, font_ctx, paragraphs, ScaleFactor::new(1.0), options, None)
}

fn layout_text(text: &str) -> Layout {
    layout_text_with_options(text, LayoutOptions::default())
}

#[test]
fn progressive_highlight_measures_shaped_advance_without_relayout() {
    let text = "office";
    let layout = layout_text(text);
    let band = PhysicalLength::new(f32::NEG_INFINITY)..PhysicalLength::new(f32::INFINITY);
    let width = |progress| {
        layout
            .progressive_geometry(0..text.len(), progress, &band, |x| x)
            .backgrounds()
            .map(|rect| rect.width())
            .sum::<f32>()
    };
    let full = width(1.0);
    assert!(full > 0.0);
    assert_eq!(width(0.0), 0.0);
    assert!((width(0.25) - full * 0.25).abs() < 0.01);
    assert!((width(0.75) - full * 0.75).abs() < 0.01);
    assert_eq!(width(f32::NAN), 0.0);
    assert!((width(2.0) - full).abs() < 0.01);
}

#[test]
fn paint_effects_follow_wrapped_advance_and_preserve_geometry() {
    let text = "office followed by a sustained phrase";
    let layout = layout_text_with_builder(
        text,
        super::shaping::wrap_builder_for_tests(),
        LayoutOptions { max_width: Some(LogicalLength::new(65.0)), ..Default::default() },
    );
    let sweep = |progress| crate::item_rendering::TextSweep {
        range: 0..text.len(),
        progress,
        foreground: Color::from_rgb_u8(255, 255, 255).into(),
        softness: 8.0,
        lift: 3.0,
        direct_motion: false,
        cell_transforms: Default::default(),
        flow_motion: None,
        glow: 4.0,
        moving_bloom: false,
        glow_strength: 0.5,
        scale: 1.0,
        opacity: 1.0,
    };
    let mut previous = 0.0;
    let original_height = layout.paragraphs[0].layout.height();
    for progress in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let effects = layout.paint_effects(
            &sweep(progress),
            LogicalSize::new(65.0, 500.0),
            ScaleFactor::new(1.0),
        );
        assert!(effects.spans.len() > 1);
        let full: f32 = effects.spans.iter().map(|s| s.rect.width()).sum();
        let lit: f32 = effects.spans.iter().map(|s| s.rect.width() * s.progress).sum();
        assert!((lit - full * progress).abs() < 0.01);
        assert!(lit >= previous);
        previous = lit;
        assert_eq!(layout.paragraphs[0].layout.height(), original_height);
    }
}

#[test]
fn paint_effects_keep_bidi_direction_and_completed_prefix() {
    let text = "prefix العربية suffix";
    let layout = layout_text(text);
    let sweep = crate::item_rendering::TextSweep {
        range: 7..21,
        progress: 0.5,
        foreground: Color::from_rgb_u8(255, 255, 255).into(),
        softness: 8.0,
        lift: 3.0,
        direct_motion: true,
        cell_transforms: Default::default(),
        flow_motion: None,
        glow: 4.0,
        moving_bloom: false,
        glow_strength: 1.0,
        scale: 1.0,
        opacity: 1.0,
    };
    let effects =
        layout.paint_effects(&sweep, LogicalSize::new(500.0, 100.0), ScaleFactor::new(1.5));
    assert!(effects.spans.iter().any(|s| s.active && s.rtl));
    assert!(effects.spans.iter().any(|s| !s.active && s.progress == 1.0));
    assert_eq!(effects.lift, 4.5);
    assert!(effects.direct_motion);
    assert_eq!(effects.glow, 6.0);
    assert_eq!(effects.glow_strength, 1.0);
}

#[test]
fn cell_geometry_reuses_shaped_runs_until_geometry_changes() {
    let layout = layout_text("AB e\u{301} العربية 한글");
    let paragraph = &layout.paragraphs[0];
    let line = paragraph.layout.lines().next().unwrap();
    let first = paragraph.paint_geometry_for_line(&line, 0, PhysicalLength::new(0.0))[0].clone();
    let second = paragraph.paint_geometry_for_line(&line, 0, PhysicalLength::new(0.0))[0].clone();
    assert!(alloc::rc::Rc::ptr_eq(&first, &second));
    let shifted = paragraph.paint_geometry_for_line(&line, 0, PhysicalLength::new(5.0))[0].clone();
    assert!(!alloc::rc::Rc::ptr_eq(&first, &shifted));
    assert_eq!(first[0].source, shifted[0].source);
    assert_eq!(first[0].pivot_x, shifted[0].pivot_x);
    assert!((shifted[0].y - first[0].y - 5.0).abs() < 0.001);
}

#[test]
fn paint_effects_keep_ligature_and_combining_sources_together() {
    let text = "office café";
    // Inter doesn't enable the standard fi ligatures in this fixture.
    // Use the repository's screenshot font, without loading system fonts.
    let mut context = test_font_context();
    let data = include_bytes!("../../../../tests/screenshots/fonts/NotoSans-Regular.ttf");
    let families =
        context.inner.collection.register_fonts(fontique::Blob::new(Arc::new(data)), None);
    context.inner.collection.set_generic_families(
        fontique::GenericFamily::SansSerif,
        families.iter().map(|(id, _)| *id),
    );
    let layout = layout_text_in_context(
        &mut context,
        text,
        &super::shaping::plain_builder_for_tests(),
        LayoutOptions::default(),
    );
    for line in layout.paragraphs[0].layout.lines() {
        let ranges = TextParagraph::glyph_source_ranges(&line);
        assert_eq!(
            ranges.len(),
            line.runs()
                .flat_map(|r| r.visual_clusters())
                .map(|c| c.glyphs().count())
                .sum::<usize>()
        );
        assert!(ranges.iter().all(|r| text.get(r.clone()).is_some()));
        let accent_start = text.find("é").unwrap();
        assert!(
            ranges.iter().any(|r| r.start <= accent_start && r.end >= accent_start + "é".len()),
            "combining marks must retain their base source identity"
        );
        assert!(
            ranges.iter().any(|r| &text[r.clone()] == "ffi" || &text[r.clone()] == "fi"),
            "ligature glyphs must retain the full source range, including continuations: {ranges:?}"
        );
    }
}

#[test]
fn progressive_highlight_wraps_and_keeps_offscreen_progress() {
    let text = "averylongwordthatwrapsacrossseverallines";
    let layout = layout_text_with_builder(
        text,
        super::shaping::wrap_builder_for_tests(),
        LayoutOptions { max_width: Some(LogicalLength::new(45.0)), ..Default::default() },
    );
    let all = PhysicalLength::new(f32::NEG_INFINITY)..PhysicalLength::new(f32::INFINITY);
    let spans = layout.progressive_geometry(0..text.len(), 0.5, &all, |x| x);
    let full = layout.progressive_geometry(0..text.len(), 1.0, &all, |x| x);
    assert!(full.0.len() >= 3, "fixture must wrap");
    let width =
        |spans: &selection::SelectionSpans| spans.backgrounds().map(|r| r.width()).sum::<f32>();
    assert!((width(&spans) - width(&full) * 0.5).abs() < 0.01);
    let band = PhysicalLength::new(20.0)..PhysicalLength::new(35.0);
    let clipped = layout.progressive_geometry(0..text.len(), 0.5, &band, |x| x);
    let expected =
        spans.backgrounds().filter(|r| r.max_y() >= 20.0 && r.min_y() <= 35.0).collect::<Vec<_>>();
    assert_eq!(clipped.backgrounds().collect::<Vec<_>>(), expected);
}

#[test]
fn progressive_highlight_follows_rtl_and_preserves_prefixes() {
    let text = "אבגדה";
    let layout = layout_text(text);
    let band = PhysicalLength::new(f32::NEG_INFINITY)..PhysicalLength::new(f32::INFINITY);
    let full = layout.progressive_geometry(0..text.len(), 1.0, &band, |x| x);
    let half = layout.progressive_geometry(0..text.len(), 0.5, &band, |x| x);
    let right = |spans: &selection::SelectionSpans| {
        spans.backgrounds().map(|r| r.max_x()).fold(0.0, f32::max)
    };
    assert!(!half.is_empty());
    assert!((right(&half) - right(&full)).abs() < 0.01, "RTL must begin on the right");
    let text = "first second";
    let layout = layout_text(text);
    let before = layout.progressive_geometry(6..text.len(), 0.0, &band, |x| x);
    let expected = layout.selection_geometry(0..6, &band, |x| x);
    assert_eq!(
        before.backgrounds().collect::<Vec<_>>(),
        expected.backgrounds().collect::<Vec<_>>()
    );
    for text in ["abcאבגdef", "සිංහල", "हिन्दी", "日本語", "العربية"]
    {
        let layout = layout_text(text);
        let full = layout.progressive_geometry(0..text.len(), 1.0, &band, |x| x);
        let partial = layout.progressive_geometry(0..text.len(), 0.3, &band, |x| x);
        let width =
            |spans: &selection::SelectionSpans| spans.backgrounds().map(|r| r.width()).sum::<f32>();
        assert!((width(&partial) - width(&full) * 0.3).abs() < 0.01, "{text}");
    }
}

#[test]
fn progressive_highlight_validates_utf8_and_empty_ranges() {
    use crate::item_rendering::RenderText;
    let text = alloc::boxed::Box::pin(crate::items::ComplexText::default());
    text.text.set("සිංහල".into());
    text.highlight_start.set(1);
    text.highlight_end.set(4);
    assert!(text.as_ref().sweep().is_none());
    text.highlight_start.set(0);
    text.highlight_end.set("සිංහල".len() as i32);
    text.highlight_progress.set(f32::INFINITY);
    assert_eq!(text.as_ref().sweep().unwrap().progress, 0.0);
    text.highlight_start.set(-1);
    assert!(text.as_ref().sweep().is_none());
}

#[test]
fn paint_effects_are_opt_in_and_reject_nonfinite_parameters() {
    use crate::item_rendering::RenderText;
    let text = alloc::boxed::Box::pin(crate::items::ComplexText::default());
    text.text.set("fixture".into());
    text.highlight_end.set(7);
    let neutral = text.as_ref().sweep().unwrap();
    assert_eq!(neutral.opacity, 1.0);
    assert_eq!(
        (neutral.softness, neutral.lift, neutral.glow, neutral.glow_strength, neutral.scale),
        (0.0, 0.0, 0.0, 0.0, 1.0)
    );
    text.highlight_softness.set(LogicalLength::new(f32::NAN));
    text.highlight_lift.set(LogicalLength::new(f32::INFINITY));
    text.highlight_glow.set(LogicalLength::new(-2.0));
    text.highlight_glow_strength.set(f32::NAN);
    text.highlight_scale.set(f32::INFINITY);
    text.highlight_fade.set(f32::NAN);
    text.text_blur.set(LogicalLength::new(f32::NAN));
    let invalid = text.as_ref().sweep().unwrap();
    assert_eq!(invalid.opacity, 1.0);
    assert_eq!(
        (invalid.softness, invalid.lift, invalid.glow, invalid.glow_strength, invalid.scale),
        (0.0, 0.0, 0.0, 0.0, 1.0)
    );
    assert_eq!(text.as_ref().blur_radius().get(), 0.0);
    text.highlight_glow.set(LogicalLength::new(100000.0));
    text.text_blur.set(LogicalLength::new(100000.0));
    assert_eq!(text.as_ref().sweep().unwrap().glow, 32.0);
    assert_eq!(text.as_ref().blur_radius().get(), 32.0);
    text.highlight_fade.set(4.0);
    assert_eq!(text.as_ref().sweep().unwrap().opacity, 0.0);
}

#[test]
fn paint_viewport_mask_is_bounded_and_disabled_by_default() {
    use crate::item_rendering::RenderText;
    let text = alloc::boxed::Box::pin(crate::items::ComplexText::default());
    assert!(text.as_ref().viewport_mask().is_none());
    text.text_mask_height.set(LogicalLength::new(120.0));
    text.font_size.set(LogicalLength::new(24.0));
    assert!(
        text.as_ref().paint_padding().get() >= 24.0,
        "mask layers must preserve glyph overhang"
    );
    text.text_mask_y.set(LogicalLength::new(-20.0));
    text.text_mask_feather.set(LogicalLength::new(12.0));
    let mask = text.as_ref().viewport_mask().unwrap();
    assert_eq!((mask.y, mask.height, mask.feather), (-20.0, 120.0, 12.0));
    text.text_mask_feather.set(LogicalLength::new(1000.0));
    assert_eq!(text.as_ref().viewport_mask().unwrap().feather, 60.0);
    text.text_mask_height.set(LogicalLength::new(f32::INFINITY));
    assert!(text.as_ref().viewport_mask().is_none());
    text.text_mask_height.set(LogicalLength::new(20000.0));
    assert_eq!(text.as_ref().viewport_mask().unwrap().height, 16384.0);
    text.text_mask_y.set(LogicalLength::new(f32::NAN));
    assert!(text.as_ref().viewport_mask().is_none());
}

fn visual_line_count(text: &str) -> usize {
    layout_text(text).paragraphs.iter().map(|p| p.layout.lines().len()).sum()
}

#[test]
fn styled_text_across_a_line_break_shapes() {
    // The shaper slices the text with the spans it is given, so a span that starts inside a
    // character panics there (#13548). The style opens at byte 5 of the first paragraph, which
    // in the second one falls inside its third character.
    let text = crate::styled_text::StyledText::from_markdown(
        "\u{44f}\u{44f} **a\n\u{44f}\u{44f}\u{44f}**",
    )
    .unwrap();
    let paragraphs = create_text_paragraphs(
        &super::shaping::plain_builder_for_tests(),
        &mut test_font_context(),
        PlainOrStyledText::Styled(text),
        Color::default(),
    );
    assert_eq!(paragraphs.len(), 2);
}

#[test]
fn bidi_selection_spans_are_ascending_in_x() {
    // The segment walk in `draw_glyph_run_with_selection` steps through a line's spans left to
    // right, so they have to arrive ascending in x. A bidi line is where that could plausibly
    // break: a logically contiguous selection reaching into an RTL run maps to several
    // disjoint visual rects, and the second one can be the *leftmost* on screen.
    let text = "abc\u{5d0}\u{5d1}\u{5d2}def";
    let layout = layout_text(text);
    let mut saw_line_with_several_spans = false;
    for start in [0, 2, 3, 4] {
        for end in [4, 6, 8, text.len()] {
            if start >= end {
                continue;
            }
            let spans = layout.selection_geometry(
                start..end,
                &(PhysicalLength::new(f32::NEG_INFINITY)..PhysicalLength::new(f32::INFINITY)),
                f32::round,
            );
            saw_line_with_several_spans |= spans.0.len() > 1;
            for [left, right] in spans.0.array_windows() {
                if (left.paragraph, left.line) != (right.paragraph, right.line) {
                    continue;
                }
                assert!(
                    left.x().start <= right.x().start,
                    "spans of {start}..{end} are out of order: {:?} before {:?}",
                    left.x(),
                    right.x()
                );
            }
        }
    }
    // Otherwise the ranges above stopped producing a split line and this proves nothing.
    assert!(saw_line_with_several_spans, "expected a bidi selection to split into spans");
}

#[test]
fn test_text_line_height_matches_shaped_single_line() {
    for (pixel_size, line_height_factor) in [(12.0, None), (25.5, None), (12.0, Some(1.5))] {
        let font_request =
            FontRequest { pixel_size: Some(LogicalLength::new(pixel_size)), ..Default::default() };
        let builder = super::shaping::LayoutWithoutLineBreaksBuilder::new(
            Some(font_request.clone()),
            line_height_factor,
            TextWrap::NoWrap,
            None,
            ScaleFactor::new(1.0),
        );
        let shaped = layout_text_with_builder("Hello world", builder, LayoutOptions::default());
        let fast =
            text_line_height(&mut test_font_context(), &font_request, line_height_factor).unwrap();
        assert!(
            (shaped.height.get() - fast.get()).abs() < 0.01,
            "shaped {} != estimated {} (size {pixel_size}, factor {line_height_factor:?})",
            shaped.height.get(),
            fast.get(),
        );
    }
}

#[test]
fn test_crlf_line_count() {
    assert_eq!(visual_line_count("hello\r\nworld"), visual_line_count("hello\nworld"));
    assert_eq!(visual_line_count("hello\r\nworld"), 2);
}

#[test]
fn test_cursor_between_cr_and_lf() {
    // The cursor can land between the '\r' and the '\n' (e.g. moving left from the start of
    // the next line); it draws at the end of the preceding paragraph, like on the '\r'.
    let layout = layout_text("hello\r\nworld");
    let cursor_width = PhysicalLength::new(1.0);
    let downstream = crate::items::TextCursorAffinity::NextCharacter;
    assert_eq!(
        layout.cursor_rect_for_byte_offset(6, downstream, cursor_width),
        layout.cursor_rect_for_byte_offset(5, downstream, cursor_width)
    );
    assert_ne!(
        layout.cursor_rect_for_byte_offset(6, downstream, cursor_width),
        layout.cursor_rect_for_byte_offset(0, downstream, cursor_width)
    );
}

#[test]
fn test_cursor_affinity_at_soft_line_break() {
    use crate::items::TextCursorAffinity;

    // Wraps before "wrapping", whose offset is both the end of line 1 and the start of line 2.
    let text = "When the amount of lines - due to wrapping and number of paragraphs";
    let layout = layout_text_with_builder(
        text,
        super::shaping::wrap_builder_for_tests(),
        LayoutOptions { max_width: Some(LogicalLength::new(200.)), ..Default::default() },
    );
    let break_offset = text.find("wrapping").unwrap();
    let line_of = |y: f32| {
        (y / layout.paragraphs[0].layout.lines().next().unwrap().metrics().line_height) as i32
    };

    // Hit-testing past the end of line 1 reports the break offset, upstream.
    let (offset, affinity) = layout.byte_offset_from_point(PhysicalPoint::new(1000., 1.));
    assert_eq!(offset, break_offset);
    assert_eq!(affinity, TextCursorAffinity::PreviousCharacter);

    // The two affinities of that offset resolve to its two visual positions.
    let cursor_width = PhysicalLength::new(1.0);
    let upstream = layout.cursor_rect_for_byte_offset(
        break_offset,
        TextCursorAffinity::PreviousCharacter,
        cursor_width,
    );
    let downstream = layout.cursor_rect_for_byte_offset(
        break_offset,
        TextCursorAffinity::NextCharacter,
        cursor_width,
    );
    assert_eq!(line_of(upstream.origin.y), 0);
    assert_eq!(line_of(downstream.origin.y), 1);
    assert!(upstream.origin.x > downstream.origin.x);
}

#[test]
fn test_paragraph_ranges() {
    assert_eq!(paragraphs(""), [""]);
    assert_eq!(paragraphs("hello"), ["hello"]);
    assert_eq!(paragraphs("hello\nworld"), ["hello", "world"]);
    assert_eq!(paragraphs("hello\n"), ["hello", ""]);
    assert_eq!(paragraphs("\n\n"), ["", "", ""]);
}

#[test]
fn test_paragraph_ranges_crlf() {
    assert_eq!(paragraphs("hello\r\nworld"), ["hello", "world"]);
    assert_eq!(paragraphs("hello\r\n"), ["hello", ""]);
    assert_eq!(paragraphs("\r\n\r\n"), ["", "", ""]);
    assert_eq!(paragraphs("a\r\n\nb"), ["a", "", "b"]);
    // A lone CR stays in the paragraph; parley breaks the line there.
    assert_eq!(paragraphs("hello\rworld"), ["hello\rworld"]);
}

fn layout_with_max_lines(text: &str, max_lines: usize) -> Layout {
    layout_text_with_options(
        text,
        LayoutOptions { max_lines: Some(max_lines), ..LayoutOptions::default() },
    )
}

#[test]
fn test_max_lines_cut_across_paragraphs() {
    // Three paragraphs with one line each; the limit lands on the paragraph boundary.
    let layout = layout_with_max_lines("a\nb\nc", 2);
    assert_eq!(layout.line_limit_cut, Some((1, 0)));
    assert_eq!(layout.visible_paragraphs().len(), 2);

    // Empty paragraphs still synthesize a line that counts towards the limit.
    let layout = layout_with_max_lines("a\n\nb", 2);
    assert_eq!(layout.line_limit_cut, Some((1, 0)));
}

#[test]
fn test_max_lines_cut_within_paragraph() {
    // A lone CR breaks lines within a single paragraph, so the limit lands mid-paragraph.
    let layout = layout_with_max_lines("a\rb\rc", 2);
    assert_eq!(layout.line_limit_cut, Some((0, 1)));
    assert_eq!(layout.visible_paragraphs().len(), 1);
}

#[test]
fn test_max_lines_no_cut_when_all_lines_fit() {
    // The limit only cuts when lines are actually dropped, and layout results (notably the
    // height) are unchanged when it doesn't.
    let unlimited = layout_text("a\nb\nc");
    for max_lines in [3, 4] {
        let layout = layout_with_max_lines("a\nb\nc", max_lines);
        assert_eq!(layout.line_limit_cut, None);
        assert_eq!(layout.visible_paragraphs().len(), 3);
        assert_eq!(layout.height, unlimited.height);
    }
}

#[test]
fn test_max_lines_caps_preferred_width() {
    // The cut lands mid-paragraph (a lone CR breaks lines within one paragraph); the
    // dropped, longer line must not count towards the preferred width, so the layout is
    // exactly as wide as the kept line alone.
    let limited = layout_with_max_lines("ab\rlonger", 1);
    assert_eq!(limited.line_limit_cut, Some((0, 0)));
    assert!(limited.max_width < layout_text("ab\rlonger").max_width);
    assert_eq!(limited.max_width, layout_text("ab").max_width);

    // The per-line width formula used for the cut paragraph mirrors parley's `full_width`;
    // pin the equivalence so a change in parley's formula doesn't silently diverge.
    let unlimited = layout_text("ab\rlonger");
    let per_line_max = unlimited.paragraphs[0]
        .layout
        .lines()
        .map(|line| {
            let metrics = line.metrics();
            metrics.inline_min_coord + metrics.advance
        })
        .fold(0.0f32, f32::max);
    assert_eq!(per_line_max, unlimited.paragraphs[0].layout.full_width());
}

#[test]
fn test_max_lines_below_line_limit() {
    let limited = layout_with_max_lines("a\nb\nc", 2);
    // Within the visible text: hit-testing stays active.
    assert!(!limited.below_line_limit(PhysicalLength::zero()));
    assert!(!limited.below_line_limit(limited.height - PhysicalLength::new(1.0)));
    // At and below the bottom of the last kept line: dropped-line territory.
    assert!(limited.below_line_limit(limited.height));
    assert!(limited.below_line_limit(limited.height + PhysicalLength::new(100.0)));

    // Without an active cut nothing is below the limit, no matter the y.
    let unlimited = layout_text("a\nb\nc");
    assert!(!unlimited.below_line_limit(unlimited.height + PhysicalLength::new(100.0)));

    // paragraph_by_y honors the guard, so no hit-testing consumer sees dropped lines.
    assert!(limited.paragraph_by_y(limited.height).is_none());
    assert!(limited.paragraph_by_y(PhysicalLength::zero()).is_some());
}

#[test]
fn test_max_lines_caps_height() {
    let unlimited = layout_text("a\nb\nc");
    let limited = layout_with_max_lines("a\nb\nc", 1);
    assert!(limited.height < unlimited.height);
    assert!(limited.height > PhysicalLength::zero());
    // The capped height matches the bottom of the last kept line.
    let first_line_bottom = PhysicalLength::new(
        limited.paragraphs[0].layout.lines().next().unwrap().metrics().block_max_coord,
    );
    assert_eq!(limited.height, first_line_bottom);
}

type XRange = (f32, f32);

/// Lays out `text` on one line, elided to `width`, and returns the kept glyph x ranges and
/// the ellipsis x range of each run on that line.
fn elided_line(
    font_ctx: &mut FontContext,
    text: &str,
    width: f32,
    force_elision: bool,
) -> Vec<(Vec<XRange>, Option<XRange>)> {
    let layout = layout_text_in_context(
        font_ctx,
        text,
        &super::shaping::plain_builder_for_tests(),
        LayoutOptions {
            max_width: Some(LogicalLength::new(width)),
            text_overflow: TextOverflow::Elide,
            ..Default::default()
        },
    );
    let paragraph = &layout.paragraphs[0];
    let line = paragraph.layout.lines().next().unwrap();
    let elision = layout.line_elision(&line, paragraph.layout.is_rtl(), force_elision);
    let x_range = |glyph: parley::layout::Glyph| (glyph.x, glyph.x + glyph.advance);
    line.items()
        .filter_map(|item| match item {
            parley::PositionedLayoutItem::GlyphRun(run) => Some(run),
            _ => None,
        })
        .enumerate()
        .map(|(index, run)| match &elision {
            Some(elision) => (
                elision.glyphs(&run).map(x_range).collect(),
                elision.ellipsis_for_run(index).map(|(glyph, ..)| x_range(glyph)),
            ),
            None => (run.positioned_glyphs().map(x_range).collect(), None),
        })
        .collect()
}

/// Asserts that the line of `runs` has one ellipsis, within `width`, and no kept glyph under it.
fn assert_one_ellipsis_in_box(runs: &[(Vec<XRange>, Option<XRange>)], width: f32, context: &str) {
    let ellipses: Vec<_> = runs.iter().filter_map(|(_, ellipsis)| *ellipsis).collect();
    assert_eq!(ellipses.len(), 1, "expected one ellipsis, {context}");
    let (ellipsis_start, ellipsis_end) = ellipses[0];
    assert!(
        ellipsis_start >= -0.01 && ellipsis_end <= width + 0.01,
        "ellipsis at {ellipsis_start}..{ellipsis_end} outside the box, {context}"
    );
    let glyphs: Vec<_> = runs.iter().flat_map(|(glyphs, _)| glyphs).collect();
    assert!(
        glyphs
            .iter()
            .all(|&&(start, end)| end <= ellipsis_start + 0.01 || start >= ellipsis_end - 0.01),
        "glyphs under the ellipsis at {ellipsis_start}..{ellipsis_end}, {context}: {glyphs:?}"
    );
}

#[test]
fn test_elide_left_to_right_line() {
    let runs = elided_line(&mut test_font_context(), &"abc ".repeat(20), 100., false);
    let (glyphs, ellipsis) = &runs[0];
    let (ellipsis_start, ellipsis_end) = ellipsis.expect("the line overflows");
    assert!(ellipsis_end <= 100.);
    assert!(!glyphs.is_empty());
    assert!(glyphs.iter().all(|&(start, end)| start >= 0. && end <= ellipsis_start));
}

#[test]
fn test_elide_right_to_left_line() {
    // An overflowing right-to-left line spills out on the left, so it's cut off there (#14434).
    // The right-to-left mark makes a paragraph of Latin text right-to-left, like a file name that
    // starts with Arabic and ends in ".docx". The test font has no Hebrew, so those glyphs are
    // missing-glyph boxes, which still have an advance.
    let font_ctx = &mut test_font_context();
    for text in
        ["\u{5d0}\u{5d1}\u{5d2} ".repeat(20), alloc::format!("\u{200f}{}", "abc ".repeat(20))]
    {
        let runs = elided_line(font_ctx, &text, 100., false);
        let ellipses: Vec<_> = runs.iter().filter_map(|(_, ellipsis)| *ellipsis).collect();
        assert_eq!(ellipses.len(), 1, "expected one ellipsis on the line of {text:?}");
        let (ellipsis_start, ellipsis_end) = ellipses[0];
        assert!(ellipsis_start >= 0.);
        let glyphs: Vec<_> = runs.iter().flat_map(|(glyphs, _)| glyphs).collect();
        assert!(!glyphs.is_empty());
        assert!(
            glyphs.iter().all(|&&(start, end)| start >= ellipsis_end - 0.01 && end <= 100.01),
            "glyphs outside the box or under the ellipsis: {glyphs:?}"
        );
        let left = glyphs.iter().map(|&&(start, _)| start).fold(f32::MAX, f32::min);
        assert!(
            left - ellipsis_end < 0.01,
            "the ellipsis ends at {ellipsis_end}, not at the first kept glyph at {left}"
        );
        let max_advance = glyphs.iter().map(|&&(start, end)| end - start).fold(0., f32::max);
        assert!(
            ellipsis_start < max_advance + 0.01,
            "more than one glyph was cut before the ellipsis at {ellipsis_start}"
        );
        let right = glyphs.iter().map(|&&(_, end)| end).fold(f32::MIN, f32::max);
        assert!(right > 99., "the kept text of {text:?} ends at {right}, not at the right edge");
    }
}

#[test]
fn test_elide_right_to_left_line_that_fits() {
    // parley hangs the trailing space past the left edge, which isn't an overflow.
    let runs = elided_line(&mut test_font_context(), "\u{5d0}\u{5d1}\u{5d2} ", 100., false);
    assert!(runs.iter().all(|(_, ellipsis)| ellipsis.is_none()));
    assert_eq!(runs.iter().map(|(glyphs, _)| glyphs.len()).sum::<usize>(), 4);
}

#[test]
fn test_elide_line_of_several_runs() {
    // Uppercase words stand in for right-to-left text: right-to-left marks lay them out from
    // right to left, one glyph run per word, and an isolate holds them in a left-to-right
    // paragraph. The line is cut once, wherever that falls, even when the overflowing run ends
    // closer to the box edge than the ellipsis is wide, which put the ellipsis partly outside the
    // box.
    let font_ctx = &mut test_font_context();
    for text in [
        "\u{200f}ALPHA\u{200f} BETA\u{200f} gamma delta\u{200f} EPSILON\u{200f} ZETA",
        "alpha beta \u{2067}GAMMA\u{200f} DELTA\u{2069} epsilon zeta",
    ] {
        assert!(
            elided_line(font_ctx, text, 1000., false).len() > 1,
            "{text:?} lays out as one run"
        );
        for width in [40., 70., 105.] {
            assert_one_ellipsis_in_box(
                &elided_line(font_ctx, text, width, false),
                width,
                &alloc::format!("{text:?} at {width}px"),
            );
        }
    }
}

#[test]
fn test_elide_vertically_truncated_line_of_several_runs() {
    // A line that fits but whose lines below were dropped gets one ellipsis, not one per run.
    let font_ctx = &mut test_font_context();
    for (text, is_rtl) in [
        ("\u{200f}ONE\u{200f} TWO\u{200f} three four", true),
        ("one two \u{2067}THREE\u{200f} FOUR\u{2069}", false),
    ] {
        let runs = elided_line(font_ctx, text, 200., true);
        assert!(runs.len() > 1, "{text:?} lays out as one run");
        assert_one_ellipsis_in_box(&runs, 200., &alloc::format!("{text:?}"));
        let (ellipsis_start, ellipsis_end) =
            runs.iter().find_map(|(_, ellipsis)| *ellipsis).unwrap();
        let glyphs: Vec<_> = runs.iter().flat_map(|(glyphs, _)| glyphs).copied().collect();
        if is_rtl {
            let left = glyphs.iter().map(|&(start, _)| start).fold(f32::MAX, f32::min);
            assert!((left - ellipsis_end).abs() < 0.01, "ellipsis not next to the text");
        } else {
            let right = glyphs.iter().map(|&(_, end)| end).fold(f32::MIN, f32::max);
            assert!((right - ellipsis_start).abs() < 0.01, "ellipsis not next to the text");
        }
    }
}

#[test]
fn test_control_glyphs() {
    // Fonts have no glyph for a tab, which rendered as a missing-glyph box (#10177)
    let cases: [(&str, &[bool]); 3] = [
        ("ab", &[]),
        ("ab\tc\u{7}", &[false, false, true, false, true]),
        // A right-to-left paragraph is laid out in reverse.
        ("\u{5d0}\t\u{5d1}\u{5d2}", &[false, false, true, false]),
    ];
    for (text, expected) in cases {
        let layout = layout_text(text);
        let paragraph = &layout.paragraphs[0];
        let line = paragraph.layout.lines().next().unwrap();
        assert_eq!(paragraph.control_glyphs(&line), expected, "{text:?}");
    }

    let layout = layout_text("ab\tc\u{7}");
    let paragraph = &layout.paragraphs[0];
    let line = paragraph.layout.lines().next().unwrap();
    let missing_glyphs = line
        .items()
        .filter_map(|item| match item {
            parley::PositionedLayoutItem::GlyphRun(run) => Some(run),
            _ => None,
        })
        .flat_map(|run| run.glyphs().map(|glyph| glyph.id == 0).collect::<Vec<_>>())
        .collect::<Vec<_>>();
    assert_eq!(missing_glyphs, paragraph.control_glyphs(&line));
}
