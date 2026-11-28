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
}
