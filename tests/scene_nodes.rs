use flash_render::geometry::AffineTransform;
use flash_render::scene::{
    parse, GroupBlendMode, NodeKind, SceneRepeat, TextAlign, MAX_GROUP_DEPTH,
};

fn scene_with_nodes(nodes: &str) -> String {
    format!(
        r##"{{"version":1,"width":160,"height":90,"fps":24,"frames":48,"background":"#0E1420","nodes":{nodes}}}"##
    )
}

fn simple_rect(id: &str) -> String {
    format!(r##"{{"id":"{id}","kind":"rect","x":1,"y":2,"width":3,"height":4,"fill":"#FFFFFF"}}"##)
}

fn group_chain(depth: usize) -> String {
    if depth == 0 {
        return simple_rect("leaf");
    }
    format!(
        r##"{{"id":"g{depth}","kind":"group","x":0,"y":0,"width":10,"height":10,"children":[{}]}}"##,
        group_chain(depth - 1)
    )
}

#[test]
fn rect_only_v1_fixtures_keep_working() {
    let demo = parse(include_str!("../examples/demo.json")).unwrap();
    assert_eq!(demo.nodes.len(), 1);
    assert_eq!(demo.nodes[0].kind(), NodeKind::Rect);
    assert!(demo.nodes[0].as_rect().is_some());

    let small = parse(include_str!("../examples/bench/small.json")).unwrap();
    assert_eq!(small.nodes.len(), 3);
    assert!(small.nodes.iter().all(|node| node.kind() == NodeKind::Rect));
}

#[test]
fn parses_tagged_circle_image_text_and_nested_group_nodes() {
    let input = scene_with_nodes(
        r##"[
          {"id":"orb","kind":"circle","x":20.5,"y":10,"radius":4.5,"fill":"#FF000080","keys":{"radius":[[0,4.5],[47,8]]}},
          {"id":"sprite","kind":"image","x":2,"y":3,"width":16,"height":8,"source":"assets/sprites/hero.png"},
          {"id":"caption","kind":"text","x":4,"y":5,"text":"hi\nthere","fill":"#FFFFFF","size":2,"width":40,"align":"center"},
          {"id":"outer","kind":"group","x":5,"y":6,"width":40,"height":30,"opacity":0.75,"blend":"multiply","offset":-2,
           "repeat":{"start":0,"end":12},"transform":{"a":0,"b":1,"c":-1,"d":0,"e":0,"f":0},
           "keys":{"x":[[0,5],[47,20]],"opacity":[[0,0.75],[47,1]]},
           "children":[
             {"id":"child","kind":"rect","x":1,"y":2,"width":3,"height":4,"fill":"#00FF00"},
             {"id":"inner","kind":"group","x":0,"y":0,"width":0,"height":0,"children":[]}
           ]}
        ]"##,
    );
    let scene = parse(&input).unwrap();
    assert_eq!(scene.nodes.len(), 4);

    let circle = scene.nodes[0].as_circle().unwrap();
    assert_eq!(scene.nodes[0].kind(), NodeKind::Circle);
    assert_eq!((circle.x, circle.y, circle.radius), (20.5, 10.0, 4.5));
    assert_eq!(circle.keys["radius"], vec![(0, 4.5), (47, 8.0)]);

    let image = scene.nodes[1].as_image().unwrap();
    assert_eq!(scene.nodes[1].kind(), NodeKind::Image);
    assert_eq!(image.source, "assets/sprites/hero.png");
    assert_eq!((image.width, image.height), (16.0, 8.0));

    let text = scene.nodes[2].as_text().unwrap();
    assert_eq!(scene.nodes[2].kind(), NodeKind::Text);
    assert_eq!(text.text, "hi\nthere");
    assert_eq!(text.size, 2.0);
    assert_eq!(text.width, Some(40.0));
    assert_eq!(text.align, TextAlign::Center);

    let group = scene.nodes[3].as_group().unwrap();
    assert_eq!(scene.nodes[3].kind(), NodeKind::Group);
    assert_eq!(group.opacity, 0.75);
    assert_eq!(group.blend, GroupBlendMode::Multiply);
    assert_eq!(group.offset, -2);
    assert_eq!(group.repeat, Some(SceneRepeat { start: 0, end: 12 }));
    assert_eq!(
        group.transform,
        Some(AffineTransform::new(0.0, 1.0, -1.0, 0.0, 0.0, 0.0).unwrap())
    );
    assert_eq!(group.children.len(), 2);
    assert_eq!(group.children[0].kind(), NodeKind::Rect);
    assert_eq!(group.children[1].kind(), NodeKind::Group);
    assert_eq!(group.children[1].as_group().unwrap().children.len(), 0);
    assert_eq!(group.keys["x"], vec![(0, 5.0), (47, 20.0)]);
}

