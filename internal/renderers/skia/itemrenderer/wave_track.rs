// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use super::*;
use skia_safe::{Data, RuntimeEffect};
use std::cell::OnceCell;

// One pass over just the played span. Keep wavelength relative to the full
// track, but taper the two ends in played coordinates as the thumb moves.
const SOURCE: &str = r#"
uniform shader ink;
uniform float4 geometry; // physical width, height, played fraction, strength
uniform float phase;

float crest(float angle, float env, float amp, float y) {
    float h = amp * env * (1.0 - env * sin(angle));
    return smoothstep(-0.65, 0.65, h - y);
}

half4 main(float2 p) {
    float u = clamp(p.x / geometry.x, 0.0, 1.0);
    // Invert each half of the quadratic envelope.
    float t = 1.0 - sqrt(2.0 * min(u, 1.0 - u));
    float env = 1.0 - t*t;
    float x = 18.849556 * u * geometry.z;
    float y = geometry.y - p.y;
    float amp = 0.5 * geometry.y * geometry.w;
    float a = crest(x*0.7 - phase, env, amp, y);
    float b = crest(x*0.9 + 1.26 - phase, env, amp*0.85, y);
    float c = crest(x*1.3 + 2.51 - phase, env, amp*0.70, y);
    float d = crest(x*1.7 + 3.77 - phase, env, amp*0.55, y);
    float e = crest(x*2.0 + 5.03 - phase, env, amp*0.40, y);

    // Composite in premultiplied space without sampling the glass behind us.
    // Derive the lighter and deeper tints from the user's brush.
    float4 base = ink.eval(p);
    float4 white = float4(base.a);
    float4 tint = mix(base, white, 0.46);
    float4 color = base * (a * 0.90);
    // White overlay doubles dark channels and caps light ones. Account
    // for uncovered pixels at the silhouettes, including translucent ink.
    float light = b * 0.90 * base.a;
    float3 overlay = min(2.0 * color.rgb, float3(color.a)) + (1.0 - color.a);
    color = mix(color, float4(overlay, 1.0), light);
    color = tint * c + color * (1.0 - tint.a * c);
    float4 front = base * (d * 0.90);
    color = color + front - color * front;
    float4 edge = float4(base.rgb * 0.72, base.a) * e;
    color = color + edge - color * edge;
    return half4(color);
}
"#;

thread_local! {
    static EFFECT: OnceCell<Option<RuntimeEffect>> = const { OnceCell::new() };
}

impl SkiaItemRenderer<'_> {
    pub(super) fn draw_wave_track(&mut self, layer: Pin<&Layer>, size: LogicalSize) -> bool {
        let scale = self.scale_factor.get();
        let (w, h) = (size.width * scale, size.height * scale);
        if w <= 0. || h <= 0. {
            return false;
        }
        let Some((mut paint, ink)) = Self::brush_to_shader(
            self.default_paint().unwrap_or_default(),
            layer.wave_ink(),
            PhysicalLength::new(w),
            PhysicalLength::new(h),
            self.scale_factor,
        ) else {
            return false;
        };
        let uniforms = [
            w,
            h,
            layer.wave_progress().clamp(0., 1.),
            layer.wave_strength().clamp(0., 1.),
            layer.wave_phase(),
        ];
        let mut bytes = [0_u8; 20];
        for (dest, value) in bytes.chunks_exact_mut(4).zip(uniforms) {
            dest.copy_from_slice(&value.to_ne_bytes());
        }
        let shader = EFFECT.with(|slot| {
            let effect = slot
                .get_or_init(|| match RuntimeEffect::make_for_shader(SOURCE, None) {
                    Ok(effect) => Some(effect),
                    Err(error) => {
                        eprintln!("WaveTrack shader: {error}");
                        None
                    }
                })
                .as_ref()?;
            effect.make_shader(Data::new_copy(&bytes), &[ink.into()], None)
        });
        let Some(shader) = shader else { return false };
        paint.set_shader(shader);
        self.canvas.draw_rect(skia_safe::Rect::from_wh(w, h), &paint);
        true
    }
}
