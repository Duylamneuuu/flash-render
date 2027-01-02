use flash_render::scene::parse;

fn valid_scene() -> &'static str {
    r##"{
      "version": 1, "width": 160, "height": 90, "fps": 24, "frames": 24,
      "background": "#0E1420",
      "nodes": [
        {"id":"sun","kind":"rect","x":0,"y":37,"width":16,"height":16,"fill":"#FFA826",
         "keys":{"x":[[0,0],[23,144]]}}
      ]
    }"##
}

fn scene_with_dimensions(width: u32, height: u32) -> String {
    valid_scene()
        .replace(r#""width": 160"#, &format!(r#""width": {width}"#))
        .replace(r#""height": 90"#, &format!(r#""height": {height}"#))
}

#[test]
fn accepts_axis_and_pixel_boundaries() {
    for (width, height) in [(8192, 1), (1, 8192), (4096, 4096)] {
        let input = scene_with_dimensions(width, height);
        assert!(
            parse(&input).is_ok(),
            "{width}x{height} should be inside scene limits"
        );
    }
}

#[test]
fn rejects_oversized_dimensions_with_field_paths() {
    for (width, height, field) in [
        (8193, 1, "width"),
        (1, 8193, "height"),
        (4096, 4097, "width,height"),
    ] {
        let input = scene_with_dimensions(width, height);
        let err = parse(&input).expect_err("oversized dimensions must fail");
        assert!(
            err.contains(field) && err.contains("exceeds maximum"),
            "unexpected error for {width}x{height}: {err}"
        );
    }
}

#[test]
fn rejects_malformed_colors_with_field_paths() {
    for color in ["0E1420", "#12345", "#GG0000"] {
        let input = valid_scene().replace("#0E1420", color);
        let err = parse(&input).expect_err("malformed background must fail");
        assert!(
            err.contains("background") && err.contains("malformed color"),
            "unexpected background error for {color}: {err}"
        );
    }

    for color in ["FFA826", "#FFF", "#GG0000FF"] {
        let input = valid_scene().replace("#FFA826", color);
        let err = parse(&input).expect_err("malformed fill must fail");
        assert!(
            err.contains("nodes[0].fill") && err.contains("malformed color"),
            "unexpected fill error for {color}: {err}"
        );
    }
}

#[test]
fn accepts_eight_digit_hex_colors() {
    let input = valid_scene()
        .replace("#0E1420", "#0E1420FF")
        .replace("#FFA826", "#FFA82680");
    let scene = parse(&input).unwrap();
    assert_eq!(scene.background, "#0E1420FF");
    assert_eq!(scene.nodes[0].as_rect().unwrap().fill, "#FFA82680");
}

#[test]
fn rejects_negative_width_and_height_keyframes_with_full_paths() {
    for (property, expected_path) in [
        ("width", "nodes[0].keys.width[0][1]"),
        ("height", "nodes[0].keys.height[0][1]"),
    ] {
        let keys = format!(r#""keys":{{"{property}":[[0,-1]]}}"#);
        let input = valid_scene().replace(r#""keys":{"x":[[0,0],[23,144]]}"#, &keys);
        let err = parse(&input).expect_err("negative size keyframe must fail");
        assert!(
            err.contains(expected_path) && err.contains("non-negative"),
            "unexpected error for {property}: {err}"
        );
    }
}

#[test]
fn accepts_zero_size_and_negative_position_keyframes() {
    let input = valid_scene().replace(
        r#""keys":{"x":[[0,0],[23,144]]}"#,
        r#""keys":{"x":[[0,-8]],"y":[[0,-4]],"width":[[0,0]],"height":[[0,0]]}"#,
    );
    assert!(parse(&input).is_ok());
}
