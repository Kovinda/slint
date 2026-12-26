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
        slint::PhysicalSize::new(320, 160)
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
