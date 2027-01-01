use flash_render::scene::{parse, NodeKind};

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

#[test]
fn loads_examples_demo_json() {
    let scene = parse(include_str!("../examples/demo.json")).unwrap();
    assert_eq!((scene.width, scene.height), (160, 90));
    assert_eq!((scene.fps, scene.frames), (24, 24));
    assert_eq!(scene.background, "#0E1420");
    assert_eq!(scene.nodes.len(), 1);
    let node = scene.nodes[0].as_rect().unwrap();
    assert_eq!(scene.nodes[0].kind(), NodeKind::Rect);
    assert_eq!(node.id, "sun");
    assert_eq!(
        (node.x, node.y, node.width, node.height),
        (0.0, 37.0, 16.0, 16.0)
    );
    assert_eq!(node.keys["x"], vec![(0, 0.0), (23, 144.0)]);
}

#[test]
fn rejects_unknown_node_kind_with_field_path() {
    let input = valid_scene().replace(r#""kind":"rect""#, r#""kind":"sprite""#);
    let err = parse(&input).expect_err("unknown kind must fail");
    assert!(err.contains("nodes[0].kind"), "{err}");
    assert!(err.contains("unknown node kind"), "{err}");
}

#[test]
fn rejects_duplicate_ids_at_second_node_path() {
    let input = valid_scene().replace(
        "    ]",
        r##",{"id":"sun","kind":"rect","x":1,"y":2,"width":3,"height":4,"fill":"#fff"}
      ]"##,
    );
    let err = parse(&input).expect_err("duplicate ids must fail");
    assert!(err.contains("nodes[1].id"), "{err}");
    assert!(err.contains("duplicate"), "{err}");
}

#[test]
fn fps_boundaries_are_inclusive_and_outside_values_rejected() {
    for fps in [1, 240] {
        let input = valid_scene().replace(r#""fps": 24"#, &format!(r#""fps": {fps}"#));
        assert!(parse(&input).is_ok(), "fps {fps} should parse");
    }
    for fps in [0, 241] {
        let input = valid_scene().replace(r#""fps": 24"#, &format!(r#""fps": {fps}"#));
        let err = parse(&input).expect_err("invalid fps must fail");
        assert!(err.contains("fps"), "{err}");
    }
}

#[test]
fn rejects_zero_frames_and_zero_scene_dimensions() {
    for (field, before, after) in [
        ("frames", r#""frames": 24"#, r#""frames": 0"#),
        ("width", r#""width": 160"#, r#""width": 0"#),
        ("height", r#""height": 90"#, r#""height": 0"#),
    ] {
        let input = valid_scene().replace(before, after);
        let err = parse(&input).expect_err("zero boundary must fail");
        assert!(err.contains(field), "{err}");
    }
}

#[test]
fn rejects_invalid_keyframes_with_field_paths() {
    let duplicate = valid_scene().replace(r#"[[0,0],[23,144]]"#, r#"[[0,0],[0,1]]"#);
    let err = parse(&duplicate).expect_err("duplicate keyframe times must fail");
    assert!(err.contains("nodes[0].keys.x[1]"), "{err}");

    let outside = valid_scene().replace(r#"[[0,0],[23,144]]"#, r#"[[0,0],[24,144]]"#);
    let err = parse(&outside).expect_err("out-of-range keyframe must fail");
    assert!(err.contains("nodes[0].keys.x[1]"), "{err}");

    let empty = valid_scene().replace(r#"[[0,0],[23,144]]"#, r#"[]"#);
    let err = parse(&empty).expect_err("empty keyframe track must fail");
    assert!(err.contains("nodes[0].keys.x"), "{err}");
}

#[test]
fn rejects_negative_rectangle_dimensions_and_unknown_animated_properties() {
    let negative = valid_scene().replace(r#""width":16"#, r#""width":-1"#);
    let err = parse(&negative).expect_err("negative width must fail");
    assert!(err.contains("nodes[0].width"), "{err}");

    let unknown_key = valid_scene().replace(r#""keys":{"x":"#, r#""keys":{"opacity":"#);
    let err = parse(&unknown_key).expect_err("unsupported animated property must fail");
    assert!(err.contains("nodes[0].keys.opacity"), "{err}");
}

#[test]
fn malformed_json_and_out_of_range_numbers_are_rejected() {
    assert!(parse("not json").is_err());
    let huge = valid_scene().replace(r#""x":0"#, r#""x":1e999"#);
    assert!(parse(&huge).is_err());
}
