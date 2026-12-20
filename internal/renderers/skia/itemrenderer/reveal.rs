// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use super::*;
use skia_safe::{Data, FilterMode, RuntimeEffect, image_filters};
use std::cell::OnceCell;

// Modes: sweep, liquid, indeterminate shimmer, breathing halo.
// Sample premultiplied ink so colored images keep their original hues.
const SOURCE: &str = r#"
uniform shader ink;
uniform shader glow;
uniform float4 bounds;
uniform float4 controls;
half4 main(float2 p) {
    half4 src = ink.eval(p - bounds.xy);
    float2 uv = p / bounds.zw;
    float progress = controls.x;
    float phase = controls.y;
    float mode = controls.z;
    float wave = (0.046*sin(uv.x*10 + phase) + 0.022*sin(uv.x*17 - phase*1.5))
        * sin(progress*3.141593);
    float pos = mode == 2 ? 1 - uv.y + wave : uv.x;
    float distance = progress*1.16 - 0.08 - pos;
    float lit = smoothstep(-0.055, 0.055, distance);
    float head = 1 - smoothstep(0, 0.13, abs(distance));
    float trail = 1 - smoothstep(0, 0.28, abs(distance - 0.06));
    if (mode == 3) {
        lit = 0.22 + 0.78*head;
        trail = head;
    } else if (mode == 4) {
        lit = 0.80 + 0.18*sin(phase);
        trail = lit;
        head = 0;
    }
    half4 tint = glow.eval(p);
    if (controls.w > 0) return tint * (src.a * trail);
    return mix(src, half4(src.aaa, src.a), 0.32*head) * (0.32 + 0.68*lit);
}
"#;

thread_local! {
    static EFFECT: OnceCell<Option<RuntimeEffect>> = const { OnceCell::new() };
}

impl SkiaItemRenderer<'_> {
    pub(super) fn draw_reveal(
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
        // Only child changes invalidate this texture. Progress lives on the parent.
        let Some((origin, image)) = i_slint_core::item_rendering::render_layer(self, rc) else {
            return false;
        };
        let Some(ink) =
            image.to_shader((TileMode::Decal, TileMode::Decal), FilterMode::Linear, None)
        else {
            return false;
        };
        let glow = crate::color_shader(&layer.reveal_glow());
        let progress = layer.reveal_progress().clamp(0., 1.);
        let phase = layer.reveal_phase();
        let mode = layer.reveal_mode() as f32;
        EFFECT.with(|slot| {
            let Some(effect) =
                slot.get_or_init(|| RuntimeEffect::make_for_shader(SOURCE, None).ok())
            else {
                return false;
            };
            let shader = |pass| {
                let mut bytes = [0_u8; 32];
                for (dest, value) in bytes
                    .chunks_exact_mut(4)
                    .zip([origin.x, origin.y, w, h, progress, phase, mode, pass])
                {
                    dest.copy_from_slice(&value.to_ne_bytes());
                }
                effect.make_shader(
                    Data::new_copy(&bytes),
                    &[ink.clone().into(), glow.clone().into()],
                    None,
                )
            };
            let Some(sharp) = shader(0.) else {
                return false;
            };
            let rect = skia_safe::Rect::from_wh(w, h);
            let sigma = (h * 0.045).clamp(1., 8. * scale);
            if let (Some(halo), Some(filter)) =
                (shader(1.), image_filters::blur((sigma, sigma), TileMode::Decal, None, None))
            {
                let mut paint = self.default_paint().unwrap_or_default();
                paint.set_shader(halo).set_image_filter(filter);
                self.canvas.draw_rect(rect, &paint);
            }
            let mut paint = self.default_paint().unwrap_or_default();
            paint.set_shader(sharp);
            self.canvas.draw_rect(rect, &paint);
            true
        })
    }
}
