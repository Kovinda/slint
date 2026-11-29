// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// Run with SLINT_ENABLE_EXPERIMENTAL_FEATURES=tree-css.
slint::slint! {
    #[edition = "1.19"]
    component Label inherits Rectangle {
        in property <brush> ink;
        out property <brush> effective: caption.color;
        caption := Text { color: root.ink; }
    }

    export component Fixture inherits Window {
        in property <brush> ink: #003344;
        in property <bool> active;
        out property <brush> in-row: inner.effective;
        out property <brush> in-footer: footer.effective;
        out property <brush> row-paint: row.background;
        out property <length> row-width: row.width;
        out property <length> caption-size: raw.font-size;
        out property <int> caption-weight: raw.font-weight;
        out property <string> caption-family: raw.font-family;
        out property <string> authored-context: logical-caption.css-context;
        row := Rectangle {
            property <bool> css-layout: true;
            property <string> css-class: "device";
            property <string> css-state: root.active ? "hover" : "";
            width: 80px;
            inner := Label { ink: root.ink; }
        }
        footer := Label { ink: root.ink; }
        raw := Text {
            font-size: 16px;
            font-weight: 400;
            font-family: "Segoe UI";
        }
        logical-caption := Rectangle {
            property <string> css-context;
            property <string> css-class: "logical-caption";
        }
    }

    component DeviceLabel inherits Rectangle {
        caption := Text {
            x: 8px;
            y: 0px;
            text: "Device";
            font-size: 20px;
            color: #1080ff;
        }
    }

    export component RepeatedFixture inherits Window {
        width: 180px;
        height: 96px;
        background: #ffffff;

        for index in 2 : Rectangle {
            property <string> css-class: "device";
            x: 0px;
            y: index * 32px;
            width: parent.width;
            height: 32px;
            DeviceLabel {}
            TouchArea {}
        }

        footer := DeviceLabel {
            x: 0px;
            y: 64px;
            width: parent.width;
            height: 32px;
        }
    }
}

#[test]
fn hot_reload_respects_actual_ancestry_and_restores_the_live_binding() {
    let fixture = Fixture::new().unwrap();
    let color = |r, g, b| slint::Brush::from(slint::Color::from_rgb_u8(r, g, b));
    let original = color(0, 0x33, 0x44);
    let override_color = color(0xaa, 0xbb, 0xcc);
    let updated = color(0x11, 0x22, 0x33);
    assert_eq!(fixture.get_in_row(), original);
    slint::set_tree_stylesheet(".device:hover > Label #caption { color: #aabbcc }").unwrap();
    assert_eq!(fixture.get_in_row(), original);
    fixture.set_active(true);
    if !option_env!("SLINT_ENABLE_EXPERIMENTAL_FEATURES")
        .is_some_and(|features| features.split(',').any(|item| item.trim() == "tree-css"))
    {
        assert_eq!(fixture.get_in_row(), original, "opt-in is required");
        return;
    }
    assert_eq!(fixture.get_in_row(), override_color);
    assert_eq!(fixture.get_in_footer(), original);
    fixture.set_ink(updated.clone());
    assert_eq!(fixture.get_in_row(), override_color);
    assert!(slint::set_tree_stylesheet("Text { color: invalid }").is_err());
    assert_eq!(fixture.get_in_row(), override_color);
    slint::set_tree_stylesheet("").unwrap();
    assert_eq!(fixture.get_in_row(), updated);
    assert_eq!(fixture.get_in_footer(), updated);
    assert!(
        fixture
            .get_authored_context()
            .as_str()
            .contains("Rectangle|logical-caption|logical-caption|")
    );

    slint::set_tree_stylesheet(
        "/* comment */ .device { width: 120px; background: linear-gradient(to right, #112233, #445566) }
         #raw { font-family: 'Consolas'; font-size: 18px; font-weight: 700 }
         Text { font-size: 12px }",
    ).unwrap();
    assert!(matches!(fixture.get_row_paint(), slint::Brush::LinearGradient(_)));
    assert_eq!(fixture.get_row_width(), 120.);
    assert_eq!(fixture.get_caption_size(), 18.);
    assert_eq!(fixture.get_caption_weight(), 700);
    assert_eq!(fixture.get_caption_family().as_str(), "Consolas");
    slint::set_tree_stylesheet("").unwrap();
    assert_eq!(fixture.get_row_width(), 80.);
    assert_eq!(fixture.get_caption_size(), 16.);
    assert_eq!(fixture.get_caption_weight(), 400);
    assert_eq!(fixture.get_caption_family().as_str(), "Segoe UI");

    check_repeated_hover();
}

fn check_repeated_hover() {
    use slint::{ComponentHandle, LogicalPosition, Timer, platform::WindowEvent};
    use std::time::Duration;

    let fixture = RepeatedFixture::new().unwrap();
    fixture.show().unwrap();
    let handle = fixture.as_weak();
    Timer::single_shot(Duration::from_millis(50), move || {
        let fixture = handle.upgrade().unwrap();
        let window = fixture.window();
        slint::set_tree_stylesheet(".device:hover > DeviceLabel #caption { color: #ff0010 }")
            .unwrap();
        let sample = |y| {
            window.dispatch_event(WindowEvent::PointerMoved {
                position: LogicalPosition::new(12., y),
            });
            let pixels = window.take_snapshot().unwrap();
            let stride = pixels.width() as usize * 4;
            let row_height = 32. * window.scale_factor();
            let mut red = [0; 3];
            let mut blue = [0; 3];
            for (y, scanline) in pixels.as_bytes().chunks_exact(stride).enumerate() {
                let index = (y as f32 / row_height) as usize;
                if index < 3 {
                    for &[r, g, b, _] in scanline.as_chunks::<4>().0 {
                        red[index] += usize::from(r > 175 && g < 100 && b < 100);
                        blue[index] += usize::from(r < 100 && g < 175 && b > 175);
                    }
                }
            }
            (red.map(|n| n > 0), blue.map(|n| n > 0))
        };
        assert_eq!(sample(8.), ([true, false, false], [false, true, true]));
        assert_eq!(sample(40.), ([false, true, false], [true, false, true]));
        assert_eq!(sample(72.), ([false; 3], [true; 3]));
        slint::set_tree_stylesheet("").unwrap();
        slint::quit_event_loop().unwrap();
    });
    slint::run_event_loop().unwrap();
    fixture.hide().unwrap();
}
