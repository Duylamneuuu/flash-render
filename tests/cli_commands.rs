use flash_render::bootstrap;
use flash_render::encode::verify_playable_video;
use std::env;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

fn test_root(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!("flash cli commands {} {name}", process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn demo_scene() -> String {
    concat!(env!("CARGO_MANIFEST_DIR"), "/examples/demo.json").to_string()
}

fn run_flash(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flash"))
        .args(args)
        .output()
        .unwrap()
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

#[test]
fn frame_command_runs_demo_to_a_png_with_exact_probe_pixel() {
    let root = test_root("frame");
    let output = root.join("frame 12.png");
    let output_text = output.to_str().unwrap();
    let result = run_flash(&["frame", &demo_scene(), "--at", "12", "-o", output_text]);

    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        result.stderr.is_empty(),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let (width, height, bytes) = decode_png(&output);
    assert_eq!((width, height), (160, 90));
    let probe = (37 * 160 + 75) * 4;
    assert_eq!(&bytes[probe..probe + 4], &[255, 168, 38, 255]);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn render_command_runs_demo_to_a_playable_mp4() {
    let root = test_root("render");
    let output = root.join("demo clip.mp4");
    let output_text = output.to_str().unwrap();
    let result = run_flash(&["render", &demo_scene(), "-o", output_text]);

    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let metadata = verify_playable_video(&output, 160, 90, 24, 24).unwrap();
    assert_eq!(metadata.frames(), 24);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn inspect_json_reports_success_and_invalid_scene_status() {
    let valid = run_flash(&["inspect", &demo_scene(), "--json"]);
    assert_eq!(valid.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(valid.stdout).unwrap(),
        "{\"version\":1,\"valid\":true,\"predicted_frames\":24,\"diagnostics\":[]}\n"
    );

    let root = test_root("inspect-invalid");
    let bad = root.join("bad scene.json");
    fs::write(
        &bad,
        r##"{"version":1,"width":8193,"height":2,"fps":24,"frames":1,"background":"#000000","nodes":[]}"##,
    )
    .unwrap();
    let invalid = run_flash(&["inspect", bad.to_str().unwrap(), "--json"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(
        invalid.stderr.is_empty(),
        "stderr must stay empty in JSON mode"
    );
    let stdout = String::from_utf8(invalid.stdout).unwrap();
    assert!(stdout.contains("\"valid\":false"), "{stdout}");
    assert!(stdout.contains("resource-limit"), "{stdout}");

    let human = run_flash(&["inspect", bad.to_str().unwrap()]);
    assert_eq!(human.status.code(), Some(2));
    assert!(human.stdout.is_empty());
    let stderr = String::from_utf8(human.stderr).unwrap();
    assert!(stderr.contains("error: resource-limit"), "{stderr}");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn bad_input_and_invalid_arguments_exit_with_status_two() {
    let root = test_root("bad-input");
    let missing = root.join("missing.json");
    let output = root.join("frame.png");
    let missing_result = run_flash(&[
        "frame",
        missing.to_str().unwrap(),
        "--at",
        "0",
        "-o",
        output.to_str().unwrap(),
    ]);
    assert_eq!(missing_result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing_result.stderr).contains("failed to read scene"));

    let out_of_range = run_flash(&[
        "frame",
        &demo_scene(),
        "--at",
        "24",
        "-o",
        output.to_str().unwrap(),
    ]);
    assert_eq!(out_of_range.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out_of_range.stderr).contains("outside the 24-frame scene"));

    let invalid_args = run_flash(&["frame", &demo_scene(), "--at", "-1", "-o", "frame.png"]);
    assert_eq!(invalid_args.status.code(), Some(2));

    let mov_output = root.join("not mp4.mov");
    let non_mp4 = run_flash(&["render", &demo_scene(), "-o", mov_output.to_str().unwrap()]);
    assert_eq!(non_mp4.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&non_mp4.stderr).contains(".mp4 extension"));
    assert!(!mov_output.exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn existing_and_symlink_png_outputs_are_not_replaced() {
    let root = test_root("existing-output");
    let output = root.join("existing.png");
    fs::write(&output, b"previous complete image").unwrap();
    let result = run_flash(&[
        "frame",
        &demo_scene(),
        "--at",
        "0",
        "-o",
        output.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(fs::read(&output).unwrap(), b"previous complete image");

    #[cfg(unix)]
    {
        let target = root.join("target.png");
        let link = root.join("linked.png");
        fs::write(&target, b"target image").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let result = run_flash(&[
            "frame",
            &demo_scene(),
            "--at",
            "0",
            "-o",
            link.to_str().unwrap(),
        ]);
        assert_eq!(result.status.code(), Some(1));
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read(&target).unwrap(), b"target image");
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn output_io_failures_exit_with_status_one() {
    let root = test_root("io-failure");
    let output = root.join("missing parent").join("frame.png");
    let result = run_flash(&[
        "frame",
        &demo_scene(),
        "--at",
        "0",
        "-o",
        output.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("failed to write png"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn bootstrap_command_is_retained_and_help_uses_the_command_surface() {
    let bootstrap_result = run_flash(&["bootstrap"]);
    assert_eq!(bootstrap_result.status.code(), Some(0));
    assert_eq!(
        bootstrap_result.stdout.len(),
        bootstrap::FRAMES * bootstrap::WIDTH * bootstrap::HEIGHT * 4
    );
    assert!(bootstrap_result.stderr.is_empty());

    let help = run_flash(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(help.stdout).unwrap(),
        flash_render::cli::HELP_TEXT
    );
}
