use flash_render::scene::{parse, NodeKind, SCENE_V1_SCHEMA_JSON};

const POSITIVE_FIXTURES: &[(&str, &str)] = &[
    (
        "rect-legacy",
        include_str!("../fixtures/scene/v1/positive/rect-legacy.json"),
    ),
    (
        "all-node-kinds",
        include_str!("../fixtures/scene/v1/positive/all-node-kinds.json"),
    ),
    (
        "numeric-boundaries",
        include_str!("../fixtures/scene/v1/positive/numeric-boundaries.json"),
    ),
    (
        "group-depth-boundary",
        include_str!("../fixtures/scene/v1/positive/group-depth-boundary.json"),
    ),
];

const NEGATIVE_FIXTURES: &[(&str, &str, &str)] = &[
    (
        "unsupported-version",
        include_str!("../fixtures/scene/v1/negative/unsupported-version.json"),
        include_str!("../fixtures/scene/v1/negative/unsupported-version.expected.txt"),
    ),
    (
        "malformed-background",
        include_str!("../fixtures/scene/v1/negative/malformed-background.json"),
        include_str!("../fixtures/scene/v1/negative/malformed-background.expected.txt"),
    ),
    (
        "trailing-newline-background",
        include_str!("../fixtures/scene/v1/negative/trailing-newline-background.json"),
        include_str!("../fixtures/scene/v1/negative/trailing-newline-background.expected.txt"),
    ),
    (
        "unknown-node-kind",
        include_str!("../fixtures/scene/v1/negative/unknown-node-kind.json"),
        include_str!("../fixtures/scene/v1/negative/unknown-node-kind.expected.txt"),
    ),
    (
        "duplicate-id",
        include_str!("../fixtures/scene/v1/negative/duplicate-id.json"),
        include_str!("../fixtures/scene/v1/negative/duplicate-id.expected.txt"),
    ),
    (
        "negative-width-keyframe",
        include_str!("../fixtures/scene/v1/negative/negative-width-keyframe.json"),
        include_str!("../fixtures/scene/v1/negative/negative-width-keyframe.expected.txt"),
    ),
    (
        "unsupported-keyframe-property",
        include_str!("../fixtures/scene/v1/negative/unsupported-keyframe-property.json"),
        include_str!("../fixtures/scene/v1/negative/unsupported-keyframe-property.expected.txt"),
    ),
    (
        "escaping-image-source",
        include_str!("../fixtures/scene/v1/negative/escaping-image-source.json"),
        include_str!("../fixtures/scene/v1/negative/escaping-image-source.expected.txt"),
    ),
    (
        "invalid-text-align",
        include_str!("../fixtures/scene/v1/negative/invalid-text-align.json"),
        include_str!("../fixtures/scene/v1/negative/invalid-text-align.expected.txt"),
    ),
    (
        "group-depth-nine",
        include_str!("../fixtures/scene/v1/negative/group-depth-nine.json"),
        include_str!("../fixtures/scene/v1/negative/group-depth-nine.expected.txt"),
    ),
];

#[test]
fn published_schema_is_embedded_and_declares_v1_shape() {
    assert_eq!(
        SCENE_V1_SCHEMA_JSON,
        include_str!("../docs/scene/v1.schema.json")
    );
    for required in [
        "http://json-schema.org/draft-07/schema#",
        "\"title\": \"FLASH scene v1\"",
        "\"version\"",
        "\"const\": 1",
        "\"rectNode\"",
        "\"circleNode\"",
        "\"imageNode\"",
        "\"textNode\"",
        "\"groupNode\"",
        "\"additionalProperties\": false",
        "\"minLength\": 7",
        "\"maxLength\": 7",
        "\"minLength\": 9",
        "\"maxLength\": 9",
    ] {
        assert!(
            SCENE_V1_SCHEMA_JSON.contains(required),
            "published schema is missing {required:?}"
        );
    }
}

#[test]
fn positive_compatibility_fixtures_parse() {
    assert_eq!(POSITIVE_FIXTURES.len(), 4);
    for (name, input) in POSITIVE_FIXTURES {
        let scene = parse(input).unwrap_or_else(|err| panic!("{name} must parse: {err}"));
        assert!(!scene.nodes.is_empty(), "{name} must contain nodes");
    }

    let all_kinds = parse(POSITIVE_FIXTURES[1].1).unwrap();
    assert_eq!(all_kinds.nodes[0].kind(), NodeKind::Circle);
    assert_eq!(all_kinds.nodes[1].kind(), NodeKind::Image);
    assert_eq!(all_kinds.nodes[2].kind(), NodeKind::Text);
    assert_eq!(all_kinds.nodes[3].kind(), NodeKind::Group);
}

#[test]
fn negative_compatibility_fixtures_have_stable_exact_diagnostics() {
    assert_eq!(NEGATIVE_FIXTURES.len(), 10);
    for (name, input, expected) in NEGATIVE_FIXTURES {
        let err = parse(input).expect_err("negative fixture must fail");
        assert_eq!(err, expected.trim_end_matches('\n'), "{name}");
    }
}

#[test]
fn manifest_lists_exactly_the_shipped_fixture_set() {
    let manifest = include_str!("../fixtures/scene/v1/manifest.json");
    for (name, _) in POSITIVE_FIXTURES {
        assert!(
            manifest.contains(&format!("positive/{name}.json")),
            "manifest missing positive fixture {name}"
        );
    }
    for (name, _, _) in NEGATIVE_FIXTURES {
        assert!(
            manifest.contains(&format!("negative/{name}.json")),
            "manifest missing negative input {name}"
        );
        assert!(
            manifest.contains(&format!("negative/{name}.expected.txt")),
            "manifest missing negative diagnostic {name}"
        );
    }
}
