use flash_render::image::ScaledImageCache;
use png::{BitDepth, ColorType};
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "flash scaled image cache {} {name} {}",
        process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("assets")).unwrap();
    root
}

fn png_rgba(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    assert_eq!(pixels.len(), width as usize * height as usize);
    let bytes: Vec<u8> = pixels.iter().flatten().copied().collect();
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&bytes).unwrap();
    }
    encoded
}

fn solid_png(rgba: [u8; 4]) -> Vec<u8> {
    png_rgba(1, 1, &[rgba])
}

fn write_asset(root: &Path, name: &str, bytes: &[u8]) {
    fs::write(root.join("assets").join(name), bytes).unwrap();
}

#[test]
fn repeated_frames_reuse_exact_scaled_bytes_and_stable_results() {
    let root = temp_root("repeated");
    write_asset(
        &root,
        "pattern.png",
        &png_rgba(
            2,
            2,
            &[
                [255, 0, 0, 255],
                [0, 255, 0, 255],
                [0, 0, 255, 255],
                [255, 255, 255, 255],
            ],
        ),
    );
    let mut cache = ScaledImageCache::new(&root, 1024).unwrap();

    let first = cache.scaled_png_cached("assets/pattern.png", 4, 4).unwrap();
    for _frame in 0..4 {
        let repeated = cache.scaled_png_cached("assets/pattern.png", 4, 4).unwrap();
        assert!(Arc::ptr_eq(&first, &repeated));
        assert_eq!(repeated.len(), 4 * 4 * 4);
    }

    let mut expected = Vec::new();
    for row in [
        [255, 0, 0, 255],
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 255, 0, 255],
        [255, 0, 0, 255],
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 255],
        [255, 255, 255, 255],
        [0, 0, 255, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 255],
        [255, 255, 255, 255],
    ] {
        expected.extend_from_slice(&row);
    }
    assert_eq!(&*first, expected.as_slice());
    assert_eq!(cache.cached_len(), 1);
    assert_eq!(cache.cached_bytes(), 64);

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn byte_limit_evicts_least_recently_used_scaled_variant() {
    let root = temp_root("eviction");
    write_asset(&root, "a.png", &solid_png([255, 0, 0, 255]));
    write_asset(&root, "b.png", &solid_png([0, 255, 0, 255]));
    write_asset(&root, "c.png", &solid_png([0, 0, 255, 255]));
    let mut cache = ScaledImageCache::new(&root, 32).unwrap();

    let a1 = cache.scaled_png_cached("assets/a.png", 2, 2).unwrap();
    let b1 = cache.scaled_png_cached("assets/b.png", 2, 2).unwrap();
    let c1 = cache.scaled_png_cached("assets/c.png", 2, 2).unwrap();
    assert_eq!(cache.cached_len(), 2);
    assert_eq!(cache.cached_bytes(), 32);

    let a2 = cache.scaled_png_cached("assets/a.png", 2, 2).unwrap();
    assert!(
        !Arc::ptr_eq(&a1, &a2),
        "oldest asset a must have been evicted when c was inserted"
    );
    let c2 = cache.scaled_png_cached("assets/c.png", 2, 2).unwrap();
    assert!(
        Arc::ptr_eq(&c1, &c2),
        "more recently used c must still be cached"
    );
    let b2 = cache.scaled_png_cached("assets/b.png", 2, 2).unwrap();
    assert!(
        !Arc::ptr_eq(&b1, &b2),
        "b must have been evicted before the newer c"
    );
    assert_eq!(cache.cached_len(), 2);
    assert_eq!(cache.cached_bytes(), 32);

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn replacing_same_name_asset_misses_and_invalidates_all_old_sizes() {
    let root = temp_root("replacement");
    write_asset(&root, "shared.png", &solid_png([255, 0, 0, 255]));
    let mut cache = ScaledImageCache::new(&root, 1024).unwrap();

    let old_small = cache.scaled_png_cached("assets/shared.png", 1, 1).unwrap();
    let old_large = cache.scaled_png_cached("assets/shared.png", 2, 2).unwrap();
    assert_eq!(cache.cached_len(), 2);
    assert_eq!(cache.cached_bytes(), 20);

    write_asset(&root, "shared.png", &solid_png([0, 0, 255, 255]));
    let new_large = cache.scaled_png_cached("assets/shared.png", 2, 2).unwrap();
    assert!(!Arc::ptr_eq(&old_large, &new_large));
    assert_eq!(&new_large[..4], &[0, 0, 255, 255]);
    assert_eq!(
        cache.cached_len(),
        1,
        "all old-byte variants, including other sizes, must be invalidated"
    );
    assert_eq!(cache.cached_bytes(), 16);

    let new_small = cache.scaled_png_cached("assets/shared.png", 1, 1).unwrap();
    assert!(!Arc::ptr_eq(&old_small, &new_small));
    assert_eq!(&new_small[..4], &[0, 0, 255, 255]);

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn entries_larger_than_byte_limit_are_computed_but_not_retained() {
    let root = temp_root("small limit");
    write_asset(&root, "large.png", &solid_png([7, 8, 9, 255]));
    let mut cache = ScaledImageCache::new(&root, 8).unwrap();

    let first = cache.scaled_png_cached("assets/large.png", 2, 2).unwrap();
    let second = cache.scaled_png_cached("assets/large.png", 2, 2).unwrap();
    assert_eq!(first.len(), 16);
    assert!(!Arc::ptr_eq(&first, &second));
    assert_eq!(cache.cached_len(), 0);
    assert_eq!(cache.cached_bytes(), 0);
    assert!(cache.cached_bytes() <= cache.max_scaled_bytes());

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn invalid_output_dimensions_fail_before_asset_io() {
    let root = temp_root("invalid dimensions");
    let mut cache = ScaledImageCache::new(&root, 1024).unwrap();
    let err = cache
        .scaled_png_cached("assets/missing.png", 0, 2)
        .expect_err("zero width must fail");
    assert!(
        err.contains("scaled output width"),
        "unexpected error: {err}"
    );
    let err = cache
        .scaled_png_cached("assets/missing.png", 2, 0)
        .expect_err("zero height must fail");
    assert!(
        err.contains("scaled output height"),
        "unexpected error: {err}"
    );

    fs::remove_dir_all(root).unwrap();
}
