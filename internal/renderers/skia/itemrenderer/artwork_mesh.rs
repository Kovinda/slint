// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use super::*;
use skia_safe::{Data, FilterMode, RuntimeEffect};
use std::cell::OnceCell;

// Use the spatial grid for color fields and the prepared thumbnail for
// photographic styles. Never sample desktop pixels or foreground glyphs.
const SOURCE: &str = r#"
uniform shader grid;
uniform float4 cover;
uniform float4 params; // aspect, phase, flow, spatial anchoring
uniform float2 dims;
uniform float2 size;
uniform float4 effect; // style, saturation, softness, signed feather
uniform float beat;

half4 sampleGrid(float2 uv) {
    float2 px = clamp(uv, 0.0, 1.0) * dims - 0.5;
    return grid.eval(floor(px) + 0.5 + smoothstep(0.0, 1.0, fract(px)));
}

half4 spatial(float2 p) {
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
    float blur = (0.035 + reach * 0.065) * effect.z;
    float2 dx = float2(blur, 0.0);
    float2 dy = dx.yx;
    half4 color = sampleGrid(uv2) * 0.4 +
        (sampleGrid(uv2 + dx) + sampleGrid(uv2 - dx) +
         sampleGrid(uv2 + dy) + sampleGrid(uv2 - dy)) * 0.15;
    // Broad pools from the same source, pinned to zero strength at the seam.
    half4 pools = mix(sampleGrid(float2(0.23, 0.32)), sampleGrid(float2(0.74, 0.62)),
                      0.5 + 0.25 * (drift.x + drift.y));
    half4 result = mix(color, pools, reach * params.z * 0.38);
    return result;
}

half4 fieldColor(float2 uv) {
    float time = params.y;
    if (effect.x == 1.0 || effect.x == 6.0) {
        float aspect = size.x / (size.y * params.x);
        float2 q = (uv - 0.5) * min(float2(aspect, 1.0/aspect), float2(1.0));
        if (effect.x == 6.0) {
            float a = time + 2.2 * dot(q,q) + 0.45 * sin(time*2.0);
            q = float2(cos(a)*q.x - sin(a)*q.y, sin(a)*q.x + cos(a)*q.y);
            q += 0.12 * sin(6.0*q.yx + float2(time, -2.0*time));
        }
        return grid.eval((0.5 + q)*dims);
    }
    half4 a = sampleGrid(float2(0.18,0.22));
    half4 b = sampleGrid(float2(0.81,0.30));
    half4 c = sampleGrid(float2(0.38,0.78));
    if (effect.x == 2.0 || effect.x == 3.0) {
        float angle = effect.x == 2.0 ? 0.48 : -0.35 + 0.78*sin(time - 1.1);
        float u = dot(uv - 0.5, float2(sin(angle),cos(angle))) + 0.5;
        float mid = effect.x == 2.0 ? 0.54 : 0.50 + 0.18*sin(2.0*time + 0.7);
        half4 deep = half4(c.rgb*0.38,c.a);
        return mix(mix(a,b,smoothstep(-0.1,mid,u)),deep,smoothstep(mid,1.1,u));
    }
    if (effect.x == 4.0) {
        float2 drift = sin(float2(time,-time*2.0)+uv.yx*3.6);
        float2 pool = smoothstep(-0.2,1.2,uv + drift*0.36);
        half4 d = sampleGrid(float2(0.84,0.88));
        return mix(mix(a,b,pool.x),mix(c,d,pool.x),pool.y);
    }
    // Six independent analytic masks. Integer harmonics close the loop.
    half4 sum = (a+b+c)*0.034;
    float weight = 0.102;
    for (int i=0; i<6; ++i) {
        float f = float(i);
        float theta = 2.39996*f;
        float2 anchor = float2(0.17+mod(f,3.0)*0.33,0.23+floor(f/3.0)*0.54);
        float2 center = anchor + (0.17+0.018*f)*float2(
            sin(theta+time*(1.0+mod(f,3.0))),cos(theta-time*(2.0+mod(f,4.0))));
        float r = 0.44+0.042*f;
        float2 v = (uv-center)/r;
        float mask = pow(max(0.0,1.0-dot(v,v)),3.0);
        sum += sampleGrid(anchor)*mask;
        weight += mask;
    }
    return sum / weight;
}

