use flash_render::cache::{
    asset_bytes_fingerprint, ordered_asset_fingerprint, CacheKey, FrameRange, NodeDependency,
};
use flash_render::image::ImageAssetCache;
use png::{BitDepth, ColorType};
use std::fs;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "flash cache assets {} {name} {}",
        process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("assets")).unwrap();
    root
}

fn png_1x1(rgba: [u8; 4]) -> Vec<u8> {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 1, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
    }
    encoded
}

fn key(renderer: &str, asset_fingerprint: u64) -> CacheKey {
    let node = NodeDependency::new("sprite", 3, FrameRange::new(0, 24).unwrap()).unwrap();
    CacheKey::new(
        renderer,
        "scene-v1",
        7,
        asset_fingerprint,
        vec![node],
        FrameRange::new(0, 24).unwrap(),
    )
    .unwrap()
}

fn tuples(ranges: &[FrameRange]) -> Vec<(u32, u32)> {
    ranges.iter().map(|r| (r.start(), r.end())).collect()
}

#[test]
fn replacing_same_name_png_changes_identity_and_cache_misses() {
    let root = temp_root("replacement");
    let asset = root.join("assets/shared.png");
    fs::write(&asset, png_1x1([255, 0, 0, 255])).unwrap();

    let cache = ImageAssetCache::new(&root).unwrap();
    let resolved = cache.resolve_asset_path("assets/shared.png").unwrap();
    let before_bytes = fs::read(&resolved).unwrap();
    let before_fingerprint =
        ordered_asset_fingerprint([("assets/shared.png", before_bytes.as_slice())]).unwrap();
    let before = key("renderer-v3", before_fingerprint);

    fs::write(&asset, png_1x1([0, 0, 255, 255])).unwrap();
    let after_bytes = fs::read(&resolved).unwrap();
    let after_fingerprint =
        ordered_asset_fingerprint([("assets/shared.png", after_bytes.as_slice())]).unwrap();
    let after = key("renderer-v3", after_fingerprint);

    assert_ne!(before_bytes, after_bytes);
    assert_ne!(before_fingerprint, after_fingerprint);
    assert_eq!(before.asset_fingerprint(), before_fingerprint);
    assert_eq!(
        tuples(&before.invalidation_spans(&after)),
        vec![(0, 24)],
        "changed bytes under the same asset name must invalidate the range"
    );
    assert!(
        before.reusable_ranges(&after).is_empty(),
        "the replaced same-name PNG must be a cache miss"
    );

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn renderer_version_is_part_of_cache_identity() {
    let asset = png_1x1([1, 2, 3, 255]);
    let fingerprint = ordered_asset_fingerprint([("assets/shared.png", asset.as_slice())]).unwrap();
    let before = key("renderer-v3", fingerprint);
    let after = key("renderer-v4", fingerprint);

    assert_eq!(before.renderer_version(), "renderer-v3");
    assert_eq!(after.renderer_version(), "renderer-v4");
    assert_eq!(tuples(&before.invalidation_spans(&after)), vec![(0, 24)]);
    assert!(before.reusable_ranges(&after).is_empty());
}

#[test]
fn ordered_asset_identity_is_canonical_and_rejects_ambiguous_names() {
    let one = png_1x1([1, 0, 0, 255]);
    let two = png_1x1([2, 0, 0, 255]);
    let forward = ordered_asset_fingerprint([
        ("assets/a.png", one.as_slice()),
        ("assets/b.png", two.as_slice()),
    ])
    .unwrap();
    let reverse = ordered_asset_fingerprint([
        ("assets/b.png", two.as_slice()),
        ("assets/a.png", one.as_slice()),
    ])
    .unwrap();
    assert_eq!(forward, reverse);

    let renamed = ordered_asset_fingerprint([
        ("assets/a.png", one.as_slice()),
        ("assets/c.png", two.as_slice()),
    ])
    .unwrap();
    assert_ne!(forward, renamed);
    assert!(ordered_asset_fingerprint([
        ("assets/a.png", one.as_slice()),
        ("assets/a.png", two.as_slice()),
    ])
    .unwrap_err()
    .contains("duplicate"));
    assert!(ordered_asset_fingerprint([("", one.as_slice())])
        .unwrap_err()
        .contains("non-empty"));
}

#[test]
fn single_asset_fingerprint_depends_on_exact_bytes() {
    let one = png_1x1([9, 0, 0, 255]);
    let mut changed = one.clone();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    assert_eq!(
        asset_bytes_fingerprint(&one),
        asset_bytes_fingerprint(one.as_slice())
    );
    assert_ne!(
        asset_bytes_fingerprint(&one),
        asset_bytes_fingerprint(changed.as_slice())
    );
    assert_eq!(asset_bytes_fingerprint(b"abc"), 2_734_287_100_789_355_063);
}
