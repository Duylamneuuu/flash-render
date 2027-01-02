use flash_render::encode::{probe_video_frame_count, FFmpegEncoder, RawVideoExport};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;

fn test_root(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!("flash encode stream {} {name}", process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn solid_frame(len: usize, index: u8) -> Vec<u8> {
    let mut frame = vec![0; len];
    for pixel in frame.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&[index.saturating_mul(20), 40, 200, 255]);
    }
    frame
}

#[test]
fn streams_twelve_frames_and_probes_finished_mp4() {
    let root = test_root("twelve");
    let output = root.join("sample clip.mp4");
    let export = RawVideoExport::new(16, 16, 24, &output).unwrap();
    let frame_len = export.frame_byte_len();
    let mut encoder = FFmpegEncoder::spawn(export).unwrap();

    for index in 0..12_u8 {
        let frame = solid_frame(frame_len, index);
        encoder.write_frame(&frame).unwrap();
    }
    assert_eq!(encoder.frames_written(), 12);
    encoder.finish().unwrap();

    assert_eq!(probe_video_frame_count(&output), Ok(12));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn encoder_exit_status_and_stderr_are_propagated() {
    let root = test_root("exit-status");
    let output = root.join("missing parent").join("out.mp4");
    let export = RawVideoExport::new(16, 16, 24, &output).unwrap();
    let encoder = FFmpegEncoder::spawn(export).unwrap();

    let error = encoder.finish().unwrap_err();
    assert!(
        error.contains("ffmpeg exited with exit status"),
        "unexpected error: {error}"
    );
    assert!(
        !error.trim().ends_with(':'),
        "expected ffmpeg stderr detail: {error}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn broken_pipe_is_propagated_and_child_is_reaped() {
    let root = test_root("broken-pipe");
    let output = root.join("missing parent").join("out.mp4");
    let export = RawVideoExport::new(16, 16, 24, &output).unwrap();
    let frame_len = export.frame_byte_len();
    let mut encoder = FFmpegEncoder::spawn(export).unwrap();
    let frame = solid_frame(frame_len, 1);

    let mut write_error = None;
    for _ in 0..4096 {
        if let Err(error) = encoder.write_frame(&frame) {
            write_error = Some(error);
            break;
        }
    }
    let error = write_error.expect("a non-reading child must eventually close the pipe");
    assert!(error.contains("broken pipe"), "unexpected error: {error}");
    drop(encoder);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn wrong_frame_length_is_rejected_before_touching_the_pipe() {
    let root = test_root("wrong-length");
    let output = root.join("out.mp4");
    let export = RawVideoExport::new(16, 16, 24, &output).unwrap();
    let frame_len = export.frame_byte_len();
    let mut encoder = FFmpegEncoder::spawn(export).unwrap();

    let error = encoder.write_frame(&vec![0; frame_len - 1]).unwrap_err();
    assert!(
        error.contains("frame byte length"),
        "unexpected error: {error}"
    );
    assert_eq!(encoder.frames_written(), 0);
    let _ = fs::remove_dir_all(root);
}
