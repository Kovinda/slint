// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use super::*;
use i_slint_core::lengths::LogicalLength;
use skia_safe::Paint;

#[derive(Default)]
pub(crate) struct Buffers {
    pub(super) artwork: super::artwork::ArtworkCache,
    pub(super) field: Option<Box<super::artwork_mesh::FieldCache>>,
    viewport: Option<skia_safe::Surface>,
    sharp: Option<skia_safe::Surface>,
}

impl SkiaItemRenderer<'_> {
    // Keep normal item traversal for clipping, shaped text, and binding dependencies.
    // Paint every visible caption into the same transparent viewport.
    pub(super) fn draw_lyrics_scene(
        &mut self,
        layer: Pin<&Layer>,
        rc: &ItemRc,
        size: LogicalSize,
    ) -> bool {
        let scale = self.scale_factor.get();
        let w = size.width * scale;
        let h = size.height * scale;
        if !(w > 0. && h > 0. && w.ceil() * h.ceil() <= 4_194_304.) {
            return false;
        }
        let dimensions = (w.ceil() as i32, h.ceil() as i32);
        let target = self.lyrics_targets.get_or_update_cache_entry(rc, Default::default);
        let mut buffers = target.borrow_mut();
        let Buffers { viewport: slot, sharp, .. } = &mut *buffers;
        if slot.as_ref().is_none_or(|s| (s.width(), s.height()) != dimensions) {
            let info = skia_safe::ImageInfo::new_n32_premul(dimensions, None);
            *slot = self.canvas.new_surface(&info, None);
        }
        let Some(surface) = slot.as_mut() else { return false };
        if let Some(window_surface) = self.surface {
            window_surface.mark_lyrics_frame();
        }
        let canvas = surface.canvas();
        canvas.clear(skia_safe::Color::TRANSPARENT);
        let mut scene = SkiaItemRenderer::new(
            canvas,
            self.window,
            self.surface,
            self.image_cache,
            self.layer_cache,
            self.lyrics_targets,
            self.shader_programs,
            self.path_cache,
            self.text_layout_cache,
            self.box_shadow_cache,
        );
        scene.lyrics_scene = true;
        scene.lyric_field = self.lyric_field.as_ref().map(|f| f.mapped(self.canvas));
        scene.sharp_tile = sharp.take();
        i_slint_core::item_rendering::render_item_children(
            &mut scene,
            rc.item_tree(),
            rc.index() as isize,
            &WindowInner::from_pub(self.window).window_adapter(),
        );
        *sharp = scene.sharp_tile.take();
        let top = (layer.fade_top_depth().get() * scale).clamp(0., h / 2.);
        let bottom = (layer.fade_bottom_depth().get() * scale).clamp(0., h / 2.);
        if top > 0. || bottom > 0. {
            let clear = skia_safe::Color::TRANSPARENT;
            let solid = skia_safe::Color::WHITE;
            let colors: [skia_safe::Color4f; 4] = [
                if top > 0. { clear } else { solid }.into(),
                solid.into(),
                solid.into(),
                if bottom > 0. { clear } else { solid }.into(),
            ];
            let positions = [0., top / h, 1. - bottom / h, 1.];
            let stops =
                skia_safe::gradient::Colors::new(&colors, Some(&positions), TileMode::Clamp, None);
            let gradient = skia_safe::gradient::Gradient::new(
                stops,
                skia_safe::gradient::Interpolation::default(),
            );
            if let Some(shader) = skia_safe::gradient::shaders::linear_gradient(
                (skia_safe::Point::default(), skia_safe::Point::new(0., h)),
                &gradient,
                None,
            ) {
                let mut mask = Paint::default();
                mask.set_shader(shader).set_blend_mode(skia_safe::BlendMode::DstIn);
                canvas.draw_paint(&mask);
            }
        }
        self.canvas.draw_image_with_sampling_options(
            surface.image_snapshot(),
            (0., 0.),
            skia_safe::FilterMode::Linear,
            self.default_paint().as_ref(),
        );
        true
    }

    // Resolve sharp ink at exactly two samples per device axis. Include the
    // fractional offset in the glyph transform, not a second image resampling.
    fn draw_sharp(&mut self, text: Pin<&dyn RenderText>, rc: &ItemRc, size: LogicalSize) -> bool {
        let matrix = self.canvas.local_to_device_as_3x3();
        let zoom = matrix.scale_x();
        if !(0.5..=2.).contains(&zoom)
            || zoom != matrix.scale_y()
            || matrix.skew_x() != 0.
            || matrix.skew_y() != 0.
        {
            return false;
        }
        let offset = matrix.map_point(skia_safe::Point::default());
        let scale = self.scale_factor.get();
        let pad = (text.paint_padding().get() * scale * zoom).ceil() + 2.;
        let x = pad + offset.x - offset.x.floor();
        let y = pad + offset.y - offset.y.floor();
        let w = (size.width * scale * zoom + pad * 2. + 2.).ceil() * 2.;
        let h = (size.height * scale * zoom + pad * 2. + 2.).ceil() * 2.;
        if !(w * h <= 1_048_576.) {
            return false;
        }
        let (mut width, mut height) = (w as i32, h as i32);
        if let Some(tile) = self.sharp_tile.as_ref() {
            if width.max(tile.width()).saturating_mul(height.max(tile.height())) <= 1_048_576 {
                width = width.max(tile.width());
                height = height.max(tile.height());
            }
        }
        if self.sharp_tile.as_ref().is_none_or(|s| s.width() != width || s.height() != height) {
            let info = skia_safe::ImageInfo::new_n32_premul((width, height), None);
            self.sharp_tile = self.canvas.new_surface(&info, None);
        }
        let Some(tile) = self.sharp_tile.as_mut() else { return false };
        let canvas = tile.canvas();
        canvas.clear(skia_safe::Color::TRANSPARENT);
        let state = canvas.save();
        canvas.translate((2. * x, 2. * y));
        canvas.scale((zoom * 2., zoom * 2.));
        let mut ink = SkiaItemRenderer::new(
            canvas,
            self.window,
            self.surface,
            self.image_cache,
            self.layer_cache,
            self.lyrics_targets,
            self.shader_programs,
            self.path_cache,
            self.text_layout_cache,
            self.box_shadow_cache,
        );
        ink.lyrics_scene = true;
        sharedparley::draw_text(&mut ink, text, Some(rc), size, Some(self.text_layout_cache));
        canvas.restore_to_count(state);
        // Bloom uses the same shaped positions but doesn't filter the sharp ink.
        ink.text_bloom.finish(self.canvas);
        let state = self.canvas.save();
        self.canvas.scale((0.5 / zoom, 0.5 / zoom));
        self.canvas.draw_image_with_sampling_options(
            tile.image_snapshot(),
            (-2. * x, -2. * y),
            skia_safe::FilterMode::Linear,
            None,
        );
        self.canvas.restore_to_count(state);
        true
    }

    pub(super) fn draw_scene_label(
        &mut self,
        text: Pin<&dyn RenderText>,
        rc: &ItemRc,
        size: LogicalSize,
        blur: f32,
    ) {
        let mode = text.resting_blend();
        let blend = mode != 0 && self.lyric_field.is_some();
        if !blend && blur == 0. && self.current_state.alpha == 1. && self.draw_sharp(text, rc, size)
        {
            return;
        }
        // Keep ink independent of the GL glyph atlas. Cache clean coverage, not
        // the animated blur. Apply the filter on the destination GPU canvas.
        if blur > 0. || blend {
            let scale = self.scale_factor.get();
            // Reserve the full three-sigma gutter for the normal 0..3px range.
            // Larger custom radii grow in buckets rather than on every frame.
            let sweep = text.sweep().is_some();
            let pad = if sweep {
                (text.paint_padding().get() * scale).ceil()
            } else {
                let overhang = text.glyph_overhang().get() * scale;
                (overhang + (blur / (3. * scale)).ceil() * 9. * scale).ceil()
            } + 2.;
            let w = (size.width * scale).ceil() + 2. * pad;
            let h = (size.height * scale).ceil() + 2. * pad;
            if w * h <= 2_097_152. {
                let render = || {
                    // Shaping can hit its own cache. Track input changes here too.
                    let _ = (
                        text.text(),
                        text.font_request(rc),
                        text.alignment(),
                        text.wrap(),
                        text.overflow(),
                        text.color(),
                    );
                    let mut surface = skia_safe::surfaces::raster_n32_premul((w as i32, h as i32))?;
                    let canvas = surface.canvas();
                    canvas.clear(skia_safe::Color::TRANSPARENT);
                    canvas.translate((pad, pad));
                    let mut ink = SkiaItemRenderer::new(
                        canvas,
                        self.window,
                        None,
                        self.image_cache,
                        self.layer_cache,
                        self.lyrics_targets,
                        self.shader_programs,
                        self.path_cache,
                        self.text_layout_cache,
                        self.box_shadow_cache,
                    );
                    ink.lyrics_scene = true;
                    sharedparley::draw_text_with_clip_padding(
                        &mut ink,
                        text,
                        Some(rc),
                        size,
                        Some(self.text_layout_cache),
                        Some(LogicalLength::new(pad / scale)),
                    );
                    ink.text_bloom.finish(canvas);
                    Some((PhysicalPoint::new(-pad, -pad), surface.image_snapshot()))
                };
                let result = if sweep {
                    render()
                } else {
                    self.layer_cache.get_or_update_cache_entry_unless(rc, render, |entry| {
                        entry.as_ref().is_none_or(|(origin, img)| {
                            origin.x != -pad || img.width() != w as i32 || img.height() != h as i32
                        })
                    })
                };
                if let Some((origin, image)) = result {
                    let mut paint = self.default_paint().unwrap_or_default();
                    paint.set_image_filter(skia_safe::image_filters::blur(
                        (blur, blur),
                        TileMode::Decal,
                        None,
                        None,
                    ));
                    if blend
                        && let Some(shader) = self
                            .lyric_field
                            .as_ref()
                            .and_then(|f| f.mapped(self.canvas).shader(&image, pad, mode))
                    {
                        paint.set_shader(shader);
                        let save = self.canvas.save();
                        self.canvas.translate((-pad, -pad));
                        self.canvas.draw_rect(skia_safe::Rect::from_wh(w, h), &paint);
                        self.canvas.restore_to_count(save);
                        return;
                    }
                    self.canvas.draw_image_with_sampling_options(
                        image,
                        to_skia_point(origin),
                        skia_safe::FilterMode::Linear,
                        Some(&paint),
                    );
                    return;
                }
            }
        }
        self.text_blur = blur;
        sharedparley::draw_text(self, text, Some(rc), size, Some(self.text_layout_cache));
        self.text_bloom.finish(self.canvas);
        self.text_blur = 0.;
    }
}
