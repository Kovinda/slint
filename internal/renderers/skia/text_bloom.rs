// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Localized bloom of the already-illuminated glyph mask.
use std::cell::OnceCell;

use i_slint_core::textlayout::sharedparley::TextPaintEffects;
use skia_safe::{
    Canvas, Color, Data, FilterMode, Font, GlyphId, ImageInfo, Paint, Picture, PictureRecorder,
    Point, Rect, RuntimeEffect, Shader, TileMode, canvas::SaveLayerRec, image_filters,
};

const CUTOFF: f32 = 0.01;
const PAD_MULTIPLIER: f32 = 3.0;
const MAX_TILE_PIXELS: f32 = 1024.0 * 1024.0;

const SHADER: &str = r#"
uniform shader ink;
uniform shader halo;
uniform float4 region;
uniform float4 maskBounds;
// Origin, reading direction, radius, normalized amplitude.
uniform float4 flow;
// The signed distance at flow.x, lag, span, and horizontal padding.
uniform float4 envelope;

half4 main(float2 p) {
    float yWeight = smoothstep(0, flow.z, min(p.y - region.y, region.w - p.y));
    // The halo trails the sung edge and can reach the padded span boundary
    // at full strength. Fade it across the padding in both reading directions.
    float xWeight = smoothstep(0, envelope.w, min(p.x - region.x, region.z - p.x));
    float distance = envelope.x + (p.x - flow.x) * flow.y;
    float weight = yWeight * (1 - smoothstep(0, max(1, envelope.z), abs(distance + envelope.y)));
    if (weight <= 0) return half4(0);
    float2 q = p - maskBounds.xy;
    half4 b = halo.eval(q);
    // Preserve the sharp foreground and keep every channel premultiplied.
    return b * min(weight * flow.w, 1 / max(float(b.a), 0.001))
             * xWeight * (1 - ink.eval(q).a);
}
"#;

thread_local! {
    static EFFECT: OnceCell<Option<RuntimeEffect>> = const { OnceCell::new() };
}

#[test]
fn bloom_fades_at_both_span_edges() {
    // A uniform halo isolates the band boundary from glyph antialiasing.
    let effect = RuntimeEffect::make_for_shader(SHADER, None).unwrap();
    let mut surface = skia_safe::surfaces::raster_n32_premul((32, 16)).unwrap();
    let mut paint = Paint::default();
    let pad = 2.0 * PAD_MULTIPLIER;
    for dir in [1.0_f32, -1.0] {
        let uniforms = [0., 0., 32., 16., 0., 0., 32., 16., 16., dir, 2., 1., -8., 8., 64., pad];
        let bytes = uniforms.into_iter().flat_map(f32::to_ne_bytes).collect::<Vec<_>>();
        let ink = skia_safe::shaders::color(Color::TRANSPARENT);
        let halo = skia_safe::shaders::color(Color::WHITE);
        let shader =
            effect.make_shader(Data::new_copy(&bytes), &[ink.into(), halo.into()], None).unwrap();
        paint.set_shader(shader);
        surface.canvas().clear(Color::TRANSPARENT).draw_paint(&paint);
        let pixels = surface.peek_pixels().unwrap();
        let alpha = |x: usize| pixels.bytes().unwrap()[8 * pixels.row_bytes() + x * 4 + 3];
        assert!(alpha(0) < 10 && alpha(31) < 10);
        assert!(alpha(3) > 80 && alpha(3) < 200);
        assert!(alpha(6) > 220 && alpha(25) > 220);
    }
}

#[derive(Clone, Copy)]
struct Band {
    rect: Rect,
    origin: f32,
    dir: f32,
    distance: f32,
}

pub(super) struct TextBloom {
    recorder: PictureRecorder,
    bands: Vec<Band>,
    bounds: Rect,
    radius: f32,
    lag: f32,
    span: f32,
    amplitude: f32,
}

impl Default for TextBloom {
    fn default() -> Self {
        Self {
            recorder: PictureRecorder::new(),
            bands: Vec::new(),
            bounds: Rect::default(),
            radius: 0.0,
            lag: 0.0,
            span: 0.0,
            amplitude: 0.0,
        }
    }
}

