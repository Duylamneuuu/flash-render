use flash_render::encode::verify_playable_video;
use png::{BitDepth, ColorType};
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn test_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "flash cli sequence assets {name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn run_flash(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flash"))
        .args(args)
        .output()
        .unwrap()
}

fn write_red_png(path: &Path) {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 1, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[255, 0, 0, 255]).unwrap();
    }
    fs::write(path, encoded).unwrap();
}

fn decode_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(BufReader::new(File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut bytes).unwrap();
    bytes.truncate(info.buffer_size());
    (info.width, info.height, bytes)
}

fn layered_scene() -> String {
    r##"{
      "version":1,"width":4,"height":4,"fps":24,"frames":2,"background":"#0000FF",
      "nodes":[
        {"id":"back","kind":"rect","x":0,"y":0,"width":4,"height":4,"fill":"#000000"},
        {"id":"layer","kind":"group","x":1,"y":0,"width":2,"height":2,"children":[
          {"id":"sprite","kind":"image","x":0,"y":0,"width":2,"height":2,
           "source":"assets/red pixel.png"}
        ]},
        {"id":"cover","kind":"rect","x":3,"y":0,"width":1,"height":4,"fill":"#00FF00"}
      ]
    }"##
    .to_string()
}

#[test]
fn render_exports_sequence_and_assets_with_spaced_layered_paths() {
    let root = test_root("render");
    fs::create_dir_all(root.join("assets")).unwrap();
    write_red_png(&root.join("assets/red pixel.png"));
    let scene_path = root.join("layered scene.json");
    fs::write(&scene_path, layered_scene()).unwrap();
    let video = root.join("video output.mp4");
    let sequence = root.join("sequence output");

    let result = run_flash(&[
        "render",
        scene_path.to_str().unwrap(),
        "-o",
        video.to_str().unwrap(),
        "--png-sequence",
        sequence.to_str().unwrap(),
        "--asset-root",
        root.to_str().unwrap(),
    ]);

    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    verify_playable_video(&video, 4, 4, 24, 2).unwrap();
    for index in 0..2 {
        let frame_path = sequence.join(format!("frame-{index:06}.png"));
        let (width, height, bytes) = decode_png(&frame_path);
        assert_eq!((width, height), (4, 4));
        let sprite = 4;
        assert_eq!(&bytes[sprite..sprite + 4], &[255, 0, 0, 255]);
        let cover = 12;
        assert_eq!(&bytes[cover..cover + 4], &[0, 255, 0, 255]);
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn inspect_json_uses_asset_root_and_missing_input_stays_invalid() {
    let root = test_root("inspect");
    let scene_path = root.join("missing asset scene.json");
    fs::write(&scene_path, layered_scene()).unwrap();

    let missing_asset = run_flash(&[
        "inspect",
        scene_path.to_str().unwrap(),
        "--json",
        "--asset-root",
        root.to_str().unwrap(),
    ]);
    assert_eq!(missing_asset.status.code(), Some(2));
    assert!(missing_asset.stderr.is_empty());
    let stdout = String::from_utf8(missing_asset.stdout).unwrap();
    assert!(stdout.contains("\"valid\":true"), "{stdout}");
    assert!(stdout.contains("missing-asset"), "{stdout}");

    let missing_input = run_flash(&[
        "inspect",
        root.join("not here.json").to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(missing_input.status.code(), Some(2));
    assert!(missing_input.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing_input.stderr).contains("failed to read scene"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn bad_asset_root_and_bad_sequence_name_are_invalid_input() {
    let root = test_root("invalid-options");
    let scene_path = root.join("scene.json");
    fs::write(&scene_path, layered_scene()).unwrap();
    let frame = root.join("frame.png");
    let bad_root = run_flash(&[
        "frame",
        scene_path.to_str().unwrap(),
        "--at",
        "0",
        "-o",
        frame.to_str().unwrap(),
        "--asset-root",
        root.join("missing root").to_str().unwrap(),
    ]);
    assert_eq!(bad_root.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad_root.stderr).contains("invalid asset root"));

    let video = root.join("out.mp4");
    let bad_sequence = run_flash(&[
        "render",
        scene_path.to_str().unwrap(),
        "-o",
        video.to_str().unwrap(),
        "--png-sequence=-bad",
    ]);
    assert_eq!(bad_sequence.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad_sequence.stderr).contains("png sequence name"));
    assert!(!video.exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn existing_sequence_output_is_rejected_before_video_encoding() {
    let root = test_root("existing-sequence");
    fs::create_dir_all(root.join("assets")).unwrap();
    write_red_png(&root.join("assets/red pixel.png"));
    let scene_path = root.join("scene.json");
    fs::write(&scene_path, layered_scene()).unwrap();
    let video = root.join("out.mp4");
    let sequence = root.join("frames");
    fs::create_dir(&sequence).unwrap();

    let result = run_flash(&[
        "render",
        scene_path.to_str().unwrap(),
        "-o",
        video.to_str().unwrap(),
        "--png-sequence",
        sequence.to_str().unwrap(),
    ]);

    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("already exists"));
    assert!(!video.exists());
    assert!(sequence.read_dir().unwrap().next().is_none());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn sequence_only_export_preserves_alpha_and_allows_odd_dimensions() {
    let root = test_root("sequence-only");
    fs::create_dir_all(root.join("assets")).unwrap();
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 1, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[255, 0, 0, 128]).unwrap();
    }
    fs::write(root.join("assets/red pixel.png"), encoded).unwrap();
    let scene_path = root.join("alpha scene.json");
    fs::write(
        &scene_path,
        r##"{"version":1,"width":3,"height":3,"fps":24,"frames":1,"background":"#00000000",
             "nodes":[{"id":"sprite","kind":"image","x":1,"y":1,"width":1,"height":1,
             "source":"assets/red pixel.png"}]}"##,
    )
    .unwrap();
    let sequence = root.join("alpha frames");

    let result = run_flash(&[
        "render",
        scene_path.to_str().unwrap(),
        "--png-sequence",
        sequence.to_str().unwrap(),
    ]);

    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let (width, height, bytes) = decode_png(&sequence.join("frame-000000.png"));
    assert_eq!((width, height), (3, 3));
    let center = (3 + 1) * 4;
    assert_eq!(&bytes[center..center + 4], &[255, 0, 0, 128]);
    assert!(!root.join("alpha scene.mp4").exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn sequence_video_collisions_are_rejected_before_export() {
    let root = test_root("output-collision");
    let scene_path = root.join("scene.json");
    fs::write(&scene_path, layered_scene()).unwrap();
    let shared = root.join("shared.mp4");
    let same_path = run_flash(&[
        "render",
        scene_path.to_str().unwrap(),
        "-o",
        shared.to_str().unwrap(),
        "--png-sequence",
        shared.to_str().unwrap(),
    ]);
    assert_eq!(same_path.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&same_path.stderr).contains("must be different"));
    assert!(!shared.exists());

    let occupied = root.join("occupied");
    fs::write(&occupied, b"not a sequence directory").unwrap();
    let trailing = format!("{}/", occupied.to_str().unwrap());
    let video = root.join("video.mp4");
    let trailing_slash = run_flash(&[
        "render",
        scene_path.to_str().unwrap(),
        "-o",
        video.to_str().unwrap(),
        "--png-sequence",
        &trailing,
    ]);
    assert_eq!(trailing_slash.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&trailing_slash.stderr).contains("already exists"));
    assert!(!video.exists());
    assert_eq!(fs::read(&occupied).unwrap(), b"not a sequence directory");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn delayed_sprite_failure_removes_incomplete_video_for_retry() {
    let root = test_root("incomplete-video");
    let scene_path = root.join("delayed missing.json");
    fs::write(
        &scene_path,
        r##"{"version":1,"width":4,"height":4,"fps":24,"frames":2,"background":"#0000FF",
             "nodes":[{"id":"delayed","kind":"group","x":0,"y":0,"width":2,"height":2,"offset":1,
             "children":[{"id":"sprite","kind":"image","x":0,"y":0,"width":2,"height":2,
             "source":"assets/missing.png"}]}]}"##,
    )
    .unwrap();
    let video = root.join("retry output.mp4");

    let result = run_flash(&[
        "render",
        scene_path.to_str().unwrap(),
        "-o",
        video.to_str().unwrap(),
        "--asset-root",
        root.to_str().unwrap(),
    ]);

    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("failed to render frame 1"));
    assert!(
        !video.exists(),
        "incomplete video must not block fixing the asset and retrying"
    );
    let _ = fs::remove_dir_all(root);
}
