use flash_render::text::{
    layout_text, TextAlignment, TextRunCache, TextRunRequest, GLYPH_HEIGHT, LINE_ADVANCE,
};
use std::sync::Arc;

fn request<'a>(text: &'a str, x: f64, y: f64, size: f64) -> TextRunRequest<'a> {
    TextRunRequest {
        text,
        x,
        y,
        size,
        wrap_width: Some(20),
        alignment: TextAlignment::Left,
    }
}

#[test]
fn translation_reuses_the_same_run_and_metrics() {
    let mut cache = TextRunCache::new(8);
    let first = cache.get_or_layout(request("AB", 0.0, 0.0, 2.0)).unwrap();
    let moved = cache
        .get_or_layout(request("AB", 17.5, -9.25, 2.0))
        .unwrap();

    assert!(Arc::ptr_eq(&first, &moved));
    assert_eq!(cache.len(), 1);
    assert_eq!(first.layout, moved.layout);
    assert_eq!(first.scaled_max_advance_width, 24.0);
    assert_eq!(first.scaled_height, 14.0);
}

#[test]
fn changing_text_or_size_invalidates_the_cached_run() {
    let mut cache = TextRunCache::new(8);
    let original = cache.get_or_layout(request("AB", 0.0, 0.0, 1.0)).unwrap();
    let changed_text = cache.get_or_layout(request("AC", 0.0, 0.0, 1.0)).unwrap();
    let changed_size = cache.get_or_layout(request("AB", 0.0, 0.0, 1.5)).unwrap();

    assert!(!Arc::ptr_eq(&original, &changed_text));
    assert!(!Arc::ptr_eq(&original, &changed_size));
    assert!(!Arc::ptr_eq(&changed_text, &changed_size));
    assert_eq!(cache.len(), 3);
    assert_eq!(original.scaled_height, f64::from(GLYPH_HEIGHT));
    assert_eq!(changed_size.scaled_height, f64::from(GLYPH_HEIGHT) * 1.5);
}

#[test]
fn wrap_width_and_alignment_are_cache_identity() {
    let mut cache = TextRunCache::new(8);
    let base = cache
        .get_or_layout(request("AB CD", 0.0, 0.0, 1.0))
        .unwrap();
    let mut wider = request("AB CD", 0.0, 0.0, 1.0);
    wider.wrap_width = Some(28);
    let wider = cache.get_or_layout(wider).unwrap();
    let mut centered = request("AB CD", 0.0, 0.0, 1.0);
    centered.alignment = TextAlignment::Center;
    let centered = cache.get_or_layout(centered).unwrap();

    assert!(!Arc::ptr_eq(&base, &wider));
    assert!(!Arc::ptr_eq(&base, &centered));
    assert_eq!(cache.len(), 3);
}

#[test]
fn cached_run_matches_direct_layout_and_scaled_metrics() {
    let mut cache = TextRunCache::new(2);
    let run = cache
        .get_or_layout(request("AB\nA", 3.0, 4.0, 2.0))
        .unwrap();
    let direct = layout_text("AB\nA", Some(20), TextAlignment::Left).unwrap();

    assert_eq!(run.layout, direct);
    assert_eq!(
        run.scaled_max_advance_width,
        f64::from(direct.max_advance_width) * 2.0
    );
    assert_eq!(
        run.scaled_container_width,
        f64::from(direct.container_width) * 2.0
    );
    assert_eq!(
        run.scaled_height,
        f64::from(GLYPH_HEIGHT + LINE_ADVANCE) * 2.0
    );
}

#[test]
fn invalid_size_translation_or_wrap_never_populates_cache() {
    let mut cache = TextRunCache::new(2);
    for bad_size in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(cache
            .get_or_layout(request("AB", 0.0, 0.0, bad_size))
            .is_err());
    }
    assert!(cache
        .get_or_layout(request("AB", f64::NAN, 0.0, 1.0))
        .is_err());
    assert!(cache
        .get_or_layout(request("AB", 0.0, f64::INFINITY, 1.0))
        .is_err());

    let mut zero_width = request("AB", 0.0, 0.0, 1.0);
    zero_width.wrap_width = Some(0);
    assert!(cache.get_or_layout(zero_width).is_err());
    assert_eq!(cache.len(), 0);
}

#[test]
fn capacity_is_bounded_and_evicts_oldest_inserted_run() {
    let mut cache = TextRunCache::new(1);
    let first = cache.get_or_layout(request("AA", 0.0, 0.0, 1.0)).unwrap();
    let second = cache.get_or_layout(request("BB", 0.0, 0.0, 1.0)).unwrap();
    assert_eq!(cache.len(), 1);

    let recomputed = cache.get_or_layout(request("AA", 8.0, 9.0, 1.0)).unwrap();
    assert!(!Arc::ptr_eq(&first, &recomputed));
    assert!(!Arc::ptr_eq(&second, &recomputed));
    assert_eq!(cache.len(), 1);
}

#[test]
fn zero_capacity_computes_without_retaining_entries() {
    let mut cache = TextRunCache::new(0);
    let run = cache.get_or_layout(request("AB", 0.0, 0.0, 1.0)).unwrap();
    assert_eq!(run.layout.lines[0].text, "AB");
    assert_eq!(cache.len(), 0);
    assert!(cache.is_empty());
}

#[test]
fn nonfinite_scaled_dimensions_are_rejected() {
    let mut cache = TextRunCache::new(1);
    let error = cache
        .get_or_layout(request("AB", 0.0, 0.0, f64::MAX))
        .expect_err("overflowing scaled dimensions must fail");
    assert!(error.contains("not finite"));
    assert_eq!(cache.len(), 0);
}