#[test]
fn tagged_nodes_have_defaults_and_zero_size_boundaries() {
    let input = scene_with_nodes(
        r##"[
          {"id":"dot","kind":"circle","x":0,"y":0,"radius":0,"fill":"#FFFFFF"},
          {"id":"empty-image","kind":"image","x":0,"y":0,"width":0,"height":0,"source":"empty.png"},
          {"id":"empty-text","kind":"text","x":0,"y":0,"text":"","fill":"#FFFFFF"},
          {"id":"empty-group","kind":"group","x":0,"y":0,"width":0,"height":0,"offset":-7,"children":[]}
        ]"##,
    );
    let scene = parse(&input).unwrap();
    assert_eq!(scene.nodes[0].as_circle().unwrap().radius, 0.0);
    assert_eq!(scene.nodes[1].as_image().unwrap().width, 0.0);
    let text = scene.nodes[2].as_text().unwrap();
    assert_eq!(text.size, 1.0);
    assert_eq!(text.width, None);
    assert_eq!(text.align, TextAlign::Left);
    let group = scene.nodes[3].as_group().unwrap();
    assert_eq!(group.opacity, 1.0);
    assert_eq!(group.blend, GroupBlendMode::SourceOver);
    assert_eq!(group.offset, -7);
    assert_eq!(group.repeat, None);
    assert_eq!(group.transform, None);
}

#[test]
fn group_offset_preserves_exact_signed_integer_boundaries() {
    for (raw, expected) in [
        ("-9007199254740993", -9007199254740993_i64),
        ("-9223372036854775808", i64::MIN),
        ("9223372036854775807", i64::MAX),
    ] {
        let input = scene_with_nodes(&format!(
            r##"[{{"id":"g","kind":"group","x":0,"y":0,"width":1,"height":1,"offset":{raw},"children":[]}}]"##
        ));
        let scene = parse(&input).unwrap();
        assert_eq!(scene.nodes[0].as_group().unwrap().offset, expected);
    }

    for raw in ["-9223372036854775809", "9223372036854775808", "1.0", "1e3"] {
        let input = scene_with_nodes(&format!(
            r##"[{{"id":"g","kind":"group","x":0,"y":0,"width":1,"height":1,"offset":{raw},"children":[]}}]"##
        ));
        let err = parse(&input).expect_err("non-exact or out-of-range offset must fail");
        assert!(err.contains("nodes[0].offset"), "{raw}: {err}");
    }
}

#[test]
fn group_depth_boundary_accepts_eight_and_rejects_nine_levels() {
    let accepted = scene_with_nodes(&format!("[{}]", group_chain(MAX_GROUP_DEPTH)));
    assert!(parse(&accepted).is_ok());

    let rejected = scene_with_nodes(&format!("[{}]", group_chain(MAX_GROUP_DEPTH + 1)));
    let err = parse(&rejected).expect_err("ninth group level must fail");
    assert!(err.contains("group nesting exceeds maximum depth"), "{err}");
    assert!(err.contains(".kind"), "{err}");
}

#[test]
fn duplicate_ids_are_rejected_across_nested_groups_with_full_path() {
    let input = scene_with_nodes(&format!(
        r##"[{},{{"id":"outer","kind":"group","x":0,"y":0,"width":10,"height":10,"children":[{}]}}]"##,
        simple_rect("same"),
        simple_rect("same")
    ));
    let err = parse(&input).expect_err("duplicate nested id must fail");
    assert!(err.contains("nodes[1].children[0].id"), "{err}");
    assert!(err.contains("duplicate"), "{err}");
}

#[test]
fn image_sources_are_project_relative_and_non_escaping() {
    for source in [
        "asset.png",
        "assets/nested/sprite.png",
        "name with spaces.png",
    ] {
        let input = scene_with_nodes(&format!(
            r##"[{{"id":"image","kind":"image","x":0,"y":0,"width":1,"height":1,"source":"{source}"}}]"##
        ));
        assert!(parse(&input).is_ok(), "{source} should be accepted");
    }

    for source in [
        "/tmp/asset.png",
        "../asset.png",
        "assets/../asset.png",
        "https://example.invalid/asset.png",
        "C:/asset.png",
        "assets//asset.png",
        "./asset.png",
        "bad\\u0000name.png",
    ] {
        let input = scene_with_nodes(&format!(
            r##"[{{"id":"image","kind":"image","x":0,"y":0,"width":1,"height":1,"source":"{source}"}}]"##
        ));
        let err = parse(&input).expect_err("unsafe source must fail");
        assert!(err.contains("nodes[0].source"), "{source}: {err}");
    }
}

