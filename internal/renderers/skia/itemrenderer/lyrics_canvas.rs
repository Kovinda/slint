// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use super::*;
use skia_safe::{Paint, Rect};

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
        let info = skia_safe::ImageInfo::new_n32_premul((w.ceil() as i32, h.ceil() as i32), None);
        let Some(mut surface) = self.canvas.new_surface(&info, None) else { return false };
        let canvas = surface.canvas();
        canvas.clear(skia_safe::Color::TRANSPARENT);
        let mut scene = SkiaItemRenderer::new(
            canvas,
            self.window,
            self.surface,
            self.image_cache,
            self.layer_cache,
            self.path_cache,
            self.text_layout_cache,
            self.box_shadow_cache,
        );
        scene.lyrics_scene = true;
        i_slint_core::item_rendering::render_item_children(
            &mut scene,
            rc.item_tree(),
            rc.index() as isize,
            &WindowInner::from_pub(self.window).window_adapter(),
        );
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

    pub(super) fn draw_scene_label(
        &mut self,
        text: Pin<&dyn RenderText>,
        rc: &ItemRc,
        size: LogicalSize,
        blur: f32,
    ) {
        // Filter a complete line, not the individual glyphs in the font atlas.
        if blur > 0. {
            let pad = (blur * 3.).ceil() + 1.;
            let bounds = Rect::from_xywh(
                -pad,
                -pad,
                size.width * self.scale_factor.get() + 2. * pad,
                size.height * self.scale_factor.get() + 2. * pad,
            );
            let mut paint = Paint::default();
            paint.set_image_filter(skia_safe::image_filters::blur(
                (blur, blur),
                TileMode::Decal,
                None,
                None,
            ));
            self.canvas.save_layer(
                &skia_safe::canvas::SaveLayerRec::default().bounds(&bounds).paint(&paint),
            );
        }
        sharedparley::draw_text(self, text, Some(rc), size, Some(self.text_layout_cache));
        self.text_bloom.finish(self.canvas);
        if blur > 0. {
            self.canvas.restore();
        }
    }
}