half4 main(float2 p) {
    float2 q = (p - size * 0.5) / (1.0 + beat * 0.035) + size * 0.5;
    q += size * beat * float2(0.009,-0.012);
    half4 result = effect.x == 0.0 ? spatial(q) : fieldColor(q/size);
    result.rgb *= 1.0 + beat * 0.075;
    float lum = dot(result.rgb,half3(0.213,0.715,0.072));
    result.rgb = clamp(mix(float3(lum),result.rgb,effect.y),0.0,result.a);
    result.rgb *= 1.0 - smoothstep(0.38, 0.92, dot(result.rgb, half3(0.213, 0.715, 0.072))) * 0.44;
    float distance = effect.w > 0.0 ? p.x : p.y;
    return effect.w == 0.0 ? result : result*smoothstep(0.0,abs(effect.w),distance);
}
"#;

#[derive(Default)]
pub(super) struct FieldCache {
    source: u32,
    blur: super::artwork::Blur,
    surface: Option<skia_safe::Surface>,
    key: Option<[u8; 68]>,
    frame: Option<skia_safe::Image>,
}

thread_local! {
    static EFFECT: OnceCell<Option<RuntimeEffect>> = const { OnceCell::new() };
    static INK: OnceCell<Option<RuntimeEffect>> = const { OnceCell::new() };
}

// Frame-local, not a global "last cover": a missing field or unsupported
// transform must never tint the next window. Both layers use the same bounds.
#[derive(Clone)]
pub(super) struct InkField {
    current: skia_safe::Image,
    previous: Option<skia_safe::Image>,
    origin: skia_safe::Point,
    ratio: (f32, f32),
    opacity: f32,
    mix: f32,
}

const INK_SHADER: &str = r#"
uniform shader glyph;
uniform shader field;
uniform shader prior;
uniform float4 mapping;
uniform float4 settings;
half4 main(float2 p) {
    half4 ink = glyph.eval(p);
    if (ink.a < 0.001) return ink;
    float2 uv = mapping.xy + p * mapping.zw;
    half4 bg = mix(field.eval(uv), prior.eval(uv), settings.z);
    if (bg.a < 0.5) return ink;
    float3 d = clamp(bg.rgb / bg.a, 0.0, 1.0);
    float3 s = clamp(ink.rgb / ink.a, 0.0, 1.0);
    float3 weights = float3(0.2126, 0.7152, 0.0722);
    float light = dot(s,weights);
    float base = dot(d,weights);
    if (light < 0.5 || light - base < 0.30 || base < 0.018) return ink;
    float3 r = mix(((16.0*d-12.0)*d+4.0)*d, sqrt(d), step(float3(0.25),d));
    float3 soft = mix(d-(1.0-2.0*s)*d*(1.0-d), d+(2.0*s-1.0)*(r-d), step(float3(0.5),s));
    float3 color = settings.x > 1.5 ? min(s+d, float3(1.0)) : min(soft*1.35,float3(1.0));
    float strength = settings.y * smoothstep(0.30,0.52,light-base) * smoothstep(0.018,0.08,base);
    float3 mixed = mix(s,color,strength*(settings.x > 1.5 ? 0.85 : 0.38));
    if (dot(mixed,weights) - base < 0.28) return ink;
    return half4(mixed * ink.a,ink.a);
}
"#;

impl InkField {
    // Compose viewport and row transforms, including scroll and depth zoom.
    fn map(&mut self, canvas: &skia_safe::Canvas) {
        let m = canvas.local_to_device_as_3x3();
        let o = m.map_point(skia_safe::Point::default());
        self.origin.x += o.x * self.ratio.0;
        self.origin.y += o.y * self.ratio.1;
        self.ratio.0 *= m.scale_x();
        self.ratio.1 *= m.scale_y();
    }
    pub(super) fn mapped(&self, canvas: &skia_safe::Canvas) -> Self {
        let mut mapped = self.clone();
        mapped.map(canvas);
        mapped
    }
    pub(super) fn shader(
        &self,
        glyph: &skia_safe::Image,
        pad: f32,
        mode: i32,
    ) -> Option<skia_safe::Shader> {
        let mut bytes = [0; 32];
        let (x, y) = self.ratio;
        for (dst, v) in bytes.chunks_exact_mut(4).zip([
            self.origin.x - pad * x,
            self.origin.y - pad * y,
            x,
            y,
            mode as f32,
            self.opacity,
            self.mix,
            0.,
        ]) {
            dst.copy_from_slice(&v.to_ne_bytes());
        }
        let sample = |i: &skia_safe::Image| {
            i.to_shader((TileMode::Decal, TileMode::Decal), FilterMode::Linear, None)
        };
        INK.with(|slot| {
            let fx = slot
                .get_or_init(|| {
                    RuntimeEffect::make_for_shader(INK_SHADER, None)
                        .map_err(|e| eprintln!("Lyrics ink: {e}"))
                        .ok()
                })
                .as_ref()?;
            let current = sample(&self.current)?;
            let prior = self.previous.as_ref().and_then(sample).unwrap_or_else(|| current.clone());
            fx.make_shader(
                Data::new_copy(&bytes),
                &[sample(glyph)?.into(), current.into(), prior.into()],
                None,
            )
        })
    }
}

