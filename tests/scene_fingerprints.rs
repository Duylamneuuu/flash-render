use flash_render::scene::{diff_scenes, fingerprint_scene, parse, NodeKind};

fn scene_with_nodes(nodes: &str) -> String {
    format!(
        r##"{{"version":1,"width":160,"height":90,"fps":24,"frames":48,"background":"#0E1420","nodes":{nodes}}}"##
    )
}

fn rect(id: &str, x: u32) -> String {
    format!(
        r##"{{"id":"{id}","kind":"rect","x":{x},"y":2,"width":10,"height":8,"fill":"#FF0000"}}"##
    )
}

fn group(id: &str, child_x: u32) -> String {
    format!(
        r##"{{"id":"{id}","kind":"group","x":0,"y":0,"width":20,"height":20,"blend":"multiply","children":[{}]}}"##,
        rect(&format!("{id}-child"), child_x)
    )
}

fn sorted(values: &[String]) -> Vec<String> {
    let mut values = values.to_vec();
    values.sort();
    values
}

#[test]
fn whitespace_and_json_object_order_do_not_change_fingerprints_or_diff() {
    let compact = scene_with_nodes(&format!("[{},{}]", group("a", 1), group("b", 2)));
    let pretty = format!(
        r##"{{
  "nodes": [
    {{
      "children": [ {0} ],
      "blend": "multiply",
      "height": 20,
      "width": 20,
      "y": 0,
      "x": 0,
      "kind": "group",
      "id": "a"
    }},
    {1}
  ],
  "background": "#0E1420",
  "frames": 48,
  "fps": 24,
  "height": 90,
  "width": 160,
  "version": 1
}}"##,
        rect("a-child", 1),
        group("b", 2)
    );

    let compact = parse(&compact).unwrap();
    let pretty = parse(&pretty).unwrap();
    assert_eq!(fingerprint_scene(&compact), fingerprint_scene(&pretty));
    assert!(diff_scenes(&compact, &pretty).is_empty());
}

#[test]
fn fingerprint_values_have_stable_golden_regression() {
    let scene = parse(&scene_with_nodes(&format!("[{}]", rect("one", 1)))).unwrap();
    let fingerprint = fingerprint_scene(&scene);
    assert_eq!(fingerprint.settings(), 14_832_650_636_963_316_376);
    assert_eq!(
        fingerprint.layers()[0].fingerprint(),
        4_713_076_121_492_321_240
    );
}

#[test]
fn layer_fingerprints_are_stable_and_cover_nested_group_content() {
    let before = parse(&scene_with_nodes(&format!("[{}]", group("outer", 1)))).unwrap();
    let after = parse(&scene_with_nodes(&format!("[{}]", group("outer", 2)))).unwrap();

    let before_fingerprint = fingerprint_scene(&before);
    assert_eq!(before_fingerprint, fingerprint_scene(&before));
    assert_eq!(before_fingerprint.layers().len(), 1);
    assert_eq!(before_fingerprint.layers()[0].id(), "outer");
    assert_eq!(before_fingerprint.layers()[0].kind(), NodeKind::Group);
    assert_ne!(
        before_fingerprint.layers()[0].fingerprint(),
        fingerprint_scene(&after).layers()[0].fingerprint(),
        "a nested child edit must roll up to its root layer"
    );

    let diff = diff_scenes(&before, &after);
    assert_eq!(diff.changed(), &["outer".to_string()]);
    assert_eq!(diff.affected(), &["outer".to_string()]);
    assert!(diff.added().is_empty());
    assert!(diff.removed().is_empty());
    assert!(diff.reordered().is_empty());
}

