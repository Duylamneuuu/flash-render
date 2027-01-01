use flash_render::encode::{
    probe_encoder_capabilities, probe_video_frame_count, probe_video_metadata,
    verify_playable_video, FFmpegEncoder, RawVideoExport, PLAYABLE_DURATION_TOLERANCE_SECONDS,
};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{self, Command};

fn test_root(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!("flash encode playback {} {name}", process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn solid_frame(len: usize, seed: u8) -> Vec<u8> {
    let mut frame = vec![0; len];
    for pixel in frame.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&[seed, 40, 200, 255]);
    }
    frame
}

fn encode_sample(
    root: &std::path::Path,
    width: u32,
    height: u32,
    fps: u32,
    frames: u32,
) -> PathBuf {
    let output = root.join(format!("sample {width}x{height} {fps}fps.mp4"));
    let export = RawVideoExport::new(width, height, fps, &output).unwrap();
    let frame_len = export.frame_byte_len();
    let mut encoder = FFmpegEncoder::spawn(export).unwrap();
    for index in 0..frames {
        encoder
            .write_frame(&solid_frame(frame_len, index as u8 + 1))
            .unwrap();
    }
    encoder.finish().unwrap();
    output
}

#[test]
fn playable_mp4_probes_dimensions_duration_and_decoded_frames() {
    let root = test_root("twelve-frame");
    let output = encode_sample(&root, 16, 16, 24, 12);

    let metadata = verify_playable_video(&output, 16, 16, 24, 12).unwrap();
    assert_eq!(metadata.width(), 16);
    assert_eq!(metadata.height(), 16);
    assert_eq!(metadata.frames(), 12);
    assert!((metadata.duration_seconds() - 0.5).abs() <= PLAYABLE_DURATION_TOLERANCE_SECONDS);
    assert_eq!(probe_video_metadata(&output).unwrap(), metadata);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn one_frame_at_maximum_fps_is_a_playable_duration_boundary() {
    let root = test_root("one-frame-high-rate");
    let output = encode_sample(&root, 2, 2, 240, 1);

    let metadata = verify_playable_video(&output, 2, 2, 240, 1).unwrap();
    assert_eq!(metadata.frames(), 1);
    assert!(
        (metadata.duration_seconds() - 1.0 / 240.0).abs() <= PLAYABLE_DURATION_TOLERANCE_SECONDS
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn wrong_dimensions_frame_count_or_duration_expectations_are_actionable_errors() {
    let root = test_root("mismatch");
    let output = encode_sample(&root, 16, 16, 24, 12);

    let err = verify_playable_video(&output, 14, 16, 24, 12).unwrap_err();
    assert!(err.contains("dimensions"), "unexpected error: {err}");
    let err = verify_playable_video(&output, 16, 16, 24, 11).unwrap_err();
    assert!(
        err.contains("decoded frame count"),
        "unexpected error: {err}"
    );

    assert!(verify_playable_video(&output, 15, 16, 24, 12).is_err());
    assert!(verify_playable_video(&output, 16, 16, 241, 12).is_err());
    assert!(verify_playable_video(&output, 16, 16, 24, 0).is_err());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn invalid_media_and_probe_inputs_fail_instead_of_reporting_headers() {
    let root = test_root("invalid-media");
    let invalid = root.join("not video.mp4");
    fs::write(&invalid, b"this is not an mp4").unwrap();
    assert!(probe_video_metadata(&invalid).is_err());
    assert!(verify_playable_video(&invalid, 16, 16, 24, 12).is_err());

    let missing = root.join("missing.mp4");
    assert!(probe_video_metadata(&missing).is_err());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn decode_error_output_fails_playback_even_when_metadata_still_matches() {
    let root = test_root("damaged-video");
    let output = encode_sample(&root, 64, 64, 24, 24);
    let mut damaged = fs::read(&output).unwrap();
    let corrupt_at = damaged.len() / 2;
    damaged[corrupt_at] ^= 0xff;
    let damaged_path = root.join("damaged.mp4");
    fs::write(&damaged_path, damaged).unwrap();

    let err = probe_video_metadata(&damaged_path)
        .expect_err("decode errors must fail playback metadata validation");
    assert!(err.contains("decode errors"), "unexpected error: {err}");
    assert!(verify_playable_video(&damaged_path, 64, 64, 24, 24).is_err());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn frame_count_compatibility_probe_does_not_require_container_duration() {
    let root = test_root("matroska-without-stream-duration");
    let output = root.join("sample.mkv");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=16x16:r=24:d=0.5",
            "-an",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&output)
        .status()
        .unwrap();
    assert!(status.success());

    assert_eq!(probe_video_frame_count(&output).unwrap(), 12);
    let err = probe_video_metadata(&output)
        .expect_err("Matroska stream duration is N/A in this ffprobe version");
    assert!(
        err.contains("duration") || err.contains("malformed"),
        "unexpected error: {err}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn runtime_ffmpeg_dependency_reports_libx264_capability() {
    let capabilities = probe_encoder_capabilities("ffmpeg").unwrap();
    assert!(
        capabilities.supports_codec("libx264"),
        "test runtime FFmpeg {} must advertise libx264; external dependency documentation requires it",
        capabilities.version()
    );
}
