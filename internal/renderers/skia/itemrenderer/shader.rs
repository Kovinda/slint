// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use super::*;
use skia_safe::{
    Data, RuntimeEffect,
    runtime_effect::{ChildType, uniform::Type},
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

const CAPACITY: usize = 32;

struct Program {
    source: SharedString,
    wrapper: bool,
    effect: Option<RuntimeEffect>,
    warned: Cell<bool>,
}

// Keep failed compilations too. Never retain a window, item, or texture here.
#[derive(Default)]
pub(crate) struct ShaderPrograms(RefCell<VecDeque<Rc<Program>>>);

impl ShaderPrograms {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    fn get(&self, source: SharedString, wrapper: bool) -> Rc<Program> {
        let mut entries = self.0.borrow_mut();
        if let Some(i) = entries.iter().position(|p| p.wrapper == wrapper && p.source == source)
            && let Some(hit) = entries.remove(i)
        {
            entries.push_front(hit.clone());
            return hit;
        }
        // Strip the resource name so Skia reports the original line numbers.
        let body = source
            .strip_prefix("// ")
            .and_then(|s| s.split_once('\n'))
            .map_or(source.as_str(), |(_, body)| body);
        let effect = compile(body, wrapper)
            .inspect_err(|err| {
                eprintln!(
                    "Shader {}: {err}",
                    source.lines().next().unwrap_or_default().trim_start_matches("// ")
                );
            })
            .ok();
        let program = Rc::new(Program { source, wrapper, effect, warned: Cell::new(false) });
        entries.push_front(program.clone());
        entries.truncate(CAPACITY);
        program
    }
}

fn compile(source: &str, wrapper: bool) -> Result<RuntimeEffect, String> {
    if source.is_empty() || source.len() > 64 * 1024 || source.contains('\0') {
        return Err("Invalid shader resource".into());
    }
    let effect = RuntimeEffect::make_for_shader(source, None)?;
    if wrapper != effect.find_child("content").is_some() {
        return Err("ShaderEffect requires uniform shader content, Shader forbids it".into());
    }
    for c in effect.children() {
        if c.ty() != ChildType::Shader || !matches!(c.name(), "image0" | "image1" | "content") {
            return Err(format!("Unsupported child {}", c.name()));
        }
    }
    for u in effect.uniforms() {
        let ty = match u.name() {
            "size" => Type::Float2,
            "contentOrigin" if wrapper => Type::Float2,
            "image0Size" | "image1Size" if effect.find_child(&u.name()[..6]).is_some() => {
                Type::Float2
            }
            "time" | "progress" | "intensity" | "scale" | "value0" | "value1" | "value2"
            | "value3" => Type::Float,
            "color0" | "color1" => Type::Float4,
            _ => return Err(format!("Unsupported uniform {}", u.name())),
        };
        if u.is_array()
            || u.ty() != ty
            || u.is_color() != (ty == Type::Float4)
            || u.offset() + u.size_in_bytes() > effect.uniform_size()
        {
            return Err(format!("Invalid binding for {}", u.name()));
        }
    }
    Ok(effect)
}

impl SkiaItemRenderer<'_> {
    pub(super) fn draw_program(
        &mut self,
        item: Pin<&i_slint_core::items::Shader>,
        rc: &ItemRc,
        size: LogicalSize,
        subtree: bool,
    ) -> bool {
        let scale = self.scale_factor.get();
        let (w, h) = (size.width * scale, size.height * scale);
        if !(scale.is_finite()
            && scale > 0.
            && w > 0.
            && h > 0.
            && w.ceil() * h.ceil() <= 4_194_304.)
        {
            return false;
        }
        let program = self.shader_programs.get(item.source(), subtree);
        let Some(effect) = &program.effect else { return false };
        // Read uniforms outside the child tracker. A phase change only recomposites.
        let content = if subtree {
            let Some(layer) = self.capture_children(rc) else { return false };
            Some(layer)
        } else {
            None
        };
        let Some(shader) = self.bind_shader(item, rc, effect, [w, h], content.as_ref()) else {
            if !program.warned.replace(true) {
                eprintln!(
                    "Shader {}: missing image or invalid input",
                    program.source.lines().next().unwrap_or_default().trim_start_matches("// ")
                );
            }
            return false;
        };
        let mut paint = self.default_paint().unwrap_or_default();
        paint.set_shader(shader).set_anti_alias(self.needs_anti_alias());
        self.canvas.draw_rect(skia_safe::Rect::from_wh(w, h), &paint);
        true
    }

    // Bound the input to the authored effect box, independent of the current
    // parent clip. A displacement can sample a child outside that clip.
    fn capture_children(&mut self, rc: &ItemRc) -> Option<(PhysicalPoint, skia_safe::Image)> {
        let cache = self.layer_cache;
        cache.get_or_update_cache_entry(rc, || {
            let bounds = i_slint_core::item_rendering::item_children_bounding_rect(
                rc,
                &WindowInner::from_pub(self.window).window_adapter(),
            )
            .intersection(&LogicalRect::from_size(rc.geometry().size))?;
            let origin = bounds.origin.cast() * self.scale_factor;
            let size = bounds.size.cast() * self.scale_factor;
            let target = self.create_layer_target(rc, size)?;
            Some((origin, self.render_into_layer(target, rc, bounds)))
        })
    }

    fn bind_shader(
        &self,
        item: Pin<&i_slint_core::items::Shader>,
        rc: &ItemRc,
        effect: &RuntimeEffect,
        size: [f32; 2],
        content: Option<&(PhysicalPoint, skia_safe::Image)>,
    ) -> Option<skia_safe::Shader> {
        let mut images = [[0.; 2]; 2];
        let mut children = Vec::with_capacity(effect.children().len());
        for c in effect.children() {
            if c.name() == "content" {
                let shader = content?.1.to_shader(
                    (TileMode::Decal, TileMode::Decal),
                    skia_safe::FilterMode::Linear,
                    None,
                )?;
                children.push(shader.into());
                continue;
            }
            let (slot, image) = match c.name() {
                "image0" => (0, item.image0()),
                "image1" => (1, item.image1()),
                _ => return None,
            };
            let resolve = |image: i_slint_core::graphics::Image| {
                crate::cached_image::as_skia_image(
                    image.clone(),
                    &|| LogicalSize::from_untyped(image.size().cast()),
                    ImageFit::Fill,
                    self.scale_factor,
                    1.,
                    self.canvas,
                    self.surface,
                )
            };
            // Each item has one image slot. Track only the primary CPU image
            // so changes to uniforms don't upload it again on every draw.
            use i_slint_core::graphics::ImageInner;
            let inner: &ImageInner = (&image).into();
            let img = if slot == 0 && matches!(inner, ImageInner::EmbeddedImage { .. }) {
                self.image_cache.get_or_update_cache_entry(rc, || resolve(item.image0()))
            } else {
                resolve(image)
            }?;
            images[slot] = [img.width() as f32, img.height() as f32];
            children.push(
                img.to_shader(
                    (TileMode::Decal, TileMode::Decal),
                    skia_safe::FilterMode::Linear,
                    None,
                )?
                .into(),
            );
        }
        // Use Skia's offsets, not declaration order. Only read properties the program uses.
        let mut data = vec![0; effect.uniform_size()];
        for u in effect.uniforms() {
            let values: &[f32] = match u.name() {
                "size" => &size,
                "contentOrigin" => &[content?.0.x, content?.0.y],
                "scale" => &[self.scale_factor.get()],
                "time" => &[item.time()],
                "progress" => &{
                    let progress = item.progress();
                    if !progress.is_finite() {
                        return None;
                    }
                    [progress.clamp(0., 1.)]
                },
                "intensity" => &[item.intensity()],
                "value0" => &[item.value0()],
                "value1" => &[item.value1()],
                "value2" => &[item.value2()],
                "value3" => &[item.value3()],
                "image0Size" => &images[0],
                "image1Size" => &images[1],
                "color0" | "color1" => &{
                    let c = if u.name() == "color0" { item.color0() } else { item.color1() }
                        .to_argb_f32();
                    [c.red, c.green, c.blue, c.alpha]
                },
                _ => return None,
            };
            if values.iter().any(|v| !v.is_finite())
                || u.size_in_bytes() != std::mem::size_of_val(values)
            {
                return None;
            }
            for (dst, v) in data[u.offset()..].chunks_exact_mut(4).zip(values) {
                dst.copy_from_slice(&v.to_ne_bytes());
            }
        }
        effect.make_shader(Data::new_copy(&data), &children, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_is_reused_across_uniform_updates_and_cleared_with_context() {
        let cache = ShaderPrograms::default();
        let source: SharedString =
            "uniform float progress; half4 main(float2 p) { return half4(progress); }".into();
        let first = cache.get(source.clone(), false);
        for step in 0..=100 {
            let entry = cache.get(source.clone(), false);
            assert!(Rc::ptr_eq(&entry, &first));
            let effect = entry.effect.as_ref().unwrap();
            let bytes = (step as f32 / 100.).to_ne_bytes();
            assert!(effect.make_shader(Data::new_copy(&bytes), &[], None).is_some());
        }
        cache.clear();
        assert!(!Rc::ptr_eq(&first, &cache.get(source, false)));
    }

    #[test]
    fn content_is_required_only_for_wrappers() {
        let cache = ShaderPrograms::default();
        let source: SharedString = "uniform shader content; uniform float2 contentOrigin; half4 main(float2 p) { return content.eval(p - contentOrigin); }".into();
        assert!(cache.get(source.clone(), false).effect.is_none());
        assert!(cache.get(source, true).effect.is_some());
        assert!(compile("half4 main(float2 p) { return half4(1); }", true).is_err());
        assert!(
            compile(
                "uniform float2 contentOrigin; half4 main(float2 p) { return half4(1); }",
                false
            )
            .is_err()
        );
    }

    #[test]
    fn reject_unknown_slots_and_cache_failures_with_a_bound() {
        let cache = ShaderPrograms::default();
        let bad = cache.get("bad".into(), false);
        assert!(bad.effect.is_none());
        assert!(Rc::ptr_eq(&bad, &cache.get("bad".into(), false)));
        for decl in [
            "float2 progress",
            "float extra",
            "float time[2]",
            "shader content",
            "float2 image1Size",
            "half4 color1",
            "int value0",
        ] {
            let source = format!("uniform {decl}; half4 main(float2 p) {{ return half4(1); }}");
            assert!(compile(&source, false).is_err(), "{decl}");
        }
        for i in 0..CAPACITY {
            cache.get(
                format!("half4 main(float2 p) {{ return half4(1); }} // {i}").as_str().into(),
                false,
            );
        }
        assert_eq!(cache.0.borrow().len(), CAPACITY);
        assert_eq!(Rc::strong_count(&bad), 1);
    }
}
