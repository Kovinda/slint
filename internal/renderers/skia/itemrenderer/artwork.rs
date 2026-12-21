// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use super::*;
use skia_safe::{Data, FilterMode, Image, Paint, RuntimeEffect, Surface, image_filters};
use std::cell::OnceCell;

// Keep the sharp texture at device resolution. All other samples come from
// reduced surfaces. Coordinates are local to the player, not the window.
const SOURCE: &str = r#"
uniform shader original;
uniform shader ambient;
uniform shader foot;
uniform shader backdrop;
uniform float4 cover;
uniform float4 panel;
uniform float4 levels;
uniform float4 limits;
uniform float joinStrength;

half4 tint(half4 c, float sat) {
    half lum = dot(c.rgb, half3(0.2126, 0.7152, 0.0722));
    return half4(clamp(mix(half3(lum), c.rgb, half(sat)), half3(0), c.aaa), c.a);
}
half4 over(half4 a, half4 b) { return a + b*(1.0-a.a); }
half4 main(float2 p) {
    float2 local = p - cover.xy;
    float2 uv = local / cover.zw;
    float2 pos = p / panel.xy;
    float falloff = 1.0-smoothstep(0.2,1.0,pos.y);
    half4 base = half4(0);
    if (levels.z > 0.0) {
        base = tint(backdrop.eval(pos*panel.zw),limits.w)
             * (levels.z*(0.45+0.55*falloff));
    }
    float2 samplePos = clamp(uv,0.08,0.92)*panel.zw;
    if (levels.x > 0.0) {
        float2 reach = cover.zw*0.5 + max(1.0,levels.w);
        float halo = 1.0-smoothstep(0.25,1.0,length((local-cover.zw*0.5)/reach));
        base = over(tint(ambient.eval(samplePos),limits.z)*(levels.x*halo*falloff),base);
    }
    half4 sharpColor = original.eval(local);
    if (levels.y > 0.0) {
        float fade = smoothstep(limits.x,limits.y,uv.y);
        float softness = smoothstep(max(0.0,limits.x-0.16),limits.y,uv.y);
        float spread = smoothstep(limits.x,limits.y+0.6,uv.y);
        float sides = 1.0-smoothstep(0.24,0.56+spread*0.65,abs(uv.x-0.5));
        half4 diffuse = foot.eval(samplePos);
        half4 frosted = mix(sharpColor,diffuse*sharpColor.a,softness);
        sharpColor = mix(sharpColor,frosted*(1.0-fade),levels.y);
        float trail = smoothstep(limits.x,limits.y,uv.y)
                    * (1.0-smoothstep(limits.y-0.10,limits.y+0.85,uv.y));
        base = over(diffuse*(0.72*levels.y*trail*sides*falloff),base);
    }
    // Dissolve the foreground into the shared spatial field on its right.
    return over(sharpColor,base) * (1.0 - joinStrength * smoothstep(0.75,1.0,pos.x));
}
"#;

thread_local! {
    static EFFECT: OnceCell<Option<RuntimeEffect>> = const { OnceCell::new() };
}

#[derive(Default)]
pub(super) struct ArtworkCache {
    small: Option<Surface>,
    source_id: u32,
    filters: [Blur; 3],
}

#[derive(Default)]
pub(super) struct Blur {
    surface: Option<Surface>,
    snapshot: Option<Image>,
    sigma: f32,
}

impl Blur {
    pub(super) fn render(
        &mut self,
        src: &Image,
        sigma: f32,
        changed: bool,
        canvas: &skia_safe::Canvas,
    ) -> Option<Image> {
        if !changed && self.sigma == sigma {
            if let Some(image) = &self.snapshot {
                return Some(image.clone());
            }
        }
        self.snapshot = None;
        if self.surface.is_none() {
            self.surface = canvas.new_surface(src.image_info(), None);
        }
        let surface = self.surface.as_mut()?;
        let mut paint = Paint::default();
        if sigma > 0.0 {
            paint.set_image_filter(image_filters::blur(
                (sigma, sigma),
                TileMode::Clamp,
                None,
                None,
            )?);
        }
        surface.canvas().clear(skia_safe::Color::TRANSPARENT).draw_image(
            src,
            (0., 0.),
            Some(&paint),
        );
        self.sigma = sigma;
        let result = surface.image_snapshot();
        self.snapshot = Some(result.clone());
        Some(result)
    }
}

