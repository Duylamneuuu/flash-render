use flash_render::image::ImageAssetCache;
use png::{BitDepth, ColorType};
use std::fs;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "flash image assets {} {name} {}",
        process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("assets")).unwrap();
    root
}

fn png_2x1() -> Vec<u8> {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 2, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[255, 0, 0, 128, 0, 0, 255, 0])
            .unwrap();
    }
    encoded
}

#[test]
fn resolves_project_relative_assets_and_shares_one_decode() {
    let root = temp_root("shared");
    let asset = root.join("assets/shared.png");
    fs::write(&asset, png_2x1()).unwrap();

    let mut cache = ImageAssetCache::new(&root).unwrap();
    assert_eq!(
        cache.resolve_asset_path("assets/shared.png").unwrap(),
        asset.canonicalize().unwrap()
    );

    let first = cache.decode_png_cached("assets/shared.png").unwrap();
    let second = cache.decode_png_cached("assets/shared.png").unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(cache.cached_len(), 1);
    assert_eq!(first.pixel(0, 0), Some(&[255, 0, 0, 128][..]));

    fs::remove_file(&asset).unwrap();
    let third = cache.decode_png_cached("assets/shared.png").unwrap();
    assert!(Arc::ptr_eq(&first, &third));
    assert_eq!(cache.cached_len(), 1);

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rejects_absolute_escaping_and_nonportable_paths_before_io() {
    let root = temp_root("reject");
    fs::write(root.join("assets/ok.png"), png_2x1()).unwrap();
    let cache = ImageAssetCache::new(&root).unwrap();

    for source in [
        "",
        "/tmp/asset.png",
        "\\server\\asset.png",
        "../asset.png",
        "assets/../asset.png",
        "assets//asset.png",
        "./asset.png",
        "assets/./asset.png",
        "C:/asset.png",
        "https://example.invalid/asset.png",
        "assets\\asset.png",
    ] {
        assert!(
            cache.resolve_asset_path(source).is_err(),
            "unsafe source must fail: {source:?}"
        );
    }
    assert!(cache.resolve_asset_path("assets/ok.png").is_ok());

    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn rejects_symlink_that_escapes_project_root() {
    use std::os::unix::fs::symlink;

    let root = temp_root("symlink root");
    let outside = temp_root("symlink outside");
    let secret = outside.join("secret.png");
    fs::write(&secret, png_2x1()).unwrap();
    symlink(&secret, root.join("assets/link.png")).unwrap();

    let cache = ImageAssetCache::new(&root).unwrap();
    let err = cache
        .resolve_asset_path("assets/link.png")
        .expect_err("escaping symlink must fail");
    assert!(err.contains("escapes"), "unexpected error: {err}");

    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(outside).unwrap();
}

#[test]
fn decode_errors_are_not_cached_and_missing_or_directory_assets_fail() {
    let root = temp_root("retry");
    let asset = root.join("assets/retry.png");
    fs::write(&asset, b"not a png").unwrap();
    let mut cache = ImageAssetCache::new(&root).unwrap();

    assert!(cache.decode_png_cached("assets/retry.png").is_err());
    assert_eq!(cache.cached_len(), 0);
    fs::write(&asset, png_2x1()).unwrap();
    let frame = cache.decode_png_cached("assets/retry.png").unwrap();
    assert_eq!(frame.width(), 2);
    assert_eq!(cache.cached_len(), 1);

    assert!(cache.resolve_asset_path("assets/missing.png").is_err());
    assert!(cache.resolve_asset_path("assets").is_err());
    assert!(ImageAssetCache::new(root.join("missing-root")).is_err());

    fs::remove_dir_all(root).unwrap();
}
