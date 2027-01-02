use flash_render::encode::{probe_encoder_capabilities, probe_encoder_capabilities_with_timeout};
use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static FAKE_FFMPEG_SERIAL: Mutex<()> = Mutex::new(());

fn test_root(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!(
        "flash encode capabilities {} {name}",
        process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn write_fake_ffmpeg(root: &std::path::Path, body: &str) -> PathBuf {
    let path = root.join("fake ffmpeg");
    let temporary = root.join("fake ffmpeg.tmp");
    {
        let mut file = fs::File::create(&temporary).unwrap();
        file.write_all(body.as_bytes()).unwrap();
        file.sync_all().unwrap();
    }
    let mut permissions = fs::metadata(&temporary).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&temporary, permissions).unwrap();
    fs::rename(&temporary, &path).unwrap();
    path
}

fn fake_with_codecs() -> &'static str {
    r#"#!/bin/sh
case " $* " in
  *" -version "*)
    echo 'ffmpeg version 6.1-test'
    ;;
  *" -encoders "*)
    printf '%s\n' 'Encoders:' ' V..... = Video' ' A..... = Audio' ' ------' ' V..... libx264              H.264' ' V..... libx265              H.265' ' A..... aac                  AAC'
    ;;
  *) exit 2 ;;
esac
"#
}

#[test]
fn probes_version_and_codec_availability_from_explicit_program() {
    let _serial = FAKE_FFMPEG_SERIAL.lock().unwrap();
    let root = test_root("success");
    let fake = write_fake_ffmpeg(&root, fake_with_codecs());

    let capabilities = probe_encoder_capabilities(&fake).unwrap();
    assert_eq!(capabilities.version(), "6.1-test");
    assert!(capabilities.supports_codec("libx264"));
    assert!(capabilities.supports_codec("aac"));
    assert_eq!(
        capabilities.codecs().collect::<Vec<_>>(),
        vec!["aac", "libx264", "libx265"]
    );
    assert!(!capabilities.supports_codec("="));
    capabilities.require_codec("libx264").unwrap();
    let _ = fs::remove_dir_all(root);
}

#[test]
fn missing_ffmpeg_error_is_actionable_and_returns_promptly() {
    let root = test_root("missing");
    let missing = root.join("not installed ffmpeg");
    let started = Instant::now();

    let err = probe_encoder_capabilities(&missing).unwrap_err();
    assert!(err.contains("install FFmpeg"), "unexpected error: {err}");
    assert!(
        err.contains("configure the correct encoder path"),
        "unexpected error: {err}"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn unavailable_codec_error_tells_caller_to_install_or_choose_codec() {
    let _serial = FAKE_FFMPEG_SERIAL.lock().unwrap();
    let root = test_root("unavailable");
    let fake = write_fake_ffmpeg(&root, fake_with_codecs());
    let capabilities = probe_encoder_capabilities(&fake).unwrap();

    let err = capabilities.require_codec("libvpx-vp9").unwrap_err();
    assert!(err.contains("libvpx-vp9"), "unexpected error: {err}");
    assert!(err.contains("unavailable"), "unexpected error: {err}");
    assert!(
        err.contains("install an FFmpeg build"),
        "unexpected error: {err}"
    );
    assert!(err.contains("choose a codec"), "unexpected error: {err}");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn hung_probe_is_killed_reaped_and_reported_before_the_test_budget() {
    let _serial = FAKE_FFMPEG_SERIAL.lock().unwrap();
    let root = test_root("hung");
    let fake = write_fake_ffmpeg(
        &root,
        "#!/bin/sh\nsh -c 'while true; do sleep 1; done' &\nwhile true; do sleep 1; done\n",
    );
    let started = Instant::now();

    let err =
        probe_encoder_capabilities_with_timeout(&fake, Duration::from_millis(60)).unwrap_err();
    assert!(err.contains("timed out"), "unexpected error: {err}");
    assert!(
        err.contains("responsive FFmpeg path"),
        "unexpected error: {err}"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn nonzero_and_malformed_probe_outputs_are_actionable_errors() {
    let _serial = FAKE_FFMPEG_SERIAL.lock().unwrap();
    let root = test_root("malformed");
    let failing = write_fake_ffmpeg(&root, "#!/bin/sh\necho bad codec database >&2\nexit 9\n");
    let err = probe_encoder_capabilities(&failing).unwrap_err();
    assert!(
        err.contains("bad codec database"),
        "unexpected error: {err}"
    );
    assert!(
        err.contains("repair the FFmpeg installation"),
        "unexpected error: {err}"
    );

    let malformed = write_fake_ffmpeg(
        &root,
        "#!/bin/sh\ncase \" $* \" in *\" -version \"*) echo 'not ffmpeg' ;; *) echo 'Encoders:' ;; esac\n",
    );
    let err = probe_encoder_capabilities(&malformed).unwrap_err();
    assert!(err.contains("malformed"), "unexpected error: {err}");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn legend_rows_are_not_codecs_and_legend_only_output_fails() {
    let _serial = FAKE_FFMPEG_SERIAL.lock().unwrap();
    let root = test_root("legend");
    let fake = write_fake_ffmpeg(
        &root,
        r#"#!/bin/sh
case " $* " in
  *" -version "*)
    echo 'ffmpeg version 6.1-test'
    ;;
  *)
    printf '%s\n' 'Encoders:' ' V..... = Video' ' A..... = Audio'
    ;;
esac
"#,
    );

    let err = probe_encoder_capabilities(&fake).unwrap_err();
    assert!(
        err.contains("contained no codecs"),
        "unexpected error: {err}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn zero_timeout_is_rejected_before_spawning() {
    let err =
        probe_encoder_capabilities_with_timeout("/definitely/missing", Duration::ZERO).unwrap_err();
    assert!(err.contains("greater than zero"), "unexpected error: {err}");
}
