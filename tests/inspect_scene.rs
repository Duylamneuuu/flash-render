use flash_render::inspect::{codes, inspect_scene, inspect_scene_json, Severity};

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
fn golden_json_for_example_reports_predicted_frame_count() {
    assert_eq!(
        inspect_scene_json(include_str!("../examples/demo.json")),
        r#"{"version":1,"valid":true,"predicted_frames":24,"diagnostics":[]}"#
    );

    let inspection = inspect_scene(include_str!("../examples/demo.json"));
    assert!(inspection.valid());
    assert_eq!(inspection.predicted_frames(), Some(24));
    assert!(inspection.diagnostics().is_empty());
}

#[test]
fn golden_json_for_three_invalid_examples() {
    let malformed = r#"{"version":1"#;
    assert_eq!(
        inspect_scene_json(malformed),
        r#"{"version":1,"valid":false,"predicted_frames":null,"diagnostics":[{"code":"invalid-scene","severity":"error","node":null,"path":"$","frame":null,"hint":"Provide a valid scene v1 JSON document at $: expected ',' or '}' in object at character 13"}]}"#
    );

    let oversized = valid_scene().replace(r#""width": 160"#, r#""width": 8193"#);
    assert_eq!(
        inspect_scene_json(&oversized),
        r#"{"version":1,"valid":false,"predicted_frames":null,"diagnostics":[{"code":"resource-limit","severity":"error","node":null,"path":"$.width","frame":null,"hint":"Reduce the value within the documented scene limits at $.width: scene width 8193 exceeds maximum 8192"}]}"#
    );

    let negative_size_keyframe = valid_scene().replace(
        r#""keys":{"x":[[0,0],[23,144]]}"#,
        r#""keys":{"width":[[0,-1]]}"#,
    );
    assert_eq!(
        inspect_scene_json(&negative_size_keyframe),
        r#"{"version":1,"valid":false,"predicted_frames":null,"diagnostics":[{"code":"invalid-field","severity":"error","node":null,"path":"$.nodes[0].keys.width[0][1]","frame":null,"hint":"Correct the identified scene field at $.nodes[0].keys.width[0][1]: keyframe value must be non-negative"}]}"#
    );
}

#[test]
fn invalid_scene_reports_no_predicted_frame_count_or_node() {
    let input = valid_scene().replace("#FFA826", "FFA826");
    let inspection = inspect_scene(&input);
    assert!(!inspection.valid());
    assert_eq!(inspection.predicted_frames(), None);
    assert_eq!(inspection.diagnostics().len(), 1);
    let diagnostic = &inspection.diagnostics()[0];
    assert_eq!(diagnostic.code(), "invalid-field");
    assert_eq!(diagnostic.node(), None);
    assert_eq!(diagnostic.path(), "$.nodes[0].fill");
    assert_eq!(diagnostic.frame(), None);
    assert!(diagnostic.hint().contains("malformed color"));
}

#[test]
fn unknown_field_paths_preserve_punctuation_reserved_names_and_nesting() {
    for (key, expected_path) in [("x:y", "$.x:y"), ("a,b", "$.a,b"), ("scene", "$.scene")] {
        let input = valid_scene().replace(
            r#""version": 1, "width""#,
            &format!(r#""version": 1, "{key}":1, "width""#),
        );
        let inspection = inspect_scene(&input);
        assert!(!inspection.valid(), "{key} must be rejected");
        let diagnostic = &inspection.diagnostics()[0];
        assert_eq!(diagnostic.code(), codes::INVALID_FIELD, "key {key}");
        assert_eq!(diagnostic.severity(), Severity::Error, "key {key}");
        assert_eq!(diagnostic.path(), expected_path, "key {key}");
    }

    let nested = valid_scene().replace(r#""kind":"rect""#, r#""kind":"rect","x:y":1"#);
    let inspection = inspect_scene(&nested);
    let diagnostic = &inspection.diagnostics()[0];
    assert_eq!(diagnostic.code(), codes::INVALID_FIELD);
    assert_eq!(diagnostic.path(), "$.nodes[0].x:y");
}

#[test]
fn golden_json_for_unknown_field_containing_colon() {
    let input = valid_scene().replace(
        r#""version": 1, "width""#,
        r#""version": 1, "x:y":1, "width""#,
    );
    assert_eq!(
        inspect_scene_json(&input),
        r#"{"version":1,"valid":false,"predicted_frames":null,"diagnostics":[{"code":"invalid-field","severity":"error","node":null,"path":"$.x:y","frame":null,"hint":"Correct the identified scene field at $.x:y: unknown field"}]}"#
    );
}

#[test]
fn unknown_field_text_inside_node_kind_is_not_an_unknown_field_suffix() {
    let input = valid_scene().replace(r#""kind":"rect""#, r#""kind":"bad: unknown field""#);
    let inspection = inspect_scene(&input);
    let diagnostic = &inspection.diagnostics()[0];
    assert_eq!(diagnostic.code(), codes::INVALID_FIELD);
    assert_eq!(diagnostic.path(), "$.nodes[0].kind");
    assert!(diagnostic.hint().contains("unknown node kind"));
}

#[test]
fn unsupported_animated_property_paths_preserve_punctuation() {
    for (property, expected_path) in [
        ("x:y", "$.nodes[0].keys.x:y"),
        ("a,b", "$.nodes[0].keys.a,b"),
    ] {
        let keys = format!(r#""keys":{{"{property}":[[0,0]]}}"#);
        let input = valid_scene().replace(r#""keys":{"x":[[0,0],[23,144]]}"#, &keys);
        let inspection = inspect_scene(&input);
        let diagnostic = &inspection.diagnostics()[0];
        assert_eq!(
            diagnostic.code(),
            codes::INVALID_FIELD,
            "property {property}"
        );
        assert_eq!(diagnostic.path(), expected_path, "property {property}");
    }
}

#[test]
fn real_axis_and_pixel_limits_are_resource_limits() {
    for (width, height, expected_path, expected_text) in [
        (8193, 1, "$.width", "scene width"),
        (1, 8193, "$.height", "scene height"),
        (4096, 4097, "$", "scene pixels"),
    ] {
        let input = scene_with_dimensions(width, height);
        let inspection = inspect_scene(&input);
        let diagnostic = &inspection.diagnostics()[0];
        assert_eq!(diagnostic.code(), codes::RESOURCE_LIMIT, "{width}x{height}");
        assert_eq!(diagnostic.path(), expected_path, "{width}x{height}");
        assert!(
            diagnostic.hint().contains(expected_text),
            "{width}x{height}: {}",
            diagnostic.hint()
        );
    }
}

#[test]
fn exceeds_maximum_text_in_user_values_stays_invalid_field() {
    let malicious_kind =
        valid_scene().replace(r#""kind":"rect""#, r#""kind":"bad exceeds maximum""#);
    let inspection = inspect_scene(&malicious_kind);
    let diagnostic = &inspection.diagnostics()[0];
    assert_eq!(diagnostic.code(), codes::INVALID_FIELD);
    assert_eq!(diagnostic.path(), "$.nodes[0].kind");

    let duplicate_id = r##"{
      "version": 1, "width": 160, "height": 90, "fps": 24, "frames": 24,
      "background": "#0E1420",
      "nodes": [
        {"id":"dup exceeds maximum","kind":"rect","x":0,"y":0,"width":1,"height":1,"fill":"#FFFFFF"},
        {"id":"dup exceeds maximum","kind":"rect","x":0,"y":0,"width":1,"height":1,"fill":"#FFFFFF"}
      ]
    }"##;
    let inspection = inspect_scene(duplicate_id);
    let diagnostic = &inspection.diagnostics()[0];
    assert_eq!(diagnostic.code(), codes::INVALID_FIELD);
    assert_eq!(diagnostic.path(), "$.nodes[1].id");
    assert!(diagnostic.hint().contains("duplicate node id"));
}
