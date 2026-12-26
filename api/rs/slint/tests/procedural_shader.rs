// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use i_slint_renderer_skia::{SkiaRenderer, SkiaSharedContext};
use slint::{
    ComponentHandle,
    platform::{Platform, PlatformError, Renderer, WindowAdapter},
};
use std::rc::{Rc, Weak};

slint::slint! {
    #[edition = "1.18"]
    export { ShaderCard } from "../../../../tools/viewer/tests/shader/card.slint";
}

struct Host;
struct Surface(slint::Window, SkiaRenderer);

impl Platform for Host {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(Rc::new_cyclic(|w: &Weak<Surface>| {
            Surface(
                slint::Window::new(w.clone()),
                SkiaRenderer::default_software(&SkiaSharedContext::default()),
            )
        }))
    }
}

impl WindowAdapter for Surface {
    fn window(&self) -> &slint::Window {
        &self.0
    }
    fn size(&self) -> slint::PhysicalSize {
        slint::LogicalSize::new(320., 160.).to_physical(self.0.scale_factor())
    }
    fn renderer(&self) -> &dyn Renderer {
        &self.1
    }
}

#[test]
fn updates_and_fallbacks() {
    slint::platform::set_platform(Box::new(Host)).unwrap();
    let card = ShaderCard::new().unwrap();
    card.show().unwrap();
    let capture = |phase| {
        card.set_phase(phase);
        let image = card.window().take_snapshot().unwrap();
        let pixel = |x: usize, y: usize| {
            let c = image.as_slice()[y * 320 + x];
            [c.r, c.g, c.b]
        };
        assert_eq!(pixel(50, 144), [21, 149, 115]);
        assert_eq!(pixel(160, 144), [19, 110, 116]);
        assert_eq!(pixel(270, 144), [21, 149, 115]);
        assert_eq!(pixel(240, 64), [255, 213, 112]);
        (pixel(8, 64), pixel(285, 64))
    };
    let first = capture(0.25);
    let second = capture(0.75);
    assert_ne!(first.0, second.0);
    assert_ne!(first.1, second.1);
    assert_eq!(first, capture(0.25));
}

slint::slint! {
    #[edition = "1.18"]
    export { EffectCard } from "../../../../tools/viewer/tests/shader/effect.slint";
}

#[test]
fn subtree_updates_preserve_input_and_backdrop() {
    use slint::platform::{PointerEventButton, WindowEvent};
    slint::platform::set_platform(Box::new(Host)).unwrap();
    let card = EffectCard::new().unwrap();
    card.show().unwrap();
    let capture = |phase, motion, left: usize| {
        card.set_phase(phase);
        card.set_motion(motion);
        let image = card.window().take_snapshot().unwrap();
        let pixel = |x: usize, y: usize| {
            let c = image.as_slice()[y * 320 + x];
            [c.r, c.g, c.b]
        };
        for x in 0..160 {
            let expected =
                if (left..left + 28).contains(&x) { [128, 48, 64] } else { [16, 16, 32] };
            assert_eq!(pixel(x, 124), expected, "x={x}, phase={phase}, motion={motion}");
        }
        // A conditional blur reads the scene underneath. A missing content slot
        // also bypasses the filter. Neither rectangle should move or disappear.
        assert_eq!(pixel(180, 124), [36, 202, 149]);
        assert_eq!(pixel(220, 124), [16, 16, 32]);
        assert_eq!(pixel(260, 124), [250, 184, 64]);
        assert_eq!(pixel(314, 48), [16, 16, 32]);
        assert_eq!(pixel(8, 8), [16, 16, 32]);
        image
    };
    let before = capture(0., 0., 12);
    let after = capture(1., 0., 52);
    for y in 20..76 {
        for x in 20..268 {
            assert_eq!(before.as_slice()[320 * y + x], after.as_slice()[320 * y + x + 40]);
        }
    }
    let click = |x| {
        let position = slint::LogicalPosition::new(x, 124.);
        let button = PointerEventButton::Left;
        card.window().dispatch_event(WindowEvent::PointerPressed { position, button });
        card.window().dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    click(64.);
    assert_eq!(card.get_hits(), 0);
    click(24.);
    assert_eq!(card.get_hits(), 1);
    capture(1., 1., 84);
    capture(0., 1., 44);
    let last = capture(0., 0., 12);
    assert_eq!(before.as_slice(), last.as_slice());

    // Change DPI without rebuilding the tree. Reusing the old target would
    // leave both the origin and the dimensions in the previous pixel grid.
    for scale_factor in [1.25, 1.5, 1.] {
        card.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
        let px = |v: usize| (v as f32 * scale_factor) as usize;
        let snapshot = |phase, motion| {
            card.set_phase(phase);
            card.set_motion(motion);
            card.window().take_snapshot().unwrap()
        };
        let a = snapshot(0., 0.);
        let b = snapshot(1., 0.);
        let c = snapshot(1., 1.);
        assert_eq!((a.width(), a.height()), (px(320) as u32, px(160) as u32));
        for y in px(20)..px(76) {
            let start = y * px(320) + px(20);
            let end = y * px(320) + px(268);
            assert_eq!(&a.as_slice()[start..end], &b.as_slice()[start + px(40)..end + px(40)]);
        }
        for (frame, left) in [(&a, 12), (&b, 52), (&c, 84)] {
            let line = &frame.as_slice()[px(124) * px(320)..][..px(320)];
            for (x, pixel) in line[..px(160)].iter().enumerate() {
                let expected = if (px(left)..px(left + 28)).contains(&x) { 128 } else { 16 };
                assert_eq!(pixel.r, expected, "scale={scale_factor}, x={x}");
            }
            assert_eq!(line[px(180)].g, 202);
            assert_eq!(line[px(260)].r, 250);
        }
    }
}