impl SkiaItemRenderer<'_> {
    pub(super) fn draw_artwork(
        &mut self,
        layer: Pin<&Layer>,
        rc: &ItemRc,
        size: LogicalSize,
    ) -> bool {
        let scale = self.scale_factor.get();
        let (w, h) = (size.width * scale, size.height * scale);
        if !(w > 0. && h > 0. && w * h <= 4_194_304.) {
            return false;
        }
        let Some((origin, image)) = i_slint_core::item_rendering::render_layer(self, rc) else {
            return false;
        };
        let (cw, ch) = (image.width() as f32, image.height() as f32);
        if cw < 1. || ch < 1. {
            return false;
        }
        let dims = ((image.width() / 4).clamp(8, 160), (image.height() / 4).clamp(8, 160));
        let (sw, sh) = (dims.0 as f32, dims.1 as f32);
        let target = self.lyrics_targets.get_or_update_cache_entry(rc, Default::default);
        let mut buffers = target.borrow_mut();
        let cache = &mut buffers.artwork;
        if cache.small.as_ref().is_none_or(|s| (s.width(), s.height()) != dims) {
            *cache = ArtworkCache::default();
            cache.small =
                self.canvas.new_surface(&skia_safe::ImageInfo::new_n32_premul(dims, None), None);
        }
        let Some(surface) = cache.small.as_mut() else { return false };
        let changed = cache.source_id != image.unique_id();
        if changed {
            surface
                .canvas()
                .clear(skia_safe::Color::TRANSPARENT)
                .draw_image_rect_with_sampling_options(
                    &image,
                    None,
                    skia_safe::Rect::from_wh(sw, sh),
                    FilterMode::Linear,
                    &Paint::default(),
                );
            cache.source_id = image.unique_id();
            for filter in &mut cache.filters {
                filter.snapshot = None;
            }
        }
        let small = surface.image_snapshot();
        let levels = [layer.ambient_opacity(), layer.bleed_opacity(), layer.backdrop_opacity()];
        let radii = [layer.ambient_radius(), layer.bleed_radius(), layer.backdrop_radius()];
        let mut children = Vec::with_capacity(4);
        let Some(sharp) =
            image.to_shader((TileMode::Decal, TileMode::Decal), FilterMode::Linear, None)
        else {
            return false;
        };
        children.push(sharp.into());
        for (i, filter) in cache.filters.iter_mut().enumerate() {
            let sigma = (radii[i] * scale * sw / cw).clamp(0., 32.);
            let src = if levels[i] > 0. {
                let Some(blur) = filter.render(&small, sigma, changed, self.canvas) else {
                    return false;
                };
                blur
            } else {
                small.clone()
            };
            let Some(shader) =
                src.to_shader((TileMode::Clamp, TileMode::Clamp), FilterMode::Linear, None)
            else {
                return false;
            };
            children.push(shader.into());
        }
        EFFECT.with(|slot| {
            let Some(effect) =
                slot.get_or_init(|| RuntimeEffect::make_for_shader(SOURCE, None).ok())
            else {
                return false;
            };
            let start = layer.bleed_start().clamp(0., 0.99);
            let values = [
                origin.x,
                origin.y,
                cw,
                ch,
                w,
                h,
                sw,
                sh,
                levels[0],
                levels[1],
                levels[2],
                layer.ambient_spread() * scale,
                start,
                layer.bleed_end().clamp(start + 0.01, 1.),
                layer.ambient_saturation(),
                layer.backdrop_saturation(),
                layer.mesh_join().clamp(0., 1.),
            ];
            let mut bytes = [0_u8; 68];
            for (dest, value) in bytes.chunks_exact_mut(4).zip(values) {
                dest.copy_from_slice(&value.to_ne_bytes());
            }
            let Some(shader) = effect.make_shader(Data::new_copy(&bytes), &children, None) else {
                return false;
            };
            let mut paint = self.default_paint().unwrap_or_default();
            paint.set_shader(shader);
            self.canvas.draw_rect(skia_safe::Rect::from_wh(w, h), &paint);
            true
        })
    }
}