impl TextBloom {
    /// Build only the directional bands reached by the head and its short tail.
    pub(super) fn start(&mut self, effects: &TextPaintEffects, amplitude: f32) {
        if amplitude <= CUTOFF || effects.glow <= 0.0 {
            return;
        }
        if !EFFECT.with(|effect| {
            effect.get_or_init(|| RuntimeEffect::make_for_shader(SHADER, None).ok()).is_some()
        }) {
            return;
        }
        let Some((_, cue, ..)) = effects.flow_motion.as_ref() else { return };
        let active = || effects.spans.iter().filter(|span| span.active && span.rect.width() > 0.0);
        let total: f32 = active().map(|span| span.rect.width()).sum();
        let head: f32 = active().map(|span| span.rect.width() * span.progress).sum();
        if head <= 0.0 || total <= 0.0 {
            return;
        }
        let height = active().next().map_or(1.0, |span| span.rect.height());
        let char_width = (total / cue.len().max(1) as f32).min(height * 0.45).max(1.0);
        self.radius = effects.glow;
        self.lag = char_width * 1.6;
        self.span = char_width * 3.5;
        self.amplitude = amplitude;
        let pad = self.radius * PAD_MULTIPLIER;
        self.bands.clear();
        let mut traversed = 0.0;
        for span in active() {
            let width = span.rect.width();
            let distance = traversed - head;
            traversed += width;
            let from = (-self.lag - self.span - distance).clamp(0.0, width);
            let to = (-self.lag + self.span - distance).clamp(0.0, width);
            if to <= from {
                continue;
            }
            let dir = if span.rtl { -1.0 } else { 1.0 };
            let origin = if span.rtl { span.rect.max_x() } else { span.rect.min_x() };
            let a = origin + dir * from;
            let b = origin + dir * to;
            self.bands.push(Band {
                rect: Rect::new(
                    a.min(b) - pad,
                    span.rect.min_y() - pad,
                    a.max(b) + pad,
                    span.rect.max_y() + pad,
                ),
                origin,
                dir,
                distance,
            });
        }
        let Some(first) = self.bands.first() else { return };
        self.bounds = first.rect;
        for band in &self.bands[1..] {
            self.bounds.join(band.rect);
        }
        self.bounds.outset((self.radius, self.radius));
        // Use whole device pixels for the offscreen tile, even when the DPI
        // scale makes the glyph metrics and blur padding fractional.
        self.bounds = Rect::new(
            self.bounds.left.floor(),
            self.bounds.top.floor(),
            self.bounds.right.ceil(),
            self.bounds.bottom.ceil(),
        );
        let tile = Rect::from_wh(self.bounds.width(), self.bounds.height());
        if !(tile.width() * tile.height() <= MAX_TILE_PIXELS) {
            self.bands.clear();
            return;
        }
        self.recorder.begin_recording(tile, false).translate((-self.bounds.left, -self.bounds.top));
    }

    pub(super) fn glyph(&mut self, id: GlyphId, position: Point, font: &Font, paint: &Paint) {
        let reach = font.size() * 2.0;
        if self.bands.iter().any(|band| {
            position.x >= band.rect.left - reach
                && position.x <= band.rect.right + reach
                && position.y >= band.rect.top - reach
                && position.y <= band.rect.bottom + reach
        }) {
            if let Some(canvas) = self.recorder.recording_canvas() {
                let mut ink = paint.clone();
                ink.set_mask_filter(None);
                canvas.draw_glyphs_at(
                    &[id],
                    skia_safe::canvas::GlyphPositions::Points(&[position]),
                    Point::default(),
                    font,
                    &ink,
                );
            }
        }
    }

    pub(super) fn finish(&mut self, canvas: &Canvas) {
        if let Some(picture) = self.recorder.finish_recording_as_picture(None) {
            let tile = Rect::from_wh(self.bounds.width(), self.bounds.height());
            let ink = picture.to_shader(
                (TileMode::Decal, TileMode::Decal),
                FilterMode::Linear,
                None,
                &tile,
            );
            let Some(halo) = self.gaussian_halo(canvas, &picture, &tile) else {
                self.bands.clear();
                return;
            };
            EFFECT.with(|effect| {
                let Some(effect) = effect.get().and_then(Option::as_ref) else { return };
                for b in &self.bands {
                    let rect = |r: Rect| [r.left, r.top, r.right, r.bottom];
                    let mut raw = [0_u8; 64];
                    for (dest, number) in raw.chunks_exact_mut(4).zip(
                        rect(b.rect)
                            .into_iter()
                            .chain(rect(self.bounds))
                            .chain([b.origin, b.dir, self.radius, self.amplitude])
                            .chain([b.distance, self.lag, self.span, self.radius * PAD_MULTIPLIER]),
                    ) {
                        dest.copy_from_slice(&number.to_ne_bytes());
                    }
                    if let Some(shader) = effect.make_shader(
                        Data::new_copy(&raw),
                        &[ink.clone().into(), halo.clone().into()],
                        None,
                    ) {
                        let mut paint = Paint::default();
                        paint.set_shader(shader);
                        canvas.draw_rect(b.rect, &paint);
                    }
                }
            });
        }
        self.bands.clear();
    }

    /// Blur the lit coverage once for all bands. An eight-tap ring samples
    /// entire displaced glyphs and leaves repeated edges at fractional DPI.
    fn gaussian_halo(&self, canvas: &Canvas, picture: &Picture, tile: &Rect) -> Option<Shader> {
        let info = ImageInfo::new_n32_premul((tile.width() as i32, tile.height() as i32), None);
        let mut surface = canvas.new_surface(&info, None)?;
        let layer = surface.canvas();
        layer.clear(Color::TRANSPARENT);
        let sigma = self.radius * 0.75;
        let mut blur = Paint::default();
        blur.set_image_filter(image_filters::blur((sigma, sigma), TileMode::Decal, None, None)?);
        let restore = layer.save_layer(&SaveLayerRec::default().bounds(tile).paint(&blur));
        layer.draw_picture(picture, None, None);
        layer.restore_to_count(restore);
        surface.image_snapshot().to_shader(
            (TileMode::Decal, TileMode::Decal),
            FilterMode::Linear,
            None,
        )
    }
}
