use flash_render::encode::{PngSequenceExport, BYTES_PER_PIXEL};
use std::env;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process;

fn test_root(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!("flash encode png {} {name}", process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn decode_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(BufReader::new(File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut bytes).unwrap();
    bytes.truncate(info.buffer_size());
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    (info.width, info.height, bytes)
}

fn alpha_probe_frame() -> Vec<u8> {
    [
        [255, 0, 0, 0],
        [0, 255, 0, 1],
        [0, 0, 255, 127],
        [12, 34, 56, 255],
        [0, 0, 0, 0],
        [200, 100, 50, 2],
    ]
    .concat()
}

#[test]
fn transparent_frames_round_trip_exact_alpha_in_order() {
    let root = test_root("round-trip");
    let mut export = PngSequenceExport::new(3, 2, &root, "sequence output").unwrap();
    let first = alpha_probe_frame();
    let mut second = alpha_probe_frame();
    second.reverse();

    export.write_frame(&first).unwrap();
    export.write_frame(&second).unwrap();
    assert_eq!(export.frames_written(), 2);
    assert!(!export.sequence_path().exists());
    let sequence = export.finish().unwrap();

    assert_eq!(sequence, root.join("sequence output"));
    assert_eq!(
        decode_png(&sequence.join("frame-000000.png")),
        (3, 2, first)
    );
    assert_eq!(
        decode_png(&sequence.join("frame-000001.png")),
        (3, 2, second)
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn odd_dimensions_output_root_and_sequence_name_are_validated() {
    let root = test_root("validation");
    assert!(PngSequenceExport::new(1, 1, &root, "one").is_ok());
    assert!(PngSequenceExport::new(3, 5, &root, "odd").is_ok());
    assert!(PngSequenceExport::new(0, 1, &root, "bad").is_err());

    let missing = root.join("missing");
    let err = PngSequenceExport::new(1, 1, &missing, "seq").unwrap_err();
    assert!(
        err.contains("existing directory"),
        "unexpected error: {err}"
    );

    let file = root.join("not-a-directory");
    fs::write(&file, b"x").unwrap();
    let err = PngSequenceExport::new(1, 1, &file, "seq").unwrap_err();
    assert!(
        err.contains("existing directory"),
        "unexpected error: {err}"
    );

    for name in [
        "",
        ".",
        "..",
        "nested/name",
        "nested\\name",
        "-seq",
        "bad\0name",
    ] {
        assert!(
            PngSequenceExport::new(1, 1, &root, name).is_err(),
            "sequence name {name:?} must be rejected"
        );
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn wrong_frame_length_is_rejected_before_touching_output_root() {
    let root = test_root("wrong-length");
    let entries_before = fs::read_dir(&root).unwrap().count();
    let mut export = PngSequenceExport::new(2, 2, &root, "sequence").unwrap();
    let err = export
        .write_frame(&[0; 2 * 2 * BYTES_PER_PIXEL - 1])
        .unwrap_err();
    assert!(
        err.contains("png frame byte length"),
        "unexpected error: {err}"
    );
    assert_eq!(export.frames_written(), 0);
    drop(export);
    assert_eq!(fs::read_dir(&root).unwrap().count(), entries_before);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn partial_failure_leaves_no_false_success_directory() {
    let root = test_root("partial-failure");
    let mut export = PngSequenceExport::new(2, 1, &root, "sequence").unwrap();
    let frame = vec![7, 8, 9, 128, 1, 2, 3, 4];

    export.write_frame(&frame).unwrap();
    assert_eq!(export.frames_written(), 1);
    let staging = root.join(format!(".sequence.tmp-{}", process::id()));
    let foreign_blocker = staging.join("frame-000001.png");
    fs::write(&foreign_blocker, b"foreign").unwrap();

    let err = export.write_frame(&frame).unwrap_err();
    assert!(
        err.contains("failed to create png"),
        "unexpected error: {err}"
    );
    assert_eq!(export.frames_written(), 1);

    let finish_err = export.finish().unwrap_err();
    assert!(
        finish_err.contains("unresolved write failure"),
        "unexpected error: {finish_err}"
    );
    assert!(!root.join("sequence").exists());
    assert_eq!(fs::read(&foreign_blocker).unwrap(), b"foreign");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn retried_write_failure_can_finish_a_complete_sequence() {
    let root = test_root("retried-failure");
    let mut export = PngSequenceExport::new(2, 1, &root, "sequence").unwrap();
    let first = vec![7, 8, 9, 128, 1, 2, 3, 4];
    let second = vec![0, 0, 0, 0, 255, 0, 0, 64];
    export.write_frame(&first).unwrap();

    let staging = root.join(format!(".sequence.tmp-{}", process::id()));
    let blocker = staging.join("frame-000001.png");
    fs::write(&blocker, b"foreign").unwrap();
    assert!(export.write_frame(&second).is_err());
    fs::remove_file(&blocker).unwrap();

    export.write_frame(&second).unwrap();
    let sequence = export.finish().unwrap();
    assert_eq!(decode_png(&sequence.join("frame-000000.png")).2, first);
    assert_eq!(decode_png(&sequence.join("frame-000001.png")).2, second);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn existing_final_output_is_never_overwritten() {
    let root = test_root("existing-output");
    let final_path = root.join("sequence");
    fs::create_dir(&final_path).unwrap();
    fs::write(final_path.join("keep.txt"), b"keep").unwrap();
    let mut export = PngSequenceExport::new(2, 1, &root, "sequence").unwrap();
    export.write_frame(&[0; 8]).unwrap();

    let err = export.finish().unwrap_err();
    assert!(
        err.contains("refusing to overwrite"),
        "unexpected error: {err}"
    );
    assert_eq!(fs::read(final_path.join("keep.txt")).unwrap(), b"keep");
    assert!(!final_path.join("frame-000000.png").exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn unfinished_drop_cleans_owned_staged_files_without_publishing() {
    let root = test_root("unfinished-drop");
    let mut export = PngSequenceExport::new(2, 1, &root, "sequence").unwrap();
    export.write_frame(&[0; 8]).unwrap();
    drop(export);

    assert!(!root.join("sequence").exists());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn zero_frame_finish_is_an_error_and_publishes_nothing() {
    let root = test_root("zero-frame");
    let export = PngSequenceExport::new(2, 1, &root, "sequence").unwrap();
    let err = export.finish().unwrap_err();
    assert!(
        err.contains("at least one frame"),
        "unexpected error: {err}"
    );
    assert!(!root.join("sequence").exists());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    let _ = fs::remove_dir_all(root);
}
