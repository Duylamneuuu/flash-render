use flash_render::encode::{verify_playable_video, FFmpegEncoder, RawVideoExport, VideoMetadata};
use flash_render::parallel::render_scene_mp4;
use flash_render::scene::{parse, Scene};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

fn test_root(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!("flash parallel encode {} {name}", process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn demo_scene() -> Scene {
    parse(&fs::read_to_string("examples/demo.json").unwrap()).unwrap()
}

fn encode_serial(scene: &Scene, output: &Path) -> VideoMetadata {
    let export = RawVideoExport::new(scene.width, scene.height, scene.fps, output).unwrap();
    let mut encoder = FFmpegEncoder::spawn(export).unwrap();
    for frame in 0..scene.frames {
        let rendered = flash_render::raster::render_frame(scene, frame).unwrap();
        encoder.write_frame(rendered.bytes()).unwrap();
    }
    encoder.finish().unwrap();
    verify_playable_video(output, scene.width, scene.height, scene.fps, scene.frames).unwrap()
}

fn decode_rgba(path: &Path) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "ffmpeg decode failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "ffmpeg decode reported errors: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

fn decoded_frame_hashes(path: &Path, width: u32, height: u32, frames: u32) -> Vec<u64> {
    let decoded = decode_rgba(path);
    let frame_len = width as usize * height as usize * 4;
    assert_eq!(decoded.len(), frame_len * frames as usize);
    decoded.chunks_exact(frame_len).map(fnv1a).collect()
}

#[test]
fn decoded_hashes_match_serial_output_at_one_two_and_four_workers() {
    let root = test_root("ordered-hashes");
    let scene = demo_scene();
    let serial_output = root.join("serial.mp4");
    let serial_metadata = encode_serial(&scene, &serial_output);
    let reference = decoded_frame_hashes(&serial_output, scene.width, scene.height, scene.frames);
    assert!(reference.windows(2).any(|pair| pair[0] != pair[1]));

    for workers in [1, 2, 4] {
        let output = root.join(format!("parallel-{workers}.mp4"));
        let metadata = render_scene_mp4(&scene, &output, workers).unwrap();
        assert_eq!(metadata, serial_metadata);
        assert_eq!(
            decoded_frame_hashes(&output, scene.width, scene.height, scene.frames),
            reference,
            "{workers} workers changed the decoded presentation-order frame stream"
        );
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn invalid_worker_count_or_output_extension_fails_before_encoding() {
    let root = test_root("invalid-boundaries");
    let scene = demo_scene();
    let mp4 = root.join("valid.mp4");
    let err = render_scene_mp4(&scene, &mp4, 0).unwrap_err();
    assert!(err.contains("workers"), "unexpected error: {err}");
    assert!(!mp4.exists());

    let wrong_extension = root.join("valid.mov");
    let err = render_scene_mp4(&scene, &wrong_extension, 1).unwrap_err();
    assert!(err.contains(".mp4"), "unexpected error: {err}");
    assert!(!wrong_extension.exists());

    let existing = root.join("existing.mp4");
    fs::write(&existing, b"keep me").unwrap();
    let err = render_scene_mp4(&scene, &existing, 1).unwrap_err();
    assert!(err.contains("already exists"), "unexpected error: {err}");
    assert_eq!(fs::read(&existing).unwrap(), b"keep me");
    assert!(
        fs::read_dir(&root).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".flash-parallel-")
        }),
        "failed boundary validation must not leave staged output directories"
    );
    let _ = fs::remove_dir_all(root);
}