#[test]
fn invalid_circle_text_group_and_keyframe_values_report_field_paths() {
    let circle = scene_with_nodes(
        r##"[{"id":"c","kind":"circle","x":0,"y":0,"radius":-1,"fill":"#FFFFFF"}]"##,
    );
    let err = parse(&circle).expect_err("negative radius must fail");
    assert!(err.contains("nodes[0].radius"), "{err}");

    let circle_keys = scene_with_nodes(
        r##"[{"id":"c","kind":"circle","x":0,"y":0,"radius":1,"fill":"#FFFFFF","keys":{"radius":[[0,-1]]}}]"##,
    );
    let err = parse(&circle_keys).expect_err("negative radius key must fail");
    assert!(err.contains("nodes[0].keys.radius[0][1]"), "{err}");

    let wrong_key = scene_with_nodes(
        r##"[{"id":"c","kind":"circle","x":0,"y":0,"radius":1,"fill":"#FFFFFF","keys":{"width":[[0,1]]}}]"##,
    );
    let err = parse(&wrong_key).expect_err("unsupported circle key must fail");
    assert!(err.contains("nodes[0].keys.width"), "{err}");

    let text_align = scene_with_nodes(
        r##"[{"id":"t","kind":"text","x":0,"y":0,"text":"x","fill":"#FFFFFF","align":"justify"}]"##,
    );
    let err = parse(&text_align).expect_err("bad align must fail");
    assert!(err.contains("nodes[0].align"), "{err}");

    let text_size = scene_with_nodes(
        r##"[{"id":"t","kind":"text","x":0,"y":0,"text":"x","fill":"#FFFFFF","size":0}]"##,
    );
    let err = parse(&text_size).expect_err("zero size must fail");
    assert!(err.contains("nodes[0].size"), "{err}");

    let group_opacity = scene_with_nodes(
        r##"[{"id":"g","kind":"group","x":0,"y":0,"width":1,"height":1,"opacity":1.1,"children":[]}]"##,
    );
    let err = parse(&group_opacity).expect_err("opacity above one must fail");
    assert!(err.contains("nodes[0].opacity"), "{err}");

    let group_key = scene_with_nodes(
        r##"[{"id":"g","kind":"group","x":0,"y":0,"width":1,"height":1,"children":[],"keys":{"opacity":[[0,-0.1]]}}]"##,
    );
    let err = parse(&group_key).expect_err("opacity key outside range must fail");
    assert!(err.contains("nodes[0].keys.opacity[0][1]"), "{err}");
}

#[test]
fn invalid_group_blend_repeat_offset_transform_and_nested_fields_are_rejected() {
    let blend = scene_with_nodes(
        r##"[{"id":"g","kind":"group","x":0,"y":0,"width":1,"height":1,"blend":"screen","children":[]}]"##,
    );
    let err = parse(&blend).expect_err("unknown blend must fail");
    assert!(err.contains("nodes[0].blend"), "{err}");

    for repeat in [r#"{"start":4,"end":4}"#, r#"{"start":0,"end":49}"#] {
        let input = scene_with_nodes(&format!(
            r##"[{{"id":"g","kind":"group","x":0,"y":0,"width":1,"height":1,"repeat":{repeat},"children":[]}}]"##
        ));
        let err = parse(&input).expect_err("invalid repeat must fail");
        assert!(err.contains("nodes[0].repeat.end"), "{err}");
    }

    let offset = scene_with_nodes(
        r##"[{"id":"g","kind":"group","x":0,"y":0,"width":1,"height":1,"offset":1.5,"children":[]}]"##,
    );
    let err = parse(&offset).expect_err("fractional offset must fail");
    assert!(err.contains("nodes[0].offset"), "{err}");

    let transform = scene_with_nodes(
        r##"[{"id":"g","kind":"group","x":0,"y":0,"width":1,"height":1,"transform":{"a":1},"children":[]}]"##,
    );
    let err = parse(&transform).expect_err("incomplete transform must fail");
    assert!(err.contains("nodes[0].transform"), "{err}");

    let nested_unknown = scene_with_nodes(
        r##"[{"id":"g","kind":"group","x":0,"y":0,"width":1,"height":1,"children":[{"id":"r","kind":"rect","x":0,"y":0,"width":1,"height":1,"fill":"#FFFFFF","extra":true}]}]"##,
    );
    let err = parse(&nested_unknown).expect_err("nested unknown field must fail");
    assert!(err.contains("nodes[0].children[0].extra"), "{err}");
}