#[test]
fn reordering_multiply_groups_changes_the_affected_set() {
    let a = group("a", 1);
    let b = group("b", 2);
    let before = parse(&scene_with_nodes(&format!("[{a},{b}]"))).unwrap();
    let after = parse(&scene_with_nodes(&format!("[{b},{a}]"))).unwrap();

    let diff = diff_scenes(&before, &after);
    assert!(!diff.is_empty());
    assert!(diff.changed().is_empty());
    assert!(diff.added().is_empty());
    assert!(diff.removed().is_empty());
    assert_eq!(
        sorted(diff.reordered()),
        vec!["a".to_string(), "b".to_string()]
    );
    assert_eq!(
        sorted(diff.affected()),
        vec!["a".to_string(), "b".to_string()]
    );
}

#[test]
fn insertion_without_relative_reorder_is_not_reported_as_reordered() {
    let a = group("a", 1);
    let b = group("b", 2);
    let x = group("x", 3);
    let before = parse(&scene_with_nodes(&format!("[{a},{b}]"))).unwrap();
    let after = parse(&scene_with_nodes(&format!("[{a},{x},{b}]"))).unwrap();

    let diff = diff_scenes(&before, &after);
    assert_eq!(diff.added(), &["x".to_string()]);
    assert!(diff.reordered().is_empty());
    assert_eq!(diff.affected(), &["x".to_string()]);
}

#[test]
fn removal_and_multiple_reordering_are_reported_conservatively() {
    let ids = ["a", "b", "c", "d"];
    let nodes = ids
        .iter()
        .map(|id| group(id, 1))
        .collect::<Vec<_>>()
        .join(",");
    let before = parse(&scene_with_nodes(&format!("[{nodes}]"))).unwrap();
    let after = parse(&scene_with_nodes(&format!(
        "[{},{},{}]",
        group("c", 1),
        group("a", 1),
        group("d", 1)
    )))
    .unwrap();

    let diff = diff_scenes(&before, &after);
    assert_eq!(diff.removed(), &["b".to_string()]);
    assert_eq!(
        sorted(diff.reordered()),
        vec!["a".to_string(), "c".to_string()]
    );
    assert_eq!(
        sorted(diff.affected()),
        vec!["a".to_string(), "b".to_string(), "c".to_string()]
    );
}

#[test]
fn settings_changes_affect_all_layers_in_original_then_updated_order() {
    let before = parse(&scene_with_nodes(&format!("[{}]", rect("one", 1)))).unwrap();
    let changed_background =
        scene_with_nodes(&format!("[{}]", rect("one", 1))).replace("#0E1420", "#FFFFFF");
    let after = parse(&changed_background).unwrap();

    let diff = diff_scenes(&before, &after);
    assert!(diff.settings_changed());
    assert_eq!(diff.affected(), &["one".to_string()]);
    assert!(diff.changed().is_empty());
}

#[test]
fn key_order_and_signed_zero_are_canonical_but_value_changes_are_not() {
    let positive = scene_with_nodes(
        r##"[{"id":"r","kind":"rect","x":0,"y":0,"width":1,"height":1,"fill":"#FFFFFF","keys":{"x":[[0,0]],"y":[[0,2]]}}]"##,
    );
    let reordered_negative_zero = scene_with_nodes(
        r##"[{"id":"r","kind":"rect","x":-0,"y":0,"width":1,"height":1,"fill":"#FFFFFF","keys":{"y":[[0,2]],"x":[[0,-0]]}}]"##,
    );
    let changed = scene_with_nodes(
        r##"[{"id":"r","kind":"rect","x":1,"y":0,"width":1,"height":1,"fill":"#FFFFFF","keys":{"y":[[0,2]],"x":[[0,-0]]}}]"##,
    );
    let positive = parse(&positive).unwrap();
    let canonical = parse(&reordered_negative_zero).unwrap();
    let changed = parse(&changed).unwrap();

    assert_eq!(fingerprint_scene(&positive), fingerprint_scene(&canonical));
    assert!(diff_scenes(&positive, &canonical).is_empty());
    let diff = diff_scenes(&positive, &changed);
    assert_eq!(diff.changed(), &["r".to_string()]);
}
