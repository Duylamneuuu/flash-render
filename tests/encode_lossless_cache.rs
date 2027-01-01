use flash_render::encode::{LosslessFrameCache, BYTES_PER_PIXEL};
use std::env;
use std::fs::{self, OpenOptions};
use std::path::PathBuf;
use std::process;

fn test_root(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!("flash encode cache {} {name}", process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn probe_frame(width: usize, height: usize) -> Vec<u8> {
    let mut frame = Vec::with_capacity(width * height * BYTES_PER_PIXEL);
    for index in 0..width * height {
        frame.extend_from_slice(&[
            (index % 251) as u8,
            (255 - index % 240) as u8,
            (index * 7 % 256) as u8,
            [0, 1, 2, 127, 255][index % 5],
        ]);
    }
    frame
}

#[test]
fn entries_round_trip_exact_rgba_and_max_index_is_stable() {
    let root = test_root("round-trip");
    let cache = LosslessFrameCache::new(3, 2, &root).unwrap();
    let frame = probe_frame(3, 2);

    let path = cache.write_frame(u32::MAX, &frame).unwrap();
    assert_eq!(path, root.join("frame-4294967295.png"));
    assert_eq!(cache.read_frame(u32::MAX).unwrap(), frame);
    assert_eq!(cache.frame_byte_len(), 3 * 2 * BYTES_PER_PIXEL);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn valid_replacement_is_published_and_exactly_decoded() {
    let root = test_root("replacement");
    let cache = LosslessFrameCache::new(2, 2, &root).unwrap();
    let first = vec![9; 2 * 2 * BYTES_PER_PIXEL];
    let second = probe_frame(2, 2);

    cache.write_frame(7, &first).unwrap();
    assert_eq!(cache.read_frame(7).unwrap(), first);
    cache.write_frame(7, &second).unwrap();
    assert_eq!(cache.read_frame(7).unwrap(), second);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn wrong_frame_length_is_rejected_before_touching_cache() {
    let root = test_root("wrong-length");
    let cache = LosslessFrameCache::new(2, 2, &root).unwrap();
    let err = cache
        .write_frame(0, &[0; 2 * 2 * BYTES_PER_PIXEL - 1])
        .unwrap_err();
    assert!(
        err.contains("cache frame byte length"),
        "unexpected error: {err}"
    );
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn truncated_entry_is_rejected_and_left_for_inspection() {
    let root = test_root("truncated");
    let cache = LosslessFrameCache::new(2, 2, &root).unwrap();
    let frame = probe_frame(2, 2);
    cache.write_frame(0, &frame).unwrap();
    let path = cache.entry_path(0);
    let original_len = fs::metadata(&path).unwrap().len();

    let file = OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(original_len - 1).unwrap();
    drop(file);

    let err = cache.read_frame(0).unwrap_err();
    assert!(
        err.contains("invalid cache entry"),
        "unexpected error: {err}"
    );
    assert_eq!(fs::metadata(&path).unwrap().len(), original_len - 1);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn trailing_bytes_after_iend_are_rejected_as_noncanonical() {
    let root = test_root("trailing");
    let cache = LosslessFrameCache::new(2, 2, &root).unwrap();
    cache.write_frame(0, &probe_frame(2, 2)).unwrap();
    let path = cache.entry_path(0);
    let mut bytes = fs::read(&path).unwrap();
    bytes.extend_from_slice(b"trailing");
    fs::write(&path, bytes).unwrap();

    let err = cache.read_frame(0).unwrap_err();
    assert!(err.contains("IEND trailer"), "unexpected error: {err}");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn mismatched_png_dimensions_are_rejected_before_large_allocation() {
    let root = test_root("dimension-mismatch");
    let small = LosslessFrameCache::new(1, 1, &root).unwrap();
    small.write_frame(0, &[1, 2, 3, 4]).unwrap();
    let larger = LosslessFrameCache::new(2, 2, &root).unwrap();

    let err = larger.read_frame(0).unwrap_err();
    assert!(
        err.contains("dimensions 1x1 do not match expected 2x2"),
        "unexpected error: {err}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn corrupted_entry_is_rejected_instead_of_returning_wrong_pixels() {
    let root = test_root("corrupted");
    let cache = LosslessFrameCache::new(2, 2, &root).unwrap();
    cache.write_frame(0, &probe_frame(2, 2)).unwrap();
    let path = cache.entry_path(0);
    let mut bytes = fs::read(&path).unwrap();
    bytes[0] ^= 0xff;
    fs::write(&path, bytes).unwrap();

    let err = cache.read_frame(0).unwrap_err();
    assert!(
        err.contains("invalid cache entry"),
        "unexpected error: {err}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn recovery_removes_interrupted_temporaries_and_preserves_known_good_entries() {
    let root = test_root("recovery");
    let cache = LosslessFrameCache::new(2, 2, &root).unwrap();
    let good = probe_frame(2, 2);
    cache.write_frame(4, &good).unwrap();
    let stale = root.join(".frame-000004.png.tmp-12345-0");
    fs::write(&stale, b"partial garbage").unwrap();
    fs::write(root.join("foreign.txt"), b"keep").unwrap();
    fs::create_dir(root.join(".frame-000005.png.tmp-directory")).unwrap();

    assert_eq!(cache.recover_interrupted().unwrap(), 1);
    assert!(!stale.exists());
    assert_eq!(cache.read_frame(4).unwrap(), good);
    assert_eq!(fs::read(root.join("foreign.txt")).unwrap(), b"keep");
    assert!(root.join(".frame-000005.png.tmp-directory").is_dir());

    cache.write_frame(4, &good).unwrap();
    assert_eq!(cache.read_frame(4).unwrap(), good);
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn failed_write_preserves_previously_published_good_entry() {
    use std::os::unix::fs::PermissionsExt;

    let root = test_root("preserve-good");
    let cache = LosslessFrameCache::new(2, 2, &root).unwrap();
    let good = probe_frame(2, 2);
    let replacement = vec![0xaa; 2 * 2 * BYTES_PER_PIXEL];
    cache.write_frame(3, &good).unwrap();
    let before = fs::read(cache.entry_path(3)).unwrap();

    let mut permissions = fs::metadata(&root).unwrap().permissions();
    permissions.set_mode(0o555);
    fs::set_permissions(&root, permissions).unwrap();
    let err = cache.write_frame(3, &replacement).unwrap_err();
    permissions = fs::metadata(&root).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&root, permissions).unwrap();

    assert!(
        err.contains("failed to write temporary cache entry"),
        "unexpected error: {err}"
    );
    assert_eq!(fs::read(cache.entry_path(3)).unwrap(), before);
    assert_eq!(cache.read_frame(3).unwrap(), good);
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn writable_unreadable_directory_can_publish_without_false_failure() {
    use std::os::unix::fs::PermissionsExt;

    let root = test_root("write-execute-only");
    let mut permissions = fs::metadata(&root).unwrap().permissions();
    permissions.set_mode(0o333);
    fs::set_permissions(&root, permissions).unwrap();

    let cache = LosslessFrameCache::new(2, 2, &root).unwrap();
    let frame = probe_frame(2, 2);
    cache.write_frame(2, &frame).unwrap();

    let mut permissions = fs::metadata(&root).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&root, permissions).unwrap();
    assert_eq!(cache.read_frame(2).unwrap(), frame);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn dimensions_and_existing_cache_root_are_validated() {
    let root = test_root("validation");
    assert!(LosslessFrameCache::new(0, 1, &root).is_err());
    assert!(LosslessFrameCache::new(1, 0, &root).is_err());
    assert!(LosslessFrameCache::new(8193, 1, &root).is_err());
    assert!(LosslessFrameCache::new(4097, 4096, &root).is_err());
    assert!(LosslessFrameCache::new(1, 1, root.join("missing")).is_err());

    let file = root.join("file");
    fs::write(&file, b"x").unwrap();
    assert!(LosslessFrameCache::new(1, 1, &file).is_err());
    let _ = fs::remove_dir_all(root);
}
