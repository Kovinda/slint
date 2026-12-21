// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use super::*;
use skia_safe::{Data, FilterMode, RuntimeEffect};
use std::cell::OnceCell;

// Only the small spatial grid is uploaded. Keep the field fixed in cover
// coordinates while the window reveals more of the scene.
const SOURCE: &str = r#"
uniform shader grid;
uniform float4 cover;
uniform float4 params; // aspect, phase, flow, spatial anchoring
uniform float2 dims;

half4 sampleGrid(float2 uv) {
    float2 px = clamp(uv, 0.0, 1.0) * dims - 0.5;
    return grid.eval(floor(px) + 0.5 + smoothstep(0.0, 1.0, fract(px)));
}

half4 main(float2 p) {
    float2 uv = (p - cover.xy) / cover.zw;
    float ratio = cover.z / (cover.w * params.x);
    float2 crop = min(float2(ratio, 1.0 / ratio), float2(1.0));
    float2 edge = clamp(uv, 0.0, 1.0);
    float2 seam = (edge - 0.5) * crop + 0.5;
    float2 delta = (uv - edge) * cover.zw;
    float distanceFromEdge = length(delta) / max(cover.z, cover.w);
    float reach = mix(1.0, smoothstep(0.0, 0.75, distanceFromEdge), params.w);
    // A quarter turn breaks up reflections. Avoid a branch at the diagonal.
    float2 field = float2(uv.y, -uv.x) * 0.42 + float2(0.08, 1.0);
    float2 drift = float2(sin(params.y + field.y * 5.0),
                          cos(2.0 * params.y + field.x * 4.0));
    field += params.z * drift * 0.15;
    field = 1.0 - abs(mod(field, 2.0) - 1.0);
    float2 uv2 = mix(seam, field, reach);
    float blur = 0.035 + reach * 0.065;
    float2 dx = float2(blur, 0.0);
    float2 dy = dx.yx;
    half4 color = sampleGrid(uv2) * 0.4 +
        (sampleGrid(uv2 + dx) + sampleGrid(uv2 - dx) +
         sampleGrid(uv2 + dy) + sampleGrid(uv2 - dy)) * 0.15;
    // Broad pools from the same source, pinned to zero strength at the seam.
    half4 pools = mix(sampleGrid(float2(0.23, 0.32)), sampleGrid(float2(0.74, 0.62)),
                      0.5 + 0.25 * (drift.x + drift.y));
    half4 result = mix(color, pools, reach * params.z * 0.38);
    // Compress highlights under labels, leaving dark sleeves unchanged.
    result.rgb *= 1.0 - smoothstep(0.38, 0.92, dot(result.rgb, half3(0.213, 0.715, 0.072))) * 0.44;
    return result;
}
"#;

thread_local! {
    static EFFECT: OnceCell<Option<RuntimeEffect>> = const { OnceCell::new() };
}

impl SkiaItemRenderer<'_> {
    pub(super) fn draw_artwork_mesh(
        &mut self,
        layer: Pin<&Layer>,
        rc: &ItemRc,
        size: LogicalSize,
    ) -> bool {
        let scale = self.scale_factor.get();
        let (w, h) = (size.width * scale, size.height * scale);
        if w <= 0. || h <= 0. {
            return false;
        }
        let Some(image) = self.image_cache.get_or_update_cache_entry(rc, || {
            let source = layer.mesh_source();
            crate::cached_image::as_skia_image(
                source.clone(),
                &|| LogicalSize::from_untyped(source.size().cast()),
                ImageFit::Fill,
                self.scale_factor,
                1.,
                self.canvas,
                self.surface,
            )
        }) else {
            return false;
        };
        let Some(grid) =
            image.to_shader((TileMode::Clamp, TileMode::Clamp), FilterMode::Linear, None)
        else {
            return false;
        };
        let cw = layer.mesh_width().get() * scale;
        let ch = layer.mesh_height().get() * scale;
        let anchored = cw > 0. && ch > 0.;
        let uniforms = [
            if anchored { layer.mesh_left().get() * scale } else { 0. },
            if anchored { layer.mesh_top().get() * scale } else { 0. },
            if anchored { cw } else { w },
            if anchored { ch } else { h },
            layer.mesh_aspect(),
            layer.mesh_phase(),
            layer.mesh_flow().clamp(0., 1.),
            if anchored { layer.mesh_join().clamp(0., 1.) } else { 0. },
            image.width() as f32,
            image.height() as f32,
        ];
        let mut bytes = [0u8; 40];
        for (dst, value) in bytes.chunks_exact_mut(4).zip(uniforms) {
            dst.copy_from_slice(&value.to_ne_bytes());
        }
        let shader = EFFECT.with(|slot| {
            let effect = slot
                .get_or_init(|| match RuntimeEffect::make_for_shader(SOURCE, None) {
                    Ok(effect) => Some(effect),
                    Err(error) => {
                        eprintln!("ArtworkMesh shader: {error}");
                        None
                    }
                })
                .as_ref()?;
            effect.make_shader(Data::new_copy(&bytes), &[grid.into()], None)
        });
        let Some(shader) = shader else { return false };
        let mut paint = self.default_paint().unwrap_or_default();
        paint.set_shader(shader);
        self.canvas.draw_rect(skia_safe::Rect::from_wh(w, h), &paint);
        true
    }
}
