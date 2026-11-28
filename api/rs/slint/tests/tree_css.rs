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
        row := Rectangle {
            property <string> css-class: "device";
            property <string> css-state: root.active ? "hover" : "";
            inner := Label { ink: root.ink; }
        }
        footer := Label { ink: root.ink; }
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
            property <string> css-state: hit.has-hover ? "hover" : "";
            x: 0px;
            y: index * 32px;
            width: parent.width;
            height: 32px;
            DeviceLabel {}
            hit := TouchArea {}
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
