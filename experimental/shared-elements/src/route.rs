// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0
use super::{Bounds, Error};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Route {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Route {
    // Inputs use physical screen coordinates. Allocate once with room for
    // a quarter of the travel distance as spring overshoot and for the lift.
    pub fn fit<'a>(
        a: &'a Bounds,
        b: &'a Bounds,
        layers: impl IntoIterator<Item = &'a Bounds>,
        scale: f32,
    ) -> Result<Self, Error> {
        let mut left = f32::INFINITY;
        let mut top = left;
        let mut right = f32::NEG_INFINITY;
        let mut bottom = right;
        if !scale.is_finite() || scale <= 0. {
            return Err(Error::Geometry);
        }
        for r in [a, b].into_iter().chain(layers) {
            if ![r.x, r.y, r.w, r.h, r.radius, r.left, r.top, r.right, r.bottom]
                .into_iter()
                .all(f32::is_finite)
                || r.w <= r.left + r.right
                || r.h <= r.top + r.bottom
                || r.radius < 0.
            {
                return Err(Error::Geometry);
            }
            left = left.min(r.x);
            top = top.min(r.y);
            right = right.max(r.x + r.w);
            bottom = bottom.max(r.y + r.h);
        }
        let dx = ((a.x - b.x).abs() + (a.w - b.w).abs()) * 0.25 + 2.;
        let dy = ((a.y - b.y).abs() + (a.h - b.h).abs()) * 0.25 + 2.;
        let x = (left - dx).floor();
        let y = (top - dy - 12. * scale).floor();
        let w = (right + dx).ceil() - x;
        let h = (bottom + dy).ceil() - y;
        if x.abs() > 16_000_000.
            || y.abs() > 16_000_000.
            || w > 4096.
            || h > 4096.
            || w * h > 4_194_304.
        {
            return Err(Error::Geometry);
        }
        Ok(Self { x: x as i32, y: y as i32, w: w as u32, h: h as u32 })
    }
    pub fn local(self, mut b: Bounds, scale: f32) -> Bounds {
        b.x -= self.x as f32;
        b.y -= self.y as f32;
        for value in [
            &mut b.x,
            &mut b.y,
            &mut b.w,
            &mut b.h,
            &mut b.radius,
            &mut b.left,
            &mut b.right,
            &mut b.top,
            &mut b.bottom,
        ] {
            *value /= scale;
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: f32) -> Bounds {
        Bounds { x, y: -121.5, w: 96., h: 80., ..Default::default() }
    }
    #[test]
    fn negative_fractional_monitor() {
        let a = rect(-1532.75);
        let b = rect(-1040.);
        let route = Route::fit(&a, &b, None, 1.25).unwrap();
        let local = route.local(a.clone(), 1.25);
        assert_eq!(local.x * 1.25 + route.x as f32, a.x);
        assert!(local.y >= 12.);
        assert!(route.w < 1000);
    }
    #[test]
    fn bounded_routes() {
        for invalid in [
            rect(f32::NAN),
            rect(8192.),
            Bounds { left: 54., right: 42., ..rect(0.) },
            Bounds { h: 0., ..rect(0.) },
        ] {
            assert_eq!(Route::fit(&rect(0.), &invalid, None, 1.), Err(Error::Geometry));
        }
    }
    #[test]
    fn nested_clips_keep_source_crop() {
        let a = Bounds { left: 6., top: 12., right: 4., bottom: 8., ..rect(-120.) };
        let b = rect(10.);
        let route = Route::fit(&a, &b, Some(&rect(-240.)), 2.).unwrap();
        let local = route.local(a, 2.);
        assert_eq!((local.left, local.top, local.right, local.bottom), (3., 6., 2., 4.));
        assert!(route.x < -240);
    }

    #[test]
    fn companion_and_foreground_share_the_physical_route() {
        let a = rect(-40.);
        let b = rect(240.);
        let back = rect(-440.);
        let front = Bounds { left: 2.5, radius: 12.5, ..rect(540.) };
        for scale in [1., 1.25, 1.5, 2.] {
            let route = Route::fit(&a, &b, [&back, &front], scale).unwrap();
            assert!(route.x as f32 <= back.x);
            assert!((route.x as f32 + route.w as f32) >= front.x + front.w);
            let local = route.local(front.clone(), scale);
            assert!((local.x * scale + route.x as f32 - front.x).abs() < 0.001);
            assert!((local.radius * scale - front.radius).abs() < 0.001);
            assert!((local.left * scale - front.left).abs() < 0.001);
        }
        assert_eq!(Route::fit(&a, &b, [&back, &rect(8192.)], 1.), Err(Error::Geometry));
    }
}
