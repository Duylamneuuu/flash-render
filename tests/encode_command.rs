use flash_render::encode::{
    validate_png_path, validate_yuv420p_dimensions, RawVideoExport, BYTES_PER_PIXEL, MAX_AXIS,
    MAX_PIXELS,
};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

fn strings(argv: Vec<OsString>) -> Vec<String> {
    argv.into_iter()
        .map(|part| part.into_string().unwrap())
        .collect()
}

#[test]
fn ffmpeg_argv_is_explicit_and_preserves_paths_with_spaces() {
    let export = RawVideoExport::new(160, 90, 24, "out clips/hello clip.mp4").unwrap();
    let argv = strings(export.ffmpeg_raw_rgba_argv());
    assert_eq!(
        argv,
        vec![
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            "160x90",
            "-r",
            "24",
            "-i",
            "pipe:0",
            "-an",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "out clips/hello clip.mp4",
        ]
    );
    assert_eq!(argv.last().unwrap(), "out clips/hello clip.mp4");
    assert_eq!(argv.iter().filter(|part| *part == "-pix_fmt").count(), 2);
}

#[test]
fn invalid_frame_sizes_are_rejected_before_command_construction() {
    for (width, height, field) in [
        (0, 2, "width"),
        (2, 0, "height"),
        (MAX_AXIS + 2, 2, "width"),
        (2, MAX_AXIS + 2, "height"),
        (3, 2, "width"),
        (2, 3, "height"),
        (4096, 4098, "pixels"),
    ] {
        let err = validate_yuv420p_dimensions(width, height).unwrap_err();
        assert!(
            err.contains(field),
            "error for {width}x{height} should name {field}: {err}"
        );
        assert!(RawVideoExport::new(width, height, 24, "out.mp4").is_err());
    }
}

#[test]
fn exact_even_pixel_bound_is_accepted_without_allocation() {
    let export = RawVideoExport::new(8192, 2048, 24, "out.mp4").unwrap();
    assert_eq!(
        u64::from(export.width()) * u64::from(export.height()),
        MAX_PIXELS
    );
    assert_eq!(
        export.frame_byte_len(),
        MAX_PIXELS as usize * BYTES_PER_PIXEL
    );
}

#[test]
fn fps_is_validated_at_contract_boundaries() {
    assert!(RawVideoExport::new(2, 2, 1, "out.mp4").is_ok());
    assert!(RawVideoExport::new(2, 2, 240, "out.mp4").is_ok());
    for fps in [0, 241] {
        let err = RawVideoExport::new(2, 2, fps, "out.mp4").unwrap_err();
        assert!(err.contains("fps"), "unexpected error: {err}");
    }
}

#[test]
fn output_paths_are_explicit_without_rejecting_spaces() {
    assert!(RawVideoExport::new(2, 2, 24, "output with spaces.mp4").is_ok());
    for path in ["", "bad\0name.mp4", "-output.mp4", "."] {
        let err = RawVideoExport::new(2, 2, 24, PathBuf::from(path)).unwrap_err();
        assert!(
            err.contains("output path"),
            "unexpected error for {path:?}: {err}"
        );
    }
    let explicit_dash = RawVideoExport::new(2, 2, 24, "./-output.mp4").unwrap();
    assert_eq!(explicit_dash.output(), Path::new("./-output.mp4"));
}

#[test]
fn png_paths_are_validated_without_touching_the_file_system() {
    assert!(validate_png_path(Path::new("frames/frame 000.png")).is_ok());
    assert!(validate_png_path(Path::new("frames/FRAME 000.PNG")).is_ok());
    for (path, field) in [
        ("frames/frame", ".png"),
        ("frames/frame.jpg", ".png"),
        ("", "png output path"),
        ("bad\0frame.png", "png output path"),
    ] {
        let err = validate_png_path(Path::new(path)).unwrap_err();
        assert!(err.contains(field), "unexpected error for {path:?}: {err}");
    }
}
