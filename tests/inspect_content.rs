use flash_render::inspect::{codes, inspect_scene, inspect_scene_in_project, Severity};
use std::fs;
use std::path::PathBuf;

fn scene(nodes: &str) -> String {
    format!(
        r##"{{
          "version": 1, "width": 10, "height": 10, "fps": 24, "frames": 10,
          "background": "#0E1420",
          "nodes": [{nodes}]
        }}"##
    )
}

fn moving_rect() -> String {
    scene(
        r##"{"id":"crop","kind":"rect","x":0,"y":2,"width":4,"height":4,"fill":"#FFFFFF",
             "keys":{"x":[[0,0],[9,18]]}}"##,
    )
}

#[test]
fn intentionally_cropped_moving_object_reports_first_clipped_frame() {
    let inspection = inspect_scene(&moving_rect());
    assert!(inspection.valid());
    assert_eq!(inspection.diagnostics().len(), 1);
    let diagnostic = &inspection.diagnostics()[0];
    assert_eq!(diagnostic.code(), codes::CLIPPED_CONTENT);
    assert_eq!(diagnostic.severity(), Severity::Warning);
    assert_eq!(diagnostic.node(), Some("crop"));
    assert_eq!(diagnostic.path(), "$.nodes[0].x");
    assert_eq!(diagnostic.frame(), Some(4));
    assert!(diagnostic.hint().contains("part of it is clipped"));
}

#[test]
fn exact_canvas_edge_is_boundary_inside_and_offscreen_object_is_missing() {
    let input = scene(
        r##"{"id":"exact","kind":"rect","x":6,"y":0,"width":4,"height":4,"fill":"#FFFFFF"},
            {"id":"lost","kind":"rect","x":20,"y":0,"width":4,"height":4,"fill":"#FFFFFF"}"##,
    );
    let inspection = inspect_scene(&input);
    assert_eq!(inspection.diagnostics().len(), 1);
    let diagnostic = &inspection.diagnostics()[0];
    assert_eq!(diagnostic.node(), Some("lost"));
    assert_eq!(diagnostic.frame(), Some(0));
    assert!(diagnostic.hint().contains("completely outside"));
}

#[test]
fn group_clip_reports_nested_child_path_and_frame() {
    let input = scene(
        r##"{"id":"panel","kind":"group","x":0,"y":0,"width":10,"height":10,"children":[
              {"id":"nested","kind":"rect","x":8,"y":2,"width":4,"height":4,"fill":"#FFFFFF"}
            ]}"##,
    );
    let inspection = inspect_scene(&input);
    assert_eq!(inspection.diagnostics().len(), 1);
    let diagnostic = &inspection.diagnostics()[0];
    assert_eq!(diagnostic.code(), codes::CLIPPED_CONTENT);
    assert_eq!(diagnostic.node(), Some("nested"));
    assert_eq!(diagnostic.path(), "$.nodes[0].children[0].x");
    assert_eq!(diagnostic.frame(), Some(0));
}

fn project_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "flash-inspect-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn missing_image_asset_reports_error_source_path_and_frame() {
    let input = scene(
        r##"{"id":"sprite","kind":"image","x":1,"y":1,"width":4,"height":4,"source":"assets/missing.png"}"##,
    );
    let root = project_root("missing");
    let inspection = inspect_scene_in_project(&input, &root).unwrap();
    assert!(inspection.valid());
    assert_eq!(inspection.diagnostics().len(), 1);
    let diagnostic = &inspection.diagnostics()[0];
    assert_eq!(diagnostic.code(), codes::MISSING_ASSET);
    assert_eq!(diagnostic.severity(), Severity::Error);
    assert_eq!(diagnostic.node(), Some("sprite"));
    assert_eq!(diagnostic.path(), "$.nodes[0].source");
    assert_eq!(diagnostic.frame(), Some(0));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn existing_image_asset_does_not_report_missing_asset() {
    let input = scene(
        r##"{"id":"sprite","kind":"image","x":1,"y":1,"width":4,"height":4,"source":"assets/present.png"}"##,
    );
    let root = project_root("present");
    fs::create_dir_all(root.join("assets")).unwrap();
    fs::write(
        root.join("assets/present.png"),
        b"not decoded by inspection",
    )
    .unwrap();
    let inspection = inspect_scene_in_project(&input, &root).unwrap();
    assert!(
        inspection
            .diagnostics()
            .iter()
            .all(|diagnostic| diagnostic.code() != codes::MISSING_ASSET),
        "{:?}",
        inspection.diagnostics()
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn positive_group_delay_determines_first_active_missing_asset_frame() {
    let input = scene(
        r##"{"id":"delayed","kind":"group","x":0,"y":0,"width":10,"height":10,"offset":5,"children":[
              {"id":"sprite","kind":"image","x":1,"y":1,"width":4,"height":4,"source":"assets/missing.png"}
            ]}"##,
    );
    let root = project_root("delayed");
    let inspection = inspect_scene_in_project(&input, &root).unwrap();
    let diagnostic = inspection
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == codes::MISSING_ASSET)
        .expect("missing asset diagnostic");
    assert_eq!(diagnostic.frame(), Some(5));
    let _ = fs::remove_dir_all(root);
}