impl SkiaItemRenderer<'_> {
    fn remember_field(&mut self, layer: Pin<&Layer>, image: &skia_safe::Image, w: f32, h: f32) {
        let weight = layer.mesh_ink_weight().clamp(0., 1.);
        if layer.mesh_outgoing() {
            if let Some(field) = self.lyric_field.as_mut() {
                field.previous = Some(image.clone());
                field.mix = weight;
            }
            return;
        }
        let m = self.canvas.local_to_device_as_3x3();
        self.lyric_field = None;
        if weight < 0.2
            || m.scale_x() <= 0.
            || m.scale_y() <= 0.
            || m.skew_x() != 0.
            || m.skew_y() != 0.
        {
            return;
        }
        let (x, y) =
            (image.width() as f32 / (w * m.scale_x()), image.height() as f32 / (h * m.scale_y()));
        let o = m.map_point(skia_safe::Point::default());
        self.lyric_field = Some(InkField {
            current: image.clone(),
            previous: None,
            origin: (-o.x * x, -o.y * y).into(),
            ratio: (x, y),
            opacity: weight,
            mix: 0.,
        });
    }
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
        let style = match layer.mesh_style().as_str() {
            "blur" => 1.,
            "gradient" => 2.,
            "animated_gradient" => 3.,
            "ambient" => 4.,
            "apple_music" => 5.,
            "fluid" => 6.,
            _ => 0.,
        };
        let entry = self.lyrics_targets.get_or_update_cache_entry(rc, Default::default);
        let mut buffers = entry.borrow_mut();
        let cache = buffers.field.get_or_insert_with(Default::default);
        let id = image.unique_id();
        if id != cache.source {
            cache.source = id;
            cache.blur = Default::default();
            cache.key = None;
        }
        let radius = layer.backdrop_radius().clamp(0., 128.);
        let photographic = style == 1. || style == 6.;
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
            w,
            h,
            style,
            layer.backdrop_saturation().clamp(0., 3.),
            radius / 48.,
            layer.mesh_feather() * scale,
            layer.mesh_beat().clamp(0., 1.),
        ];
        let mut bytes = [0u8; 68];
        for (dst, value) in bytes.chunks_exact_mut(4).zip(uniforms) {
            dst.copy_from_slice(&value.to_ne_bytes());
        }
        let dst = skia_safe::Rect::from_wh(w, h);
        let paint = self.default_paint().unwrap_or_default();
        if cache.key == Some(bytes) {
            if let Some(frame) = &cache.frame {
                self.remember_field(layer, frame, w, h);
                self.canvas.draw_image_rect_with_sampling_options(
                    frame,
                    None,
                    dst,
                    FilterMode::Linear,
                    &paint,
                );
                return true;
            }
        }
        let image = if photographic {
            let sigma =
                radius * scale * (image.width() as f32 / w).min(image.height() as f32 / h) * 0.5;
            let Some(filtered) = cache.blur.render(&image, sigma.min(48.), false, self.canvas)
            else {
                return false;
            };
            filtered
        } else {
            image
        };
        let Some(grid) =
            image.to_shader((TileMode::Clamp, TileMode::Clamp), FilterMode::Linear, None)
        else {
            return false;
        };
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
        let dims =
            ((w / 4.).ceil().clamp(1., 1024.) as i32, (h / 4.).ceil().clamp(1., 1024.) as i32);
        if cache.surface.as_ref().is_none_or(|s| (s.width(), s.height()) != dims) {
            cache.surface =
                self.canvas.new_surface(&skia_safe::ImageInfo::new_n32_premul(dims, None), None);
        }
        let Some(surface) = cache.surface.as_mut() else { return false };
        cache.frame = None;
        let canvas = surface.canvas();
        canvas.clear(skia_safe::Color::TRANSPARENT);
        canvas.save();
        canvas.scale((dims.0 as f32 / w, dims.1 as f32 / h));
        canvas.draw_rect(dst, skia_safe::Paint::default().set_shader(shader));
        canvas.restore();
        let frame = surface.image_snapshot();
        self.remember_field(layer, &frame, w, h);
        self.canvas.draw_image_rect_with_sampling_options(
            &frame,
            None,
            dst,
            FilterMode::Linear,
            &paint,
        );
        cache.frame = Some(frame);
        cache.key = Some(bytes);
        true
    }
}
